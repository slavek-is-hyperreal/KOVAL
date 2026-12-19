use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};

use crate::auth;
use crate::db;
use crate::routes::AppState;

/// Job ids are UUIDs; anything else never reaches the filesystem.
pub fn is_job_id(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// `GET /build/:id/log`: the full build log of a sandboxed job (text/plain).
/// Same access rule as status and binary: owner or admin, else 404.
pub async fn log_handler(State(state): State<AppState>, headers: HeaderMap, Path(job_id): Path<String>) -> Response {
    let token_str = match headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    {
        Some(t) => t,
        None => return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"),
    };
    if !is_job_id(&job_id) {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Build log not found");
    }
    {
        let conn = state.conn.lock().unwrap();
        let token = match auth::authenticate_request(&state.auth, &conn, token_str, chrono::Utc::now(), state.rate_limit_limit, auth::Need::Read) {
            Ok(t) => t,
            Err(e) => return auth::error_response(&e),
        };
        match db::job_accessible_to(&conn, &job_id, token.id) {
            Ok(true) => {}
            Ok(false) => return crate::apierr::err(StatusCode::NOT_FOUND, "Build log not found"),
            Err(_) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error"),
        }
    }
    let path = crate::worker::job_log_path(&state.artifacts_dir, &job_id);
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            bytes,
        )
            .into_response(),
        Err(_) => crate::apierr::err(StatusCode::NOT_FOUND, "Build log not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_job_id_validation_blocks_paths() {
        assert!(is_job_id("5361e122-9288-48fb-882c-a99b9aff6e5b"));
        assert!(!is_job_id("../../etc/passwd"));
        assert!(!is_job_id("5361e122-9288-48fb-882c-a99b9aff6e5b/../x"));
        assert!(!is_job_id("5361e122x9288-48fb-882c-a99b9aff6e5b"));
        assert!(!is_job_id(""));
    }
}
