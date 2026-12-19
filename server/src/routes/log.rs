use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::sse::{Event, KeepAlive, Sse},
    response::{IntoResponse, Response},
};
use schema::Token;

use crate::auth;
use crate::db;
use crate::live::{JobLive, LineSplitter, StreamSlot};
use crate::routes::AppState;

/// Job ids are UUIDs; anything else never reaches the filesystem.
pub fn is_job_id(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Authenticates the request (`need`), then applies the access rule of
/// status, binary and log: the owning principal or an administrator. Any
/// other caller gets the same 404 as for a missing job (`not_found`).
pub fn authorize_job(state: &AppState, headers: &HeaderMap, job_id: &str, need: auth::Need, not_found: &str) -> Result<Token, Response> {
    let token_str = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or_else(|| crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header"))?;
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let token = auth::authenticate_request(&state.auth, &conn, token_str, chrono::Utc::now(), state.rate_limit_limit, need)
        .map_err(|e| auth::error_response(&e))?;
    match db::job_accessible_to(&conn, job_id, token.id) {
        Ok(true) => Ok(token),
        Ok(false) => Err(crate::apierr::err(StatusCode::NOT_FOUND, not_found)),
        Err(_) => Err(crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, "Database error")),
    }
}

/// `GET /build/:id/log`: the full build log of a sandboxed job (text/plain).
/// Same access rule as status and binary: owner or admin, else 404.
pub async fn log_handler(State(state): State<AppState>, headers: HeaderMap, Path(job_id): Path<String>) -> Response {
    if headers.get(header::AUTHORIZATION).is_none() {
        return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header");
    }
    if !is_job_id(&job_id) {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Build log not found");
    }
    if let Err(r) = authorize_job(&state, &headers, &job_id, auth::Need::Read, "Build log not found") {
        return r;
    }
    let path = crate::worker::job_log_path(&state.artifacts_dir, &job_id);
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            bytes,
        )
            .into_response(),
        Err(_) => crate::apierr::err(StatusCode::NOT_FOUND, "Build log not found"),
    }
}

/// Lines per `log` event.
const BATCH_LINES: usize = 512;
/// About this many bytes of lines per `log` event (one longer line is still sent).
const BATCH_BYTES: usize = 64 * 1024;
/// How often the job status is read from the database while waiting.
const STATUS_POLL: Duration = Duration::from_secs(1);
/// Keep-alive comment interval.
pub const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// `GET /build/:id/log/stream`: the build log as Server-Sent Events.
///
/// Same access rule as `GET /build/:id/log`. Counted once against the rate
/// limit, when it opens. Events (`data` is always one line of JSON):
/// - `log`: `{"seq": n, "first": f, "lines": [...]}`, lines `f..=n`; `id: n`.
/// - `gap`: `{"from": a, "to": b}`: lines a..=b left the server's buffer
///   before this reader got them; `id: b`.
/// - `status`: `{"status": s}` (plus `"phase"` while building) on each change.
/// - `end`: `{"status": s}` with the final status; then the server closes.
///
/// `Last-Event-ID: n` resumes after line n.
pub async fn log_stream_handler(State(state): State<AppState>, headers: HeaderMap, Path(job_id): Path<String>) -> Response {
    if headers.get(header::AUTHORIZATION).is_none() {
        return crate::apierr::err(StatusCode::UNAUTHORIZED, "Missing or invalid authorization header");
    }
    if !is_job_id(&job_id) {
        return crate::apierr::err(StatusCode::NOT_FOUND, "Job not found");
    }
    let token = match authorize_job(&state, &headers, &job_id, auth::Need::Read, "Job not found") {
        Ok(t) => t,
        Err(r) => return r,
    };
    let slot = match state.streams.acquire(token.id) {
        Some(s) => s,
        None => {
            return crate::apierr::err_retry(StatusCode::TOO_MANY_REQUESTS, "Too many open log streams", auth::RETRY_AFTER_S);
        }
    };
    let cursor = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let st = Stream {
        state,
        job_id,
        cursor,
        _slot: slot,
        mode: Mode::Watch,
        last_status: None,
        saw_live_line: false,
        out: VecDeque::new(),
        done: false,
    };
    let stream = futures_util::stream::unfold(st, |mut st| async move {
        let ev = st.next_event().await?;
        Some((Ok::<Event, Infallible>(ev), st))
    });
    let mut resp = Sse::new(stream).keep_alive(KeepAlive::new().interval(KEEP_ALIVE)).into_response();
    resp.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    resp
}

enum Mode {
    /// Waiting for the job to start (or to appear in the live registry).
    Watch,
    Live(Arc<JobLive>, tokio::sync::watch::Receiver<u64>),
    /// The stored log of a finished job.
    Replay(Box<Replay>),
}

struct Replay {
    file: Option<tokio::fs::File>,
    splitter: LineSplitter,
    /// Number of the last line read from the file.
    seq: u64,
    lines: VecDeque<(u64, String)>,
    eof: bool,
}

struct Stream {
    state: AppState,
    job_id: String,
    /// Last line number the client has.
    cursor: u64,
    _slot: StreamSlot,
    mode: Mode,
    last_status: Option<(String, Option<&'static str>)>,
    saw_live_line: bool,
    out: VecDeque<Event>,
    done: bool,
}

fn json_event(name: &str, v: serde_json::Value) -> Event {
    // serde_json escapes newlines, so `data` is one line and cannot inject fields.
    Event::default().event(name).data(v.to_string())
}

impl Stream {
    fn db_status(&self) -> Option<String> {
        let conn = self.state.conn.lock().unwrap_or_else(|e| e.into_inner());
        db::get_job_status(&conn, &self.job_id).ok().flatten().map(|s| s.status)
    }

    fn note_status(&mut self, status: &str, phase: Option<&'static str>) {
        let phase = if status == "building" { phase } else { None };
        let key = (status.to_string(), phase);
        if self.last_status.as_ref() != Some(&key) {
            let mut v = serde_json::json!({ "status": status });
            if let Some(p) = phase {
                v["phase"] = serde_json::json!(p);
            }
            self.out.push_back(json_event("status", v));
            self.last_status = Some(key);
        }
    }

    fn end(&mut self, status: &str) {
        self.note_status(status, None);
        self.out.push_back(json_event("end", serde_json::json!({ "status": status })));
        self.done = true;
    }

    fn push_lines(&mut self, first: u64, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        let last = first + lines.len() as u64 - 1;
        self.out.push_back(
            json_event("log", serde_json::json!({ "seq": last, "first": first, "lines": lines })).id(last.to_string()),
        );
        self.cursor = last;
    }

    async fn start_replay(&mut self) {
        let path = crate::worker::job_log_path(&self.state.artifacts_dir, &self.job_id);
        let file = tokio::fs::File::open(&path).await.ok();
        self.mode = Mode::Replay(Box::new(Replay { file, splitter: LineSplitter::default(), seq: 0, lines: VecDeque::new(), eof: false }));
    }

    async fn next_event(&mut self) -> Option<Event> {
        loop {
            if let Some(e) = self.out.pop_front() {
                return Some(e);
            }
            if self.done {
                return None;
            }
            match &mut self.mode {
                Mode::Watch => {
                    let status = match self.db_status() {
                        Some(s) => s,
                        None => {
                            self.end("unknown");
                            continue;
                        }
                    };
                    if db::is_final_status(&status) {
                        self.note_status(&status, None);
                        self.start_replay().await;
                        continue;
                    }
                    if let Some(live) = crate::live::get(&self.job_id) {
                        let rx = live.subscribe();
                        self.mode = Mode::Live(live, rx);
                        continue;
                    }
                    self.note_status(&status, None);
                    if self.out.is_empty() {
                        tokio::time::sleep(STATUS_POLL).await;
                    }
                }
                Mode::Live(live, rx) => {
                    let live = live.clone();
                    // Everything up to now is about to be read; a change after
                    // this point wakes the wait below.
                    rx.mark_unchanged();
                    let b = live.read_after(self.cursor, BATCH_LINES, BATCH_BYTES);
                    if let Some((from, to)) = b.gap {
                        self.out.push_back(json_event("gap", serde_json::json!({ "from": from, "to": to })).id(to.to_string()));
                        self.cursor = to;
                    }
                    if !b.lines.is_empty() {
                        self.saw_live_line = true;
                        self.push_lines(b.first, b.lines);
                        continue;
                    }
                    if !self.out.is_empty() {
                        continue;
                    }
                    if live.is_finished() {
                        let status = self.db_status().unwrap_or_else(|| "unknown".to_string());
                        if !self.saw_live_line && db::is_final_status(&status) {
                            // Nothing came live (no console, or the job ended
                            // before the VM): send the stored log instead.
                            self.note_status(&status, None);
                            self.start_replay().await;
                        } else {
                            self.end(&status);
                        }
                        continue;
                    }
                    if let Some(s) = self.db_status() {
                        self.note_status(&s, live.phase());
                    }
                    if !self.out.is_empty() {
                        continue;
                    }
                    let Mode::Live(_, rx) = &mut self.mode else { continue };
                    tokio::select! {
                        _ = rx.changed() => {}
                        _ = tokio::time::sleep(STATUS_POLL) => {}
                    }
                }
                Mode::Replay(r) => {
                    let mut first = 0;
                    let mut lines = Vec::new();
                    let mut bytes = 0;
                    while let Some((n, l)) = r.lines.front() {
                        if lines.len() >= BATCH_LINES || (bytes > 0 && bytes + l.len() > BATCH_BYTES) {
                            break;
                        }
                        if lines.is_empty() {
                            first = *n;
                        }
                        bytes += l.len();
                        if let Some((_, l)) = r.lines.pop_front() {
                            lines.push(l);
                        }
                    }
                    if !lines.is_empty() {
                        self.push_lines(first, lines);
                        continue;
                    }
                    if r.eof {
                        let status = self.db_status().unwrap_or_else(|| "unknown".to_string());
                        self.end(&status);
                        continue;
                    }
                    // Read the next piece of the stored log (bounded memory).
                    let mut buf = vec![0u8; BATCH_BYTES];
                    let n = match r.file.as_mut() {
                        Some(f) => tokio::io::AsyncReadExt::read(f, &mut buf).await.unwrap_or(0),
                        None => 0,
                    };
                    let mut new = Vec::new();
                    if n == 0 {
                        r.splitter.finish(&mut new);
                        r.eof = true;
                    } else {
                        r.splitter.push(&buf[..n], &mut new);
                    }
                    for l in new {
                        r.seq += 1;
                        if r.seq > self.cursor {
                            r.lines.push_back((r.seq, l));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_job_id_validation_blocks_paths() {
        assert!(is_job_id("5361e122-9288-48fb-882c-a99b9aff6e5b"));
        assert!(!is_job_id("../../etc/passwd"));
        assert!(!is_job_id("5361e122-9288-48fb-882c-a99b9aff6e5b/../x"));
        assert!(!is_job_id("5361e122x9288-48fb-882c-a99b9aff6e5b"));
        assert!(!is_job_id(""));
    }
}
