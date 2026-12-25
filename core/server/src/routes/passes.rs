//! `/install-codes` (a person's codes and passes), `POST /install-pass` (the
//! installer's exchange) and what a pass may reach. A pass is known to four
//! handlers only; every other route refuses it (`auth::authenticate_request`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::auth::{self, Need};
use crate::db;
use crate::passes::{self, Refused};
use crate::routes::AppState;

pub fn refusal(e: Refused) -> Response {
    match e {
        Refused::Code => crate::apierr::err(StatusCode::FORBIDDEN, "The code is not valid. Make a new one on the device where you are signed in."),
        Refused::Pass => crate::apierr::err(StatusCode::FORBIDDEN, "The install pass is not valid any more."),
        Refused::TooMany(why) => crate::apierr::err_retry(StatusCode::TOO_MANY_REQUESTS, why, 60),
        Refused::Failed(m) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {m}")),
    }
}

/// The answer holds a secret: nothing on the way keeps it.
fn secret(status: StatusCode, body: serde_json::Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).and_then(|s| s.strip_prefix("Bearer "))
}

fn missing() -> Response {
    crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header")
}

/// The address a request came from. Behind the proxy named by
/// `KOVAL_TRUSTED_PROXY` it is the last address that proxy added.
fn address(headers: &HeaderMap, peer: Option<&ConnectInfo<SocketAddr>>) -> IpAddr {
    let peer = peer.map(|c| c.0.ip().to_canonical()).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let proxy: Option<IpAddr> = std::env::var("KOVAL_TRUSTED_PROXY").ok().and_then(|p| p.trim().parse().ok());
    if proxy != Some(peer) {
        return peer;
    }
    let forwarded = headers.get_all("x-forwarded-for").iter().next_back().and_then(|h| h.to_str().ok());
    forwarded.and_then(|v| v.rsplit(',').next()).and_then(|v| v.trim().parse().ok()).unwrap_or(peer)
}

/// The living pass of this request, counted against its maker like any other
/// request of theirs.
pub fn pass_of(state: &AppState, conn: &rusqlite::Connection, raw: &str, poll: bool) -> Result<passes::Pass, Response> {
    let pass = passes::find(conn, raw, crate::clock::unix_now()).map_err(refusal)?;
    auth::rate_limit_check(conn, pass.owner, crate::clock::now(), state.rate_limit_limit, poll).map_err(|e| auth::error_response(&e))?;
    Ok(pass)
}

/// Status, result and provenance of one job: the owner, an administrator, or
/// the pass that made it (and no administrator's rights come with a pass).
/// Returns the pass's row, if a pass asked.
pub fn may_read_job(state: &AppState, headers: &HeaderMap, job_id: &str, need: Need, not_found: &str) -> Result<Option<i64>, Response> {
    let raw = bearer(headers).ok_or_else(missing)?;
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if raw.starts_with(passes::PASS_PREFIX) {
        let pass = pass_of(state, &conn, raw, need == Need::Poll)?;
        if pass.job_id.as_deref() != Some(job_id) {
            return Err(crate::apierr::err(StatusCode::NOT_FOUND, not_found));
        }
        return Ok(Some(pass.id));
    }
    let token = auth::authenticate_request(&state.auth, &conn, raw, crate::clock::now(), state.rate_limit_limit, need)
        .map_err(|e| auth::error_response(&e))?;
    match db::job_accessible_to(&conn, job_id, token.id) {
        Ok(true) => Ok(None),
        Ok(false) => Err(crate::apierr::err(StatusCode::NOT_FOUND, not_found)),
        Err(e) => Err(crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {e}"))),
    }
}

/// The pass's job has ended for the installer.
pub fn wind_down(state: &AppState, pass: Option<i64>) {
    let Some(id) = pass else { return };
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(e) = passes::wind_down(&conn, id, crate::clock::unix_now()) {
        eprintln!("install pass {id}: {e}");
    }
}

/// A person who may build: signed in at the identity provider with their own
/// account. Not break-glass, not a service account, not a pass.
fn person(state: &AppState, headers: &HeaderMap, need: Need) -> Result<i64, Response> {
    let raw = bearer(headers).ok_or_else(missing)?;
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let token = auth::authenticate_request(&state.auth, &conn, raw, crate::clock::now(), state.rate_limit_limit, need)
        .map_err(|e| auth::error_response(&e))?;
    let service = &state.auth.oidc.config().service_clients;
    match state.auth.oidc.verify(raw) {
        Ok(identity) if !service.contains(&identity.azp) => Ok(token.id),
        _ => Err(crate::apierr::err(StatusCode::FORBIDDEN, "Codes are made by a person signed in with their own account")),
    }
}

#[derive(Deserialize)]
struct MakeRequest {
    project: String,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
}

/// `POST /install-codes`.
pub async fn make_handler(State(state): State<AppState>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap, body: Bytes) -> Response {
    let owner = match person(&state, &headers, Need::Build) {
        Ok(id) => id,
        Err(r) => return r,
    };
    let request: MakeRequest = match crate::routes::parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let git_ref = request.git_ref.filter(|r| !r.is_empty()).unwrap_or_else(|| "HEAD".to_string());
    let project = request.project;
    let checked = crate::routes::install::validate_install_project(&project)
        .and_then(|()| if project.starts_with("https://") { Ok(()) } else { Err("The project is an https:// address") })
        .map_err(String::from)
        .and_then(|()| crate::source::check_request(&project).map_err(|e| e.to_string()))
        .and_then(|()| crate::worker::validate_git_ref(&git_ref));
    if let Err(e) = checked {
        return crate::apierr::err(StatusCode::BAD_REQUEST, e);
    }
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let public = std::env::var("KOVAL_PUBLIC_URL").ok();
    let server = match crate::routes::install::resolve_server_url(host, public.as_deref()) {
        Ok(u) => u,
        Err(e) => return crate::apierr::err(StatusCode::BAD_REQUEST, e),
    };
    let from = address(&headers, peer.as_ref()).to_string();
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(r) = crate::routes::still_active(&conn, owner) {
        return r;
    }
    let made = match passes::make(&conn, owner, &project, &git_ref, &from, crate::clock::unix_now()) {
        Ok(m) => m,
        Err(e) => return refusal(e),
    };
    eprintln!("install code {}: made by principal {owner} from {from}", made.id);
    let command = crate::routes::install::command_line(&server, &project, &git_ref);
    secret(
        StatusCode::CREATED,
        serde_json::json!({
            "id": made.id, "code": made.code, "expires_in": passes::CODE_TTL_S, "server": server,
            "project": project, "ref": git_ref, "command": command,
        }),
    )
}

/// `GET /install-codes`: one's own.
pub async fn list_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let owner = match person(&state, &headers, Need::Read) {
        Ok(id) => id,
        Err(r) => return r,
    };
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    match passes::list(&conn, owner, crate::clock::unix_now()) {
        Ok(l) => (StatusCode::OK, Json(l)).into_response(),
        Err(e) => refusal(e.into()),
    }
}

/// `DELETE /install-codes/:id`: the code or pass ends, and the job it made
/// stops as with a revocation.
pub async fn withdraw_handler(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    let owner = match person(&state, &headers, Need::Read) {
        Ok(id) => id,
        Err(r) => return r,
    };
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let job = match passes::withdraw(&conn, owner, id, crate::clock::unix_now()) {
        Ok(Some(job)) => job,
        Ok(None) => return crate::apierr::err(StatusCode::NOT_FOUND, "no such code or pass"),
        Err(e) => return refusal(e.into()),
    };
    eprintln!("install code {id}: withdrawn");
    if let Some(job) = job {
        const WHY: &str = "KV-C0001: cancelled: the install pass that asked for it was withdrawn";
        let now = crate::clock::now_stored();
        let stopped = db::cancel_queued_job(&conn, &job, &now, WHY).and_then(|queued| {
            if queued || db::get_job_status(&conn, &job)?.is_none_or(|s| s.status != "building") {
                return Ok(());
            }
            match crate::live::get(&job) {
                Some(live) => {
                    live.request_cancel_because(WHY);
                    Ok(())
                }
                None => db::finish_job(&conn, &job, "cancelled", &now, Some(WHY)).map(drop),
            }
        });
        if let Err(e) = stopped {
            return refusal(e.into());
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
struct ExchangeRequest {
    code: String,
    project: String,
    #[serde(rename = "ref")]
    git_ref: String,
}

/// `POST /install-pass`: public, the code is the credential.
pub async fn exchange_handler(State(state): State<AppState>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap, body: Bytes) -> Response {
    let from = address(&headers, peer.as_ref());
    let throttle = &state.auth.signin.codes;
    let now = Instant::now();
    if !throttle.allowed(from, now) {
        return refusal(Refused::TooMany("too many wrong codes from this address; wait a minute"));
    }
    let answer = match serde_json::from_slice::<ExchangeRequest>(&body) {
        Ok(r) => {
            let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
            passes::exchange(&conn, &r.code, &r.project, &r.git_ref, &from.to_string(), crate::clock::unix_now())
        }
        Err(_) => Err((Refused::Code, None)),
    };
    match answer {
        Ok(e) => {
            eprintln!("install pass: given to {from}");
            secret(StatusCode::OK, serde_json::json!({"pass": e.pass, "maker": e.maker, "expires_in": passes::PASS_TTL_S}))
        }
        Err((e, note)) => {
            if let Some(note) = note {
                let conn = state.conn.clone();
                tokio::spawn(async move {
                    let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                    if let Err(e) = note.write(&conn) {
                        eprintln!("install code: {e}");
                    }
                });
            }
            if matches!(e, Refused::Code) {
                throttle.wrong(from, now);
            }
            refusal(e)
        }
    }
}
