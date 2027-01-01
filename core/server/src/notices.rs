//! Notices: each administrator decides for each reason how they are told: at
//! once, in the daily summary, only in the panel and `koval`, or never
//! (`docs/notices.md`). Nobody sets them for somebody else.
//!
//! What happened is noted by triggers of the database, in the transaction that
//! does it, so that no path of the code can forget it; what the database does
//! not see comes through [`note`]. One thread hands the notes out
//! ([`tick`]) and writes letters into the queue of `crate::mail`. No request
//! and no build waits for it, nor for the mail server.
//!
//! Events of one reason for one person are one heap: it counts them and keeps
//! the first lines. A letter takes the heap; the next one begins a new heap.

use crate::mail::{self, Letter, Mailer};
use koval_lang::{text, Lang, Text};
use rusqlite::{params, Connection, OptionalExtension as _};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MINUTE_S: i64 = 60;
const HOUR_S: i64 = 3600;
const DAY_S: i64 = 24 * HOUR_S;
/// "At once" waits so long, so that what comes together is one letter.
pub const GATHER_S: i64 = MINUTE_S;
/// Between two letters about the same reason to one person.
pub const APART_S: i64 = 15 * MINUTE_S;
/// Letters a day to one person, but for reasons without a limit.
pub const A_DAY: i64 = 20;
/// The daily summary goes out after this hour, UTC.
const SUMMARY_AT_S: i64 = 6 * HOUR_S;
/// Lines that a heap keeps; the others are counted.
const LINES: usize = 20;
/// Notes handed out while the database is held.
const BATCH: i64 = 200;
const KEEP_S: i64 = 90 * DAY_S;
/// The administrators' common mailbox (`KOVAL_MAIL_TO`), as if it were a person.
const MAILBOX: i64 = 0;
/// Different programs and job logs of others within an hour; more are told.
pub const MUCH: usize = 50;
/// What was in order for less than this is the same trouble, not a new one: a
/// disk that is full to the limit comes and goes.
const CALM_S: i64 = HOUR_S;
/// Refused sign-ins within an hour that are many.
pub const MANY_REFUSED: u64 = 100;

/// Each tells more than the one before, or sooner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Way {
    Never,
    Panel,
    Daily,
    Now,
}

impl Way {
    pub const ALL: [Way; 4] = [Way::Now, Way::Daily, Way::Panel, Way::Never];

    pub fn word(self) -> &'static str {
        match self {
            Way::Now => "now",
            Way::Daily => "daily",
            Way::Panel => "panel",
            Way::Never => "never",
        }
    }

    fn mails(self) -> bool {
        matches!(self, Way::Now | Way::Daily)
    }
}

/// What a person has set for a reason, or its first setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Way(Way),
    /// Of `access` alone: at once for whoever made the invitation, in the
    /// summary for the others.
    Invited,
}

impl Choice {
    pub fn word(self) -> &'static str {
        match self {
            Choice::Way(w) => w.word(),
            Choice::Invited => "invited",
        }
    }

    pub fn of(reason: &Reason, word: &str) -> Option<Choice> {
        let all = Way::ALL.into_iter().map(Choice::Way).chain((reason.first == Choice::Invited).then_some(Choice::Invited));
        all.into_iter().find(|c| c.word() == word)
    }

    /// More is told, or sooner, the higher it is.
    fn rank(self) -> u8 {
        match self {
            Choice::Way(Way::Never) => 0,
            Choice::Way(Way::Panel) => 1,
            Choice::Way(Way::Daily) => 2,
            Choice::Invited => 3,
            Choice::Way(Way::Now) => 4,
        }
    }

    fn way(self, invited: bool) -> Way {
        match self {
            Choice::Way(w) => w,
            Choice::Invited if invited => Way::Now,
            Choice::Invited => Way::Daily,
        }
    }

    pub fn text(self) -> Text {
        match self {
            Choice::Way(Way::Now) => text!("at once, by mail"),
            Choice::Way(Way::Daily) => text!("in the daily summary"),
            Choice::Way(Way::Panel) => text!("only in the panel and in koval"),
            Choice::Way(Way::Never) => text!("never"),
            Choice::Invited => text!("at once for my own invitations, the others in the daily summary"),
        }
    }
}

/// One line of the table that the owner decided (`docs/notices.md`).
pub struct Reason {
    pub word: &'static str,
    pub first: Choice,
    /// No limit a day holds it back.
    unlimited: bool,
}

impl Reason {
    /// To get less of it, or later, is the dangerous act `notice.lower`.
    pub fn is_at_once(&self) -> bool {
        matches!(self.first, Choice::Way(Way::Now) | Choice::Invited)
    }

    pub fn text(&self) -> Text {
        match self.word {
            "acts" => text!("A dangerous act was done"),
            "guard" => text!("Known vulnerability in what the server runs"),
            "server" => text!("The server cannot work as it should"),
            "factors" => text!("A second factor or an administrator changed"),
            "reading" => text!("An administrator reads much of others"),
            "access" => text!("Somebody asks for access"),
            "disowned" => text!("Somebody did not ask for an act"),
            "refused" => text!("Many refused sign-ins"),
            "waiting" => text!("A plugin waits for consent"),
            "activity" => text!("Builds, sign-ins and downloads of others"),
            _ => text!("Your notices were changed"),
        }
    }
}

const fn reason(word: &'static str, first: Way, unlimited: bool) -> Reason {
    Reason { word, first: Choice::Way(first), unlimited }
}

pub const REASONS: [Reason; 10] = [
    reason("acts", Way::Now, true),
    reason("guard", Way::Now, true),
    reason("server", Way::Now, true),
    reason("factors", Way::Now, true),
    reason("reading", Way::Now, true),
    Reason { word: "access", first: Choice::Invited, unlimited: false },
    reason("disowned", Way::Now, true),
    reason("refused", Way::Daily, false),
    reason("waiting", Way::Panel, false),
    reason("activity", Way::Never, false),
];

/// A change of the settings themselves; nobody sets these. Of a reason that is
/// told at once at first no limit holds it back: first comes a flood of other
/// letters, and then the change that nobody hears of.
const CHANGED: Reason = reason("choices", Way::Now, false);
const CHANGED_AT_ONCE: Reason = reason("choices_at_once", Way::Now, true);

pub fn find(word: &str) -> Option<&'static Reason> {
    REASONS.iter().find(|r| r.word == word)
}

/// Also those that nobody sets.
fn any(word: &str) -> &'static Reason {
    if word == CHANGED_AT_ONCE.word { &CHANGED_AT_ONCE } else { find(word).unwrap_or(&CHANGED) }
}

/// The last of all migrations: its triggers name tables of others.
pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS notice_choices (
            person INTEGER NOT NULL REFERENCES tokens(id),
            reason TEXT NOT NULL,
            way TEXT NOT NULL,
            PRIMARY KEY (person, reason)
        );
        CREATE TABLE IF NOT EXISTS notice_people (person INTEGER PRIMARY KEY REFERENCES tokens(id), address TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS notice_inbox (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            person INTEGER,
            num INTEGER,
            what TEXT,
            mark TEXT UNIQUE
        );
        CREATE TABLE IF NOT EXISTS notices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            person INTEGER NOT NULL,
            reason TEXT NOT NULL,
            way TEXT NOT NULL,
            mail INTEGER NOT NULL CHECK (mail IN (0, 1)),
            count INTEGER NOT NULL,
            lines TEXT NOT NULL,
            first_at INTEGER NOT NULL,
            last_at INTEGER NOT NULL,
            mailed_at INTEGER,
            letter TEXT,
            seen_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_notices_person ON notices(person, reason);
        CREATE INDEX IF NOT EXISTS idx_notices_mail ON notices(way) WHERE mail = 1 AND mailed_at IS NULL;
        CREATE TABLE IF NOT EXISTS notice_mails (person INTEGER NOT NULL, reason TEXT NOT NULL, limited INTEGER NOT NULL, at INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS idx_notice_mails ON notice_mails(person, at);
        CREATE TABLE IF NOT EXISTS notice_acts_seen (
            act INTEGER NOT NULL REFERENCES acts(id),
            person INTEGER NOT NULL REFERENCES tokens(id),
            PRIMARY KEY (act, person)
        ) WITHOUT ROWID;
        INSERT OR IGNORE INTO server_facts (name, value) SELECT 'notices_from', IFNULL(MAX(id), 0) FROM acts;",
    )?;
    let trigger = |name: &str, on: &str, when: &str, kind: &str, person: &str, num: &str, what: &str, mark: &str| {
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS {name};
             CREATE TRIGGER {name} AFTER {on} {when} BEGIN
               INSERT OR IGNORE INTO notice_inbox (kind, person, num, what, mark) VALUES ('{kind}', {person}, {num}, {what}, {mark});
             END;"
        ))
    };
    trigger("notice_act", "UPDATE OF status ON acts", "WHEN NEW.status = 'approved' AND OLD.status <> 'approved'", "act", "NEW.person", "NEW.id", "NULL", "NULL")?;
    // One statement ends all wishes of the program.
    trigger("notice_disowned", "UPDATE OF disowned ON acts", "WHEN NEW.disowned = 1 AND OLD.disowned = 0", "disowned", "NEW.person", "NEW.id", "NEW.client", "'disowned ' || NEW.person || ' ' || NEW.ended_at || ' ' || NEW.client")?;
    trigger("notice_root", "INSERT ON root_acts", "", "root", "NULL", "NEW.id", "NULL", "NULL")?;
    trigger("notice_factor_added", "INSERT ON factors", "", "factor.added", "NEW.person", "NEW.id", "NEW.kind", "NULL")?;
    trigger("notice_factor_removed", "UPDATE OF removed_at ON factors", "WHEN OLD.removed_at IS NULL AND NEW.removed_at IS NOT NULL", "factor.removed", "NEW.person", "NEW.id", "NEW.kind", "NULL")?;
    trigger("notice_factor_off", "UPDATE OF off_at ON factors", "WHEN OLD.off_at IS NULL AND NEW.off_at IS NOT NULL", "factor.off", "NEW.person", "NEW.id", "NEW.kind", "NULL")?;
    trigger("notice_blocked", "UPDATE OF is_active ON tokens", "WHEN OLD.is_active = 1 AND NEW.is_active = 0 AND EXISTS (SELECT 1 FROM act_people WHERE person = NEW.id AND admin = 1)", "blocked", "NEW.id", "NULL", "NULL", "NULL")?;
    trigger("notice_guard", "INSERT ON guard_server", "", "guard", "NULL", "NULL", "NEW.component || ' ' || NEW.version || ' ' || NEW.advisory", "NULL")?;
    trigger("notice_access", "INSERT ON access_requests", "", "access", "NEW.invited_by", "NEW.id", "NULL", "NULL")?;
    trigger("notice_plugin", "INSERT ON plugins", "WHEN NEW.state = 'waiting'", "plugin", "NULL", "NULL", "NEW.id || ' ' || NEW.version", "NULL")?;
    // Thousands of builds leave nothing here as long as nobody wants to hear of them.
    trigger(
        "notice_build",
        "UPDATE OF status ON jobs",
        "WHEN NEW.status IN ('done', 'failed') AND OLD.status <> NEW.status AND EXISTS (SELECT 1 FROM notice_choices WHERE reason = 'activity' AND way <> 'never')",
        "build",
        "NEW.token_id",
        "NEW.status = 'done'",
        "NEW.project",
        "NULL",
    )
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What no trigger sees.
pub fn note(conn: &Connection, kind: &str, person: Option<i64>, num: Option<i64>, what: Option<&str>) -> Result<(), rusqlite::Error> {
    conn.execute("INSERT INTO notice_inbox (kind, person, num, what) VALUES (?1, ?2, ?3, ?4)", params![kind, person, num, what]).map(drop)
}

// ---------------------------------------------------------------- settings

/// What this person has set, or the first setting.
pub fn choice(conn: &Connection, person: i64, reason: &Reason) -> Result<Choice, rusqlite::Error> {
    let set: Option<String> = conn.query_row("SELECT way FROM notice_choices WHERE person = ?1 AND reason = ?2", params![person, reason.word], |r| r.get(0)).optional()?;
    Ok(set.and_then(|w| Choice::of(reason, &w)).unwrap_or(reason.first))
}

/// Whether `new` tells less than `old`, or later, of a reason that is told at
/// once at first.
pub fn lowers(reason: &Reason, old: Choice, new: Choice) -> bool {
    reason.is_at_once() && new.rank() < old.rank()
}

/// In the caller's transaction, with the note that tells it in the old way.
pub fn write(tx: &Connection, person: i64, reason: &Reason, old: Choice, new: Choice) -> Result<(), rusqlite::Error> {
    tx.execute("INSERT OR REPLACE INTO notice_choices (person, reason, way) VALUES (?1, ?2, ?3)", params![person, reason.word, new.word()])?;
    note(tx, "choice", Some(person), None, Some(&format!("{} {} {}", reason.word, old.word(), new.word())))
}

/// The address the provider vouches for. It is never typed at KOVAL: a stolen
/// sign-in could lead the notices away. The old address hears of a new one.
/// Only of those who are told something: administrators, and whoever has a
/// second factor here or a code for one. Of the others nothing is kept.
pub fn note_address(conn: &Connection, person: i64, admin: bool, address: Option<&str>, verified: bool) -> Result<(), rusqlite::Error> {
    let old = address_of(conn, person)?;
    let is_told = admin
        || conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM factors WHERE person = ?1 AND removed_at IS NULL)
                 OR EXISTS (SELECT 1 FROM factor_codes c JOIN tokens t ON t.issuer = c.issuer AND t.subject = c.subject WHERE t.id = ?1 AND c.used_at IS NULL AND c.ended_at IS NULL)
                 -- What was just noted is still to be sent there.
                 OR EXISTS (SELECT 1 FROM notice_inbox WHERE person = ?1 AND kind LIKE 'factor.%')
                 OR EXISTS (SELECT 1 FROM notices WHERE person = ?1 AND reason = 'factors' AND mail = 1 AND mailed_at IS NULL)",
            [person],
            |r| r.get(0),
        )?;
    if !is_told {
        if old.is_some() {
            conn.execute("DELETE FROM notice_people WHERE person = ?1", [person])?;
        }
        return Ok(());
    }
    let Some(address) = address.filter(|a| verified && mail::is_address(a)) else { return Ok(()) };
    if old.as_deref() == Some(address) {
        return Ok(());
    }
    conn.execute("INSERT OR REPLACE INTO notice_people (person, address) VALUES (?1, ?2)", params![person, address])?;
    match old {
        Some(old) => note(conn, "address", Some(person), None, Some(&old)),
        None => Ok(()),
    }
}

pub fn address_of(conn: &Connection, person: i64) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row("SELECT address FROM notice_people WHERE person = ?1", [person], |r| r.get(0)).optional()
}

// ---------------------------------------------------------- what is counted

/// What the running server counts for notices; a restart forgets it.
#[derive(Default)]
pub struct Watch {
    /// Per administrator: when they read which content of others.
    read: Mutex<HashMap<i64, Reading>>,
    refused: AtomicU64,
}

#[derive(Default)]
struct Reading {
    what: VecDeque<(Instant, String)>,
    told: Option<Instant>,
}

impl Watch {
    /// A program or a job log of somebody else. True: that was one too many
    /// within an hour, and is told once an hour.
    pub fn has_read(&self, person: i64, what: &str, now: Instant) -> bool {
        const HOUR: Duration = Duration::from_secs(3600);
        let mut all = locked(&self.read);
        let r = all.entry(person).or_default();
        while r.what.front().is_some_and(|(at, _)| now.duration_since(*at) >= HOUR) {
            r.what.pop_front();
        }
        if r.what.iter().any(|(_, w)| w == what) {
            return false;
        }
        r.what.push_back((now, what.to_string()));
        // No more are needed to know that there are too many.
        if r.what.len() > MUCH + 1 {
            r.what.pop_front();
        }
        let tell = r.what.len() > MUCH && r.told.is_none_or(|t| now.duration_since(t) >= HOUR);
        if tell {
            r.told = Some(now);
        }
        tell
    }

    pub fn refused(&self) {
        self.refused.fetch_add(1, Ordering::Relaxed);
    }

    /// Once an hour: how many there were, when that is many.
    fn take_refused(&self) -> Option<u64> {
        Some(self.refused.swap(0, Ordering::Relaxed)).filter(|n| *n >= MANY_REFUSED)
    }
}

/// Whether somebody wants to hear of sign-ins and downloads of others.
pub fn is_activity_wanted(conn: &Connection) -> Result<bool, rusqlite::Error> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM notice_choices WHERE reason = 'activity' AND way <> 'never')", [], |r| r.get(0))
}

/// What is wrong with the server at `at`, in words of [`trouble`]. Told is only
/// what was in order for a while before ([`CALM_S`]).
pub fn note_trouble(conn: &Connection, wrong: &[&str], at: i64) -> Result<(), rusqlite::Error> {
    // For each word since when it is in order again; `None`: it is wrong.
    type Known = std::collections::BTreeMap<String, Option<i64>>;
    let kept: Option<String> = conn.query_row("SELECT value FROM server_facts WHERE name = 'notice_trouble'", [], |r| r.get(0)).optional()?;
    let before: Known = kept.and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default();
    let mut now: Known = before.iter().filter(|(w, _)| !wrong.contains(&w.as_str())).map(|(w, since)| (w.clone(), since.or(Some(at)))).collect();
    now.retain(|_, since| since.is_some_and(|s| (0..CALM_S).contains(&(at - s))));
    let new: Vec<&str> = wrong.iter().copied().filter(|w| before.get(*w).is_none_or(|since| since.is_some_and(|s| !(0..CALM_S).contains(&(at - s))))).collect();
    now.extend(wrong.iter().map(|w| (w.to_string(), None)));
    if now == before {
        return Ok(());
    }
    let tx = crate::acts::begin(conn)?;
    for word in new {
        note(&tx, "server", None, None, Some(word))?;
    }
    tx.execute("INSERT OR REPLACE INTO server_facts (name, value) VALUES ('notice_trouble', ?1)", [serde_json::to_string(&now).unwrap_or_default()])?;
    tx.commit()
}

fn trouble(word: &str) -> Text {
    match word {
        "log" => text!("The event log cannot be written: no new build starts and no right is given."),
        "disk" => text!("The disk is nearly full: soon no build will start."),
        "keys" => text!("There are no signing keys that work: build results are not signed."),
        "languages" => text!("No language can be built: neither a plugin nor an image of the server works."),
        _ => text!("Something is wrong; the server's own messages say what."),
    }
}

// ---------------------------------------------------------- handing out

struct Note {
    id: i64,
    kind: String,
    person: Option<i64>,
    num: Option<i64>,
    what: Option<String>,
}

/// A line of a heap in both languages; `num`: of the request it is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub en: String,
    pub pl: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num: Option<i64>,
}

/// To whom a note goes, and what it says to them.
struct Told {
    reason: &'static Reason,
    count: i64,
    num: Option<i64>,
    /// To the person whom it is about, in their own words; `None`: not to them.
    own: Option<Text>,
    /// To every other administrator, and to the mailbox.
    others: Option<Text>,
    /// Who made the invitation.
    invited_by: Option<i64>,
    /// The way of before, for a change of the settings.
    way: Option<Way>,
}

/// `account 7 "Ada"`, for people.
fn account(conn: &Connection, id: i64) -> Result<String, rusqlite::Error> {
    let name: Option<String> = conn.query_row("SELECT name FROM tokens WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let name = name.unwrap_or_default();
    Ok(format!("{id} {}", mail::quoted_words(name.strip_prefix("oidc:").unwrap_or(&name), 64)))
}

/// What was done, for people; a word that is not here stands as it is.
fn act_words(act: &str) -> Text {
    match act {
        "plugin.authorize" => text!("A plugin was allowed, or its publisher is believed"),
        "plugin.remove" => text!("A plugin was blocked or removed, or its publisher revoked"),
        "plugin.stop" => text!("A plugin was switched off"),
        "policy.write" => text!("The rules for plugins were changed"),
        "rights.grant" => text!("A blocked account got its rights back"),
        "admin.lock" => text!("An administrator was blocked"),
        "account.block" => text!("An account was blocked"),
        "notice.lower" => text!("An administrator gets fewer notices"),
        "key.revoke" => text!("Signing keys were revoked"),
        "break-glass" => text!("An emergency key was made, good without the identity provider"),
        "factor.code" => text!("A one-time code for a second factor was made"),
        "panel.key" => text!("The key of the panel was changed"),
        _ if act.bytes().all(|b| b.is_ascii_lowercase() || matches!(b, b'.' | b'-')) => Text::verbatim(act),
        _ => Text::verbatim(mail::plain_words(act, 64)),
    }
}

fn factor(kind: Option<&str>) -> Text {
    if kind == Some("phone") { text!("phone code") } else { text!("computer") }
}

fn told(conn: &Connection, n: &Note) -> Result<Option<Told>, rusqlite::Error> {
    let of = |word: &str, own: Option<Text>, others: Option<Text>| {
        Some(Told { reason: find(word).unwrap_or(&CHANGED), count: 1, num: None, own, others, invited_by: None, way: None })
    };
    let what = n.what.as_deref().unwrap_or("");
    let who = n.person.map(|p| account(conn, p)).transpose()?.unwrap_or_default();
    Ok(match n.kind.as_str() {
        "act" => {
            let act: Option<(String, Option<String>)> = conn.query_row("SELECT act, word FROM acts WHERE id = ?1", [n.num], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((act, word)) = act else { return Ok(None) };
            // The word is the object's name and four characters of the snapshot.
            let name = word.as_deref().and_then(|w| w.rsplit_once(' ')).map_or("", |w| w.0);
            let name = mail::plain_words(name, 120);
            let what = act_words(&act);
            // Whoever gets fewer notices is told so by the note of the change.
            let own = (act != "notice.lower").then(|| text!("{what}: {name}, approved in YOUR name", what = what.clone(), name = name.as_str()));
            of("acts", own, Some(text!("{what}: {name}, approved by account {who}", what, name = name.as_str(), who)))
        }
        "root" => {
            let act: Option<(String, String)> = conn.query_row("SELECT act, name FROM root_acts WHERE id = ?1", [n.num], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((act, name)) = act else { return Ok(None) };
            of("acts", None, Some(text!("{what}: {name}, by ROOT ON THE SERVER", what = act_words(&act), name = mail::plain_words(&name, 120))))
        }
        "disowned" => {
            let client = mail::quoted_words(what, 64);
            of(
                "disowned",
                Some(text!("You said that you did not ask for an act; it came from the program {client}", client = client.as_str())),
                Some(text!("Account {who} did not ask for an act that the program {client} asked for in their name", who, client = client.as_str())),
            )
        }
        "factor.added" => of("factors", Some(text!("Added as YOUR second factor: {kind}, number {id}", kind = factor(n.what.as_deref()), id = n.num.unwrap_or(0))), None),
        "factor.removed" | "factor.off" => {
            let is_admin: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM act_people WHERE person = ?1 AND admin = 1)", [n.person], |r| r.get(0))?;
            let kind = factor(n.what.as_deref());
            if n.kind == "factor.off" {
                of(
                    "factors",
                    Some(text!("YOUR phone code was switched off after ten wrong ones. If they were not yours, somebody is signed in as you: sign out everywhere at the identity provider")),
                    is_admin.then(|| text!("The phone code of administrator account {who} was switched off after ten wrong ones", who)),
                )
            } else {
                of(
                    "factors",
                    Some(text!("Removed as YOUR second factor: {kind}, number {id}", kind = kind.clone(), id = n.num.unwrap_or(0))),
                    is_admin.then(|| text!("Administrator account {who} has one second factor less: {kind}", who, kind)),
                )
            }
        }
        "blocked" => of("factors", None, Some(text!("Administrator account {who} was blocked", who))),
        "guard" => of("guard", None, Some(Text::verbatim(mail::plain_words(what, 200)))),
        "server" => of("server", None, Some(trouble(what))),
        "reading" => {
            let line = text!("Administrator account {who} has read more than {many} programs and job logs of others within an hour", who = who.as_str(), many = MUCH);
            of("reading", Some(line.clone()), Some(line))
        }
        "refused" => {
            let count = n.num.unwrap_or(0);
            of("refused", None, Some(text!("{count} refused sign-ins within an hour", count))).map(|t| Told { count, ..t })
        }
        "access" => {
            let line = text!("Request for access no. {id}", id = n.num.unwrap_or(0));
            of("access", Some(line.clone()), Some(line)).map(|t| Told { num: n.num, invited_by: n.person, ..t })
        }
        "plugin" => of("waiting", None, Some(text!("Plugin {name} waits for consent", name = mail::plain_words(what, 120)))),
        "build" => {
            let project = mail::quoted_words(what, 100);
            of("activity", None, Some(if n.num == Some(1) { text!("Build done: {project}, account {who}", project, who) } else { text!("Build failed: {project}, account {who}", project, who) }))
        }
        "sign_in" => of("activity", None, Some(text!("Signed in: account {who}", who))),
        "download" => of("activity", None, Some(text!("Downloaded a program: account {who}", who))),
        "choice" => {
            let mut words = what.split(' ');
            let (Some(reason), Some(old), Some(new)) = (words.next().and_then(find), words.next(), words.next()) else { return Ok(None) };
            let (Some(old), Some(new)) = (Choice::of(reason, old), Choice::of(reason, new)) else { return Ok(None) };
            let line = text!("{reason}: from now on {new}, before {old}. If it was not you, somebody is signed in as you", reason = reason.text(), new = new.text(), old = old.text());
            // To get less is a dangerous act in their name too: one letter, and
            // in the way of acts when that is the sooner one.
            let mut way = old.way(true);
            if let (true, Some(acts), Some(person)) = (lowers(reason, old, new) && reason.word != "acts", find("acts"), n.person) {
                way = way.max(choice(conn, person, acts)?.way(true));
            }
            Some(Told { reason: if reason.is_at_once() { &CHANGED_AT_ONCE } else { &CHANGED }, count: 1, num: None, own: Some(line), others: None, invited_by: None, way: Some(way) })
        }
        // A note of a newer server.
        _ => None,
    })
}

struct Recipient {
    id: i64,
    address: Option<String>,
}

fn administrators(conn: &Connection) -> Result<Vec<Recipient>, rusqlite::Error> {
    conn.prepare(
        "SELECT t.id, a.address FROM tokens t JOIN act_people p ON p.person = t.id LEFT JOIN notice_people a ON a.person = t.id
         WHERE p.admin = 1 AND t.is_active = 1 AND t.kind = 'person' ORDER BY t.id",
    )?
    .query_map([], |r| Ok(Recipient { id: r.get(0)?, address: r.get(1)? }))?
    .collect()
}

/// Puts one note onto the heaps of those who want it.
fn hand_out(tx: &Connection, n: &Note, mailer: Option<&Mailer>, now: i64) -> Result<(), rusqlite::Error> {
    if n.kind == "address" {
        return match (mailer, n.person, &n.what) {
            (Some(m), Some(person), Some(old)) => tell_old_address(tx, m, person, old, now),
            _ => Ok(()),
        };
    }
    let Some(t) = told(tx, n)? else { return Ok(()) };
    let people = administrators(tx)?;
    let mut without_address = Vec::new();
    for p in &people {
        let is_own = n.person == Some(p.id);
        // A block, and what is told of builds, is not for whom it is about.
        let Some(line) = (if is_own { &t.own } else { &t.others }) else { continue };
        let way = match t.way {
            Some(way) => way,
            None => choice(tx, p.id, t.reason)?.way(t.invited_by == Some(p.id)),
        };
        if way == Way::Never {
            continue;
        }
        if p.address.is_none() {
            without_address.push(way);
        }
        add(tx, p.id, &t, way, line, mailer.is_some() && p.address.is_some(), now)?;
    }
    // One's own second factor is told also to who is no administrator.
    if let (Some(id), Some(line)) = (n.person.filter(|id| !people.iter().any(|p| p.id == *id)), &t.own) {
        let is_active = tx.query_row("SELECT is_active FROM tokens WHERE id = ?1", [id], |r| r.get(0)).optional()?.unwrap_or(false);
        if is_active && address_of(tx, id)?.is_some() {
            add(tx, id, &t, t.reason.first.way(true), line, mailer.is_some(), now)?;
        }
    }
    match (mailer, to_mailbox(tx, n, &t, people.is_empty(), &without_address)?) {
        (Some(_), Some((way, line))) => add(tx, MAILBOX, &t, way, &line, true, now),
        _ => Ok(()),
    }
}

/// What goes to the administrators' common mailbox, and how: the notices of
/// administrators for whom the provider vouches for no address, in the way of
/// the one who wants it soonest; and of all that concerns everybody while no
/// administrator is known. The one place that decides it: `None` at the start
/// leaves these notices in the panel alone.
fn to_mailbox(conn: &Connection, n: &Note, t: &Told, nobody_known: bool, without_address: &[Way]) -> Result<Option<(Way, Text)>, rusqlite::Error> {
    let way = if nobody_known { t.others.as_ref().map(|_| t.reason.first.way(true)) } else { without_address.iter().copied().max() };
    let Some(way) = way.filter(|w| w.mails()) else { return Ok(None) };
    // "Yours" means nobody there.
    let line = match (&t.others, &t.own) {
        (Some(line), _) => line.clone(),
        (None, Some(line)) => text!("Account {who}: {line}", who = account(conn, n.person.unwrap_or(0))?, line = line.clone()),
        (None, None) => return Ok(None),
    };
    Ok(Some((way, line)))
}

fn add(tx: &Connection, person: i64, t: &Told, way: Way, line: &Text, mail: bool, now: i64) -> Result<(), rusqlite::Error> {
    let mail = mail && way.mails();
    let open: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, lines FROM notices WHERE person = ?1 AND reason = ?2 AND way = ?3 AND mail = ?4 AND CASE mail WHEN 1 THEN mailed_at IS NULL ELSE seen_at IS NULL END ORDER BY id DESC LIMIT 1",
            params![person, t.reason.word, way.word(), mail],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let of = crate::acts::act::Line::from(line.clone());
    let line = Line { en: of.en, pl: of.pl, num: t.num };
    let Some((id, lines)) = open else {
        let lines = serde_json::to_string(&[line]).unwrap_or_default();
        return tx
            .execute(
                "INSERT INTO notices (person, reason, way, mail, count, lines, first_at, last_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![person, t.reason.word, way.word(), mail, t.count, lines, now],
            )
            .map(drop);
    };
    let mut kept: Vec<Line> = serde_json::from_str(&lines).unwrap_or_default();
    if kept.len() < LINES {
        kept.push(line);
    }
    tx.execute("UPDATE notices SET count = count + ?2, lines = ?3, last_at = ?4, seen_at = NULL WHERE id = ?1", params![id, t.count, serde_json::to_string(&kept).unwrap_or(lines), now]).map(drop)
}

/// Hands out what was noted and writes the letters that are due. Call it every
/// few seconds. True: a letter is in the queue; wake the mailer.
pub fn tick(conn: &Mutex<Connection>, mailer: Option<&Mailer>, now: i64) -> Result<bool, rusqlite::Error> {
    loop {
        let conn = locked(conn);
        // Without a write when there is nothing.
        let some: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM notice_inbox)", [], |r| r.get(0))?;
        if !some {
            break;
        }
        let tx = crate::acts::begin(&conn)?;
        let notes: Vec<Note> = tx
            .prepare("SELECT id, kind, person, num, what FROM notice_inbox ORDER BY id LIMIT ?1")?
            .query_map([BATCH], |r| Ok(Note { id: r.get(0)?, kind: r.get(1)?, person: r.get(2)?, num: r.get(3)?, what: r.get(4)? }))?
            .collect::<Result<_, _>>()?;
        for n in &notes {
            hand_out(&tx, n, mailer, now)?;
            tx.execute("DELETE FROM notice_inbox WHERE id = ?1", [n.id])?;
        }
        tx.commit()?;
        if (notes.len() as i64) < BATCH {
            break;
        }
    }
    let conn = locked(conn);
    match mailer {
        Some(m) => post(&conn, m, now),
        None => Ok(false),
    }
}

/// Old rows; call it now and then.
pub fn clean_up(conn: &Connection, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute("DELETE FROM notices WHERE last_at < ?1 AND (mail = 0 OR mailed_at IS NOT NULL)", [now - KEEP_S])?;
    // Those from the future are left over from a clock that was wrong.
    conn.execute("DELETE FROM notice_mails WHERE at < ?1 OR at > ?2", [now - 2 * DAY_S, now + DAY_S]).map(drop)
}

struct Heap {
    id: i64,
    person: i64,
    reason: &'static Reason,
    count: i64,
    lines: Vec<Line>,
}

fn heaps(conn: &Connection, which: &str, p: &[&dyn rusqlite::ToSql]) -> Result<Vec<Heap>, rusqlite::Error> {
    conn.prepare(&format!("SELECT id, person, reason, count, lines FROM notices WHERE mail = 1 AND mailed_at IS NULL AND {which} ORDER BY id"))?
        .query_map(p, |r| {
            let (word, lines): (String, String) = (r.get(2)?, r.get(4)?);
            Ok(Heap { id: r.get(0)?, person: r.get(1)?, reason: any(&word), count: r.get(3)?, lines: serde_json::from_str(&lines).unwrap_or_default() })
        })?
        .collect()
}

/// Of a row of `notices`: its person is blocked, or no administrator any more
/// (their own second factor is told to them all the same).
const GONE: &str = "notices.person <> 0 AND (NOT EXISTS (SELECT 1 FROM tokens t WHERE t.id = notices.person AND t.is_active = 1)
    OR notices.reason <> 'factors' AND NOT EXISTS (SELECT 1 FROM act_people p WHERE p.person = notices.person AND p.admin = 1))";

/// Between a note and its letter lie minutes, up to a day for the summary, and
/// longer while the mail server is silent: what waits for somebody who has no
/// right to it any more is not sent. In the panel it stays theirs.
fn drop_letters_of_the_gone(conn: &Connection) -> Result<(), rusqlite::Error> {
    let heaps = format!("mail = 1 AND mailed_at IS NULL AND ({GONE} OR notices.person <> 0 AND NOT EXISTS (SELECT 1 FROM notice_people a WHERE a.person = notices.person))");
    // Without a write when there is nothing.
    if conn.query_row(&format!("SELECT EXISTS (SELECT 1 FROM notices WHERE {heaps})"), [], |r| r.get(0))? {
        conn.execute(&format!("UPDATE notices SET mail = 0 WHERE {heaps}"), [])?;
    }
    let queued: Vec<i64> = conn
        .prepare(&format!("SELECT o.id FROM mail_outbox o JOIN notices ON notices.id = CAST(substr(o.about, 8) AS INTEGER) WHERE o.state = 'waiting' AND o.about LIKE 'notice:%' AND {GONE}"))?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    queued.into_iter().try_for_each(|id| mail::give_up(conn, id))
}

/// Letters that are due go into the queue.
fn post(conn: &Connection, mailer: &Mailer, now: i64) -> Result<bool, rusqlite::Error> {
    drop_letters_of_the_gone(conn)?;
    // A time in the future is left over from a clock that was wrong.
    let due = heaps(conn, "way = 'now' AND (first_at <= ?1 OR first_at > ?2)", &[&(now - GATHER_S), &now])?;
    let boundary = (now - SUMMARY_AT_S).div_euclid(DAY_S) * DAY_S + SUMMARY_AT_S;
    let daily = heaps(conn, "way = 'daily' AND (first_at < ?1 OR first_at > ?2)", &[&boundary, &now])?;
    if due.is_empty() && daily.is_empty() {
        return Ok(false);
    }
    let tx = crate::acts::begin(conn)?;
    let mut any = false;
    let sent_since = |person: i64, reason: Option<&str>, since: i64| -> Result<i64, rusqlite::Error> {
        tx.query_row(
            "SELECT COUNT(*) FROM notice_mails WHERE person = ?1 AND at > ?2 AND at <= ?3 AND CASE WHEN ?4 IS NULL THEN limited = 1 ELSE reason = ?4 END",
            params![person, since, now, reason],
            |r| r.get(0),
        )
    };
    for h in due {
        if sent_since(h.person, Some(h.reason.word), now - APART_S)? > 0 {
            continue;
        }
        if !h.reason.unlimited && sent_since(h.person, None, now - DAY_S)? >= A_DAY {
            tx.execute("UPDATE notices SET way = 'daily' WHERE id = ?1", [h.id])?;
            continue;
        }
        any |= put(&tx, mailer, h.person, std::slice::from_ref(&h), h.reason.word, now)?;
    }
    let mut people: Vec<i64> = daily.iter().map(|h| h.person).collect();
    people.sort_unstable();
    people.dedup();
    for person in people {
        if tx.query_row("SELECT EXISTS (SELECT 1 FROM notice_mails WHERE person = ?1 AND reason = 'summary' AND at >= ?2 AND at <= ?3)", params![person, boundary, now], |r| r.get(0))? {
            continue;
        }
        let all = heaps(&tx, "way = 'daily' AND person = ?1", &[&person])?;
        any |= put(&tx, mailer, person, &all, "summary", now)?;
    }
    tx.commit()?;
    Ok(any)
}

/// One letter about these heaps. False: the queue has no room now; they stay.
fn put(tx: &Connection, mailer: &Mailer, person: i64, heaps: &[Heap], word: &str, now: i64) -> Result<bool, rusqlite::Error> {
    let settings = mailer.settings();
    let to = if person == MAILBOX { settings.common().to_vec() } else { address_of(tx, person)?.into_iter().collect() };
    let Some(first) = heaps.first().filter(|_| !to.is_empty()) else { return Ok(false) };
    let unlimited = word != "summary" && first.reason.unlimited;
    let letter = if word == "summary" { summary(tx, heaps, settings.lang)? } else { letter(tx, first, settings.lang)? };
    let about = format!("notice:{}", first.id);
    if !mail::enqueue(tx, &to, &about, &letter, unlimited, now)? {
        return Ok(false);
    }
    for h in heaps {
        tx.execute("UPDATE notices SET mailed_at = ?2, letter = ?3 WHERE id = ?1", params![h.id, now, about])?;
    }
    tx.execute("INSERT INTO notice_mails (person, reason, limited, at) VALUES (?1, ?2, ?3, ?4)", params![person, word, !unlimited, now])?;
    Ok(true)
}

fn server(conn: &Connection) -> Result<Text, rusqlite::Error> {
    let address: Option<String> = conn.query_row("SELECT value FROM server_facts WHERE name = 'address'", [], |r| r.get(0)).optional()?;
    let address = address.unwrap_or_default();
    // Without what would make a link of it.
    let name = address.split_once("://").map_or(address.as_str(), |a| a.1);
    Ok(text!("KOVAL server: {name}", name))
}

/// The lines of a heap as a list, and how many more there were.
fn listed(h: &Heap, lang: Lang) -> String {
    let polish = Some(lang) == Lang::find("pl");
    let mut out: Vec<String> = h.lines.iter().map(|l| format!("- {}", if polish { &l.pl } else { &l.en })).collect();
    let more = h.count - h.lines.len() as i64;
    // Refused sign-ins are counted inside one line.
    if more > 0 && h.reason.word != "refused" {
        out.push(text!("- and {more} more", more).show(lang));
    }
    out.join("\n")
}

fn foot() -> [Text; 2] {
    [
        text!("Look at it with koval admin notices, or in the panel. Open the panel yourself: KOVAL never sends a link, and nothing can be approved with a message."),
        text!("What is sent, and when, each administrator sets for themselves: koval admin notices settings"),
    ]
}

/// About one reason. The subject holds fixed words and a number.
fn letter(conn: &Connection, h: &Heap, lang: Lang) -> Result<Letter, rusqlite::Error> {
    // One request is told whole, with the line for the role file.
    if let (1, Some(Line { num: Some(id), .. })) = (h.count, h.lines.first().filter(|_| h.reason.word == "access")) {
        if let Some(letter) = crate::access_request::letter_of(conn, *id, lang)? {
            return Ok(letter);
        }
    }
    let subject = text!("KOVAL: {reason} ({count})", reason = h.reason.text(), count = h.count);
    let [look, set] = foot();
    let parts = [server(conn)?.show(lang), text!("{reason}: {count}", reason = h.reason.text(), count = h.count).show(lang), listed(h, lang), look.show(lang), set.show(lang)];
    Ok(Letter { subject: subject.show(lang), body: parts.join("\n\n") + "\n" })
}

fn summary(conn: &Connection, heaps: &[Heap], lang: Lang) -> Result<Letter, rusqlite::Error> {
    let mut parts = vec![server(conn)?.show(lang)];
    for h in heaps {
        parts.push(format!("{}\n{}", text!("{reason}: {count}", reason = h.reason.text(), count = h.count).show(lang), listed(h, lang)));
    }
    parts.extend(foot().iter().map(|t| t.show(lang)));
    Ok(Letter { subject: text!("KOVAL: daily summary").show(lang), body: parts.join("\n\n") + "\n" })
}

/// Once a day at most, or a provider that changes it back and forth would fill
/// a mailbox. Not urgent: when it changes everybody's, that is a letter for
/// each, and none of them may be before a dangerous act.
fn tell_old_address(tx: &Connection, mailer: &Mailer, person: i64, old: &str, now: i64) -> Result<(), rusqlite::Error> {
    let told: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM notice_mails WHERE person = ?1 AND reason = 'address' AND at > ?2 AND at <= ?3)", params![person, now - DAY_S, now], |r| r.get(0))?;
    if told || !mail::is_address(old) {
        return Ok(());
    }
    let lang = mailer.settings().lang;
    let parts = [
        server(tx)?,
        text!("KOVAL sends the notices for your account to another address from now on, because the identity provider names another one for you. This is the last message to this address."),
        text!("If you have not changed it, somebody else can sign in as you: tell the server's administrator and the one of the identity provider."),
    ];
    let letter = Letter { subject: text!("KOVAL: your address was changed").show(lang), body: parts.iter().map(|p| p.show(lang)).collect::<Vec<_>>().join("\n\n") + "\n" };
    if mail::enqueue(tx, &[old.to_string()], "address", &letter, false, now)? {
        tx.execute("INSERT INTO notice_mails (person, reason, limited, at) VALUES (?1, 'address', 0, ?2)", [person, now])?;
    }
    Ok(())
}

/// Whether the letters about a request for access went out.
pub fn mail_of_request(conn: &Connection, request: i64) -> Result<Option<&'static str>, rusqlite::Error> {
    let heaps: Vec<(bool, Option<String>)> = conn
        .prepare("SELECT mailed_at IS NOT NULL, letter FROM notices WHERE reason = 'access' AND mail = 1 AND EXISTS (SELECT 1 FROM json_each(lines) WHERE json_extract(value, '$.num') = ?1)")?
        .query_map([request], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut worst = None;
    for (mailed, letter) in heaps {
        // The letter itself is forgotten after a month.
        let state = if mailed { mail::state_of(conn, letter.as_deref().unwrap_or(""))?.unwrap_or("sent") } else { "waiting" };
        let rank = |s: &str| ["sent", "waiting", "failed"].iter().position(|w| *w == s);
        if worst.is_none_or(|w| rank(state) > rank(w)) {
            worst = Some(state);
        }
    }
    Ok(worst)
}

// ------------------------------------------------------- in panel and koval

/// Dangerous acts of any administrator that this person has not looked at:
/// also when every notice is off.
const UNSEEN: &str = "status = 'approved' AND id > (SELECT CAST(value AS INTEGER) FROM server_facts WHERE name = 'notices_from')
    AND NOT EXISTS (SELECT 1 FROM notice_acts_seen s WHERE s.act = acts.id AND s.person = ?1)";

pub fn unseen_acts(conn: &Connection, person: i64) -> Result<i64, rusqlite::Error> {
    conn.query_row(&format!("SELECT COUNT(*) FROM acts WHERE {UNSEEN}"), [person], |r| r.get(0))
}

/// Rows of one answer.
pub const LISTED: i64 = 100;

fn time(s: i64) -> String {
    crate::clock::Timestamp::from_second(s).map(crate::clock::stored).unwrap_or_default()
}

/// Everything this person has not looked at, oldest first.
pub fn unseen(conn: &Connection, person: i64) -> Result<serde_json::Value, rusqlite::Error> {
    let acts: Vec<serde_json::Value> = conn
        .prepare(&format!("SELECT id, act, IFNULL(word, ''), person, ended_at, IFNULL(factor, ''), IFNULL(en, ''), IFNULL(pl, '') FROM acts WHERE {UNSEEN} ORDER BY id LIMIT ?2"))?
        .query_map([person, LISTED], |r| {
            let (word, by): (String, i64) = (r.get(2)?, r.get(3)?);
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?, "act": r.get::<_, String>(1)?, "name": word.rsplit_once(' ').map_or("", |w| w.0), "by": by, "mine": by == person,
                "at": time(r.get::<_, Option<i64>>(4)?.unwrap_or(0)), "factor": r.get::<_, String>(5)?, "text": {"en": r.get::<_, String>(6)?, "pl": r.get::<_, String>(7)?},
            }))
        })?
        .collect::<Result<_, _>>()?;
    let notices: Vec<serde_json::Value> = conn
        .prepare("SELECT id, reason, count, lines, first_at, last_at, mailed_at FROM notices WHERE person = ?1 AND seen_at IS NULL ORDER BY id LIMIT ?2")?
        .query_map([person, LISTED], |r| {
            let (word, lines): (String, String) = (r.get(1)?, r.get(3)?);
            let name = crate::acts::act::Line::from(any(&word).text());
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?, "reason": word, "text": name, "count": r.get::<_, i64>(2)?, "lines": serde_json::from_str::<serde_json::Value>(&lines).unwrap_or_default(),
                "first_at": time(r.get(4)?), "last_at": time(r.get(5)?), "mailed_at": r.get::<_, Option<i64>>(6)?.map(time),
            }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(serde_json::json!({"schema": 1, "unseen_acts": unseen_acts(conn, person)?, "acts": acts, "notices": notices}))
}

/// What a person has looked at: the notice, and how many it counted then. One
/// that has grown since stays.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenNotice {
    pub id: i64,
    pub count: i64,
}

/// This person has looked at just these; it counts for nobody else.
pub fn seen(conn: &Connection, person: i64, acts: &[i64], notices: &[SeenNotice], now: i64) -> Result<(), rusqlite::Error> {
    let tx = crate::acts::begin(conn)?;
    for id in acts {
        tx.execute("INSERT OR IGNORE INTO notice_acts_seen (act, person) SELECT id, ?2 FROM acts WHERE id = ?1 AND status = 'approved'", [id, &person])?;
    }
    for n in notices {
        tx.execute("UPDATE notices SET seen_at = ?3 WHERE id = ?1 AND person = ?2 AND count = ?4", [n.id, person, now, n.count])?;
    }
    tx.commit()
}

/// How this person is told, reason by reason.
pub fn settings(conn: &Connection, person: i64, mail_server: bool) -> Result<serde_json::Value, rusqlite::Error> {
    let mut all = Vec::new();
    for r in &REASONS {
        let now = choice(conn, person, r)?;
        all.push(serde_json::json!({
            "reason": r.word, "text": crate::acts::act::Line::from(r.text()), "way": now.word(), "way_text": crate::acts::act::Line::from(now.text()),
            "first": r.first.word(), "at_once": r.is_at_once(),
        }));
    }
    Ok(serde_json::json!({"schema": 1, "mail_server": mail_server, "address": address_of(conn, person)?, "choices": all}))
}

// ---------------------------------------------------------------- the thread

/// What the thread asks about the server itself.
pub struct Probes {
    pub log: crate::logbook::Logbook,
    pub artifacts: std::path::PathBuf,
    pub languages: Box<dyn Fn() -> bool + Send>,
    pub keys: Box<dyn Fn() -> bool + Send>,
}

/// The thread's pause. What is asked of the server costs more: every so many turns.
const PAUSE_S: u64 = 2;
const LOOK: u64 = 30 / PAUSE_S;
const LOOK_LONG: u64 = 300 / PAUSE_S;
const EACH_HOUR: u64 = 3600 / PAUSE_S;

pub fn run(conn: Arc<Mutex<Connection>>, mailer: Option<Arc<Mailer>>, watch: Arc<Watch>, probes: Probes) {
    std::thread::spawn(move || {
        let mut wrong = Vec::new();
        for n in 0u64..=u64::MAX {
            if let Err(e) = turn(n, &conn, mailer.as_deref(), &watch, &probes, &mut wrong, crate::clock::unix_now()) {
                tracing::error!("notices: {e}");
            }
            std::thread::sleep(Duration::from_secs(PAUSE_S));
        }
    });
}

/// One turn of the thread; `wrong`: what the last look found.
fn turn(n: u64, conn: &Mutex<Connection>, mailer: Option<&Mailer>, watch: &Watch, probes: &Probes, wrong: &mut Vec<&'static str>, now: i64) -> Result<(), rusqlite::Error> {
    if n.is_multiple_of(LOOK) {
        let is_long = n.is_multiple_of(LOOK_LONG);
        let limits = crate::room::Limits::from_env();
        let nearly = crate::room::Limits { reserve: limits.reserve.saturating_mul(2), ..limits };
        let is = |word: &'static str, look: bool, bad: &dyn Fn() -> bool| (if look { bad() } else { wrong.contains(&word) }).then_some(word);
        let found: Vec<&'static str> = [
            is("log", true, &|| !probes.log.may_give()),
            is("disk", true, &|| nearly.room(&probes.artifacts, 0).is_err()),
            is("keys", is_long, &|| !(probes.keys)()),
            is("languages", is_long, &|| !(probes.languages)()),
        ]
        .into_iter()
        .flatten()
        .collect();
        note_trouble(&locked(conn), &found, now)?;
        *wrong = found;
    }
    if n > 0 && n.is_multiple_of(EACH_HOUR) {
        if let Some(n) = watch.take_refused() {
            note(&locked(conn), "refused", None, i64::try_from(n).ok(), None)?;
        }
        clean_up(&locked(conn), now)?;
    }
    if tick(conn, mailer, now)? {
        if let Some(m) = mailer {
            m.wake();
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "notices_tests.rs"]
pub(crate) mod tests;
