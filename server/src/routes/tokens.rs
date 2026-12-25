use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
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

/// `GET /tokens`: the principals of the identity provider (blocked ones too,
/// so that an administrator finds the id to restore) and the break-glass
/// token that is still good. `?include_oidc` of older clients changes nothing.
pub async fn list_tokens_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let now = match require_admin(&state, &headers) {
        Ok((now, _)) => now,
        Err(r) => return r,
    };
    let conn = state.conn.lock().unwrap();
    match db::get_principal_records(&conn, now) {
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
/// administrator revoked. Anything else stays revoked (400): a secret that was
/// revoked may be compromised.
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
        Ok(db::RestoreOutcome::NotAPrincipal) => crate::apierr::err(StatusCode::BAD_REQUEST, "KV-U0004 bad_request: only principals of the identity provider can be restored; a revoked token stays revoked"),
        Ok(db::RestoreOutcome::NotFound) => crate::apierr::err(StatusCode::NOT_FOUND, "KV-N0001 not_found: no such principal"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
