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
        None => return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"),
    };

    let conn = state.conn.lock().unwrap();
    let token = match auth::authenticate_request(&state.auth, &conn, token_str, crate::clock::now(), state.rate_limit_limit, auth::Need::Read) {
        Ok(t) => t,
        Err(e) => return auth::error_response(&e),
    };
    match db::is_token_admin(&conn, token.id) {
        Ok(is_admin) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "name": token.name,
                "is_admin": is_admin,
                "sub": db::principal_subject(&conn, token.id).unwrap_or_default(),
            })),
        )
            .into_response(),
        Err(_) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error"),
    }
}
