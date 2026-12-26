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
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    // Only the owner, the pass that made it and a request under /admin may
    // see a job; others get the same 404 as for a missing job.
    let pass = match crate::routes::passes::may_read_job(&state, &caller, &job_id, "Artifact not found for this build job") {
        Ok(p) => p,
        Err(r) => return r,
    };

    let accepted = query.as_deref().is_some_and(|q| q.split('&').any(|p| p == "accept_blocked=true"));
    if let Err(r) = crate::routes::plugins::may_give_out(&state, &caller, &job_id, accepted) {
        return r;
    }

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

    // 3. Open the file; it is sent in pieces, never held in memory.
    let (length, body) = match file_body(StdPath::new(&file_path)).await {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return crate::apierr::err(StatusCode::NOT_FOUND, "Artifact archive file missing from storage")
        }
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to read archive from disk: {}", e)),
    };

    // 4. Construct headers and response
    let response_headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_LENGTH, &length.to_string()),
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

    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    
    for (k, v) in response_headers {
        if let Ok(val) = header::HeaderValue::from_str(v) {
            response.headers_mut().insert(k, val);
        }
    }

    response
}

/// A regular file as an answer that is read while it is sent, and its length.
/// The caller puts the length into the head, so that a client notices an
/// answer that was cut off.
pub(crate) async fn file_body(path: &StdPath) -> std::io::Result<(u64, Body)> {
    use tokio::io::AsyncReadExt;
    const PIECE: usize = 64 * 1024;
    let file = tokio::fs::File::open(path).await?;
    let length = file.metadata().await?.len();
    let pieces = futures_util::stream::unfold(Some(file.take(length)), |file| async move {
        let mut file = file?;
        let mut piece = Vec::with_capacity(PIECE);
        match file.read_buf(&mut piece).await {
            Ok(0) => None,
            Ok(_) => Some((Ok(piece), Some(file))),
            Err(e) => Some((Err(e), None)),
        }
    });
    Ok((length, Body::from_stream(pieces)))
}
