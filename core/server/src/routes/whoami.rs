use axum::{
    extract::{Extension, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use crate::db;
use crate::rights::Caller;
use crate::rolemap::Bundle;
use crate::routes::AppState;

/// Returns the identity of the authenticated token: its name and whether this
/// request has an administrator's rights. Used by the web UI to decide what to
/// show; every admin action is still authorised server-side.
pub async fn whoami_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> Response {
    let conn = state.conn.lock().unwrap();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "name": caller.name,
            "is_admin": caller.rights.holds_bundle(Bundle::Admin),
            "sub": db::principal_subject(&conn, caller.id).unwrap_or_default(),
        })),
    )
        .into_response()
}
