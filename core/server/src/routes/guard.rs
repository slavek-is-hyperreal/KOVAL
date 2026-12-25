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
use crate::rolemap::Bundle;
use crate::routes::AppState;

fn database(e: rusqlite::Error) -> Response {
    err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}"))
}

/// The owner to look for: the caller, or everybody with `?all=true`.
#[allow(clippy::result_large_err)]
fn whose(caller: &Caller, q: &HashMap<String, String>) -> Result<Option<i64>, Response> {
    match q.get("all").map(String::as_str) == Some("true") {
        true if !caller.others => Err(err(StatusCode::FORBIDDEN, "Access denied: Admin privileges required for all=true")),
        true => Ok(None),
        false => Ok(Some(caller.id)),
    }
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
    Json(GuardStatus {
        schema: GUARD_SCHEMA,
        policy: guard.settings.floor.word().to_string(),
        database: database_,
        last_update,
        builds_compared_at: guard.compared_at(),
        builds_without_list,
        open_alerts,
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
    let owner = match whose(&caller, &q) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let open_only = q.get("closed").map(String::as_str) != Some("true");
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    alerts::list(&conn, owner, open_only, 500).map_or_else(database, |l| Json(l).into_response())
}

pub async fn exceptions_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Query(q): Query<HashMap<String, String>>) -> Response {
    let owner = match whose(&caller, &q) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    exceptions::list(&conn, owner).map_or_else(database, |l| Json(l).into_response())
}

pub fn is_admin(caller: &Caller) -> bool {
    caller.rights.holds_bundle(Bundle::Admin)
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
        exceptions::checked(a, is_admin(caller)).map_err(bad)?;
    }
    if !g.allow.is_empty() {
        may_allow(state, caller)?;
    }
    Ok(())
}

/// When the server's own policy is `deny`, only an administrator accepts.
#[allow(clippy::result_large_err)]
fn may_allow(state: &AppState, caller: &Caller) -> Result<(), Response> {
    let deny = guard::of(&state.conn).settings.floor == crate::advisories::check::Policy::Deny;
    if deny && !is_admin(caller) {
        return Err(err(StatusCode::FORBIDDEN, "The policy of this server is deny: only an administrator can allow an advisory"));
    }
    Ok(())
}

/// Keeps the exceptions of a build request; call it when the job is stored.
pub fn keep_request(conn: &rusqlite::Connection, caller: &Caller, job: &crate::queue::Job) -> Result<(), String> {
    for a in job.options.guard.iter().flat_map(|g| &g.allow) {
        exceptions::add(conn, job.token_id, &store::program_of(job), &exceptions::checked(a, is_admin(caller))?)?;
    }
    Ok(())
}

pub async fn allow_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, body: axum::body::Bytes) -> Response {
    let q: GuardExceptionRequest = match crate::routes::parse_json(&body) {
        Ok(q) => q,
        Err(r) => return r,
    };
    if let Err(e) = crate::source::check_request(&q.program.project) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    let names = [&q.program.package, &q.program.binary];
    if names.into_iter().flatten().any(|n| !super::build::is_valid_cargo_name(n)) {
        return err(StatusCode::BAD_REQUEST, "Invalid package or binary name");
    }
    let asked = GuardAllow { advisory: q.advisory, component: q.component, version: q.version, reason: q.reason, until: q.until };
    let exception = match exceptions::checked(&asked, is_admin(&caller)) {
        Ok(e) => e,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if let Err(r) = may_allow(&state, &caller) {
        return r;
    }
    let program = store::program(&q.program.project, q.program.package.as_deref(), q.program.binary.as_deref());
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(r) = crate::routes::still_active(&conn, caller.id) {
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
    match exceptions::end(&conn, id, caller.id, is_admin(&caller)) {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => err(StatusCode::NOT_FOUND, "Exception not found"),
        Err(e) => database(e),
    }
}
