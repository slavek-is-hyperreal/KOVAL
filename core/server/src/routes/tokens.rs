use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use crate::rights::Caller;
use crate::db;
use crate::routes::AppState;
use koval_log::event::Act;

/// `GET /admin/tokens`: the principals of the identity provider (blocked ones too,
/// so that an administrator finds the id to restore) and the break-glass
/// token that is still good. `?include_oidc` of older clients changes nothing.
pub async fn list_tokens_handler(State(state): State<AppState>) -> Response {
    let now = crate::clock::now();
    let conn = state.conn.lock().unwrap();
    match db::get_principal_records(&conn, now) {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

pub async fn delete_token_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Response {
    let conn = state.conn.lock().unwrap();
    match db::token_exists(&conn, id) {
        Ok(true) => {}
        Ok(false) => return crate::apierr::err(StatusCode::NOT_FOUND, "no such token"),
        Err(e) => return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
    // Announced first; taking rights away goes on also when that fails.
    let log = &state.auth.signin.log;
    let begun = log.begun(caller.id, Act::AccountBlock, id).ok().flatten();
    // The lock is held until the running jobs are told to stop, so that no
    // job starts or ends in between.
    let running = match db::revoke_token(&conn, id) {
        Ok(running) => running,
        Err(e) => {
            log.finish(caller.id, begun, false);
            return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e));
        }
    };
    for job in running {
        match crate::live::get(&job) {
            // A job that is already signing its result finishes, as with a
            // cancel request.
            Some(live) => {
                live.request_cancel_because(crate::worker::OWNER_REVOKED_MSG);
            }
            // No worker runs it: only the record to close.
            None => {
                if let Err(e) = db::finish_job(&conn, &job, "cancelled", &crate::clock::now_stored(), Some(crate::worker::OWNER_REVOKED_MSG)) {
                    return crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e));
                }
            }
        }
    }
    if !log.finish(caller.id, begun, true) {
        eprintln!("account {id}: blocked, but the event log could not be written\nkonto {id}: zablokowane, ale nie udało się zapisać tego w dzienniku zdarzeń");
    }
    StatusCode::NO_CONTENT.into_response()
}

/// `POST /admin/tokens/:id/restore`: unblocks a principal that an
/// administrator revoked. Anything else stays revoked (400): a secret that was
/// revoked may be compromised.
pub async fn restore_token_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Response {
    let (now, admin_id) = (crate::clock::now(), caller.id);
    let conn = state.conn.lock().unwrap();
    let by = db::principal_subject(&conn, admin_id).unwrap_or_else(|_| format!("legacy:{admin_id}"));
    // Gives rights: written down before, or not done.
    let log = &state.auth.signin.log;
    let Ok(begun) = log.begun(admin_id, Act::RightsGrant, id) else { return crate::routes::table::log_down() };
    let done = db::restore_principal(&conn, id, &by, &crate::clock::stored(now));
    log.finish(admin_id, begun, matches!(done, Ok(db::RestoreOutcome::Restored)));
    match done {
        Ok(db::RestoreOutcome::Restored) | Ok(db::RestoreOutcome::AlreadyActive) => StatusCode::NO_CONTENT.into_response(),
        Ok(db::RestoreOutcome::NotAPrincipal) => crate::apierr::err(StatusCode::BAD_REQUEST, "KV-U0004 bad_request: only principals of the identity provider can be restored; a revoked token stays revoked"),
        Ok(db::RestoreOutcome::NotFound) => crate::apierr::err(StatusCode::NOT_FOUND, "KV-N0001 not_found: no such principal"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}
