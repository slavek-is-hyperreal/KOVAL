use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};

use crate::rights::Caller;
use crate::db;
use crate::routes::AppState;

pub async fn status_handler(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(job_id): Path<String>,
) -> Response {
    let pass = match crate::routes::passes::may_read_job(&state, &caller, &job_id, "Job not found") {
        Ok(p) => p,
        Err(r) => return r,
    };

    // 2. Query job status from database
    let status_res = {
        let conn = state.conn.lock().unwrap();
        db::get_job_status(&conn, &job_id)
    };

    match status_res {
        Ok(Some(status)) => {
            if matches!(status.status.as_str(), "failed" | "cancelled") {
                crate::routes::passes::wind_down(&state, pass);
            }
            let mut val = serde_json::to_value(&status).unwrap_or(serde_json::Value::Null);
            if status.status == "done" {
                if let (Ok(plugins), serde_json::Value::Object(map)) = (crate::routes::plugins::blocked_in(&state, &job_id), &mut val) {
                    if !plugins.is_empty() {
                        map.insert("blocked_plugins".to_string(), plugins.into());
                    }
                }
                if let Ok(Some((_, _, sha256))) = {
                    let conn = state.conn.lock().unwrap();
                    db::get_artifact(&conn, &job_id)
                } {
                    if let serde_json::Value::Object(ref mut map) = val {
                        map.insert("artifact_sha256".to_string(), serde_json::Value::String(sha256));
                    }
                }
            }
            // A failed job has metadata only when there is something to suggest.
            if matches!(status.status.as_str(), "done" | "failed") {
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
            // Fixed sentences (cancelled, a restart) need no second column.
            if let Some(english) = &status.error_msg {
                let stored = db::get_job_error_text(&state.conn.lock().unwrap(), &job_id).ok().flatten();
                if let Some(both) = stored.or_else(|| crate::said::Said::stored(english).line()) {
                    val["error_text"] = serde_json::json!(both);
                }
            }
            crate::guard::store::add_to_status(&state.conn.lock().unwrap(), &job_id, &mut val);
            // From the request of this job, not from the metadata, which a
            // cached result has from another job.
            let options = db::get_job_options(&state.conn.lock().unwrap(), &job_id);
            if let Some(recipe) = options.ok().as_ref().and_then(crate::recipe::used) {
                val["recipe"] = serde_json::json!(recipe);
            }
            if pass.is_some() {
                val = for_the_installer(&val);
            }
            (StatusCode::OK, Json(val)).into_response()
        }
        Ok(None) => crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("Database query error: {}", e)),
    }
}

/// What the holder of an install pass is told: the fields the installer
/// uses, flat, so that a shell script finds one `status`. The message of a
/// failed build is one printable line, and a second one in Polish where there is one.
fn for_the_installer(full: &serde_json::Value) -> serde_json::Value {
    let mut short = serde_json::json!({ "status": full["status"] });
    if let Some(text) = full["error_msg"].as_str() {
        short["error_msg"] = crate::passes::one_line(text).into();
    }
    if let Some(text) = full["error_text"]["pl"].as_str() {
        // The script lets no quotation marks above U+017F through.
        short["error_msg_pl"] = crate::passes::one_line(&text.replace(['„', '”'], "'")).into();
    }
    for (name, value) in [("artifact_sha256", &full["artifact_sha256"]), ("glibc_required", &full["build_metadata"]["c_target"]["glibc_required"])] {
        if value.is_string() {
            short[name] = value.clone();
        }
    }
    short
}

#[cfg(test)]
mod tests {
    use super::for_the_installer;
    use serde_json::json;

    #[test]
    fn an_installer_gets_one_status_and_one_printable_line() {
        let done = json!({"status": "done", "error_msg": null, "position": null, "job_type": "standard", "artifact_sha256": "ab",
            "build_metadata": {"isa_scan": {"status": "not_run"}, "c_target": {"glibc_required": "2.36", "glibcxx_required": null}}});
        assert_eq!(for_the_installer(&done), json!({"status": "done", "artifact_sha256": "ab", "glibc_required": "2.36"}));
        let failed = json!({"status": "failed", "error_msg": "one\r\n\u{1b}[2Jtwo\u{202e}\u{9b}\u{2028}\tthree\n"});
        assert_eq!(for_the_installer(&failed), json!({"status": "failed", "error_msg": "one two three"}));
        let both = json!({"status": "failed", "error_msg": "no\nKoval suggests", "error_text": {"en": "no", "pl": "nie\n\u{1b}[2J„tak”"}});
        assert_eq!(for_the_installer(&both), json!({"status": "failed", "error_msg": "no Koval suggests", "error_msg_pl": "nie 'tak'"}));
        assert_eq!(for_the_installer(&json!({"status": "queued", "position": 3})), json!({"status": "queued"}));
    }
}
