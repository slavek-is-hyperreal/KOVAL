use axum::{
    body::Body,
    extract::{Extension, Path, State},
    http::{header, StatusCode},
    response::Response,
};
use std::path::Path as StdPath;

use crate::rights::Caller;
use crate::db;
use crate::routes::AppState;

pub async fn binary_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(job_id): Path<String>,
) -> Response {
    // Only the owner (or an admin, or the pass that made it) may see a job;
    // others get the same 404 as for a missing job.
    let pass = match crate::routes::passes::may_read_job(&state, &caller, &job_id, "Artifact not found for this build job") {
        Ok(p) => p,
        Err(r) => return r,
    };

    // 2. Fetch artifact record from database
    let artifact_info = {
        let conn = state.conn.lock().unwrap();
        db::get_artifact(&conn, &job_id)
    };

    let (file_path, _file_size, sha256_hash) = match artifact_info {
        Ok(Some(info)) => info,
        Ok(None) => return crate::apierr::err(StatusCode::NOT_FOUND, "Artifact not found for this build job"),
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {}", e)),
    };

    // 3. Verify file exists on disk
    let path = StdPath::new(&file_path);
    if !path.exists() {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Artifact archive file missing from storage");
    }

    // 4. Read file bytes asynchronously
    let bytes = match tokio::fs::read(path).await {
        Ok(b) => b,
        Err(err) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to read archive from disk: {}", err)),
    };

    // 5. Construct headers and response
    let response_headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (
            header::CONTENT_DISPOSITION,
            &format!("attachment; filename=\"{}.tar.gz\"", job_id),
        ),
        (
            header::HeaderName::from_static("x-sha256"),
            &sha256_hash,
        ),
    ];

    crate::routes::passes::wind_down(&state, pass);

    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    
    for (k, v) in response_headers {
        if let Ok(val) = header::HeaderValue::from_str(v) {
            response.headers_mut().insert(k, val);
        }
    }

    response
}
