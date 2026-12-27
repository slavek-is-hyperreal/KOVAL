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

use crate::factors::{self, No};
use crate::rights::Caller;
use crate::routes::AppState;
use koval_log::event::{Event, Why};

fn private(status: StatusCode, body: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn no(status: StatusCode, reason: &str, message: &str) -> Response {
    private(status, json!({"schema": 1, "code": crate::apierr::code_for(status), "reason": reason, "message": message}))
}

/// The answer to a refusal, and its one line in the event log.
fn refused(state: &AppState, caller: &Caller, why: No) -> Response {
    let (word, mut answer) = match why {
        No::Form(what) => return no(StatusCode::UNPROCESSABLE_ENTITY, "form", what),
        No::Unavailable => return no(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "This server cannot check codes now; its administrator finds the reason in its log."),
        No::Log => return super::table::log_down(),
        No::Failed(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
        No::Crowded => {
            let mut r = no(StatusCode::TOO_MANY_REQUESTS, "crowded", "Too many tries within a minute.");
            r.headers_mut().insert(header::RETRY_AFTER, 60.into());
            return r;
        }
        No::TooMany => return no(StatusCode::CONFLICT, "too_many", "You have ten computers here; remove one first."),
        No::KnownKey => return no(StatusCode::CONFLICT, "known_key", "This key was added before; make a new one."),
        No::Clock { ahead } => (
            Why::WrongProof,
            private(StatusCode::FORBIDDEN, json!({"schema": 1, "code": "KV-A0003", "reason": "clock", "ahead": ahead, "message": "The clock of this computer and that of the server differ too much."})),
        ),
        No::Program => (Why::NoPermission, no(StatusCode::FORBIDDEN, "program", "Only a sign-in made with koval (the client koval-cli) can add a computer.")),
        No::Proof => (Why::WrongProof, no(StatusCode::FORBIDDEN, "proof", "The proof does not fit this key, person, name and server address.")),
        No::Code => (Why::WrongCode, no(StatusCode::FORBIDDEN, "code", "This code is not valid for you. Ask for a new one.")),
    };
    state.auth.signin.log.record(&crate::acts::by(caller.id), Event::FactorDenied { why: word });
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
    // Not with the sign-in of any other program: whoever takes that could enrol
    // with a code that the person types there. It says nothing about which
    // program sends this: `koval-cli` is a public client.
    if caller.client != "koval-cli" {
        return refused(&state, &caller, No::Program);
    }
    // The parser's own message could repeat the code.
    let Ok(add) = serde_json::from_slice::<Add>(&body) else { return refused(&state, &caller, No::Form("The JSON body has not the right form.")) };
    let Ok(key) = base64::engine::general_purpose::STANDARD.decode(&add.key) else { return refused(&state, &caller, No::Form("The key is not base64.")) };
    let from = super::passes::address(&headers, peer.as_ref());
    let crowded = !state.auth.signin.factors.has_room(caller.id, crate::signin::address_key(from), state.rate_limit_limit);
    let s = state.clone();
    let id = caller.id;
    let done = tokio::task::spawn_blocking(move || {
        let new = factors::NewComputer { person: id, code: &add.code, name: &add.name, public_key: &key, proof: &add.proof, crowded };
        s.auth.signin.factors.add_computer(&s.conn, &new, &s.auth.signin.log)
    })
    .await;
    match done {
        Ok(Ok(id)) => private(StatusCode::CREATED, json!({"schema": 1, "id": id})),
        Ok(Err(why)) => refused(&state, &caller, why),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
