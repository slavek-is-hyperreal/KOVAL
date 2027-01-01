//! Dangerous acts: any program asks, the person approves at KOVAL, the core
//! does it once (`docs/frontends.md`).
//!
//! - [`act`]: what an act has to say about itself;
//! - [`factor`]: KOVAL's own factor, as far as acts need it;
//! - [`accounts`]: the acts about people;
//! - [`notices`]: the act about one's own notices;
//! - [`plugins`]: the acts about plugins, their publishers and their policy;
//! - [`Engine`]: the wish and its status, limits, the text and its snapshot,
//!   and the one write transaction in which an approved act is done.
//!
//! Lock order: the database, then the event log.

pub mod accounts;
pub mod act;
pub mod factor;
pub mod notices;
pub mod plugins;
pub mod root;

use crate::event_log::Begun;
use crate::logbook::Logbook;
use act::{Approval, Asked, Asker, AtOnce, DangerousAct, Line, Secrets, Snapshot, Stop};
use factor::{Confirm, Factors, NoFactors, NoProof, Proof, Purpose, Standing, Used};
use koval_lang::{text, Text};
use koval_log::event::{Act as LogAct, Digest, Entry, Event, Factor, Foreign, ForeignKey};
use koval_provenance::digest::sha384;
use koval_provenance::{hex, jcs};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

const MIN_MS: i64 = 60_000;
/// A wish waits so long after it was asked for ...
pub const ASKED_MS: i64 = 10 * MIN_MS;
/// ... or so long after its text was last shown, which holds as long ...
pub const SHOWN_MS: i64 = 5 * MIN_MS;
/// ... but never longer than this.
pub const MOST_MS: i64 = 20 * MIN_MS;
/// Waiting wishes of one person through one program.
pub const WAITING: i64 = 3;
/// Wishes of one person through one program within a day.
pub const A_DAY: i64 = 20;
/// Between two looks of a program at the status of one wish.
pub const POLL_MS: i64 = 2_000;
/// So long after its end a program can still read how a wish ended.
const READABLE_S: i64 = 3600;
const DAY_S: i64 = 24 * 3600;
/// How long "I did not ask for this" stops a program.
pub const STOP_S: i64 = DAY_S;
/// Refused and expired wishes are forgotten after this.
const KEEP_S: i64 = 2 * DAY_S;
/// The same as for the addresses in the event log.
const KEEP_ADDRESS_S: i64 = 30 * DAY_S;
pub const MAX_OBJECT: usize = 512;
/// Room for a publisher's file with its post-quantum signatures.
pub const MAX_VALUES: usize = 256 * 1024;
/// 32 symbols, without 0, 1, I and O.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// The tables of acts. Times named `_ms` are of a clock that starts with the
/// computer; they mean nothing after a restart, which ends all that wait.
pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS acts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            number TEXT NOT NULL,
            person INTEGER NOT NULL REFERENCES tokens(id),
            client TEXT NOT NULL,
            place INTEGER NOT NULL CHECK (place IN (0, 1)),
            address TEXT NOT NULL,
            act TEXT NOT NULL,
            object TEXT NOT NULL,
            values_json TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('waiting', 'approved', 'refused', 'expired', 'failed')),
            asked_at INTEGER NOT NULL,
            asked_ms INTEGER NOT NULL,
            until_ms INTEGER NOT NULL,
            shown_ms INTEGER,
            digest TEXT,
            word TEXT,
            en TEXT,
            pl TEXT,
            factor TEXT,
            proof TEXT,
            disowned INTEGER NOT NULL DEFAULT 0,
            ended_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_acts_number ON acts(number);
        CREATE INDEX IF NOT EXISTS idx_acts_person ON acts(person, client);
        CREATE INDEX IF NOT EXISTS idx_acts_digest ON acts(digest);
        CREATE TABLE IF NOT EXISTS act_stops (
            person INTEGER NOT NULL,
            client TEXT NOT NULL,
            until INTEGER NOT NULL,
            PRIMARY KEY (person, client)
        );
        CREATE TABLE IF NOT EXISTS act_proofs (proof TEXT PRIMARY KEY, used_at INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS act_work (id INTEGER PRIMARY KEY AUTOINCREMENT, act TEXT NOT NULL, work TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS act_people (
            person INTEGER PRIMARY KEY,
            admin INTEGER NOT NULL CHECK (admin IN (0, 1)),
            rights TEXT NOT NULL,
            by_file INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_acts_waiting ON acts(until_ms) WHERE status = 'waiting';
        CREATE INDEX IF NOT EXISTS idx_acts_over ON acts(asked_at) WHERE status IN ('refused', 'expired');
        CREATE INDEX IF NOT EXISTS idx_acts_address ON acts(asked_at) WHERE address <> '';
        CREATE INDEX IF NOT EXISTS idx_act_proofs_used ON act_proofs(used_at);",
    )?;
    root::migrate(conn)?;
    // The version before kept this table without the column.
    let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('act_people') WHERE name = 'by_file'", [], |r| r.get(0))?;
    if !there {
        conn.execute("ALTER TABLE act_people ADD COLUMN by_file INTEGER NOT NULL DEFAULT 0", [])?;
    }
    Ok(())
}

/// An act of this snapshot was begun and its change was not made: the wish is
/// `failed` and never tried again. `expired`: a start without a log ended it
/// before anybody knew. No wish has the snapshot when root's command began it.
pub fn not_done(conn: &Connection, digest: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE acts SET status = 'failed', ended_at = ?2, values_json = '{}' WHERE digest = ?1 AND status IN ('waiting', 'expired')",
        params![digest, crate::clock::unix_now()],
    )
    .map(drop)
}

/// `KOVAL_PANEL_URL`: where people reach the panel. Without it answers have no
/// link. The one spelling that proofs use for the server's address, too.
pub fn panel_address(get: &dyn Fn(&str) -> Option<String>) -> Result<Option<String>, String> {
    let Some(given) = get("KOVAL_PANEL_URL").filter(|v| !v.trim().is_empty()) else { return Ok(None) };
    let address = given.trim().strip_suffix('/').unwrap_or(given.trim());
    if koval_provenance::proof::server_is_sound(address) {
        return Ok(Some(address.to_string()));
    }
    Err(format!(
        "koval-server: KOVAL_PANEL_URL must be https://host[:port] in lower case (http only for this computer): {given}\n\
         koval-server: KOVAL_PANEL_URL musi mieć postać https://host[:port], małymi literami (http tylko dla tego komputera): {given}"
    ))
}

/// Remembers of the newest sign-in of a person whether it came with
/// `koval-admin`, and all rights of their roles before the ceiling of any
/// program ([`crate::rolemap::Decision::gives`]). Who counts as an
/// administrator: with this role *and* a factor that works.
pub fn note_person(conn: &Connection, person: i64, admin: bool, rights: &str) -> Result<(), rusqlite::Error> {
    note_person_of(conn, person, admin, false, rights)
}

/// `by_file`: the role comes from the line of the person in the role file
/// alone, so it ends with that line ([`follow_file`]).
pub fn note_person_of(conn: &Connection, person: i64, admin: bool, by_file: bool, rights: &str) -> Result<(), rusqlite::Error> {
    let known: Option<(bool, bool, String)> = conn
        .query_row("SELECT admin, by_file, rights FROM act_people WHERE person = ?1", [person], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let mut new = (admin, by_file, rights.to_string());
    let active: bool = conn.query_row("SELECT is_active FROM tokens WHERE id = ?1", [person], |r| r.get(0)).optional()?.unwrap_or(true);
    if !active && known.is_none() {
        // "Not known" is what the text says, and nothing the account does while
        // it is blocked makes it known.
        return Ok(());
    }
    if let (false, Some(old)) = (active, &known) {
        // Somebody blocked cannot make the text about them harmless with a
        // sign-in that brings less.
        new = (old.0 || admin, if old.0 { old.1 } else { by_file }, wider(&old.2, rights));
    }
    // Asked first: this runs at every request, and a write costs a commit.
    if known.as_ref() != Some(&new) {
        conn.execute("INSERT OR REPLACE INTO act_people (person, admin, by_file, rights) VALUES (?1, ?2, ?3, ?4)", params![person, new.0, new.1, new.2])?;
    }
    Ok(())
}

/// Both lines of rights together, each action with its widest scope.
fn wider(a: &str, b: &str) -> String {
    let mut all = std::collections::BTreeMap::new();
    for (name, scope) in a.split(' ').chain(b.split(' ')).filter_map(|r| r.rsplit_once(':')) {
        let Some(scope) = crate::rolemap::Scope::from_word(scope) else { continue };
        let held = all.entry(name).or_insert(scope);
        *held = (*held).max(scope);
    }
    all.iter().map(|(name, scope)| format!("{name}:{}", scope.word())).collect::<Vec<_>>().join(" ")
}

/// At the start and when the role file was read again: whoever is no
/// administrator by it does not count as one that remains. `renumbered`:
/// everybody has another number now, so nobody of before comes back.
/// `issuer`: the provider in force; people of another one cannot sign in.
pub fn follow_file(conn: &Connection, issuer: &str, map: Option<&crate::rolemap::RoleMap>, renumbered: bool) -> Result<(), rusqlite::Error> {
    if renumbered {
        conn.execute("DELETE FROM act_people", [])?;
    }
    conn.execute("UPDATE act_people SET admin = 0 WHERE admin = 1 AND person IN (SELECT id FROM tokens WHERE IFNULL(issuer, '') <> ?1)", [issuer])?;
    // Without a file only tokens give roles.
    let Some(map) = map else {
        return conn.execute("UPDATE act_people SET admin = 0 WHERE by_file = 1", []).map(drop);
    };
    let rows: Vec<(i64, String, bool)> = conn
        .prepare("SELECT person, IFNULL(subject, ''), by_file FROM act_people JOIN tokens ON id = person WHERE admin = 1")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (person, subject, by_file) in rows {
        // Without a role in the token that gives it only the file does. Which
        // role a token brought is not kept: when one of several stops giving
        // it, the next sign-in shows it.
        if (by_file || !map.gives_admin_by_token()) && !map.is_admin_by_file(&subject) {
            conn.execute("UPDATE act_people SET admin = 0 WHERE person = ?1", [person])?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Approved,
    Refused,
    Expired,
    Failed,
}

impl Status {
    const ALL: [Status; 5] = [Status::Waiting, Status::Approved, Status::Refused, Status::Expired, Status::Failed];

    pub fn word(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Approved => "approved",
            Status::Refused => "refused",
            Status::Expired => "expired",
            Status::Failed => "failed",
        }
    }

    fn of(word: &str) -> Status {
        // Only words of the CHECK stand in the column.
        Status::ALL.into_iter().find(|s| s.word() == word).unwrap_or(Status::Failed)
    }
}

/// Who sends a request about acts.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    pub id: i64,
    /// The program's name in the role file.
    pub client: &'a str,
    pub standing: Standing,
}

/// Why something is not done.
#[derive(Debug)]
pub enum No {
    /// Not yours, over long ago, or never there: one answer.
    NotFound,
    TooFast,
    UnknownAct,
    Form(Line),
    /// The person said of this program: "I did not ask for this".
    Stopped,
    TooManyWaiting,
    TooManyToday,
    /// Only the panel and `koval`, proven with their key.
    Place,
    /// The person's roles do not have this action any more.
    Right(&'static str),
    Proof(NoProof),
    Over(Status),
    /// Nothing was done: this is the text now.
    Changed(Box<Shown>),
    Word,
    Impossible(Line),
    /// The event log cannot be written; nothing was done.
    Log,
    /// Approved, and it failed; nothing was changed.
    Undone,
    Failed(String),
}

impl From<rusqlite::Error> for No {
    fn from(e: rusqlite::Error) -> No {
        No::Failed(e.to_string())
    }
}

/// What the program that asked gets.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub number: String,
    pub sentence: Text,
    /// Seconds since 1970.
    pub until: i64,
}

/// The text of a wish, for the person. Both surfaces get just this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub number: String,
    pub digest: String,
    pub word: String,
    pub text: Line,
    /// Where the request came from. Beside the text, not in it: the text is
    /// kept for ever, an address thirty days.
    pub address: String,
    pub until: i64,
}

/// Whether a change is in the database after COMMIT reported an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Yes,
    No,
    Unknown,
}

/// What "Refuse" and "I did not ask for this" ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub wishes: usize,
    /// The program cannot ask this person again for a day.
    pub stopped: bool,
}

/// A line of the list: what a stolen sign-in may read too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub number: String,
    pub act: String,
    pub client: String,
    pub proven: bool,
    pub address: String,
    pub asked_at: i64,
}

/// Both clocks. `steady`: milliseconds since the computer started, also while
/// it slept; nobody can set it. `wall`: seconds since 1970.
#[derive(Clone)]
pub struct Clock {
    pub steady: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub wall: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock { steady: Arc::new(since_boot), wall: Arc::new(crate::clock::unix_now) }
    }
}

pub(crate) fn since_boot() -> i64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `t` is a valid place for the answer.
    let done = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    assert_eq!(done, 0, "CLOCK_BOOTTIME is there since Linux 2.6.39");
    t.tv_sec * 1000 + t.tv_nsec / 1_000_000
}

/// Where a test ends the "process".
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    AfterBegun,
    AfterChange,
    AfterCommit,
    AfterDone,
}

/// The acts this server knows, and what they need.
pub struct Engine {
    acts: Vec<Box<dyn DangerousAct>>,
    factors: Arc<dyn Factors>,
    /// The server's address as root set it: it stands in every text.
    server: String,
    /// The panel's address, for the link in an answer.
    panel: Option<String>,
    clock: Clock,
    polls: Mutex<HashMap<i64, i64>>,
    /// Begun, and then neither committed nor marked: never tried again.
    broken: Mutex<HashSet<i64>>,
    /// One at a time does what approved acts left to do.
    working: Mutex<()>,
    #[cfg(test)]
    pub cut: Mutex<Option<Cut>>,
}

struct Wish {
    id: i64,
    number: String,
    client: String,
    place: bool,
    address: String,
    act: String,
    object: String,
    values: String,
    status: Status,
    asked_at: i64,
    asked_ms: i64,
    shown_ms: Option<i64>,
    digest: Option<String>,
    word: Option<String>,
    en: Option<String>,
    pl: Option<String>,
}

const WISH: &str = "id, number, client, place, address, act, object, values_json, status, asked_at, asked_ms, shown_ms, digest, word, en, pl";

fn wish_of(r: &rusqlite::Row) -> Result<Wish, rusqlite::Error> {
    Ok(Wish {
        id: r.get(0)?,
        number: r.get(1)?,
        client: r.get(2)?,
        place: r.get(3)?,
        address: r.get(4)?,
        act: r.get(5)?,
        object: r.get(6)?,
        values: r.get(7)?,
        status: Status::of(&r.get::<_, String>(8)?),
        asked_at: r.get(9)?,
        asked_ms: r.get(10)?,
        shown_ms: r.get(11)?,
        digest: r.get(12)?,
        word: r.get(13)?,
        en: r.get(14)?,
        pl: r.get(15)?,
    })
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// No other writer in between, from the first look on.
pub(crate) fn begin(conn: &Connection) -> Result<Transaction<'_>, rusqlite::Error> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
}

fn end(tx: &Connection, wish: i64, status: Status, now: i64) -> Result<(), rusqlite::Error> {
    tx.execute(
        "UPDATE acts SET status = ?2, ended_at = ?3, values_json = '{}' WHERE id = ?1 AND status = 'waiting'",
        params![wish, status.word(), now],
    )
    .map(drop)
}

/// Six random digits.
fn random_number() -> Result<String, No> {
    use ring::rand::SecureRandom as _;
    // The largest multiple of a million: every number is as likely as any other.
    const FAIR: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let mut b = [0u8; 4];
        ring::rand::SystemRandom::new().fill(&mut b).map_err(|_| No::Failed("no random source".into()))?;
        let n = u32::from_be_bytes(b);
        if n < FAIR {
            return Ok(format!("{:06}", n % 1_000_000));
        }
    }
}

/// The name and four characters of the digest.
fn word(name: &str, digest: &[u8; 48]) -> String {
    let bits = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    let tail: String = (0..4).map(|i| ALPHABET[(bits >> (27 - 5 * i) & 31) as usize] as char).collect();
    format!("{name} {tail}")
}

/// Blanks at the ends and between are as they come, and so are capitals.
fn same_word(typed: &str, word: &str) -> bool {
    let typed: Vec<&str> = typed.split_whitespace().collect();
    typed.join(" ").eq_ignore_ascii_case(word)
}

impl Engine {
    /// `server`: the address of this server as root set it.
    pub fn new(server: &str, factors: Arc<dyn Factors>, acts: Vec<Box<dyn DangerousAct>>) -> Engine {
        let engine = Engine {
            acts: Vec::new(),
            factors,
            server: server.to_string(),
            panel: None,
            clock: Clock::default(),
            polls: Default::default(),
            broken: Default::default(),
            working: Default::default(),
            #[cfg(test)]
            cut: Default::default(),
        };
        engine.with_acts(acts)
    }

    /// Adds acts; each action has one.
    pub fn with_acts(mut self, acts: Vec<Box<dyn DangerousAct>>) -> Engine {
        for a in acts {
            let name = a.action();
            assert!(crate::rolemap::action(name).is_some_and(|x| x.dangerous && x.scopes.contains(&a.scope())), "{name} is no dangerous action of the table");
            assert!(LogAct::of_word(name).is_some(), "{name} has no name in the event log");
            assert!(self.find(name).is_none(), "{name} stands twice");
            self.acts.push(a);
        }
        self
    }

    /// The acts about people, without a factor: nothing can be approved.
    pub fn without_factor(server: &str) -> Engine {
        let factors: Arc<dyn Factors> = Arc::new(NoFactors);
        Engine::with_factors(server, factors)
    }

    /// The acts about people, approved with these factors.
    pub fn with_factors(server: &str, factors: Arc<dyn Factors>) -> Engine {
        Engine::new(server, factors.clone(), accounts::all(factors)).with_acts(vec![Box::new(notices::NoticeLower)])
    }

    pub fn with_panel(mut self, address: Option<String>) -> Engine {
        self.panel = address;
        self
    }

    pub fn panel(&self) -> Option<&str> {
        self.panel.as_deref()
    }

    #[cfg(test)]
    pub fn with_clock(mut self, clock: Clock) -> Engine {
        self.clock = clock;
        self
    }

    pub fn find(&self, action: &str) -> Option<&dyn DangerousAct> {
        self.acts.iter().find(|a| a.action() == action).map(|a| &**a)
    }

    fn act(&self, action: &str) -> Result<&dyn DangerousAct, No> {
        self.find(action).ok_or(No::UnknownAct)
    }

    fn steady(&self) -> i64 {
        (self.clock.steady)()
    }

    fn wall(&self) -> i64 {
        (self.clock.wall)()
    }

    /// Wall time of a moment of the steady clock.
    fn on_the_wall(&self, ms: i64) -> i64 {
        self.wall() + (ms - self.steady()).div_euclid(1000)
    }

    /// At the start, after the event log was opened (it says first which acts
    /// were begun): what waited ends, and what is left of approved acts is
    /// finished.
    pub fn start(&self, conn: &Mutex<Connection>) -> Result<(), rusqlite::Error> {
        locked(conn).execute("UPDATE acts SET status = 'expired', ended_at = ?1, values_json = '{}' WHERE status = 'waiting'", [self.wall()])?;
        self.finish_work(conn)
    }

    /// Does what approved acts left to do, oldest first. What fails stays.
    fn finish_work(&self, conn: &Mutex<Connection>) -> Result<(), rusqlite::Error> {
        let _one = locked(&self.working);
        let all: Vec<(i64, String, String)> = {
            let conn = locked(conn);
            let mut s = conn.prepare("SELECT id, act, work FROM act_work ORDER BY id")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (id, action, work) in all {
            let done = match (self.find(&action), serde_json::from_str::<Value>(&work)) {
                (Some(act), Ok(work)) => act.later(conn, &work),
                (None, _) => Err("this server does not know the act".into()),
                (_, Err(e)) => Err(e.to_string()),
            };
            match done {
                Ok(()) => {
                    locked(conn).execute("DELETE FROM act_work WHERE id = ?1", [id])?;
                }
                Err(e) => tracing::error!(pl = format!("{action}: zatwierdzone i wykonane, ale ostatni krok nie jest skończony i będzie powtórzony przy następnym starcie: {e}"), "{action}: approved and done, but its last step is not finished and is repeated at the next start: {e}"),
            }
        }
        Ok(())
    }

    /// Call at least every few seconds: ends the wishes whose time is over and
    /// forgets old ones. Reading a status never does it.
    pub fn tick(&self, conn: &Mutex<Connection>) -> Result<(), rusqlite::Error> {
        let conn = locked(conn);
        self.end_overdue(&conn)?;
        let now = self.wall();
        conn.execute("DELETE FROM acts WHERE status IN ('refused', 'expired') AND asked_at < ?1", [now - KEEP_S])?;
        conn.execute("UPDATE acts SET address = '' WHERE address <> '' AND asked_at < ?1", [now - KEEP_ADDRESS_S])?;
        conn.execute("DELETE FROM act_proofs WHERE used_at < ?1", [now - KEEP_S])?;
        // A clock that was set back makes no stop longer than a day from now.
        conn.execute("UPDATE act_stops SET until = ?1 WHERE until > ?1", [now + STOP_S])?;
        conn.execute("DELETE FROM act_stops WHERE until <= ?1", [now]).map(drop)
    }

    fn end_overdue(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute(
            "UPDATE acts SET status = 'expired', ended_at = ?1, values_json = '{}' WHERE status = 'waiting' AND until_ms <= ?2",
            params![self.wall(), self.steady()],
        )
        .map(drop)
    }

    /// Keeps a wish. Nothing is looked up that the asker does not own: the
    /// answer is the same whether the object exists or not.
    pub fn ask(&self, conn: &Connection, who: &Who, action: &str, object: &str, values: &Value, address: &str) -> Result<Answer, No> {
        let act = self.act(action)?;
        let values_json = values.to_string();
        if object.len() > MAX_OBJECT || values_json.len() > MAX_VALUES || !values.is_object() {
            return Err(No::Form(text!("The object or the values are too long, or the values are no JSON object.").into()));
        }
        act.form(object, values).map_err(No::Form)?;
        let (now, steady) = (self.wall(), self.steady());
        let tx = begin(conn)?;
        self.end_overdue(&tx)?;
        if !who.standing.place {
            let stopped: bool = tx.query_row(
                "SELECT COUNT(*) > 0 FROM act_stops WHERE person = ?1 AND client = ?2 AND until > ?3",
                params![who.id, who.client, now],
                |r| r.get(0),
            )?;
            if stopped {
                return Err(No::Stopped);
            }
        }
        // The panel and koval, proven, have room of their own: whoever only
        // uses their name fills another one.
        let (waiting, today): (i64, i64) = tx.query_row(
            "SELECT COUNT(CASE WHEN status = 'waiting' THEN 1 END), COUNT(CASE WHEN asked_at > ?4 THEN 1 END)
             FROM acts WHERE person = ?1 AND client = ?2 AND place = ?3",
            params![who.id, who.client, who.standing.place, now - DAY_S],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if waiting >= WAITING {
            return Err(No::TooManyWaiting);
        }
        if today >= A_DAY && !who.standing.place {
            return Err(No::TooManyToday);
        }
        let number = loop {
            let n = random_number()?;
            // An old wish may keep its number: nobody can ask for it any more.
            let taken: bool = tx.query_row("SELECT COUNT(*) > 0 FROM acts WHERE number = ?1 AND asked_at > ?2", params![n, now - KEEP_S], |r| r.get(0))?;
            if !taken {
                break n;
            }
        };
        tx.execute(
            "INSERT INTO acts (number, person, client, place, address, act, object, values_json, status, asked_at, asked_ms, until_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'waiting', ?9, ?10, ?11)",
            params![number, who.id, who.client, who.standing.place, address, action, object, values_json, now, steady, steady + ASKED_MS],
        )?;
        tx.commit()?;
        Ok(Answer { number, sentence: act.sentence(), until: now + ASKED_MS / 1000 })
    }

    /// Only the same person through the same program; a wish asked for with the
    /// program's own key only with it. Computes nothing.
    pub fn status(&self, conn: &Connection, who: &Who, number: &str) -> Result<(String, Status), No> {
        let row: Option<(i64, String, String)> = conn
            .query_row(
                "SELECT id, act, status FROM acts WHERE number = ?1 AND person = ?2 AND client = ?3 AND place = ?5 AND (ended_at IS NULL OR ended_at > ?4) ORDER BY id DESC LIMIT 1",
                params![number, who.id, who.client, self.wall() - READABLE_S, who.standing.place],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        // First, so that "too fast" says nothing about numbers of others.
        let (id, act, status) = row.ok_or(No::NotFound)?;
        let now = self.steady();
        let mut polls = locked(&self.polls);
        if polls.len() > 1000 {
            polls.retain(|_, last| now - *last < POLL_MS);
        }
        if polls.get(&id).is_some_and(|last| now - last < POLL_MS) {
            return Err(No::TooFast);
        }
        polls.insert(id, now);
        Ok((act, Status::of(&status)))
    }

    /// For the event log alone: the act of a wish of this person.
    pub fn act_of(&self, conn: &Connection, person: i64, number: &str) -> Option<&'static str> {
        let act: Option<String> = conn
            .query_row("SELECT act FROM acts WHERE number = ?1 AND person = ?2 ORDER BY id DESC LIMIT 1", params![number, person], |r| r.get(0))
            .optional()
            .ok()
            .flatten();
        self.find(&act?).map(|a| a.action())
    }

    /// All that waits for this person, newest first.
    pub fn list(&self, conn: &Connection, who: &Who) -> Result<Vec<Waiting>, No> {
        if !who.standing.place {
            return Err(No::Place);
        }
        let mut s = conn.prepare("SELECT number, act, client, place, address, asked_at FROM acts WHERE person = ?1 AND status = 'waiting' AND until_ms > ?2 ORDER BY id DESC")?;
        let rows = s.query_map(params![who.id, self.steady()], |r| {
            Ok(Waiting { number: r.get(0)?, act: r.get(1)?, client: r.get(2)?, proven: r.get(3)?, address: r.get(4)?, asked_at: r.get(5)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The person's own wish that still waits. An overdue one ends here.
    fn waiting(&self, tx: &Connection, who: &Who, number: &str) -> Result<Result<Wish, No>, rusqlite::Error> {
        if !crate::db::principal_is_active(tx, who.id, crate::clock::now())? {
            return Ok(Err(No::NotFound));
        }
        self.end_overdue(tx)?;
        let wish = tx
            .query_row(
                &format!("SELECT {WISH} FROM acts WHERE number = ?1 AND person = ?2 AND (ended_at IS NULL OR ended_at > ?3) ORDER BY id DESC LIMIT 1"),
                params![number, who.id, self.wall() - READABLE_S],
                wish_of,
            )
            .optional()?;
        Ok(match wish {
            None => Err(No::NotFound),
            Some(w) if w.status != Status::Waiting => Err(No::Over(w.status)),
            // Begun, and nothing could be stored about its end.
            Some(w) if locked(&self.broken).contains(&w.id) => {
                end(tx, w.id, Status::Failed, self.wall())?;
                Err(No::Over(Status::Failed))
            }
            Some(w) => Ok(w),
        })
    }

    /// Checks a proof and uses it up. Whatever comes after, the caller commits.
    fn confirm(&self, tx: &Connection, who: &Who, number: &str, purpose: Purpose, proof: &Proof) -> Result<Result<Used, NoProof>, rusqlite::Error> {
        let (issuer, subject): (Option<String>, Option<String>) =
            tx.query_row("SELECT issuer, subject FROM tokens WHERE id = ?1", [who.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let (Some(issuer), Some(subject)) = (issuer, subject) else { return Ok(Err(NoProof::NoFactor)) };
        let what = Confirm { person: who.id, issuer: &issuer, subject: &subject, wish: number, purpose };
        let used = match self.factors.confirm(tx, &what, proof)? {
            Ok(used) => used,
            Err(no) => return Ok(Err(no)),
        };
        // The factor has to see to this itself; once more costs nothing. So
        // what opened a text never approves it.
        let new = tx.execute("INSERT OR IGNORE INTO act_proofs (proof, used_at) VALUES (?1, ?2)", params![used.id, self.wall()])?;
        Ok(if new == 1 { Ok(used) } else { Err(NoProof::Wrong) })
    }

    /// With the administrator's part open, or a factor for this one thing.
    fn open(&self, tx: &Connection, who: &Who, number: &str, purpose: Purpose, proof: Option<&Proof>) -> Result<Result<(), NoProof>, rusqlite::Error> {
        Ok(match proof {
            None if who.standing.part_open => Ok(()),
            None => Err(NoProof::NoFactor),
            Some(p) => self.confirm(tx, who, number, purpose, p)?.map(drop),
        })
    }

    /// How a wish ended is for whoever asked ([`Self::status`]) and for whoever
    /// shows a factor; a sign-in alone learns nothing of it.
    fn told(&self, tx: &Connection, who: &Who, number: &str, purpose: Purpose, proof: Option<&Proof>, no: No) -> Result<No, rusqlite::Error> {
        Ok(match no {
            No::Over(status) => match self.open(tx, who, number, purpose, proof)? {
                Ok(()) => No::Over(status),
                Err(no) => No::Proof(no),
            },
            no => no,
        })
    }

    fn asked(wish: &Wish, who: &Who) -> Result<Asked, Stop> {
        let values = serde_json::from_str(&wish.values).map_err(|e| Stop::Failed(e.to_string()))?;
        Ok(Asked { by: Asker::Person(who.id), object: wish.object.clone(), values })
    }

    /// The digest of a snapshot: what was asked, by whom, and all the text is
    /// made from. The wish is in it, so no two wishes have the same.
    fn digest(&self, wish: &Wish, asked: &Asked, s: &Snapshot) -> Result<[u8; 48], Stop> {
        let Asker::Person(person) = asked.by else { return Err(Stop::Failed("a wish is a person's".into())) };
        let all = json!({
            "schema": 1, "server": self.server, "wish": wish.id, "number": wish.number, "person": person, "client": wish.client,
            "act": wish.act, "object": asked.object, "values": asked.values, "facts": s.facts, "name": s.name, "lines": s.lines,
        });
        digest_of(all)
    }

    fn heading(&self, act: &str) -> Line {
        text!("KOVAL server {server}: dangerous act {act}.", server = self.server, act).into()
    }

    /// Looks, and keeps the text that is shown now.
    fn show_now(&self, tx: &Connection, who: &Who, act: &dyn DangerousAct, wish: &Wish) -> Result<Shown, Stop> {
        let asked = Self::asked(wish, who)?;
        let steady = self.steady();
        let until = (steady + SHOWN_MS).max(wish.asked_ms + ASKED_MS).min(wish.asked_ms + MOST_MS);
        // Before the look: how long a wish waits must not tell the program
        // that asked whether the act is possible.
        tx.execute("UPDATE acts SET until_ms = ?2 WHERE id = ?1 AND status = 'waiting'", params![wish.id, until])?;
        let snapshot = act.look(tx, &asked)?;
        let digest = self.digest(wish, &asked, &snapshot)?;
        let word = word(&snapshot.name, &digest);
        let mut lines = vec![self.heading(&wish.act)];
        lines.extend(snapshot.lines);
        lines.extend(snapshot.moment);
        let client = act::quoted(&wish.client);
        let when = crate::clock::Timestamp::from_second(wish.asked_at).map(crate::clock::stored).unwrap_or_default();
        lines.push(Line::from(if wish.place {
            text!("Asked for by the program {client}, proven by its key, {when}.", client, when)
        } else {
            text!("Asked for by a program that calls itself {client} (not proven), {when}.", client, when)
        }));
        let text = joined(&lines);
        let hex = format!("sha384:{}", hex(&digest));
        tx.execute(
            "UPDATE acts SET digest = ?2, word = ?3, en = ?4, pl = ?5, shown_ms = ?6 WHERE id = ?1 AND status = 'waiting'",
            params![wish.id, hex, word, text.en, text.pl, steady],
        )?;
        let holds = (steady + SHOWN_MS).min(until);
        Ok(Shown { number: wish.number.clone(), digest: hex, word, text, address: wish.address.clone(), until: self.on_the_wall(holds) })
    }

    /// The text of the person's own wish. `may`: whether this request has the
    /// right the act needs.
    pub fn show(&self, conn: &Connection, who: &Who, number: &str, proof: Option<&Proof>, may: &dyn Fn(&dyn DangerousAct) -> bool) -> Result<Shown, No> {
        if !who.standing.place {
            return Err(No::Place);
        }
        let tx = begin(conn)?;
        let answer = match self.waiting(&tx, who, number)? {
            Err(no) => Err(self.told(&tx, who, number, Purpose::Show, proof, no)?),
            Ok(wish) => {
                let act = self.act(&wish.act)?;
                if !may(act) {
                    return Err(No::Right(act.action()));
                }
                match self.open(&tx, who, number, Purpose::Show, proof)? {
                    Err(no) => Err(No::Proof(no)),
                    Ok(()) => self.show_now(&tx, who, act, &wish).map_err(stopped),
                }
            }
        };
        // Also after a refusal: the proof is used up, a wrong one counted.
        tx.commit()?;
        answer
    }

    /// "Refuse", or with `disown` "I did not ask for this": that ends all
    /// wishes of the program and stops it for a day, unless it is the panel or
    /// a proven `koval`.
    pub fn refuse(&self, conn: &Mutex<Connection>, who: &Who, number: &str, proof: Option<&Proof>, disown: bool, log: &Logbook) -> Result<Ended, No> {
        if !who.standing.place {
            return Err(No::Place);
        }
        let now = self.wall();
        let guard = locked(conn);
        let tx = begin(&guard)?;
        let purpose = if disown { Purpose::Disown } else { Purpose::Refuse };
        let answer = match self.waiting(&tx, who, number)? {
            Err(no) => Err(self.told(&tx, who, number, purpose, proof, no)?),
            Ok(wish) => match self.open(&tx, who, number, purpose, proof)? {
                Err(no) => Err(No::Proof(no)),
                Ok(()) if disown => {
                    let n = tx.execute(
                        "UPDATE acts SET status = 'refused', disowned = 1, ended_at = ?4, values_json = '{}'
                         WHERE person = ?1 AND client = ?2 AND place = ?3 AND status = 'waiting'",
                        params![who.id, wish.client, wish.place, now],
                    )?;
                    if !wish.place {
                        tx.execute("INSERT OR REPLACE INTO act_stops (person, client, until) VALUES (?1, ?2, ?3)", params![who.id, wish.client, now + STOP_S])?;
                    }
                    Ok((n, wish))
                }
                Ok(()) => end(&tx, wish.id, Status::Refused, now).map(|()| Ok((1, wish)))?,
            },
        };
        tx.commit()?;
        // The line is forced to disk: not while others wait for the database.
        drop(guard);
        let (n, wish) = answer?;
        if let Some(act) = LogAct::of_word(&wish.act) {
            log.record(&by(who.id), if disown { Event::ActDisowned { act, count: n as u64 } } else { Event::ActRefused { act } });
        }
        Ok(Ended { wishes: n, stopped: disown && !wish.place })
    }

    /// Does an act, once: everything from the first look to the new status in
    /// one write transaction that lets no other act in between.
    #[allow(clippy::too_many_arguments)]
    pub fn approve(
        &self,
        conn: &Mutex<Connection>,
        who: &Who,
        number: &str,
        sent: &Sent,
        log: &Logbook,
        may: &dyn Fn(&dyn DangerousAct) -> bool,
    ) -> Result<(), No> {
        if !who.standing.place {
            return Err(No::Place);
        }
        let mut ending = None;
        let done = self.approve_locked(&locked(conn), who, number, sent, log, may, &mut ending);
        // Forcing this line to disk holds up nobody who needs the database.
        if let Some((begun, done)) = ending {
            if !log.finish(&by(who.id), Some(begun), done) {
                tracing::error!(pl = format!("życzenie {number}: dziennik zdarzeń nie ma zakończenia tej czynności; zapisze je następny start"), "wish {number}: the event log has no ending for this act; the next start writes it");
            }
        }
        #[cfg(test)]
        self.cut_at(Cut::AfterDone)?;
        if done? {
            // It is done; what is left is repeated at the next start.
            if let Err(e) = self.finish_work(conn) {
                tracing::error!("acts: {e}");
            }
        }
        Ok(())
    }

    /// `ending`: the line that was begun, and whether the act was done.
    #[allow(clippy::too_many_arguments)]
    fn approve_locked(
        &self,
        conn: &Connection,
        who: &Who,
        number: &str,
        sent: &Sent,
        log: &Logbook,
        may: &dyn Fn(&dyn DangerousAct) -> bool,
        ending: &mut Option<(Begun, bool)>,
    ) -> Result<bool, No> {
        let now = self.wall();
        let tx = begin(conn)?;
        let wish = match self.waiting(&tx, who, number)? {
            Ok(w) => w,
            Err(no) => {
                // The signature was made over the text that was shown then.
                let was: Option<(String, String, String)> = tx
                    .query_row(
                        "SELECT IFNULL(digest, ''), IFNULL(en, ''), IFNULL(pl, '') FROM acts WHERE number = ?1 AND person = ?2 ORDER BY id DESC LIMIT 1",
                        params![number, who.id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let (digest, en, pl) = was.unwrap_or_default();
                let no = self.told(&tx, who, number, Purpose::Approve { digest: &digest, en: &en, pl: &pl }, Some(&sent.proof), no)?;
                tx.commit()?;
                return Err(no);
            }
        };
        let act = self.act(&wish.act)?;
        if !may(act) {
            return Err(No::Right(act.action()));
        }
        if matches!(sent.proof, Proof::Phone(_)) && !act.by_phone() {
            return Err(No::Proof(NoProof::NeedsComputer));
        }
        let old = |s: &Option<String>| s.clone().unwrap_or_default();
        let (digest, en, pl) = (old(&wish.digest), old(&wish.en), old(&wish.pl));
        // First of all: without a factor nobody learns whether a text was
        // shown, or whether snapshot and word fit.
        let used = match self.confirm(&tx, who, number, Purpose::Approve { digest: &digest, en: &en, pl: &pl }, &sent.proof)? {
            Ok(used) => used,
            Err(no) => {
                tx.commit()?;
                return Err(No::Proof(no));
            }
        };
        // From here on the proof is used up, whatever happens.
        let looked = Self::asked(&wish, who).and_then(|asked| {
            let s = act.look(&tx, &asked)?;
            let d = self.digest(&wish, &asked, &s)?;
            Ok((asked, s, d))
        });
        let (asked, snapshot, new) = match looked {
            Ok(x) => x,
            Err(no) => {
                tx.commit()?;
                return Err(stopped(no));
            }
        };
        let holds = wish.shown_ms.is_some_and(|t| self.steady() < t + SHOWN_MS);
        let same = !digest.is_empty() && digest == sent.digest && digest == format!("sha384:{}", hex(&new));
        if !same || !holds {
            let shown = self.show_now(&tx, who, act, &wish).map_err(stopped);
            tx.commit()?;
            return Err(No::Changed(Box::new(shown?)));
        }
        if !same_word(&sent.word, wish.word.as_deref().unwrap_or_default()) {
            tx.commit()?;
            return Err(No::Word);
        }
        let record = Record::Wish { wish: &wish, proof: &sent.proof, now };
        self.carry_out(conn, tx, Doing { act, record, asked: &asked, snapshot: &snapshot, digest: &digest, factor: used.factor, secrets: &sent.secrets }, log, ending)
    }

    /// The one way in which an approved act is done: the line that it begins,
    /// the change, the record, the commit. `tx` was begun before the snapshot
    /// was made, and has let nobody in between.
    fn carry_out(&self, conn: &Connection, tx: Transaction, d: Doing, log: &Logbook, ending: &mut Option<(Begun, bool)>) -> Result<bool, No> {
        let (action, which) = (d.act.action(), d.record.to_string());
        // Before the line: from there on every way out has to end it.
        tx.execute_batch("SAVEPOINT act")?;
        // Forced to disk before anything is changed; no line, no change. The
        // wish goes on waiting. Under the lock of the database, unlike the
        // ending: between the look and the change nothing may come in between.
        let begun = match log.act_begun(&entry(&d, log), action, d.factor, d.snapshot, d.digest) {
            Some(b) => Some(b),
            None => {
                tx.commit()?;
                return Err(No::Log);
            }
        };
        #[cfg(test)]
        self.cut_at(Cut::AfterBegun)?;
        let approval = Approval { asked: d.asked, facts: &d.snapshot.facts, factor: d.factor, secrets: d.secrets };
        let done = catch_unwind(AssertUnwindSafe(|| d.act.apply(&tx, &approval))).unwrap_or_else(|_| Err("it panicked".into()));
        #[cfg(test)]
        self.cut_at(Cut::AfterChange)?;
        let after = done.and_then(|after| {
            let kept = || -> Result<(), rusqlite::Error> {
                if let Some(work) = &after.later {
                    tx.execute("INSERT INTO act_work (act, work) VALUES (?1, ?2)", params![action, work.to_string()])?;
                }
                d.record.keep(&tx, d.factor)?;
                crate::logbook::committed(&tx, &begun)?;
                tx.execute_batch("RELEASE act")
            };
            kept().map_err(|e| e.to_string()).map(|()| after)
        });
        let after = match after {
            Ok(after) => after,
            Err(why) => {
                // A full disk may have ended the transaction already.
                let taken_back = take_back(tx, &d.record);
                return Err(self.undone(conn, action, &d.record, begun, &why, taken_back.is_ok(), ending));
            }
        };
        if let Err(e) = tx.commit() {
            let why = e.to_string();
            match Self::kept(conn, &d.record) {
                Kept::Yes => {}
                Kept::No => return Err(self.undone(conn, action, &d.record, begun, &why, false, ending)),
                Kept::Unknown => {
                    // No ending in the log: the next start asks the database.
                    // Until then nobody uses the wish again.
                    self.give_up(&d.record);
                    return Err(No::Failed(format!("{action} ({which}): the database does not say whether it was done; restart the server: {why}")));
                }
            }
            // An error of COMMIT does not always mean that nothing was kept.
            tracing::warn!(pl = format!("{action} ({which}): wykonane, choć baza danych zgłosiła: {why}"), "{action} ({which}): done, though the database reported: {why}");
        }
        #[cfg(test)]
        self.cut_at(Cut::AfterCommit)?;
        if let Some(at_once) = after.at_once {
            run(at_once, conn, action);
        }
        *ending = begun.map(|b| (b, true));
        Ok(after.later.is_some())
    }

    /// After a COMMIT that reported an error, with nothing left open.
    fn kept(conn: &Connection, record: &Record) -> Kept {
        if !conn.is_autocommit() {
            let _ = conn.execute_batch("ROLLBACK");
        }
        Self::stored(conn, record)
    }

    fn stored(conn: &Connection, record: &Record) -> Kept {
        // Inside a transaction one sees what is not committed.
        if !conn.is_autocommit() {
            return Kept::Unknown;
        }
        match record.is_kept(conn) {
            Ok(true) => Kept::Yes,
            Ok(false) => Kept::No,
            Err(_) => Kept::Unknown,
        }
    }

    /// The change was taken back: the wish is `failed`, also when the
    /// transaction that should have said so is gone.
    #[allow(clippy::too_many_arguments)]
    fn undone(&self, conn: &Connection, action: &str, record: &Record, begun: Option<Begun>, why: &str, marked: bool, ending: &mut Option<(Begun, bool)>) -> No {
        tracing::error!(pl = format!("{action} ({record}): nie wykonano: {why}"), "{action} ({record}): not done: {why}");
        if !marked && record.failed(conn).is_err() {
            self.give_up(record);
        }
        *ending = begun.map(|b| (b, false));
        No::Undone
    }

    /// Nothing could be stored about its end: nobody uses the wish again.
    fn give_up(&self, record: &Record) {
        match record {
            Record::Wish { wish, .. } => drop(locked(&self.broken).insert(wish.id)),
            Record::Root(_) => {}
        }
    }

    /// The "process" dies here: the test drops everything.
    #[cfg(test)]
    fn cut_at(&self, at: Cut) -> Result<(), No> {
        if *locked(&self.cut) == Some(at) {
            return Err(No::Failed("cut".into()));
        }
        Ok(())
    }
}

/// An act that is about to be done, with the snapshot it was approved for.
struct Doing<'a> {
    act: &'a dyn DangerousAct,
    record: Record<'a>,
    asked: &'a Asked,
    snapshot: &'a Snapshot,
    digest: &'a str,
    factor: Factor,
    secrets: &'a Secrets,
}

/// The row that is stored with the change, and so says whether it was made.
enum Record<'a> {
    Wish { wish: &'a Wish, proof: &'a Proof, now: i64 },
    Root(root::Row<'a>),
}

impl std::fmt::Display for Record<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Record::Wish { wish, .. } => write!(f, "wish {}", wish.id),
            Record::Root(_) => f.write_str("root"),
        }
    }
}

impl Record<'_> {
    /// In the transaction of the change.
    fn keep(&self, tx: &Connection, factor: Factor) -> Result<(), rusqlite::Error> {
        match self {
            Record::Wish { wish, proof, now } => {
                // The signature of a computer stays as evidence; a code is none.
                let signature = match proof {
                    Proof::Computer(text) => Some(text),
                    Proof::Phone(_) => None,
                };
                tx.execute("UPDATE acts SET factor = ?2, proof = ?3 WHERE id = ?1", params![wish.id, factor.word(), signature])?;
                // Whatever the act did to waiting wishes, as when somebody blocks
                // themselves: this one is done.
                tx.execute("UPDATE acts SET status = 'approved', ended_at = ?2, values_json = '{}' WHERE id = ?1", params![wish.id, now]).map(drop)
            }
            Record::Root(row) => row.write(tx).map(drop),
        }
    }

    fn is_kept(&self, conn: &Connection) -> Result<bool, rusqlite::Error> {
        match self {
            Record::Wish { wish, .. } => conn.query_row("SELECT status = 'approved' FROM acts WHERE id = ?1", [wish.id], |r| r.get(0)),
            Record::Root(row) => row.is_there(conn),
        }
    }

    /// The change was not made.
    fn failed(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        match self {
            Record::Wish { wish, now, .. } => end(conn, wish.id, Status::Failed, *now),
            // Nothing waits: whoever is there reads that nothing was done.
            Record::Root(_) => Ok(()),
        }
    }
}

/// The change goes, the used proof stays, and the wish is `failed`.
fn take_back(tx: Transaction, record: &Record) -> Result<(), rusqlite::Error> {
    tx.execute_batch("ROLLBACK TO act; RELEASE act")?;
    record.failed(&tx)?;
    tx.commit()
}

/// What the person sends with "yes".
pub struct Sent {
    /// The digest that came with the text.
    pub digest: String,
    pub word: String,
    pub proof: Proof,
    pub secrets: Secrets,
}

fn digest_of(all: Value) -> Result<[u8; 48], Stop> {
    let bytes = jcs::canonicalize(&jcs::with_large_numbers_as_text(all)).map_err(|e| Stop::Failed(e.to_string()))?;
    Ok(sha384(&bytes))
}

/// The paragraphs as one text.
fn joined(lines: &[Line]) -> Line {
    let join = |of: fn(&Line) -> &str| lines.iter().map(of).collect::<Vec<_>>().join("\n\n");
    Line { en: join(|l| &l.en), pl: join(|l| &l.pl) }
}

fn stopped(s: Stop) -> No {
    match s {
        Stop::Impossible(why) => No::Impossible(why),
        Stop::Failed(e) => No::Failed(e),
    }
}

/// The change is committed: whatever happens here, it stays done.
fn run(at_once: AtOnce, conn: &Connection, act: &str) {
    if catch_unwind(AssertUnwindSafe(|| at_once(conn))).is_err() {
        tracing::error!(pl = format!("{act}: wykonane, ale to, co miało nastąpić od razu, zakończyło się paniką"), "{act}: done, but what should follow at once panicked");
    }
}

/// Who a line is about.
pub fn by(person: i64) -> Entry {
    Entry { by: Asker::Person(person).by(), ..Entry::default() }
}

fn entry(d: &Doing, log: &Logbook) -> Entry {
    let mut foreign = Foreign::default();
    for (key, words) in &d.snapshot.named.words {
        foreign = log.foreign(foreign, *key, words);
    }
    if let Record::Root(root::Row { origin: root::Origin { sudo: Some(name), .. }, .. }) = &d.record {
        foreign = log.foreign(foreign, ForeignKey::Sudo, name);
    }
    Entry { by: d.asked.by.by(), plugin: d.snapshot.named.plugin.clone(), foreign, ..Entry::default() }
}

impl Logbook {
    /// The line before a dangerous act, on disk when this returns. `None`: it
    /// could not be written, or there is no log, so the act must not happen.
    fn act_begun(&self, entry: &Entry, act: &str, factor: Factor, s: &Snapshot, digest: &str) -> Option<Begun> {
        self.begun_with(entry, LogAct::of_word(act)?, factor, &s.named, Digest::parse(digest)?)
    }
}

#[cfg(test)]
mod http_tests;
#[cfg(test)]
mod tests;
