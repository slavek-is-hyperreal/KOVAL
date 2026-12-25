use crate::error::{ErrorCode, KovalError};
use crate::redirect::{self, Setting};
use crate::text;
use crate::token::TokenSource;
use reqwest::blocking::{Client, Response};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
use schema::{JobSummary, PgoUploadResponse, TokenRecord, WebhookRecord, WebhookRequest};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// `GET /build/{id}/status`: the schema status plus the artifact digest and
/// the build metadata the server adds once a job is done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobStatusView {
    #[serde(flatten)]
    pub status: schema::JobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_sha256: Option<String>,
    /// What the server recorded about the build (`docs/api.md`, section 2):
    /// SWARog decision and scan, time test, needed glibc. Kept as sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_metadata: Option<serde_json::Value>,
}

/// `POST /install-codes`: a one-time code for the installer on another computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstallCode {
    pub id: i64,
    /// `XXXX-XXXX`; shown once.
    pub code: String,
    /// Seconds.
    pub expires_in: u64,
    pub server: String,
    pub project: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// The line to type on the other computer; it holds no secret.
    pub command: String,
}

/// A code or install pass in `GET /install-codes`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstallGrant {
    pub id: i64,
    /// `code`, `pass` or `ended`.
    pub state: String,
    pub project: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub made_at: i64,
    pub made_from: String,
    pub expires_in: u64,
    pub used_from: Option<String>,
    pub job_id: Option<String>,
    pub note: Option<String>,
}

/// `POST /build` answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobSubmitted {
    pub id: String,
}

pub struct ApiClient {
    client: Client,
    /// Same headers, no total timeout: for the log stream, which stays open
    /// for the whole build (silence is watched by [`LogStream`] instead).
    stream_client: Client,
    server_url: String,
}

/// `POST /build/{id}/cancel` answer: `cancelled` (queued job, or already
/// cancelled) or `cancelling` (running job; it ends `cancelled`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CancelAnswer {
    pub id: String,
    pub status: String,
}

/// One server-sent event.
#[derive(Debug, Clone, PartialEq)]
pub struct SseEvent {
    pub name: String,
    pub id: Option<String>,
    pub data: String,
}

/// Parses one SSE block (the lines before a blank line). Comments
/// (keep-alives) and blocks without data give `None`.
pub fn parse_sse_block(block: &str) -> Option<SseEvent> {
    let mut ev = SseEvent { name: "message".to_string(), id: None, data: String::new() };
    let mut has_data = false;
    for line in block.lines() {
        if line.starts_with(':') {
            continue;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => ev.name = value.to_string(),
            "id" => ev.id = Some(value.to_string()),
            "data" => {
                if has_data {
                    ev.data.push('\n');
                }
                ev.data.push_str(value);
                has_data = true;
            }
            _ => {}
        }
    }
    has_data.then_some(ev)
}

/// Largest SSE event accepted (the server sends at most about 64 KiB).
const MAX_EVENT_BYTES: usize = 1024 * 1024;

/// How long the log stream may take to start to answer.
const STREAM_ANSWER: Duration = Duration::from_secs(30);

/// Reads a response body on a thread, so that the receiver can tell silence
/// from a slow transfer.
fn read_on_a_thread(mut resp: Response) -> std::sync::mpsc::Receiver<Result<Vec<u8>, String>> {
    use std::io::Read;
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    std::thread::spawn(move || {
        let mut chunk = vec![0u8; 16 * 1024];
        loop {
            match resp.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(Ok(chunk[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    break;
                }
            }
        }
    });
    rx
}

/// `GET /build/{id}/binary`: the body, chunk by chunk.
pub struct ArtifactStream {
    /// The `x-sha256` header: what the server says the file is.
    pub sha256: Option<String>,
    /// `Content-Length`.
    pub length: Option<u64>,
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
}

impl ArtifactStream {
    /// The next piece; `Ok(None)` when the body ended. Fails when the
    /// connection breaks or `silence` passes without a byte.
    pub fn next_chunk(&mut self, silence: Duration) -> Result<Option<Vec<u8>>, KovalError> {
        match self.rx.recv_timeout(silence) {
            Ok(Ok(chunk)) => Ok(Some(chunk)),
            Ok(Err(e)) => Err(KovalError::new(ErrorCode::Network, text!("download interrupted: {e}", e))),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                Err(KovalError::new(ErrorCode::Network, text!("download interrupted: no data for {seconds} s", seconds = silence.as_secs())))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Ok(None),
        }
    }
}

/// `GET /build/{id}/log/stream`, read on a thread so that silence can be
/// detected (the server sends a keep-alive at least every 15 s).
pub struct LogStream {
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
    buf: Vec<u8>,
    closed: bool,
}

impl LogStream {
    /// The next event; `Ok(None)` when the server closed the stream.
    /// Fails with `Timeout` after `silence` without any byte.
    pub fn next(&mut self, silence: Duration) -> Result<Option<SseEvent>, KovalError> {
        loop {
            if let Some(end) = self.buf.windows(2).position(|w| w == b"\n\n") {
                let block: Vec<u8> = self.buf.drain(..end + 2).collect();
                if let Some(e) = parse_sse_block(&String::from_utf8_lossy(&block)) {
                    return Ok(Some(e));
                }
                continue;
            }
            if self.closed {
                return Ok(None);
            }
            if self.buf.len() > MAX_EVENT_BYTES {
                return Err(KovalError::new(ErrorCode::BadResponse, text!("log stream: event too large")));
            }
            match self.rx.recv_timeout(silence) {
                Ok(Ok(chunk)) => self.buf.extend(chunk.into_iter().filter(|b| *b != b'\r')),
                Ok(Err(e)) => return Err(KovalError::new(ErrorCode::Network, text!("log stream: {e}", e))),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    return Err(KovalError::new(ErrorCode::Timeout, text!("log stream: no data for {seconds} s", seconds = silence.as_secs())))
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => self.closed = true,
            }
        }
    }
}

/// Sends a request of the client without a total timeout, and waits `patience`
/// for the answer to begin.
fn send_within(req: reqwest::blocking::RequestBuilder, patience: Duration, late: impl FnOnce() -> KovalError) -> Result<Response, KovalError> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(req.send());
    });
    rx.recv_timeout(patience).map_err(|_| late())?.map_err(net_err)
}

fn net_err(e: reqwest::Error) -> KovalError {
    let lasting = crate::error::is_lasting(&e);
    let error = if e.is_timeout() {
        KovalError::new(ErrorCode::Timeout, text!("request timed out: {e}", e))
    } else {
        KovalError::new(ErrorCode::Network, text!("network request failed: {e}", e))
    };
    error.lasting_if(lasting)
}

/// Turn a non-success response into a typed error.
fn check(resp: Response) -> Result<Response, KovalError> {
    let resp = redirect::refuse(resp, Setting::Server)?;
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let body = resp.text().unwrap_or_default();
    Err(KovalError::from_http(status, &body, retry_after))
}

fn parse<R: DeserializeOwned>(resp: Response) -> Result<R, KovalError> {
    // Read first: a body cut off on the way is a network fault, not an answer
    // that cannot be understood.
    let body = resp.bytes().map_err(net_err)?;
    serde_json::from_slice(&body).map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("failed to parse response JSON: {e}", e)))
}

impl ApiClient {
    /// Build a client. The token is resolved once, from `tokens`. No request
    /// follows a redirect.
    pub fn new(server_url: Option<String>, tokens: &dyn TokenSource) -> Result<Self, KovalError> {
        let server_url = server_url.ok_or_else(|| KovalError::new(ErrorCode::ServerNotConfigured, text!("server URL is not set")))?;
        let token = tokens.token()?;
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| KovalError::new(ErrorCode::UsageGeneric, text!("invalid token characters: {e}", e)))?;
        auth.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, auth);
        let client = redirect::client()
            .default_headers(headers.clone())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| KovalError::new(ErrorCode::Network, text!("failed to build HTTP client: {e}", e)))?;
        let stream_client = redirect::client()
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(10))
            .timeout(None)
            .build()
            .map_err(|e| KovalError::new(ErrorCode::Network, text!("failed to build HTTP client: {e}", e)))?;
        Ok(Self { client, stream_client, server_url: server_url.trim_end_matches('/').to_string() })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.server_url, path)
    }

    fn post<T: Serialize, R: DeserializeOwned>(&self, path: &str, body: &T) -> Result<R, KovalError> {
        parse(check(self.client.post(self.url(path)).json(body).send().map_err(net_err)?)?)
    }

    fn get<R: DeserializeOwned>(&self, path: &str) -> Result<R, KovalError> {
        parse(check(self.client.get(self.url(path)).send().map_err(net_err)?)?)
    }

    fn delete(&self, path: &str) -> Result<(), KovalError> {
        check(self.client.delete(self.url(path)).send().map_err(net_err)?).map(|_| ())
    }

    /// Principals of the identity provider (blocked ones too) and the live
    /// break-glass token (administrators only).
    pub fn list_tokens(&self) -> Result<Vec<TokenRecord>, KovalError> {
        self.get("/tokens")
    }

    /// Unblocks a blocked principal (admin). Anything else is refused (400).
    pub fn restore_token(&self, id: i64) -> Result<(), KovalError> {
        check(self.client.post(self.url(&format!("/tokens/{id}/restore"))).send().map_err(net_err)?).map(|_| ())
    }

    pub fn delete_token(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/tokens/{id}"))
    }

    /// `all` lists the jobs of every token (administrators only).
    pub fn list_jobs(&self, all: bool) -> Result<Vec<JobSummary>, KovalError> {
        self.get(if all { "/jobs?all=true" } else { "/jobs" })
    }

    pub fn job_status(&self, job_id: &str) -> Result<JobStatusView, KovalError> {
        self.get(&format!("/build/{job_id}/status"))
    }

    /// `POST /build/{id}/cancel`.
    pub fn cancel_job(&self, job_id: &str) -> Result<CancelAnswer, KovalError> {
        parse(check(self.client.post(self.url(&format!("/build/{job_id}/cancel"))).send().map_err(net_err)?)?)
    }

    /// `GET /build/{id}/log`: the stored log of a job (text).
    pub fn job_log(&self, job_id: &str) -> Result<String, KovalError> {
        let resp = self.stream_client.get(self.url(&format!("/build/{job_id}/log"))).timeout(Duration::from_secs(120)).send().map_err(net_err)?;
        check(resp)?.text().map_err(net_err)
    }

    /// `GET /build/{id}/log/stream`, resuming after the event
    /// with the id `last_event_id` (ids are opaque to the client).
    pub fn log_stream(&self, job_id: &str, last_event_id: Option<&str>) -> Result<LogStream, KovalError> {
        let mut req = self.stream_client.get(self.url(&format!("/build/{job_id}/log/stream"))).header("accept", "text/event-stream");
        if let Some(id) = last_event_id {
            req = req.header("last-event-id", id);
        }
        let rx = read_on_a_thread(check(send_within(req, STREAM_ANSWER, || {
            KovalError::new(ErrorCode::Timeout, text!("log stream: the server did not answer within {seconds} s", seconds = STREAM_ANSWER.as_secs()))
        })?)?);
        Ok(LogStream { rx, buf: Vec::new(), closed: false })
    }

    /// `GET /build/{id}/binary`: the result of a finished job. There is no
    /// limit on the whole transfer; the answer must start within 120 s.
    pub fn artifact(&self, job_id: &str) -> Result<ArtifactStream, KovalError> {
        let req = self.stream_client.get(self.url(&format!("/build/{job_id}/binary")));
        let resp = send_within(req, Duration::from_secs(120), || {
            KovalError::new(ErrorCode::Network, text!("download: the server did not answer within 120 s"))
        })?;
        let resp = check(resp)?;
        let sha256 = resp.headers().get("x-sha256").and_then(|v| v.to_str().ok()).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let length = resp.content_length();
        Ok(ArtifactStream { sha256, length, rx: read_on_a_thread(resp) })
    }

    /// `GET /build/{id}/provenance`: the signed provenance bundle of a job.
    pub fn provenance_bundle(&self, job_id: &str) -> Result<koval_provenance::bundle::Bundle, KovalError> {
        self.get(&format!("/build/{job_id}/provenance"))
    }

    /// Whatever the server answers, an error does not repeat `secret`.
    pub fn create_webhook(&self, url: &str, secret: &str) -> Result<serde_json::Value, KovalError> {
        self.post("/webhooks", &WebhookRequest { url: url.to_string(), secret: secret.to_string() }).map_err(|e| e.without_secret(secret))
    }

    /// A code for `project` at `git_ref` (the default branch when `None`).
    pub fn create_install_code(&self, project: &str, git_ref: Option<&str>) -> Result<InstallCode, KovalError> {
        self.post("/install-codes", &serde_json::json!({ "project": project, "ref": git_ref }))
    }

    pub fn list_install_codes(&self) -> Result<Vec<InstallGrant>, KovalError> {
        self.get("/install-codes")
    }

    /// Ends a code or pass of one's own; the build it made stops.
    pub fn withdraw_install_code(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/install-codes/{id}"))
    }

    pub fn list_webhooks(&self) -> Result<Vec<WebhookRecord>, KovalError> {
        self.get("/webhooks")
    }

    pub fn delete_webhook(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/webhooks/{id}"))
    }

    pub fn submit_job(&self, req: &schema::JobRequest) -> Result<JobSubmitted, KovalError> {
        self.post("/build", req)
    }

    /// `POST /plan`: what a build request would do. Waits longer than other
    /// requests: the server fetches the source first and gives up by itself
    /// (at most after 600 s).
    pub fn plan(&self, req: &schema::JobRequest) -> Result<schema::plan::BuildPlan, KovalError> {
        let resp = self.client.post(self.url("/plan")).timeout(Duration::from_secs(630)).json(req).send().map_err(net_err)?;
        parse(check(resp)?)
    }

    pub fn upload_pgo_profiles(&self, instrument_job_id: &str, files: Vec<(String, Vec<u8>)>) -> Result<PgoUploadResponse, KovalError> {
        let mut form = reqwest::blocking::multipart::Form::new();
        for (filename, content) in files {
            form = form.part("profile", reqwest::blocking::multipart::Part::bytes(content).file_name(filename));
        }
        let resp = self
            .client
            .post(self.url(&format!("/pgo/profiles/{instrument_job_id}")))
            .multipart(form)
            .send()
            .map_err(net_err)?;
        parse(check(resp)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::StaticToken;

    #[test]
    fn status_view_parses_server_shape() {
        let v: JobStatusView = serde_json::from_str(
            r#"{"status":"done","queued_at":"t0","started_at":"t1","finished_at":"t2","error_msg":null,"position":null,"job_type":"standard","artifact_sha256":"ab"}"#,
        )
        .unwrap();
        assert_eq!(v.status.status, "done");
        assert_eq!(v.artifact_sha256.as_deref(), Some("ab"));
        assert!(v.build_metadata.is_none() && !serde_json::to_string(&v).unwrap().contains("build_metadata"));
    }

    #[test]
    fn sse_blocks_parse_like_the_spec() {
        let e = parse_sse_block("event: log\nid: 7\ndata: {\"seq\":7}\n").unwrap();
        assert_eq!((e.name.as_str(), e.id.as_deref(), e.data.as_str()), ("log", Some("7"), "{\"seq\":7}"));
        assert!(parse_sse_block(":keep-alive\n").is_none());
        let e = parse_sse_block("data:a\ndata: b\n").unwrap();
        assert_eq!((e.name.as_str(), e.data.as_str()), ("message", "a\nb"));
    }

    #[test]
    fn log_stream_splits_events_and_detects_silence() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let mut s = LogStream { rx, buf: Vec::new(), closed: false };
        tx.send(Ok(b": ping\r\n\r\nevent: log\r\nid: 2\r\ndata: {\"seq\":2}".to_vec())).unwrap();
        tx.send(Ok(b"\r\n\r\nevent: end\ndata: {}\n\n".to_vec())).unwrap();
        assert_eq!(s.next(Duration::from_secs(1)).unwrap().unwrap().id.as_deref(), Some("2"));
        assert_eq!(s.next(Duration::from_secs(1)).unwrap().unwrap().name, "end");
        let e = s.next(Duration::from_millis(50)).unwrap_err();
        assert_eq!(e.code, ErrorCode::Timeout);
        drop(tx);
        assert!(s.next(Duration::from_millis(50)).unwrap().is_none());
    }

    #[test]
    fn new_requires_server_and_token() {
        let e = ApiClient::new(None, &StaticToken(Some("t".into()))).err().unwrap();
        assert_eq!(e.code, ErrorCode::ServerNotConfigured);
        let e = ApiClient::new(Some("http://x".into()), &StaticToken(None)).err().unwrap();
        assert_eq!(e.code, ErrorCode::NoToken);
    }
}
