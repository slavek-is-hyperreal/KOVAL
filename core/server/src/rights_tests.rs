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
    ("GET",    "/keys",                                "",        [200, 200, 200, 200, 200, 200, 200, 200, 200, 200, 200]),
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
    // Newer than the role file: what stands here for svc-admin and gui-admin has their ceiling in it.
    ("GET",    "/access/request",                      "",        [401, 401, 200, 200, 200, 200, 403, 403, 200, 403, 403]),
    ("POST",   "/access/request",                      "",        [401, 401, 403, 409, 409, 409, 403, 403, 409, 403, 403]),
    ("POST",   "/access/invitations",                  "",        [401, 401, 403, 403, 403, 201, 403, 403, 403, 403, 403]),
    ("GET",    "/access/invitations",                  "",        [401, 401, 403, 403, 403, 200, 403, 403, 403, 200, 403]),
    ("DELETE", "/access/invitations/{invitation}",     "other",   [401, 401, 403, 403, 403, 204, 403, 403, 403, 204, 403]),
    ("DELETE", "/access/invitations/{invitation}",     "missing", [401, 401, 403, 403, 403, 404, 403, 403, 403, 404, 403]),
    ("GET",    "/access/requests",                     "",        [401, 401, 403, 403, 403, 200, 403, 403, 403, 200, 403]),
    ("DELETE", "/access/requests/{request}",           "other",   [401, 401, 403, 403, 403, 204, 403, 403, 403, 204, 403]),
    ("DELETE", "/access/requests/{request}",           "missing", [401, 401, 403, 403, 403, 404, 403, 403, 403, 404, 403]),
];

/// Where the server now answers otherwise than [`MATRIX`], on purpose: without
/// a role file every program but `koval-cli` and `koval-panel` has the build
/// ceiling at most (design, permissions: "No file configured").
const CEILING: [&str; 2] = ["svc-admin", "gui-admin"];
#[rustfmt::skip]
const DELIBERATE: &[(&str, &str, &str, u16)] = &[
    ("GET",    "/jobs?all=true",          "",        403),
    ("GET",    "/build/{job}/status",     "other",   404),
    ("GET",    "/build/{job}/binary",     "other",   404),
    ("GET",    "/build/{job}/provenance", "other",   404),
    ("GET",    "/build/{job}/log",        "other",   404),
    ("GET",    "/build/{job}/log/stream", "other",   404),
    ("POST",   "/build/{job}/cancel",     "other",   404),
    ("GET",    "/tokens",                 "",        403),
    ("DELETE", "/tokens/{id}",            "other",   403),
    ("DELETE", "/tokens/{id}",            "missing", 403),
    ("POST",   "/tokens/{id}/restore",    "other",   403),
    ("POST",   "/tokens/{id}/restore",    "missing", 403),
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
    // Also a reader has one here: from when they still had the role to build.
    conn.execute("UPDATE tokens SET no_build_iat = NULL WHERE id = ?1", [owner]).unwrap();
    let made = crate::passes::make(&conn, owner, PROJECT, "main", "127.0.0.1", crate::clock::unix_now()).unwrap();
    (made.id, made.code)
}

/// An open invitation of `owner`, or a request that used it up.
fn invitation(w: &World, owner: i64, used: bool) -> i64 {
    let conn = w.state.conn.lock().unwrap();
    // From when they were an administrator.
    conn.execute("UPDATE tokens SET no_invite_iat = NULL WHERE id = ?1", [owner]).unwrap();
    let now = crate::clock::unix_now();
    let made = crate::access_request::invite(&conn, owner, "", now).unwrap();
    if !used {
        return made.id;
    }
    let who = crate::access_request::Person { issuer: "https://id.example", subject: "asks", name: None, email: None, email_verified: false };
    crate::access_request::ask(&conn, &who, &made.code, now, None).unwrap()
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

    for (name, used) in [("{invitation}", false), ("{request}", true)] {
        if uri.contains(name) {
            let id = if object == "missing" { 999 } else { invitation(&w, owner, used) };
            uri = uri.replace(name, &id.to_string());
        }
    }

    let json_type = "application/json";
    let build = |phase: Value| {
        json!({"project": PROJECT, "git_ref": "main", "hardware": schema::HardwareProfile::default(), "pgo_phase": phase}).to_string()
    };
    let (kind, body) = match (method, path) {
        ("POST", "/build") => (json_type, build(Value::Null)),
        ("POST", "/build?instrument") => (json_type, build(json!("instrument"))),
        ("POST", "/plan" | "/forge/install" | "/webhooks" | "/access/invitations") => (json_type, "{}".to_string()),
        ("POST", "/access/request") => (json_type, json!({"password": "AAAAA-AAAAA-AAAAA-AAAAA"}).to_string()),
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
    let mut used = 0;
    for (method, path, object, expected) in MATRIX {
        for (caller, before) in CALLERS.iter().zip(expected) {
            let changed = DELIBERATE.iter().find(|d| (d.0, d.1, d.2) == (*method, *path, *object) && CEILING.contains(caller));
            let want = match changed {
                Some(d) => {
                    assert_ne!(d.3, *before, "{method} {path} {caller}: listed as changed and is not");
                    used += 1;
                    &d.3
                }
                None => before,
            };
            let got = cell(&shared, method, path, object, caller).await;
            if got.status != *want {
                wrong.push(format!("{method} {path} [{object}] {caller}: {} instead of {want}: {}", got.status, got.body.chars().take(120).collect::<String>()));
            }
        }
    }
    assert_eq!(used, DELIBERATE.len() * CEILING.len(), "an entry of DELIBERATE that names no row");
    assert!(wrong.is_empty(), "{} cells differ:\n{}", wrong.len(), wrong.join("\n"));
}

use crate::rolemap::{Bundle, Scope, ACTIONS};
use crate::routes::table::{check, Access, Foreign, Route, ROUTES};

/// The table and the matrix name the same routes, so a new route is not served
/// before somebody writes down who may use it.
#[test]
fn the_matrix_holds_every_route_of_the_table() {
    let word = |m: axum::routing::MethodFilter| {
        use axum::routing::MethodFilter as F;
        [(F::GET, "GET"), (F::POST, "POST"), (F::DELETE, "DELETE")].into_iter().find(|(f, _)| *f == m).map(|(_, w)| w).expect("a method of the table")
    };
    // `:id` in the table, a filled placeholder or a sample value in the matrix.
    let shape = |path: &str| -> String {
        let path = path.split('?').next().unwrap();
        let path = match path {
            "/install/p" => "/install/*",
            "/probe/static/mips" => "/probe/static/*",
            p => p,
        };
        path.split('/').map(|s| if s.starts_with(':') || s.starts_with('{') { "*" } else { s }).collect::<Vec<_>>().join("/")
    };
    let table: std::collections::BTreeSet<_> = ROUTES.iter().map(|r| (word(r.method), shape(r.path))).collect();
    let matrix: std::collections::BTreeSet<_> = MATRIX.iter().map(|(m, p, _, _)| (*m, shape(p))).collect();
    assert_eq!(table, matrix);
}

#[test]
fn every_row_names_actions_the_table_of_actions_has() {
    for row in ROUTES {
        check(row).unwrap();
    }
    let dangerous: Vec<_> = ROUTES
        .iter()
        .filter(|r| matches!(r.access, Access::Needs(n) if n.iter().any(|(a, _)| crate::rolemap::action(a).unwrap().dangerous)))
        .map(|r| r.path)
        .collect();
    assert_eq!(dangerous, ["/tokens/:id/restore"], "another dangerous route needs the approval of acts first");
    let pass: Vec<_> = ROUTES.iter().filter(|r| r.pass).map(|r| r.path).collect();
    assert_eq!(pass, ["/build/:id/status", "/build/:id/provenance", "/build/:id/binary", "/forge/install"]);
    let contents: Vec<_> = ROUTES.iter().filter(|r| r.contents).map(|r| r.path).collect();
    assert_eq!(contents, ["/build/:id/log", "/build/:id/log/stream", "/build/:id/binary"]);
    // Ordinary routes that show things of others: task 3 moves them under /admin.
    let others: Vec<_> = ROUTES.iter().filter(|r| r.foreign == Foreign::WithScopeAll).map(|r| r.path).collect();
    assert_eq!(others.len(), 7, "{others:?}");
}

#[test]
fn a_row_without_an_action_or_with_a_wrong_one_is_refused() {
    let base = ROUTES.iter().find(|r| r.path == "/whoami").unwrap();
    let row = |access, foreign| Route { access, foreign, ..base.clone() };
    for (access, foreign, why) in [
        (Access::Needs(&[]), Foreign::NoObject, "no action"),
        (Access::Needs(&[("job.reed", Scope::Own)]), Foreign::NoObject, "is not an action"),
        (Access::Needs(&[("job.create", Scope::All)]), Foreign::NeedsScopeAll, "has no scope"),
        (Access::Needs(&[("key.revoke", Scope::All)]), Foreign::NeedsScopeAll, "dangerous"),
        (Access::Needs(&[("job.create", Scope::Own)]), Foreign::WithScopeAll, "cannot widen"),
        (Access::Needs(&[("account.read", Scope::All)]), Foreign::NotFound, "nothing of others"),
    ] {
        let e = check(&row(access, foreign)).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

/// Without a role file a request holds exactly its built-in bundle.
#[tokio::test]
async fn a_request_holds_the_actions_of_its_bundle_and_no_more() {
    let shared = shared().await;
    let w = world(&shared);
    let tokens = Bundle::ALL.map(|b| (b, shared.jwt("someone", "koval-cli", &[b.role()])));
    w.state.auth.oidc.prepare(&tokens[0].1).await;
    let conn = w.state.conn.lock().unwrap();
    for (bundle, t) in tokens {
        let who = crate::auth::authenticate(&w.state.auth, &conn, &t, crate::clock::now(), 100, false).unwrap();
        for a in ACTIONS {
            for &scope in a.scopes {
                // A protected place keeps the dangerous ones of the bundle.
                let expected = a.in_bundle(bundle).is_some_and(|s| s >= scope);
                assert_eq!(who.rights.allows(a.name, scope), expected, "{} {} {}", bundle.role(), a.name, scope.word());
            }
        }
    }
}

/// Two sign-ins of one person with different roles, one between the two checks
/// of the other: neither changes what the other may do.
#[tokio::test]
async fn two_tokens_of_one_person_do_not_mix() {
    let shared = shared().await;
    let w = world(&shared);
    let strong = shared.jwt("ada", "koval-cli", &["koval-admin"]);
    let weak = shared.jwt("ada", "koval-panel", &["koval-read"]);
    for (token, status) in [(&strong, 200), (&weak, 403), (&strong, 200), (&weak, 403)] {
        assert_eq!(send(&w, "GET", "/tokens", Some(token), "", String::new()).await.status, status);
    }
    // Held at once, as two requests in flight hold them.
    let conn = w.state.conn.lock().unwrap();
    let now = crate::clock::now();
    let a = crate::auth::authenticate(&w.state.auth, &conn, &strong, now, 100, false).unwrap();
    let b = crate::auth::authenticate(&w.state.auth, &conn, &weak, now, 100, false).unwrap();
    assert_eq!(a.token.id, b.token.id);
    assert!(a.rights.allows("job.cancel", Scope::All));
    assert!(!b.rights.allows("job.create", Scope::Own));
    // The row is no source: its admin columns are never set.
    assert!(!db::is_token_admin(&conn, a.token.id).unwrap());
}

/// A row written by an earlier version is bound once, and the same `sub` of
/// another issuer is another person.
#[tokio::test]
async fn a_person_is_issuer_and_subject() {
    let shared = shared().await;
    let w = world(&shared);
    let issuer = shared.auth.config().issuer.clone();
    let token = shared.jwt("sub-1", "koval-cli", &["koval-build"]);
    let old = {
        let conn = w.state.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active, token_prefix, subject, kind) VALUES ('oidc$old', 'oidc:old', 't', 1, 'oidc', 'sub-1', 'person')",
            [],
        )
        .unwrap();
        let old = conn.last_insert_rowid();
        assert_eq!(db::bind_issuer(&conn, &issuer).unwrap(), 1);
        assert_eq!(db::bind_issuer(&conn, "https://other.example").unwrap(), 0, "bound once");
        old
    };
    assert_eq!(send(&w, "GET", "/whoami", Some(&token), "", String::new()).await.status, 200);
    let conn = w.state.conn.lock().unwrap();
    let rows = |conn: &rusqlite::Connection| -> i64 { conn.query_row("SELECT COUNT(*) FROM tokens WHERE subject = 'sub-1'", [], |r| r.get(0)).unwrap() };
    assert_eq!(rows(&conn), 1, "the old row is this person's");
    let other = db::upsert_principal(&conn, "https://other.example", "sub-1", db::KIND_PERSON, "oidc:x", "t").unwrap().0;
    assert_ne!(other.id, old);
    assert_eq!(rows(&conn), 2);
    assert_eq!(db::upsert_principal(&conn, &issuer, "sub-1", db::KIND_PERSON, "oidc:y", "t").unwrap().0.id, old);
}

/// What came in has a written kind; nothing is concluded from an end date.
#[tokio::test]
async fn break_glass_is_known_by_its_kind() {
    let shared = shared().await;
    let w = world(&shared);
    let ask = || send(&w, "GET", "/tokens", Some(GLASS), "", String::new());
    assert_eq!(ask().await.status, 200);
    w.state.conn.lock().unwrap().execute("UPDATE tokens SET kind = 'api_token'", []).unwrap();
    assert_eq!(ask().await.status, 401, "an end date alone lets nobody in");
}

/// The kinds of rows of an older database are filled in once.
#[test]
fn an_older_database_gets_issuer_and_kind() {
    let file = std::env::temp_dir().join(format!("koval_kind_{}.db", uuid::Uuid::new_v4()));
    {
        let conn = rusqlite::Connection::open(&file).unwrap();
        conn.execute_batch(
            "CREATE TABLE tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, token_hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
                created_at TEXT NOT NULL, is_active INTEGER NOT NULL, subject TEXT, expires_at TEXT);
             CREATE UNIQUE INDEX idx_tokens_subject ON tokens(subject) WHERE subject IS NOT NULL;
             INSERT INTO tokens (token_hash, name, created_at, is_active, subject, expires_at) VALUES
                ('a', 'person', 't', 1, 's', NULL), ('b', 'glass', 't', 1, NULL, '9999'), ('c', 'api', 't', 1, NULL, NULL);",
        )
        .unwrap();
    }
    for _ in 0..2 {
        let conn = db::init_db(&file).unwrap();
        let kinds: Vec<String> = conn
            .prepare("SELECT kind FROM tokens ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(kinds, ["person", "break_glass", "api_token"]);
    }
    std::fs::remove_file(&file).unwrap();
}

/// Roles of a root's own making, so that one of two actions can be missing;
/// the built-in bundles always have both.
#[tokio::test]
async fn a_route_with_two_actions_starts_nothing_with_one() {
    let shared = shared().await;
    let file = json!({
        "schema": 1,
        "roles": {
            "uploader": {"allow": ["pgo.write"]},
            "starter": {"allow": ["job.create"]},
            "pairer": {"allow": ["pair.create"]},
        },
        "providers": [{
            "issuer": shared.auth.config().issuer, "audience": "koval-api",
            "map": [
                {"provider_role": "koval-read", "koval_roles": ["koval-read"]},
                {"provider_role": "koval-build", "koval_roles": ["uploader"]},
                {"provider_role": "start", "koval_roles": ["starter"]},
                {"provider_role": "pair", "koval_roles": ["pairer"]},
            ],
            "clients": {"koval-cli": {"ceiling": ["koval-admin"]}},
        }],
    })
    .to_string();
    let checks = crate::rolemap::Checks { env_issuer: None, allow_no_admin: true, plugins: &Default::default() };
    shared.auth.set_map(crate::rolemap::read(file.as_bytes()).unwrap().check(&checks).unwrap());
    let w = world(&shared);
    let jobs = || -> i64 { w.state.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0)).unwrap() };
    let grants = || -> i64 { w.state.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM install_grants", [], |r| r.get(0)).unwrap() };
    let hardware: Value = json!(schema::HardwareProfile::default());
    let build = |phase: Value| json!({"project": PROJECT, "git_ref": "main", "hardware": hardware, "pgo_phase": phase}).to_string();

    // pgo.write without job.create: no upload, no job. (`koval-build` is mapped
    // to `uploader` alone here; the token needs a KOVAL name to come in at all.)
    let uploader = shared.jwt("uma", "koval-cli", &["koval-build"]);
    assert_eq!(send(&w, "GET", "/whoami", Some(&uploader), "", String::new()).await.status, 403, "no built-in role, so no self.read");
    let uploader = shared.jwt("uma", "koval-cli", &["koval-read", "koval-build"]);
    assert_eq!(send(&w, "GET", "/whoami", Some(&uploader), "", String::new()).await.status, 200);
    let me = db::principal_id_for_test(&w.state.conn.lock().unwrap(), "uma");
    let mine = job(&w, me, "done", "pgo_instrument");
    let before = jobs();
    let a = send(&w, "POST", &format!("/pgo/profiles/{mine}"), Some(&uploader), "multipart/form-data; boundary=X", "--X--\r\n".into()).await;
    assert_eq!(a.status, 403, "{}", a.body);
    assert!(a.body.contains("koval-build"), "{}", a.body);
    assert_eq!(jobs(), before);
    assert!(!w.dir.join("pgo_profiles").exists(), "nothing was written");

    // job.create without pgo.write: an ordinary build, no instrumented one.
    let starter = shared.jwt("sam", "koval-cli", &["koval-read", "start"]);
    let a = send(&w, "POST", "/build", Some(&starter), "application/json", build(json!("instrument"))).await;
    assert_eq!(a.status, 403, "{}", a.body);
    assert_eq!(jobs(), before);
    assert_eq!(send(&w, "POST", "/build", Some(&starter), "application/json", build(Value::Null)).await.status, 202);

    // pair.create without job.create: no code, or a pass would start the build.
    let pairer = shared.jwt("pia", "koval-cli", &["koval-read", "pair"]);
    let code = json!({"project": PROJECT, "ref": "main"}).to_string();
    assert_eq!(send(&w, "POST", "/install-codes", Some(&pairer), "application/json", code).await.status, 403);
    assert_eq!(grants(), 0);
}

#[test]
fn the_plugin_format_names_the_same_actions() {
    // Read as text: the server has no dependency on the format's crate yet.
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = here.ancestors().map(|d| d.join("formats/plugin/src/manifest.rs")).find(|p| p.is_file()).expect("formats/plugin");
    let text = std::fs::read_to_string(manifest).unwrap();
    let list = text.split_once("pub const CORE_ACTIONS: &[&str] = &[").expect("CORE_ACTIONS").1.split_once("];").unwrap().0;
    let theirs: std::collections::BTreeSet<&str> = list.split('"').skip(1).step_by(2).collect();
    let ours: std::collections::BTreeSet<&str> = ACTIONS.iter().map(|a| a.name).collect();
    assert_eq!(theirs, ours);
}

/// The other methods a row's path answers are behind its gate too, or refused.
#[tokio::test]
async fn no_method_gets_past_the_gate() {
    let shared = shared().await;
    let w = world(&shared);
    for (method, status) in [("HEAD", 401), ("OPTIONS", 405), ("PUT", 405)] {
        assert_eq!(send(&w, method, "/whoami", None, "", String::new()).await.status, status, "{method}");
    }
}

/// A live log of somebody else's job does not outlive the token that opened it.
#[test]
fn others_things_end_with_the_token() {
    use crate::rights::others_until;
    let skew = crate::oidc::CLOCK_SKEW_S as i64;
    assert!(others_until(true, Some(1000), 1000 + skew - 1));
    assert!(!others_until(true, Some(1000), 1000 + skew));
    assert!(others_until(true, None, i64::MAX), "break-glass: its row is looked up again");
    assert!(!others_until(false, None, 0));
}

/// An earlier version kept a lost role to build in `can_build`, which nothing
/// reads now: the upgrade ends what such a person had open, and nothing else.
#[test]
fn the_upgrade_ends_what_a_person_without_the_build_role_had_open() {
    let file = std::env::temp_dir().join(format!("koval_can_build_{}.db", uuid::Uuid::new_v4()));
    let (lost, kept) = {
        let conn = db::init_db(&file).unwrap();
        let grant = |sub: &str| {
            let row = db::upsert_principal(&conn, "https://id.example", sub, db::KIND_PERSON, sub, "t").unwrap().0.id;
            (row, crate::passes::make(&conn, row, PROJECT, "main", "127.0.0.1", crate::clock::unix_now()).unwrap().id)
        };
        let (lost, kept) = (grant("lost"), grant("kept"));
        conn.execute("UPDATE tokens SET can_build = 0 WHERE id = ?1", [lost.0]).unwrap();
        // As the earlier version left it: no written kind yet.
        conn.execute_batch("ALTER TABLE tokens DROP COLUMN kind;").unwrap();
        (lost.1, kept.1)
    };
    let conn = db::init_db(&file).unwrap();
    let ended = |id: i64| -> bool { conn.query_row("SELECT ended_at IS NOT NULL FROM install_grants WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
    assert!(ended(lost));
    assert!(!ended(kept));
    std::fs::remove_file(&file).unwrap();
}

/// What an older server knew about a lost role to build holds after the
/// upgrade: a token from before it makes no code and starts nothing.
#[tokio::test]
async fn the_upgrade_remembers_a_lost_role() {
    let shared = shared().await;
    let w = world(&shared);
    let now = crate::clock::unix_now();
    let token = |iat: i64| shared.key.mint(&with(&with(&shared.idp.claims(&["koval-build"]), "sub", json!("lost")), "iat", json!(iat)));
    let conn = db::init_db(":memory:").unwrap();
    let row = db::upsert_principal(&conn, &shared.auth.config().issuer, "lost", db::KIND_PERSON, "oidc:x", "t").unwrap().0.id;
    conn.execute("UPDATE tokens SET can_build = 0 WHERE id = ?1", [row]).unwrap();
    // As the older version left it.
    for column in ["kind", "build_iat", "no_build_iat", "newest_iat", "newest_rights"] {
        conn.execute(&format!("ALTER TABLE tokens DROP COLUMN {column}"), []).ok();
    }
    db::migrate_tokens_table(&conn).unwrap();
    assert!(matches!(crate::passes::make(&conn, row, PROJECT, "main", "x", now), Err(crate::passes::Refused::Role)));
    let (before, after) = (token(now - 60), token(now + 5));
    shared.auth.prepare(&before).await;
    let rights = |t: &str| crate::auth::authenticate(&w.state.auth, &conn, t, crate::clock::now(), 100, false).unwrap().rights;
    assert!(!rights(&before).allows("job.create", Scope::Own));
    assert!(rights(&after).allows("job.create", Scope::Own));
    crate::passes::make(&conn, row, PROJECT, "main", "x", now).unwrap();
}
