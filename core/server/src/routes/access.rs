//! Requests for access (`crate::access_request`). `/access/request` is for a
//! person whom the provider vouches for and who has no role here yet, so it
//! stands outside the gate and checks the token itself; everything else is for
//! administrators. Nothing here gives a right: that does only root's role file.

use std::net::SocketAddr;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Extension, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use super::passes::{address, bearer};
use crate::access_request::{self as access, Person, Refused};
use crate::auth;
use crate::oidc::Verified;
use crate::rights::Caller;
use crate::routes::AppState;

/// The answer holds a secret or is about one person: nothing on the way keeps it.
fn private(status: StatusCode, body: serde_json::Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// A refusal in the common shape, with one word more (`reason`) for programs
/// that show their own sentence in the person's language.
fn no(status: StatusCode, reason: &str, message: &str, wait_s: Option<u32>) -> Response {
    let body = json!({"schema": 1, "code": crate::apierr::code_for(status), "message": message, "reason": reason});
    let mut answer = private(status, body);
    if let Some(s) = wait_s {
        answer.headers_mut().insert(header::RETRY_AFTER, s.into());
    }
    answer
}

fn refusal(e: Refused) -> Response {
    let (status, reason, wait) = match &e {
        Refused::Code => (StatusCode::FORBIDDEN, "wrong_password", None),
        Refused::TooManyWrong => (StatusCode::TOO_MANY_REQUESTS, "too_many_wrong", Some(24 * 3600)),
        Refused::Waiting => (StatusCode::CONFLICT, "waiting", None),
        Refused::Number => (StatusCode::FORBIDDEN, "unusual_number", None),
        Refused::TooManyOpen => (StatusCode::CONFLICT, "too_many_open", None),
        Refused::Role => (StatusCode::FORBIDDEN, "role_lost", None),
        Refused::Failed(m) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {m}")),
    };
    no(status, reason, &e.text().english(), wait)
}

fn failed(e: rusqlite::Error) -> Response {
    refusal(e.into())
}

/// Who asks. The database is locked by the caller.
#[allow(clippy::result_large_err)]
fn person(state: &AppState, conn: &rusqlite::Connection, headers: &HeaderMap) -> Result<Verified, Response> {
    let raw = bearer(headers).ok_or_else(|| crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"))?;
    auth::vouched_person(&state.auth, conn, raw, crate::clock::now()).map_err(|e| auth::error_response(&e))
}

/// `GET /access/request`: what the person may tell an administrator, and
/// whether a request of theirs waits.
pub async fn mine_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let known = match person(&state, &conn, &headers) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let d = &known.decision;
    match access::waiting_since(&conn, d.issuer(), d.subject()) {
        Ok(since) => private(
            StatusCode::OK,
            json!({
                "schema": 1, "issuer": d.issuer(), "number": d.subject(),
                "has_role": !d.koval_roles().is_empty(), "waiting_since": since,
            }),
        ),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct Ask {
    password: String,
}

/// `POST /access/request`: uses an invitation password up.
pub async fn ask_handler(State(state): State<AppState>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap, body: Bytes) -> Response {
    let from = address(&headers, peer.as_ref());
    let (throttle, now) = (&state.auth.signin.access, Instant::now());
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let known = match person(&state, &conn, &headers) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let d = &known.decision;
    if !d.koval_roles().is_empty() {
        return no(StatusCode::CONFLICT, "has_role", "You have a role here already.", None);
    }
    // An account has five tries a day; whoever has many accounts has one address.
    if !throttle.allowed(from, now) {
        return no(StatusCode::TOO_MANY_REQUESTS, "address", "Too many wrong invitation passwords from this address; wait a minute.", Some(60));
    }
    let asked: Ask = match crate::routes::parse_private_json(&body) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let who = Person {
        issuer: d.issuer(),
        subject: d.subject(),
        name: known.name.as_deref(),
        email: known.email.as_deref(),
        email_verified: known.email_verified,
    };
    let mailer = state.auth.signin.mailer.as_deref();
    match access::ask(&conn, &who, &asked.password, crate::clock::unix_now(), mailer) {
        Ok(id) => {
            eprintln!("request for access {id}: made from {from}");
            private(StatusCode::CREATED, json!({"schema": 1, "id": id, "number": d.subject()}))
        }
        Err(e) => {
            if !matches!(e, Refused::Failed(_) | Refused::Waiting) {
                // Past the limit nothing is tried, and nothing more is written.
                if !matches!(e, Refused::TooManyWrong) {
                    state.auth.signin.log.password_wrong(known.name.as_deref(), from);
                }
                throttle.wrong(from, now);
            }
            refusal(e)
        }
    }
}

#[derive(Deserialize)]
struct Invite {
    #[serde(default)]
    label: String,
}

/// `POST /admin/access/invitations`: a new password, shown this one time.
pub async fn invite_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, body: Bytes) -> Response {
    let asked: Invite = match crate::routes::parse_json(&body) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(r) = crate::routes::still_active(&conn, caller.id) {
        return r;
    }
    if let Err(r) = crate::routes::still_written(&state) {
        return r;
    }
    match access::invite(&conn, caller.id, &asked.label, crate::clock::unix_now()) {
        Ok(made) => {
            eprintln!("invitation {}: made by principal {}", made.id, caller.id);
            private(StatusCode::CREATED, json!({"schema": 1, "id": made.id, "password": made.code, "expires_at": made.expires_at}))
        }
        Err(e) => refusal(e),
    }
}

/// `GET /admin/access/invitations`: everybody's, without the passwords.
pub async fn invitations_handler(State(state): State<AppState>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    match access::invitations(&conn, crate::clock::unix_now()) {
        Ok(list) => private(StatusCode::OK, json!(list)),
        Err(e) => failed(e),
    }
}

/// `DELETE /admin/access/invitations/:id`: whoever made it.
pub async fn withdraw_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(id): Path<i64>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    match access::withdraw(&conn, id, crate::clock::unix_now()) {
        Ok(true) => {
            eprintln!("invitation {id}: withdrawn by principal {}", caller.id);
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => crate::apierr::err(StatusCode::NOT_FOUND, "no such open invitation"),
        Err(e) => failed(e),
    }
}

/// `GET /admin/access/requests`: the open ones, and whether mail can be sent.
pub async fn requests_handler(State(state): State<AppState>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let mail_server = state.auth.signin.mailer.is_some();
    let trouble = match crate::mail::last_trouble(&conn) {
        Ok(t) => t.filter(|_| mail_server).map(|t| t.english()),
        Err(e) => return failed(e),
    };
    match access::requests(&conn) {
        Ok(list) => private(StatusCode::OK, json!({"schema": 1, "mail_server": mail_server, "mail_trouble": trouble, "requests": list})),
        Err(e) => failed(e),
    }
}

/// `DELETE /admin/access/requests/:id`: dealt with. It gives nothing and tells nobody.
pub async fn close_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(id): Path<i64>) -> Response {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    match access::close(&conn, id, crate::clock::unix_now()) {
        Ok(true) => {
            eprintln!("request for access {id}: closed by principal {}", caller.id);
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => crate::apierr::err(StatusCode::NOT_FOUND, "no such open request"),
        Err(e) => failed(e),
    }
}
