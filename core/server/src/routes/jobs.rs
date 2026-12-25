use axum::{
    extract::{Extension, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use crate::db;
use crate::rights::Caller;
use crate::routes::AppState;

/// `GET /jobs`: the caller's last 50 jobs. `GET /admin/jobs`: everybody's.
///
/// `/jobs?all=true` is how older clients asked for everybody's; a list of only
/// one's own jobs would be a wrong answer to it.
pub async fn list_jobs_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    if !caller.others && q.get("all").is_some_and(|v| v == "true") {
        return crate::apierr::err(StatusCode::NOT_FOUND, crate::routes::table::moved_text("/jobs?all=true", "/jobs"));
    }
    let conn = state.conn.lock().unwrap();
    let list = if caller.others { db::get_recent_jobs_all(&conn, 50) } else { db::get_recent_jobs(&conn, caller.id, 50) };
    match list {
        Ok(mut list) => {
            crate::guard::store::fill(&conn, &mut list);
            (StatusCode::OK, Json(list)).into_response()
        }
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
