use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use rusqlite::Connection;
use crate::queue::JobQueue;

pub mod build;
pub mod status;
pub mod binary;
pub mod webhooks;
pub mod tokens;
pub mod jobs;
pub mod guard;
pub mod install;
pub mod passes;
pub mod pgo;
pub mod plan;
pub mod plugin_api;
pub mod plugins;
pub mod root_acts;
pub mod notices;
pub mod whoami;
pub mod access;
pub mod acts;
pub mod factors;
pub mod auth_config;
pub mod log;
pub mod cancel;
pub mod provenance;
pub mod table;
pub mod events;

/// Parses a JSON request body. Handlers that use this take the raw body and
/// call it after authentication, so that its errors do not show the request
/// schema to an unauthenticated caller.
pub fn parse_json<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, axum::response::Response> {
    serde_json::from_slice(body).map_err(|e| {
        crate::apierr::err(axum::http::StatusCode::UNPROCESSABLE_ENTITY, format!("Invalid JSON body: {e}"))
    })
}

/// [`parse_json`] for a body that holds a secret: the parser's sentence repeats
/// values of the body, so the answer is always the same one.
pub fn parse_private_json<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, axum::response::Response> {
    serde_json::from_slice(body)
        .map_err(|_| crate::apierr::err(axum::http::StatusCode::UNPROCESSABLE_ENTITY, "Invalid JSON body: it has not the form this address takes"))
}

#[derive(Clone)]
pub struct AppState {
    pub conn: Arc<Mutex<Connection>>,
    pub queue: Arc<JobQueue>,
    pub artifacts_dir: PathBuf,
    pub rate_limit_limit: usize,
    pub auth: crate::auth::AuthSettings,
    /// Open log streams per principal and in total.
    pub streams: Arc<crate::live::StreamSlots>,
    /// Limits of `POST /plan`.
    pub plans: Arc<plan::PlanSettings>,
}

/// Middleware: loads missing OIDC signing keys (async) before the handler
/// authenticates synchronously.
pub async fn oidc_prefetch(
    axum::extract::State(state): axum::extract::State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let bearer = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|s| s.to_string());
    if let Some(t) = bearer {
        if crate::oidc::looks_like_jwt(&t) {
            state.auth.oidc.prepare(&t).await;
        }
    }
    next.run(req).await
}

/// What a handler refused, when it is not the first action of its route.
#[derive(Clone, Copy)]
pub(crate) struct Refusal(pub &'static str, pub crate::rolemap::Scope);

/// Marks a refusal whose line the handler has written itself.
#[derive(Clone, Copy)]
pub(crate) struct Told;

/// Marks an answer with contents of `job` that the address itself does not
/// name; `what` tells it from the other contents of that job.
#[derive(Clone)]
pub(crate) struct Read {
    pub job: String,
    pub what: String,
}

pub(crate) fn refused_as(mut response: axum::response::Response, action: &'static str, scope: crate::rolemap::Scope) -> axum::response::Response {
    response.extensions_mut().insert(Refusal(action, scope));
    response
}

/// Marks a refusal of somebody whose identity is known.
#[derive(Clone, Copy)]
pub(crate) struct KnownCaller;

/// The address of a request, as the limits and the event log count it.
pub(crate) fn caller_address(headers: &axum::http::HeaderMap, extensions: &axum::http::Extensions) -> std::net::IpAddr {
    passes::address(headers, extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>())
}

/// What is written and said about every request: a caller without a valid
/// identity is counted, and a change made while the log cannot be written says
/// so in its answer.
pub async fn noted(
    axum::extract::State(state): axum::extract::State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let log = state.auth.signin.log.clone();
    let from = caller_address(req.headers(), req.extensions());
    let changes = req.method() != axum::http::Method::GET;
    let mut response = next.run(req).await;
    if response.status() == axum::http::StatusCode::UNAUTHORIZED && response.extensions().get::<KnownCaller>().is_none() {
        log.unknown(from);
    }
    if changes && response.status().is_success() && !log.may_give() {
        response.headers_mut().insert("koval-log", axum::http::HeaderValue::from_static("not-written"));
    }
    response
}

/// Asked again under the database's lock, right before something is given or
/// started: the log may have stopped working since the request came in.
#[allow(clippy::result_large_err)]
pub(crate) fn still_written(state: &AppState) -> Result<(), axum::response::Response> {
    if state.auth.signin.log.may_give() {
        Ok(())
    } else {
        Err(table::log_down())
    }
}

/// A request is authenticated before it stores anything, each under its own
/// database lock. Call this under the lock that stores, so that nothing is
/// stored for a principal revoked in between.
#[allow(clippy::result_large_err)]
pub(crate) fn still_active(conn: &rusqlite::Connection, principal: i64) -> Result<(), axum::response::Response> {
    match crate::db::principal_is_active(conn, principal, crate::clock::now()) {
        Ok(true) => Ok(()),
        Ok(false) => Err(crate::auth::error_response(&crate::auth::AuthError::InactiveToken)),
        Err(e) => Err(crate::apierr::err(axum::http::StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e))),
    }
}
