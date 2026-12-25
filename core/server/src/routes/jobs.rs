use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use crate::auth;
use crate::db;
use crate::routes::AppState;

/// Lists the last 50 jobs for the authenticated developer token, or (with
/// `?all=true`, administrators only) of every token.
pub async fn list_jobs_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let all = q.get("all").map(|v| v == "true").unwrap_or(false);
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));

    let token_str = match auth_header {
        Some(t) => t,
        None => return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"),
    };

    let now = crate::clock::now();
    let token = {
        let conn = state.conn.lock().unwrap();
        match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Read) {
            Ok(t) => t,
            Err(e) => return auth::error_response(&e),
        }
    };

    let conn = state.conn.lock().unwrap();
    let list = if all {
        match db::is_token_admin(&conn, token.id) {
            Ok(true) => db::get_recent_jobs_all(&conn, 50),
            Ok(false) => return crate::apierr::err(StatusCode::FORBIDDEN, "Access denied: Admin privileges required for all=true"),
            Err(e) => Err(e),
        }
    } else {
        db::get_recent_jobs(&conn, token.id, 50)
    };
    match list {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
