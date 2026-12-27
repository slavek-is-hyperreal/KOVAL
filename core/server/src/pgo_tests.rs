//! The PGO upload path over HTTP: what the optimized build takes from the
//! instrumented job, and which files of which upload are merged.

use crate::queue::{Job, JobQueue};
use crate::routes::AppState;
use crate::{auth, db};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::Receiver;
use tower::util::ServiceExt;

const BOUNDARY: &str = "koval-test-boundary";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct Server {
    app: Router,
    state: AppState,
    jobs: Receiver<Job>,
    root: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

fn temp_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("koval_pgo_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn server_on(root: PathBuf, conn: rusqlite::Connection) -> Server {
    let (queue, jobs) = JobQueue::new(16);
    let state = AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: root.join("artifacts"),
        rate_limit_limit: 1000,
        auth: Default::default(),
        streams: Default::default(),
        plans: Default::default(),
    };
    let app = crate::router(state.clone());
    Server { app, state, jobs, root }
}

fn server() -> Server {
    let conn = db::init_db(":memory:").unwrap();
    auth::store_token(&conn, "alice_bearer", "Alice", &crate::clock::now_stored(), false).unwrap();
    server_on(temp_root(), conn)
}

async fn send(s: &Server, uri: &str, content_type: &str, body: Vec<u8>) -> (StatusCode, Value) {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::AUTHORIZATION, "Bearer alice_bearer")
        .body(Body::from(body))
        .unwrap();
    let response = s.app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A profile in the text format of `llvm-profdata`, with one function.
fn profile(function: &str) -> String {
    format!(":ir\n{function}\n1\n1\n5\n")
}

fn parts(files: &[(&str, String)]) -> Vec<u8> {
    let mut body = String::new();
    for (name, data) in files {
        body.push_str(&format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"profile\"; filename=\"{name}\"\r\n\r\n{data}\r\n"
        ));
    }
    body.into_bytes()
}

async fn upload_raw(s: &Server, job: &str, body: Vec<u8>) -> (StatusCode, Value) {
    send(s, &format!("/pgo/profiles/{job}"), &format!("multipart/form-data; boundary={BOUNDARY}"), body).await
}

async fn upload(s: &Server, job: &str, files: &[(&str, String)]) -> (StatusCode, Value) {
    let mut body = parts(files);
    body.extend(format!("--{BOUNDARY}--\r\n").into_bytes());
    upload_raw(s, job, body).await
}

/// `POST /build` with `pgo_phase = instrument`, then what the worker would
/// record: the resolved commit and `done`.
async fn instrumented(s: &mut Server, extra: Value) -> String {
    let mut request = json!({
        "project": "https://example.com/r", "git_ref": "main", "pgo_phase": "instrument",
        "hardware": schema::HardwareProfile::default(),
    });
    request.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let (status, v) = send(s, "/build", "application/json", request.to_string().into_bytes()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let id = s.jobs.try_recv().unwrap().id;
    let conn = s.state.conn.lock().unwrap();
    conn.execute("UPDATE jobs SET resolved_commit = ?2 WHERE id = ?1", [&id, COMMIT]).ok();
    conn.execute("UPDATE jobs SET status = 'done' WHERE id = ?1", [&id]).unwrap();
    id
}

/// The functions in the merged profile the optimized build of `job` would use.
fn merged_functions(s: &Server, job: &str) -> Vec<String> {
    let path = db::get_pgo_profile(&s.state.conn.lock().unwrap(), job).unwrap().unwrap().merged_path.unwrap();
    let out = Command::new(crate::pgo::llvm_profdata_path()).args(["show", "--all-functions", &path]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix("  ").filter(|l| !l.starts_with(' ')).and_then(|l| l.strip_suffix(':')))
        .map(String::from)
        .collect();
    names.sort();
    names
}

/// Some build containers do not allow user namespaces, and the merge needs them.
fn no_bwrap() -> bool {
    let ok = Command::new("bwrap").args(["--unshare-all", "--ro-bind", "/", "/", "true"]).status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: bwrap cannot make a sandbox here");
    }
    !ok
}

#[tokio::test]
async fn the_optimized_build_takes_target_binary_package_and_commit() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({"target": "i686-unknown-linux-gnu", "binary": "tool", "package": "pkg"})).await;
    let (status, v) = upload(&s, &id, &[("a.profraw", profile("f_a"))]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let job = s.jobs.try_recv().unwrap();
    assert_eq!(
        (job.target.as_deref(), job.binary.as_deref(), job.package.as_deref(), job.git_ref.as_str()),
        (Some("i686-unknown-linux-gnu"), Some("tool"), Some("pkg"), COMMIT)
    );
    let stored = db::get_job_details(&s.state.conn.lock().unwrap(), &job.id).unwrap().unwrap();
    assert_eq!(stored.git_ref, COMMIT);
    let selection: String = s.state.conn.lock().unwrap().query_row("SELECT request_json FROM jobs WHERE id = ?1", [&job.id], |r| r.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&selection).unwrap(), json!({"target": "i686-unknown-linux-gnu", "binary": "tool", "package": "pkg"}));
}

/// A new job that asked for none of the three is not an old one.
#[tokio::test]
async fn a_job_without_a_selection_is_optimized() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    let (status, v) = upload(&s, &id, &[("a.profraw", profile("f_a"))]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let job = s.jobs.try_recv().unwrap();
    assert_eq!((job.target, job.binary, job.package, job.git_ref.as_str()), (None, None, None, COMMIT));
}

#[tokio::test]
async fn files_of_a_refused_upload_are_not_merged_later() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    let names: Vec<String> = (0..33).map(|i| format!("{i}.profraw")).collect();
    let many: Vec<(&str, String)> = names.iter().map(|n| (n.as_str(), profile("f_refused"))).collect();
    let (status, v) = upload(&s, &id, &many).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, v) = upload(&s, &id, &[("good.profraw", profile("f_good"))]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    assert_eq!(merged_functions(&s, &id), ["f_good"]);
    // The refused upload left nothing; a later one does not touch this profile.
    let job_dir = s.state.artifacts_dir.join("pgo_profiles").join(&id);
    assert_eq!(std::fs::read_dir(&job_dir).unwrap().count(), 1);
    let first = db::get_pgo_profile(&s.state.conn.lock().unwrap(), &id).unwrap().unwrap().merged_path.unwrap();
    let before = std::fs::read(&first).unwrap();
    let (status, v) = upload(&s, &id, &[("later.profraw", profile("f_later"))]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    assert_eq!(std::fs::read(&first).unwrap(), before);
    assert_eq!(merged_functions(&s, &id), ["f_later"]);
}

#[tokio::test]
async fn files_with_the_same_name_are_all_merged() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    let files = [("default.profraw", profile("f_one")), ("default.profraw", profile("f_two"))];
    let (status, v) = upload(&s, &id, &files).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    assert_eq!(merged_functions(&s, &id), ["f_one", "f_two"]);
}

#[tokio::test]
async fn a_broken_body_is_an_error_and_keeps_the_earlier_profile() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    let (status, v) = upload(&s, &id, &[("a.profraw", profile("f_earlier"))]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    s.jobs.try_recv().unwrap();
    // One whole file, then a part whose headers never end.
    let mut body = parts(&[("b.profraw", profile("f_half"))]);
    body.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data").into_bytes());
    let (status, v) = upload_raw(&s, &id, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(s.jobs.try_recv().is_err(), "a broken upload started a build");
    assert_eq!(merged_functions(&s, &id), ["f_earlier"]);
}

/// A database of the version before: no record of the selection or the commit,
/// and even the older `status` check, so that the table is rebuilt.
#[tokio::test]
async fn a_job_of_an_old_database_stays_readable_and_is_refused() {
    let root = temp_root();
    let path = root.join("old.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE,
                 name TEXT NOT NULL, created_at TEXT NOT NULL, is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)));
             CREATE TABLE jobs (id TEXT PRIMARY KEY, token_id INTEGER NOT NULL, project TEXT NOT NULL,
                 git_ref TEXT NOT NULL, hardware_json TEXT NOT NULL,
                 status TEXT NOT NULL CHECK (status IN ('queued', 'building', 'done', 'failed')),
                 queued_at TEXT NOT NULL, started_at TEXT, finished_at TEXT, error_msg TEXT,
                 job_type TEXT NOT NULL CHECK (job_type IN ('standard', 'pgo_instrument', 'pgo_optimize')) DEFAULT 'standard',
                 pgo_source_job_id TEXT, FOREIGN KEY(token_id) REFERENCES tokens(id));",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES (?1, 'Alice', 't', 1)",
            [auth::hash_token_fast("alice_bearer")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at, job_type)
             VALUES ('old', 1, 'https://example.com/r', 'main', ?1, 'done', 't', 'pgo_instrument')",
            [serde_json::to_string(&schema::HardwareProfile::default()).unwrap()],
        )
        .unwrap();
    }
    db::init_db(&path)
        .unwrap()
        // Migrated as an API token of the old version; the test signs in as its own user.
        .execute("UPDATE tokens SET token_prefix = ?1, expires_at = '9999-01-01T00:00:00+00:00', kind = 'test' WHERE id = 1", [auth::lookup_prefix("alice_bearer")])
        .unwrap();
    let mut s = server_on(root, db::init_db(&path).unwrap());
    assert_eq!(db::get_job_details(&s.state.conn.lock().unwrap(), "old").unwrap().unwrap().git_ref, "main");
    assert_refused_as_old(&mut s, "old").await;
}

/// The request is recorded, the commit is not: the branch may have moved.
#[tokio::test]
async fn a_job_without_a_recorded_commit_is_refused() {
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    s.state.conn.lock().unwrap().execute("UPDATE jobs SET resolved_commit = NULL", []).unwrap();
    assert_refused_as_old(&mut s, &id).await;
}

/// Refused before anything is stored or queued; no merge, so no bwrap is needed.
async fn assert_refused_as_old(s: &mut Server, job: &str) {
    let (status, v) = upload(s, job, &[("a.profraw", profile("f_a"))]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["message"].as_str().unwrap().contains("older KOVAL server"), "{v}");
    assert!(s.jobs.try_recv().is_err(), "a build was started");
    assert!(!s.state.artifacts_dir.join("pgo_profiles").exists());
}

/// `job` was built with an enabled plugin.
fn with_plugin(s: &Server, job: &str) -> String {
    let conn = s.state.conn.lock().unwrap();
    let digest = crate::plugins::tests::sample(&conn, crate::plugins::State::Enabled);
    conn.execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [job, &digest]).unwrap();
    digest
}

fn block(conn: &rusqlite::Connection) {
    conn.execute("UPDATE plugins SET state = 'blocked', blocked_at = 1", []).unwrap();
}

/// The optimized build is a result of the plugins of its profile too.
#[tokio::test]
async fn the_optimized_build_keeps_the_plugins_of_its_profile() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    let digest = with_plugin(&s, &id);
    let (status, v) = upload(&s, &id, &[("a.profraw", profile("f_a"))]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let job = s.jobs.try_recv().unwrap().id;
    let conn = s.state.conn.lock().unwrap();
    let kept: Vec<String> = conn.prepare("SELECT digest FROM job_plugins WHERE job_id = ?1").unwrap().query_map([&job], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(kept, [digest]);
    block(&conn);
    assert_eq!(crate::plugins::run::blocked_plugins(&conn, &job).unwrap().len(), 1);
}

#[tokio::test]
async fn a_plugin_blocked_during_the_upload_starts_no_build() {
    if no_bwrap() {
        return;
    }
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    with_plugin(&s, &id);
    let mut last = parts(&[("a.profraw", profile("f_a"))]);
    last.extend(format!("--{BOUNDARY}--\r\n").into_bytes());
    let conn = s.state.conn.clone();
    // The body is asked for only after the first look at the job.
    let body = Body::from_stream(futures_util::stream::once(async move {
        block(&conn.lock().unwrap());
        Ok::<_, std::io::Error>(last)
    }));
    let request = Request::post(format!("/pgo/profiles/{id}"))
        .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={BOUNDARY}"))
        .header(header::AUTHORIZATION, "Bearer alice_bearer")
        .body(body)
        .unwrap();
    assert_eq!(s.app.clone().oneshot(request).await.unwrap().status(), StatusCode::CONFLICT);
    assert!(s.jobs.try_recv().is_err());
    let jobs: i64 = s.state.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0)).unwrap();
    assert_eq!(jobs, 1, "no job is left behind");
}

/// The same rule as for the program of the job.
#[tokio::test]
async fn the_profile_of_a_blocked_plugin_needs_a_word() {
    let mut s = server();
    let id = instrumented(&mut s, json!({})).await;
    with_plugin(&s, &id);
    let file = s.root.join("merged");
    std::fs::write(&file, "profile").unwrap();
    {
        let conn = s.state.conn.lock().unwrap();
        db::insert_pgo_profile(&conn, &id, "x", "t").unwrap();
        db::update_pgo_merged_path(&conn, &id, file.to_str().unwrap()).unwrap();
    }
    let get = |more: &str| {
        let r = Request::get(format!("/pgo/profiles/{id}/merged.profdata{more}")).header(header::AUTHORIZATION, "Bearer alice_bearer").body(Body::empty()).unwrap();
        let app = s.app.clone();
        async move { app.oneshot(r).await.unwrap().status() }
    };
    assert_eq!(get("").await, StatusCode::OK);
    block(&s.state.conn.lock().unwrap());
    assert_eq!(get("").await, StatusCode::CONFLICT);
    assert_eq!(get("?accept_blocked=true").await, StatusCode::OK);
}
