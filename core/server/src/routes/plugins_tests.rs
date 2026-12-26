//! The handlers behind a stand-in gate, until their rows are in the table.

use super::*;
use koval_plugin_format::manifest::Manifest;
use crate::queue::JobQueue;
use axum::body::Body;
use axum::http::Request;
use axum::routing::{get, post};
use axum::Router;
use std::sync::Mutex;
use tower::util::ServiceExt as _;

struct World {
    app: Router,
    conn: Arc<Mutex<rusqlite::Connection>>,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn world() -> World {
    let dir = std::env::temp_dir().join(format!("koval-plugin-routes-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = crate::db::init_db(":memory:").unwrap();
    crate::logbook::prepare(&conn).unwrap();
    conn.execute("INSERT INTO tokens (id, token_hash, name, created_at, is_active) VALUES (1, 'x', 'admin', '', 1)", []).unwrap();
    // One enabled plugin; what is inside is not looked at here.
    let manifest = b"{}".to_vec();
    let digest = Manifest::digest(&manifest);
    conn.execute(
        "INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, imported_at, changed_at) VALUES (?1, 'doctor', '0.1.0', 'scanner', 'p', ?2, ?2, 1, 'enabled', 0, 0)",
        rusqlite::params![digest, manifest],
    )
    .unwrap();
    for (job, uses) in [("with", true), ("without", false)] {
        conn.execute("INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES (?1, 1, 'p', 'r', '{}', 'done', '')", [job]).unwrap();
        if uses {
            conn.execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [job, &digest]).unwrap();
        }
        let file = dir.join(job);
        std::fs::write(&file, "program").unwrap();
        conn.execute("INSERT INTO artifacts (job_id, file_path, file_size, sha256) VALUES (?1, ?2, 7, 'x')", [job, file.to_str().unwrap()]).unwrap();
    }
    let conn = Arc::new(Mutex::new(conn));
    let (queue, _) = JobQueue::new(1);
    let state = AppState { conn: conn.clone(), queue: Arc::new(queue), artifacts_dir: dir.clone(), rate_limit_limit: 9, auth: Default::default(), streams: Default::default(), plans: Default::default() };
    let caller = Caller { id: 1, name: String::new(), kind: crate::rights::Kind::Person, client: String::new(), rights: Default::default(), others: false, until: None, pass: None };
    let app = Router::new()
        .route("/plugins", get(enabled_handler))
        .route("/admin/plugins", get(list_handler))
        .route("/admin/plugins/import", post(import_handler))
        .route("/admin/plugins/:digest", get(show_handler).delete(throw_away_handler))
        .route("/admin/plugins/:digest/disable", post(disable_handler))
        .route("/build/:id/status", get(crate::routes::status::status_handler))
        .route("/build/:id/binary", get(crate::routes::binary::binary_handler))
        .layer(Extension(caller))
        .layer(Extension(Arc::new(Store::open(&dir).unwrap())))
        .with_state(state);
    World { app, conn, dir }
}

impl World {
    async fn ask(&self, method: &str, uri: &str, body: &str) -> (u16, Value) {
        let request = Request::builder().method(method).uri(uri).body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

#[tokio::test]
async fn a_program_of_a_blocked_plugin_is_given_only_on_request() {
    let w = world();
    assert_eq!(w.ask("GET", "/build/with/binary", "").await.0, 200);
    w.conn.lock().unwrap().execute("UPDATE plugins SET state = 'blocked', blocked_at = 1, reason = 'stolen key'", []).unwrap();
    let (status, body) = w.ask("GET", "/build/with/binary", "").await;
    assert_eq!((status, &body["reason"], &body["plugins"][0]["reason"]), (409, &json!("blocked_plugin"), &json!("stolen key")));
    assert_eq!(w.ask("GET", "/build/with/status", "").await.1["blocked_plugins"][0]["id"], json!("doctor"));
    assert!(w.ask("GET", "/build/without/status", "").await.1.get("blocked_plugins").is_none());
    assert_eq!(w.ask("GET", "/build/with/binary?accept_blocked=1", "").await.0, 409);
    assert_eq!(w.ask("GET", "/build/with/binary?accept_blocked=true", "").await.0, 200);
    assert_eq!(w.ask("GET", "/build/without/binary", "").await.0, 200);
}

#[tokio::test]
async fn switching_off_and_what_is_refused() {
    let w = world();
    let digest = Manifest::digest(b"{}");
    let (_, list) = w.ask("GET", "/admin/plugins", "").await;
    assert_eq!((&list["plugins"][0]["state"], &list["policy"]["every_file_scanned"]), (&json!("enabled"), &json!(false)));
    assert_eq!(w.ask("DELETE", &format!("/admin/plugins/{digest}"), "").await.0, 409);
    assert_eq!(w.ask("POST", &format!("/admin/plugins/{digest}/disable"), "").await.0, 204);
    let (status, body) = w.ask("POST", &format!("/admin/plugins/{digest}/disable"), "").await;
    assert_eq!((status, &body["reason"]), (409, &json!("state")));
    assert!(body["text"]["pl"].as_str().unwrap().len() > 3 && body["text"]["pl"] != body["text"]["en"]);
    assert_eq!(w.ask("GET", "/plugins", "").await, (200, json!({"schema": 1, "plugins": []})));
    assert_eq!(w.ask("POST", "/admin/plugins/sha384:0/disable", "").await.0, 404);
    assert_eq!(w.ask("POST", "/admin/plugins/import", r#"{"path": "/etc/passwd"}"#).await.0, 422);
}

/// Its manifest is `{}`, which no rule of today lets pass.
#[tokio::test]
async fn an_unreadable_record_is_shown_as_what_it_is() {
    let w = world();
    let digest = Manifest::digest(b"{}");
    let (status, list) = w.ask("GET", "/plugins", "").await;
    assert_eq!((status, &list["plugins"][0]["id"], &list["plugins"][0]["unreadable"]), (200, &json!("doctor"), &json!(true)), "{list}");
    let (status, one) = w.ask("GET", &format!("/admin/plugins/{digest}"), "").await;
    assert_eq!((status, &one["plugin"]["version"], &one["manifest"], &one["unreadable"]), (200, &json!("0.1.0"), &Value::Null, &json!(true)), "{one}");
    w.conn.lock().unwrap().execute("INSERT INTO plugin_publishers (one, held) VALUES (1, x'00')", []).unwrap();
    let (status, all) = w.ask("GET", "/admin/plugins", "").await;
    assert_eq!((status, &all["publishers"], all["plugins"].as_array().map(Vec::len)), (200, &Value::Null, Some(1)), "{all}");
}
