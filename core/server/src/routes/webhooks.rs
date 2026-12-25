use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use schema::WebhookRequest;
use crate::rights::Caller;
use crate::db;
use crate::routes::AppState;

pub async fn register_webhook_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    body: axum::body::Bytes,
) -> Response {
    let now = crate::clock::now();
    let payload: WebhookRequest = match crate::routes::parse_json(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };

    let created_at = crate::clock::stored(now);
    let conn = state.conn.lock().unwrap();
    if let Err(r) = crate::routes::still_active(&conn, caller.id) {
        return r;
    }
    let existing = match db::get_webhooks_for_token(&conn, caller.id) {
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
    match db::insert_webhook(&conn, caller.id, &payload.url, &payload.secret, &created_at) {
        Ok(id) => {
            state.auth.signin.log.learn(&payload.secret);
            (StatusCode::CREATED, Json(serde_json::json!({ "id": id }))).into_response()
        }
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

pub async fn list_webhooks_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
) -> Response {

    let conn = state.conn.lock().unwrap();
    match db::get_webhooks_for_token(&conn, caller.id) {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

pub async fn delete_webhook_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Response {

    let conn = state.conn.lock().unwrap();
    match db::deactivate_webhook(&conn, id, caller.id) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(rusqlite::Error::QueryReturnedNoRows) => crate::apierr::err(StatusCode::NOT_FOUND, "Webhook not found or does not belong to token"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
