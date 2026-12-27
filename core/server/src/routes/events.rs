//! Reading the event log (`docs/log.md`): one's own lines, those of one build,
//! and everybody's under `/admin`. Every line passes the rule of its address
//! again on every page; a cursor says only where to go on.
//!
//! The database is not locked while files are read, the log's lock is not
//! taken at all, and one page reads for a second at most.

use crate::rights::Caller;
use crate::rolemap::{Bundle, Scope};
use crate::routes::log::{authorize_job, is_job_id};
use crate::routes::AppState;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine as _;
use koval_log::event::{Ident, Uid, NAMES};
use koval_log::pages::{self, At, Limits, Page, Place};
use koval_log::read::{shown, Filter};
use koval_log::record::Record;
use koval_log::Class;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Lines of a page when nothing is said, and at most.
const LINES: usize = 100;
const MOST_LINES: usize = 500;
/// Of the lines of one answer; a client reads it whole.
const ANSWER: usize = 1 << 20;
/// Of the files, for one page.
const READ: u64 = 256 << 20;
const TIME: Duration = Duration::from_secs(1);
/// Pages read at once in each [`Room`].
const AT_ONCE: usize = 2;
/// How long a page waits for its turn; less than a client waits for an answer.
const TURN: Duration = Duration::from_secs(4);

const DAMAGED_CURSOR: &str = "this cursor is not from this query, or the server was restarted since: ask again without it";

/// What reading needs beside the files.
pub struct Reads {
    /// Seals the cursors. New at each start.
    key: LessSafeKey,
    /// Who reads or waits now.
    busy: Arc<Mutex<HashSet<Who>>>,
    rooms: [Arc<tokio::sync::Semaphore>; 3],
}

/// Nobody in one of them takes the place of somebody in another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Room {
    /// People with their own things.
    People,
    /// Everybody's lines, for those who read and administer nothing.
    Auditors,
    Administrators,
}

/// One page at a time for a person in one room, through one program: another
/// program with a sign-in of theirs does not stand in their way.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Who {
    room: Room,
    person: i64,
    client: String,
    proven: bool,
}

impl Default for Reads {
    fn default() -> Self {
        let mut key = [0; 32];
        SystemRandom::new().fill(&mut key).expect("the system gives random bytes");
        Reads { key: LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).expect("32 bytes")), busy: Default::default(), rooms: std::array::from_fn(|_| Arc::new(tokio::sync::Semaphore::new(AT_ONCE))) }
    }
}

fn locked(m: &Mutex<HashSet<Who>>) -> MutexGuard<'_, HashSet<Who>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Somebody reads or waits.
struct Present(Arc<Mutex<HashSet<Who>>>, Who);

/// Held by the thread that reads, also when whoever asked has hung up.
struct Slot {
    _present: Present,
    _turn: tokio::sync::OwnedSemaphorePermit,
}

impl Drop for Present {
    fn drop(&mut self) {
        locked(&self.0).remove(&self.1);
    }
}

impl Reads {
    /// A place to read, in the order of asking. `None`: this person already
    /// reads here, or the turn did not come in time.
    async fn slot(&self, who: Who) -> Option<Slot> {
        let room = self.rooms[who.room as usize].clone();
        if !locked(&self.busy).insert(who.clone()) {
            return None;
        }
        let present = Present(self.busy.clone(), who);
        let turn = tokio::time::timeout(TURN, room.acquire_owned()).await.ok()?.ok()?;
        Some(Slot { _present: present, _turn: turn })
    }

    /// Always of one length: places count the bytes of everybody's lines.
    fn seal(&self, place: &Place, of: &str) -> Option<String> {
        let (kind, at, end) = match place {
            Place::Back(at) => (0, at, &[At::default(); 4]),
            Place::Forward(at, end) => (1, at, end),
        };
        let mut body = vec![kind];
        for a in at.iter().chain(end) {
            body.extend_from_slice(&a.file.to_be_bytes());
            body.extend_from_slice(&a.byte.to_be_bytes());
        }
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).ok()?;
        self.key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(of), &mut body).ok()?;
        Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([&nonce[..], &body].concat()))
    }

    fn open(&self, cursor: &str, of: &str) -> Option<Place> {
        let mut sealed = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(cursor).ok()?;
        if sealed.len() < NONCE_LEN {
            return None;
        }
        let mut body = sealed.split_off(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(&sealed).ok()?;
        let body = self.key.open_in_place(nonce, Aad::from(of), &mut body).ok()?;
        let (kind, rest) = body.split_first()?;
        let numbers: Vec<u64> = rest.as_chunks::<8>().0.iter().map(|c| u64::from_be_bytes(*c)).collect();
        let four = |from: usize| -> Option<[At; 4]> { numbers.get(from..from + 8)?.as_chunks::<2>().0.iter().map(|c| At { file: c[0], byte: c[1] }).collect::<Vec<_>>().try_into().ok() };
        match kind {
            0 => Some(Place::Back(four(0)?)),
            1 => Some(Place::Forward(four(0)?, four(8)?)),
            _ => None,
        }
    }
}

/// Whose lines an address gives.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    /// What the caller did and what is theirs.
    Caller,
    /// One build of the caller.
    Build(String),
    Everybody,
    /// One build, with what everybody did to it.
    AnyBuild(String),
}

impl Of {
    fn everybody(&self) -> bool {
        matches!(self, Of::Everybody | Of::AnyBuild(_))
    }
}

#[derive(Debug, Default)]
struct Asked {
    filter: Filter,
    foreign: bool,
    limit: usize,
    cursor: Option<String>,
}

/// Every parameter is known, given once and in its form; anything else would
/// answer a question that was not asked.
fn asked(of: &Of, params: Vec<(String, String)>) -> Result<Asked, String> {
    let mut a = Asked { limit: LINES, ..Asked::default() };
    let mut seen = HashSet::new();
    for (name, value) in params {
        if !seen.insert(name.clone()) {
            return Err("a parameter stands there twice".into());
        }
        let moment = || pages::moment(&value).map(Some).ok_or("since and until are UTC days (2026-12-25), times (2026-12-25T10:07) or RFC 3339");
        match name.as_str() {
            "job" if matches!(of, Of::Build(_) | Of::AnyBuild(_)) => return Err("the job stands in the address".into()),
            "job" => a.filter.job = Some(Uid::parse(&value).ok_or("job is not the id of a job")?.as_str().to_string()),
            "person" if !of.everybody() => return Err("person: only under /admin".into()),
            "person" => a.filter.person = Some(value.parse().map_err(|_| "person is the number of an account")?),
            "plugin" => a.filter.plugin = Some(Ident::new(&value).ok_or("plugin is not the id of a plugin")?.as_str().to_string()),
            "event" => a.filter.event = Some(NAMES.iter().find(|n| **n == value).ok_or("there is no such event (docs/log.md)")?.to_string()),
            "result" => a.filter.result = Some(["ok", "refused", "failed"].into_iter().find(|r| *r == value).ok_or("result is ok, refused or failed")?.to_string()),
            "since" => a.filter.since = moment()?,
            "until" => a.filter.until = moment()?,
            "limit" => a.limit = value.parse().ok().filter(|n| (1..=MOST_LINES).contains(n)).ok_or("limit is a number from 1 to 500")?,
            "foreign" => a.foreign = ["0", "1"].iter().position(|v| *v == value).ok_or("foreign is 0 or 1")? == 1,
            "cursor" => a.cursor = Some(value),
            _ => return Err("there is no such parameter: job, person, plugin, event, result, since, until, limit, cursor, foreign".into()),
        }
    }
    Ok(a)
}

/// What a person asked for through one program is not for their other
/// programs (`docs/frontends.md`). And whether a code is somebody's, or somebody
/// has an open one, is told to administrators alone.
const NOT_OWN: [&str; 6] = ["act.asked", "act.denied", "act.refused", "act.disowned", "factor.code_tried", "factor.code_foreign"];

/// Whether the caller may see this line at this address.
fn theirs(of: &Of, me: u64, reads_jobs: bool, r: &Record) -> bool {
    match of {
        Of::Everybody | Of::AnyBuild(_) => true,
        Of::Caller => r.person == Some(me) && (reads_jobs || r.job.is_none()) && !NOT_OWN.contains(&r.event.as_str()),
        // A line names the job that was asked for, also when somebody else
        // asked and was told "not found". Of others only an administrator's
        // look or act is the owner's business, without who it was.
        Of::Build(_) => match r.person {
            None => true,
            Some(p) => p == me || by_an_administrator(r),
        },
    }
}

fn by_an_administrator(r: &Record) -> bool {
    r.event == "access" && r.scope.as_deref() == Some(Scope::All.word()) && r.allowed == Some(true)
}

/// What stays of a line that is about somebody else's things: that the caller
/// did it, and not to what. It may be from a time when they had more rights.
const BARE_FIELDS: &[&str] = &["v", "class", "id", "time", "severity", "event", "by", "person", "action", "scope", "allowed", "result", "why", "act", "factor", "text"];

/// What people see of a line about their own things. A list of what may be
/// shown, so that a new field stays out until somebody puts it here; `seq`,
/// `prev` and files count everybody's lines.
const OWN_FIELDS: &[&str] = &[
    "v", "class", "id", "time", "severity", "event", "by", "person", "run", "job", "plugin", "version", "digest", "permission", "action", "scope", "allowed", "method", "what",
    "key", "bytes", "sha384", "ms", "memory", "exit", "count", "result", "why", "limit", "act", "factor", "grant", "minute", "text", "foreign", "foreign_left_out",
];

/// `mine`: which of the jobs on the page belong to the caller. A job of
/// somebody else and one that is not there are the same.
fn line(of: &Of, me: u64, mine: &HashSet<String>, r: &Record, bytes: &[u8], foreign: bool) -> Option<Value> {
    let mut v = shown(bytes, foreign)?;
    if !of.everybody() {
        let fields = v.as_object_mut()?;
        let others = match &r.job {
            Some(job) => *of == Of::Caller && !mine.contains(job),
            None => r.act.is_some() || r.target.is_some() || r.foreign.is_some(),
        };
        let shown = if others { BARE_FIELDS } else { OWN_FIELDS };
        fields.retain(|name, _| shown.contains(&name.as_str()));
        if r.person != Some(me) {
            fields.remove("person");
        }
    }
    Some(v)
}

/// Those of `jobs` that belong to `owner`; one short look at the database.
fn owned(state: &AppState, owner: i64, jobs: HashSet<String>) -> rusqlite::Result<HashSet<String>> {
    let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut look = conn.prepare_cached("SELECT 1 FROM jobs WHERE id = ?1 AND token_id = ?2")?;
    let mut out = HashSet::new();
    for job in jobs {
        if look.exists(rusqlite::params![job, owner])? {
            out.insert(job);
        }
    }
    Ok(out)
}

/// Whether KOVAL knows the program that asks, as the gate has put it there.
type Proof = Option<Extension<crate::acts::factor::Standing>>;

/// Lines of the log are not for a cache on the way.
fn kept_by_nobody(mut answer: Response) -> Response {
    answer.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    answer
}

/// `GET /events`: what the caller did and what is theirs, newest first.
pub async fn own_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, proof: Proof, Query(q): Query<Vec<(String, String)>>) -> Response {
    kept_by_nobody(answer(state, caller, proof, Of::Caller, q).await)
}

/// `GET /admin/events`: everybody's lines, newest first.
pub async fn everybody_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, proof: Proof, Query(q): Query<Vec<(String, String)>>) -> Response {
    kept_by_nobody(answer(state, caller, proof, Of::Everybody, q).await)
}

/// `GET /build/:id/events` and the same under `/admin`: what happened to one
/// build, in order.
pub async fn build_handler(State(state): State<AppState>, Extension(caller): Extension<Caller>, proof: Proof, Path(id): Path<String>, Query(q): Query<Vec<(String, String)>>) -> Response {
    if !is_job_id(&id) {
        return kept_by_nobody(crate::apierr::err(StatusCode::NOT_FOUND, "Job not found"));
    }
    if let Err(r) = authorize_job(&state, &caller, &id, "Job not found") {
        return kept_by_nobody(r);
    }
    let of = if caller.others { Of::AnyBuild(id) } else { Of::Build(id) };
    kept_by_nobody(answer(state, caller, proof, of, q).await)
}

async fn answer(state: AppState, caller: Caller, proof: Proof, of: Of, params: Vec<(String, String)>) -> Response {
    let mut asked = match asked(&of, params) {
        Ok(a) => a,
        Err(why) => return crate::apierr::err(StatusCode::BAD_REQUEST, why),
    };
    let me = caller.id.max(0) as u64;
    match &of {
        Of::Caller => asked.filter.person = Some(me),
        Of::Build(id) | Of::AnyBuild(id) => {
            // No line of a job is older than the day it was queued.
            if asked.filter.since.is_none() {
                let conn = state.conn.lock().unwrap_or_else(|e| e.into_inner());
                let queued = conn.query_row("SELECT queued_at FROM jobs WHERE id = ?1", [id], |r| r.get::<_, String>(0)).ok();
                asked.filter.since = queued.and_then(|t| pages::moment(t.get(..10)?));
            }
            asked.filter.job = Some(id.clone());
        }
        Of::Everybody => {}
    }
    let signin = state.auth.signin.clone();
    let writable = signin.log.may_give();
    let about = format!("{of:?} {me} {:?} {}", asked.filter, asked.foreign);
    let from = match &asked.cursor {
        None => None,
        Some(cursor) => match signin.events.open(cursor, &about) {
            Some(place) => Some(place),
            None => return crate::apierr::err(StatusCode::BAD_REQUEST, DAMAGED_CURSOR),
        },
    };
    let room = match (of.everybody(), caller.rights.holds_bundle(Bundle::Admin)) {
        (false, _) => Room::People,
        (true, false) => Room::Auditors,
        (true, true) => Room::Administrators,
    };
    let who = Who { room, person: caller.id, client: caller.client.clone(), proven: proof.is_some_and(|s| s.place) };
    let Some(slot) = signin.events.slot(who).await else {
        return crate::apierr::err_retry(StatusCode::TOO_MANY_REQUESTS, "the event log is being read for you, or others wait before you; ask again in a moment", 2);
    };
    let reads_jobs = caller.rights.allows("job.read", Scope::Own);
    let read = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let page = match signin.log.folder() {
            None => Page::default(),
            Some(dir) => {
                let classes: &[Class] = if of.everybody() { &Class::ALL } else { &[Class::Lasting, Class::Refused, Class::Ordinary] };
                let query = pages::Query { filter: &asked.filter, also: &|r: &Record| theirs(&of, me, reads_jobs, r), classes };
                let from = match (from, &of) {
                    (Some(place), _) => place,
                    (None, Of::Build(_) | Of::AnyBuild(_)) => pages::from_the_beginning(dir)?,
                    (None, _) => pages::newest(),
                };
                let limits = Limits { lines: asked.limit, bytes: ANSWER, read: READ, until: Some(Instant::now() + TIME) };
                pages::page(dir, &query, &from, &limits)?
            }
        };
        let mine = match of {
            Of::Caller => owned(&state, caller.id, page.lines.iter().filter_map(|(r, _)| r.job.clone()).collect()).map_err(std::io::Error::other)?,
            _ => HashSet::new(),
        };
        let events: Vec<Value> = page.lines.iter().filter_map(|(r, bytes)| line(&of, me, &mine, r, bytes, asked.foreign)).collect();
        let next = page.next.and_then(|p| signin.events.seal(&p, &about));
        let mut body = json!({ "schema": 1, "events": events, "next": next, "writable": writable });
        // Of files that hold everybody's lines, for those who can mend them.
        if of.everybody() {
            body["damaged"] = page.damaged.into();
        }
        std::io::Result::Ok(body)
    });
    match read.await {
        Ok(Ok(body)) => (StatusCode::OK, Json(body)).into_response(),
        Ok(Err(e)) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("the event log cannot be read: {e}")),
        Err(e) => crate::apierr::err(StatusCode::INTERNAL_SERVER_ERROR, format!("the event log was not read: {e}")),
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;

#[cfg(test)]
mod rooms {
    use super::*;

    fn who(room: Room, person: i64) -> Who {
        Who { room, person, client: "koval-cli".into(), proven: false }
    }

    #[tokio::test]
    async fn everybody_gets_a_turn() {
        let reads = Reads::default();
        let alice = reads.slot(who(Room::People, 1)).await.unwrap();
        assert!(reads.slot(who(Room::People, 1)).await.is_none(), "one page at a time");
        // The same person elsewhere: another address, program or proof.
        for other in [who(Room::Administrators, 1), Who { client: "gui".into(), ..who(Room::Administrators, 1) }] {
            assert!(reads.slot(other).await.is_some());
        }
        assert!(reads.slot(Who { proven: true, ..who(Room::People, 1) }).await.is_some());
        // Two auditors read; an administrator does not wait for them.
        let auditors = (reads.slot(who(Room::Auditors, 2)).await.unwrap(), reads.slot(who(Room::Auditors, 3)).await.unwrap());
        let begun = tokio::time::Instant::now();
        assert!(reads.slot(who(Room::Administrators, 4)).await.is_some());
        assert!(begun.elapsed() < TURN / 2);
        // The third waits, and comes before whoever asks later.
        let bob = reads.slot(who(Room::People, 5)).await.unwrap();
        let (third, _) = tokio::join!(reads.slot(who(Room::People, 6)), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(bob);
        });
        let third = third.expect("its turn came");
        // Nobody leaves: an answer in time, and no place kept by who gave up.
        let begun = tokio::time::Instant::now();
        assert!(reads.slot(who(Room::People, 7)).await.is_none());
        assert!(begun.elapsed() >= TURN);
        assert_eq!(locked(&reads.busy).len(), 4);
        drop((alice, third, auditors));
        assert!(locked(&reads.busy).is_empty());
        assert!(reads.rooms.iter().all(|r| r.available_permits() == AT_ONCE));
    }
}
