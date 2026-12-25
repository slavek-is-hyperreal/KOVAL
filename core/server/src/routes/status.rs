use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};

use crate::rights::Caller;
use crate::db;
use crate::routes::AppState;

pub async fn status_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(job_id): Path<String>,
) -> Response {
    let pass = match crate::routes::passes::may_read_job(&state, &caller, &job_id, "Job not found") {
        Ok(p) => p,
        Err(r) => return r,
    };

    // 2. Query job status from database
    let status_res = {
        let conn = state.conn.lock().unwrap();
        db::get_job_status(&conn, &job_id)
    };

    match status_res {
        Ok(Some(status)) => {
            if matches!(status.status.as_str(), "failed" | "cancelled") {
                crate::routes::passes::wind_down(&state, pass);
            }
            let mut val = serde_json::to_value(&status).unwrap_or(serde_json::Value::Null);
            if status.status == "done" {
                if let Ok(Some((_, _, sha256))) = {
                    let conn = state.conn.lock().unwrap();
                    db::get_artifact(&conn, &job_id)
                } {
                    if let serde_json::Value::Object(ref mut map) = val {
                        map.insert("artifact_sha256".to_string(), serde_json::Value::String(sha256));
                    }
                }
                let meta = {
                    let conn = state.conn.lock().unwrap();
                    db::get_job_build_metadata(&conn, &job_id)
                };
                if let (Ok(Some(m)), serde_json::Value::Object(ref mut map)) = (meta, &mut val) {
                    if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&m) {
                        map.insert("build_metadata".to_string(), doc);
                    }
                }
            }
            (StatusCode::OK, Json(val)).into_response()
        }
        Ok(None) => crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {}", e)),
    }
}
