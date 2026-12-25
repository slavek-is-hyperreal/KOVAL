use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use schema::WebhookRequest;
use crate::auth;
use crate::db;
use crate::routes::AppState;

pub async fn register_webhook_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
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
        match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Build) {
            Ok(t) => t,
            Err(e) => return auth::error_response(&e),
        }
    };
    let payload: WebhookRequest = match crate::routes::parse_json(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };

    let created_at = crate::clock::stored(now);
    let conn = state.conn.lock().unwrap();
    if let Err(r) = crate::routes::still_active(&conn, token.id) {
        return r;
    }
    let existing = match db::get_webhooks_for_token(&conn, token.id) {
        Ok(list) => list.len(),
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    };
    if let Err(msg) = crate::webhook::validate_registration(
        &payload.url,
        &payload.secret,
        existing,
        &crate::webhook::WebhookOptions::from_env(),
    ) {
        return crate::apierr::err(StatusCode::BAD_REQUEST, msg);
    }
    match db::insert_webhook(&conn, token.id, &payload.url, &payload.secret, &created_at) {
        Ok(id) => (StatusCode::CREATED, Json(serde_json::json!({ "id": id }))).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

pub async fn list_webhooks_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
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
    match db::get_webhooks_for_token(&conn, token.id) {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

pub async fn delete_webhook_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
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
    match db::deactivate_webhook(&conn, id, token.id) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(rusqlite::Error::QueryReturnedNoRows) => crate::apierr::err(StatusCode::NOT_FOUND, "Webhook not found or does not belong to token"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
