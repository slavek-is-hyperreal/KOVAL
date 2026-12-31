//! What root did on the server (`crate::acts::root`), for each administrator
//! until that person has seen it.

use axum::body::Bytes;
use axum::extract::{Extension, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use koval_lang::text;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::acts::act::Line;
use crate::acts::factor::Standing;
use crate::acts::root::{self, Told};
use crate::rights::{Caller, Kind};
use crate::rolemap::Scope;
use crate::routes::AppState;

/// The header of every answer to an administrator who has not seen all: how
/// many there are.
pub const HEADER: &str = "koval-root-acts";

fn shown(a: &Told) -> Value {
    let at = crate::clock::Timestamp::from_second(a.at).map(crate::clock::stored).unwrap_or_default();
    // `sudo`: what the command found in its environment; whoever is root can
    // write any name there.
    let by = if a.release.is_some() { "release list" } else { "root" };
    json!({"id": a.id, "at": at, "act": a.act, "name": a.name, "by": by, "release": a.release, "sudo_claims": a.sudo, "text": a.text})
}

fn answer(done: Result<Value, rusqlite::Error>) -> Response {
    match done {
        Ok(v) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Which {
    /// Everything, newest first, and not only what is new for this person.
    #[serde(default)]
    all: bool,
    /// With `all`: only what is older than this number.
    before: Option<i64>,
}

/// `GET /admin/root-acts`. Reading marks nothing as seen.
pub async fn list_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Query(q): Query<Which>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    answer((|| {
        let (acts, unseen) = if q.all { (root::list(&conn, q.before)?, root::count_unseen(&conn, caller.id)?) } else { root::unseen(&conn, caller.id)? };
        Ok(json!({"schema": 1, "acts": acts.iter().map(shown).collect::<Vec<_>>(), "unseen": unseen}))
    })())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    ids: Vec<i64>,
}

/// `POST /admin/root-acts/seen`: this person has seen just these. Whoever has
/// added a computer proves with it that it is them: else a stolen sign-in could
/// put the acts out of their sight.
pub async fn seen_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, standing: Option<Extension<Standing>>, body: Bytes) -> Response {
    let Ok(seen) = serde_json::from_slice::<Seen>(&body) else {
        return crate::apierr::err(StatusCode::UNPROCESSABLE_ENTITY, "the body must be {\"ids\": [number, ...]}");
    };
    if seen.ids.len() as i64 > root::LISTED {
        return crate::apierr::err(StatusCode::UNPROCESSABLE_ENTITY, "too many numbers at once");
    }
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if !standing.is_some_and(|s| s.part_open) {
        match state.auth.signin.factors.works_for(&conn, caller.id) {
            Ok(false) => {}
            Ok(true) => {
                let said = Line::from(text!("You have a second factor here: open the administrator's part first (koval unlock, or your phone code in the panel), so that nobody else can hide this from you."));
                return (StatusCode::FORBIDDEN, Json(json!({"schema": 1, "code": crate::apierr::code_for(StatusCode::FORBIDDEN), "reason": "part", "message": said.en, "text": said}))).into_response();
            }
            Err(e) => return answer(Err(e)),
        }
    }
    answer(root::seen(&conn, caller.id, &seen.ids).and_then(|()| Ok(json!({"schema": 1, "unseen": root::count_unseen(&conn, caller.id)?}))))
}

/// How many acts this caller is still to be shown; `None`: none, or it is
/// nobody who reads them.
pub fn waiting_for(state: &AppState, caller: &Caller) -> Option<i64> {
    if caller.kind != Kind::Person || !caller.rights.allows("audit.read", Scope::All) {
        return None;
    }
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    root::count_unseen(&conn, caller.id).ok().filter(|n| *n > 0)
}

#[cfg(test)]
#[path = "root_acts_tests.rs"]
mod tests;
