use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};

use crate::auth;
use crate::db;
use crate::routes::AppState;

pub async fn status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(job_id): Path<String>,
) -> Response {
    // 1. Authenticate and enforce rate-limiting
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));

    let token_str = match auth_header {
        Some(t) => t,
        None => return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"),
    };

    let now = crate::clock::now();
    
    // Scoped lock for DB operations
    let token = {
        let conn = state.conn.lock().unwrap();
        match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Poll) {
            Ok(t) => t,
            Err(e) => return auth::error_response(&e),
        }
    };

    // Only the owning token (or an admin) may see a job; others get the same 404 as for a missing job.
    {
        let conn = state.conn.lock().unwrap();
        match db::job_accessible_to(&conn, &job_id, token.id) {
            Ok(true) => {}
            Ok(false) => return crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"),
            Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {}", e)),
        }
    }

    // 2. Query job status from database
    let status_res = {
        let conn = state.conn.lock().unwrap();
        db::get_job_status(&conn, &job_id)
    };

    match status_res {
        Ok(Some(status)) => {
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
