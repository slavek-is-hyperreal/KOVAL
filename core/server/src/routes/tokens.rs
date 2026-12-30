use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use crate::rights::Caller;
use crate::db;
use crate::routes::AppState;
use crate::event_log::Begun;
use crate::logbook::Logbook;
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
    to_the_end(block(state, caller, id)).await
}

/// An act once begun is carried out also when whoever asked hangs up.
async fn to_the_end(act: impl std::future::Future<Output = Response> + Send + 'static) -> Response {
    tokio::spawn(act).await.unwrap_or_else(|e| crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("the act failed: {e}")))
}

async fn block(state: AppState, caller: Caller, id: i64) -> Response {
    let locked = || state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let database = |e: rusqlite::Error| crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e));
    match db::token_exists(&locked(), id) {
        Ok(true) => {}
        Ok(false) => return crate::apierr::err(StatusCode::NOT_FOUND, "no such token"),
        Err(e) => return database(e),
    }
    // Announced first; taking rights away goes on also when that fails.
    let log = state.auth.signin.log.clone();
    let begun = begin(&log, caller.id, Act::AccountBlock, id).await.ok().flatten();
    let (blocked, failed) = {
        // The lock is held until the running jobs are told to stop, so that no
        // job starts or ends in between.
        let conn = locked();
        let _ = crate::logbook::expect(&conn, &begun);
        match db::revoke_token(&conn, id) {
            Err(e) => (false, Some(e)),
            Ok(running) => {
                state.auth.signin.factors.parts.close_of(id);
                let mut failed = None;
                for job in running {
                    match crate::live::get(&job) {
                        // A job that is already signing its result finishes, as
                        // with a cancel request.
                        Some(live) => {
                            live.request_cancel_because(crate::worker::OWNER_REVOKED_MSG);
                        }
                        // No worker runs it: only the record to close.
                        None => {
                            if let Err(e) = db::finish_job(&conn, &job, "cancelled", &crate::clock::now_stored(), Some(crate::worker::OWNER_REVOKED_MSG)) {
                                failed = Some(e);
                            }
                        }
                    }
                }
                (true, failed)
            }
        }
    };
    if !end(&log, caller.id, begun, blocked).await && blocked {
        eprintln!("account {id}: blocked, but the event log could not be written\nkonto {id}: zablokowane, ale nie udało się zapisać tego w dzienniku zdarzeń");
    }
    match failed {
        Some(e) => database(e),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

/// [`Logbook::begun`] waits for the disk: not on a thread that serves requests,
/// and not under the database's lock.
async fn begin(log: &Logbook, by: i64, act: Act, target: i64) -> Result<Option<Begun>, ()> {
    let log = log.clone();
    tokio::task::spawn_blocking(move || log.begun(by, act, target)).await.unwrap_or(Err(()))
}

async fn end(log: &Logbook, by: i64, begun: Option<Begun>, done: bool) -> bool {
    let log = log.clone();
    tokio::task::spawn_blocking(move || log.finish(by, begun, done)).await.unwrap_or(false)
}

/// `POST /admin/tokens/:id/restore`: unblocks a principal that an
/// administrator revoked. Anything else stays revoked (400): a secret that was
/// revoked may be compromised.
pub async fn restore_token_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Response {
    to_the_end(restore(state, caller, id)).await
}

/// `None`: blocked since it was looked at, so the act was not announced, and
/// is not done.
fn restore_announced(conn: &rusqlite::Connection, id: i64, announced: bool, by: &str, at: &str) -> Option<Result<db::RestoreOutcome, rusqlite::Error>> {
    use rusqlite::OptionalExtension as _;
    let blocked = conn.query_row("SELECT 1 FROM tokens WHERE id = ?1 AND subject IS NOT NULL AND is_active = 0", [id], |_| Ok(())).optional();
    match blocked {
        Err(e) => Some(Err(e)),
        Ok(Some(())) if !announced => None,
        Ok(_) => Some(db::restore_principal(conn, id, by, at)),
    }
}

async fn restore(state: AppState, caller: Caller, id: i64) -> Response {
    let (now, admin_id) = (crate::clock::now(), caller.id);
    let locked = || state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let by = db::principal_subject(&locked(), admin_id).unwrap_or_else(|_| format!("legacy:{admin_id}"));
    // Only a blocked account of the provider is an act: anything else gives
    // nothing and is answered as it is.
    let eligible = locked()
        .query_row("SELECT 1 FROM tokens WHERE id = ?1 AND subject IS NOT NULL AND is_active = 0", [id], |_| Ok(()))
        .is_ok();
    let log = state.auth.signin.log.clone();
    // Gives rights: written down before, or not done.
    let begun = if eligible {
        match begin(&log, admin_id, Act::RightsGrant, id).await {
            Ok(b) => b,
            Err(()) => return crate::routes::table::log_down(),
        }
    } else {
        None
    };
    let done = {
        let conn = locked();
        let _ = crate::logbook::expect(&conn, &begun);
        restore_announced(&conn, id, eligible, &by, &crate::clock::stored(now))
    };
    let Some(done) = done else {
        return crate::apierr::err(StatusCode::CONFLICT, "the account was blocked at this moment; ask again");
    };
    if eligible {
        end(&log, admin_id, begun, matches!(done, Ok(db::RestoreOutcome::Restored))).await;
    }
    match done {
        Ok(db::RestoreOutcome::Restored) | Ok(db::RestoreOutcome::AlreadyActive) => StatusCode::NO_CONTENT.into_response(),
        Ok(db::RestoreOutcome::NotAPrincipal) => crate::apierr::err(StatusCode::BAD_REQUEST, "KV-U0004 bad_request: only principals of the identity provider can be restored; a revoked token stays revoked"),
        Ok(db::RestoreOutcome::NotFound) => crate::apierr::err(StatusCode::NOT_FOUND, "KV-N0001 not_found: no such principal"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database error: {}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_blocked_since_the_look_is_not_restored_unannounced() {
        let conn = db::init_db(":memory:").unwrap();
        let id = db::upsert_oidc_principal(&conn, "somebody", "", "Somebody", "2026-12-25T00:00:00Z", false).unwrap().id;
        let active = || db::principal_is_active(&conn, id, crate::clock::now()).unwrap();
        // Nothing to do when it was looked at.
        assert_eq!(restore_announced(&conn, id, false, "admin", "t"), Some(Ok(db::RestoreOutcome::AlreadyActive)));
        db::revoke_token(&conn, id).unwrap();
        assert_eq!(restore_announced(&conn, id, false, "admin", "t"), None);
        assert!(!active(), "it stays blocked");
        assert_eq!(restore_announced(&conn, id, true, "admin", "t"), Some(Ok(db::RestoreOutcome::Restored)));
        assert!(active());
    }
}
