//! What Guard knows (docs/guard.md): the state of the data, the verdict on a
//! build, open alerts, and exceptions.

use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use schema::guard::{GuardAllow, GuardExceptionRequest, GuardStatus, GUARD_SCHEMA};
use std::collections::HashMap;

use crate::apierr::err;
use crate::guard::{self, alerts, exceptions, store};
use crate::rights::Caller;
use crate::routes::AppState;

fn database(e: rusqlite::Error) -> Response {
    err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}"))
}

/// The caller's own; under `/admin` everybody's.
fn whose(caller: &Caller) -> Option<i64> {
    (!caller.others).then_some(caller.id)
}

pub async fn status_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    let guard = guard::of(&state.conn);
    let (database_, last_update) = (guard.data(), guard.last_update());
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let without = conn.query_row(
        "SELECT COUNT(*) FROM jobs j LEFT JOIN guard_jobs g ON g.job_id = j.id WHERE j.token_id = ?1 AND j.status = 'done' AND g.job_id IS NULL",
        [caller.id],
        |r| r.get(0),
    );
    let (builds_without_list, open_alerts) = match without.and_then(|w| Ok((w, alerts::open_count(&conn, caller.id)?))) {
        Ok(n) => n,
        Err(e) => return database(e),
    };
    // It names parts of what others build.
    let all = caller.rights.allows("job.read", crate::rolemap::Scope::All);
    let server = guard.server.found().filter(|_| all);
    let taken_back = match all.then(|| guard::known::taken_back(&conn)).transpose() {
        Ok(t) => t.unwrap_or_default(),
        Err(e) => return database(e),
    };
    Json(GuardStatus {
        schema: GUARD_SCHEMA,
        policy: guard.settings.floor.word().to_string(),
        database: database_,
        last_update,
        builds_compared_at: guard.compared_at(),
        builds_without_list,
        open_alerts,
        taken_back,
        server,
    })
    .into_response()
}

/// The verdict of a build with every part of it.
pub async fn build_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(job_id): Path<String>) -> Response {
    if let Err(r) = crate::routes::passes::may_read_job(&state, &caller, &job_id, "Job not found") {
        return r;
    }
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = serde_json::json!({ "schema": GUARD_SCHEMA, "job": job_id });
    store::add_to_status(&conn, &job_id, &mut out);
    if out.get("guard").is_none() {
        return err(StatusCode::NOT_FOUND, "This build has no Guard verdict: it did not get as far, or it is from before Guard");
    }
    match store::list_of(&conn, &job_id).and_then(|l| l.map(|l| store::components(&conn, &l)).transpose()) {
        Ok(components) => out["components"] = serde_json::json!(components),
        Err(e) => return database(e),
    }
    Json(out).into_response()
}

pub async fn alerts_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Query(q): Query<HashMap<String, String>>) -> Response {
    let open_only = q.get("closed").map(String::as_str) != Some("true");
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    alerts::list(&conn, whose(&caller), open_only, 500).map_or_else(database, |l| Json(l).into_response())
}

pub async fn exceptions_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    exceptions::list(&conn, whose(&caller)).map_or_else(database, |l| Json(l).into_response())
}

/// Checks the `guard` member of a request before anything is stored.
#[allow(clippy::result_large_err)]
pub fn check_request(state: &AppState, caller: &Caller, options: &schema::BuildOptions) -> Result<(), Response> {
    let Some(g) = &options.guard else { return Ok(()) };
    let bad = |m: String| err(StatusCode::BAD_REQUEST, m);
    if let Some(p) = &g.policy {
        crate::advisories::check::Policy::parse(p).map_err(bad)?;
    }
    if g.allow.len() > 100 {
        return Err(bad("guard: at most 100 exceptions in a request".to_string()));
    }
    for a in &g.allow {
        exceptions::checked(a, false).map_err(bad)?;
    }
    if !g.allow.is_empty() {
        caller.require("guard.allow").map_err(|r| crate::routes::refused_as(r, "guard.allow", crate::rolemap::Scope::Own))?;
        may_allow(state, false)?;
    }
    Ok(())
}

/// When the server's own policy is `deny`, only an administrator accepts.
#[allow(clippy::result_large_err)]
fn may_allow(state: &AppState, by_admin: bool) -> Result<(), Response> {
    let deny = guard::of(&state.conn).settings.floor == crate::advisories::check::Policy::Deny;
    if deny && !by_admin {
        return Err(err(StatusCode::FORBIDDEN, "The policy of this server is deny: only an administrator can allow an advisory (koval guard allow --all)"));
    }
    Ok(())
}

/// Keeps the exceptions of a build request, all or none; call it before the
/// job is stored, so that a refusal leaves no job behind.
#[allow(clippy::result_large_err)]
pub fn keep_request(conn: &rusqlite::Connection, job: &crate::queue::Job) -> Result<(), Response> {
    keep(conn, job).map_err(|e| match e.starts_with("guard:") {
        true => err(StatusCode::BAD_REQUEST, e),
        false => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    })
}

fn keep(conn: &rusqlite::Connection, job: &crate::queue::Job) -> Result<(), String> {
    let asked = job.options.guard.as_ref().map_or(0, |g| g.allow.len());
    if asked > 0 {
        exceptions::room(conn, job.token_id, asked)?;
    }
    for a in job.options.guard.iter().flat_map(|g| &g.allow) {
        exceptions::add(conn, job.token_id, &store::program_of(job), &exceptions::checked(a, false)?)?;
    }
    Ok(())
}

/// `POST /guard/exceptions`: for the caller's own builds. Under `/admin`: for
/// everybody who builds the program. Each needs `guard.allow` in its scope.
pub async fn allow_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, body: axum::body::Bytes) -> Response {
    let q: GuardExceptionRequest = match crate::routes::parse_json(&body) {
        Ok(q) => q,
        Err(r) => return r,
    };
    if let Err(e) = crate::worker::validate_project_url(&q.program.project).and_then(|()| crate::source::check_request(&q.program.project)) {
        return err(StatusCode::BAD_REQUEST, &*e);
    }
    let names = [&q.program.package, &q.program.binary];
    if names.into_iter().flatten().any(|n| !super::build::is_valid_cargo_name(n)) {
        return err(StatusCode::BAD_REQUEST, "Invalid package or binary name");
    }
    let asked = GuardAllow { advisory: q.advisory, component: q.component, version: q.version, reason: q.reason, until: q.until };
    let exception = match exceptions::checked(&asked, caller.others) {
        Ok(e) => e,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if let Err(r) = may_allow(&state, caller.others) {
        return r;
    }
    let program = store::program(&q.program.project, q.program.package.as_deref(), q.program.binary.as_deref());
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(r) = crate::routes::still_active(&conn, caller.id) {
        return r;
    }
    if let Err(r) = crate::routes::still_written(&state) {
        return r;
    }
    let made = exceptions::add(&conn, caller.id, &program, &exception).and_then(|id| Ok((id, exceptions::list(&conn, Some(caller.id)).map_err(|e| e.to_string())?)));
    match made {
        Ok((id, list)) => (StatusCode::CREATED, Json(list.into_iter().find(|e| e.id == id))).into_response(),
        Err(e) if e.starts_with("guard:") => err(StatusCode::BAD_REQUEST, e),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn end_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(id): Path<i64>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    // Not asked: whether the log can be written. What ends an exception makes
    // the server stricter, and that always works (docs/log.md).
    if let Err(r) = crate::routes::still_active(&conn, caller.id) {
        return r;
    }
    match exceptions::end(&conn, id, caller.id, caller.others) {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => err(StatusCode::NOT_FOUND, "Exception not found"),
        Err(e) => database(e),
    }
}
