//! API tests of `GET /build/:id/log/stream` and `POST /build/:id/cancel`.

use crate::queue::JobQueue;
use crate::routes::{self, AppState};
use crate::{auth, db, live};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    routing::{get, post},
    Router,
};
use futures_util::StreamExt;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tower::util::ServiceExt;

struct T {
    app: Router,
    conn: Arc<Mutex<rusqlite::Connection>>,
    dir: PathBuf,
    alice: i64,
    streams: Arc<live::StreamSlots>,
}

fn setup(rate: usize, streams: live::StreamSlots) -> T {
    let conn = db::init_db(":memory:").unwrap();
    let ts = chrono::Utc::now().to_rfc3339();
    let alice = db::insert_token(&conn, &auth::hash_token("alice_bearer").unwrap(), "Alice", &ts).unwrap();
    db::insert_token(&conn, &auth::hash_token("bob_bearer").unwrap(), "Bob", &ts).unwrap();
    db::insert_token_ex(&conn, &auth::hash_token("admin_bearer").unwrap(), "Admin", &ts, None, true).unwrap();
    let dir = std::env::temp_dir().join(format!("koval_stream_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = Arc::new(Mutex::new(conn));
    let streams = Arc::new(streams);
    let (queue, _rx) = JobQueue::new(5);
    let state = AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: dir.clone(),
        rate_limit_limit: rate,
        auth: Default::default(),
        streams: streams.clone(),
    };
    let app = Router::new()
        .route("/build/:id/log", get(routes::log::log_handler))
        .route("/build/:id/log/stream", get(routes::log::log_stream_handler))
        .route("/build/:id/cancel", post(routes::cancel::cancel_handler))
        .route("/jobs", get(routes::jobs::list_jobs_handler))
        .with_state(state);
    T { app, conn, dir, alice, streams }
}

fn new_job(t: &T, status: &str) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let conn = t.conn.lock().unwrap();
    let ts = chrono::Utc::now().to_rfc3339();
    db::insert_job(&conn, &id, t.alice, "https://example.com/a", "main", &Default::default(), &ts, "standard", None).unwrap();
    if status != "queued" {
        db::update_job_status(&conn, &id, status, Some(&ts), None, None).unwrap();
    }
    id
}

fn req(method: &str, uri: &str, bearer: Option<&str>, last_id: Option<u64>) -> Request<Body> {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(t) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(n) = last_id {
        b = b.header("last-event-id", n.to_string());
    }
    b.body(Body::empty()).unwrap()
}

async fn call(t: &T, method: &str, uri: &str, bearer: Option<&str>) -> (StatusCode, Value) {
    let res = t.app.clone().oneshot(req(method, uri, bearer, None)).await.unwrap();
    let s = res.status();
    let b = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

#[derive(Debug)]
struct Ev {
    name: String,
    id: Option<String>,
    data: Value,
}

/// Reads SSE events from a response body (keep-alive comments skipped).
struct Sse {
    body: axum::body::BodyDataStream,
    buf: String,
}

impl Sse {
    async fn next(&mut self) -> Option<Ev> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let (mut name, mut id, mut data) = (String::from("message"), None, String::new());
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        name = v.trim().to_string();
                    } else if let Some(v) = line.strip_prefix("id:") {
                        id = Some(v.trim().to_string());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.trim_start());
                    }
                }
                if data.is_empty() {
                    continue;
                }
                return Some(Ev { name, id, data: serde_json::from_str(&data).unwrap() });
            }
            match tokio::time::timeout(Duration::from_secs(10), self.body.next()).await {
                Ok(Some(Ok(c))) => self.buf.push_str(&String::from_utf8_lossy(&c)),
                Ok(_) => return None,
                Err(_) => panic!("stream silent for 10 s; buffered: {:?}", self.buf),
            }
        }
    }

    /// Events up to and including `end`.
    async fn all(&mut self) -> Vec<Ev> {
        let mut v = Vec::new();
        while let Some(e) = self.next().await {
            let end = e.name == "end";
            v.push(e);
            if end {
                break;
            }
        }
        v
    }
}

async fn open(t: &T, job: &str, bearer: &str, last_id: Option<u64>) -> (StatusCode, Option<Sse>) {
    let res = t.app.clone().oneshot(req("GET", &format!("/build/{job}/log/stream"), Some(bearer), last_id)).await.unwrap();
    let s = res.status();
    if s != StatusCode::OK {
        return (s, None);
    }
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
    (s, Some(Sse { body: res.into_body().into_data_stream(), buf: String::new() }))
}

fn lines_of(evs: &[Ev]) -> Vec<String> {
    evs.iter().filter(|e| e.name == "log").flat_map(|e| e.data["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string())).collect()
}

#[tokio::test]
async fn stream_and_cancel_check_ownership() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    let job = new_job(&t, "done");
    // Others get the same 404 as for a missing job.
    let missing = uuid::Uuid::new_v4().to_string();
    for j in [&job, &missing] {
        let (s, _) = open(&t, j, "bob_bearer", None).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        let (s, v) = call(&t, "POST", &format!("/build/{j}/cancel"), Some("bob_bearer")).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        assert_eq!(v["code"], "KV-N0001");
    }
    assert_eq!(open(&t, &job, "nope", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&t, "POST", &format!("/build/{job}/cancel"), None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(open(&t, "../../etc/passwd", "alice_bearer", None).await.0, StatusCode::NOT_FOUND);
    // The owner and an administrator may.
    assert_eq!(open(&t, &job, "alice_bearer", None).await.0, StatusCode::OK);
    assert_eq!(open(&t, &job, "admin_bearer", None).await.0, StatusCode::OK);
    let q = new_job(&t, "queued");
    assert_eq!(call(&t, "POST", &format!("/build/{q}/cancel"), Some("admin_bearer")).await.0, StatusCode::OK);
}

#[tokio::test]
async fn finished_job_replays_its_log_then_ends_and_resumes() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    let job = new_job(&t, "building");
    db::finish_job(&t.conn.lock().unwrap(), &job, "failed", "t", Some("x")).unwrap();
    let mut log = String::new();
    for i in 1..=2000 {
        log.push_str(&format!("line {i} \x1b[31mred\x1b[0m\n"));
    }
    log.push_str("evil\x1b]0;title\x07\r\nno newline at the end");
    std::fs::write(crate::worker::job_log_path(&t.dir, &job), &log).unwrap();

    let (_, s) = open(&t, &job, "alice_bearer", None).await;
    let evs = s.unwrap().all().await;
    assert_eq!(evs.first().unwrap().name, "status");
    assert_eq!(evs.first().unwrap().data["status"], "failed");
    let end = evs.last().unwrap();
    assert_eq!((end.name.as_str(), end.data["status"].as_str()), ("end", Some("failed")));
    let lines = lines_of(&evs);
    assert_eq!(lines.len(), 2002);
    assert_eq!(lines[0], "line 1 red");
    assert_eq!(lines[2000], "evil");
    assert_eq!(lines[2001], "no newline at the end");
    // ids are line numbers; seq is the last line of the batch.
    let logs: Vec<&Ev> = evs.iter().filter(|e| e.name == "log").collect();
    assert!(logs.len() >= 2, "a long log comes in several events");
    for e in &logs {
        let (seq, first, n) = (e.data["seq"].as_u64().unwrap(), e.data["first"].as_u64().unwrap(), e.data["lines"].as_array().unwrap().len() as u64);
        assert_eq!(seq, first + n - 1);
        assert_eq!(e.id.as_deref(), Some(seq.to_string().as_str()));
    }
    // Last-Event-ID resumes after that line.
    let (_, s) = open(&t, &job, "alice_bearer", Some(1500)).await;
    let evs = s.unwrap().all().await;
    let lines = lines_of(&evs);
    assert_eq!(lines.len(), 502);
    assert_eq!(lines[0], "line 1501 red");
    assert_eq!(evs.iter().find(|e| e.name == "log").unwrap().data["first"], 1501);
    // A finished job without a log: status and end only.
    let j2 = new_job(&t, "queued");
    call(&t, "POST", &format!("/build/{j2}/cancel"), Some("alice_bearer")).await;
    let evs = open(&t, &j2, "alice_bearer", None).await.1.unwrap().all().await;
    let names: Vec<&str> = evs.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["status", "end"]);
    assert_eq!(evs[1].data["status"], "cancelled");
}

#[tokio::test]
async fn live_job_streams_lines_status_and_end() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    let job = new_job(&t, "queued");
    let (_, s) = open(&t, &job, "alice_bearer", None).await;
    let mut s = s.unwrap();
    let e = s.next().await.unwrap();
    assert_eq!((e.name.as_str(), e.data["status"].as_str()), ("status", Some("queued")));

    // The worker starts it (on another thread, as in production).
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let conn = t.conn.clone();
    let id = job.clone();
    let worker = std::thread::spawn(move || {
        let reg = live::register(&id);
        db::start_job(&conn.lock().unwrap(), &id, "t").unwrap();
        reg.live().set_phase("build");
        reg.live().push_bytes(b"compiling \x1b[1mfoo\x1b[0m\npart");
        reg.live().push_bytes(b"ial\n");
        rx.recv().unwrap();
        reg.live().push_bytes(b"last line\n");
        db::finish_job(&conn.lock().unwrap(), &id, "done", "t", None).unwrap();
        drop(reg);
    });
    let mut got = Vec::new();
    while got.iter().filter(|e: &&Ev| e.name == "log").flat_map(|e| e.data["lines"].as_array().unwrap().clone()).count() < 2 {
        got.push(s.next().await.unwrap());
    }
    assert!(got.iter().any(|e| e.name == "status" && e.data["status"] == "building" && e.data["phase"] == "build"), "{got:?}");
    assert_eq!(lines_of(&got), vec!["compiling foo", "partial"]);
    tx.send(()).unwrap();
    let rest = s.all().await;
    worker.join().unwrap();
    assert_eq!(lines_of(&rest), vec!["last line"]);
    assert_eq!(rest.iter().find(|e| e.name == "log").unwrap().data["seq"], 3);
    let end = rest.last().unwrap();
    assert_eq!((end.name.as_str(), end.data["status"].as_str()), ("end", Some("done")));
    assert!(s.next().await.is_none(), "the server closes after end");
}

#[tokio::test]
async fn slow_client_never_slows_the_build_and_gets_a_gap() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    let job = new_job(&t, "building");
    let reg = live::register(&job);
    reg.live().push_bytes(b"first\n");
    // A client that connects and then reads nothing.
    let (_, s) = open(&t, &job, "alice_bearer", None).await;
    let mut s = s.unwrap();
    let start = Instant::now();
    let n = 200_000u64;
    for i in 0..n {
        reg.live().push_bytes(format!("build output line {i}\n").as_bytes());
    }
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "writer took {took:?}");
    // The reader now gets: status, a gap, then the newest lines.
    let mut gap = None;
    let mut last_seq = 0;
    while last_seq < n + 1 {
        let e = s.next().await.unwrap();
        match e.name.as_str() {
            "gap" => gap = Some((e.data["from"].as_u64().unwrap(), e.data["to"].as_u64().unwrap())),
            "log" => {
                if gap.is_none() {
                    assert_eq!(e.data["first"], 1, "before the gap only the oldest lines");
                }
                last_seq = e.data["seq"].as_u64().unwrap();
            }
            _ => {}
        }
    }
    let (from, to) = gap.expect("a gap event");
    assert!(from >= 1 && to > n - live::RING_MAX_LINES as u64 - 1, "{from}..{to}");
    eprintln!("slow client: {n} lines written in {took:?}; reader skipped lines {from}..={to}");
    drop(reg);
}

#[tokio::test]
async fn stream_limits_and_one_rate_limit_count_per_stream() {
    // Rate limit 3 per minute: one stream is one request, however long it runs.
    let t = setup(3, live::StreamSlots::new(2, 3));
    let job = new_job(&t, "building");
    let reg = live::register(&job);
    let (s1, a) = open(&t, &job, "alice_bearer", None).await;
    assert_eq!(s1, StatusCode::OK);
    let mut a = a.unwrap();
    for i in 0..50 {
        reg.live().push_line(format!("l{i}"));
        let _ = a.next().await;
    }
    let (s2, b) = open(&t, &job, "alice_bearer", None).await;
    assert_eq!(s2, StatusCode::OK, "many events did not use up the rate limit");
    assert_eq!(t.streams.count(t.alice), (2, 2));
    let (s3, _) = open(&t, &job, "alice_bearer", None).await;
    assert_eq!(s3, StatusCode::TOO_MANY_REQUESTS, "per-principal stream cap");
    drop(b);
    assert_eq!(t.streams.count(t.alice).0, 1, "a closed client frees its slot");
    drop(a);
    assert_eq!(t.streams.count(t.alice), (0, 0));
    drop(reg);
}

#[tokio::test]
async fn cancel_queued_job_never_starts_and_is_idempotent() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    let job = new_job(&t, "queued");
    let uri = format!("/build/{job}/cancel");
    let (s, v) = call(&t, "POST", &uri, Some("alice_bearer")).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("cancelled")));
    let (s, v) = call(&t, "POST", &uri, Some("alice_bearer")).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("cancelled")), "idempotent");
    // The worker pops it later: it must not start.
    let started = db::start_job(&t.conn.lock().unwrap(), &job, "t").unwrap();
    assert!(!started);
    let job_obj = crate::queue::Job {
        id: job.clone(),
        token_id: t.alice,
        project: "https://example.com/a".into(),
        git_ref: "main".into(),
        hardware: Default::default(),
        binary: None,
        package: None,
        target: None,
        job_type: "standard".into(),
        pgo_source_job_id: None,
        cmake_args: None,
    };
    let conn = t.conn.clone();
    let dir = t.dir.clone();
    tokio::task::spawn_blocking(move || crate::worker::process_job(&conn, job_obj, &dir).unwrap()).await.unwrap();
    let st = db::get_job_status(&t.conn.lock().unwrap(), &job).unwrap().unwrap();
    assert_eq!(st.status, "cancelled");
    assert!(st.started_at.is_none());
    assert_eq!(st.error_msg.as_deref(), Some(crate::worker::CANCELLED_MSG));
}

#[tokio::test]
async fn cancel_finished_job_is_a_clear_conflict() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    for status in ["done", "failed"] {
        let job = new_job(&t, "building");
        db::finish_job(&t.conn.lock().unwrap(), &job, status, "t", None).unwrap();
        let (s, v) = call(&t, "POST", &format!("/build/{job}/cancel"), Some("alice_bearer")).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(v["code"], "KV-C0002");
        assert!(v["message"].as_str().unwrap().contains(status));
    }
}

#[tokio::test]
async fn cancel_running_job_and_race_with_finish() {
    let t = setup(100, live::StreamSlots::new(4, 64));
    // Cancel first: the worker's commit fails, the job ends cancelled.
    let job = new_job(&t, "building");
    let reg = live::register(&job);
    let (s, v) = call(&t, "POST", &format!("/build/{job}/cancel"), Some("alice_bearer")).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::ACCEPTED, Some("cancelling")));
    assert_eq!(call(&t, "POST", &format!("/build/{job}/cancel"), Some("alice_bearer")).await.0, StatusCode::ACCEPTED);
    assert!(!reg.live().begin_commit(), "the cancel came first");
    drop(reg);
    // Finish first: after the commit point a cancel is refused, the job ends done.
    let job = new_job(&t, "building");
    let reg = live::register(&job);
    assert!(reg.live().begin_commit());
    let (s, v) = call(&t, "POST", &format!("/build/{job}/cancel"), Some("alice_bearer")).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("KV-C0002")));
    assert!(!reg.live().cancel_requested());
    drop(reg);
    // Many concurrent races: exactly one side wins each time.
    for _ in 0..200 {
        let job = new_job(&t, "building");
        let reg = live::register(&job);
        let l = reg.live().clone();
        let h = std::thread::spawn(move || l.begin_commit());
        let c = reg.live().request_cancel();
        let committed = h.join().unwrap();
        assert_ne!(committed, c == live::CancelOutcome::Requested, "exactly one wins");
        drop(reg);
    }
    // A building job no worker runs (server restarted): closed as cancelled.
    let job = new_job(&t, "building");
    let (s, v) = call(&t, "POST", &format!("/build/{job}/cancel"), Some("alice_bearer")).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("cancelled")));
}

#[test]
fn cancel_stops_a_running_command_quickly() {
    let job = uuid::Uuid::new_v4().to_string();
    let reg = live::register(&job);
    let l = reg.live().clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        l.request_cancel()
    });
    let start = Instant::now();
    let dir = std::env::temp_dir();
    let r = crate::worker::run_with_timeout("sleep", &["30"], &Default::default(), &dir, 60);
    assert_eq!(canceller.join().unwrap(), live::CancelOutcome::Requested);
    let e = r.expect_err("cancelled");
    assert_eq!(e.kind(), crate::worker::CANCELLED_KIND);
    assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
    // Once cancelled, no new command starts.
    assert!(crate::worker::run_with_timeout("true", &[], &Default::default(), &dir, 10).is_err());
    drop(reg);
    // Without a cancel, commands run as before (other thread, no job).
    assert!(crate::worker::run_with_timeout("true", &[], &Default::default(), &dir, 10).unwrap().status.success());
}

#[test]
fn stdout_sink_gets_output_while_the_command_runs() {
    let got = Arc::new(Mutex::new(Vec::<(Instant, usize)>::new()));
    let g = got.clone();
    let start = Instant::now();
    let out = crate::worker::run_with_timeout_ex(
        "sh",
        &["-c", "echo one; sleep 1; echo two"],
        &Default::default(),
        &std::env::temp_dir(),
        10,
        Some(Box::new(move |b: &[u8]| g.lock().unwrap().push((Instant::now(), b.len())))),
    )
    .unwrap();
    assert!(out.stdout.is_empty());
    let got = got.lock().unwrap();
    assert!(got.len() >= 2, "{got:?}");
    assert!(got[0].0.duration_since(start) < Duration::from_millis(800), "first line arrived before the command ended");
}

#[test]
fn old_database_is_migrated_to_allow_cancelled() {
    let dir = std::env::temp_dir().join(format!("koval_mig_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.db");
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, created_at TEXT NOT NULL, is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)));
             INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES ('h', 'n', 't', 1);
             CREATE TABLE jobs (id TEXT PRIMARY KEY, token_id INTEGER NOT NULL, project TEXT NOT NULL, git_ref TEXT NOT NULL, hardware_json TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('queued', 'building', 'done', 'failed')), queued_at TEXT NOT NULL, started_at TEXT, finished_at TEXT, error_msg TEXT,
                FOREIGN KEY(token_id) REFERENCES tokens(id));
             INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES ('j1', 1, 'p', 'main', '{}', 'done', 't0');
             INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES ('j2', 1, 'p', 'main', '{}', 'queued', 't1');
             CREATE TABLE artifacts (job_id TEXT PRIMARY KEY, file_path TEXT NOT NULL, file_size INTEGER NOT NULL, sha256 TEXT NOT NULL, FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE);
             INSERT INTO artifacts VALUES ('j1', '/a', 1, 'ab');
             CREATE TABLE build_cache (cache_key TEXT PRIMARY KEY, job_id TEXT NOT NULL, created_at TEXT NOT NULL, FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE);
             INSERT INTO build_cache VALUES ('k', 'j1', 't');",
        )
        .unwrap();
    }
    let conn = db::init_db(&path).unwrap();
    assert_eq!(db::get_job_status(&conn, "j1").unwrap().unwrap().status, "done");
    assert!(db::cancel_queued_job(&conn, "j2", "t2", "c").unwrap());
    assert_eq!(db::get_job_status(&conn, "j2").unwrap().unwrap().status, "cancelled");
    assert_eq!(db::get_artifact(&conn, "j1").unwrap().unwrap().2, "ab");
    assert_eq!(db::get_cache_entry(&conn, "k").unwrap().as_deref(), Some("j1"));
    // Foreign keys are on again and still point at the rebuilt table.
    assert!(conn.execute("INSERT INTO artifacts VALUES ('nope', '/b', 1, 'cd')", []).is_err());
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);
    drop(conn);
    // Opening again does nothing more.
    let conn = db::init_db(&path).unwrap();
    assert_eq!(db::get_job_status(&conn, "j2").unwrap().unwrap().status, "cancelled");
    std::fs::remove_dir_all(&dir).ok();
}
