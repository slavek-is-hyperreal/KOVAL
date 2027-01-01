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

/// Returns the identity of the authenticated token: its name, whether this
/// request has an administrator's rights, and every action it may do with its
/// scope (a role of the role file need not be one of the three built-in ones). Used by the web UI to decide what to
/// show; every admin action is still authorised server-side.
pub async fn whoami_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, signed: Option<Extension<crate::parts::PartKey>>) -> Response {
    let conn = state.conn.lock().unwrap();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "name": caller.name,
            "is_admin": caller.rights.holds_bundle(Bundle::Admin),
            "sub": db::principal_subject(&conn, caller.id).unwrap_or_default(),
            "kind": caller.kind.word(),
            "rights": caller.rights.words(),
            "plugin_rights": caller.rights.plugin_actions(),
            "part": signed.map(|s| serde_json::json!({"level": crate::parts::level_word(s.level)})),
        })),
    )
        .into_response()
}
