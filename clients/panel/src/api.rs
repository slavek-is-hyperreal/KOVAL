//! The panel's calls: KOVAL's HTTP API with the user's own token, and state
//! pushes into OxiTerm sessions.

use koval_client::answer::{too_large, Limit, DOCUMENT, LOG, ONE};
use koval_client::client::{check_job_id, Both, Signer};
use koval_client::{ErrorCode, JobStatusView, KovalError};
use koval_provenance::digest::sha384;
use schema::JobSummary;
use serde::de::DeserializeOwned;
use std::time::Duration;

use crate::view::Patch;

pub struct Koval {
    http: reqwest::Client,
    base: String,
}

fn net(e: reqwest::Error) -> KovalError {
    // without_url: the message may be shown to the user
    KovalError::new(if e.is_timeout() { ErrorCode::Timeout } else { ErrorCode::Network }, format!("KOVAL does not answer: {}", e.without_url()))
}

async fn check(resp: reqwest::Response) -> Result<reqwest::Response, KovalError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let status = resp.status().as_u16();
    let (text, _) = start(resp, ONE).await;
    Err(KovalError::from_http(status, &String::from_utf8_lossy(&text), retry))
}

/// The body up to a little more than `limit.bytes`, and the error that ended it.
/// How long it may take is said by the request or by the caller.
async fn start(mut resp: reqwest::Response, limit: Limit) -> (Vec<u8>, Option<reqwest::Error>) {
    let mut all = Vec::new();
    while all.len() as u64 <= limit.bytes {
        match resp.chunk().await {
            Ok(Some(part)) => all.extend_from_slice(&part),
            Ok(None) => break,
            Err(e) => return (all, Some(e)),
        }
    }
    (all, None)
}

/// The whole body; `limit` as in [`koval_client::answer`].
async fn whole(resp: reqwest::Response, limit: Limit) -> Result<Vec<u8>, KovalError> {
    if resp.content_length().is_some_and(|n| n > limit.bytes) {
        return Err(too_large(limit));
    }
    match start(resp, limit).await {
        (_, Some(e)) => Err(net(e)),
        (all, None) if all.len() as u64 > limit.bytes => Err(too_large(limit)),
        (all, None) => Ok(all),
    }
}

const TIMEOUT: Duration = Duration::from_secs(10);
/// For the live log to begin, or to be refused.
const STREAM_ANSWER: Duration = if cfg!(test) { Duration::from_secs(3) } else { TIMEOUT };

/// `/build/{id}/{what}`, or the same under `/admin` for a build of somebody
/// else. The id is KOVAL's word, and one part of an address.
pub fn job_path(others: bool, job: &str, what: &str) -> Result<String, KovalError> {
    check_job_id(job).map_err(|e| KovalError::new(ErrorCode::BadResponse, format!("KOVAL names a bad job id: {}", e.message)))?;
    Ok(format!("{}/build/{job}/{what}", if others { "/admin" } else { "" }))
}

impl Koval {
    pub fn new(base: &str) -> Result<Self, KovalError> {
        // no redirects: the bearer token goes to the configured server only
        let http = reqwest::Client::builder().use_preconfigured_tls(koval_tls::config()).redirect(reqwest::redirect::Policy::none()).connect_timeout(TIMEOUT).build().map_err(net)?;
        Ok(Koval { http, base: base.trim_end_matches('/').to_string() })
    }

    /// The configured server, for koval-client's client.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// `path` is one of the panel's own; an address with a job in it comes from [`job_path`].
    /// For small answers; `/jobs` too, which has at most 50 of them.
    pub async fn get<T: DeserializeOwned>(&self, path: &str, token: Option<&str>) -> Result<T, KovalError> {
        self.read(path, token, ONE).await
    }

    async fn read<T: DeserializeOwned>(&self, path: &str, token: Option<&str>, limit: Limit) -> Result<T, KovalError> {
        let mut r = self.http.get(format!("{}{path}", self.base)).timeout(TIMEOUT);
        if let Some(t) = token {
            r = r.bearer_auth(t);
        }
        let body = whole(check(r.send().await.map_err(net)?).await?, limit).await?;
        serde_json::from_slice(&body).map_err(|e| KovalError::new(ErrorCode::BadResponse, format!("unexpected answer: {e}")))
    }

    /// Never signed, so it may be asked again and again: also of a build of somebody else.
    pub async fn status(&self, others: bool, job: &str, token: &str) -> Result<JobStatusView, KovalError> {
        self.read(&job_path(others, job, "status")?, Some(token), DOCUMENT).await
    }

    /// The same document whole, for what [`JobStatusView`] has no field for.
    pub async fn known(&self, job: &str, token: &str) -> Result<serde_json::Value, KovalError> {
        self.read(&job_path(false, job, "status")?, Some(token), DOCUMENT).await
    }

    /// One's own. Whether it stands in KOVAL's event log.
    pub async fn cancel(&self, job: &str, token: &str) -> Result<bool, KovalError> {
        let path = job_path(false, job, "cancel")?;
        check(self.http.post(format!("{}{path}", self.base)).bearer_auth(token).timeout(TIMEOUT).send().await.map_err(net)?).await.map(|r| !koval_client::events::not_written(r.headers()))
    }

    /// The log so far of one's own build, as text. No log yet is an empty one.
    pub async fn log(&self, job: &str, token: &str) -> Result<String, KovalError> {
        let path = job_path(false, job, "log")?;
        match check(self.http.get(format!("{}{path}", self.base)).bearer_auth(token).timeout(TIMEOUT).send().await.map_err(net)?).await {
            Ok(r) => Ok(String::from_utf8_lossy(&whole(r, LOG).await?).into_owned()),
            Err(e) if e.code == ErrorCode::NotFound => Ok(String::new()),
            Err(e) => Err(e),
        }
    }

    /// One's own builds, and how many acts of root and how many dangerous acts of
    /// administrators this person has not looked at: no word of it means none.
    pub async fn jobs(&self, token: &str) -> Result<(Vec<JobSummary>, u64, u64), KovalError> {
        let r = check(self.http.get(format!("{}/jobs", self.base)).bearer_auth(token).timeout(TIMEOUT).send().await.map_err(net)?).await?;
        let count = |name: &str| r.headers().get(name).and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
        let (root, acts) = (count("koval-root-acts"), count("koval-acts-unseen"));
        let body = whole(r, ONE).await?;
        serde_json::from_slice(&body).map(|jobs| (jobs, root, acts)).map_err(|e| KovalError::new(ErrorCode::BadResponse, format!("unexpected answer: {e}")))
    }

    /// A call whose refusal has a word for programs (`docs/frontends.md`), signed when there is a key.
    /// `path` holds a number that was looked at. Also given: whether KOVAL
    /// could not write it into its log.
    pub async fn act(&self, signer: Option<&dyn Signer>, token: &str, method: reqwest::Method, path: &str, body: Option<&serde_json::Value>) -> Result<(serde_json::Value, bool), Refusal> {
        self.call(signer, token, method, path, body).await.map(|d| (d.answer, d.unwritten))
    }

    pub async fn call(&self, signer: Option<&dyn Signer>, token: &str, method: reqwest::Method, path: &str, body: Option<&serde_json::Value>) -> Result<Did, Refusal> {
        // An approval forces lines to disk and may move many files.
        let patience = match path {
            p if p.ends_with("/approve") => Duration::from_secs(120),
            // KOVAL unpacks and reads the whole package first.
            "/admin/plugins/import" => Duration::from_secs(45 * 60),
            _ => TIMEOUT,
        };
        let bytes = body.map(|b| b.to_string()).unwrap_or_default();
        let proof = match signer {
            Some(s) => s.sign(method.as_str(), path, sha384(bytes.as_bytes()), sha384(token.as_bytes()))?,
            None => None,
        };
        let mut r = self.http.request(method, format!("{}{path}", self.base)).bearer_auth(token).timeout(patience);
        if let Some(p) = proof {
            r = r.header(koval_provenance::proof::HEADER, p);
        }
        if body.is_some() {
            r = r.header("content-type", "application/json").body(bytes);
        }
        let r = r.send().await.map_err(net)?;
        let wrong_codes = r.headers().get("koval-wrong-codes").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
        if r.status().is_success() {
            let unwritten = koval_client::events::not_written(r.headers());
            let body = whole(r, DOCUMENT).await?;
            // 204
            if body.is_empty() {
                return Ok(Did { answer: serde_json::Value::Null, unwritten, wrong_codes });
            }
            return serde_json::from_slice(&body).map(|answer| Did { answer, unwritten, wrong_codes }).map_err(|_| Refusal::bad());
        }
        let retry = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        let status = r.status().as_u16();
        let (text, _) = start(r, DOCUMENT).await;
        let v: serde_json::Value = serde_json::from_slice(&text).unwrap_or_default();
        Err(Refusal {
            reason: v["reason"].as_str().unwrap_or("").to_string(),
            text: serde_json::from_value(v["text"].clone()).ok(),
            e: Box::new(KovalError::from_http(status, &String::from_utf8_lossy(&text), retry)),
            body: Box::new(v),
            wrong_codes,
        })
    }

    /// The live log (`text/event-stream`), open until the job ends. Signed only
    /// where a person has just pressed for the log of somebody else's build.
    pub async fn log_stream(&self, signer: Option<&dyn Signer>, others: bool, job: &str, token: &str) -> Result<EventStream, KovalError> {
        let path = job_path(others, job, "log/stream")?;
        let mut r = self.http.get(format!("{}{path}", self.base)).bearer_auth(token).header("accept", "text/event-stream");
        if let Some(s) = signer {
            if let Some(proof) = s.sign("GET", &path, sha384(b""), sha384(token.as_bytes()))? {
                r = r.header(koval_provenance::proof::HEADER, proof);
            }
        }
        // No time limit on the stream, so there is one on its beginning.
        let begun = tokio::time::timeout(STREAM_ANSWER, async { check(r.send().await.map_err(net)?).await }).await;
        let resp = begun.map_err(|_| KovalError::new(ErrorCode::Timeout, "KOVAL does not answer: the live log does not begin"))??;
        Ok(EventStream { resp, buf: Vec::new() })
    }
}

/// What KOVAL answered to a change.
pub struct Did {
    pub answer: serde_json::Value,
    /// It is done and not in KOVAL's event log.
    pub unwritten: bool,
    /// So many wrong phone codes were typed before the right one of this request.
    pub wrong_codes: u64,
}

/// Why KOVAL did not do what an act needs.
pub struct Refusal {
    /// The server's word for programs; empty when it gave none.
    pub reason: String,
    /// For people, where the server says it in both languages.
    pub text: Option<Both>,
    pub e: Box<KovalError>,
    /// The whole answer.
    pub body: Box<serde_json::Value>,
    /// As in [`Did`].
    pub wrong_codes: u64,
}

impl Refusal {
    pub fn bad() -> Refusal {
        KovalError::new(ErrorCode::BadResponse, "unexpected answer from KOVAL").into()
    }
}

impl From<KovalError> for Refusal {
    fn from(e: KovalError) -> Refusal {
        Refusal { reason: String::new(), text: None, e: Box::new(e), body: Default::default(), wrong_codes: 0 }
    }
}

/// One server-sent event.
#[derive(Debug, PartialEq)]
pub struct Event {
    pub name: String,
    pub data: String,
}

pub struct EventStream {
    resp: reqwest::Response,
    buf: Vec<u8>,
}

/// Larger than any event KOVAL sends; a stream without event ends is refused.
const MAX_EVENT: usize = 1024 * 1024;
/// KOVAL sends a comment at least every 15 s.
const SILENCE: Duration = Duration::from_secs(60);

impl EventStream {
    /// The next event, or `None` when the server closed the stream.
    pub async fn next(&mut self) -> Result<Option<Event>, KovalError> {
        loop {
            if let Some(end) = self.buf.windows(2).position(|w| w == b"\n\n") {
                let block: Vec<u8> = self.buf.drain(..end + 2).collect();
                if let Some(e) = parse_event(&String::from_utf8_lossy(&block)) {
                    return Ok(Some(e));
                }
                continue;
            }
            if self.buf.len() > MAX_EVENT {
                return Err(KovalError::new(ErrorCode::BadResponse, "log stream: event too large"));
            }
            match tokio::time::timeout(SILENCE, self.resp.chunk()).await {
                Ok(Ok(Some(c))) => self.buf.extend(c.iter().filter(|b| **b != b'\r')),
                Ok(Ok(None)) => return Ok(None),
                Ok(Err(e)) => return Err(net(e)),
                Err(_) => return Err(KovalError::new(ErrorCode::Timeout, "log stream: no sign of life")),
            }
        }
    }
}

/// `None` for a block that is only a comment (keep-alive).
fn parse_event(block: &str) -> Option<Event> {
    let (mut name, mut data) = ("message", Vec::new());
    for line in block.lines() {
        match line.split_once(':') {
            Some(("event", v)) => name = v.strip_prefix(' ').unwrap_or(v),
            Some(("data", v)) => data.push(v.strip_prefix(' ').unwrap_or(v)),
            _ => {}
        }
    }
    (!data.is_empty()).then(|| Event { name: name.into(), data: data.join("\n") })
}

/// Pushes into OxiTerm sessions (`POST /sessions/{id}/patch`).
pub struct Oxiterm {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Oxiterm {
    pub fn new(base: &str, token: &str) -> Result<Self, KovalError> {
        let http = reqwest::Client::builder().use_preconfigured_tls(koval_tls::config()).redirect(reqwest::redirect::Policy::none()).timeout(TIMEOUT).build().map_err(net)?;
        Ok(Oxiterm { http, base: base.trim_end_matches('/').to_string(), token: token.to_string() })
    }

    /// False when the session is gone: the caller drops its tokens. A network
    /// problem is not an answer about the session, so it counts as alive.
    pub async fn push(&self, session: u64, patch: &Patch) -> bool {
        for part in crate::view::parts(patch) {
            if !self.send(session, &part).await {
                return false;
            }
        }
        true
    }

    async fn send(&self, session: u64, patch: &Patch) -> bool {
        let r = self.http.post(format!("{}/sessions/{session}/patch", self.base)).bearer_auth(&self.token).json(patch).send().await;
        match r {
            Ok(r) if r.status().as_u16() == 404 => false,
            Ok(r) if !r.status().is_success() => {
                log!("koval-panel: OxiTerm refused a patch: HTTP {}", r.status().as_u16());
                true
            }
            Ok(_) => true,
            Err(e) => {
                log!("koval-panel: OxiTerm does not answer: {}", e.without_url());
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers one request with `mib` MiB of blanks; gives how much was sent.
    fn answers(status: &'static str, mib: usize) -> (String, std::thread::JoinHandle<usize>) {
        use std::io::{ErrorKind, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let sender = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            // Nobody reads and nobody hangs up: that is a failure, not a wait.
            c.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = c.read(&mut [0u8; 8192]);
            c.write_all(format!("HTTP/1.1 {status}\r\nconnection: close\r\n\r\n").as_bytes()).unwrap();
            let blanks = vec![b' '; 1 << 20];
            for sent in 0..mib {
                if let Err(e) = c.write_all(&blanks) {
                    assert!(!matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut), "the client kept the connection");
                    return sent;
                }
            }
            mib
        });
        (url, sender)
    }

    /// A connection is closed by a task of the runtime, so the test must not
    /// block the thread that runs it.
    async fn sent(sender: std::thread::JoinHandle<usize>) -> usize {
        tokio::task::spawn_blocking(move || sender.join().unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn an_answer_larger_than_any_real_one_is_not_read_to_its_end() {
        let all = async {
            let of = |url: &str| Koval::new(url).unwrap();
            let (url, sender) = answers("200 OK", 24);
            let e = of(&url).get::<serde_json::Value>("/whoami", None).await.unwrap_err();
            assert!(e.code == ErrorCode::BadResponse && e.message.contains("larger than 1 MiB"), "{e}");
            assert!(sent(sender).await < 24);
            let (url, sender) = answers("200 OK", 88);
            let e = of(&url).status(false, "j1", "t").await.unwrap_err();
            assert!(e.message.contains("larger than 64 MiB") && sent(sender).await < 88, "{e}");
            let (url, sender) = answers("200 OK", 40);
            let e = of(&url).log("j1", "t").await.unwrap_err();
            assert!(e.message.contains("larger than 16 MiB") && sent(sender).await < 40, "{e}");
            // A refusal keeps its number, and only the start of its text is read.
            let (url, sender) = answers("503 Service Unavailable", 24);
            let e = of(&url).get::<serde_json::Value>("/jobs", Some("t")).await.unwrap_err();
            assert!(e.http_status == Some(503) && sent(sender).await < 24, "{e}");
        };
        tokio::time::timeout(Duration::from_secs(30), all).await.expect("the test took too long");
    }

    /// The live log may be open for hours, but it must begin.
    #[tokio::test]
    async fn a_live_log_that_does_not_begin_holds_nobody() {
        for head in ["", "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 100\r\n\r\nthe disk"] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let koval = Koval::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
            let silent = async {
                let (c, _) = listener.accept().await.unwrap();
                c.writable().await.unwrap();
                c.try_write(head.as_bytes()).unwrap();
                std::future::pending::<()>().await;
            };
            let e = tokio::select! {
                r = tokio::time::timeout(Duration::from_secs(8), koval.log_stream(None, false, "j1", "t")) => r.expect("the panel waits for ever").err().unwrap(),
                () = silent => unreachable!(),
            };
            assert_eq!(e.code, ErrorCode::Timeout, "{e}");
        }
    }

    #[test]
    fn events_and_comments() {
        assert_eq!(parse_event(": keep-alive\n\n"), None);
        assert_eq!(parse_event("id: 7\nevent: log\ndata: {\"a\":\ndata: 1}\n\n"), Some(Event { name: "log".into(), data: "{\"a\":\n1}".into() }));
    }

    #[tokio::test]
    async fn both_clients_use_a_post_quantum_exchange() {
        use koval_tls::testing::{group, NamedGroup, Peer, Version};
        let known = [group::X25519, group::SECP384R1, group::X25519MLKEM768];
        let (koval, oxiterm) = (Peer::start(&known, Version::Any), Peer::start(&known, Version::Any));
        let at = |p: &Peer| format!("https://localhost:{}", p.port);
        assert!(Koval::new(&at(&koval)).unwrap().http.get(at(&koval)).send().await.is_err(), "nobody's certificate");
        assert!(Oxiterm::new(&at(&oxiterm), "t").unwrap().http.get(at(&oxiterm)).send().await.is_err());
        for peer in [koval, oxiterm] {
            assert_eq!(peer.met().used, Some(NamedGroup::X25519MLKEM768));
        }
    }
}
