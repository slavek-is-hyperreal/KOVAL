//! Provenance routes (`docs/api.md`): the signed bundle of a build, the
//! server's public signing keys and the newest log checkpoint.

use axum::{
    extract::{Extension, Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};

use crate::rights::Caller;
use crate::routes::log::is_job_id;
use crate::routes::AppState;

fn json(bytes: Vec<u8>) -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "application/json")], bytes).into_response()
}

/// `GET /build/:id/provenance`: the bundle (statement signed with ML-DSA-87
/// and SLH-DSA, log inclusion proof, signed checkpoint). Same access rule as
/// status and binary: owner or admin, else 404.
pub async fn bundle_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(job_id): Path<String>) -> Response {
    const NOT_FOUND: &str = "Provenance not found for this build job";
    if let Err(r) = crate::routes::passes::may_read_job(&state, &caller, &job_id, NOT_FOUND) {
        return r;
    }
    if !is_job_id(&job_id) {
        return crate::apierr::err(StatusCode::NOT_FOUND, NOT_FOUND);
    }
    match tokio::fs::read(crate::provenance::bundle_path(&state.artifacts_dir, &job_id)).await {
        Ok(bytes) => json(bytes),
        Err(_) => crate::apierr::err(StatusCode::NOT_FOUND, "Provenance not found for this build job (not finished, or the server has no signing keys)"),
    }
}

/// `GET /keys`: the public signing keys with their status. No
/// authentication: public keys are public, and verifiers pin them by id.
pub async fn keys_handler() -> Response {
    match crate::provenance::read_key_list(&crate::provenance::keys_dir()) {
        Ok(list) => json(serde_json::to_vec(&list).unwrap_or_default()),
        Err(_) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "The key list cannot be read"),
    }
}

/// `GET /log/checkpoint`: the newest signed checkpoint of the transparency
/// log (a DSSE envelope). Public: it holds only a tree size and a root hash.
pub async fn checkpoint_handler(State(state): State<AppState>) -> Response {
    let cp = {
        let conn = state.conn.lock().unwrap();
        crate::provenance::latest_checkpoint(&conn)
    };
    match cp {
        Ok(Some(text)) => json(text.into_bytes()),
        Ok(None) => crate::apierr::err(StatusCode::NOT_FOUND, "The transparency log is empty"),
        Err(_) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error"),
    }
}
