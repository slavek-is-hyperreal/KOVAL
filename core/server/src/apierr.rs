//! Uniform error bodies: `{"schema":1,"code":"KV-…","message":"…"}`.
//!
//! The HTTP status is chosen by the caller; the KV code follows from it and
//! matches the catalogue in `koval-client` (`clients/client/src/error.rs`).

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

/// Catalogue code for an error status.
pub fn code_for(status: StatusCode) -> &'static str {
    match status.as_u16() {
        401 => "KV-A0002",
        403 => "KV-A0003",
        404 => "KV-N0001",
        429 => "KV-R0001",
        500..=599 => "KV-I0001",
        _ => "KV-U0004", // 400, 413, 422 and other client errors
    }
}

/// JSON error response with the KV code derived from `status`.
///
/// 5xx details (database errors, file paths, tool output) are never sent to
/// the client: they are logged with a short reference id and the client gets
/// a generic message quoting that id.
pub fn err(status: StatusCode, message: impl std::fmt::Display) -> Response {
    let message = if status.is_server_error() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let id = &id[..8];
        tracing::error!("internal error (ref {id}): {message}");
        format!("internal error (ref {id})")
    } else {
        message.to_string()
    };
    let body = serde_json::json!({ "schema": 1, "code": code_for(status), "message": message });
    (status, axum::Json(body)).into_response()
}

/// Like [`err`], with an explicit catalogue code instead of the one derived
/// from the status (for example `KV-C0002` with 409).
pub fn err_code(status: StatusCode, code: &str, message: impl std::fmt::Display) -> Response {
    let body = serde_json::json!({ "schema": 1, "code": code, "message": message.to_string() });
    (status, axum::Json(body)).into_response()
}

/// Like [`err`], with a `Retry-After` header (seconds).
pub fn err_retry(status: StatusCode, message: impl std::fmt::Display, retry_after_s: u64) -> Response {
    let mut r = err(status, message);
    if let Ok(v) = HeaderValue::from_str(&retry_after_s.to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

/// Router fallback: unknown paths get the same JSON shape.
pub async fn not_found_fallback(uri: axum::http::Uri) -> Response {
    match crate::routes::table::moved(uri.path()) {
        Some(where_to) => err(StatusCode::NOT_FOUND, where_to),
        None => err(StatusCode::NOT_FOUND, "Not found"),
    }
}
