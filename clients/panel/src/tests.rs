//! The whole panel against a fake KOVAL and a fake OxiTerm on loopback.

use super::*;
use crate::view::Patch;
use axum::extract::Path;
use axum::routing::get;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

#[path = "events_tests.rs"]
mod events;
#[path = "acts_tests.rs"]
mod acts;
#[path = "computers_tests.rs"]
mod computers;
#[path = "report_tests.rs"]
mod report;
#[path = "plugins_tests.rs"]
mod plugins;
#[path = "notices_tests.rs"]
mod notices;
#[path = "access_tests.rs"]
mod access;
#[path = "others_tests.rs"]
mod others;
#[path = "approve_tests.rs"]
mod approve;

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
    /// Calls of the webhook and token routes that reached KOVAL.
    calls: Mutex<Vec<String>>,
    hooks: Mutex<Vec<(i64, String)>>,
    /// Who approves the next login at the identity provider.
    who: Mutex<String>,
    /// Revoke and restore take this long.
    slow_ms: Mutex<u64>,
    /// Revoke and restore fail.
    fail_change: Mutex<bool>,
    /// An administrator with a computer is not blocked by a revoke.
    needs_act: Mutex<bool>,
    /// Alice has lost the admin role since the login.
    demoted: Mutex<bool>,
    /// OxiTerm refuses every push, which the panel logs.
    refuse_push: Mutex<bool>,
    /// The provider's login page and the address with the code, when not its own.
    pages: Mutex<Option<(String, Option<String>)>>,
    /// Requests to the identity provider.
    provider: Mutex<Vec<String>>,
    /// Access tokens have ended when they arrive, so every call needs a refresh.
    short_tokens: Mutex<bool>,
    /// A refresh takes this long.
    slow_refresh_ms: Mutex<u64>,
    /// The list and the status of a build come so late, as an error.
    late_builds_ms: Mutex<Option<u64>>,
    /// The id of the build in the list, when not [`ID`].
    job_id: Mutex<Option<String>>,
    /// Refreshes so far; the provider takes each refresh token once.
    refreshes: Mutex<u32>,
    /// Status and body of the next answers about the event log; without one, `events::usual`.
    log: Mutex<Vec<(u16, Value)>>,
    /// KOVAL cannot write its event log.
    log_down: Mutex<bool>,
    acts: acts::Acts,
    notices: notices::Notices,
    keyed: approve::Keyed,
    plugins: plugins::Plugins,
    access: access::Access,
    others: others::Others,
    /// More fields of the status of a build.
    status_more: Mutex<Value>,
}

type W = State<Arc<World>>;

fn user(h: &HeaderMap) -> Result<&'static str, axum::response::Response> {
    match h.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer secret-alice") => Ok("alice"),
        Some("Bearer secret-bob") => Ok("bob"),
        Some("Bearer secret-audrey") => Ok("audrey"),
        Some("Bearer secret-nora") => Ok("nora"),
        _ => Err((StatusCode::UNAUTHORIZED, Json(json!({"code": "KV-A0002", "message": "no"}))).into_response()),
    }
}

fn refuse(status: u16, code: &str, message: &str) -> axum::response::Response {
    (StatusCode::from_u16(status).unwrap(), Json(json!({"code": code, "message": message}))).into_response()
}

async fn late_error(w: &World) -> Result<(), axum::response::Response> {
    let Some(ms) = *w.late_builds_ms.lock().unwrap() else { return Ok(()) };
    tokio::time::sleep(Duration::from_millis(ms)).await;
    Err(refuse(500, "KV-I0001", "too late"))
}

/// Alice is the administrator; bob is not and has no build role.
fn admin(w: &World, h: &HeaderMap) -> Result<(), axum::response::Response> {
    if h.contains_key(koval_provenance::proof::HEADER) && approve::unknown(w, h) { return Err(acts::refusal(403, "part")); }
    match user(h)? {
        "alice" if !*w.demoted.lock().unwrap() => Ok(()),
        _ => Err(refuse(403, "KV-A0003", "Admin privileges required")),
    }
}

fn account_routes() -> Router<Arc<World>> {
    Router::new()
        .route("/install-codes", get(|h: HeaderMap| async move {
            user(&h).map(|_| Json(json!([{"id": 4, "state": "code", "project": "https://example.org/a/widget.git", "ref": "main",
                "made_at": 0, "made_from": "127.0.0.1", "expires_in": 540, "used_from": null, "job_id": null, "note": null}])))
        }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            user(&h).map(|_| {
                w.calls.lock().unwrap().push(format!("POST /install-codes {} {}", b["project"].as_str().unwrap(), b["ref"]));
                (StatusCode::CREATED, Json(json!({"id": 5, "code": "ABCD-EFGH", "expires_in": 600, "server": "https://koval.example",
                    "project": b["project"], "ref": "main", "command": "curl -fsS 'https://koval.example/install/p?ref=main' | sh"})))
            })
        }))
        .route("/install-codes/:id", axum::routing::delete(|State(w): W, Path(id): Path<i64>| async move {
            w.calls.lock().unwrap().push(format!("DELETE /install-codes/{id}"));
            StatusCode::NO_CONTENT
        }))
        .route("/webhooks", get(|State(w): W, h: HeaderMap| async move {
            user(&h).map(|_| {
                w.calls.lock().unwrap().push("GET /webhooks".into());
                let rows: Vec<Value> = w.hooks.lock().unwrap().iter().map(|(id, url)| json!({"id": id, "url": url, "created_at": "2026-12-20T10:00:00Z", "is_active": true})).collect();
                Json(rows)
            })
        }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            match user(&h) {
                Err(e) => e,
                Ok("bob") => refuse(403, "KV-A0003", "role missing"),
                Ok(_) => {
                    w.calls.lock().unwrap().push(format!("POST /webhooks {}", b["url"].as_str().unwrap()));
                    let secret = b["secret"].as_str().unwrap();
                    if secret.len() < 16 {
                        // a server that repeats what it was given
                        return refuse(400, "KV-U0004", &format!("secret {secret} is too short"));
                    }
                    let mut hooks = w.hooks.lock().unwrap();
                    let id = hooks.len() as i64 + 7;
                    hooks.push((id, b["url"].as_str().unwrap().into()));
                    (StatusCode::CREATED, Json(json!({"id": id}))).into_response()
                }
            }
        }))
        .route("/webhooks/:id", axum::routing::delete(|State(w): W, Path(id): Path<i64>, h: HeaderMap| async move {
            if let Err(e) = user(&h) { return e; }
            w.calls.lock().unwrap().push(format!("DELETE /webhooks/{id}"));
            w.hooks.lock().unwrap().retain(|x| x.0 != id);
            events::noted(&w, StatusCode::NO_CONTENT)
        }))
        .route("/admin/tokens", get(|State(w): W, h: HeaderMap| async move {
            w.calls.lock().unwrap().push("GET /admin/tokens".into());
            if let Err(e) = admin(&w, &h) { return e; }
            let carol = if *w.others.long_name.lock().unwrap() { "oidc:carol-with-a-name-of-forty-characters-xy" } else { "oidc:carol" };
            Json(json!([
                {"id": 1, "name": "break-glass", "created_at": "2026-12-01T10:00:00Z"},
                {"id": 2, "name": "oidc:ci-server", "created_at": "2026-12-02T10:00:00Z", "oidc": true},
                {"id": 3, "name": carol, "created_at": "2026-12-03T10:00:00Z", "oidc": true, "active": false},
            ])).into_response()
        }))
        .route("/admin/tokens/:id", axum::routing::delete(|State(w): W, Path(id): Path<i64>, h: HeaderMap| async move {
            w.calls.lock().unwrap().push(format!("DELETE /admin/tokens/{id}"));
            if let Err(e) = admin(&w, &h) { return e; }
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if *w.fail_change.lock().unwrap() { return refuse(500, "KV-I0001", "database is locked"); }
            // As core/server/src/routes/tokens.rs says it.
            if *w.needs_act.lock().unwrap() { return (StatusCode::CONFLICT, Json(json!({"schema": 1, "code": "KV-U0004", "reason": "admin_lock", "message": "Nothing was done: account 1234567 is an administrator with an added computer. A person approves that it is blocked: koval act ask admin.lock 1234567"}))).into_response(); }
            StatusCode::NO_CONTENT.into_response()
        }))
        .route("/admin/tokens/:id/restore", post(|State(w): W, Path(id): Path<i64>, h: HeaderMap| async move {
            w.calls.lock().unwrap().push(format!("POST /admin/tokens/{id}/restore"));
            if let Err(e) = admin(&w, &h) { return e; }
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if *w.fail_change.lock().unwrap() { return refuse(500, "KV-I0001", "database is locked"); }
            StatusCode::NO_CONTENT.into_response()
        }))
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

/// The identity provider: whoever `World::who` names approves the device
/// login at once, and their access token is `secret-<name>`.
fn provider_routes(base: String) -> Router<Arc<World>> {
    let doc = json!({"issuer": base, "token_endpoint": format!("{base}/token"),
        "device_authorization_endpoint": format!("{base}/device"), "revocation_endpoint": format!("{base}/revoke")});
    let page = format!("{base}/verify");
    Router::new()
        .route("/.well-known/openid-configuration", get(move |State(w): W| async move {
            w.provider.lock().unwrap().push("document".into());
            Json(doc)
        }))
        .route("/device", post(move |State(w): W| async move {
            w.provider.lock().unwrap().push("device".into());
            let who = w.who.lock().unwrap().clone();
            let (page, complete) = w.pages.lock().unwrap().clone().unwrap_or((page, None));
            Json(json!({"device_code": who, "user_code": "ABCD", "verification_uri": page, "verification_uri_complete": complete, "expires_in": 600, "interval": 1}))
        }))
        .route("/token", post(|State(w): W, body: String| async move {
            let field = |name: &str| body.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name)).map(|(_, v)| v.to_string());
            let expires = if *w.short_tokens.lock().unwrap() { 0 } else { 3600 };
            let answer = |who: &str, n: u32| Json(json!({"access_token": format!("secret-{who}"), "refresh_token": format!("rt{n}-{who}"), "expires_in": expires})).into_response();
            let Some(token) = field("refresh_token") else { return answer(&field("device_code").unwrap_or_default(), 0) };
            let ms = *w.slow_refresh_ms.lock().unwrap();
            // taken at once, answered later
            let n = {
                let mut n = w.refreshes.lock().unwrap();
                if !token.starts_with(&format!("rt{n}-")) {
                    return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
                }
                *n += 1;
                *n
            };
            tokio::time::sleep(Duration::from_millis(ms)).await;
            answer(token.split_once('-').unwrap().1, n)
        }))
        .route("/revoke", post(|State(w): W, body: String| async move {
            w.provider.lock().unwrap().push(format!("revoke {body}"));
            StatusCode::OK
        }))
}

async fn rig(has_stream: bool) -> Rig {
    rig_with(has_stream, |_| Config::new("koval-panel", None, "").unwrap()).await
}

/// `config` gets the address of the identity provider.
async fn rig_with(has_stream: bool, config: impl FnOnce(&str) -> Config) -> Rig {
    rig_of(has_stream, config, None).await
}

async fn rig_of(has_stream: bool, config: impl FnOnce(&str) -> Config, key: Option<Arc<dyn crate::panel::approve::PanelKey>>) -> Rig {
    let world = Arc::new(World { status: Mutex::new("building".into()), has_stream, ..World::default() });
    let provider = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", provider.local_addr().unwrap());
    let cfg = config(&issuer);
    let routes = provider_routes(issuer.clone()).with_state(world.clone());
    tokio::spawn(async move { axum::serve(provider, routes).await.unwrap() });
    let koval = Router::new()
        .route("/auth/config", get(move || async move { Json(json!({"schema": 1, "mode": "oidc", "issuer": issuer, "audience": "a", "cli_client_id": "c"})) }))
        .route("/whoami", get(|State(w): W, h: HeaderMap| async move {
            if let Some(no) = access::without_role(&w, &h) { return Err(no); }
            user(&h).map(|u| Json(json!({"name": u, "is_admin": u == "alice", "sub": u, "rights": if u == "bob" { json!({"job.read": "own"}) } else { if u == "alice" { json!({"audit.read": "all", "job.read": "all", "admin.lock": "all", "job.cancel": "all", "guard.allow": "all", "job.create": "own", "invite.write": "all", "notice.write": "own", "notice.lower": "own"}) } else { json!({"audit.read": "all", "job.read": "all"}) } }})))
        }))
        .route("/jobs", get(|State(w): W, h: HeaderMap| async move {
            late_error(&w).await?;
            user(&h).map(|u| (acts::told_of_root(&w, u), [notices::unseen(&w, u)], Json(if u == "bob" { json!([]) } else {
                json!([{"id": w.job_id.lock().unwrap().clone().unwrap_or(ID.into()), "project": "https://example.org/a/widget.git", "git_ref": "main", "status": *w.status.lock().unwrap(),
                        "queued_at": "2026-12-19T10:00:00Z", "started_at": "2026-12-19T10:00:01Z", "finished_at": null}])
            })))
        }))
        .route("/build/:id/status", get(|State(w): W, h: HeaderMap| async move {
            late_error(&w).await?;
            let more = w.status_more.lock().unwrap().clone();
            let with = |mut v: Value| { v.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default()); v };
            user(&h).map(|_| Json(with(json!({"status": *w.status.lock().unwrap(), "queued_at": "2026-12-19T10:00:00Z", "started_at": "2026-12-19T10:00:01Z",
                "finished_at": null, "error_msg": null, "position": null, "job_type": "standard"}))))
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
            events::noted(&w, StatusCode::OK)
        }))
        .route("/guard/status", get(|State(w): W, h: HeaderMap| async move {
            let (ms, fail) = (*w.slow_ms.lock().unwrap(), *w.fail_change.lock().unwrap());
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if fail { return Err(refuse(500, "KV-I0001", "the guard status is broken")); }
            user(&h).map(|_| Json(json!({"schema": 1, "policy": "warn", "database": {"state": "ok", "stale": true, "fetched_at": "2026-12-20T10:00:00Z", "age_days": 5, "max_age_days": 3,
                "entries": {"crates.io": 3366}, "unreadable": 0, "incomplete": []},
                "last_update": {"tried_at": "2026-12-25T10:00:00Z", "ok": false, "problems": ["network: no route"]}, "builds_compared_at": null, "builds_without_list": 2, "open_alerts": 1})))
        }))
        .route("/admin/guard/alerts", get(|State(w): W, h: HeaderMap| async move {
            admin(&w, &h).map(|_| Json(json!([{"id": "GA-0000beef", "state": "open", "project": "https://example.org/b/tool", "opened_at": "t", "owner": "8 oidc:bob", "builds": [],
                "finding": {"component": "h2", "version": "0.4.1", "id": "RUSTSEC-2024-0003", "aliases": [], "kind": "vulnerability", "severity": "high", "summary": "x", "fixed": [],
                    "update_to": null, "possible": false, "refuses": false, "url": "u"}}])))
        }))
        .route("/guard/exceptions", get(|State(w): W, h: HeaderMap| async move { user(&h).map(|_| access::exceptions(&w, false)) }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            let who = user(&h).unwrap();
            w.calls.lock().unwrap().push(format!("POST /guard/exceptions {b}"));
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            match (who, b["reason"].as_str().unwrap().len()) {
                ("bob", _) => refuse(403, "KV-G0003", "the right guard.allow:own is missing"),
                (_, 0..=9) => refuse(400, "KV-U0004", "guard: an exception needs a reason of 10 to 200 characters, in one line"),
                _ => (StatusCode::CREATED, Json(json!({"id": 1, "project": b["project"], "advisory": b["advisory"], "component": b["component"], "version": b["version"], "reason": b["reason"],
                    "until": b["until"], "made_at": "t", "by_admin": false, "active": true}))).into_response(),
            }
        }))
        .route("/admin/guard/exceptions", get(|State(w): W, h: HeaderMap| async move { user(&h).map(|_| access::exceptions(&w, true)) }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            admin(&w, &h).unwrap();
            w.calls.lock().unwrap().push(format!("POST /admin/guard/exceptions {b}"));
            (StatusCode::CREATED, Json(json!({"id": 2, "project": b["project"], "advisory": b["advisory"], "component": b["component"], "version": b["version"], "reason": b["reason"],
                "until": b["until"], "made_at": "t", "by_admin": true, "active": true}))).into_response()
        }))
        .route("/plan", post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            user(&h).unwrap();
            w.calls.lock().unwrap().push(format!("POST /plan {} {}", b["project"].as_str().unwrap(), b["git_ref"].as_str().unwrap()));
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            let mut plan = serde_json::to_value(schema::plan::BuildPlan::default()).unwrap();
            plan["commit"] = json!("0123456789abcdef");
            plan["guard"] = serde_json::to_value(schema::guard::GuardReport { verdict: "none_known".into(), policy: "warn".into(), compared: 12, ..Default::default() }).unwrap();
            Json(plan)
        }))
        .route("/guard/alerts", get(|h: HeaderMap| async move {
            user(&h).map(|_| Json(json!([{"id": "GA-0123abcd", "state": "open", "project": "https://example.org/a/widget", "opened_at": "t", "builds": [{"job": ID, "git_ref": "main", "commit": null, "target": null, "machine": "m", "finished_at": "2026-12-19T10:00:00Z"}],
                "finding": {"component": "lettre", "version": "0.11.23", "id": "RUSTSEC-2026-0560", "aliases": [], "kind": "vulnerability", "severity": "unrated", "summary": "x", "fixed": ["0.11.24"],
                    "update_to": "0.11.26", "possible": false, "refuses": false, "url": "https://rustsec.org/advisories/RUSTSEC-2026-0560.html"}}])))
        }))
        .merge(account_routes())
        .merge(events::routes())
        .merge(acts::routes())
        .merge(notices::routes())
        .merge(access::routes())
        .merge(others::routes())
        .merge(plugins::routes())
        .merge(computers::routes())
        .layer(axum::middleware::from_fn_with_state(world.clone(), approve::note))
        .with_state(world.clone());
    let oxi = Router::new()
        .route("/sessions/:id/patch", post(|State(w): W, Path(id): Path<u64>, h: HeaderMap, body: String| async move {
            assert_eq!(h["authorization"], format!("Bearer {APP_TOKEN}"));
            if w.gone.lock().unwrap().contains(&id) { return StatusCode::NOT_FOUND; }
            if *w.refuse_push.lock().unwrap() { return StatusCode::INTERNAL_SERVER_ERROR; }
            assert!(body.len() <= 64 * 1024, "OxiTerm takes 64 KiB: {}", body.len());
            assert!(serde_json::from_str::<Patch>(&body).unwrap().len() <= 100, "OxiTerm ignores more than 100 keys");
            let ms = if body.contains("their ") { *w.others.slow_push_ms.lock().unwrap() } else { 0 };
            let take = async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                w.sent.lock().unwrap().push_str(&body);
                w.screens.lock().unwrap().entry(id).or_default().extend(serde_json::from_str::<Patch>(&body).unwrap());
            };
            // What has come is taken, also when the sender has hung up.
            if ms > 0 { tokio::spawn(take).await.unwrap() } else { take.await }
            StatusCode::OK
        }))
        .with_state(world.clone());
    let panel = Panel::with_key(cfg, api::Koval::new(&listen(koval).await).unwrap(), api::Oxiterm::new(&listen(oxi).await, APP_TOKEN).unwrap(), key);
    let events = listen(router(panel, APP_TOKEN.into())).await;
    koval_tls::install(koval_tls::OldCurves::Refused);
    Rig { world, events, http: reqwest::Client::new() }
}

impl Rig {
    /// A click; returns the session's state after the answer.
    async fn click(&self, session: u64, action: impl AsRef<str>, state: Value) -> Patch {
        let r = self.http.post(format!("{}/events", self.events)).bearer_auth(APP_TOKEN)
            .json(&json!({"action": action.as_ref(), "state": state, "session_id": session, "username": "guest", "auth_method": "Guest"})).send().await.unwrap();
        assert!(r.status().is_success(), "{}: {}", action.as_ref(), r.status());
        let body = r.text().await.unwrap();
        assert!(body.is_empty() || serde_json::from_str::<Patch>(&body).unwrap().len() <= 100, "OxiTerm ignores more than 100 keys");
        self.world.sent.lock().unwrap().push_str(&body);
        let mut all = self.world.screens.lock().unwrap();
        let s = all.entry(session).or_default();
        if !body.is_empty() {
            s.extend(serde_json::from_str::<Patch>(&body).unwrap());
        }
        s.clone()
    }

    async fn login(&self, session: u64, who: &str) -> Patch {
        *self.world.who.lock().unwrap() = who.strip_prefix("secret-").unwrap_or(who).to_string();
        assert_eq!(self.click(session, "login", json!({})).await["stage"], "device");
        self.until(session, "a login", |s| s.get("authed") == Some(&json!(true))).await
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
    assert_eq!((&s["builds"][0]["cells"][2], &s["builds"][0]["cells"][0]["t"]), (&json!("a/widget"), &json!("building")));
    assert_eq!(s["builds"].as_array().unwrap().len(), 1);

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

/// A state of the page for whoever draws it with a real OxiTerm: with
/// KOVAL_PANEL_LOOKS=<folder> each look is a file there.
pub(super) fn look(name: &str, s: &Patch) {
    if let Some(dir) = std::env::var_os("KOVAL_PANEL_LOOKS") {
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.json")), serde_json::to_string(s).unwrap()).unwrap();
    }
}

/// Each button is its words, a border, a padding and a margin wide. `shown`: the
/// conditions that hold.
pub(super) fn width(row: &str, shown: &[&str], polish: bool) -> usize {
    let mine = if polish { "bind-show=\"pl\">" } else { "bind-show=\"pl=false\">" };
    let words = |l: &str| {
        let from = if l.contains(mine) { mine } else { "class=\"txt\">" };
        l.split(from).nth(1).unwrap().split('<').next().unwrap().replace("&lt;", "<").chars().count()
    };
    let there = |l: &&str| {
        let head = l.split('>').next().unwrap();
        !head.contains("bind-show") || shown.iter().any(|s| head.contains(&format!("bind-show=\"{s}\"")))
    };
    1 + row.lines().filter(|l| l.contains("class=\"btn")).filter(there).map(|l| words(l) + 5).sum::<usize>()
}

pub(super) fn buttons_of(page: &str, screen: &str) -> String {
    page.split(&format!("<box bind-show=\"{screen}\" style=\"flex-direction: row;")).nth(1).unwrap().split("\n  </box>").next().unwrap().to_string()
}

#[test]
fn the_buttons_under_the_builds_fit_80_columns() {
    let row = buttons_of(&crate::pages::panel(), "screen=builds");
    for polish in [false, true] {
        assert!(width(&row, &[], polish) > 50, "the row was not found");
        assert!(width(&row, &["serves"], polish) <= 80, "{}", width(&row, &["serves"], polish));
    }
}

#[tokio::test]
async fn the_guard_screen_shows_alerts_and_old_data() {
    let r = rig(true).await;
    let s = r.login(1, "secret-alice").await;
    assert_eq!(s["builds"][0]["cells"][1]["t"], "not checked");
    let s = r.click(1, "guard", json!({})).await;
    assert_eq!((&s["screen"], &s["gd_view"], &s["gd_alerts"][0]["id"]), (&json!("guard"), &json!("list"), &json!("GA-0123abcd")));
    let bad = s["gd_state_bad"].as_str().unwrap();
    assert!(bad.contains("OLD DATA") && bad.contains("FAILED (network: no route)"), "{bad}");
    let s = r.click(1, "gd_pick:GA-0123abcd", json!({})).await;
    assert!(s["gd_view"] == "one" && s["gd_facts"].as_str().unwrap().contains("cargo update -p lettre --precise 0.11.26"), "{s:?}");
    assert_eq!(r.click(1, "gd_back", json!({})).await["gd_view"], "list");
    assert_eq!(r.click(1, "builds", json!({})).await["screen"], "builds");
    let s = r.click(1, "logout", json!({})).await;
    assert_eq!((&s["gd_alerts"], &s["gd_facts"]), (&json!([]), &json!("")));
    assert_eq!(r.click(2, "guard", json!({})).await["authed"], false);
}

/// The newest commit is compared, an advisory accepted with a day and a reason,
/// in the reader's language.
#[tokio::test]
async fn an_alert_is_checked_again_and_allowed_for_a_time() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    r.click(1, "guard", json!({})).await;
    let s = r.click(1, "gd_pick:GA-0123abcd", json!({})).await;
    assert_eq!((&s["gd_can_allow"], &s["gd_l_check"]), (&json!(true), &json!("Check newest commit")));
    let s = r.click(1, "gd_check", json!({})).await;
    let said = s["gd_said"].as_str().unwrap();
    assert!(said.contains("0123456789ab") && said.contains("12 parts"), "{said}");
    assert!(r.world.calls.lock().unwrap().contains(&"POST /plan https://example.org/a/widget main".to_string()));
    let s = r.click(1, "gd_form", json!({})).await;
    assert!(s["gd_view"] == "allow" && s["gd_until"].as_str().unwrap().len() == 10, "{s:?}");
    // What KOVAL refuses leaves the form open.
    let s = r.click(1, "gd_allow", json!({"gd_until": "2027-01-10", "gd_reason": "short"})).await;
    assert!(s["gd_view"] == "allow" && s["error"].as_str().unwrap().contains("10 to 200"), "{s:?}");
    assert_eq!(r.click(1, "gd_allow", json!({"gd_until": "", "gd_reason": ""})).await["error"], "Give the last day and the reason.");
    let s = r.click(1, "gd_allow", json!({"gd_until": "2027-01-10", "gd_reason": "not on our target"})).await;
    assert!(s["gd_view"] == "one" && s["gd_said"].as_str().unwrap().contains("2027-01-10") && s["error"] == "", "{s:?}");
    let calls = r.world.calls.lock().unwrap().clone();
    let sent: Value = serde_json::from_str(calls.last().unwrap().strip_prefix("POST /guard/exceptions ").unwrap()).unwrap();
    assert_eq!((&sent["component"], &sent["version"], &sent["advisory"], &sent["project"]), (&json!("lettre"), &json!("0.11.23"), &json!("RUSTSEC-2026-0560"), &json!("https://example.org/a/widget")));
    let s = r.click(1, "gd_lang", json!({})).await;
    assert!(s["gd_l_lang"] == "English" && s["gd_said"].as_str().unwrap().contains("Dozwolone"), "{s:?}");
    // Everybody's, with whose it is.
    let s = r.click(1, "gd_all", json!({})).await;
    assert_eq!((&s["gd_table"], &s["gd_alerts"][0]["cells"][3]["t"]), (&json!("pl_all"), &json!("8 oidc:bob")));
    let s = r.click(1, "gd_pick:GA-0000beef.8", json!({})).await;
    assert_eq!((&s["gd_can_allow"], &s["gd_can_all"]), (&json!(false), &json!(true)));
    assert_eq!(r.click(1, "gd_own", json!({})).await["gd_alerts"][0]["id"], "GA-0123abcd");
    // Bob may look and has none of the buttons; the server's word counts anyway.
    r.login(2, "secret-bob").await;
    let s = r.click(2, "guard", json!({})).await;
    assert_eq!(s["gd_can_everybody"], json!(false));
    let s = r.click(2, "gd_all", json!({})).await;
    assert_eq!(s["gd_alerts"][0]["id"], "GA-0123abcd", "only his own");
    r.click(2, "gd_pick:GA-0123abcd", json!({})).await;
    assert_eq!(r.click(2, "gd_form", json!({})).await["gd_view"], "one");
    let s = r.click(2, "gd_allow", json!({"gd_until": "2027-01-10", "gd_reason": "not on our target"})).await;
    assert!(s["error"].as_str().unwrap().contains("KV-G0003"), "{s:?}");
}

/// An exception for everybody is asked for twice, and "Back" keeps what was typed.
#[tokio::test]
async fn an_exception_for_everybody_waits_for_a_yes() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    r.click(1, "guard", json!({})).await;
    r.click(1, "gd_pick:GA-0123abcd", json!({})).await;
    r.click(1, "gd_form", json!({})).await;
    let typed = json!({"gd_until": "2027-01-10", "gd_reason": "not on our target"});
    let s = r.click(1, "gd_allow_all", typed.clone()).await;
    let text = s["gd_sure"].as_str().unwrap();
    assert!(s["gd_view"] == "sure" && text.contains("EVERYBODY") && text.contains("RUSTSEC-2026-0560") && text.contains("2027-01-10"), "{s:?}");
    assert_eq!(r.calls("POST /guard/exceptions"), 0);
    let s = r.click(1, "gd_allow_no", json!({})).await;
    assert_eq!((&s["gd_view"], &s["gd_until"], &s["gd_reason"]), (&json!("allow"), &json!("2027-01-10"), &json!("not on our target")));
    r.click(1, "gd_allow_yes", json!({})).await;
    assert_eq!(r.calls("POST /guard/exceptions"), 0, "nothing waits for a yes");
    r.click(1, "gd_allow_all", typed).await;
    r.click(1, "gd_allow_yes", json!({})).await;
    assert_eq!(r.calls("POST /admin/guard/exceptions") + r.calls("POST /guard/exceptions"), 1);
}

/// An answer belongs to the visit and the alert that asked; another language is
/// neither.
#[tokio::test]
async fn late_answers_of_guard_find_their_place() {
    let r = Arc::new(rig(true).await);
    r.login(1, "secret-alice").await;
    r.click(1, "guard", json!({})).await;
    r.click(1, "gd_pick:GA-0123abcd", json!({})).await;
    let slow = |action: &'static str, state: Value| {
        let r = r.clone();
        *r.world.slow_ms.lock().unwrap() = 400;
        async move {
            let task = tokio::spawn({ let r = r.clone(); async move { r.click(1, action, state).await } });
            tokio::time::sleep(Duration::from_millis(150)).await;
            (task,)
        }
    };
    // Another language while the newest commit is looked at.
    let (task,) = slow("gd_check", json!({})).await;
    assert!(r.click(1, "gd_lang", json!({})).await["gd_said"].as_str().unwrap().contains("jest pobierany"), "still at it");
    task.await.unwrap();
    let s = r.until(1, "the answer", |s| s["gd_said"].as_str().is_some_and(|t| t.contains("0123456789ab"))).await;
    assert_eq!(s["gd_view"], "one");
    r.click(1, "gd_lang", json!({})).await;
    // The form that is open stays.
    let (task,) = slow("gd_check", json!({})).await;
    r.click(1, "gd_form", json!({})).await;
    assert_eq!(task.await.unwrap()["gd_view"], "allow");
    // A refusal is heard also on another screen.
    let (task,) = slow("gd_allow", json!({"gd_until": "2027-01-10", "gd_reason": "short"})).await;
    assert_eq!(r.click(1, "builds", json!({})).await["error"], "");
    let s = task.await.unwrap();
    assert!(s["screen"] == "builds" && s["error"].as_str().unwrap().contains("NOT allowed"), "{s:?}");
    // The error of a screen that was left is nobody's.
    r.click(1, "builds", json!({})).await;
    *r.world.fail_change.lock().unwrap() = true;
    let (task,) = slow("guard", json!({})).await;
    r.click(1, "builds", json!({})).await;
    let s = task.await.unwrap();
    assert_eq!((&s["screen"], &s["error"]), (&json!("builds"), &json!("")));
    // Another language while the list is on its way: it still comes.
    *r.world.fail_change.lock().unwrap() = false;
    let (task,) = slow("guard", json!({})).await;
    let s = r.click(1, "gd_lang", json!({})).await;
    assert!(s["gd_state_bad"] == "" && !s["gd_head"].as_str().unwrap().contains("Brak"), "nothing is known yet: {s:?}");
    assert_eq!(task.await.unwrap()["gd_alerts"][0]["id"], "GA-0123abcd");
}

/// Nor does the error of the list or of a build that was left.
#[tokio::test]
async fn late_errors_of_builds_stay_where_they_belong() {
    let r = Arc::new(rig(true).await);
    r.login(1, "secret-alice").await;
    for action in ["refresh".to_string(), "builds".into(), format!("open_build:{ID}")] {
        r.click(1, "builds", json!({})).await;
        *r.world.late_builds_ms.lock().unwrap() = Some(400);
        let task = tokio::spawn({ let (r, action) = (r.clone(), action.clone()); async move { r.click(1, action, json!({})).await } });
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(r.click(1, "guard", json!({})).await["screen"], "guard");
        let s = task.await.unwrap();
        assert_eq!((&s["screen"], &s["error"]), (&json!("guard"), &json!("")), "{action}");
        // On the screen that asked it is told.
        let s = r.click(1, "refresh", json!({})).await;
        assert!(s["error"].as_str().unwrap().contains("too late"), "{action}: {s:?}");
        *r.world.late_builds_ms.lock().unwrap() = None;
    }
}

/// Square corners everywhere (owner, December 2026), and a row of buttons fits.
#[test]
fn the_page_has_square_corners_and_the_guard_buttons_fit() {
    assert!(!&crate::pages::panel().contains("rounded"));
    for (rows, other) in [(vec!["< Back", "Check newest commit", "Allow until..."], "Polski"), (vec!["< Wróć", "Sprawdź najnowszy commit", "Dozwól do..."], "English")] {
        let width: usize = 1 + rows.iter().chain([&other]).map(|w| w.chars().count() + 5).sum::<usize>();
        assert!(width <= 80, "{width}");
    }
}

#[tokio::test]
async fn a_job_id_is_checked_before_it_is_part_of_an_address() {
    let r = rig(true).await;
    *r.world.job_id.lock().unwrap() = Some("../admin/tokens?".into());
    r.login(1, "secret-alice").await;
    let s = r.click(1, "open_build:../admin/tokens?", json!({})).await;
    assert_eq!(r.calls("GET /admin/tokens"), 0, "another address was asked");
    assert_eq!(s["screen"], "builds");
    assert!(s["error"].as_str().unwrap().contains("bad job id"), "{}", s["error"]);

    // Every other call about one build: nothing leaves the panel.
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = seen.clone();
    let any = Router::new().fallback(move |method: axum::http::Method, uri: axum::http::Uri| async move {
        log.lock().unwrap().push(format!("{method} {uri}"));
        "{}"
    });
    let koval = api::Koval::new(&listen(any).await).unwrap();
    for bad in ["../admin/tokens/1/restore#", "..", "a/b", "a%2fb", "a?b", "a#b", "a\\b", ""] {
        let ends = [koval.cancel(bad, "t").await.err(), koval.log(bad, "t").await.err(), koval.log_stream(None, true, bad, "t").await.err()];
        assert_eq!(*seen.lock().unwrap(), Vec::<String>::new(), "{bad}");
        assert!(ends.iter().all(|e| e.as_ref().is_some_and(|e| e.code == koval_client::ErrorCode::BadResponse)), "{bad}: {ends:?}");
    }
    koval.cancel(ID, "t").await.unwrap();
    assert_eq!(*seen.lock().unwrap(), [format!("POST /build/{ID}/cancel")]);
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
    // somebody the provider lets in and KOVAL does not
    *r.world.who.lock().unwrap() = "mallory".into();
    r.click(3, "login", json!({})).await;
    let s = r.until(3, "a refusal", |s| s.get("error").and_then(|e| e.as_str()).is_some_and(|e| e.contains("KV-A0002"))).await;
    assert_eq!(s["authed"], false);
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

const HOOK_SECRET: &str = "hook-secret-0123456789";
const HOOK_URL: &str = "https://example.org/hook";

impl Rig {
    fn calls(&self, starts: &str) -> usize {
        self.world.calls.lock().unwrap().iter().filter(|c| c.starts_with(starts)).count()
    }

    fn sent(&self, what: &str) -> usize {
        self.world.sent.lock().unwrap().matches(what).count()
    }

    async fn go(&self, session: u64, action: &str) -> Patch {
        self.click(session, action, json!({})).await
    }
}

#[tokio::test]
async fn webhooks_are_listed_added_and_deleted_after_a_confirmation() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    let s = r.go(1, "webhooks").await;
    assert_eq!((&s["screen"], &s["wh_view"], &s["webhooks"]), (&json!("webhooks"), &json!("list"), &json!([])));
    assert!(s["wh_note"].as_str().unwrap().starts_with("No webhooks yet"));

    assert_eq!(r.go(1, "wh_new").await["wh_view"], "add");
    let s = r.click(1, "wh_add", json!({"wh_url": HOOK_URL, "wh_secret": ""})).await;
    assert_eq!((&s["error"], r.calls("POST")), (&json!("Give the address and the secret."), 0));

    let s = r.click(1, "wh_add", json!({"wh_url": HOOK_URL, "wh_secret": "short-secret"})).await;
    let error = s["error"].as_str().unwrap();
    assert!(error.contains("*** is too short"), "{error}");
    assert_eq!((&s["wh_view"], &s["wh_secret"]), (&json!("add"), &json!("")));

    let s = r.click(1, "wh_add", json!({"wh_url": HOOK_URL, "wh_secret": HOOK_SECRET})).await;
    assert_eq!((&s["wh_view"], &s["wh_secret"], &s["wh_url"], &s["error"]), (&json!("list"), &json!(""), &json!(""), &json!("")));
    assert_eq!((&s["webhooks"][0]["cells"][0], &s["webhooks"][0]["id"]), (&json!(HOOK_URL), &json!("7")));
    assert!(s["wh_info"].as_str().unwrap().contains("not shown again"));
    assert_eq!(r.sent(HOOK_SECRET) + r.sent("short-secret"), 0, "a secret reached the page");

    // nothing is deleted before the row is open and the question answered
    r.go(1, "wh_delete").await;
    r.go(1, "wh_delete_yes").await;
    r.go(1, "wh_pick:99").await;
    r.go(1, "wh_delete_yes").await;
    let s = r.go(1, "wh_pick:7").await;
    assert_eq!((&s["wh_view"], &s["wh_sel"]), (&json!("one"), &json!(HOOK_URL)));
    r.go(1, "wh_delete_yes").await;
    assert_eq!(r.go(1, "wh_delete").await["wh_view"], "sure");
    assert_eq!(r.go(1, "wh_back").await["wh_view"], "list");
    r.go(1, "wh_delete_yes").await;
    assert_eq!(r.calls("DELETE"), 0);

    r.go(1, "wh_pick:7").await;
    r.go(1, "wh_delete").await;
    let s = r.go(1, "wh_delete_yes").await;
    assert_eq!((r.calls("DELETE /webhooks/7"), &s["webhooks"], &s["wh_info"]), (1, &json!([]), &json!("Webhook deleted.")));

    r.login(2, "secret-bob").await;
    r.go(2, "webhooks").await;
    let s = r.click(2, "wh_add", json!({"wh_url": HOOK_URL, "wh_secret": HOOK_SECRET})).await;
    assert!(s["error"].as_str().unwrap().contains("needs the build role"));
}

#[tokio::test]
async fn only_an_administrator_has_the_token_screen() {
    let r = rig(true).await;
    assert_eq!(r.login(2, "secret-bob").await["is_admin"], false);
    // the button is not there; a forged click still gets a plain answer and asks KOVAL nothing
    let s = r.go(2, "tokens").await;
    assert_eq!((&s["tk_view"], &s["error"]), (&json!("denied"), &json!("Only an administrator can manage accounts.")));
    for action in ["tk_pick:1", "tk_revoke", "tk_revoke_yes", "tk_restore", "tk_back"] {
        assert_eq!(r.go(2, action).await["tk_view"], "denied", "{action}");
    }
    assert!(r.world.calls.lock().unwrap().is_empty(), "{:?}", r.world.calls.lock().unwrap());

    // the role taken away after the login: KOVAL answers 403
    assert_eq!(r.login(1, "secret-alice").await["is_admin"], true);
    *r.world.demoted.lock().unwrap() = true;
    let s = r.go(1, "tokens").await;
    assert_eq!((&s["tk_view"], &s["is_admin"], &s["error"]), (&json!("denied"), &json!(false), &json!("Only an administrator can manage accounts.")));
}

#[tokio::test]
async fn revoke_needs_the_confirmation_and_restore_only_unblocks() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    let s = r.go(1, "tokens").await;
    assert_eq!(r.calls("GET /admin/tokens"), 1);
    assert_eq!((&s["tokens"][0]["cells"][1], &s["tokens"][2]["cells"][1], &s["tokens"][2]["cells"][2]["t"]), (&json!("break-glass"), &json!("account"), &json!("blocked")));

    let s = r.go(1, "tk_pick:1").await;
    assert!(s["tk_warn"].as_str().unwrap().contains("break-glass token for good"));
    let s = r.go(1, "tk_pick:2").await;
    assert_eq!((&s["tk_view"], &s["tk_can"]), (&json!("one"), &json!("revoke")));
    r.go(1, "tk_restore").await;
    r.go(1, "tk_revoke_yes").await;
    assert_eq!(r.calls("DELETE") + r.calls("POST"), 0);
    let s = r.go(1, "tk_revoke").await;
    assert_eq!((&s["tk_view"], &s["tk_can"]), (&json!("sure"), &json!("")));
    assert_eq!(r.calls("DELETE"), 0, "the first click only asks");
    let s = r.go(1, "tk_revoke_yes").await;
    assert_eq!((r.calls("DELETE /admin/tokens/2"), &s["tk_info"], &s["tk_view"]), (1, &json!("Revoked."), &json!("list")));

    assert_eq!(r.go(1, "tk_pick:3").await["tk_can"], "restore");
    let s = r.go(1, "tk_restore").await;
    assert_eq!(r.calls("POST /admin/tokens/3/restore"), 1);
    assert!(s["tk_info"].as_str().unwrap().starts_with("Restored"));
}

#[tokio::test]
async fn neither_tokens_nor_secrets_are_logged() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    *r.world.refuse_push.lock().unwrap() = true;
    r.go(1, "tokens").await;
    r.go(1, "webhooks").await;
    r.go(1, "wh_new").await;
    r.click(1, "wh_add", json!({"wh_url": HOOK_URL, "wh_secret": HOOK_SECRET})).await;
    assert_eq!(r.calls("POST /webhooks"), 1, "no secret was in play");
    let logged = crate::LOGGED.lock().unwrap().clone();
    assert!(logged.contains("refused a patch"), "nothing was logged: the test proves nothing");
    for secret in ["secret-alice", HOOK_SECRET] {
        assert!(!logged.contains(secret), "{secret} was logged");
    }
    // and nothing can be written past the log that is checked above
    for source in [include_str!("panel.rs"), include_str!("panel/account.rs"), include_str!("api.rs"), include_str!("view.rs")] {
        for print in ["println!", "print!(", "dbg!", "stderr()", "stdout()"] {
            assert!(!source.contains(print), "{print}");
        }
    }
}

#[tokio::test]
async fn a_second_yes_or_leaving_does_not_hide_what_happened() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    r.go(1, "tokens").await;
    r.go(1, "tk_pick:2").await;
    r.go(1, "tk_revoke").await;
    *r.world.slow_ms.lock().unwrap() = 400;
    let pause = |ms| tokio::time::sleep(Duration::from_millis(ms));
    let (s, _) = tokio::join!(r.go(1, "tk_revoke_yes"), async {
        pause(100).await;
        r.go(1, "tk_revoke_yes").await
    });
    assert_eq!((r.calls("DELETE"), &s["tk_view"], &s["tk_info"]), (1, &json!("list"), &json!("Revoked.")));

    *r.world.fail_change.lock().unwrap() = true;
    r.go(1, "tk_pick:2").await;
    r.go(1, "tk_revoke").await;
    let (_, s) = tokio::join!(r.go(1, "tk_revoke_yes"), async {
        pause(100).await;
        r.go(1, "builds").await
    });
    assert_eq!(s["screen"], "builds");
    let s = r.world.screens.lock().unwrap()[&1].clone();
    assert!(s["error"].as_str().unwrap().starts_with("The account was NOT blocked"), "{s:?}");
    assert!(r.go(1, "tokens").await["tk_info"].as_str().unwrap().contains("NOT blocked"));
}

/// The command that does it instead is on the screen whole, also on another one.
#[tokio::test]
async fn how_an_administrator_is_blocked_is_said_whole() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    *r.world.needs_act.lock().unwrap() = true;
    let command = |s: &Patch, field: &str| s[field].as_str().unwrap().contains("koval act ask admin.lock 1234567");
    r.go(1, "tokens").await;
    r.go(1, "tk_pick:2").await;
    r.go(1, "tk_revoke").await;
    let s = r.go(1, "tk_revoke_yes").await;
    assert!(command(&s, "error"), "{}", s["error"]);
    r.go(1, "tokens").await;
    r.go(1, "tk_pick:2").await;
    r.go(1, "tk_revoke").await;
    *r.world.slow_ms.lock().unwrap() = 400;
    tokio::join!(r.go(1, "tk_revoke_yes"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        r.go(1, "builds").await
    });
    let s = r.world.screens.lock().unwrap()[&1].clone();
    assert!(command(&s, "error"), "{}", s["error"]);
    assert!(command(&r.go(1, "tokens").await, "tk_info"));
}

#[tokio::test]
async fn a_refused_restore_leaves_no_button_behind() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    r.go(1, "tokens").await;
    assert_eq!(r.go(1, "tk_pick:3").await["tk_can"], "restore");
    *r.world.demoted.lock().unwrap() = true;
    let s = r.go(1, "tk_restore").await;
    assert_eq!((&s["tk_view"], &s["tk_can"], &s["is_admin"]), (&json!("denied"), &json!(""), &json!(false)));
}

/// OxiTerm puts the focus on the first button of a screen: after `Delete`, a second Enter must keep things.
#[test]
fn the_first_button_of_a_question_changes_nothing() {
    let page = crate::pages::panel();
    for (yes, no) in [("cancel_yes", "cancel_no"), ("wh_delete_yes", "wh_back"), ("tk_revoke_yes", "tk_back")] {
        let line = |event: &str| {
            page.lines()
                .position(|l| l.contains(&format!("event-htmx=\"{event}\"")) && l.contains("=sure\""))
                .unwrap_or_else(|| panic!("no button {event}"))
        };
        assert!(line(no) < line(yes), "{yes} stands before {no}");
    }
}

/// The hint on the form is the server's rule.
#[test]
fn the_form_names_the_length_of_a_secret() {
    assert!(&crate::pages::panel().contains("(32 characters or more)"));
}

#[tokio::test]
async fn a_code_is_shown_with_the_warning_and_leaves_the_page_on_every_way_out() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    for way in ["ic_back", "builds", "webhooks", "install", "logout"] {
        r.go(1, "builds").await;
        r.click(1, format!("open_build:{ID}"), json!({})).await;
        let s = r.click(1, "ic_here", json!({})).await;
        let s = if s.get("ic_code") == Some(&json!("ABCD-EFGH")) { s } else { r.until(1, "the code", |s| s.get("ic_code") == Some(&json!("ABCD-EFGH"))).await };
        assert_eq!((&s["screen"], &s["ic_view"]), (&json!("install"), &json!("code")), "{way}");
        assert!(s["ic_command"].as_str().unwrap().starts_with("curl -fsS"));
        assert!(s["ic_warn"].as_str().unwrap().contains("that you started yourself") && s["ic_warn_pl"].as_str().unwrap().contains("Nie podawaj"));
        assert!(s["ic_left"].as_str().unwrap().contains("10:00"), "{}", s["ic_left"]);
        let s = r.go(1, way).await;
        assert_eq!(s["ic_code"], "", "still in the page after {way}");
    }
    assert!(!crate::LOGGED.lock().unwrap().contains("ABCD-EFGH"));
}

#[tokio::test]
async fn codes_are_listed_and_withdrawn_after_a_confirmation() {
    let r = rig(true).await;
    r.login(1, "secret-alice").await;
    let s = r.go(1, "install").await;
    assert_eq!(s["codes"][0]["cells"][0], "code");
    let s = r.click(1, "ic_make", json!({"ic_project": "https://example.org/a/widget.git", "ic_ref": ""})).await;
    assert_eq!((&s["ic_view"], r.calls("POST /install-codes https://example.org/a/widget.git null")), (&json!("code"), 1));
    r.go(1, "ic_back").await;
    r.go(1, "ic_withdraw_yes").await;
    assert_eq!(r.calls("DELETE"), 0);
    r.go(1, "ic_pick:4").await;
    assert_eq!(r.go(1, "ic_withdraw").await["ic_view"], "sure");
    assert_eq!(r.calls("DELETE"), 0, "the first click only asks");
    let s = r.go(1, "ic_withdraw_yes").await;
    assert_eq!((r.calls("DELETE /install-codes/4"), &s["ic_info"]), (1, &json!("Withdrawn.")));
}

#[test]
fn a_client_secret_needs_the_provider_in_the_settings() {
    let secret = || Some("client-secret".to_string());
    for issuer in ["", " ", "http://idp.example/realms/koval", "idp.example"] {
        let e = Config::new("koval-panel", secret(), issuer).err().unwrap_or_else(|| panic!("accepted: {issuer:?}"));
        assert!(e.contains("KOVAL_OIDC_ISSUER") && !e.contains("client-secret"), "{e}");
    }
    assert!(Config::new("koval-panel", None, "http://idp.example/realms/koval").is_err());
    assert_eq!(Config::new("koval-panel", None, "").unwrap().issuer, None);
    let c = Config::new("koval-panel", secret(), " https://idp.example/realms/koval/ ").unwrap();
    assert_eq!(c.issuer.as_deref(), Some("https://idp.example/realms/koval"));
}

#[tokio::test]
async fn login_works_with_the_provider_of_the_settings() {
    let r = rig_with(true, |issuer| Config::new("koval-panel", Some("client-secret".into()), &format!("{issuer}/")).unwrap()).await;
    r.login(1, "secret-alice").await;
}

#[tokio::test]
async fn login_goes_to_the_provider_of_the_settings_only() {
    // another provider, and another realm of the same one
    let others: [fn(&str) -> String; 2] = [|_| "https://idp.example/realms/koval".into(), |issuer| format!("{issuer}/realms/other")];
    for other in others {
        let r = rig_with(true, |issuer| Config::new("koval-panel", Some("client-secret".into()), &other(issuer)).unwrap()).await;
        let s = r.click(1, "login", json!({})).await;
        assert!(s.get("stage") != Some(&json!("device")) && s["error"].as_str().unwrap().contains("identity provider"), "{s:?}");
        assert_eq!(*r.world.provider.lock().unwrap(), Vec::<String>::new());
    }
}

#[tokio::test]
async fn the_login_page_opens_on_the_site_that_is_shown() {
    let r = rig(true).await;
    for (page, complete, opens) in [
        ("https://idp.example/device", Some("https://idp.example/device?user_code=ABCD"), Some("https://idp.example/device?user_code=ABCD")),
        ("https://www.google.com/device", None, Some("https://www.google.com/device")),
        ("https://idp.example", Some("https://idp.example.other.test/?user_code=ABCD"), None),
        ("https://idp.example", Some("https://idp.example@other.test/?user_code=ABCD"), None),
        ("https://idp.example", Some("https://idp.example:8443/?user_code=ABCD"), None),
        ("http://idp.example/device", None, None),
    ] {
        *r.world.pages.lock().unwrap() = Some((page.into(), complete.map(Into::into)));
        r.world.screens.lock().unwrap().clear();
        // nobody approves: the provider's answer is only looked at
        let s = r.click(1, "login", json!({})).await;
        match opens {
            Some(url) => {
                assert_eq!(s["stage"], "device", "{page} {complete:?}");
                assert_eq!(r.click(1, "open_login", json!({})).await["open_url"], url);
            }
            None => assert!(s.get("stage") != Some(&json!("device")) && s["error"].as_str().is_some_and(|e| e.contains("KV-I0003")), "{page} {complete:?}: {s:?}"),
        }
        r.click(1, "login_stop", json!({})).await;
    }
}

/// The provider takes a refresh token once: its answer is kept also when the
/// one who asked is gone.
#[tokio::test]
async fn a_refresh_is_kept_when_the_click_is_given_up() {
    let r = rig(true).await;
    *r.world.short_tokens.lock().unwrap() = true;
    r.login(1, "secret-alice").await;
    *r.world.slow_refresh_ms.lock().unwrap() = 2500;
    let before = *r.world.refreshes.lock().unwrap();
    let click = r.http.post(format!("{}/events", r.events)).bearer_auth(APP_TOKEN).json(&json!({"action": "refresh", "session_id": 1}));
    assert!(click.timeout(Duration::from_millis(1200)).send().await.is_err(), "the click was answered in time");
    assert_eq!(*r.world.refreshes.lock().unwrap(), before + 1, "the refresh had begun");
    tokio::time::sleep(Duration::from_millis(2000)).await;
    *r.world.slow_refresh_ms.lock().unwrap() = 0;
    let s = r.click(1, "refresh", json!({})).await;
    assert_eq!((&s["authed"], &s["error"]), (&json!(true), &json!("")));
}

/// A sign-out during a refresh ends also the login that the refresh brings.
#[tokio::test]
async fn a_logout_during_a_refresh_ends_the_new_login() {
    let r = rig(true).await;
    *r.world.short_tokens.lock().unwrap() = true;
    r.login(1, "secret-alice").await;
    *r.world.slow_refresh_ms.lock().unwrap() = 2500;
    let click = r.http.post(format!("{}/events", r.events)).bearer_auth(APP_TOKEN).json(&json!({"action": "refresh", "session_id": 1}));
    assert!(click.timeout(Duration::from_millis(1200)).send().await.is_err(), "the click was answered in time");
    let last = *r.world.refreshes.lock().unwrap();
    assert_eq!(r.click(1, "logout", json!({})).await["authed"], false);
    for _ in 0..100 {
        if r.world.provider.lock().unwrap().iter().any(|p| p.starts_with("revoke") && p.contains(&format!("token=rt{last}-alice"))) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the new login was not ended: {:?}", r.world.provider.lock().unwrap());
}
