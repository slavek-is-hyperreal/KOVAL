use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use crate::auth;
use crate::db;
use crate::routes::AppState;

/// Returns the identity of the authenticated token: its name and whether it
/// has admin rights. Used by the web UI to decide what to show; every admin
/// action is still authorised server-side.
pub async fn whoami_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token_str = match headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    {
        Some(t) => t,
        None => return (StatusCode::UNAUTHORIZED, "Missing or invalid authorization header").into_response(),
    };

    let conn = state.conn.lock().unwrap();
    let token = match auth::authenticate_and_rate_limit(&conn, token_str, chrono::Utc::now(), state.rate_limit_limit) {
        Ok(t) => t,
        Err(e) => return (StatusCode::UNAUTHORIZED, e.to_string()).into_response(),
    };
    match db::is_token_admin(&conn, token.id) {
        Ok(is_admin) => (
            StatusCode::OK,
            Json(serde_json::json!({ "name": token.name, "is_admin": is_admin })),
        )
            .into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Database error").into_response(),
    }
}
