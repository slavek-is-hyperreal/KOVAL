//! Plugins over HTTP: seeing them, import by file name, throwing away what
//! waits, and switching off. Everything dangerous (consent, block, removal,
//! publishers, policy) has no route here: it is asked for as an act.
//!
//! The store comes as an `Extension<Arc<Store>>`, which `main` puts in front
//! of all routes.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use koval_log::event::Act as LogAct;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::plugins::{acts, begin, difference, locked, run, store::Store, tables, By, Refused, State as PluginState};
use crate::rights::Caller;
use crate::routes::AppState;

/// `reason` is for programs; `text` for people, in both languages.
pub(crate) fn refusal(e: &Refused) -> Response {
    let status = StatusCode::from_u16(e.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if let Refused::Failed(why) = e {
        return crate::apierr::err(status, why);
    }
    let said = e.said();
    let body = json!({"schema": 1, "code": crate::apierr::code_for(status), "message": said.en, "reason": e.word(), "text": said});
    (status, Json(body)).into_response()
}

fn answer(done: Result<Value, Refused>) -> Response {
    match done {
        Ok(v) => Json(v).into_response(),
        Err(e) => refusal(&e),
    }
}

/// `GET /plugins`: what is enabled, for everybody.
pub async fn enabled_handler(State(state): State<AppState>) -> Response {
    let conn = locked(&state.conn);
    let list = || -> Result<Value, Refused> {
        let mut plugins = Vec::new();
        for r in tables::list(&conn)?.into_iter().filter(|r| r.state == PluginState::Enabled) {
            let mut one = json!({"id": r.id, "version": r.version, "digest": r.digest, "kind": r.kind, "publisher": r.publisher});
            match acts::readable(&conn, &r.digest)? {
                Some(m) => {
                    (one["name"], one["summary"], one["license"]) = (json!(m.name), json!(m.summary), json!(m.license));
                }
                // It cannot start either ([`run::Ready`]).
                None => one["unreadable"] = json!(true),
            }
            plugins.push(one);
        }
        Ok(json!({"schema": 1, "plugins": plugins}))
    };
    answer(list())
}

/// For a list; the server's own messages say why something is missing.
fn shown<T>(read: Result<T, Refused>) -> Option<T> {
    read.map_err(|e| {
        let why = if let Refused::Failed(why) = &e { why.clone() } else { e.said().en };
        eprintln!("plugins: {why}");
    })
    .ok()
}

/// `GET /admin/plugins`: all of them, with publishers and policy.
pub async fn list_handler(State(state): State<AppState>) -> Response {
    let conn = locked(&state.conn);
    let list = || -> Result<Value, Refused> {
        // What cannot be read is `null` and does not hide the rest.
        let publishers = shown(tables::publishers(&conn)).map(|set| -> Vec<Value> {
            set.list().iter().map(|p| json!({"id": p.id, "name": p.name, "counter": p.counter, "keys": p.keys})).collect()
        });
        Ok(json!({"schema": 1, "plugins": tables::list(&conn)?, "publishers": publishers, "policy": shown(tables::policy(&conn))}))
    };
    answer(list())
}

/// `null`: nobody has looked into the package.
fn shown_findings(conn: &rusqlite::Connection, digest: &str) -> Result<Value, Refused> {
    Ok(tables::findings(conn, digest)?.map_or(Value::Null, |(r, sha384)| json!({"result": r.result(), "sha384": sha384, "totals": r.totals, "hosts": r.hosts, "own": r.own, "list": r.findings})))
}

/// `GET /admin/plugins/:digest`: with its manifest, what is new in it and what
/// was found in its files.
pub async fn show_handler(State(state): State<AppState>, Path(digest): Path<String>) -> Response {
    let conn = locked(&state.conn);
    let show = || -> Result<Value, Refused> {
        let row = tables::find(&conn, &digest)?.ok_or(Refused::NotFound)?;
        let m = acts::readable(&conn, &digest)?;
        let old = tables::in_use(&conn, &row.id)?.filter(|r| r.digest != digest);
        let before = match &old {
            None => None,
            Some(r) => acts::readable(&conn, &r.digest)?,
        };
        let new = before.zip(m.as_ref()).map(|(old, new)| difference::difference(&old, new));
        let jobs: Vec<Value> = run::jobs_of(&conn, &digest, 200)?.into_iter().map(|(id, status)| json!({"id": id, "status": status})).collect();
        Ok(json!({"schema": 1, "plugin": row, "manifest": m.as_deref(), "unreadable": m.is_none(), "in_use": old.map(|r| r.digest), "difference": new, "findings": shown_findings(&conn, &digest)?, "jobs": jobs}))
    };
    answer(show())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    file: String,
}

/// `POST /admin/plugins/import`: `{"file": "doctor-0.1.0.kovalplugin"}`, a name
/// in the import folder of the server.
pub async fn import_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Extension(store): Extension<Arc<Store>>, body: Bytes) -> Response {
    let asked: Import = match crate::routes::parse_json(&body) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let conn = state.conn.clone();
    let work = move || store.import(&conn, &asked.file, By::Person(caller.id), crate::clock::unix_now());
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(i)) => (StatusCode::CREATED, Json(json!({"schema": 1, "digest": i.digest, "id": i.id, "version": i.version, "state": i.state, "result": i.result}))).into_response(),
        Ok(Err(e)) => refusal(&e),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("plugin import: {e}")),
    }
}

/// `DELETE /admin/plugins/:digest`: throws away what was not authorized.
pub async fn throw_away_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Extension(store): Extension<Arc<Store>>, Path(digest): Path<String>) -> Response {
    let conn = state.conn.clone();
    let work = move || store.throw_away(&conn, &digest, By::Person(caller.id), crate::clock::unix_now());
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => refusal(&e),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("plugin store: {e}")),
    }
}

/// `POST /admin/plugins/:digest/disable`: goes on when the log cannot be
/// written, and to its end when whoever asked hangs up.
pub async fn disable_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(digest): Path<String>) -> Response {
    // Beginning and ending wait for the disk: outside the database's lock.
    let work = move || -> Result<(), Refused> {
        let row = tables::find(&locked(&state.conn), &digest)?.ok_or(Refused::NotFound)?;
        if row.state != PluginState::Enabled {
            return Err(Refused::State(row.state));
        }
        let log = &state.auth.signin.log;
        let begun = log.begun_on(caller.id, LogAct::PluginStop, tables::log_object(&digest)).ok().flatten();
        let done = (|| {
            let conn = locked(&state.conn);
            let tx = begin(&conn)?;
            acts::disable_in(&tx, &digest, By::Person(caller.id), crate::clock::unix_now())?;
            crate::logbook::committed(&tx, &begun)?;
            Ok(tx.commit()?)
        })();
        log.finish(caller.id, begun, done.is_ok());
        done
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => refusal(&e),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("switching a plugin off: {e}")),
    }
}

/// The blocked plugins that took part in `job`, for its status and its download.
pub fn blocked_in(state: &AppState, job: &str) -> Result<Vec<Value>, rusqlite::Error> {
    let blocked = run::blocked_plugins(&locked(&state.conn), job)?;
    Ok(blocked.iter().map(|r| json!({"id": r.id, "version": r.version, "digest": r.digest, "reason": r.reason})).collect())
}

/// Whether the query of a download holds the word for a blocked plugin.
pub fn accepts_blocked(query: Option<&str>) -> bool {
    query.is_some_and(|q| q.split('&').any(|p| p == "accept_blocked=true"))
}

/// Before the program of `job`, or a profile of it, is given out. `accepted`: the person wrote
/// `accept_blocked=true` for this one job. Both answers get their line.
#[allow(clippy::result_large_err)]
pub fn may_give_out(state: &AppState, caller: &Caller, job: &str, accepted: bool) -> Result<(), Response> {
    let plugins = blocked_in(state, job).map_err(|e| refusal(&e.into()))?;
    if plugins.is_empty() {
        return Ok(());
    }
    state.auth.signin.log.blocked_result(caller.id, caller.pass.as_ref().map(|p| p.id), caller.others, job, accepted);
    if accepted {
        return Ok(());
    }
    let said = crate::plugins::Said::from(koval_lang::text!("An administrator blocked a plugin that took part in this build. Take the program only if you know why; then ask for it with accept_blocked=true."));
    let body = json!({"schema": 1, "code": "KV-U0004", "message": said.en, "reason": "blocked_plugin", "text": said, "plugins": plugins});
    Err((StatusCode::CONFLICT, Json(body)).into_response())
}

#[cfg(test)]
#[path = "plugins_tests.rs"]
mod tests;
