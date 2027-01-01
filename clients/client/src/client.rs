use crate::answer::{self, Limit, DOCUMENT, LIST, LOG, ONE};
use zeroize::Zeroizing;
use crate::error::{ErrorCode, KovalError};
use crate::lang::{Lang, Text};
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
    /// `error_msg` in both languages, without the suggestions at its end.
    /// Absent when the server has only the English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_text: Option<Both>,
    /// What the server recorded about the build (`docs/api.md`, section 2):
    /// SWARog decision and scan, time test, needed glibc. Kept as sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_metadata: Option<serde_json::Value>,
    /// The recipe the job was asked with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<schema::RecipeUsed>,
    /// What KOVAL Guard said when the job was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<schema::guard::GuardReport>,
    /// What it says with today's advisories, when that is something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard_now: Option<GuardNow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardNow {
    pub compared_at: String,
    pub report: schema::guard::GuardReport,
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
    /// The recipe the server took; absent from a server that knows none.
    #[serde(default)]
    pub recipe: Option<schema::RecipeUsed>,
}

/// `GET /factors`: one's own second factors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactorsView {
    /// What stands in every proof for this server, as the server says.
    pub address: String,
    /// Tells servers with one address apart ([`koval_provenance::proof::server_name`]).
    #[serde(default)]
    pub identity: String,
    /// Who the server takes one for, as a new key signs it.
    pub person: PersonView,
    /// Whether the server takes phone codes; `None`: it is older than they are.
    #[serde(default)]
    pub phone_codes: Option<bool>,
    pub factors: Vec<FactorView>,
}

impl FactorsView {
    /// The server as proofs name it.
    pub fn server(&self) -> String {
        koval_provenance::proof::server_name(&self.address, &self.identity)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonView {
    pub issuer: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactorView {
    pub id: i64,
    /// `computer` or `phone`.
    pub kind: String,
    pub name: String,
    pub key: Option<String>,
    pub made_at: String,
    pub used_at: Option<String>,
    /// False: made for another address than the server has now, or a phone code
    /// that does not count.
    pub works: bool,
    /// Switched off after ten wrong codes.
    #[serde(default)]
    pub off: bool,
}

/// A text that is wiped from memory when it goes.
#[derive(Deserialize)]
#[serde(from = "String")]
pub struct Wiped(Zeroizing<String>);

impl From<String> for Wiped {
    fn from(s: String) -> Wiped {
        Wiped(Zeroizing::new(s))
    }
}

impl std::ops::Deref for Wiped {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

/// A phone that waits for its first code. No `Debug`: it holds the secret.
#[derive(Deserialize)]
pub struct PhoneSetup {
    pub setup: String,
    /// 32 characters to type.
    pub secret: Wiped,
    /// For a QR code.
    pub otpauth: Wiped,
    pub until: String,
}

/// A text of the server in both languages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Both {
    pub en: String,
    pub pl: String,
}

impl Both {
    pub fn text(&self) -> Text {
        Text::given(self.en.as_str(), vec![(polish(), self.pl.clone())])
    }
}

fn polish() -> Lang {
    Lang::find("pl").unwrap_or(Lang::ENGLISH)
}

/// A sentence of `build_metadata` with the Polish that the server sent beside
/// it (`texts`). Words of the project, of the build or of a plugin have none,
/// and neither has anything from an older server.
pub fn said(metadata: &serde_json::Value, english: &str) -> Text {
    let of = |l: &serde_json::Value| (l["en"] == english).then(|| l["pl"].as_str().map(str::to_string))?;
    match metadata["texts"].as_array().into_iter().flatten().find_map(of) {
        Some(pl) => Text::given(english, vec![(polish(), pl)]),
        None => Text::verbatim(english),
    }
}

/// How the English paragraph with suggestions at the end of `error_msg` starts.
const SUGGESTS: &str = "\nKoval suggests";

impl JobStatusView {
    /// Why the job failed or was cancelled. `own_advice`: the caller says the
    /// server's suggestions itself. A reader of Polish is told when the server
    /// has the sentence in English only.
    pub fn reason(&self, own_advice: bool) -> Option<Text> {
        let whole = self.status.error_msg.as_deref()?;
        let (said, advice) = whole.split_at(whole.rfind(SUGGESTS).unwrap_or(whole.len()));
        let advice = if own_advice { "" } else { advice };
        let english = format!("{said}{advice}");
        let pl = match self.error_text.as_ref().filter(|b| b.en == said) {
            Some(both) => format!("{}{advice}", both.pl),
            None => only_english(&english).show(polish()),
        };
        Some(Text::given(english, vec![(polish(), pl)]))
    }
}

/// For a reader of another language: what the code means, and that the rest is
/// the server's English.
fn only_english(text: &str) -> Text {
    match text.split_once(':').and_then(|(code, _)| ErrorCode::from_code(code)) {
        Some(code) => text!("{meaning} The server has the rest in English only: {text}", meaning = code.summary(), text),
        None => text!("(The server has this message in English only.) {text}", text),
    }
}

/// What root did on the server (`GET /admin/root-acts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RootAct {
    pub id: i64,
    pub at: String,
    pub act: String,
    pub name: String,
    /// `root`, or `release list`.
    pub by: String,
    pub release: Option<String>,
    /// The name that `sudo` gave; whoever is root can write any there.
    pub sudo_claims: Option<String>,
    pub text: Both,
}

/// `POST /acts`: a wish that waits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskedAct {
    pub act: String,
    pub number: String,
    pub status: String,
    pub message: String,
    pub text: Both,
    pub link: Option<String>,
    /// The command that approves it.
    pub koval: String,
    pub until: String,
    /// Seconds between two questions how it stands.
    pub interval: u64,
}

/// A line of `GET /acts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaitingAct {
    pub number: String,
    pub act: String,
    /// The name its program gave, and whether the program proved it.
    pub client: String,
    pub proven: bool,
    pub address: String,
    pub asked_at: String,
}

/// The text a person approves, exactly as the server sent it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShownAct {
    pub number: String,
    pub snapshot: String,
    pub word: String,
    pub text: Both,
    #[serde(default)]
    pub address: String,
    pub until: String,
}

#[derive(Debug, Clone)]
pub enum ApprovedAct {
    Done,
    /// Nothing was done: this is the text now.
    Changed(Box<ShownAct>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// `full` or `read`.
    pub level: String,
    /// It ends then, however busy.
    pub until: String,
    /// It ends after so many seconds without use.
    pub idle: u64,
}

/// What the server says to the opening of a part.
#[derive(Debug, Clone)]
pub enum Opened {
    Yes(Part),
    /// It does not know this computer as one of this person.
    NotKnown,
    Wait(u64),
    /// This computer's clock is so many seconds ahead.
    Clock(i64),
}

/// What the server says to a phone code that is to open a part.
#[derive(Debug, Clone)]
pub enum PhoneOpened {
    Yes(Part),
    /// Wrong, or used before: the next one may be right.
    Wrong,
    /// Switched off after ten wrong ones; it has to be set up again.
    Off,
}

/// `GET /notices` (`docs/notices.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnseenNotices {
    pub unseen_acts: u64,
    pub acts: Vec<UnseenAct>,
    pub notices: Vec<Notice>,
}

/// A dangerous act that was done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnseenAct {
    pub id: i64,
    pub act: String,
    pub name: String,
    /// The account that approved it.
    pub by: i64,
    pub mine: bool,
    pub at: String,
    pub factor: String,
    pub text: Both,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: i64,
    pub reason: String,
    pub text: serde_json::Value,
    pub count: i64,
    pub lines: Vec<serde_json::Value>,
    pub first_at: String,
    pub last_at: String,
    pub mailed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoticeChoices {
    pub mail_server: bool,
    pub address: Option<String>,
    pub choices: Vec<NoticeChoice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoticeChoice {
    pub reason: String,
    pub text: serde_json::Value,
    pub way: String,
    pub first: String,
    pub at_once: bool,
}

/// What became of a change.
#[derive(Debug, Clone)]
pub enum ChosenNotice {
    /// Nothing was changed: this act has to be asked for and approved.
    Ask(ActToAsk),
    Done,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ActToAsk {
    pub act: String,
    pub object: String,
    pub values: serde_json::Value,
}

/// `GET /build/{id}/guard`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardParts {
    pub job: String,
    pub guard: schema::guard::GuardReport,
    /// Where the verdict of today is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard_now: Option<serde_json::Value>,
    /// `None`: the server kept no list of this build.
    pub components: Option<Vec<GuardComponent>>,
}

/// A part of a program. Its name was chosen by a stranger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardComponent {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    /// The project's tests use it, and the program does not.
    #[serde(default)]
    pub tests_only: bool,
    /// Where it comes from, as the server says it.
    #[serde(flatten)]
    pub source: serde_json::Map<String, serde_json::Value>,
}

impl GuardComponent {
    /// Where the part comes from. Addresses are strangers' words.
    pub fn origin(&self) -> Text {
        let word = |k: &str| self.source.get(k).and_then(|v| v.as_str()).map(crate::text::one_line).unwrap_or_default();
        match word("source").as_str() {
            "crates_io" => text!("crates.io"),
            "other_registry" => text!("another registry: {address}", address = word("registry")),
            "git" => text!("git: {address}", address = word("repository")),
            "path" => text!("a directory, origin unknown"),
            "own" => text!("the project itself"),
            "submodule" => text!("git submodule: {address}", address = word("repository")),
            "project" => text!("the commit that is built"),
            "debian" => text!("Debian {release}", release = word("release")),
            "guest_binary" => text!("Debian, source package unknown"),
            "shared_library" => text!("a shared library, version unknown"),
            "copied_source" => text!("copied source code"),
            other => Text::verbatim(other.to_string()),
        }
    }
}

/// What the server says to a new key.
#[derive(Debug, Clone)]
pub enum Added {
    Yes,
    /// The server itself says that it did not take the key.
    No(KovalError),
    WrongCode,
    /// The code is still good; a new proof in so many seconds will do.
    Wait(u64),
    /// The code is still good; this computer's clock is so many seconds ahead.
    Clock(i64),
}

/// Signs what only an administrator does, while the administrator's part is
/// open (`koval unlock`). It never holds up a build.
pub trait Signer: Send + Sync {
    /// The value of [`koval_provenance::proof::HEADER`], or `None` while no part
    /// is open. `path`: with the query, as it is sent. The digests are SHA-384.
    fn sign(&self, method: &str, path: &str, body: [u8; 48], token: [u8; 48]) -> Result<Option<String>, KovalError>;
}

/// Whether the part is of use for this path: things of others, and the acts.
fn is_signed(path: &str) -> bool {
    ["/admin/", "/acts", "/parts", "/factors/", "/notices"].iter().any(|p| path.starts_with(p))
}

pub struct ApiClient {
    /// SHA-384 of the bearer token.
    token: [u8; 48],
    signer: Option<std::sync::Arc<dyn Signer>>,
    pub(crate) client: Client,
    /// Same headers, no total timeout: for the log stream, which stays open
    /// for the whole build (silence is watched by [`LogStream`] instead).
    stream_client: Client,
    server_url: String,
    /// Before the address of a job or of the list: "", or "/admin" for the
    /// jobs of everybody.
    jobs: &'static str,
    /// The server did something and could not write it into its event log.
    unwritten: std::sync::Arc<std::sync::atomic::AtomicBool>,
    root_acts: std::sync::Arc<std::sync::atomic::AtomicU64>,
    acts_unseen: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

/// A job id as a path and URL segment. In an address `../admin/...` would
/// lead to another route.
pub fn check_job_id(id: &str) -> Result<(), KovalError> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        Ok(())
    } else {
        Err(KovalError::new(ErrorCode::UsageGeneric, text!("'{id}' is not a job id", id)))
    }
}

/// The address of a plugin with the build in its place. `route`: as it stands
/// under `routes` in `GET /plugins`.
pub fn plugin_path(route: &serde_json::Value, job: Option<&str>) -> Result<String, KovalError> {
    let path = route["path"].as_str().unwrap_or("").to_string();
    match (route["job"].as_str(), job) {
        (Some(param), Some(job)) => {
            check_job_id(job)?;
            Ok(path.replace(&format!("{{{param}}}"), job))
        }
        (Some(_), None) => Err(KovalError::new(ErrorCode::UsageGeneric, text!("this address is about a build: name the job after it"))),
        (None, Some(_)) => Err(KovalError::new(ErrorCode::UsageGeneric, text!("this address is not about a build: leave the job out"))),
        (None, None) => Ok(path),
    }
}

/// What is asked of a list that a plugin gives.
#[derive(Debug, Clone, Default)]
pub struct PluginQuestion {
    /// Field and value; an entry has to have all of them.
    pub filter: Vec<(String, String)>,
    pub search: Option<String>,
    /// `-` in front: the other way round.
    pub sort: Option<String>,
    pub limit: Option<u32>,
    /// The `next` of the answer before.
    pub after: Option<u64>,
}

impl PluginQuestion {
    fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut out: Vec<(&'static str, String)> = self.filter.iter().map(|(field, value)| ("filter", format!("{field}:{value}"))).collect();
        out.extend(self.search.clone().map(|s| ("search", s)));
        out.extend(self.sort.clone().map(|s| ("sort", s)));
        out.extend(self.limit.map(|n| ("limit", n.to_string())));
        out.extend(self.after.map(|n| ("after", n.to_string())));
        out
    }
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
fn send_within(client: &Client, req: reqwest::blocking::Request, patience: Duration, late: impl FnOnce() -> KovalError) -> Result<Response, KovalError> {
    let (tx, rx) = std::sync::mpsc::channel();
    let client = client.clone();
    std::thread::spawn(move || {
        let _ = tx.send(client.execute(req));
    });
    rx.recv_timeout(patience).map_err(|_| late())?.map_err(net_err)
}

fn net_err(e: reqwest::Error) -> KovalError {
    let error = if e.is_timeout() {
        KovalError::new(ErrorCode::Timeout, text!("request timed out: {e}", e))
    } else {
        KovalError::new(ErrorCode::Network, text!("network request failed: {e}", e))
    };
    error.because_of(&e)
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
    let body = answer::refusal(resp);
    Err(KovalError::from_http(status, &body, retry_after))
}

pub(crate) fn read_as<R: DeserializeOwned>(v: serde_json::Value) -> Result<R, KovalError> {
    serde_json::from_value(v).map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("failed to parse response JSON: {e}", e)))
}

/// The server says this one in English only.
fn crowded(reason: Option<&str>, e: KovalError) -> KovalError {
    match reason {
        Some("crowded") => e.shown_as(text!("too many tries in your name within a minute. Wait a minute. If they were not yours, somebody else is signed in as you: sign out everywhere at your identity provider")),
        _ => e,
    }
}

/// `limit`: see [`answer`].
fn parse<R: DeserializeOwned>(resp: Response, limit: Limit) -> Result<R, KovalError> {
    // Read first: a body cut off on the way is a network fault, not an answer
    // that cannot be understood.
    let body = answer::whole(resp, limit, net_err)?;
    serde_json::from_slice(&body).map_err(|e| KovalError::new(ErrorCode::BadResponse, text!("failed to parse response JSON: {e}", e)))
}

impl ApiClient {
    /// Build a client. The token is resolved once, from `tokens`. No request
    /// follows a redirect.
    pub fn new(server_url: Option<String>, tokens: &dyn TokenSource) -> Result<Self, KovalError> {
        let server_url = server_url.ok_or_else(|| KovalError::new(ErrorCode::ServerNotConfigured, text!("server URL is not set")))?;
        // It would go before the host of an address and make it look like another.
        if reqwest::Url::parse(&server_url).is_ok_and(|u| !u.username().is_empty() || u.password().is_some()) {
            return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the server's address must not hold a name or password before an @")));
        }
        let token = tokens.token()?;
        let digest = koval_provenance::digest::sha384(token.as_bytes());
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
        Ok(Self { token: digest, signer: None, client, stream_client, server_url: server_url.trim_end_matches('/').to_string(), jobs: "", unwritten: Default::default(), root_acts: Default::default(), acts_unseen: Default::default() })
    }

    /// With `all` the job calls reach the jobs of everybody (`/admin/...`):
    /// only when the person asked for it. The server checks the right.
    pub fn of_everybody(mut self, all: bool) -> Self {
        self.jobs = if all { "/admin" } else { "" };
        self
    }

    /// What tells that something was done and not written into the server's
    /// event log; one flag may serve several clients.
    pub fn noting(mut self, unwritten: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.unwritten = unwritten;
        self
    }

    /// Where to keep how many acts of root this person has not seen yet, as the
    /// newest answer says.
    pub fn counting(mut self, root_acts: std::sync::Arc<std::sync::atomic::AtomicU64>) -> Self {
        self.root_acts = root_acts;
        self
    }

    /// The same for dangerous acts of any administrator.
    pub fn counting_acts(mut self, acts_unseen: std::sync::Arc<std::sync::atomic::AtomicU64>) -> Self {
        self.acts_unseen = acts_unseen;
        self
    }

    pub fn signed_by(mut self, signer: std::sync::Arc<dyn Signer>) -> Self {
        self.signer = Some(signer);
        self
    }

    /// The finished request, with a proof where one is of use.
    fn finished(&self, req: reqwest::blocking::RequestBuilder) -> Result<reqwest::blocking::Request, KovalError> {
        let mut req = req.build().map_err(net_err)?;
        let Some(signer) = self.signer.as_ref().filter(|_| is_signed(req.url().path())) else { return Ok(req) };
        let path = match req.url().query() {
            Some(q) => format!("{}?{q}", req.url().path()),
            None => req.url().path().to_string(),
        };
        let body = match req.body() {
            None => &[][..],
            // A body that is read while it is sent cannot be signed.
            Some(b) => match b.as_bytes() {
                Some(b) => b,
                None => return Ok(req),
            },
        };
        if let Some(proof) = signer.sign(req.method().as_str(), &path, koval_provenance::digest::sha384(body), self.token)? {
            let mut value = HeaderValue::from_str(&proof).map_err(|_| KovalError::new(ErrorCode::LocalIo, text!("the key of the open part gave no proof")))?;
            value.set_sensitive(true);
            req.headers_mut().insert(koval_provenance::proof::HEADER, value);
        }
        Ok(req)
    }

    pub(crate) fn send(&self, req: reqwest::blocking::RequestBuilder) -> Result<Response, KovalError> {
        let resp = self.client.execute(self.finished(req)?).map_err(net_err)?;
        // Status polls do not carry it: without it nothing new is known.
        if let Some(unseen) = resp.headers().get("koval-root-acts").and_then(|v| v.to_str().ok()?.parse().ok()) {
            self.root_acts.store(unseen, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(unseen) = resp.headers().get("koval-acts-unseen").and_then(|v| v.to_str().ok()?.parse().ok()) {
            self.acts_unseen.store(unseen, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(resp)
    }

    /// What this administrator has not looked at yet.
    pub fn notices(&self) -> Result<UnseenNotices, KovalError> {
        self.get("/notices", LIST)
    }

    /// This person has looked at just these. How many acts are left; `None`:
    /// the server wants the administrator's part to be open.
    ///
    /// Each notice with the number it counted when it was shown: one that has
    /// grown since stays.
    pub fn notices_seen(&self, acts: &[i64], notices: &[(i64, i64)]) -> Result<Option<u64>, KovalError> {
        let notices: Vec<serde_json::Value> = notices.iter().map(|(id, count)| serde_json::json!({ "id": id, "count": count })).collect();
        match self.of_act(self.send(self.client.post(self.url("/notices/seen")).json(&serde_json::json!({ "acts": acts, "notices": notices })))?)? {
            Ok(v) => Ok(v["unseen_acts"].as_u64().or(Some(0))),
            // A part that is open for reading only is not enough either.
            Err((v, _)) if v["reason"] == "part" || v["reason"] == "read_only" => Ok(None),
            Err((_, e)) => Err(e),
        }
    }

    pub fn notice_choices(&self) -> Result<NoticeChoices, KovalError> {
        self.get("/notices/choices", LIST)
    }

    /// One reason, for oneself.
    pub fn choose_notice(&self, reason: &str, way: &str) -> Result<ChosenNotice, KovalError> {
        match self.of_act(self.send(self.client.post(self.url("/notices/choices")).json(&serde_json::json!({ "reason": reason, "way": way })))?)? {
            Ok(_) => Ok(ChosenNotice::Done),
            Err((mut v, _)) if v["reason"] == "notice_lower" => read_as(v["ask"].take()).map(ChosenNotice::Ask),
            Err((_, e)) => Err(e),
        }
    }

    /// What root did on the server: what this person has not seen yet, or all.
    pub fn root_acts(&self, all: bool) -> Result<Vec<RootAct>, KovalError> {
        let mut v: serde_json::Value = self.get(if all { "/admin/root-acts?all=true" } else { "/admin/root-acts" }, LIST)?;
        read_as(v["acts"].take())
    }

    /// This person has seen just these. How many are left; `None`: the server
    /// wants the administrator's part to be open.
    pub fn root_acts_seen(&self, ids: &[i64]) -> Result<Option<u64>, KovalError> {
        match self.of_act(self.send(self.client.post(self.url("/admin/root-acts/seen")).json(&serde_json::json!({ "ids": ids })))?)? {
            Ok(v) => Ok(v["unseen"].as_u64().or(Some(0))),
            // A part that is open for reading only is not enough either.
            Err((v, _)) if v["reason"] == "part" || v["reason"] == "read_only" => Ok(None),
            Err((_, e)) => Err(e),
        }
    }

    /// Whether a change of this client is missing in the server's event log.
    pub fn log_not_written(&self) -> bool {
        self.unwritten.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// [`check`] for a request that changes something.
    fn changed(&self, resp: Response) -> Result<Response, KovalError> {
        let resp = check(resp)?;
        if crate::events::not_written(resp.headers()) {
            self.unwritten.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(resp)
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{}", self.server_url, path)
    }

    /// `/build/{id}/{what}`, or the same under `/admin`.
    fn job_path(&self, job_id: &str, what: &str) -> Result<String, KovalError> {
        check_job_id(job_id)?;
        Ok(format!("{}/build/{job_id}/{what}", self.jobs))
    }

    fn post<T: Serialize, R: DeserializeOwned>(&self, path: &str, body: &T) -> Result<R, KovalError> {
        parse(self.changed(self.send(self.client.post(self.url(path)).json(body))?)?, ONE)
    }

    pub(crate) fn get<R: DeserializeOwned>(&self, path: &str, limit: Limit) -> Result<R, KovalError> {
        parse(check(self.send(self.client.get(self.url(path)))?)?, limit)
    }

    pub(crate) fn delete(&self, path: &str) -> Result<(), KovalError> {
        self.changed(self.send(self.client.delete(self.url(path)))?).map(|_| ())
    }

    /// Principals of the identity provider (blocked ones too) and the live
    /// break-glass token (administrators only).
    pub fn list_tokens(&self) -> Result<Vec<TokenRecord>, KovalError> {
        self.get("/admin/tokens", LIST)
    }

    /// Unblocks a blocked principal (admin). Anything else is refused (400).
    pub fn restore_token(&self, id: i64) -> Result<(), KovalError> {
        self.changed(self.send(self.client.post(self.url(&format!("/admin/tokens/{id}/restore"))))?).map(|_| ())
    }

    pub fn delete_token(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/admin/tokens/{id}"))
    }

    /// The last 50 jobs: one's own, or everybody's ([`Self::of_everybody`]).
    pub fn list_jobs(&self) -> Result<Vec<JobSummary>, KovalError> {
        self.get(&format!("{}/jobs", self.jobs), LIST)
    }

    pub fn job_status(&self, job_id: &str) -> Result<JobStatusView, KovalError> {
        self.get(&self.job_path(job_id, "status")?, DOCUMENT)
    }

    /// [`Self::guard_alerts`] of everybody or one's own, whatever this client is set to.
    pub fn guard_alerts_of(&self, everybody: bool, closed: bool) -> Result<Vec<schema::guard::GuardAlert>, KovalError> {
        self.get(&format!("{}/guard/alerts?closed={closed}", if everybody { "/admin" } else { "" }), LIST)
    }

    /// [`Self::guard_allow`] for everybody or for one's own builds.
    pub fn guard_allow_of(&self, everybody: bool, asked: &schema::guard::GuardExceptionRequest) -> Result<schema::guard::GuardException, KovalError> {
        self.post(if everybody { "/admin/guard/exceptions" } else { "/guard/exceptions" }, asked)
    }

    /// `GET /guard/status`: the advisories on the server.
    pub fn guard_status(&self) -> Result<schema::guard::GuardStatus, KovalError> {
        self.get("/guard/status", ONE)
    }

    /// Alerts about programs that were built; `closed`: also those that are over.
    pub fn guard_alerts(&self, closed: bool) -> Result<Vec<schema::guard::GuardAlert>, KovalError> {
        self.get(&format!("{}/guard/alerts?closed={closed}", self.jobs), LIST)
    }

    pub fn guard_exceptions(&self) -> Result<Vec<schema::guard::GuardException>, KovalError> {
        self.get(&format!("{}/guard/exceptions", self.jobs), LIST)
    }

    /// For one's own builds; of everybody ([`Self::of_everybody`]) for all who
    /// build the program.
    pub fn guard_allow(&self, asked: &schema::guard::GuardExceptionRequest) -> Result<schema::guard::GuardException, KovalError> {
        self.post(&format!("{}/guard/exceptions", self.jobs), asked)
    }

    pub fn guard_disallow(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("{}/guard/exceptions/{id}", self.jobs))
    }

    /// [`Self::guard_exceptions`] of everybody or one's own, whatever this client is set to.
    pub fn guard_exceptions_of(&self, everybody: bool) -> Result<Vec<schema::guard::GuardException>, KovalError> {
        self.get(if everybody { "/admin/guard/exceptions" } else { "/guard/exceptions" }, LIST)
    }

    /// Ends one; with `everybody` also one of somebody else.
    pub fn guard_disallow_of(&self, everybody: bool, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("{}/guard/exceptions/{id}", if everybody { "/admin" } else { "" }))
    }

    /// `GET /build/{id}/guard`: the verdict of a build with the list of all its parts.
    pub fn guard_parts(&self, job_id: &str) -> Result<GuardParts, KovalError> {
        self.get(&self.job_path(job_id, "guard")?, DOCUMENT)
    }

    /// `GET /plugins`: what is in use, and which of its addresses this person may call.
    pub fn plugins(&self) -> Result<serde_json::Value, KovalError> {
        self.get("/plugins", LIST)
    }

    /// An address that [`Self::plugins`] named, with the job in its place;
    /// `everybody`: under `/admin`.
    pub fn call_plugin(&self, everybody: bool, method: &str, path: &str, question: &PluginQuestion) -> Result<serde_json::Value, KovalError> {
        // It is made of the server's words: it stays at the place of plugins.
        let plain = |c: char| c.is_ascii_alphanumeric() || "/-_.".contains(c);
        if !path.starts_with("/plugins/") || !path.chars().all(plain) || path.split('/').any(|p| p == "." || p == "..") {
            return Err(KovalError::new(ErrorCode::BadResponse, text!("the server names an address of a plugin that cannot be one")));
        }
        let url = self.url(&format!("{}{path}", if everybody { "/admin" } else { "" }));
        let request = if method == "POST" { self.client.post(url) } else { self.client.get(url) };
        parse(check(self.send(request.query(&question.pairs()))?)?, LIST)
    }

    /// `GET /admin/plugins`: plugins, publishers and the policy.
    pub fn admin_plugins(&self) -> Result<serde_json::Value, KovalError> {
        self.get("/admin/plugins", LIST)
    }

    /// `digest` has been looked at by the caller: it goes into the address.
    pub fn admin_plugin(&self, digest: &str) -> Result<serde_json::Value, KovalError> {
        self.get(&format!("/admin/plugins/{digest}"), LIST)
    }

    /// A file of the server's import folder. The server unpacks and reads it
    /// first, which takes minutes for a large one.
    pub fn import_plugin(&self, file: &str) -> Result<serde_json::Value, KovalError> {
        const PATIENCE: Duration = Duration::from_secs(45 * 60);
        let req = self.stream_client.post(self.url("/admin/plugins/import")).json(&serde_json::json!({ "file": file }));
        let resp = send_within(&self.stream_client, self.finished(req)?, PATIENCE, || KovalError::new(ErrorCode::Timeout, text!("the server did not answer within {minutes} minutes; the import may still go on there", minutes = PATIENCE.as_secs() / 60)))?;
        parse(self.changed(resp)?, ONE)
    }

    pub fn throw_away_plugin(&self, digest: &str) -> Result<(), KovalError> {
        self.delete(&format!("/admin/plugins/{digest}"))
    }

    pub fn disable_plugin(&self, digest: &str) -> Result<(), KovalError> {
        self.changed(self.send(self.client.post(self.url(&format!("/admin/plugins/{digest}/disable"))))?).map(|_| ())
    }

    /// `POST /build/{id}/cancel`.
    pub fn cancel_job(&self, job_id: &str) -> Result<CancelAnswer, KovalError> {
        parse(self.changed(self.send(self.client.post(self.url(&self.job_path(job_id, "cancel")?)))?)?, ONE)
    }

    /// `GET /build/{id}/log`: the stored log of a job (text).
    pub fn job_log(&self, job_id: &str) -> Result<String, KovalError> {
        let req = self.finished(self.stream_client.get(self.url(&self.job_path(job_id, "log")?)).timeout(Duration::from_secs(120)))?;
        let resp = self.stream_client.execute(req).map_err(net_err)?;
        let log = answer::whole(check(resp)?, LOG, net_err)?;
        Ok(String::from_utf8(log).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }

    /// `GET /build/{id}/log/stream`, resuming after the event
    /// with the id `last_event_id` (ids are opaque to the client).
    pub fn log_stream(&self, job_id: &str, last_event_id: Option<&str>) -> Result<LogStream, KovalError> {
        let mut req = self.stream_client.get(self.url(&self.job_path(job_id, "log/stream")?)).header("accept", "text/event-stream");
        if let Some(id) = last_event_id {
            req = req.header("last-event-id", id);
        }
        let rx = read_on_a_thread(check(send_within(&self.stream_client, self.finished(req)?, STREAM_ANSWER, || {
            KovalError::new(ErrorCode::Timeout, text!("log stream: the server did not answer within {seconds} s", seconds = STREAM_ANSWER.as_secs()))
        })?)?);
        Ok(LogStream { rx, buf: Vec::new(), closed: false })
    }

    /// `GET /build/{id}/binary`: the result of a finished job. There is no
    /// limit on the whole transfer; the answer must start within 120 s.
    /// `accept_blocked`: also when a plugin of the build is blocked now.
    pub fn artifact(&self, job_id: &str, accept_blocked: bool) -> Result<ArtifactStream, KovalError> {
        let word = if accept_blocked { "?accept_blocked=true" } else { "" };
        let req = self.stream_client.get(self.url(&format!("{}{word}", self.job_path(job_id, "binary")?)));
        let resp = send_within(&self.stream_client, self.finished(req)?, Duration::from_secs(120), || {
            KovalError::new(ErrorCode::Network, text!("download: the server did not answer within 120 s"))
        })?;
        let resp = check(resp)?;
        let sha256 = resp.headers().get("x-sha256").and_then(|v| v.to_str().ok()).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let length = resp.content_length();
        Ok(ArtifactStream { sha256, length, rx: read_on_a_thread(resp) })
    }

    /// `GET /build/{id}/provenance`: the signed provenance bundle of a job.
    pub fn provenance_bundle(&self, job_id: &str) -> Result<koval_provenance::bundle::Bundle, KovalError> {
        self.get(&self.job_path(job_id, "provenance")?, DOCUMENT)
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
        self.get("/install-codes", LIST)
    }

    pub fn factors(&self) -> Result<FactorsView, KovalError> {
        self.get("/factors", LIST)
    }

    /// `POST /parts`: opens the administrator's part for a fresh key.
    pub fn open_part(&self, public_key: &[u8], level: &str, proof: &str) -> Result<Opened, KovalError> {
        use base64::Engine as _;
        let key = base64::engine::general_purpose::STANDARD.encode(public_key);
        let resp = redirect::refuse(self.send(self.client.post(self.url("/parts")).json(&serde_json::json!({ "key": key, "level": level, "proof": proof })))?, Setting::Server)?;
        if resp.status().is_success() {
            return parse(resp, ONE).map(Opened::Yes);
        }
        let status = resp.status().as_u16();
        let said = answer::refusal(resp);
        let answer: serde_json::Value = serde_json::from_str(&said).unwrap_or_default();
        match answer["reason"].as_str() {
            Some("wait") => Ok(Opened::Wait(answer["wait"].as_u64().unwrap_or(15))),
            Some("clock") => Ok(Opened::Clock(answer["ahead"].as_i64().unwrap_or(0))),
            Some("proof") => Ok(Opened::NotKnown),
            reason => Err(crowded(reason, KovalError::from_http(status, &said, None))),
        }
    }

    /// An answer about an act. A refusal is shown in the person's language
    /// where the server says it in both.
    pub(crate) fn of_act(&self, resp: Response) -> Result<Result<serde_json::Value, (serde_json::Value, KovalError)>, KovalError> {
        let resp = redirect::refuse(resp, Setting::Server)?;
        if resp.status().is_success() {
            return parse(self.changed(resp)?, DOCUMENT).map(Ok);
        }
        let (status, retry) = (resp.status().as_u16(), resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.parse().ok()));
        let said = answer::refusal(resp);
        let v: serde_json::Value = serde_json::from_str(&said).unwrap_or_default();
        let mut e = KovalError::from_http(status, &said, retry);
        if let Some(t) = v["text"][crate::lang::current().code()].as_str().filter(|_| v["reason"] != "changed") {
            e = e.shown_as(crate::lang::Text::verbatim(crate::text::plain(t)));
        }
        Ok(Err((v, e)))
    }

    /// Asks for a dangerous act (`docs/frontends.md`). The answer says that
    /// nothing has happened yet.
    pub fn ask_act(&self, act: &str, object: &str, values: &serde_json::Value) -> Result<AskedAct, KovalError> {
        let body = serde_json::json!({ "act": act, "object": object, "values": values });
        let v = self.of_act(self.send(self.client.post(self.url("/acts")).json(&body))?)?.map_err(|e| e.1)?;
        read_as(v)
    }

    /// The word for how an act stands, for the program that asked.
    pub fn act_status(&self, number: &str) -> Result<String, KovalError> {
        let v: serde_json::Value = self.get(&format!("/acts/{number}"), ONE)?;
        Ok(v["status"].as_str().unwrap_or_default().to_string())
    }

    /// What waits for this person; `None` without an open part.
    pub fn waiting_acts(&self) -> Result<Option<Vec<WaitingAct>>, KovalError> {
        match self.of_act(self.send(self.client.get(self.url("/acts")))?)? {
            Ok(mut v) => read_as(v["acts"].take()).map(Some),
            Err((v, _)) if v["reason"] == "place" => Ok(None),
            Err((_, e)) => Err(e),
        }
    }

    pub fn show_act(&self, number: &str) -> Result<ShownAct, KovalError> {
        let resp = self.send(self.client.post(self.url(&format!("/acts/{number}/show"))).json(&serde_json::json!({})))?;
        read_as(self.of_act(resp)?.map_err(|e| e.1)?)
    }

    /// `proof`: made over just the texts in `shown`.
    pub fn approve_act(&self, number: &str, shown: &ShownAct, word: &str, proof: &str) -> Result<ApprovedAct, KovalError> {
        let body = serde_json::json!({ "snapshot": shown.snapshot, "word": word, "proof": { "computer": proof } });
        // It forces lines to disk and may move many files.
        let resp = self.send(self.client.post(self.url(&format!("/acts/{number}/approve"))).timeout(Duration::from_secs(120)).json(&body))?;
        match self.of_act(resp)? {
            Ok(_) => Ok(ApprovedAct::Done),
            Err((v, _)) if v["reason"] == "changed" => read_as(v).map(|s| ApprovedAct::Changed(Box::new(s))),
            Err((_, e)) => Err(e),
        }
    }

    /// "Refuse", or with `disown` "I did not ask for this".
    pub fn end_act(&self, number: &str, disown: bool) -> Result<(), KovalError> {
        let what = if disown { "disown" } else { "refuse" };
        let resp = self.send(self.client.post(self.url(&format!("/acts/{number}/{what}"))).json(&serde_json::json!({})))?;
        self.of_act(resp)?.map(drop).map_err(|e| e.1)
    }

    /// `DELETE /factors/{id}`: needs the open part.
    /// What was typed goes only into the request.
    fn of_phone(&self, path: &str, body: serde_json::Value) -> Result<Result<serde_json::Value, String>, KovalError> {
        match self.of_act(self.send(self.client.post(self.url(path)).json(&body))?)? {
            Ok(v) => Ok(Ok(v)),
            Err((v, e)) => match v["reason"].as_str() {
                Some(reason @ ("wrong_proof" | "phone_off")) => Ok(Err(reason.to_string())),
                Some("code") => Err(e.shown_as(text!("this code is not valid for you. A code works once, for 10 minutes, and only for the person it was made for"))),
                Some("not_found") => Err(e.shown_as(text!("the time for the first digits is over: ask for a new one-time code"))),
                Some("unavailable") => Err(e.shown_as(text!("this server takes no phone codes now"))),
                reason => Err(crowded(reason, e)),
            },
        }
    }

    /// `POST /factors/phone`: a new secret, for a one-time code.
    pub fn begin_phone(&self, code: &str) -> Result<PhoneSetup, KovalError> {
        match self.of_phone("/factors/phone", serde_json::json!({ "code": code }))? {
            Ok(v) => read_as(v),
            Err(reason) => Err(KovalError::new(ErrorCode::BadResponse, reason)),
        }
    }

    /// The first digits of the phone. `None`: they are not right.
    pub fn confirm_phone(&self, setup: &str, digits: &str) -> Result<Option<i64>, KovalError> {
        Ok(self.of_phone("/factors/phone/confirm", serde_json::json!({ "setup": setup, "phone": digits }))?.ok().and_then(|v| v["id"].as_i64()))
    }

    /// For the panel, signed with its own key: opens the administrator's part
    /// for the key of one session ([`crate::panel_key::Session`]).
    pub fn open_part_by_phone(&self, public_key: &[u8], digits: &str) -> Result<PhoneOpened, KovalError> {
        use base64::Engine as _;
        let key = base64::engine::general_purpose::STANDARD.encode(public_key);
        match self.of_phone("/parts", serde_json::json!({ "key": key, "level": "full", "phone": digits }))? {
            Ok(v) => read_as(v).map(PhoneOpened::Yes),
            Err(reason) if reason == "phone_off" => Ok(PhoneOpened::Off),
            Err(_) => Ok(PhoneOpened::Wrong),
        }
    }

    pub fn remove_factor(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/factors/{id}"))
    }

    /// `DELETE /parts`: closes the one this client signs with.
    pub fn close_part(&self) -> Result<(), KovalError> {
        self.delete("/parts")
    }

    /// `POST /factors/computers`: what was typed goes only into the request.
    pub fn add_computer(&self, code: &str, name: &str, public_key: &[u8], proof: &str) -> Result<Added, KovalError> {
        use base64::Engine as _;
        let key = base64::engine::general_purpose::STANDARD.encode(public_key);
        let body = serde_json::json!({ "code": code, "name": name, "key": key, "proof": proof });
        let resp = redirect::refuse(self.client.post(self.url("/factors/computers")).json(&body).send().map_err(net_err)?, Setting::Server)?;
        if resp.status().is_success() {
            return Ok(Added::Yes);
        }
        let status = resp.status().as_u16();
        // Cut off or too long it is no JSON, and then nobody's word below.
        let said = answer::refusal(resp);
        let answer: serde_json::Value = serde_json::from_str(&said).unwrap_or_default();
        match answer["reason"].as_str() {
            Some("code") => Ok(Added::WrongCode),
            Some("wait") => Ok(Added::Wait(answer["wait"].as_u64().unwrap_or(15))),
            Some("clock") => Ok(Added::Clock(answer["ahead"].as_i64().unwrap_or(0))),
            reason => {
                let no = crowded(reason, KovalError::from_http(status, &said, None).without_secret(code));
                // Something on the way may answer in the server's place and know
                // nothing; and after a 500 the server itself does not know.
                let its_own = reason.is_some() || answer["code"].as_str().is_some_and(|c| c.starts_with("KV-"));
                if its_own && ((400..500).contains(&status) || status == 503) { Ok(Added::No(no)) } else { Err(no) }
            }
        }
    }

    /// Ends a code or pass of one's own; the build it made stops.
    pub fn withdraw_install_code(&self, id: i64) -> Result<(), KovalError> {
        self.delete(&format!("/install-codes/{id}"))
    }

    pub fn list_webhooks(&self) -> Result<Vec<WebhookRecord>, KovalError> {
        self.get("/webhooks", LIST)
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
        parse(check(resp)?, DOCUMENT)
    }

    pub fn upload_pgo_profiles(&self, instrument_job_id: &str, files: Vec<(String, Vec<u8>)>) -> Result<PgoUploadResponse, KovalError> {
        check_job_id(instrument_job_id)?;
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
        parse(self.changed(resp)?, ONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::StaticToken;

    /// Both languages when the server has them, the English and a word about it
    /// when it has not: a server or a build from before.
    #[test]
    fn a_reason_is_said_in_the_language_of_the_reader() {
        let view = |more: serde_json::Value| -> JobStatusView {
            let mut v = serde_json::json!({"status": "failed", "queued_at": "t", "started_at": null, "finished_at": null, "position": null, "error_msg": "KV-B0002: it does not fit\nKoval suggests to build again"});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(v).unwrap()
        };
        let both = view(serde_json::json!({"error_text": {"en": "KV-B0002: it does not fit", "pl": "KV-B0002: nie pasuje"}}));
        let said = |v: &JobStatusView, own| { let t = v.reason(own).unwrap(); (t.english(), t.show(polish())) };
        assert_eq!(said(&both, true), ("KV-B0002: it does not fit".into(), "KV-B0002: nie pasuje".into()));
        assert_eq!(said(&both, false).1, "KV-B0002: nie pasuje\nKoval suggests to build again");
        // A Polish that belongs to another text is not shown.
        let (old, other) = (view(serde_json::json!({})), view(serde_json::json!({"error_text": {"en": "x", "pl": "nie to"}})));
        for v in [old, other] {
            let (en, pl) = said(&v, true);
            assert_eq!(en, "KV-B0002: it does not fit");
            assert!(pl.ends_with(&en) && pl.contains("tylko po angielsku") && pl.contains("docelowy procesor"), "{pl}");
        }
        assert!(view(serde_json::json!({"error_msg": null})).reason(true).is_none());
        let doc = serde_json::json!({"texts": [{"en": "scan clean", "pl": "czysto"}]});
        assert_eq!((super::said(&doc, "scan clean").show(polish()), super::said(&doc, "scan clean").english()), ("czysto".into(), "scan clean".into()));
        assert_eq!(super::said(&serde_json::json!({}), "scan clean").show(polish()), "scan clean");
    }

    #[test]
    fn too_many_tries_are_said_in_the_persons_language() {
        let e = || KovalError::from_http(429, r#"{"schema":1,"code":"KV-R0001","reason":"crowded","message":"Too many"}"#, None);
        let pl = crate::lang::Lang::find("pl").unwrap();
        assert!(crowded(Some("crowded"), e()).message_text().show(pl).contains("wyloguj się wszędzie"));
        assert_eq!(crowded(Some("wait"), e()).message_text().show(pl), e().message_text().show(pl));
    }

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
    fn a_job_id_does_not_lead_to_another_address() {
        let own = ApiClient::new(Some("http://x/".into()), &StaticToken(Some("t".into()))).unwrap();
        assert_eq!(own.job_path("a-1", "log").unwrap(), "/build/a-1/log");
        for bad in ["", "..", "../admin/build/a-1", "a/b", "a%2fb", "a?b", "a#b", "a b", "ą", &"a".repeat(65)] {
            assert_eq!(own.job_path(bad, "status").unwrap_err().code, ErrorCode::UsageGeneric, "{bad}");
        }
        assert_eq!(own.of_everybody(true).job_path("a-1", "log/stream").unwrap(), "/admin/build/a-1/log/stream");
    }

    /// A server that answers one request with `before`, blanks up to `size`
    /// bytes and `after`. The second value: how many bytes it could send.
    fn answers(status: &str, before: &'static str, size: usize, after: &'static str, with_length: bool) -> (String, std::thread::JoinHandle<usize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let length = if with_length { format!("content-length: {size}\r\n") } else { String::new() };
        let head = format!("HTTP/1.1 {status}\r\nconnection: close\r\n{length}\r\n");
        let sender = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            // Nobody reads and nobody hangs up: that is a failure, not a wait.
            c.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            let gone = |e: &std::io::Error| assert!(!matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), "the client kept the connection");
            let mut asked = Vec::new();
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                let mut part = [0u8; 4096];
                match c.read(&mut part).unwrap() {
                    0 => return 0,
                    n => asked.extend_from_slice(&part[..n]),
                }
            }
            let blanks = vec![b' '; 64 * 1024];
            let mut sent = 0;
            if let Err(e) = c.write_all(head.as_bytes()).and_then(|()| c.write_all(before.as_bytes())) {
                gone(&e);
                return sent;
            }
            sent += before.len();
            while sent < size - after.len() {
                let n = blanks.len().min(size - after.len() - sent);
                if let Err(e) = c.write_all(&blanks[..n]) {
                    gone(&e);
                    return sent;
                }
                sent += n;
            }
            c.write_all(after.as_bytes()).map_or(sent, |()| size)
        });
        (url, sender)
    }

    const MIB: usize = 1 << 20;

    #[test]
    fn an_answer_larger_than_any_real_one_is_not_read_to_its_end() {
        type Call = fn(&ApiClient) -> Result<(), KovalError>;
        let calls: [(&str, usize, Call); 5] = [
            ("one thing", 1, |c| c.cancel_job("j1").map(drop)),
            ("a list", 32, |c| c.list_webhooks().map(drop)),
            ("a page of events", 32, |c| c.events(&Default::default(), None).map(drop)),
            ("a document", 64, |c| c.job_status("j1").map(drop)),
            ("a log", 16, |c| c.job_log("j1").map(drop)),
        ];
        for (what, limit, call) in calls {
            for with_length in [true, false] {
                let size = (limit + 24) * MIB;
                let (url, sender) = answers("200 OK", "", size, "", with_length);
                let e = call(&ApiClient::new(Some(url), &StaticToken(Some("t".into()))).unwrap()).unwrap_err();
                assert_eq!(e.code, ErrorCode::BadResponse, "{what}: {e}");
                assert!(e.message.contains(&format!("larger than {limit} MiB")), "{what}: {e}");
                assert!(sender.join().unwrap() < size, "{what}");
            }
        }
        let (url, sender) = answers("200 OK", "", 24 * MIB, "", false);
        let e = crate::verify::fetch_key_list(&url).unwrap_err();
        assert!(e.code == ErrorCode::BadResponse && e.message.contains("larger than 1 MiB"), "{e}");
        assert!(sender.join().unwrap() < 24 * MIB);
    }

    #[test]
    fn a_refusal_is_told_from_the_start_of_its_text() {
        for of_keys in [false, true] {
            let (url, sender) = answers("503 Service Unavailable", "the disk is full", 24 * MIB, "", false);
            let e = match of_keys {
                true => crate::verify::fetch_key_list(&url).unwrap_err(),
                false => ApiClient::new(Some(url), &StaticToken(Some("t".into()))).unwrap().list_webhooks().unwrap_err(),
            };
            assert!(e.http_status == Some(503) && e.message.contains("the disk is full"), "{e}");
            assert!(sender.join().unwrap() < 24 * MIB, "read to the end");
        }
    }

    #[test]
    fn a_large_answer_within_its_limit_is_read() {
        let client = |url| ApiClient::new(Some(url), &StaticToken(Some("t".into()))).unwrap();
        let (url, _) = answers("200 OK", "[", 24 * MIB, "]", true);
        assert_eq!(client(url).list_webhooks().unwrap(), []);
        let (url, _) = answers("200 OK", "start", 9 * MIB, "end", false);
        let log = client(url).job_log("j1").unwrap();
        assert!(log.len() == 9 * MIB && log.starts_with("start") && log.ends_with("end"));
    }

    /// The calls whose answer may take as long as it takes: their refusal may not.
    #[test]
    fn a_refusal_that_never_ends_holds_nobody() {
        use std::io::{Read, Write};
        type Call = fn(&ApiClient) -> Result<(), KovalError>;
        let calls: [Call; 2] = [|c| c.artifact("j1", false).map(drop), |c| c.log_stream("j1", None).map(drop)];
        for call in calls {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (over, wait) = std::sync::mpsc::channel::<()>();
            std::thread::spawn(move || {
                let (mut c, _) = listener.accept().unwrap();
                let _ = c.read(&mut [0u8; 4096]);
                c.write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 100\r\n\r\nthe disk is full").unwrap();
                let _ = wait.recv();
            });
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || tx.send(call(&ApiClient::new(Some(url), &StaticToken(Some("t".into()))).unwrap())));
            let e = rx.recv_timeout(Duration::from_secs(8)).expect("the client waits for the end").unwrap_err();
            assert!(e.http_status == Some(503) && e.message.contains("the disk is full"), "{e}");
            drop(over);
        }
    }

    #[test]
    fn a_body_that_breaks_off_is_a_fault_of_the_network() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let _ = c.read(&mut [0u8; 4096]);
            c.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n[").unwrap();
        });
        let e = ApiClient::new(Some(url), &StaticToken(Some("t".into()))).unwrap().list_webhooks().unwrap_err();
        assert_eq!(e.code, ErrorCode::Network, "{e}");
    }

    #[test]
    fn new_requires_server_and_token() {
        // What stands before an @ is no host.
        for url in ["https://localhost:x@k.example", "https://k.example@other.example", "http://127.0.0.1@other.example"] {
            let e = ApiClient::new(Some(url.into()), &StaticToken(Some("t".into()))).err().unwrap();
            assert_eq!(e.code, ErrorCode::UsageGeneric, "{url}");
        }
        let e = ApiClient::new(None, &StaticToken(Some("t".into()))).err().unwrap();
        assert_eq!(e.code, ErrorCode::ServerNotConfigured);
        let e = ApiClient::new(Some("http://x".into()), &StaticToken(None)).err().unwrap();
        assert_eq!(e.code, ErrorCode::NoToken);
    }
}
