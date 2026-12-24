use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use uuid::Uuid;
use schema::JobRequest;

use crate::auth;
use crate::db;
use crate::queue::{Job, QueueError};
use crate::routes::AppState;

pub async fn build_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    // 1. Authenticate and enforce rate-limiting
    let now = crate::clock::now();
    let token = match authenticate_build(&state, &headers, now) {
        Ok(t) => t,
        Err(r) => return r,
    };

    let payload: JobRequest = match crate::routes::parse_json(&body) {
        Ok(p) => p,
        Err(r) => return r,
    };

    let (job_type, cmake_args) = match validate_request(&payload) {
        Ok(v) => v,
        Err(r) => return r,
    };

    // 2. Gather hardware profile using target probe binary (from target device payload)
    let hardware = payload.hardware.clone();

    // 3. The build cache is consulted by the worker once the requested ref
    //    has been resolved to a commit and the build configuration is known.

    // 4. Create job entity
    let job_id = Uuid::new_v4().to_string();
    let job = Job {
        id: job_id.clone(),
        token_id: token.id,
        project: payload.project.clone(),
        git_ref: payload.git_ref.clone(),
        hardware,
        binary: payload.binary.clone(),
        package: payload.package.clone(),
        target: payload.target.clone(),
        job_type: job_type.to_string(),
        pgo_source_job_id: None,
        cmake_args: cmake_args.clone(),
        options: payload.options.clone(),
    };

    // 5. Save job state in database
    {
        let conn = state.conn.lock().unwrap();
        if let Err(r) = crate::routes::still_active(&conn, job.token_id) {
            return r;
        }
        if let Err(e) = db::insert_job(
            &conn,
            &job.id,
            job.token_id,
            &job.project,
            &job.git_ref,
            &job.hardware,
            &crate::clock::stored(now),
            &job.job_type,
            job.pgo_source_job_id.as_deref(),
        ) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record job in database: {}", e));
        }
        if let Some(args) = &cmake_args {
            if let Err(e) = db::set_job_cmake_args(&conn, &job.id, args) {
                return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record job in database: {}", e));
            }
        }
        if let Err(e) = db::set_job_options(&conn, &job.id, &job.options) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record job in database: {}", e));
        }
        if let Err(e) = db::set_job_request(&conn, &job) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record job in database: {}", e));
        }
    }

    // 6. Enqueue job (applies immediate backpressure if full)
    match state.queue.enqueue(job) {
        Ok(id) => {
            let response_body = serde_json::json!({ "id": id });
            (StatusCode::ACCEPTED, Json(response_body)).into_response()
        }
        Err(QueueError::QueueFull) => {
            // Revert job record in DB or mark failed
            {
                let conn = state.conn.lock().unwrap();
                let finished_now = crate::clock::now_stored();
                db::update_job_status(
                    &conn,
                    &job_id,
                    "failed",
                    None,
                    Some(&finished_now),
                    Some("Build queue is full. Service temporarily unavailable."),
                ).ok();
            }
            crate::apierr::err(StatusCode::SERVICE_UNAVAILABLE, "Build queue is full. Try again later.")
        }
        Err(QueueError::SendError(e)) => {
            crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Job dispatch failed: {}", e))
        }
    }
}

/// The caller of a route that needs the build permission (`POST /build` and
/// `POST /plan`): bearer token, role and rate limit.
#[allow(clippy::result_large_err)]
pub fn authenticate_build(state: &AppState, headers: &HeaderMap, now: crate::clock::Timestamp) -> Result<schema::Token, Response> {
    let token_str = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or_else(|| crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"))?;
    let conn = state.conn.lock().unwrap();
    auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Build)
        .map_err(|e| auth::error_response(&e))
}

/// Checks a build request: the job type and the validated CMake arguments.
#[allow(clippy::result_large_err)]
pub fn validate_request(payload: &JobRequest) -> Result<(&'static str, Option<Vec<String>>), Response> {
    let bad = |m: String| Err(crate::apierr::err(StatusCode::BAD_REQUEST, m));
    // Before the address is stored anywhere.
    if let Err(e) = crate::source::check_request(&payload.project) {
        return bad(e);
    }
    if let Some(ref t) = payload.target {
        if !crate::targets::is_supported(t) {
            return bad("Unsupported compilation target".to_string());
        }
    }
    if let Some(ref b) = payload.binary {
        if !is_valid_cargo_name(b) {
            return bad("Invalid binary name".to_string());
        }
    }
    if let Some(ref p) = payload.package {
        if !is_valid_cargo_name(p) {
            return bad("Invalid package name".to_string());
        }
    }
    // The backend is not known yet; the worker refuses CMake arguments for
    // projects that are not built with CMake.
    let cmake_args = match payload.cmake_args.as_deref() {
        None | Some([]) => None,
        Some(args) => match crate::backend::c::validate_cmake_args(args) {
            Ok(v) => Some(v),
            Err(e) => return bad(format!("Invalid cmake_args: {}", e)),
        },
    };
    if let Err(e) = crate::options::validate(&payload.options, payload.binary.as_deref()) {
        return bad(e);
    }
    let job_type = match payload.pgo_phase.as_deref() {
        None => "standard",
        Some("instrument") => "pgo_instrument",
        Some(_) => return bad("Invalid pgo_phase. Only 'instrument' is permitted on build request".to_string()),
    };
    Ok((job_type, cmake_args))
}

pub fn is_valid_cargo_name(s: &str) -> bool {
    if s.is_empty() || s.len() > 64 {
        return false;
    }
    if s.starts_with('-') {
        return false;
    }
    for c in s.chars() {
        if !c.is_ascii_alphanumeric() && c != '-' && c != '_' {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cargo_name_validation() {
        // Test case 16
        assert!(is_valid_cargo_name("my-bin"));
        // Test case 17
        assert!(is_valid_cargo_name("my_bin_123"));
        // Test case 18
        assert!(!is_valid_cargo_name("-bad-start"));
        // Test case 19
        assert!(!is_valid_cargo_name("bad$char"));
        // Test case 20
        assert!(!is_valid_cargo_name(&"a".repeat(65)));
        // Empty check
        assert!(!is_valid_cargo_name(""));
    }
}
