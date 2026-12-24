use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use schema::{TokenRequest, TokenResponse};
use crate::auth;
use crate::db;
use crate::routes::AppState;

/// Authenticates the caller and requires the admin flag on the token record.
#[allow(clippy::result_large_err)]
fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<(crate::clock::Timestamp, i64), Response> {
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));

    let token_str = match auth_header {
        Some(t) => t,
        None => return Err(crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header")),
    };

    let now = crate::clock::now();
    let conn = state.conn.lock().unwrap();
    let token = match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Read) {
        Ok(t) => t,
        Err(e) => return Err(auth::error_response(&e)),
    };
    match db::is_token_admin(&conn, token.id) {
        Ok(true) => Ok((now, token.id)),
        Ok(false) => Err(crate::apierr::err(StatusCode::FORBIDDEN, "Access denied: Admin privileges required")),
        Err(e) => Err(crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e))),
    }
}

pub async fn create_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (now, _) = match require_admin(&state, &headers) {
        Ok(n) => n,
        Err(r) => return r,
    };

    let payload: TokenRequest = match crate::routes::parse_json(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };

    let created_at = crate::clock::stored(now);
    let conn = state.conn.lock().unwrap();
    match auth::create_token(&conn, &payload.name, &created_at, false) {
        Ok((id, plaintext_token)) => {
            let response = TokenResponse {
                id,
                plaintext_token,
                name: payload.name,
            };
            (StatusCode::CREATED, Json(response)).into_response()
        }
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

/// `GET /tokens`: API tokens. OIDC principal rows are hidden unless
/// `?include_oidc=true`.
pub async fn list_tokens_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let include_oidc = q.get("include_oidc").map(|v| v == "true").unwrap_or(false);
    if let Err(r) = require_admin(&state, &headers) {
        return r;
    }

    let conn = state.conn.lock().unwrap();
    match db::get_active_token_records(&conn, include_oidc) {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

pub async fn delete_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = require_admin(&state, &headers) {
        return r;
    }

    let conn = state.conn.lock().unwrap();
    match db::token_exists(&conn, id) {
        Ok(true) => {}
        Ok(false) => return crate::apierr::err(StatusCode::NOT_FOUND, "no such token"),
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
    // The lock is held until the running jobs are told to stop, so that no
    // job starts or ends in between.
    let running = match db::revoke_token(&conn, id) {
        Ok(running) => running,
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    };
    for job in running {
        match crate::live::get(&job) {
            // A job that is already signing its result finishes, as with a
            // cancel request.
            Some(live) => {
                live.request_cancel_because(crate::worker::OWNER_REVOKED_MSG);
            }
            // No worker runs it: only the record to close.
            None => {
                if let Err(e) = db::finish_job(&conn, &job, "cancelled", &crate::clock::now_stored(), Some(crate::worker::OWNER_REVOKED_MSG)) {
                    return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e));
                }
            }
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

/// `POST /tokens/:id/restore`: unblocks a Keycloak principal that an
/// administrator revoked. Legacy tokens stay revoked (400): their secret was
/// shown once and a revoked one may be compromised.
pub async fn restore_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    let (now, admin_id) = match require_admin(&state, &headers) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let conn = state.conn.lock().unwrap();
    let by = db::principal_subject(&conn, admin_id).unwrap_or_else(|_| format!("legacy:{admin_id}"));
    match db::restore_principal(&conn, id, &by, &crate::clock::stored(now)) {
        Ok(db::RestoreOutcome::Restored) | Ok(db::RestoreOutcome::AlreadyActive) => StatusCode::NO_CONTENT.into_response(),
        Ok(db::RestoreOutcome::NotAPrincipal) => crate::apierr::err(StatusCode::BAD_REQUEST, "KV-U0004 bad_request: only Keycloak principal rows can be restored; a revoked legacy token stays revoked, create a new one"),
        Ok(db::RestoreOutcome::NotFound) => crate::apierr::err(StatusCode::NOT_FOUND, "KV-N0001 not_found: no such token"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
