use axum::{
    extract::{Extension, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use crate::db;
use crate::rights::Caller;
use crate::routes::AppState;

/// Lists the last 50 jobs for the authenticated developer token, or (with
/// `?all=true`, `job.read` in the scope all) of every token.
pub async fn list_jobs_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let all = q.get("all").map(|v| v == "true").unwrap_or(false);
    if all && !caller.others {
        let refusal = crate::apierr::err(StatusCode::FORBIDDEN, "Access denied: Admin privileges required for all=true");
        return crate::routes::refused_as(refusal, "job.read", crate::rolemap::Scope::All);
    }
    let conn = state.conn.lock().unwrap();
    let list = if all { db::get_recent_jobs_all(&conn, 50) } else { db::get_recent_jobs(&conn, caller.id, 50) };
    match list {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
