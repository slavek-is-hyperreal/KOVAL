use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};

use crate::rights::Caller;
use crate::db;
use crate::live::CancelOutcome;
use crate::routes::AppState;

/// Error code of a cancel request for a job that already finished (or is
/// signing its result, past the point of no return).
pub const CODE_FINISHED: &str = "KV-C0002";

fn answer(code: StatusCode, job: &str, status: &str) -> Response {
    (code, Json(serde_json::json!({ "id": job, "status": status }))).into_response()
}

fn finished(job: &str, status: &str) -> Response {
    crate::apierr::err_code(StatusCode::CONFLICT, CODE_FINISHED, format!("job {job} already finished ({status}); it cannot be cancelled"))
}

/// `POST /build/:id/cancel` (koval-build; the owner, or under
/// `/admin` an administrator; others get the same 404 as for a missing job).
///
/// - queued: the job never starts; 200 `{"status": "cancelled"}`.
/// - building: the worker is told to stop (see `run_with_timeout_ex`); 202
///   `{"status": "cancelling"}`. The job ends `cancelled`.
/// - cancelled: 200 again (idempotent).
/// - done, failed, or signing its result: 409 with `KV-C0002`.
pub async fn cancel_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(job_id): Path<String>) -> Response {
    if let Err(r) = crate::routes::log::authorize_job(&state, &caller, &job_id, "Job not found") {
        return r;
    }
    let now = crate::clock::now_stored();
    let mut webhook: Option<(i64, String)> = None;
    let resp = loop {
        let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
        let status = match db::get_job_status(&conn, &job_id) {
            Ok(Some(s)) => s.status,
            Ok(None) => return crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"),
            Err(_) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error"),
        };
        break match status.as_str() {
            "queued" => match db::cancel_queued_job(&conn, &job_id, &now, crate::worker::CANCELLED_MSG) {
                Ok(true) => {
                    webhook = db::job_owner_and_project(&conn, &job_id).ok().flatten();
                    answer(StatusCode::OK, &job_id, "cancelled")
                }
                // The worker started it in between: look again.
                Ok(false) => continue,
                Err(_) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error"),
            },
            "building" => match crate::live::get(&job_id) {
                Some(live) => match live.request_cancel() {
                    CancelOutcome::Requested => answer(StatusCode::ACCEPTED, &job_id, "cancelling"),
                    CancelOutcome::TooLate => finished(&job_id, "finishing"),
                },
                // No worker runs it (the start of the server closes such
                // records, see `recovery`): nothing to stop, only the record
                // to close.
                None => match db::finish_job(&conn, &job_id, "cancelled", &now, Some(crate::worker::CANCELLED_MSG)) {
                    Ok(true) => {
                        webhook = db::job_owner_and_project(&conn, &job_id).ok().flatten();
                        answer(StatusCode::OK, &job_id, "cancelled")
                    }
                    Ok(false) => {
                        let s = db::get_job_status(&conn, &job_id).ok().flatten().map(|s| s.status).unwrap_or_default();
                        if s == "cancelled" { answer(StatusCode::OK, &job_id, "cancelled") } else { finished(&job_id, &s) }
                    }
                    Err(_) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error"),
                },
            },
            "cancelled" => answer(StatusCode::OK, &job_id, "cancelled"),
            other => finished(&job_id, other),
        };
    };
    if let Some((owner, project)) = webhook {
        let hooks = {
            let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
            db::get_webhooks_delivery_info(&conn, owner).ok().unwrap_or_default()
        };
        if !hooks.is_empty() {
            let payload = schema::WebhookPayload { job_id: job_id.clone(), status: "cancelled".to_string(), finished_at: Some(now), project, sha256: None };
            tokio::spawn(crate::webhook::deliver(payload, hooks));
        }
    }
    resp
}
