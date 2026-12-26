//! API contract tests: uniform JSON error bodies, rate-limit buckets,
//! token revocation of unknown ids and `GET /admin/jobs`.

use crate::queue::JobQueue;
use crate::routes::AppState;
use crate::{auth, db};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::util::ServiceExt;

fn app(rate: usize) -> Router {
    let conn = db::init_db(":memory:").unwrap();
    let ts = crate::clock::now_stored();
    let alice = auth::store_token(&conn, "alice_bearer", "Alice", &ts, false).unwrap();
    let bob = auth::store_token(&conn, "bob_bearer", "Bob", &ts, false).unwrap();
    auth::store_token(&conn, "admin_bearer", "Admin", &ts, true).unwrap();
    let hw = schema::HardwareProfile { ..Default::default() };
    db::insert_job(&conn, "job-a", alice, "https://example.com/a", "main", &hw, &ts, "standard", None).unwrap();
    db::insert_job(&conn, "job-b", bob, "https://example.com/b", "main", &hw, &ts, "standard", None).unwrap();
    let (queue, _rx) = JobQueue::new(5);
    let state = AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: PathBuf::from("/tmp/artifacts"),
        rate_limit_limit: rate,
        auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
    };
    crate::router(state)
}

async fn call(app: &Router, method: &str, uri: &str, bearer: Option<&str>, body: &str) -> (StatusCode, Option<String>, Value) {
    let mut b = Request::builder().method(method).uri(uri).header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let res = app.clone().oneshot(b.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let status = res.status();
    let retry = res.headers().get(header::RETRY_AFTER).map(|v| v.to_str().unwrap().to_string());
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, retry, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn assert_err(v: &Value, code: &str) {
    assert_eq!(v["schema"], 1, "{v}");
    assert_eq!(v["code"], code, "{v}");
    assert!(v["message"].as_str().is_some_and(|m| !m.is_empty()), "{v}");
}

#[tokio::test]
async fn error_bodies_are_json_with_kv_codes() {
    let app = app(100);
    let (s, _, v) = call(&app, "GET", "/jobs", None, "").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_err(&v, "KV-A0002");
    let (s, _, v) = call(&app, "GET", "/jobs", Some("wrong"), "").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_err(&v, "KV-A0002");
    let (s, _, v) = call(&app, "GET", "/admin/tokens", Some("alice_bearer"), "").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_err(&v, "KV-A0003");
    let (s, _, v) = call(&app, "GET", "/build/nope/status", Some("alice_bearer"), "").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_err(&v, "KV-N0001");
    let (s, _, v) = call(&app, "GET", "/no/such/route", None, "").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_err(&v, "KV-N0001");
    let (s, _, v) = call(&app, "POST", "/build", Some("alice_bearer"), "not json").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_err(&v, "KV-U0004");
    let (s, _, v) = call(&app, "POST", "/build", Some("admin_bearer"), "{").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_err(&v, "KV-U0004");
}

/// Whatever is wrong with the body, the answer repeats nothing of it.
#[tokio::test]
async fn a_webhook_body_of_a_wrong_form_is_not_repeated() {
    let app = app(100);
    for body in [r#""marker-7315""#, r#"{"url":"https://example.com/h","secret":7315}"#, r#"{"url":7315,"secret":"x"}"#, r#"{"url":"https://example.com/h","secret":"marker-7315""#] {
        let (s, _, v) = call(&app, "POST", "/webhooks", Some("alice_bearer"), body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_err(&v, "KV-U0004");
        assert!(!v.to_string().contains("7315"), "{body}: {v}");
    }
}

#[tokio::test]
async fn bad_request_body_has_code() {
    let app = app(100);
    let body = r#"{"project":"https://example.com/r","git_ref":"main","target":"no-such-target","hardware":{}}"#;
    let (s, _, v) = call(&app, "POST", "/build", Some("alice_bearer"), body).await;
    // Either a schema or a target rejection: always a client error with a KV code.
    assert!(s == StatusCode::BAD_REQUEST || s == StatusCode::UNPROCESSABLE_ENTITY, "{s}");
    assert_err(&v, "KV-U0004");
}

#[tokio::test]
async fn rate_limit_is_429_json_with_retry_after() {
    let app = app(3);
    for _ in 0..3 {
        assert_eq!(call(&app, "GET", "/jobs", Some("alice_bearer"), "").await.0, StatusCode::OK);
    }
    let (s, retry, v) = call(&app, "GET", "/jobs", Some("alice_bearer"), "").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_err(&v, "KV-R0001");
    assert_eq!(retry.as_deref(), Some("5"));
}

#[tokio::test]
async fn status_polls_use_their_own_higher_bucket() {
    let app = app(3);
    // Far more polls than the general limit of 3 are fine (limit x 6 = 18)...
    for i in 0..18 {
        let (s, _, _) = call(&app, "GET", "/build/job-a/status", Some("alice_bearer"), "").await;
        assert_eq!(s, StatusCode::OK, "poll {i}");
    }
    // ...and then the poll bucket is exhausted...
    let (s, retry, v) = call(&app, "GET", "/build/job-a/status", Some("alice_bearer"), "").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_err(&v, "KV-R0001");
    assert!(retry.is_some());
    // ...while the general bucket is untouched.
    assert_eq!(call(&app, "GET", "/jobs", Some("alice_bearer"), "").await.0, StatusCode::OK);
    // Other routes still count against the general bucket only.
    for _ in 0..2 {
        assert_eq!(call(&app, "GET", "/jobs", Some("alice_bearer"), "").await.0, StatusCode::OK);
    }
    assert_eq!(call(&app, "GET", "/jobs", Some("alice_bearer"), "").await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn delete_unknown_token_is_404() {
    let app = app(100);
    let (s, _, v) = call(&app, "DELETE", "/admin/tokens/99999", Some("admin_bearer"), "").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_err(&v, "KV-N0001");
    // An existing row is still revoked with 204.
    let (s, _, _) = call(&app, "DELETE", "/admin/tokens/2", Some("admin_bearer"), "").await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn jobs_all_is_admin_only() {
    let app = app(100);
    let ids = |v: &Value| -> Vec<String> { v.as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap().to_string()).collect() };
    let (s, _, v) = call(&app, "GET", "/jobs", Some("alice_bearer"), "").await;
    assert_eq!((s, ids(&v)), (StatusCode::OK, vec!["job-a".to_string()]));
    // Admin default stays "own jobs" (the admin has none).
    let (s, _, v) = call(&app, "GET", "/jobs", Some("admin_bearer"), "").await;
    assert_eq!((s, ids(&v)), (StatusCode::OK, vec![]));
    let (s, _, v) = call(&app, "GET", "/admin/jobs", Some("admin_bearer"), "").await;
    assert_eq!(s, StatusCode::OK);
    let mut got = ids(&v);
    got.sort();
    assert_eq!(got, vec!["job-a".to_string(), "job-b".to_string()]);
    let (s, _, v) = call(&app, "GET", "/admin/jobs", Some("alice_bearer"), "").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_err(&v, "KV-A0003");
    // The question of an older client is not answered with something else.
    for who in ["alice_bearer", "admin_bearer"] {
        let (s, _, v) = call(&app, "GET", "/jobs?all=true", Some(who), "").await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    }
    // all=false is the default behaviour.
    let (s, _, v) = call(&app, "GET", "/jobs?all=false", Some("alice_bearer"), "").await;
    assert_eq!((s, ids(&v)), (StatusCode::OK, vec!["job-a".to_string()]));
}

#[tokio::test]
async fn forced_db_error_does_not_leak_internal_text() {
    let conn = db::init_db(":memory:").unwrap();
    let ts = crate::clock::now_stored();
    auth::store_token(&conn, "alice_bearer", "Alice", &ts, false).unwrap();
    conn.execute("DROP TABLE jobs", []).unwrap();
    let (queue, _rx) = JobQueue::new(5);
    let state = AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: PathBuf::from("/tmp/artifacts"),
        rate_limit_limit: 100,
        auth: Default::default(),
            streams: Default::default(),
            plans: Default::default(),
    };
    let app = crate::router(state);
    let (s, _, v) = call(&app, "GET", "/jobs", Some("alice_bearer"), "").await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert_err(&v, "KV-I0001");
    let m = v["message"].as_str().unwrap();
    assert!(m.starts_with("internal error (ref "), "{m}");
    assert!(!m.contains("no such table") && !m.contains("jobs") && !m.to_lowercase().contains("sql"), "{m}");
}

#[tokio::test]
async fn forbidden_message_has_no_code_prefix() {
    let app = app(100);
    let (_, _, v) = call(&app, "GET", "/admin/jobs", Some("alice_bearer"), "").await;
    assert!(!v["message"].as_str().unwrap().contains("KV-"), "{v}");
}
