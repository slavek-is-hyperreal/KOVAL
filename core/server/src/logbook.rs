//! What the server writes into its event log (`docs/log.md`): the one place.
//!
//! Changes of state (jobs, codes, passes, invitations, requests, break-glass,
//! stored results) are noted by triggers of the database, in the transaction
//! that makes them, so that no path of the code can forget its line; the lines
//! are written from these notes, oldest first, and a note goes only when its
//! line is written. What the database does not see (who asked, refusals,
//! sign-ins, keys, the role file, webhooks) is written by the calls here.
//!
//! Lock order: the database, then the log. Never the other way round.

use crate::event_log::{Begun, Config, EventLog};
use koval_log::event::*;
use koval_log::mask::Masker;
use koval_log::Class;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Sign-ins remembered at once; above this they are forgotten and noted again.
const SEEN: usize = 4096;
const LASTING_WARNS: u64 = 1 << 30;
/// Notes written in one go.
const BATCH: i64 = 200;

/// The settings of the log: its folder, rotation and limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub dir: PathBuf,
    pub file_mib: u64,
    /// `refused`, `ordinary`, `address`: room in MiB and days.
    pub room_mib: [u64; 3],
    pub keep_days: [u64; 3],
    pub reserve_mib: u64,
    pub free_mib: u64,
}

impl Settings {
    /// Every number has a safe default; a value that is not a whole number in
    /// its range is refused, never replaced.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let set = |name: &str| get(name).filter(|v| !v.trim().is_empty());
        let number = |name: &str, default: u64, least: u64, most: u64| match set(name) {
            None => Ok(default),
            Some(v) => v.trim().parse::<u64>().ok().filter(|n| (least..=most).contains(n)).ok_or_else(|| {
                format!("koval-server: {name} must be a whole number from {least} to {most}\nkoval-server: {name} musi być liczbą całkowitą od {least} do {most}")
            }),
        };
        let dir = match set("KOVAL_LOG_DIR") {
            Some(d) => PathBuf::from(d),
            None => {
                let db = set("KOVAL_DB").unwrap_or_else(|| "koval.db".to_string());
                Path::new(&db).parent().unwrap_or(Path::new("")).join("log")
            }
        };
        const MIB_MOST: u64 = 1 << 20;
        Ok(Settings {
            dir,
            file_mib: number("KOVAL_LOG_FILE_MIB", 64, 1, 1024)?,
            room_mib: [
                number("KOVAL_LOG_REFUSED_MIB", 512, 16, MIB_MOST)?,
                number("KOVAL_LOG_ORDINARY_MIB", 1024, 16, MIB_MOST)?,
                number("KOVAL_LOG_ADDRESS_MIB", 256, 16, MIB_MOST)?,
            ],
            keep_days: [
                number("KOVAL_LOG_REFUSED_DAYS", 730, 1, 36_500)?,
                number("KOVAL_LOG_ORDINARY_DAYS", 90, 1, 36_500)?,
                number("KOVAL_LOG_ADDRESS_DAYS", 30, 1, 36_500)?,
            ],
            reserve_mib: number("KOVAL_LOG_RESERVE_MIB", 64, 1, 4096)?,
            free_mib: number("KOVAL_LOG_FREE_MIB", 128, 0, MIB_MOST)?,
        })
    }

    pub fn config(&self) -> Config {
        const MIB: u64 = 1 << 20;
        let mut c = Config::new(self.dir.clone());
        c.file_max = self.file_mib * MIB;
        c.room = [None, Some(self.room_mib[0] * MIB), Some(self.room_mib[1] * MIB), Some(self.room_mib[2] * MIB)];
        let days = |i: usize| Some(self.keep_days[i] as i64);
        c.keep_days = [None, days(0), days(1), days(2)];
        // Unknown callers never take more than a quarter of their class.
        c.count_bytes_a_day = c.count_bytes_a_day.min(self.room_mib[2] * MIB / 4 / self.keep_days[2].max(1));
        c.reserve = self.reserve_mib * MIB;
        c.free_floor = self.free_mib * MIB;
        c
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The places of the notes.
fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS log_notes (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            job TEXT,
            person INTEGER,
            num INTEGER,
            what TEXT,
            digest TEXT
        );
        CREATE TABLE IF NOT EXISTS log_seen (what TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS log_pending (target INTEGER NOT NULL, act TEXT NOT NULL, id TEXT NOT NULL, PRIMARY KEY (target, act));
        CREATE TABLE IF NOT EXISTS log_marks (id TEXT PRIMARY KEY);",
    )
}

/// The tables and triggers, also where no server has run yet.
/// One transaction: a server running beside this commits before or after,
/// never between a trigger's end and its new beginning.
pub fn prepare(conn: &Connection) -> Result<(), rusqlite::Error> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    migrate(&tx)?;
    triggers(&tx)?;
    tx.commit()
}

/// Inside the transaction that makes the change of an act: the change and
/// this mark exist together or not at all.
pub fn committed(conn: &Connection, begun: &Option<Begun>) -> Result<(), rusqlite::Error> {
    if let Some(id) = begun.as_ref().and_then(|b| b.id.as_ref()) {
        conn.execute("INSERT OR IGNORE INTO log_marks (id) VALUES (?1)", [id.as_str()])?;
    }
    Ok(())
}

/// Before an act on an account: its change then marks itself (a trigger).
pub fn expect(conn: &Connection, begun: &Option<Begun>) -> Result<(), rusqlite::Error> {
    if let Some(b) = begun {
        if let (Some(id), Some(target)) = (&b.id, b.target) {
            conn.execute("INSERT OR REPLACE INTO log_pending (target, act, id) VALUES (?1, ?2, ?3)", params![target as i64, b.act.word(), id.as_str()])?;
        }
    }
    Ok(())
}

/// The triggers that note changes of state.
fn triggers(conn: &Connection) -> Result<(), rusqlite::Error> {
    let trigger = |name: &str, on: &str, when: &str, kind: &str, job: &str, person: &str, num: &str| {
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS {name};
             CREATE TRIGGER {name} AFTER {on} {when} BEGIN
               INSERT INTO log_notes (kind, job, person, num) VALUES ({kind}, {job}, {person}, {num});
             END;"
        ))
    };
    conn.execute_batch(
        "DROP TRIGGER IF EXISTS log_act_mark;
         CREATE TRIGGER log_act_mark AFTER UPDATE OF is_active ON tokens BEGIN
           INSERT OR IGNORE INTO log_marks (id) SELECT id FROM log_pending
             WHERE target = NEW.id AND act = CASE NEW.is_active WHEN 1 THEN 'rights.grant' ELSE 'account.block' END;
           DELETE FROM log_pending
             WHERE target = NEW.id AND act = CASE NEW.is_active WHEN 1 THEN 'rights.grant' ELSE 'account.block' END;
         END;",
    )?;
    trigger("log_job_made", "INSERT ON jobs", "", "'job.created'", "NEW.id", "NEW.token_id", "NULL")?;
    trigger("log_job_status", "UPDATE OF status ON jobs", "WHEN NEW.status <> OLD.status", "'job.' || NEW.status", "NEW.id", "NEW.token_id", "NULL")?;
    trigger("log_code_made", "INSERT ON install_grants", "", "'code.made'", "NULL", "NEW.token_id", "NEW.id")?;
    trigger("log_pass_given", "UPDATE OF pass_hash ON install_grants", "WHEN OLD.pass_hash IS NULL AND NEW.pass_hash IS NOT NULL", "'pass.given'", "NULL", "NEW.token_id", "NEW.id")?;
    trigger("log_pass_used", "UPDATE OF job_id ON install_grants", "WHEN OLD.job_id IS NULL AND NEW.job_id IS NOT NULL", "'pass.used'", "NEW.job_id", "NEW.token_id", "NEW.id")?;
    trigger("log_code_withdrawn", "UPDATE OF ended_at ON install_grants", "WHEN OLD.ended_at IS NULL AND NEW.note = 'withdrawn'", "'code.withdrawn'", "NULL", "NEW.token_id", "NEW.id")?;
    trigger("log_invitation_made", "INSERT ON access_invitations", "", "'invitation.made'", "NULL", "NEW.made_by", "NEW.id")?;
    trigger("log_invitation_ended", "UPDATE OF ended_at ON access_invitations", "WHEN OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL", "'invitation.withdrawn'", "NULL", "NEW.made_by", "NEW.id")?;
    trigger("log_request_made", "INSERT ON access_requests", "", "'request.made'", "NULL", "NEW.invited_by", "NEW.id")?;
    trigger("log_request_closed", "UPDATE OF closed_at ON access_requests", "WHEN OLD.closed_at IS NULL AND NEW.closed_at IS NOT NULL", "'request.closed'", "NULL", "NULL", "NEW.id")?;
    trigger("log_break_glass", "INSERT ON tokens", "WHEN NEW.kind = 'break_glass'", "'break_glass.made'", "NULL", "NEW.id", "NULL")?;
    trigger("log_fetch", "UPDATE OF resolved_commit ON jobs", "WHEN NEW.resolved_commit IS NOT NULL", "'fetch'", "NEW.id", "NEW.token_id", "NULL")?;
    trigger("log_cache_stored", "INSERT ON user_cache", "", "'cache.stored'", "NEW.job_id", "NEW.token_id", "NULL")?;
    crate::plugins::tables::log_triggers(conn)
}

/// Notes a line for what no trigger sees. A database without the table (a
/// test of something else) is no error.
pub fn note(conn: &Connection, kind: &str, job: Option<&str>, what: Option<&str>, digest: Option<&str>) {
    let done = conn.execute("INSERT INTO log_notes (kind, job, what, digest) VALUES (?1, ?2, ?3, ?4)", params![kind, job, what, digest]);
    if let Err(e) = done {
        if !e.to_string().contains("no such table") {
            tracing::error!(pl = format!("dziennik zdarzeń: nie udało się zanotować wiersza: {e}"), "event log: a line could not be noted: {e}");
        }
    }
}

struct Book {
    /// `None`: it could not be opened; nothing that needs a line starts.
    log: Option<EventLog>,
    /// Its files, for reading; also when it cannot be written.
    dir: PathBuf,
    /// (principal, end of its token) already written as signed in.
    seen: Mutex<HashSet<(i64, Option<u64>)>>,
    healthy: AtomicBool,
    warned: AtomicBool,
    /// One writer of the notes at a time: the ticking thread and the stop.
    draining: Mutex<()>,
    /// Refused sign-ins, for the notices.
    watch: std::sync::OnceLock<Arc<crate::notices::Watch>>,
}

/// The server's event log, or none at all (the tests of other things).
#[derive(Clone, Default)]
pub struct Logbook(Option<Arc<Book>>);

struct Note {
    seq: i64,
    kind: String,
    job: Option<String>,
    person: Option<i64>,
    num: Option<i64>,
    what: Option<String>,
    digest: Option<String>,
}

impl Logbook {
    /// Opens the log, repairs it, gives every act without an ending its end
    /// and installs the triggers. `Err`: another process writes this folder. A
    /// folder that cannot be written is not an error: the server starts, and
    /// starts nothing that needs a line.
    pub fn open(config: Config, conn: &Connection) -> Result<Logbook, String> {
        let book = Logbook::open_for_root(config, conn)?;
        if let Some(version) = Ident::new(env!("CARGO_PKG_VERSION")) {
            book.record(&Entry::default(), Event::ServerStart { version });
        }
        Ok(book)
    }

    /// The same for a command of root while no server runs: no server starts,
    /// so no line says so.
    pub fn open_for_root(config: Config, conn: &Connection) -> Result<Logbook, String> {
        prepare(conn).map_err(|e| e.to_string())?;
        let dir = config.dir.clone();
        let (log, begun) = match EventLog::open(config, Masker::new()) {
            Ok((log, begun)) => (Some(log), begun),
            Err(crate::event_log::LogError::Disk(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                return Err(format!("koval-server: {}: {e}\nkoval-server: {}: inny proces pisze ten dziennik", dir.display(), dir.display()));
            }
            Err(e) => {
                let why = match e {
                    crate::event_log::LogError::Full => "no room".to_string(),
                    crate::event_log::LogError::Disk(e) => e.to_string(),
                };
                let dir = dir.display();
                tracing::error!(
                    pl = format!("koval-server: nie można otworzyć dziennika zdarzeń w {dir} ({why}): żadnych nowych zadań ani nadawania praw, dopóki to nie zostanie naprawione, a serwer uruchomiony ponownie."),
                    "koval-server: the event log in {dir} cannot be opened ({why}): no new job and nothing that gives rights until this is put right and the server is restarted."
                );
                (None, Vec::new())
            }
        };
        let book = Logbook(Some(Arc::new(Book { log, dir, seen: Default::default(), healthy: AtomicBool::new(true), warned: Default::default(), draining: Default::default(), watch: Default::default() })));
        let mut all = true;
        for act in begun {
            all &= book.resolve(conn, act);
        }
        // What has its ending needs no mark any more.
        // Without a log no act was looked at, and every mark is still needed.
        if all && book.log().is_some() {
            let _ = conn.execute_batch("DELETE FROM log_pending; DELETE FROM log_marks;");
        }
        book.learn_secrets();
        Ok(book)
    }

    /// An act a crash left without an ending: the database says whether the
    /// change was made.
    fn resolve(&self, conn: &Connection, begun: Begun) -> bool {
        let mark = begun.id.as_ref().map(|id| conn.query_row("SELECT 1 FROM log_marks WHERE id = ?1", [id.as_str()], |_| Ok(())).optional()).transpose();
        let done = match mark {
            Ok(mark) => mark.flatten().is_some(),
            Err(e) => {
                // Not knowing is no ending: the next start asks again.
                tracing::error!(pl = format!("dziennik zdarzeń: {}: {e}", begun.act.word()), "event log: {}: {e}", begun.act.word());
                return false;
            }
        };
        // What waited for this act is not tried again.
        if let (false, Some(snapshot)) = (done, &begun.sha384) {
            if let Err(e) = crate::acts::not_done(conn, snapshot) {
                // Left without an ending: the next start asks again.
                tracing::error!(pl = format!("dziennik zdarzeń: {}: {e}", begun.act.word()), "event log: {}: {e}", begun.act.word());
                return false;
            }
        }
        self.log().is_some_and(|log| log.finish(&Entry::default(), begun, done))
    }

    fn book(&self) -> Option<&Book> {
        self.0.as_deref()
    }

    fn log(&self) -> Option<&EventLog> {
        self.book()?.log.as_ref()
    }

    /// The folder of the log. Reading it takes no lock ([`koval_log::pages`]).
    pub fn folder(&self) -> Option<&Path> {
        self.book().map(|b| b.dir.as_path())
    }

    /// Whether something that gives rights, or starts a job, may happen now.
    pub fn may_give(&self) -> bool {
        match self.book() {
            None => true,
            Some(book) => book.log.as_ref().is_some_and(|l| l.may_start(Need::Gate)),
        }
    }

    /// One line. False when there is a log and the line did not get into it.
    pub fn record(&self, entry: &Entry, event: Event) -> bool {
        match self.book() {
            None => true,
            Some(book) => book.log.as_ref().is_some_and(|l| l.record(entry, event).is_ok_and(|w| !w.lost)),
        }
    }

    /// Before an act is committed. `Err`: it gives rights and cannot be
    /// written down, so it must not happen.
    #[allow(clippy::result_unit_err)]
    pub fn begun(&self, by: i64, act: Act, target: i64) -> Result<Option<Begun>, ()> {
        let Some(book) = self.book() else { return Ok(None) };
        let Some(log) = &book.log else {
            return if act.need() == Need::Always { Ok(None) } else { Err(()) };
        };
        match log.begun(&person(by), act, Factor::None, None, Some(target as u64), None) {
            Ok(b) => Ok(Some(b)),
            // Taking rights away goes on even when the log cannot be written.
            Err(_) if act.need() == Need::Always => Ok(None),
            Err(_) => Err(()),
        }
    }

    /// [`Logbook::begun`] for an object that has a name and no number.
    #[allow(clippy::result_unit_err)]
    pub fn begun_on(&self, by: &Entry, act: Act, object: Option<Ident>) -> Result<Option<Begun>, ()> {
        let need = act.need();
        let factor = if by.by == By::Root { Factor::Root } else { Factor::None };
        let begun = match self.book() {
            None => return Ok(None),
            Some(book) => book.log.as_ref().and_then(|l| l.begun(by, act, factor, object, None, None).ok()),
        };
        if begun.is_none() && need != Need::Always { Err(()) } else { Ok(begun) }
    }

    /// Somebody asked for a program that a blocked plugin took part in.
    /// `pass`: an install pass, for its own build; its refusal is no act of
    /// the person who made it.
    pub fn blocked_result(&self, by: i64, pass: Option<i64>, others: bool, job: &str, given: bool) {
        let who = if pass.is_some() && !given { Entry::default() } else { person(by) };
        let entry = Entry { job: Uid::parse(job), pass: pass.map(|p| p.max(0) as u64), ..who };
        self.record(&entry, Event::Access { action: Action::ArtifactRead, scope: if others { Scope::All } else { Scope::Own }, allowed: given, role: None, what: Ident::new("accept-blocked") });
    }

    /// The same for an act that a factor approved, with its snapshot. `None`:
    /// not on disk, or there is no log at all; then it must not happen.
    pub fn begun_with(&self, entry: &Entry, act: Act, factor: Factor, named: &crate::acts::act::Named, snapshot: Digest) -> Option<Begun> {
        self.log()?.begun(entry, act, factor, named.object.clone(), named.target, Some((named.count, snapshot))).ok().filter(|b| b.id.is_some())
    }

    /// Adds words of a stranger, masked. Without a log they are left out.
    pub fn foreign(&self, to: Foreign, key: ForeignKey, words: &str) -> Foreign {
        match self.log() {
            Some(log) => to.add(&log.masker(), key, words),
            None => to,
        }
    }

    /// The ending of [`Logbook::begun`]. False when the act has no whole record.
    pub fn finish(&self, by: &Entry, begun: Option<Begun>, done: bool) -> bool {
        match (self.book(), begun) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(book), Some(b)) => book.log.as_ref().is_some_and(|l| l.finish(by, b, done)),
        }
    }

    /// The first request with a token of the provider (or with the break-glass
    /// token since the start) is its sign-in.
    /// True: it was that.
    pub fn signed_in(&self, principal: i64, token_end: Option<u64>, from: IpAddr) -> bool {
        let Some(book) = self.book() else { return false };
        let Some(log) = &book.log else { return false };
        {
            let mut seen = locked(&book.seen);
            if seen.len() >= SEEN {
                seen.clear();
            }
            if !seen.insert((principal, token_end)) {
                return false;
            }
        }
        // Signing in is never refused for the log.
        let _ = log.record_from(&person(principal), Event::SignIn { factor: Factor::None }, from);
        true
    }

    /// A blocked account that came back.
    pub fn sign_refused(&self, principal: i64) {
        self.count_refused();
        self.record(&person(principal), Event::SignRefused { why: Why::Blocked });
    }

    /// A caller without a valid identity: only a number per address.
    pub fn unknown(&self, from: IpAddr) {
        self.count_refused();
        if let Some(log) = self.log() {
            log.unknown_caller(from);
        }
    }

    /// Where refused sign-ins are counted; set once.
    pub fn watched_by(&self, watch: Arc<crate::notices::Watch>) {
        if let Some(book) = self.book() {
            let _ = book.watch.set(watch);
        }
    }

    fn count_refused(&self) {
        if let Some(watch) = self.book().and_then(|b| b.watch.get()) {
            watch.refused();
        }
    }

    pub fn poll(&self) {
        if let Some(log) = self.log() {
            log.status_poll();
        }
    }

    /// A permission decision.
    pub fn access(&self, principal: i64, action: &str, scope: Scope, allowed: bool, job: Option<&str>) {
        if self.book().is_none() {
            return;
        }
        let known = Action::of_word(action);
        let what = if known.is_none() { Ident::new(action) } else { None };
        let entry = Entry { job: job.and_then(Uid::parse), ..person(principal) };
        self.record(&entry, Event::Access { action: known.unwrap_or(Action::Plugin), scope, allowed, role: None, what });
    }

    /// A permission decision about an install pass, by its number. It acts for
    /// `maker`, but only for its own build: `None` is a refusal, which nobody
    /// known has asked for.
    pub fn access_by_pass(&self, pass: i64, maker: Option<i64>, action: &str, job: Option<&str>) {
        let Some(action) = Action::of_word(action) else { return };
        let entry = Entry { pass: Some(pass.max(0) as u64), job: job.and_then(Uid::parse), ..maker.map(person).unwrap_or_default() };
        self.record(&entry, Event::Access { action, scope: Scope::Own, allowed: maker.is_some(), role: None, what: None });
    }

    /// A wrong invitation password, from somebody the provider vouches for.
    pub fn password_wrong(&self, name: Option<&str>, from: IpAddr) {
        let Some(log) = self.log() else { return };
        let foreign = Foreign::default().add(&log.masker(), ForeignKey::Account, name.unwrap_or(""));
        let _ = log.record_from(&Entry { foreign, ..Entry::default() }, Event::PasswordWrong {}, from);
    }

    /// A secret the server knows: masked wherever it would be written.
    pub fn learn(&self, secret: &str) {
        if let Some(log) = self.log() {
            log.learn(secret);
        }
    }

    /// The mail server's password. A person's webhook secrets are masked only
    /// in lines about that person's things, so that nobody can blank out what
    /// stands about others.
    pub fn learn_secrets(&self) {
        if let Some(secret) = crate::messages::learn_secrets() {
            self.learn(&secret);
        }
    }

    /// Webhooks sent since the last look become notes.
    fn webhooks(&self, conn: &Mutex<Connection>) {
        let sent = crate::webhook::sent();
        if sent.is_empty() {
            return;
        }
        let conn = locked(conn);
        for (job, ok, bytes) in sent {
            let kind = if ok { "webhook.ok" } else { "webhook.failed" };
            let _ = conn.execute("INSERT INTO log_notes (kind, job, num) VALUES (?1, ?2, ?3)", params![kind, job, bytes]);
        }
    }

    /// Signing keys that appeared or were revoked since the server last
    /// looked, however it was done.
    pub fn keys(&self, conn: &Mutex<Connection>, dir: &Path) {
        if self.log().is_none() {
            return;
        }
        let Ok(list) = crate::provenance::read_key_list(dir) else { return };
        for key in &list.keys {
            let revoked = list.state(&key.keyid) == Some(koval_provenance::keys::KeyState::Revoked);
            let value = if revoked { "revoked" } else { "made" };
            let at = format!("key:{}", key.keyid);
            let before: Option<String> = locked(conn).query_row("SELECT value FROM log_seen WHERE what = ?1", [&at], |r| r.get(0)).optional().ok().flatten();
            if before.as_deref() == Some(value) {
                continue;
            }
            let hash = key.keyid.rsplit(':').next().unwrap_or("");
            let Some(short) = Ident::new(&format!("sha384:{}", hash.get(..32).unwrap_or(hash))) else { continue };
            let event = if revoked { Event::KeyRevoked { key: short } } else { Event::KeyMade { key: short } };
            // Marked only once it is written, so that it is tried again.
            if self.record(&Entry::default(), event) {
                let _ = locked(conn).execute("INSERT OR REPLACE INTO log_seen (what, value) VALUES (?1, ?2)", params![at, value]);
            }
        }
    }

    /// Writes the lines of the notes, oldest first. A note stays until its
    /// line is written; a crash in between writes the line again. A note that
    /// cannot be written holds back the later ones of its class and kind only:
    /// never another class, and never a line that may use the reserve behind
    /// one that may not.
    pub fn drain(&self, conn: &Mutex<Connection>) {
        let Some(book) = self.book() else { return };
        let Some(log) = &book.log else { return };
        let _one = locked(&book.draining);
        // [class][may use the reserve]
        let mut stuck = [[false; 2]; 4];
        let mut after = 0;
        loop {
            let notes = read_notes(&locked(conn), after).unwrap_or_default();
            let full = notes.len() as i64 == BATCH;
            let mut written = Vec::new();
            for note in notes {
                after = note.seq;
                let line = line_of(&locked(conn), &log.masker(), &note);
                if let Some((entry, event)) = line {
                    let class = event.class().index();
                    let reserve = matches!(event.need(), Need::Reserve | Need::Always);
                    if stuck[class][usize::from(reserve)] {
                        continue;
                    }
                    if log.keep(&entry, &event).is_err() {
                        stuck[class][usize::from(reserve)] = true;
                        // If the reserve could not help, nothing of the class can.
                        stuck[class][0] = true;
                        continue;
                    }
                }
                written.push(note.seq.to_string());
            }
            // One commit for them all: requests and builds wait for the same
            // database.
            if !written.is_empty() && locked(conn).execute(&format!("DELETE FROM log_notes WHERE seq IN ({})", written.join(",")), []).is_err() {
                return;
            }
            if !full {
                return;
            }
        }
    }

    /// Call several times a second: the notes, then what is due.
    pub fn tick(&self, conn: &Mutex<Connection>) {
        let Some(book) = self.book() else { return };
        self.webhooks(conn);
        self.drain(conn);
        if let Some(log) = &book.log {
            log.tick();
            if log.bytes(Class::Lasting) >= LASTING_WARNS && !book.warned.swap(true, Ordering::Relaxed) {
                tracing::warn!(pl = "dziennik zdarzeń: klasa lasting ma ponad 1 GiB i nigdy nie jest usuwana (docs/log.md).", "event log: the class lasting holds more than 1 GiB and is never deleted (docs/log.md).");
            }
        }
        let healthy = self.may_give();
        if book.healthy.swap(healthy, Ordering::Relaxed) != healthy {
            if healthy {
                tracing::info!(pl = "dziennik zdarzeń: znów można go pisać.", "event log: it can be written again.");
            } else {
                tracing::error!(pl = "dziennik zdarzeń: nie można go pisać: żadnych nowych zadań ani nadawania praw (docs/log.md).", "event log: it cannot be written: no new job and nothing that gives rights (docs/log.md).");
            }
        }
    }

    pub fn still_here(&self) {
        if let Some(log) = self.log() {
            let _ = log.still_here();
        }
    }

    /// At a clean stop.
    pub fn stop(&self, conn: &Mutex<Connection>) {
        let Some(log) = self.log() else { return };
        self.webhooks(conn);
        self.drain(conn);
        log.close_with(Ident::new(env!("CARGO_PKG_VERSION")).map(|version| Event::ServerStop { version }));
    }

    /// The end of [`Logbook::open_for_root`]: the notes become lines, and all is
    /// on disk.
    pub fn close_for_root(&self, conn: &Mutex<Connection>) {
        let Some(log) = self.log() else { return };
        self.drain(conn);
        log.close_with(None);
    }

    /// The last line of `class`, for tests and the database.
    #[cfg(test)]
    pub fn head(&self, class: Class) -> Option<koval_log::record::Head> {
        self.log().map(|l| l.head(class))
    }
}

fn person(principal: i64) -> Entry {
    Entry { by: By::Person(principal.max(0) as u64), ..Entry::default() }
}

fn read_notes(conn: &Connection, after: i64) -> Result<Vec<Note>, rusqlite::Error> {
    conn.prepare("SELECT seq, kind, job, person, num, what, digest FROM log_notes WHERE seq > ?2 ORDER BY seq LIMIT ?1")?
        .query_map([BATCH, after], |r| Ok(Note { seq: r.get(0)?, kind: r.get(1)?, job: r.get(2)?, person: r.get(3)?, num: r.get(4)?, what: r.get(5)?, digest: r.get(6)? }))?
        .collect()
}

/// The line a note stands for. On a line about an object `by` is the person
/// it belongs to; who asked stands on the `access` line before it.
fn line_of(conn: &Connection, masker: &Masker, note: &Note) -> Option<(Entry, Event)> {
    let mut entry = note.person.map(person).unwrap_or_default();
    entry.job = note.job.as_deref().and_then(Uid::parse);
    let grant = note.num.unwrap_or(0).max(0) as u64;
    let ident = note.what.as_deref().and_then(Ident::new);
    let digest = note.digest.as_deref().and_then(Digest::parse);
    let event = match note.kind.as_str() {
        "job.created" => {
            let asked: Option<(String, String)> = note.job.as_deref().and_then(|id| {
                conn.query_row("SELECT project, git_ref FROM jobs WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten()
            });
            if let Some((project, git_ref)) = asked {
                let masker = &own_masker(conn, masker, note.person);
                entry.foreign = Foreign::default().add(masker, ForeignKey::Project, &project).add(masker, ForeignKey::Ref, &git_ref);
            }
            Event::JobCreated {}
        }
        "job.building" => Event::JobStarted {},
        "job.done" | "job.failed" => {
            let result = if note.kind == "job.done" { Outcome::Ok } else { Outcome::Failed };
            let (ms, bytes) = note.job.as_deref().map(|id| ended(conn, id)).unwrap_or((0, None));
            Event::JobEnded { result, ms, bytes }
        }
        "job.cancelled" => {
            let why: Option<String> = note.job.as_deref().and_then(|id| {
                conn.query_row("SELECT error_msg FROM jobs WHERE id = ?1", [id], |r| r.get(0)).optional().ok().flatten()
            });
            let blocked = why.as_deref() == Some(crate::worker::OWNER_REVOKED_MSG);
            Event::JobCancelled { why: if blocked { Why::Blocked } else { Why::Other } }
        }
        "code.made" => Event::CodeMade { grant },
        "pass.given" => Event::PassGiven { grant },
        "pass.used" => Event::PassUsed { grant },
        "code.withdrawn" => Event::GrantWithdrawn { grant },
        "invitation.made" => Event::InvitationMade { grant },
        "invitation.withdrawn" => Event::InvitationWithdrawn { grant },
        "request.made" => Event::RequestMade { grant },
        "request.closed" => Event::RequestClosed { grant },
        "break_glass.made" => {
            entry = Entry { by: By::Root, ..Entry::default() };
            Event::BreakGlass {}
        }
        "guard.verdict" => Event::GuardVerdict { verdict: ident? },
        "guard.alert" => Event::GuardAlert { alert: ident? },
        "guard.alert_closed" => Event::GuardAlertClosed { alert: ident? },
        "guard.taken_back" => Event::GuardTakenBack { advisory: ident? },
        "guard.server_alert" => Event::GuardServerAlert { advisory: ident? },
        "guard.allowed" => Event::GuardAllowed { exception: ident? },
        "guard.allow_ended" => Event::GuardAllowEnded { exception: ident? },
        "factor.code" => {
            // Without an administrator it was root.
            if note.person.is_none() {
                entry.by = By::Root;
            }
            Event::FactorCode { grant }
        }
        "factor.code_tried" => Event::FactorCodeTried { grant },
        "factor.code_foreign" => Event::FactorCodeForeign { grant },
        "factor.removed" => Event::FactorRemoved { grant },
        "factor.off" => Event::FactorOff { grant },
        "factor.added" => Event::FactorAdded { grant, what: ident? },
        "account.unblocked" => {
            entry = Entry { by: By::Root, ..Entry::default() };
            Event::AccountUnblocked { target: note.person.unwrap_or(0).max(0) as u64 }
        }
        "cache.stored" => Event::CacheStored { bytes: note.job.as_deref().and_then(|id| ended(conn, id).1), sha384: None },
        "cache.hit" => Event::CacheHit { sha384: digest },
        "fetch" => Event::Fetch { bytes: None },
        "sign" => Event::Sign { key: ident, sha384: digest },
        "webhook.ok" | "webhook.failed" => {
            let result = if note.kind == "webhook.ok" { Outcome::Ok } else { Outcome::Failed };
            Event::Webhook { result, bytes: note.num.unwrap_or(0).max(0) as u64 }
        }
        // Plugins, publishers and their policy.
        kind if kind.starts_with("plugin.") || kind.starts_with("publisher.") => {
            return crate::plugins::tables::log_line(masker, kind, note.person, note.what.as_deref(), note.digest.as_deref());
        }
        // A note of a newer server: left alone would block all others.
        _ => return None,
    };
    Some((entry, event))
}

/// The server's secrets and the webhook secrets of one person.
fn own_masker(conn: &Connection, masker: &Masker, person: Option<i64>) -> Masker {
    let mut own = masker.clone();
    let secrets = conn
        .prepare("SELECT secret FROM webhooks WHERE token_id = ?1 AND is_active = 1")
        .and_then(|mut s| s.query_map([person], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>());
    for secret in secrets.unwrap_or_default() {
        own.learn(&secret);
    }
    own
}

/// (milliseconds from start to end, size of the result).
fn ended(conn: &Connection, id: &str) -> (u64, Option<u64>) {
    let times: Option<(Option<String>, Option<String>)> =
        conn.query_row("SELECT started_at, finished_at FROM jobs WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
    let ms = match times {
        Some((Some(a), Some(b))) => match (crate::clock::parse_stored(&a), crate::clock::parse_stored(&b)) {
            (Some(a), Some(b)) => (b.as_millisecond() - a.as_millisecond()).max(0) as u64,
            _ => 0,
        },
        _ => 0,
    };
    let bytes = conn.query_row("SELECT file_size FROM artifacts WHERE job_id = ?1", [id], |r| r.get::<_, i64>(0)).optional().ok().flatten();
    (ms, bytes.map(|b| b.max(0) as u64))
}

#[cfg(test)]
#[path = "logbook_tests.rs"]
mod tests;
