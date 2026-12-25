//! Dangerous acts over HTTP (`crate::acts`, `docs/frontends.md`): any program
//! asks and reads the status of its own wishes; the text and the approval are
//! only for the panel and `koval`, proven with their key.
//!
//! The rows are here until they stand in the table: they need the engine as an
//! `Extension`, and a [`Standing`] that the gate puts into the request.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Path, State};
use axum::handler::Handler;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{on, MethodFilter, MethodRouter};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

use super::table::{Access, Again, Foreign, Route};
use crate::acts::act::{DangerousAct, Line};
use crate::acts::factor::{NoProof, Proof, Standing};
use crate::acts::{Engine, No, Sent, Shown, Status, Who, MAX_VALUES, POLL_MS};
use crate::rights::Caller;
use crate::rolemap::Scope;
use crate::routes::AppState;

const GET: MethodFilter = MethodFilter::GET;
const POST: MethodFilter = MethodFilter::POST;

const fn row(method: MethodFilter, path: &'static str, foreign: Foreign, poll: bool, handler: fn(MethodFilter) -> MethodRouter<AppState>) -> Route {
    // The dangerous action itself is looked at by the handlers: only the body,
    // or the wish, names it.
    let access = Access::Needs(&[("self.read", Scope::Own)]);
    Route { method, path, access, foreign, again: Again::Nothing, contents: false, pass: false, people_only: true, poll, handler }
}

pub static ROWS: &[Route] = &[
    row(POST, "/acts", Foreign::NoObject, false, |m| on(m, ask_handler.layer(DefaultBodyLimit::max(MAX_VALUES + 4096)))),
    row(GET, "/acts", Foreign::NoObject, false, |m| on(m, list_handler)),
    row(GET, "/acts/:number", Foreign::NotFound, true, |m| on(m, status_handler)),
    row(POST, "/acts/:number/show", Foreign::NotFound, false, |m| small(on(m, show_handler))),
    row(POST, "/acts/:number/approve", Foreign::NotFound, false, |m| small(on(m, approve_handler))),
    row(POST, "/acts/:number/refuse", Foreign::NotFound, false, |m| small(on(m, refuse_handler))),
    row(POST, "/acts/:number/disown", Foreign::NotFound, false, |m| small(on(m, disown_handler))),
];

/// A proof, a word and a plugin's secrets.
fn small(m: MethodRouter<AppState>) -> MethodRouter<AppState> {
    m.layer(DefaultBodyLimit::max(64 * 1024))
}

/// The panel's address as root set it. Without it answers have no link.
#[derive(Clone, Default)]
pub struct Panel(pub Option<String>);

fn private(status: StatusCode, body: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn both(line: &Line) -> Value {
    json!({"en": line.en, "pl": line.pl})
}

fn refusal(status: StatusCode, code: &str, reason: &str, message: &str, wait_s: Option<u32>) -> Response {
    let mut r = private(status, json!({"schema": 1, "code": code, "reason": reason, "message": message}));
    if let Some(s) = wait_s {
        r.headers_mut().insert(header::RETRY_AFTER, s.into());
    }
    r
}

fn shown(s: &Shown) -> Value {
    json!({"number": s.number, "snapshot": s.digest, "word": s.word, "text": both(&s.text), "until": time(s.until)})
}

/// Whole seconds, so that every answer has the same length.
fn time(s: i64) -> String {
    crate::clock::Timestamp::from_second(s).map(crate::clock::stored).unwrap_or_default()
}

fn no(why: No) -> Response {
    let say = |status: StatusCode, reason: &str, message: &str| refusal(status, crate::apierr::code_for(status), reason, message, None);
    let wait = |reason: &str, message: &str, s: u32| refusal(StatusCode::TOO_MANY_REQUESTS, "KV-R0001", reason, message, Some(s));
    match why {
        No::NotFound => say(StatusCode::NOT_FOUND, "not_found", "Not yours, or over."),
        No::TooFast => wait("too_fast", "Ask for the status of one act every 2 seconds at most.", (POLL_MS / 1000) as u32),
        No::UnknownAct => say(StatusCode::UNPROCESSABLE_ENTITY, "unknown_act", "This server has no dangerous act of this name."),
        No::Form(why) => private(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"schema": 1, "code": "KV-U0004", "reason": "form", "message": why.english(), "text": both(&why.into())}),
        ),
        No::Stopped => say(StatusCode::FORBIDDEN, "stopped", "The person said that they did not ask for the acts of this program. It cannot ask again for a day."),
        No::TooManyWaiting => wait("too_many_waiting", "Three acts of this program already wait for this person.", 60),
        No::TooManyToday => wait("too_many_today", "This program asked for twenty acts of this person within a day.", 3600),
        No::Place => say(StatusCode::FORBIDDEN, "place", "Only the panel and koval, proven with their key, can do this."),
        No::Right(action) => say(StatusCode::FORBIDDEN, "right", &format!("Your roles, through this program, do not have {action}.")),
        No::Proof(NoProof::NoFactor) => say(StatusCode::FORBIDDEN, "no_factor", "This needs your own factor: the key of a computer or a phone code."),
        No::Proof(NoProof::Wrong) => say(StatusCode::FORBIDDEN, "wrong_proof", "The proof is wrong or was used before."),
        No::Proof(NoProof::NeedsComputer) => say(StatusCode::FORBIDDEN, "needs_computer", "This act takes only the key of a computer."),
        No::Proof(NoProof::Wait(s)) => wait("wait", "Not now; try again with a new proof.", s),
        No::Over(status) => private(StatusCode::CONFLICT, json!({"schema": 1, "code": "KV-U0004", "reason": "over", "status": status.word(), "message": "This act does not wait any more."})),
        No::Changed(now) => {
            let mut body = shown(&now);
            body["schema"] = 1.into();
            body["code"] = "KV-U0004".into();
            body["reason"] = "changed".into();
            body["message"] = "Nothing was done. This is the text now; read it and confirm it with a new proof.".into();
            private(StatusCode::CONFLICT, body)
        }
        No::Word => say(StatusCode::UNPROCESSABLE_ENTITY, "word", "The word does not fit. Nothing was done; the next try needs a new proof."),
        No::Impossible(why) => private(
            StatusCode::CONFLICT,
            json!({"schema": 1, "code": "KV-U0004", "reason": "impossible", "message": why.english(), "text": both(&why.into())}),
        ),
        No::Log => super::table::log_down(),
        No::Undone => refusal(StatusCode::INTERNAL_SERVER_ERROR, "KV-I0001", "failed", "Approved, but it failed. Nothing was changed; ask for the act anew.", None),
        No::Failed(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

fn who<'a>(caller: &'a Caller, standing: &Option<Extension<Standing>>) -> Who<'a> {
    Who { id: caller.id, client: &caller.client, standing: standing.as_ref().map(|s| s.0).unwrap_or_default() }
}

/// Whether this request may do the act: its roles, through this program.
fn may(caller: &Caller) -> impl Fn(&dyn DangerousAct) -> bool + '_ {
    |act| caller.rights.allows(act.action(), act.scope())
}

fn lock(state: &AppState) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    state.conn.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    act: String,
    object: String,
    #[serde(default = "nothing")]
    values: Value,
}

fn nothing() -> Value {
    json!({})
}

/// `POST /acts`: 202, and nothing has happened.
pub async fn ask_handler(
    State(state): State<AppState>,
    Extension(engine): Extension<Arc<Engine>>,
    Extension(caller): Extension<Caller>,
    standing: Option<Extension<Standing>>,
    panel: Option<Extension<Panel>>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let ask: Ask = match super::parse_json(&body) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let Some(act) = engine.find(&ask.act) else { return no(No::UnknownAct) };
    let log = &state.auth.signin.log;
    if !caller.rights.may_ask(act.action(), act.scope()) {
        log.access(caller.id, act.action(), koval_log::event::Scope::All, false, None);
        return caller.rights.refused(act.action(), act.scope());
    }
    let from = super::passes::address(&headers, peer.as_ref()).to_string();
    let conn = lock(&state);
    if let Err(r) = super::still_active(&conn, caller.id) {
        return r;
    }
    match engine.ask(&conn, &who(&caller, &standing), act.action(), &ask.object, &ask.values, &from, log) {
        Err(why) => no(why),
        Ok(a) => {
            let link = panel.and_then(|p| p.0 .0).map(|p| format!("{}/?act={}", p.trim_end_matches('/'), a.number));
            private(
                StatusCode::ACCEPTED,
                json!({
                    "schema": 1, "act": act.action(), "number": a.number, "status": Status::Waiting.word(), "message": message(Status::Waiting),
                    "text": both(&a.sentence.into()), "link": link, "koval": format!("koval approve {}", a.number),
                    "until": time(a.until), "interval": POLL_MS / 1000,
                }),
            )
        }
    }
}

fn message(status: Status) -> &'static str {
    match status {
        Status::Waiting => "Nothing has happened yet. A person must approve this in KOVAL.",
        Status::Approved => "The person approved it and it was done.",
        Status::Refused => "The person refused it. Nothing has happened.",
        Status::Expired => "Its time is over. Nothing has happened.",
        Status::Failed => "It failed. Nothing was changed.",
    }
}

/// `GET /acts/:number`, for the program that asked.
pub async fn status_handler(
    State(state): State<AppState>,
    Extension(engine): Extension<Arc<Engine>>,
    Extension(caller): Extension<Caller>,
    standing: Option<Extension<Standing>>,
    Path(number): Path<String>,
) -> Response {
    let answer = engine.status(&lock(&state), &who(&caller, &standing), &number);
    match answer {
        Ok((act, status)) => private(StatusCode::OK, json!({"schema": 1, "act": act, "number": number, "status": status.word(), "message": message(status)})),
        Err(why) => no(why),
    }
}

/// `GET /acts`: what waits for this person.
pub async fn list_handler(State(state): State<AppState>, Extension(engine): Extension<Arc<Engine>>, Extension(caller): Extension<Caller>, standing: Option<Extension<Standing>>) -> Response {
    let answer = engine.list(&lock(&state), &who(&caller, &standing));
    match answer {
        Err(why) => no(why),
        Ok(all) => {
            let acts: Vec<Value> = all
                .iter()
                .map(|w| json!({"number": w.number, "act": w.act, "client": w.client, "proven": w.proven, "address": w.address, "asked_at": time(w.asked_at)}))
                .collect();
            private(StatusCode::OK, json!({"schema": 1, "acts": acts}))
        }
    }
}

/// One of the two. No `Debug`: it holds a secret.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum SentProof {
    Phone(String),
    Computer(String),
}

impl From<SentProof> for Proof {
    fn from(p: SentProof) -> Proof {
        match p {
            SentProof::Phone(code) => Proof::Phone(Zeroizing::new(code)),
            SentProof::Computer(text) => Proof::Computer(text),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    proof: Option<SentProof>,
}

/// The sentence of a JSON error can repeat a part of the body, so it is not
/// used where the body holds proofs and secrets.
#[allow(clippy::result_large_err)]
fn read<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|_| refusal(StatusCode::UNPROCESSABLE_ENTITY, "KV-U0004", "body", "The JSON body has not the right form.", None))
}

/// `POST /acts/:number/show`: the text, with the administrator's part open or
/// with a proof that opens this text and nothing else.
pub async fn show_handler(
    State(state): State<AppState>,
    Extension(engine): Extension<Arc<Engine>>,
    Extension(caller): Extension<Caller>,
    standing: Option<Extension<Standing>>,
    Path(number): Path<String>,
    body: Bytes,
) -> Response {
    let open: Open = match read(&body) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let answer = engine.show(&lock(&state), &who(&caller, &standing), &number, open.proof.map(Proof::from).as_ref(), &may(&caller));
    match answer {
        Err(why) => no(why),
        Ok(s) => {
            let mut body = shown(&s);
            body["schema"] = 1.into();
            private(StatusCode::OK, body)
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Yes {
    snapshot: String,
    word: String,
    proof: SentProof,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

/// `POST /acts/:number/approve`: does the act, once.
pub async fn approve_handler(
    State(state): State<AppState>,
    Extension(engine): Extension<Arc<Engine>>,
    Extension(caller): Extension<Caller>,
    standing: Option<Extension<Standing>>,
    Path(number): Path<String>,
    body: Bytes,
) -> Response {
    let yes: Yes = match read(&body) {
        Ok(y) => y,
        Err(r) => return r,
    };
    let sent = Sent { digest: yes.snapshot, word: yes.word, proof: yes.proof.into(), secrets: yes.secrets.into_iter().map(|(k, v)| (k, Zeroizing::new(v))).collect() };
    let n = number.clone();
    // Its last step may move many files.
    let done = tokio::task::spawn_blocking(move || engine.approve(&state.conn, &who(&caller, &standing), &n, &sent, &state.auth.signin.log, &may(&caller))).await;
    match done {
        Ok(Ok(())) => private(StatusCode::OK, json!({"schema": 1, "number": number, "status": Status::Approved.word()})),
        Ok(Err(why)) => no(why),
        Err(e) => no(No::Failed(e.to_string())),
    }
}

/// `POST /acts/:number/refuse`: this one wish ends.
pub async fn refuse_handler(
    state: State<AppState>,
    engine: Extension<Arc<Engine>>,
    caller: Extension<Caller>,
    standing: Option<Extension<Standing>>,
    number: Path<String>,
    body: Bytes,
) -> Response {
    end(state.0, engine.0, caller.0, standing, number.0, body, false)
}

/// `POST /acts/:number/disown`: "I did not ask for this".
pub async fn disown_handler(
    state: State<AppState>,
    engine: Extension<Arc<Engine>>,
    caller: Extension<Caller>,
    standing: Option<Extension<Standing>>,
    number: Path<String>,
    body: Bytes,
) -> Response {
    end(state.0, engine.0, caller.0, standing, number.0, body, true)
}

fn end(state: AppState, engine: Arc<Engine>, caller: Caller, standing: Option<Extension<Standing>>, number: String, body: Bytes, disown: bool) -> Response {
    let open: Open = match read(&body) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let proof = open.proof.map(Proof::from);
    let answer = engine.refuse(&lock(&state), &who(&caller, &standing), &number, proof.as_ref(), disown, &state.auth.signin.log);
    match answer {
        Ok(ended) => private(StatusCode::OK, json!({"schema": 1, "number": number, "status": Status::Refused.word(), "ended": ended})),
        Err(why) => no(why),
    }
}
