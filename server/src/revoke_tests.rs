//! API tests of `DELETE /tokens/{id}` and `POST /tokens/{id}/restore`: what
//! happens to the principal's jobs and webhooks.

use crate::queue::{Job, JobQueue};
use crate::routes::{self, AppState};
use crate::{auth, db, live, recovery, worker};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    routing::{delete, post},
    Router,
};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::util::ServiceExt;

const ENDED: &str = "KV-C0001: cancelled: the account that asked for it is not active";

struct T {
    app: Router,
    conn: Arc<Mutex<Connection>>,
    dir: PathBuf,
    alice: i64,
    bob: i64,
}

impl Drop for T {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn setup() -> T {
    let conn = db::init_db(":memory:").unwrap();
    let ts = crate::clock::now_stored();
    let alice = auth::store_token(&conn, "alice_bearer", "Alice", &ts, false).unwrap();
    let bob = auth::store_token(&conn, "bob_bearer", "Bob", &ts, false).unwrap();
    auth::store_token(&conn, "admin_bearer", "Admin", &ts, true).unwrap();
    let dir = std::env::temp_dir().join(format!("koval_revoke_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = Arc::new(Mutex::new(conn));
    let (queue, _rx) = JobQueue::new(5);
    let state = AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: dir.clone(),
        rate_limit_limit: 100,
        auth: Default::default(),
        streams: Default::default(),
        plans: Default::default(),
    };
    let app = Router::new()
        .route("/tokens/:id", delete(routes::tokens::delete_token_handler))
        .route("/tokens/:id/restore", post(routes::tokens::restore_token_handler))
        .with_state(state);
    T { app, conn, dir, alice, bob }
}

async fn admin(t: &T, method: &str, uri: String) -> StatusCode {
    let req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, "Bearer admin_bearer").body(Body::empty()).unwrap();
    t.app.clone().oneshot(req).await.unwrap().status()
}

/// A queued job stored the way the routes store it.
fn queued(t: &T, owner: i64, project: &str) -> Job {
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        token_id: owner,
        project: project.into(),
        git_ref: "main".into(),
        hardware: Default::default(),
        binary: None,
        package: None,
        target: None,
        job_type: "standard".into(),
        pgo_source_job_id: None,
        cmake_args: None,
        options: Default::default(),
    };
    let conn = t.conn.lock().unwrap();
    db::insert_job(&conn, &job.id, owner, &job.project, &job.git_ref, &job.hardware, &crate::clock::now_stored(), "standard", None).unwrap();
    db::set_job_request(&conn, &job).unwrap();
    job
}

fn hook(t: &T, owner: i64) {
    db::insert_webhook(&t.conn.lock().unwrap(), owner, "https://example.invalid/hook", &"s".repeat(32), &crate::clock::now_stored()).unwrap();
}

/// `(status, error_msg)` of a job.
fn state_of(t: &T, id: &str) -> (String, Option<String>) {
    t.conn.lock().unwrap().query_row("SELECT status, error_msg FROM jobs WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

fn hooks_of(t: &T, owner: i64) -> (usize, usize) {
    let conn = t.conn.lock().unwrap();
    (db::get_webhooks_for_token(&conn, owner).unwrap().len(), db::get_webhooks_delivery_info(&conn, owner).unwrap().len())
}

fn ended() -> (String, Option<String>) {
    ("cancelled".into(), Some(ENDED.into()))
}

#[tokio::test]
async fn revoking_ends_waiting_and_running_work_and_stops_webhooks() {
    let t = setup();
    // A server that never answers keeps the running job in its `git fetch`.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let project = format!("https://{}/p", silent.local_addr().unwrap());
    crate::source::test_fixtures::allow(&project);
    let running = queued(&t, t.alice, &project);
    let running_id = running.id.clone();
    let (conn, dir) = (t.conn.clone(), t.dir.clone());
    let build = tokio::task::spawn_blocking(move || worker::process_job(&conn, running, &dir).unwrap());
    let _held = tokio::time::timeout(Duration::from_secs(30), silent.accept()).await.expect("git connects").unwrap();
    let first = queued(&t, t.alice, "https://example.invalid/first");
    let second = queued(&t, t.alice, "https://example.invalid/second");
    let other = queued(&t, t.bob, "https://example.invalid/other");
    hook(&t, t.alice);
    hook(&t, t.bob);

    assert_eq!(admin(&t, "DELETE", format!("/tokens/{}", t.alice)).await, StatusCode::NO_CONTENT);
    assert_eq!(state_of(&t, &first.id), ended());
    assert_eq!(state_of(&t, &second.id), ended());
    assert_eq!(hooks_of(&t, t.alice), (0, 0));
    tokio::time::timeout(Duration::from_secs(10), build).await.expect("the running job stops").unwrap();
    assert_eq!(state_of(&t, &running_id), ended());
    // What belongs to another principal stays.
    assert_eq!(state_of(&t, &other.id), ("queued".into(), None));
    assert_eq!(hooks_of(&t, t.bob), (1, 1));

    // After a restart only the other principal's job comes back, also when
    // the revoked one was restored before it.
    for _ in 0..2 {
        let r = recovery::recover(&t.conn.lock().unwrap()).unwrap();
        assert_eq!(r.backlog.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), vec![other.id.as_str()]);
        assert!(r.notices.is_empty());
        t.conn.lock().unwrap().execute("UPDATE tokens SET is_active = 1 WHERE id = ?1", [t.alice]).unwrap();
    }
}

#[tokio::test]
async fn a_job_of_a_revoked_principal_does_not_start() {
    let t = setup();
    db::revoke_token(&t.conn.lock().unwrap(), t.alice).unwrap();
    let late = queued(&t, t.alice, "https://example.invalid/late");
    let id = late.id.clone();
    let (conn, dir) = (t.conn.clone(), t.dir.clone());
    tokio::task::spawn_blocking(move || worker::process_job_with(&conn, late, &dir, || panic!("the job must not get this far")).unwrap())
        .await
        .unwrap();
    assert_eq!(state_of(&t, &id), ended());
    let started: Option<String> = t.conn.lock().unwrap().query_row("SELECT started_at FROM jobs WHERE id = ?1", [&id], |r| r.get(0)).unwrap();
    assert_eq!(started, None);
}

#[tokio::test]
async fn a_restart_ends_a_revoked_running_job_as_cancelled() {
    let t = setup();
    let job = queued(&t, t.alice, "https://example.invalid/running");
    db::start_job(&t.conn.lock().unwrap(), &job.id, &crate::clock::now_stored()).unwrap();
    // The worker is still stopping the job when the server goes away.
    let _registration = live::register(&job.id);
    assert_eq!(admin(&t, "DELETE", format!("/tokens/{}", t.alice)).await, StatusCode::NO_CONTENT);
    // The reason holds also if the principal is active again by then.
    t.conn.lock().unwrap().execute("UPDATE tokens SET is_active = 1 WHERE id = ?1", [t.alice]).unwrap();
    recovery::recover(&t.conn.lock().unwrap()).unwrap();
    assert_eq!(state_of(&t, &job.id), ended());
}

#[tokio::test]
async fn webhooks_are_delivered_for_active_principals_only() {
    let t = setup();
    hook(&t, t.alice);
    t.conn.lock().unwrap().execute("UPDATE tokens SET is_active = 0 WHERE id = ?1", [t.alice]).unwrap();
    assert_eq!(hooks_of(&t, t.alice).1, 0);
}

#[tokio::test]
async fn restoring_brings_back_no_jobs_and_no_webhooks() {
    let t = setup();
    let user = db::upsert_oidc_principal(&t.conn.lock().unwrap(), "sub-1", "oidc$x", "oidc:u", &crate::clock::now_stored(), false).unwrap().id;
    let job = queued(&t, user, "https://example.invalid/p");
    hook(&t, user);
    assert_eq!(admin(&t, "DELETE", format!("/tokens/{user}")).await, StatusCode::NO_CONTENT);
    // A row that reached the database after the revocation.
    let late = queued(&t, user, "https://example.invalid/late");
    hook(&t, user);
    assert_eq!(admin(&t, "POST", format!("/tokens/{user}/restore")).await, StatusCode::NO_CONTENT);
    assert_eq!(state_of(&t, &job.id), ended());
    assert_eq!(state_of(&t, &late.id), ended());
    assert_eq!(hooks_of(&t, user), (0, 0));
    // New work and new webhooks are ordinary ones.
    let new = queued(&t, user, "https://example.invalid/new");
    hook(&t, user);
    assert_eq!(state_of(&t, &new.id), ("queued".into(), None));
    assert_eq!(hooks_of(&t, user), (1, 1));
    // Restoring an active principal changes nothing.
    assert_eq!(admin(&t, "POST", format!("/tokens/{user}/restore")).await, StatusCode::NO_CONTENT);
    assert_eq!(state_of(&t, &new.id), ("queued".into(), None));
    assert_eq!(hooks_of(&t, user), (1, 1));
}
