//! One's own notices (`crate::notices`): what was not looked at yet, and how
//! one is told. Nothing here shows or changes anything of somebody else, but
//! the dangerous acts, which every administrator is to see.

use axum::body::Bytes;
use axum::extract::{Extension, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use koval_lang::text;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::acts::act::Line;
use crate::acts::factor::Standing;
use crate::notices::{self, Choice};
use crate::rights::{Caller, Kind};
use crate::rolemap::Scope;
use crate::routes::AppState;
use koval_log::event::{Event, Ident, Subject};

/// The header of every answer to an administrator who has not looked at all
/// dangerous acts: how many there are.
pub const HEADER: &str = "koval-acts-unseen";

fn lock(state: &AppState) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    state.conn.lock().unwrap_or_else(|e| e.into_inner())
}

fn answer(done: Result<Value, rusqlite::Error>) -> Response {
    match done {
        Ok(v) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {e}")),
    }
}

fn no(status: StatusCode, reason: &str, said: Line, more: Value) -> Response {
    let mut body = json!({"schema": 1, "code": crate::apierr::code_for(status), "reason": reason, "message": said.en, "text": said});
    if let (Some(body), Some(more)) = (body.as_object_mut(), more.as_object()) {
        body.extend(more.clone());
    }
    (status, Json(body)).into_response()
}

/// `GET /notices`. Reading marks nothing as seen.
pub async fn list_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    answer(notices::unseen(&lock(&state), caller.id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    #[serde(default)]
    acts: Vec<i64>,
    #[serde(default)]
    notices: Vec<notices::SeenNotice>,
}

/// `POST /notices/seen`: this person has looked at just these. Whoever has a
/// second factor proves with it that it is them, as for the acts of root.
pub async fn seen_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, standing: Option<Extension<Standing>>, body: Bytes) -> Response {
    let Ok(seen) = serde_json::from_slice::<Seen>(&body) else {
        return crate::apierr::err(StatusCode::UNPROCESSABLE_ENTITY, "the body must be {\"acts\": [number, ...], \"notices\": [{\"id\": number, \"count\": number}, ...]}");
    };
    if (seen.acts.len() + seen.notices.len()) as i64 > 2 * notices::LISTED {
        return crate::apierr::err(StatusCode::UNPROCESSABLE_ENTITY, "too many numbers at once");
    }
    let conn = lock(&state);
    if !standing.is_some_and(|s| s.part_open) {
        match state.auth.signin.factors.works_for(&conn, caller.id) {
            Ok(false) => {}
            Ok(true) => {
                let said = text!("You have a second factor here: open the administrator's part first (koval unlock, or your phone code in the panel), so that nobody else can hide this from you.");
                return no(StatusCode::FORBIDDEN, "part", said.into(), json!({}));
            }
            Err(e) => return answer(Err(e)),
        }
    }
    answer(notices::seen(&conn, caller.id, &seen.acts, &seen.notices, crate::clock::unix_now()).and_then(|()| Ok(json!({"schema": 1, "unseen_acts": notices::unseen_acts(&conn, caller.id)?}))))
}

/// `GET /notices/choices`.
pub async fn choices_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    answer(notices::settings(&lock(&state), caller.id, state.auth.signin.mailer.is_some()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    reason: String,
    way: String,
}

/// `POST /notices/choices`: one reason. Less of what is told at once at first
/// is an act that a person approves.
pub async fn choose_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, body: Bytes) -> Response {
    let read = serde_json::from_slice::<Set>(&body).ok().and_then(|s| {
        let reason = notices::find(&s.reason)?;
        Some((reason, Choice::of(reason, &s.way)?))
    });
    let Some((reason, new)) = read else {
        return no(StatusCode::UNPROCESSABLE_ENTITY, "form", text!("There is no such reason or way: GET /notices/choices names them.").into(), json!({}));
    };
    let log = &state.auth.signin.log;
    let done = (|| -> Result<Option<Response>, rusqlite::Error> {
        let conn = lock(&state);
        let tx = crate::acts::begin(&conn)?;
        if !crate::db::principal_is_active(&tx, caller.id, crate::clock::now())? {
            return Ok(Some(crate::auth::error_response(&crate::auth::AuthError::InactiveToken)));
        }
        let old = notices::choice(&tx, caller.id, reason)?;
        if notices::lowers(reason, old, new) {
            let ask = json!({"ask": {"act": "notice.lower", "object": reason.word, "values": {"way": new.word()}}, "koval": format!("koval admin notices set {} {}", reason.word, new.word())});
            return Ok(Some(no(StatusCode::CONFLICT, "notice_lower", text!("Nothing was changed: to be told less of this is a dangerous act that you approve.").into(), ask)));
        }
        if old != new {
            if !log.may_give() {
                return Ok(Some(super::table::log_down()));
            }
            notices::write(&tx, caller.id, reason, old, new)?;
            tx.commit()?;
            if let Some(what) = Ident::new(&format!("{}.{}", reason.word, new.word())) {
                log.record(&crate::acts::by(caller.id), Event::Changed { kind: Subject::Notice, what });
            }
        }
        Ok(None)
    })();
    match done {
        Ok(Some(refusal)) => refusal,
        Ok(None) => answer(Ok(json!({"schema": 1, "reason": reason.word, "way": new.word()}))),
        Err(e) => answer(Err(e)),
    }
}

/// How many dangerous acts this caller is still to be shown; `None`: none, or
/// it is nobody who has to look at them.
pub fn waiting_for(state: &AppState, caller: &Caller) -> Option<i64> {
    if caller.kind != Kind::Person || !caller.rights.allows("notice.write", Scope::Own) {
        return None;
    }
    notices::unseen_acts(&lock(state), caller.id).ok().filter(|n| *n > 0)
}
