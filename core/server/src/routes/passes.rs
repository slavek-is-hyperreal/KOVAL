//! `/install-codes` (a person's codes and passes), `POST /install-pass` (the
//! installer's exchange) and what a pass may reach. A pass is known only to the
//! rows of `routes::table` that say so; every other route refuses it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Extension, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::auth;
use crate::rights::Caller;
use crate::db;
use crate::passes::{self, Refused};
use crate::routes::AppState;

pub fn refusal(e: Refused) -> Response {
    match e {
        Refused::Code => crate::apierr::err(StatusCode::FORBIDDEN, "The code is not valid. Make a new one on the device where you are signed in."),
        Refused::Pass => crate::apierr::err(StatusCode::FORBIDDEN, "The install pass is not valid any more."),
        Refused::Role => crate::apierr::err(StatusCode::FORBIDDEN, "role koval-build is required: a newer sign-in of yours came without it; sign in again"),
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

/// The address in `KOVAL_TRUSTED_PROXY`. The server does not start with a
/// value that is none: all clients would be counted as one without a word.
pub fn trusted_proxy(value: Option<&str>) -> Result<Option<IpAddr>, String> {
    let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Ok(None) };
    v.parse::<IpAddr>().map(|ip| Some(ip.to_canonical())).map_err(|_| {
        format!(
            "koval-server: KOVAL_TRUSTED_PROXY={v} is not an IP address (one address, without a port or a network).\n\
             koval-server: KOVAL_TRUSTED_PROXY={v} nie jest adresem IP (jeden adres, bez portu i bez sieci)."
        )
    })
}

/// One entry of `X-Forwarded-For`: an address, also in brackets, also with a port.
fn forwarded(entry: &str) -> Option<IpAddr> {
    let e = entry.trim();
    let bare = e.strip_prefix('[').and_then(|e| e.strip_suffix(']')).unwrap_or(e);
    bare.parse::<IpAddr>().or_else(|_| e.parse::<SocketAddr>().map(|a| a.ip())).ok().map(|ip| ip.to_canonical())
}

/// The address a request came from. Behind the proxy named by
/// `KOVAL_TRUSTED_PROXY` it is the last address that proxy added.
pub(super) fn address(headers: &HeaderMap, peer: Option<&ConnectInfo<SocketAddr>>) -> IpAddr {
    let peer = peer.map(|c| c.0.ip().to_canonical()).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let proxy = trusted_proxy(std::env::var("KOVAL_TRUSTED_PROXY").ok().as_deref()).ok().flatten();
    if proxy != Some(peer) {
        return peer;
    }
    last_forwarded(headers).unwrap_or(peer)
}

/// The last address in the last `X-Forwarded-For`: the one the named proxy added.
fn last_forwarded(headers: &HeaderMap) -> Option<IpAddr> {
    // What stands before the last comma came from the client, in whatever bytes.
    let last = headers.get_all("x-forwarded-for").iter().next_back()?.as_bytes().rsplit(|b| *b == b',').next()?;
    std::str::from_utf8(last).ok().and_then(forwarded)
}

/// The living pass of this request. It has the limits of a principal, counted
/// for itself.
pub fn pass_of(state: &AppState, conn: &rusqlite::Connection, raw: &str, poll: bool) -> Result<passes::Pass, Response> {
    let pass = passes::find(conn, raw, crate::clock::unix_now()).map_err(refusal)?;
    let limit = if poll { state.rate_limit_limit.saturating_mul(auth::POLL_LIMIT_FACTOR) } else { state.rate_limit_limit };
    if !state.auth.signin.passes.allowed(pass.id, poll, limit, Instant::now()) {
        return Err(auth::error_response(&auth::AuthError::RateLimitExceeded));
    }
    Ok(pass)
}

/// Status, result and provenance of one job: the owner, a request that reaches
/// others' jobs, or the pass that made it. Returns the pass's row, if a pass
/// asked.
pub fn may_read_job(state: &AppState, caller: &Caller, job_id: &str, not_found: &str) -> Result<Option<i64>, Response> {
    if let Some(pass) = &caller.pass {
        if pass.job_id.as_deref() != Some(job_id) {
            return Err(crate::apierr::err(StatusCode::NOT_FOUND, not_found));
        }
        return Ok(Some(pass.id));
    }
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    match db::job_accessible_to(&conn, job_id, caller.id, caller.others) {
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
        tracing::warn!("install pass {id}: {e}");
    }
}

#[derive(Deserialize)]
struct MakeRequest {
    project: String,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
}

/// `POST /install-codes`.
pub async fn make_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let owner = caller.id;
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
        .and_then(|()| crate::worker::validate_git_ref(&git_ref).map_err(String::from));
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
    if let Err(r) = crate::routes::still_written(&state) {
        return r;
    }
    let made = match passes::make(&conn, owner, &project, &git_ref, &from, crate::clock::unix_now()) {
        Ok(m) => m,
        Err(e) => return refusal(e),
    };
    tracing::info!("install code {}: made by principal {owner} from {from}", made.id);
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
pub async fn list_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    let owner = caller.id;
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    match passes::list(&conn, owner, crate::clock::unix_now()) {
        Ok(l) => (StatusCode::OK, Json(l)).into_response(),
        Err(e) => refusal(e.into()),
    }
}

/// `DELETE /install-codes/:id`: the code or pass ends, and the job it made
/// stops as with a revocation.
pub async fn withdraw_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(id): Path<i64>) -> Response {
    let owner = caller.id;
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let job = match passes::withdraw(&conn, owner, id, crate::clock::unix_now()) {
        Ok(Some(job)) => job,
        Ok(None) => return crate::apierr::err(StatusCode::NOT_FOUND, "no such code or pass"),
        Err(e) => return refusal(e.into()),
    };
    tracing::info!("install code {id}: withdrawn");
    if let Some(job) = job {
        const WHY: &str = koval_lang::known!("KV-C0001: cancelled: the install pass that asked for it was withdrawn");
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

/// Whether the body is announced as JSON. A web page can send another type to
/// any address without asking first, and also none (then a browser names the
/// page's `Origin`); a program without a type is let through.
fn announces_json(headers: &HeaderMap) -> bool {
    match headers.get(header::CONTENT_TYPE) {
        Some(t) => t.to_str().is_ok_and(|t| t.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json")),
        None => !headers.contains_key(header::ORIGIN),
    }
}

/// `POST /install-pass`: public, the code is the credential.
pub async fn exchange_handler(State(state): State<AppState>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap, body: Bytes) -> Response {
    // Before anything is counted.
    if !announces_json(&headers) {
        return crate::apierr::err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "The body must be application/json");
    }
    let from = address(&headers, peer.as_ref());
    let throttle = &state.auth.signin.codes;
    let now = Instant::now();
    if !throttle.allowed(from, now) {
        return refusal(Refused::TooMany("too many wrong codes from this address; wait a minute"));
    }
    // A pass is a right: none while it cannot be written down.
    let log = &state.auth.signin.log;
    if !log.may_give() {
        return crate::routes::table::log_down();
    }
    let answer = match serde_json::from_slice::<ExchangeRequest>(&body) {
        Ok(r) => {
            let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(r) = crate::routes::still_written(&state) {
                return r;
            }
            passes::exchange(&conn, &r.code, &r.project, &r.git_ref, &from.to_string(), crate::clock::unix_now())
        }
        Err(_) => Err((Refused::Code, None)),
    };
    match answer {
        Ok(e) => {
            tracing::info!("an install pass was given to {from}");
            secret(StatusCode::OK, serde_json::json!({"pass": e.pass, "maker": e.maker, "expires_in": passes::PASS_TTL_S}))
        }
        Err((e, note)) => {
            if let Some(note) = note {
                let conn = state.conn.clone();
                tokio::spawn(async move {
                    let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
                    if let Err(e) = note.write(&conn) {
                        tracing::warn!("why an install code was refused could not be stored: {e}");
                    }
                });
            }
            if matches!(e, Refused::Code) {
                log.unknown(from);
                throttle.wrong(from, now);
            }
            refusal(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_page_cannot_pass_for_a_program() {
        let headers = |list: &[(header::HeaderName, &'static str)]| list.iter().map(|(n, v)| (n.clone(), v.parse().unwrap())).collect::<HeaderMap>();
        let (kind, origin) = (header::CONTENT_TYPE, header::ORIGIN);
        for good in [&[][..], &[(kind.clone(), "application/json")], &[(kind.clone(), "Application/JSON; charset=utf-8")], &[(kind.clone(), "application/json"), (origin.clone(), "null")]] {
            assert!(announces_json(&headers(good)), "{good:?}");
        }
        for bad in [&[(kind.clone(), "text/plain")][..], &[(kind.clone(), "")], &[(kind, "text/plain; application/json")], &[(origin, "null")]] {
            assert!(!announces_json(&headers(bad)), "{bad:?}");
        }
    }

    #[test]
    fn only_the_last_entry_of_the_proxy_is_read() {
        let of = |lines: &[&[u8]]| {
            let mut headers = HeaderMap::new();
            for l in lines {
                headers.append("x-forwarded-for", header::HeaderValue::from_bytes(l).unwrap());
            }
            last_forwarded(&headers).map(|ip| ip.to_string())
        };
        let client = Some("203.0.113.9".to_string());
        assert_eq!(of(&[b"192.0.2.1, 203.0.113.9"]), client);
        assert_eq!(of(&[b"192.0.2.1", b"203.0.113.9"]), client);
        assert_eq!(of(&[b"\xff, 203.0.113.9"]), client, "whatever stands before it");
        assert_eq!(of(&[b"203.0.113.9, \xff"]), None);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn addresses_of_a_proxy_are_read_in_every_spelling() {
        for (entry, ip) in [(" 192.0.2.1", "192.0.2.1"), ("192.0.2.1:4711", "192.0.2.1"), ("::ffff:192.0.2.1", "192.0.2.1"), ("2001:db8::1", "2001:db8::1"), ("[2001:db8::1]", "2001:db8::1"), ("[2001:db8::1]:80", "2001:db8::1")] {
            assert_eq!(forwarded(entry), Some(ip.parse().unwrap()), "{entry}");
        }
        for entry in ["", "unknown", "_hidden", "192.0.2", "192.0.2.1:x", "[192.0.2.1"] {
            assert_eq!(forwarded(entry), None, "{entry}");
        }
        assert_eq!(trusted_proxy(Some("::ffff:127.0.0.1")), trusted_proxy(Some(" 127.0.0.1 ")));
        assert_eq!(trusted_proxy(Some(" ")), Ok(None));
        for bad in ["localhost", "10.0.0.0/8", "127.0.0.1:80", "127.0.0.1,10.0.0.1"] {
            let e = trusted_proxy(Some(bad)).unwrap_err();
            assert!(e.contains("is not an IP address") && e.contains("nie jest adresem IP"), "{e}");
        }
    }
}
