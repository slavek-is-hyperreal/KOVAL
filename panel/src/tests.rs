//! The whole panel against a fake KOVAL and a fake OxiTerm on loopback.

use super::*;
use crate::view::Patch;
use axum::extract::Path;
use axum::routing::get;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

const APP_TOKEN: &str = "app-token-0123456789";
const ID: &str = "11111111-2222-3333-4444-555555555555";

#[derive(Default)]
struct World {
    status: Mutex<String>,
    has_stream: bool,
    /// State per OxiTerm session, as the pages would see it.
    screens: Mutex<HashMap<u64, Patch>>,
    gone: Mutex<Vec<u64>>,
    /// Everything the panel ever sent to OxiTerm.
    sent: Mutex<String>,
    cancels: Mutex<u32>,
}

type W = State<Arc<World>>;

fn user(h: &HeaderMap) -> Result<&'static str, axum::response::Response> {
    match h.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer secret-alice") => Ok("alice"),
        Some("Bearer secret-bob") => Ok("bob"),
        _ => Err((StatusCode::UNAUTHORIZED, Json(json!({"code": "KV-A0002", "message": "no"}))).into_response()),
    }
}

async fn listen(r: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    base
}

struct Rig {
    world: Arc<World>,
    events: String,
    http: reqwest::Client,
}

async fn rig(has_stream: bool) -> Rig {
    let world = Arc::new(World { status: Mutex::new("building".into()), has_stream, ..World::default() });
    let koval = Router::new()
        .route("/auth/config", get(|| async { Json(json!({"schema": 1, "mode": "legacy", "issuer": null, "audience": "a", "cli_client_id": "c"})) }))
        .route("/whoami", get(|h: HeaderMap| async move { user(&h).map(|u| Json(json!({"name": u}))) }))
        .route("/jobs", get(|State(w): W, h: HeaderMap| async move {
            user(&h).map(|u| Json(if u == "bob" { json!([]) } else {
                json!([{"id": ID, "project": "https://example.org/a/widget.git", "git_ref": "main", "status": *w.status.lock().unwrap(),
                        "queued_at": "2026-12-19T10:00:00Z", "started_at": "2026-12-19T10:00:01Z", "finished_at": null}])
            }))
        }))
        .route("/build/:id/status", get(|State(w): W, h: HeaderMap| async move {
            user(&h).map(|_| Json(json!({"status": *w.status.lock().unwrap(), "queued_at": "2026-12-19T10:00:00Z", "started_at": "2026-12-19T10:00:01Z",
                "finished_at": null, "error_msg": null, "position": null, "job_type": "standard"})))
        }))
        .route("/build/:id/log", get(|h: HeaderMap| async move { user(&h).map(|_| "polled \u{1b}[31mline\n") }))
        .route("/build/:id/log/stream", get(|State(w): W, h: HeaderMap| async move {
            if let Err(e) = user(&h) { return e; }
            if !w.has_stream { return StatusCode::NOT_FOUND.into_response(); }
            ([("content-type", "text/event-stream")], ": hi\n\nid: 1\nevent: log\ndata: {\"seq\":1,\"lines\":[\"first build\"]}\n\nid: 2-0\nevent: reset\ndata: {\"reason\":\"second_build\"}\n\nid: 2-1\nevent: log\ndata: {\"seq\":1,\"lines\":[\"streamed line\"]}\n\nevent: end\ndata: {\"status\":\"done\"}\n\n").into_response()
        }))
        .route("/build/:id/cancel", post(|State(w): W, h: HeaderMap| async move {
            if let Err(e) = user(&h) { return e; }
            *w.cancels.lock().unwrap() += 1;
            *w.status.lock().unwrap() = "cancelled".into();
            StatusCode::OK.into_response()
        }))
        .with_state(world.clone());
    let oxi = Router::new()
        .route("/sessions/:id/patch", post(|State(w): W, Path(id): Path<u64>, h: HeaderMap, body: String| async move {
            assert_eq!(h["authorization"], format!("Bearer {APP_TOKEN}"));
            if w.gone.lock().unwrap().contains(&id) { return StatusCode::NOT_FOUND; }
            w.sent.lock().unwrap().push_str(&body);
            w.screens.lock().unwrap().entry(id).or_default().extend(serde_json::from_str::<Patch>(&body).unwrap());
            StatusCode::OK
        }))
        .with_state(world.clone());
    let cfg = Config { client_id: "koval-panel".into(), client_secret: None };
    let panel = Panel::new(cfg, api::Koval::new(&listen(koval).await).unwrap(), api::Oxiterm::new(&listen(oxi).await, APP_TOKEN).unwrap());
    let events = listen(router(panel, APP_TOKEN.into())).await;
    Rig { world, events, http: reqwest::Client::new() }
}

impl Rig {
    /// A click; returns the session's state after the answer.
    async fn click(&self, session: u64, action: impl AsRef<str>, state: Value) -> Patch {
        let r = self.http.post(format!("{}/events", self.events)).bearer_auth(APP_TOKEN)
            .json(&json!({"action": action.as_ref(), "state": state, "session_id": session, "username": "guest", "auth_method": "Guest"})).send().await.unwrap();
        assert!(r.status().is_success(), "{}: {}", action.as_ref(), r.status());
        let body = r.text().await.unwrap();
        self.world.sent.lock().unwrap().push_str(&body);
        let mut all = self.world.screens.lock().unwrap();
        let s = all.entry(session).or_default();
        if !body.is_empty() {
            s.extend(serde_json::from_str::<Patch>(&body).unwrap());
        }
        s.clone()
    }

    async fn login(&self, session: u64, token: &str) -> Patch {
        assert_eq!(self.click(session, "login", json!({})).await["stage"], "token");
        self.click(session, "login_token", json!({"token_input": token})).await
    }

    async fn until(&self, session: u64, what: &str, ok: impl Fn(&Patch) -> bool) -> Patch {
        for _ in 0..100 {
            let s = self.world.screens.lock().unwrap().get(&session).cloned().unwrap_or_default();
            if ok(&s) { return s; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never seen: {what}; state {:?}", self.world.screens.lock().unwrap().get(&session));
    }
}

#[tokio::test]
async fn login_list_build_cancel_logout() {
    let r = rig(true).await;
    let s = r.login(1, "secret-alice").await;
    assert_eq!((&s["authed"], &s["screen"], &s["who"]), (&json!(true), &json!("builds"), &json!("alice")));
    assert_eq!((&s["builds"][0]["cells"][1], &s["builds"][0]["cells"][0]["t"]), (&json!("a/widget"), &json!("building")));
    assert_eq!(s["builds"].as_array().unwrap().len(), 1);
    assert_eq!(s["token_input"], "");

    r.click(1, format!("open_build:{ID}"), json!({})).await;
    let s = r.until(1, "streamed log", |s| s.get("log_text") == Some(&json!("streamed line"))).await;
    assert_eq!((&s["screen"], &s["cancel"], &s["d_st"]), (&json!("build"), &json!("ask"), &json!("building")));

    assert_eq!(r.click(1, "cancel", json!({})).await["cancel"], "sure");
    assert_eq!(*r.world.cancels.lock().unwrap(), 0, "the first click only asks");
    let s = r.click(1, "cancel_yes", json!({})).await;
    assert_eq!((&s["d_st"], &s["cancel"]), (&json!("cancelled"), &json!("")));
    assert_eq!(*r.world.cancels.lock().unwrap(), 1);

    let s = r.click(1, "logout", json!({})).await;
    assert_eq!((&s["authed"], &s["log_text"], &s["d_proj"], &s["builds"]), (&json!(false), &json!(""), &json!(""), &json!([])));
    assert_eq!(r.click(1, format!("open_build:{ID}"), json!({})).await["authed"], false);

    let sent = r.world.sent.lock().unwrap();
    assert!(!sent.contains("secret-alice"), "a token reached a state patch");
}

#[tokio::test]
async fn without_the_stream_endpoint_the_log_is_polled() {
    let r = rig(false).await;
    r.login(1, "secret-alice").await;
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    r.until(1, "polled log", |s| s.get("log_text") == Some(&json!("polled [31mline"))).await;
}

#[tokio::test]
async fn sessions_do_not_share_anything() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    for action in ["builds", "open_build:x", "cancel_yes", "refresh"] {
        assert_eq!(r.click(2, action, json!({})).await["authed"], false, "{action} in a session without login");
    }
    assert_eq!(r.login(3, "wrong").await["error"], "KOVAL does not know this token.");
    assert_eq!(r.click(3, "refresh", json!({})).await["authed"], false);
    let bob = r.login(2, "secret-bob").await;
    assert_eq!((&bob["builds"], &bob["no_jobs"]), (&json!([]), &json!(true)));
    r.click(2, format!("open_build:{ID}"), json!({})).await;
    assert_eq!(*r.world.cancels.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_closed_session_loses_its_login() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    r.world.gone.lock().unwrap().push(1);
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    r.world.gone.lock().unwrap().clear();
    assert_eq!(r.click(1, "refresh", json!({})).await["authed"], false);
}

#[tokio::test]
async fn events_need_the_shared_token() {
    let r = rig(true).await;
    for t in ["", "app-token-0123456780", "app-token"] {
        let a = r.http.post(format!("{}/events", r.events)).bearer_auth(t).json(&json!({"action": "login", "session_id": 1})).send().await.unwrap();
        assert_eq!(a.status(), 401);
    }
}
