//! A person's own second factor over HTTP (`crate::factors`): seeing it and
//! adding a computer with a one-time code. Nothing here shows or changes
//! anything of somebody else.

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Extension, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::factors::{self, Door, No, Room};
use crate::rights::Caller;
use crate::routes::AppState;
use crate::parts::{self, NotSigned, Sender, Signed};
use koval_log::event::{Event, Why};
use koval_provenance::proof::Refusal;

fn private(status: StatusCode, body: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn no(status: StatusCode, reason: &str, message: &str) -> Response {
    private(status, json!({"schema": 1, "code": crate::apierr::code_for(status), "reason": reason, "message": message}))
}

pub fn clock(ahead: i64) -> Response {
    private(StatusCode::FORBIDDEN, json!({"schema": 1, "code": "KV-A0003", "reason": "clock", "ahead": ahead, "message": "The clock of this computer and that of the server differ too much."}))
}

fn waiting(s: u32) -> Response {
    let mut r = private(StatusCode::TOO_MANY_REQUESTS, json!({"schema": 1, "code": "KV-R0001", "reason": "wait", "wait": s, "message": "Not now; send a new proof after so many seconds."}));
    r.headers_mut().insert(header::RETRY_AFTER, s.into());
    r
}

/// One line a minute says that too many tries were made in somebody's name.
fn tell_crowd(state: &AppState, caller: &Caller, door: Door) {
    let why = match door {
        Door::Code => Why::WrongCode,
        Door::Part => Why::WrongProof,
        Door::Other => Why::NoPermission,
    };
    if state.auth.signin.factors.tell(door, caller.id) {
        state.auth.signin.log.record(&crate::acts::by(caller.id), Event::FactorDenied { why });
    }
}

/// The answer to a refusal, and its line in the event log.
fn refused(state: &AppState, caller: &Caller, door: Door, room: Room, why: No) -> Response {
    // Beyond the room every wrong try has one answer.
    let why = match why {
        No::Proof | No::Code if room == Room::Shared => No::Crowded,
        why => why,
    };
    let (word, mut answer) = match why {
        No::Form(what) => return no(StatusCode::UNPROCESSABLE_ENTITY, "form", what),
        No::Unavailable => return no(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "This server cannot check codes now; its administrator finds the reason in its log."),
        No::Log => return super::table::log_down(),
        No::Failed(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
        No::Crowded => {
            tell_crowd(state, caller, door);
            let mut r = no(StatusCode::TOO_MANY_REQUESTS, "crowded", "Too many tries in your name within a minute. If they are not yours, somebody else is signed in as you: sign out everywhere at your identity provider.");
            r.headers_mut().insert(header::RETRY_AFTER, 60.into());
            return r;
        }
        No::TooMany => return no(StatusCode::CONFLICT, "too_many", "You have ten computers here; remove one first."),
        No::NotFound => return no(StatusCode::NOT_FOUND, "not_found", "You have no second factor with this number."),
        No::Last => return no(StatusCode::CONFLICT, "last", "This is the last second factor of the last administrator who has used one in the last 30 days: add another one first."),
        No::KnownKey => return no(StatusCode::CONFLICT, "known_key", "This key was added before; make a new one."),
        No::Wait(s) => return waiting(s),
        No::Clock { ahead } => (Why::WrongProof, clock(ahead)),
        No::Program => (Why::NoPermission, no(StatusCode::FORBIDDEN, "program", "Only a sign-in made with koval (the client koval-cli) can do this.")),
        No::Proof => (Why::WrongProof, no(StatusCode::FORBIDDEN, "proof", "The proof does not fit this key, person, name and server address.")),
        No::Code => (Why::WrongCode, no(StatusCode::FORBIDDEN, "code", "This code is not valid for you. Ask for a new one.")),
    };
    match room {
        Room::Own => drop(state.auth.signin.log.record(&crate::acts::by(caller.id), Event::FactorDenied { why: word })),
        _ => tell_crowd(state, caller, door),
    }
    answer.extensions_mut().insert(super::Told);
    answer
}

/// `GET /factors`: one's own, and the address that stands in proofs.
pub async fn list_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    let service = &state.auth.signin.factors;
    let (address, identity) = koval_provenance::proof::server_parts(service.name());
    let listed = {
        let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
        factors::person(&conn, caller.id).and_then(|who| Ok((who, factors::list(&conn, caller.id, service.name())?)))
    };
    match listed {
        Ok(((issuer, subject), all)) => {
            private(StatusCode::OK, json!({"schema": 1, "address": address, "identity": identity, "person": {"issuer": issuer, "subject": subject}, "factors": all}))
        }
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    code: String,
    name: String,
    /// The public key, base64.
    key: String,
    proof: String,
}

/// `POST /factors/computers`: the key of this computer becomes a factor.
pub async fn add_computer_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, peer: Option<ConnectInfo<std::net::SocketAddr>>, headers: HeaderMap, body: Bytes) -> Response {
    let from = super::passes::address(&headers, peer.as_ref());
    let door = if caller.client == "koval-cli" { Door::Code } else { Door::Other };
    let room = state.auth.signin.factors.room(door, caller.id, crate::signin::address_key(from), state.rate_limit_limit);
    let refused = |why| refused(&state, &caller, door, room, why);
    if room == Room::None {
        return refused(No::Crowded);
    }
    // Not with the sign-in of any other program: whoever takes that could enrol
    // with a code that the person types there. It says nothing about which
    // program sends this: `koval-cli` is a public client.
    if door == Door::Other {
        return refused(No::Program);
    }
    // The parser's own message could repeat the code.
    let Ok(add) = serde_json::from_slice::<Add>(&body) else { return refused(No::Form("The JSON body has not the right form.")) };
    let Ok(key) = base64::engine::general_purpose::STANDARD.decode(&add.key) else { return refused(No::Form("The key is not base64.")) };
    let s = state.clone();
    let id = caller.id;
    let done = tokio::task::spawn_blocking(move || {
        let new = factors::NewComputer { person: id, code: &add.code, name: &add.name, public_key: &key, proof: &add.proof, crowded: room == Room::Shared };
        s.auth.signin.factors.add_computer(&s.conn, &new, &s.auth.signin.log)
    })
    .await;
    match done {
        Ok(Ok(id)) => private(StatusCode::CREATED, json!({"schema": 1, "id": id})),
        Ok(Err(why)) => refused(why),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenPart {
    /// The fresh public key, base64.
    key: String,
    /// `full` or `read`.
    level: String,
    proof: String,
}

/// `POST /parts`: from now on requests signed with this key are from `koval`
/// on an added computer.
pub async fn open_part_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, peer: Option<ConnectInfo<std::net::SocketAddr>>, headers: HeaderMap, body: Bytes) -> Response {
    let from = super::passes::address(&headers, peer.as_ref());
    let door = if caller.client == "koval-cli" { Door::Part } else { Door::Other };
    let room = state.auth.signin.factors.room(door, caller.id, crate::signin::address_key(from), state.rate_limit_limit);
    let refused = |why| refused(&state, &caller, door, room, why);
    if room == Room::None {
        return refused(No::Crowded);
    }
    if door == Door::Other {
        return refused(No::Program);
    }
    let Ok(open) = serde_json::from_slice::<OpenPart>(&body) else { return refused(No::Form("The JSON body has not the right form.")) };
    let Some(level) = parts::level_of(&open.level) else { return refused(No::Form("The level is full or read.")) };
    let Ok(key) = base64::engine::general_purpose::STANDARD.decode(&open.key) else { return refused(No::Form("The key is not base64.")) };
    let (s, c) = (state.clone(), caller.clone());
    let done = tokio::task::spawn_blocking(move || {
        let service = &s.auth.signin.factors;
        service.parts.open(&s.conn, Sender { person: c.id, client: &c.client }, &key, level, &open.proof, service.name(), &s.auth.signin.log)
    })
    .await;
    match done {
        Ok(Ok(())) => {
            let until = crate::clock::Timestamp::from_second(crate::clock::unix_now() + parts::LONGEST_S).map(crate::clock::stored).unwrap_or_default();
            private(StatusCode::CREATED, json!({"schema": 1, "level": parts::level_word(level), "until": until, "idle": parts::IDLE_S}))
        }
        Ok(Err(why)) => refused(why),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// `DELETE /parts`: closes the part this request was signed with.
pub async fn close_part_handler(State(state): State<AppState>, signed: Option<Extension<Signed>>) -> Response {
    let Some(signed) = signed else { return unsigned(NotSigned::Part) };
    state.auth.signin.factors.parts.close(&signed.key);
    StatusCode::NO_CONTENT.into_response()
}

/// `DELETE /factors/:id`: one's own, with the administrator's part open. A
/// stolen sign-in alone cannot take a person's computers away.
pub async fn remove_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, signed: Option<Extension<Signed>>, axum::extract::Path(id): axum::extract::Path<String>) -> Response {
    if signed.is_none() {
        return unsigned(NotSigned::Part);
    }
    let Ok(id) = id.parse::<i64>() else { return refused(&state, &caller, Door::Part, Room::Own, No::NotFound) };
    let done = factors::remove(&state.conn.lock().unwrap_or_else(|e| e.into_inner()), caller.id, id, state.auth.signin.factors.name());
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(why) => refused(&state, &caller, Door::Part, Room::Own, why),
    }
}

/// The answer to a request whose proof is not taken.
pub fn unsigned(why: NotSigned) -> Response {
    let wait = |s: i64| waiting(u32::try_from(s).unwrap_or(60));
    match why {
        NotSigned::Part => no(StatusCode::FORBIDDEN, "part", "The administrator's part is not open for this key (any more; a restart of the server closes it). Open it again: koval unlock. Without it: koval lock."),
        NotSigned::Proof(Refusal::Clock { ahead }) => clock(ahead),
        NotSigned::Proof(Refusal::JustStarted { wait: s }) => wait(s),
        NotSigned::Proof(Refusal::Busy) => wait(60),
        NotSigned::Proof(_) => no(StatusCode::FORBIDDEN, "proof", "The proof does not fit this request, or was used before."),
    }
}

pub fn read_only() -> Response {
    no(StatusCode::FORBIDDEN, "read_only", "The administrator's part is open for reading lists and states only.")
}
