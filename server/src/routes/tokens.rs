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
fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<chrono::DateTime<chrono::Utc>, Response> {
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));

    let token_str = match auth_header {
        Some(t) => t,
        None => return Err((StatusCode::UNAUTHORIZED, "Missing or invalid authorization header").into_response()),
    };

    let now = chrono::Utc::now();
    let conn = state.conn.lock().unwrap();
    let token = match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Read) {
        Ok(t) => t,
        Err(e) => return Err(auth::error_response(&e)),
    };
    match db::is_token_admin(&conn, token.id) {
        Ok(true) => Ok(now),
        Ok(false) => Err((StatusCode::FORBIDDEN, "Access denied: Admin privileges required").into_response()),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)).into_response()),
    }
}

pub async fn create_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let now = match require_admin(&state, &headers) {
        Ok(n) => n,
        Err(r) => return r,
    };

    let payload: TokenRequest = match crate::routes::parse_json(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };

    let created_at = now.to_rfc3339();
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
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)).into_response(),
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
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)).into_response(),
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
    match db::revoke_token(&conn, id) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)).into_response(),
    }
}
