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
    let token = auth::authenticate_request(&state.auth, &conn, token_str, crate::clock::now(), state.rate_limit_limit, need)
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

/// The event id of line `n`: `n`, or `2-n` in a log of two builds (whose
/// header lines shift the numbers), so that a resumed client never mixes the
/// two numberings.
fn event_id(numbering: u64, n: u64) -> String {
    if numbering == 0 { n.to_string() } else { format!("{}-{n}", numbering + 1) }
}

fn parse_event_id(v: &str) -> Option<(u64, u64)> {
    match v.trim().split_once('-') {
        None => Some((0, v.trim().parse().ok()?)),
        Some((b, n)) => Some((b.parse::<u64>().ok()?.checked_sub(1)?, n.parse().ok()?)),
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
/// - `reset`: `{"reason": r}`: forget the lines so far, the log follows from
///   line 1. `second_build`: a rebuild started and the log now has a header
///   line before each build; `live_view_incomplete`: the job ended and the
///   client misses lines of the stored log.
/// - `status`: `{"status": s}` (plus `"phase"` while building) on each change.
/// - `end`: `{"status": s}` with the final status; then the server closes.
///
/// `Last-Event-ID` resumes after that line; ids are `n`, or `2-n` once the
/// log has two builds.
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
    let (numbering, cursor) = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_event_id)
        .unwrap_or((0, 0));
    let st = Stream {
        state,
        job_id,
        numbering,
        cursor,
        missed: false,
        _slot: slot,
        mode: Mode::Watch,
        last_status: None,
        principal: token.id,
        checked: tokio::time::Instant::now(),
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
    /// The numbering the client's lines belong to.
    numbering: u64,
    /// A `gap` was sent: the client misses lines.
    missed: bool,
    /// Last line number the client has.
    cursor: u64,
    _slot: StreamSlot,
    mode: Mode,
    last_status: Option<(String, Option<&'static str>)>,
    principal: i64,
    /// When the caller's access was last checked.
    checked: tokio::time::Instant,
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
            json_event("log", serde_json::json!({ "seq": last, "first": first, "lines": lines })).id(event_id(self.numbering, last)),
        );
        self.cursor = last;
    }

    /// Whether the caller may still read the job: a revoked token (or a lost
    /// admin role) closes its open streams. Checked every [`KEEP_ALIVE`].
    fn still_allowed(&mut self) -> bool {
        if self.checked.elapsed() < KEEP_ALIVE {
            return true;
        }
        self.checked = tokio::time::Instant::now();
        let conn = self.state.conn.lock().unwrap_or_else(|e| e.into_inner());
        db::principal_is_active(&conn, self.principal, crate::clock::now()).unwrap_or(false)
            && db::job_accessible_to(&conn, &self.job_id, self.principal).unwrap_or(false)
    }

    /// Starts the line numbers again; a client that already has lines is told.
    fn restart(&mut self, numbering: u64, reason: &str) {
        if self.cursor > 0 {
            self.out.push_back(json_event("reset", serde_json::json!({ "reason": reason })).id(event_id(numbering, 0)));
        }
        self.numbering = numbering;
        self.cursor = 0;
        self.missed = false;
    }

    async fn start_replay(&mut self) {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let path = crate::worker::job_log_path(&self.state.artifacts_dir, &self.job_id);
        let mut file = tokio::fs::File::open(&path).await.ok();
        // A log of two builds starts with the header of the first one.
        if let Some(f) = file.as_mut() {
            let mut head = Vec::new();
            let want = crate::worker::BUILD_1_HEADER.as_bytes();
            let _ = (&mut *f).take(want.len() as u64).read_to_end(&mut head).await;
            let _ = f.seek(std::io::SeekFrom::Start(0)).await;
            let stored = (head == want) as u64;
            if stored != self.numbering {
                self.restart(stored, "second_build");
            }
        }
        self.mode = Mode::Replay(Box::new(Replay { file, splitter: LineSplitter::default(), seq: 0, lines: VecDeque::new(), eof: false }));
    }

    async fn next_event(&mut self) -> Option<Event> {
        loop {
            if let Some(e) = self.out.pop_front() {
                return Some(e);
            }
            if self.done || !self.still_allowed() {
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
                        // An id beyond the newest line would hide new lines.
                        self.cursor = self.cursor.min(live.last_seq());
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
                    // Status first, so that steady output cannot hold it back.
                    if !live.is_finished() {
                        let phase = live.phase();
                        let known = matches!(&self.last_status, Some((s, p)) if s == "building" && *p == phase);
                        if !known {
                            if let Some(s) = self.db_status().filter(|s| !db::is_final_status(s)) {
                                self.note_status(&s, phase);
                            }
                        }
                    }
                    let b = live.read_after(self.cursor, BATCH_LINES, BATCH_BYTES);
                    if b.numbering != self.numbering {
                        // A second build started (or the id is from before it).
                        self.restart(b.numbering, "second_build");
                        continue;
                    }
                    if let Some((from, to)) = b.gap {
                        self.out.push_back(json_event("gap", serde_json::json!({ "from": from, "to": to })).id(event_id(self.numbering, to)));
                        self.cursor = to;
                        self.missed = true;
                    }
                    if !b.lines.is_empty() {
                        self.push_lines(b.first, b.lines);
                        continue;
                    }
                    if !self.out.is_empty() {
                        continue;
                    }
                    if live.is_finished() {
                        let status = self.db_status().unwrap_or_else(|| "unknown".to_string());
                        self.note_status(&status, None);
                        // The rest comes from the stored log: from the same
                        // line when the live lines were its start, else all.
                        if (!live.matches_stored() || self.missed) && live.has_stored() {
                            self.restart(self.numbering, "live_view_incomplete");
                        }
                        self.start_replay().await;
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
    fn event_ids_round_trip() {
        for (b, n) in [(0, 0), (0, 7), (1, 0), (1, 12)] {
            assert_eq!(parse_event_id(&event_id(b, n)), Some((b, n)));
        }
        assert_eq!((event_id(0, 7), event_id(1, 12)), ("7".to_string(), "2-12".to_string()));
        for bad in ["", "x", "0-5", "-5", "2-", "2-x", "-"] {
            assert_eq!(parse_event_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn test_job_id_validation_blocks_paths() {
        assert!(is_job_id("5361e122-9288-48fb-882c-a99b9aff6e5b"));
        assert!(!is_job_id("../../etc/passwd"));
        assert!(!is_job_id("5361e122-9288-48fb-882c-a99b9aff6e5b/../x"));
        assert!(!is_job_id("5361e122x9288-48fb-882c-a99b9aff6e5b"));
        assert!(!is_job_id(""));
    }
}
