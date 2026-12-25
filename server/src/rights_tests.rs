//! Who may do what on which route, written down as a table: the columns are
//! the callers, the rows the routes, the cells the HTTP status. The table is
//! not derived from the server's own route table: it is what the server must
//! answer.

use crate::db;
use crate::oidc_tests::{with, Idp, TestKey};
use crate::queue::{Job, JobQueue};
use crate::routes::AppState;
use axum::body::Body;
use axum::http::Request;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

/// The columns of [`MATRIX`], in this order.
const CALLERS: [&str; 11] = [
    "none", "garbage", "norole", "read", "build", "admin", "svc-build", "svc-admin", "gui-admin", "glass", "pass",
];

const GLASS: &str = "break-glass-test-secret";
const PROJECT: &str = "https://example.invalid/p";
const HARDWARE: &str = r#"{"arch":"x86_64","cpu_model":"c","cpu_flags":[],"ram_bytes":1,"os":"linux","kernel_version":"6"}"#;
const MISSING: &str = "00000000-0000-0000-0000-000000000000";

/// Route, what the path points at, and one status per caller.
///
/// `{job}` is a job of the caller (`own`), of somebody else (`other`) or of
/// nobody (`missing`); the same for `{hook}`, `{code}` and `{id}`. A body
/// route answers 422 (or 400) once the caller got past the rights check.
#[rustfmt::skip]
const MATRIX: &[(&str, &str, &str, [u16; 11])] = &[
    //  method  path                                   object     none garb noro read buil admi svcB svcA guiA glas pass
    ("GET",    "/",                                    "",        [200, 200, 200, 200, 200, 200, 200, 200, 200, 200, 200]),
    ("GET",    "/auth/config",                         "",        [200, 200, 200, 200, 200, 200, 200, 200, 200, 200, 200]),
    ("GET",    "/keys",                                "",        [500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500]),
    ("GET",    "/log/checkpoint",                      "",        [404, 404, 404, 404, 404, 404, 404, 404, 404, 404, 404]),
    ("GET",    "/install/p",                           "",        [200, 200, 200, 200, 200, 200, 200, 200, 200, 200, 200]),
    ("GET",    "/probe/static/mips",                   "",        [400, 400, 400, 400, 400, 400, 400, 400, 400, 400, 400]),
    ("POST",   "/install-pass",                        "",        [403, 403, 403, 403, 403, 403, 403, 403, 403, 403, 403]),
    ("GET",    "/whoami",                              "",        [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 403]),
    ("GET",    "/jobs",                                "",        [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 403]),
    ("GET",    "/jobs?all=true",                       "",        [401, 401, 403, 403, 403, 200, 403, 200, 200, 200, 403]),
    ("POST",   "/build",                               "",        [401, 401, 403, 403, 202, 202, 202, 202, 202, 202, 403]),
    ("POST",   "/build?instrument",                    "",        [401, 401, 403, 403, 202, 202, 202, 202, 202, 202, 403]),
    ("POST",   "/plan",                                "",        [401, 401, 403, 403, 422, 422, 422, 422, 422, 422, 403]),
    ("POST",   "/forge/install",                       "",        [401, 401, 403, 403, 422, 422, 422, 422, 422, 422, 422]),
    ("GET",    "/build/{job}/status",                  "own",     [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 200]),
    ("GET",    "/build/{job}/status",                  "other",   [401, 401, 403, 404, 404, 200, 404, 200, 200, 200, 404]),
    ("GET",    "/build/{job}/status",                  "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 404]),
    ("GET",    "/build/{job}/binary",                  "own",     [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 200]),
    ("GET",    "/build/{job}/binary",                  "other",   [401, 401, 403, 404, 404, 200, 404, 200, 200, 200, 404]),
    ("GET",    "/build/{job}/binary",                  "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 404]),
    ("GET",    "/build/{job}/provenance",              "own",     [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 200]),
    ("GET",    "/build/{job}/provenance",              "other",   [401, 401, 403, 404, 404, 200, 404, 200, 200, 200, 404]),
    ("GET",    "/build/{job}/provenance",              "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 404]),
    ("GET",    "/build/{job}/log",                     "own",     [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 403]),
    ("GET",    "/build/{job}/log",                     "other",   [401, 401, 403, 404, 404, 200, 404, 200, 200, 200, 403]),
    ("GET",    "/build/{job}/log",                     "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 403]),
    ("GET",    "/build/{job}/log/stream",              "own",     [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 403]),
    ("GET",    "/build/{job}/log/stream",              "other",   [401, 401, 403, 404, 404, 200, 404, 200, 200, 200, 403]),
    ("GET",    "/build/{job}/log/stream",              "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 403]),
    ("POST",   "/build/{job}/cancel",                  "own",     [401, 401, 403, 403, 200, 200, 200, 200, 200, 200, 403]),
    ("POST",   "/build/{job}/cancel",                  "other",   [401, 401, 403, 403, 404, 200, 404, 200, 200, 200, 403]),
    ("POST",   "/build/{job}/cancel",                  "missing", [401, 401, 403, 403, 404, 404, 404, 404, 404, 404, 403]),
    ("POST",   "/pgo/profiles/{job}",                  "own",     [401, 401, 403, 403, 400, 400, 400, 400, 400, 400, 403]),
    ("POST",   "/pgo/profiles/{job}",                  "other",   [401, 401, 403, 403, 404, 404, 404, 404, 404, 404, 403]),
    ("POST",   "/pgo/profiles/{job}",                  "missing", [401, 401, 403, 403, 404, 404, 404, 404, 404, 404, 403]),
    ("GET",    "/pgo/profiles/{job}/merged.profdata",  "own",     [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 403]),
    ("GET",    "/pgo/profiles/{job}/merged.profdata",  "other",   [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 403]),
    ("GET",    "/pgo/profiles/{job}/merged.profdata",  "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 403]),
    ("POST",   "/webhooks",                            "",        [401, 401, 403, 403, 422, 422, 422, 422, 422, 422, 403]),
    ("GET",    "/webhooks",                            "",        [401, 401, 403, 200, 200, 200, 200, 200, 200, 200, 403]),
    ("DELETE", "/webhooks/{hook}",                     "own",     [401, 401, 403, 204, 204, 204, 204, 204, 204, 204, 403]),
    ("DELETE", "/webhooks/{hook}",                     "other",   [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 403]),
    ("DELETE", "/webhooks/{hook}",                     "missing", [401, 401, 403, 404, 404, 404, 404, 404, 404, 404, 403]),
    ("GET",    "/tokens",                              "",        [401, 401, 403, 403, 403, 200, 403, 200, 200, 200, 403]),
    ("DELETE", "/tokens/{id}",                         "other",   [401, 401, 403, 403, 403, 204, 403, 204, 204, 204, 403]),
    ("DELETE", "/tokens/{id}",                         "missing", [401, 401, 403, 403, 403, 404, 403, 404, 404, 404, 403]),
    ("POST",   "/tokens/{id}/restore",                 "other",   [401, 401, 403, 403, 403, 204, 403, 204, 204, 204, 403]),
    ("POST",   "/tokens/{id}/restore",                 "missing", [401, 401, 403, 403, 403, 404, 403, 404, 404, 404, 403]),
    ("POST",   "/install-codes",                       "",        [401, 401, 403, 403, 201, 201, 403, 403, 201, 403, 403]),
    ("GET",    "/install-codes",                       "",        [401, 401, 403, 200, 200, 200, 403, 403, 200, 403, 403]),
    ("DELETE", "/install-codes/{code}",                "own",     [401, 401, 403, 204, 204, 204, 403, 403, 204, 403, 403]),
    ("DELETE", "/install-codes/{code}",                "other",   [401, 401, 403, 404, 404, 404, 403, 403, 404, 403, 403]),
    ("DELETE", "/install-codes/{code}",                "missing", [401, 401, 403, 404, 404, 404, 403, 403, 404, 403, 403]),
];

struct Shared {
    idp: Idp,
    key: TestKey,
    auth: Arc<crate::oidc::OidcVerifier>,
}

async fn shared() -> Shared {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let mut cfg = idp.cfg();
    // One more program of people than the two built-in ones.
    cfg.allowed_clients.push("gui".into());
    let auth = Arc::new(crate::oidc::OidcVerifier::new(cfg));
    Shared { idp, key, auth }
}

impl Shared {
    fn jwt(&self, sub: &str, azp: &str, roles: &[&str]) -> String {
        let c = with(&with(&self.idp.claims(roles), "sub", json!(sub)), "preferred_username", json!(sub));
        self.key.mint(&with(&c, "azp", json!(azp)))
    }
    fn bearer(&self, caller: &str) -> Option<String> {
        Some(match caller {
            "none" => return None,
            "garbage" => "not-a-token".into(),
            "norole" => self.jwt("u-none", "koval-cli", &[]),
            "read" => self.jwt("u-read", "koval-cli", &["koval-read"]),
            "build" => self.jwt("u-build", "koval-panel", &["koval-build"]),
            "admin" => self.jwt("u-admin", "koval-cli", &["koval-admin"]),
            "svc-build" => self.jwt("u-svcb", "ci-bot", &["koval-build"]),
            "svc-admin" => self.jwt("u-svca", "ci-bot", &["koval-admin"]),
            "gui-admin" => self.jwt("u-gui", "gui", &["koval-admin"]),
            "glass" => GLASS.into(),
            "pass" => return Some(String::new()), // made per world
            other => panic!("{other}"),
        })
    }
}

/// A fresh server for one cell.
struct World {
    state: AppState,
    _queue: tokio::sync::mpsc::Receiver<Job>,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn world(shared: &Shared) -> World {
    let (queue, receiver) = JobQueue::new(16);
    let dir = std::env::temp_dir().join(format!("koval_rights_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = db::init_db(":memory:").unwrap();
    let hash = crate::auth::hash_token_fast(GLASS);
    let prefix = crate::auth::lookup_prefix(GLASS);
    db::insert_break_glass(&conn, &hash, &prefix, &crate::clock::now_stored(), "9999-01-01T00:00:00+00:00").unwrap();
    let state = AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: dir.clone(),
        rate_limit_limit: 1000,
        auth: crate::auth::AuthSettings { oidc: shared.auth.clone(), signin: Default::default() },
        streams: Default::default(),
        plans: Default::default(),
    };
    World { state, _queue: receiver, dir }
}

struct Answer {
    status: u16,
    body: String,
}

async fn send(w: &World, method: &str, uri: &str, bearer: Option<&str>, kind: &str, body: String) -> Answer {
    let mut req = Request::builder().method(method).uri(uri).header("host", "localhost:3000");
    if let Some(b) = bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    if !kind.is_empty() {
        req = req.header("content-type", kind);
    }
    let res = crate::router(w.state.clone()).oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    // A log stream has no end; nothing here reads one.
    let body = if uri.ends_with("/stream") {
        String::new()
    } else {
        String::from_utf8_lossy(&axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap()).into_owned()
    };
    Answer { status, body }
}

/// The row of the caller, made by a first request as the server makes it.
async fn row_of(w: &World, shared: &Shared, caller: &str, bearer: &str) -> i64 {
    if caller == "glass" {
        return w.state.conn.lock().unwrap().query_row("SELECT id FROM tokens WHERE expires_at IS NOT NULL", [], |r| r.get(0)).unwrap();
    }
    let sub = match caller {
        "read" => "u-read",
        "build" => "u-build",
        "admin" => "u-admin",
        "svc-build" => "u-svcb",
        "svc-admin" => "u-svca",
        "gui-admin" => "u-gui",
        // No row of their own: something of the maker stands in for "own".
        _ => return person(w, shared, "maker").await,
    };
    assert_eq!(send(w, "GET", "/whoami", Some(bearer), "", String::new()).await.status, 200);
    db::principal_id_for_test(&w.state.conn.lock().unwrap(), sub)
}

/// The row of a builder who is not one of the callers.
async fn person(w: &World, shared: &Shared, sub: &str) -> i64 {
    let t = shared.jwt(sub, "koval-cli", &["koval-build"]);
    assert_eq!(send(w, "GET", "/whoami", Some(&t), "", String::new()).await.status, 200);
    db::principal_id_for_test(&w.state.conn.lock().unwrap(), sub)
}

/// A job of `owner` with everything a route may ask for.
fn job(w: &World, owner: i64, status: &str, job_type: &str) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let conn = w.state.conn.lock().unwrap();
    let now = crate::clock::now_stored();
    db::insert_job(&conn, &id, owner, PROJECT, "main", &Default::default(), &now, job_type, None).unwrap();
    conn.execute("UPDATE jobs SET status = ?2 WHERE id = ?1", [id.as_str(), status]).unwrap();
    let artifact = w.dir.join(format!("{id}.tar.gz"));
    std::fs::write(&artifact, b"x").unwrap();
    db::insert_artifact(&conn, &id, &artifact.to_string_lossy(), 1, "00").unwrap();
    std::fs::write(crate::worker::job_log_path(&w.dir, &id), b"line\n").unwrap();
    std::fs::write(crate::provenance::bundle_path(&w.dir, &id), b"{}").unwrap();
    let merged = w.dir.join(format!("{id}.profdata"));
    std::fs::write(&merged, b"x").unwrap();
    db::insert_pgo_profile(&conn, &id, &w.dir.to_string_lossy(), &now).unwrap();
    db::update_pgo_merged_path(&conn, &id, &merged.to_string_lossy()).unwrap();
    id
}

fn code_of(w: &World, owner: i64) -> (i64, String) {
    let conn = w.state.conn.lock().unwrap();
    let made = crate::passes::make(&conn, owner, PROJECT, "main", "127.0.0.1", crate::clock::unix_now()).unwrap();
    (made.id, made.code)
}

/// One cell: the status the server answers this caller on this route.
async fn cell(shared: &Shared, method: &str, path: &str, object: &str, caller: &str) -> Answer {
    let w = world(shared);
    let mut bearer = shared.bearer(caller);
    let mut own = 0;
    if !matches!(caller, "none" | "garbage" | "norole") {
        own = row_of(&w, shared, caller, bearer.as_deref().unwrap_or("")).await;
    }
    let mut pass_job = None;
    if caller == "pass" {
        let (id, code) = code_of(&w, own);
        let conn = w.state.conn.lock().unwrap();
        let got = crate::passes::exchange(&conn, &code, PROJECT, "main", "127.0.0.1", crate::clock::unix_now()).map_err(|e| e.0).unwrap();
        bearer = Some(got.pass);
        drop(conn);
        if object == "own" {
            let state = if path.ends_with("/cancel") { "queued" } else { "done" };
            let j = job(&w, own, state, "standard");
            crate::passes::bind(&w.state.conn.lock().unwrap(), id, Some(&j), Some("h")).unwrap();
            pass_job = Some(j);
        }
    }
    let owner = match object {
        "own" if own != 0 => own,
        _ => person(&w, shared, "other").await,
    };

    let mut uri = path.to_string();
    if uri.contains("{job}") {
        let id = match object {
            "missing" => MISSING.to_string(),
            _ => pass_job.clone().unwrap_or_else(|| {
                let state = if path.ends_with("/cancel") { "queued" } else { "done" };
                job(&w, owner, state, "standard")
            }),
        };
        uri = uri.replace("{job}", &id);
    }
    if uri.contains("{hook}") {
        let id = match object {
            "missing" => 999,
            _ => db::insert_webhook(&w.state.conn.lock().unwrap(), owner, "https://example.invalid/h", "s", "t").unwrap(),
        };
        uri = uri.replace("{hook}", &id.to_string());
    }
    if uri.contains("{code}") {
        let id = match object {
            "missing" => 999,
            _ => code_of(&w, owner).0,
        };
        uri = uri.replace("{code}", &id.to_string());
    }
    if uri.contains("{id}") {
        let id = match object {
            "missing" => 999,
            _ => person(&w, shared, "victim").await,
        };
        uri = uri.replace("{id}", &id.to_string());
    }

    let json_type = "application/json";
    let build = |phase: Value| {
        json!({"project": PROJECT, "ref": "main", "hardware": serde_json::from_str::<Value>(HARDWARE).unwrap(), "pgo_phase": phase}).to_string()
    };
    let (kind, body) = match (method, path) {
        ("POST", "/build") => (json_type, build(Value::Null)),
        ("POST", "/build?instrument") => (json_type, build(json!("instrument"))),
        ("POST", "/plan" | "/forge/install" | "/webhooks") => (json_type, "{}".to_string()),
        ("POST", "/install-codes") => (json_type, json!({"project": PROJECT, "ref": "main"}).to_string()),
        ("POST", "/install-pass") => (json_type, json!({"code": "AAAA-AAAA", "project": PROJECT, "ref": "main"}).to_string()),
        ("POST", "/pgo/profiles/{job}") => ("multipart/form-data; boundary=X", "--X--\r\n".to_string()),
        _ => ("", String::new()),
    };
    if path == "/build?instrument" {
        uri = "/build".into();
    }
    if path == "/forge/install" {
        uri = format!("/forge/install?project={PROJECT}&ref=main");
    }
    send(&w, method, &uri, bearer.as_deref(), kind, body).await
}

#[tokio::test]
async fn every_route_answers_every_caller_as_written() {
    let shared = shared().await;
    let mut wrong = Vec::new();
    for (method, path, object, expected) in MATRIX {
        for (caller, want) in CALLERS.iter().zip(expected) {
            let got = cell(&shared, method, path, object, caller).await;
            if got.status != *want {
                wrong.push(format!("{method} {path} [{object}] {caller}: {} instead of {want}: {}", got.status, got.body.chars().take(120).collect::<String>()));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cells differ:\n{}", wrong.len(), wrong.join("\n"));
}
