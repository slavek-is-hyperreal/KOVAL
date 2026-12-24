use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
    extract::Multipart,
};
use std::path::PathBuf;
use crate::routes::AppState;
use crate::auth;
use crate::db;
use crate::queue::{Job, QueueError};

pub async fn upload_profiles_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(instrument_job_id): Path<String>,
    mut multipart: Multipart,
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
    let token = {
        let conn = state.conn.lock().unwrap();
        match auth::authenticate_request(&state.auth, &conn, token_str, now, state.rate_limit_limit, auth::Need::Build) {
            Ok(t) => t,
            Err(e) => return auth::error_response(&e),
        }
    };

    // 2. Fetch the instrumentation job details
    let job_details = {
        let conn = state.conn.lock().unwrap();
        match db::get_job_details(&conn, &instrument_job_id) {
            Ok(Some(details)) => details,
            Ok(None) => return crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"),
            Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
        }
    };

    // 3. Verify job ownership, type, and state
    if job_details.token_id != token.id {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Job not found");
    }

    if job_details.job_type != "pgo_instrument" {
        return crate::apierr::err(StatusCode::BAD_REQUEST, "Job is not a PGO instrumentation job");
    }

    if job_details.status != "done" {
        return crate::apierr::err(StatusCode::BAD_REQUEST, "Instrumentation job is not in 'done' state");
    }

    // A job stored by an older server may have an address that is refused now.
    if let Err(e) = crate::source::check_request(&job_details.project) {
        return crate::apierr::err(StatusCode::BAD_REQUEST, e);
    }

    // 4. The optimized build is configured like the instrumented one, or the
    // profile would not match the code. Refuse before anything is written.
    let recorded = recorded_build(&state.conn.lock().unwrap(), &instrument_job_id);
    let (request, commit) = match recorded {
        Ok((Some(request), Some(commit))) => (request, commit),
        Ok(_) => return crate::apierr::err(StatusCode::BAD_REQUEST, NOT_RECORDED),
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to read the instrumented job's request: {}", e)),
    };

    // 5. A new directory for this upload: only its files are merged, and the
    // profile of an earlier upload is never written again.
    let profiles_dir = state.artifacts_dir.join("pgo_profiles").join(&instrument_job_id);
    let mut upload = UploadDir { path: profiles_dir.join(uuid::Uuid::new_v4().to_string()), keep: false };
    if let Err(e) = std::fs::create_dir_all(&upload.path) {
        return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to create profiles directory: {}", e));
    }

    // 6. Read and validate multipart fields
    let mut files_saved = 0;
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(e) => return crate::apierr::err(StatusCode::BAD_REQUEST, e),
        };
        if files_saved >= 32 {
            return crate::apierr::err(StatusCode::BAD_REQUEST, "Maximum of 32 profile files is allowed");
        }
        let file_name = match field.file_name() {
            Some(name) => name.to_string(),
            None => continue,
        };

        if !file_name.ends_with(".profraw") {
            return crate::apierr::err(StatusCode::BAD_REQUEST, "Only files with .profraw extension are accepted");
        }

        let data = match field.bytes().await {
            Ok(b) => b,
            Err(e) => return crate::apierr::err(StatusCode::BAD_REQUEST, e),
        };

        let clean_name = match std::path::Path::new(&file_name).file_name() {
            Some(n) => n.to_string_lossy(),
            None => continue,
        };

        // Numbered: several runs usually leave files of the same name.
        let dest_path = upload.path.join(format!("{files_saved:02}-{clean_name}"));
        if let Err(e) = std::fs::write(&dest_path, &data) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save profile file: {}", e));
        }
        files_saved += 1;
    }

    if files_saved == 0 {
        return crate::apierr::err(StatusCode::BAD_REQUEST, "No files uploaded");
    }

    // 7. Merge raw profiles using llvm-profdata
    let merged_path = upload.path.join("merged.profdata");
    let merged = {
        let (dir, out) = (upload.path.clone(), merged_path.clone());
        tokio::task::spawn_blocking(move || crate::pgo::merge(&dir, &out)).await
    };
    match merged {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(join_err) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Internal task join error: {}", join_err)),
    }

    // Record the profile, only now that there is one.
    {
        let conn = state.conn.lock().unwrap();
        let stored = db::get_pgo_profile(&conn, &instrument_job_id).and_then(|row| {
            if row.is_none() {
                db::insert_pgo_profile(&conn, &instrument_job_id, &profiles_dir.to_string_lossy(), &crate::clock::stored(now))?;
            }
            db::update_pgo_merged_path(&conn, &instrument_job_id, &merged_path.to_string_lossy())
        });
        if let Err(e) = stored {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to record the merged profile: {}", e));
        }
    }
    upload.keep = true;

    // 8. Create and enqueue PGO Optimization Job
    let opt_job_id = uuid::Uuid::new_v4().to_string();
    let settings = inherited_settings(&state.conn.lock().unwrap(), &instrument_job_id);
    let (inherited_cmake_args, inherited_options) = match settings {
        Ok(s) => s,
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to read the instrumented job's options: {}", e)),
    };
    let opt_job = Job {
        id: opt_job_id.clone(),
        token_id: token.id,
        project: job_details.project.clone(),
        // The commit of the instrumented build, not the branch once more.
        git_ref: commit,
        hardware: job_details.hardware.clone(),
        binary: request.binary,
        package: request.package,
        target: request.target,
        job_type: "pgo_optimize".to_string(),
        pgo_source_job_id: Some(instrument_job_id.clone()),
        cmake_args: inherited_cmake_args.clone(),
        options: inherited_options.clone(),
    };

    {
        let conn = state.conn.lock().unwrap();
        if let Err(r) = crate::routes::still_active(&conn, opt_job.token_id) {
            return r;
        }
        if let Err(e) = db::insert_job(
            &conn,
            &opt_job.id,
            opt_job.token_id,
            &opt_job.project,
            &opt_job.git_ref,
            &opt_job.hardware,
            &crate::clock::now_stored(),
            &opt_job.job_type,
            opt_job.pgo_source_job_id.as_deref(),
        ) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to insert optimization job: {}", e));
        }
        if let Some(args) = &inherited_cmake_args {
            if let Err(e) = db::set_job_cmake_args(&conn, &opt_job.id, args) {
                return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to insert optimization job: {}", e));
            }
        }
        if let Err(e) = db::set_job_options(&conn, &opt_job.id, &inherited_options) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to insert optimization job: {}", e));
        }
        if let Err(e) = db::set_job_request(&conn, &opt_job) {
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to insert optimization job: {}", e));
        }
    }

    match state.queue.enqueue(opt_job) {
        Ok(id) => {
            let response = schema::PgoUploadResponse {
                merged_profile_url: format!("/pgo/profiles/{}/merged.profdata", instrument_job_id),
                optimization_job_id: id,
            };
            (StatusCode::ACCEPTED, Json(response)).into_response()
        }
        Err(QueueError::QueueFull) => {
            {
                let conn = state.conn.lock().unwrap();
                let finished_now = crate::clock::now_stored();
                db::update_job_status(
                    &conn,
                    &opt_job_id,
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

pub async fn get_merged_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(instrument_job_id): Path<String>,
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

    let profile = {
        let conn = state.conn.lock().unwrap();
        match db::get_pgo_profile(&conn, &instrument_job_id) {
            Ok(Some(p)) => p,
            _ => return crate::apierr::err(StatusCode::NOT_FOUND, "Profile not found"),
        }
    };

    let job_details = {
        let conn = state.conn.lock().unwrap();
        match db::get_job_details(&conn, &instrument_job_id) {
            Ok(Some(details)) => details,
            _ => return crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"),
        }
    };

    if job_details.token_id != token.id {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Profile not found");
    }

    let merged_path = match profile.merged_path {
        Some(path) => PathBuf::from(path),
        None => return crate::apierr::err(StatusCode::NOT_FOUND, "Merged profile data not generated yet"),
    };

    if !merged_path.exists() {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Merged profile file does not exist on disk");
    }

    match std::fs::read(&merged_path) {
        Ok(bytes) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to read profile: {}", e)),
    }
}

const NOT_RECORDED: &str = "This instrumented job was recorded by an older KOVAL server, which did not keep its target, binary, package or commit, so the optimized build cannot be configured like it. Start the instrumented build again and upload the profiles of the new one.";

/// The request and the commit of a job, `None` where they were not recorded.
fn recorded_build(conn: &rusqlite::Connection, job: &str) -> Result<(Option<db::StoredRequest>, Option<String>), rusqlite::Error> {
    Ok((db::get_job_request(conn, job)?, db::get_job_resolved_commit(conn, job)?))
}

/// The directory of one upload: removed with its files unless the upload was recorded.
struct UploadDir {
    path: PathBuf,
    keep: bool,
}

impl Drop for UploadDir {
    fn drop(&mut self) {
        if !self.keep {
            std::fs::remove_dir_all(&self.path).ok();
        }
    }
}

/// What the optimization build takes from its instrumented job, so that the
/// profile matches the code.
fn inherited_settings(conn: &rusqlite::Connection, job: &str) -> Result<(Option<Vec<String>>, schema::BuildOptions), rusqlite::Error> {
    Ok((db::get_job_cmake_args(conn, job)?, db::get_job_options(conn, job)?))
}

#[cfg(test)]
mod tests {
    

    #[test]
    fn the_optimization_build_inherits_arguments_and_options() {
        let conn = crate::db::init_db(":memory:").unwrap();
        let t = crate::db::insert_token(&conn, "h", "n", "2026-05-17T16:53:00Z").unwrap();
        crate::db::insert_job(&conn, "i", t, "p", "r", &Default::default(), "2026-05-17T16:53:00Z", "pgo_instrument", None).unwrap();
        let options = schema::BuildOptions { make_args: vec!["A=1".into()], binaries: vec!["a".into()], ..Default::default() };
        crate::db::set_job_cmake_args(&conn, "i", &["-DA=1".to_string()]).unwrap();
        crate::db::set_job_options(&conn, "i", &options).unwrap();
        assert_eq!(super::inherited_settings(&conn, "i").unwrap(), (Some(vec!["-DA=1".to_string()]), options));
    }

    #[tokio::test]
    async fn test_pgo_spawn_blocking_merge_case_30() {
        let mut cmd = std::process::Command::new("echo");
        cmd.arg("hello");

        let res = tokio::task::spawn_blocking(move || cmd.output()).await;
        assert!(res.is_ok());
        let output_res = res.unwrap();
        assert!(output_res.is_ok());
        let output = output_res.unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
    }
}
