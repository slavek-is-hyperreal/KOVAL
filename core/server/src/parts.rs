//! The administrator's part: for a while a fresh key signs the requests of one
//! person through `koval`, opened with the key of an added computer
//! (`koval_provenance::proof`). It lives in memory, so a restart closes all.
//!
//! A request without a proof is what it was before. One with a proof is right
//! in everything or refused; it never counts as one without.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use koval_provenance::proof::{Act, ActProof, KeyId, Level, Memory, OneTime, Person, Refusal, Request, RequestProof, PUBLIC_KEY_LEN};
use rusqlite::{params, Connection, OptionalExtension as _};

use crate::factors::No;
use crate::logbook::Logbook;
use crate::panel_key::PanelKey;

/// Without use.
pub const IDLE_S: i64 = 15 * 60;
/// However busy.
pub const LONGEST_S: i64 = 8 * 3600;
/// Open parts of one person; one more closes the one that was used longest ago.
const PARTS: usize = 4;
/// Parts that one person can open within a minute: each is a line in the log
/// that is kept for ever.
const OPENINGS: usize = 20;

/// Milliseconds of a clock that nobody can set.
pub type Steady = Arc<dyn Fn() -> i64 + Send + Sync>;

struct Part {
    person: i64,
    client: String,
    /// What it was opened with.
    factor: i64,
    /// Opened with a phone code, through the panel that has this key.
    panel: Option<KeyId>,
    level: Level,
    public_key: Vec<u8>,
    opened: i64,
    used: i64,
}

pub struct Parts {
    open: Mutex<HashMap<KeyId, Part>>,
    /// Proofs that were taken, of requests and of acts: a memory for each
    /// person, so that nobody can fill what others need. Only people with an
    /// added computer, or signed in at the panel, get one.
    proofs: Mutex<HashMap<i64, Arc<Memory>>>,
    /// Empty; those of the people are made from it.
    first: Memory,
    /// When each person opened parts within the last minute.
    openings: Mutex<HashMap<i64, Vec<i64>>>,
    steady: Steady,
    /// No proof was taken after this time; the database knows it too.
    taken_until: Mutex<i64>,
}

/// The time in the database is written so much ahead, so that it is written
/// seldom. So much longer a proof may be waited for after a start.
const AHEAD_S: i64 = 10;

/// Whose request it is, by its token.
#[derive(Clone, Copy)]
pub struct Sender<'a> {
    pub person: i64,
    pub client: &'a str,
}

/// Why a request with a proof, or the opening of a part, is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSigned {
    /// No open part of this person and program has this key.
    Part,
    Proof(Refusal),
}

/// Whose key has signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signed {
    /// An open part.
    Part(PartKey),
    /// The panel itself ([`crate::panel_key`]): a place, and no open part.
    Panel(KeyId),
}

/// The extension of a request that the panel's own key has signed.
#[derive(Debug, Clone, Copy)]
pub struct FromPanel(pub KeyId);

/// A proof of which all is right that can be known before the body is there.
pub struct Begun {
    panel: bool,
    person: i64,
    proof: RequestProof,
    public_key: Vec<u8>,
    level: Level,
}

/// A proof that is right. Its one-time value is not used up yet.
pub struct Right {
    panel: bool,
    person: i64,
    key: KeyId,
    pub level: Level,
    nonce: [u8; 24],
    time: i64,
}

/// The open part this request was signed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartKey {
    pub key: KeyId,
    pub level: Level,
}

/// Keeps a one-time value instead of using it up: the request is counted first.
#[derive(Default)]
struct Later(std::cell::Cell<Option<([u8; 24], i64)>>);

impl OneTime for Later {
    fn take(&self, _: &KeyId, nonce: &[u8; 24], time: i64, _: i64) -> Result<(), Refusal> {
        self.0.set(Some((*nonce, time)));
        Ok(())
    }
}

pub fn level_word(level: Level) -> &'static str {
    match level {
        Level::Full => "full",
        Level::ReadOnly => "read",
    }
}

pub fn level_of(word: &str) -> Option<Level> {
    [Level::Full, Level::ReadOnly].into_iter().find(|l| level_word(*l) == word)
}

impl Parts {
    pub fn started_at(started: i64) -> Parts {
        Parts { open: Default::default(), proofs: Default::default(), first: Memory::new(started), openings: Default::default(), steady: Arc::new(crate::acts::since_boot), taken_until: Mutex::new(started) }
    }

    /// For the server after another start. What the memory of the last one held is
    /// gone; proofs of its time are not taken again, also when the clock was set
    /// back in between.
    pub fn after(conn: &Connection) -> Result<Parts, rusqlite::Error> {
        let last: Option<i64> = conn.query_row("SELECT CAST(value AS INTEGER) FROM server_facts WHERE name = 'proofs_until'", [], |r| r.get(0)).optional()?;
        Ok(Parts::started_at(crate::clock::unix_now().max(last.unwrap_or(0))))
    }

    #[cfg(test)]
    pub fn with_clock(mut self, steady: Steady) -> Parts {
        self.steady = steady;
        self
    }

    /// Before a proof is taken: the next start knows of this time.
    pub fn note_time(&self, conn: &Connection, now: i64) -> Result<(), rusqlite::Error> {
        let mut until = self.taken_until.lock().unwrap_or_else(|e| e.into_inner());
        if now > *until {
            conn.execute("INSERT OR REPLACE INTO server_facts (name, value) VALUES ('proofs_until', ?1)", [(now + AHEAD_S).to_string()])?;
            // Inside a transaction it is not kept yet, and may be taken back:
            // the next one writes it again.
            if conn.is_autocommit() {
                *until = now + AHEAD_S;
            }
        }
        Ok(())
    }

    /// The memory of this person's proofs.
    pub(crate) fn proofs_of(&self, person: i64) -> Arc<Memory> {
        self.proofs.lock().unwrap_or_else(|e| e.into_inner()).entry(person).or_insert_with(|| Arc::new(self.first.for_one())).clone()
    }

    /// Counts an opening; false when there were too many.
    fn may_open(&self, person: i64) -> bool {
        let mut all = self.openings.lock().unwrap_or_else(|e| e.into_inner());
        let now = (self.steady)();
        all.retain(|_, times| {
            times.retain(|t| now - t < 60_000);
            !times.is_empty()
        });
        let times = all.entry(person).or_default();
        if times.len() >= OPENINGS {
            return false;
        }
        times.push(now);
        true
    }

    /// The open ones; what is over goes.
    fn locked(&self) -> MutexGuard<'_, HashMap<KeyId, Part>> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let now = (self.steady)();
        open.retain(|_, p| now - p.used < IDLE_S * 1000 && now - p.opened < LONGEST_S * 1000);
        open
    }

    /// Looks at a proof before the body of its request is read.
    /// `panel`: the panel's key in force.
    pub fn begin(&self, text: &str, of: Sender, panel: Option<&PanelKey>, now: i64) -> Result<Begun, NotSigned> {
        let proof = RequestProof::read(text).map_err(NotSigned::Proof)?;
        if let Some(public_key) = panel.filter(|p| p.id() == proof.key_id()).and_then(PanelKey::public_key) {
            // A token that somebody has taken from another program is no
            // sign-in at the panel.
            if of.client != crate::panel_key::CLIENT {
                return Err(NotSigned::Part);
            }
            proof.is_in_time(now).map_err(NotSigned::Proof)?;
            return Ok(Begun { panel: true, person: of.person, public_key, level: Level::Full, proof });
        }
        let open = self.locked();
        let part = open.get(&proof.key_id()).filter(|p| p.person == of.person && p.client == of.client).ok_or(NotSigned::Part)?;
        proof.is_in_time(now).map_err(NotSigned::Proof)?;
        Ok(Begun { panel: false, person: part.person, public_key: part.public_key.clone(), level: part.level, proof })
    }

    /// Opens a part for `key`. The proof is of an added computer of this person.
    #[allow(clippy::too_many_arguments)]
    pub fn open(&self, conn: &Mutex<Connection>, of: Sender, key: &[u8], level: Level, text: &str, address: &str, log: &Logbook) -> Result<(), No> {
        if key.len() != PUBLIC_KEY_LEN {
            return Err(No::Form("The key is not a public key of ML-DSA-87."));
        }
        let proof = ActProof::read(text).map_err(No::from)?;
        let session = KeyId::of(key);
        let factor = |conn: &Connection| -> Result<Option<(i64, Vec<u8>)>, rusqlite::Error> {
            conn.query_row(
                "SELECT id, public_key FROM factors WHERE key_id = ?1 AND person = ?2 AND kind = 'computer' AND removed_at IS NULL AND address = ?3",
                params![proof.key_id().to_string(), of.person, address],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        };
        let locked = || conn.lock().unwrap_or_else(|e| e.into_inner());
        let now = crate::clock::unix_now();
        let ((issuer, subject), known) = {
            let conn = locked();
            (crate::factors::person(&conn, of.person)?, factor(&conn)?)
        };
        let (factor_id, public_key) = known.ok_or(No::Proof)?;
        // Not under the lock of the database: it takes its time.
        proof.verify(&public_key, &Act::OpenPart { person: Person { issuer: &issuer, subject: &subject }, level, session }, address, now, &*self.proofs_of(of.person))?;
        let used = crate::factors::proof_id(factor_id, text);
        let conn = locked();
        // It may have been removed, or the person blocked, meanwhile.
        let Some((factor, _)) = factor(&conn)? else { return Err(No::Proof) };
        if !crate::db::principal_is_active(&conn, of.person, crate::clock::now())? {
            return Err(No::Proof);
        }
        if !log.may_give() {
            return Err(No::Log);
        }
        if !self.may_open(of.person) {
            return Err(No::Crowded);
        }
        // Before it opens anything; the database keeps it longer than the memory.
        self.note_time(&conn, now)?;
        if conn.execute("INSERT OR IGNORE INTO act_proofs (proof, used_at) VALUES (?1, ?2)", params![used, now])? != 1 {
            return Err(No::Proof);
        }
        conn.execute("UPDATE factors SET used_at = ?2 WHERE id = ?1", params![factor, now])?;
        self.add(of, factor, level, key, None, log);
        Ok(())
    }

    /// Whether a part is open for this key.
    pub fn is_open(&self, key: &KeyId) -> bool {
        self.locked().contains_key(key)
    }

    /// The person has proven themselves: requests that `key` signs count from now on.
    pub(crate) fn add(&self, of: Sender, factor: i64, level: Level, key: &[u8], panel: Option<KeyId>, log: &Logbook) {
        let mut open = self.locked();
        while open.values().filter(|p| p.person == of.person).count() >= PARTS {
            let Some(oldest) = open.iter().filter(|(_, p)| p.person == of.person).min_by_key(|(_, p)| p.used).map(|(k, _)| *k) else { break };
            open.remove(&oldest);
        }
        let steady = (self.steady)();
        open.insert(KeyId::of(key), Part { person: of.person, client: of.client.into(), factor, panel, level, public_key: key.to_vec(), opened: steady, used: steady });
        if let Some(what) = koval_log::event::Ident::new(level_word(level)) {
            log.record(&crate::acts::by(of.person), koval_log::event::Event::PartOpened { grant: factor.max(0) as u64, what });
        }
    }

    /// Uses a right proof up: only if the part is still open and its computer
    /// still added. Before the request is counted, so that one that is sent
    /// again takes nothing from the room of the person's `koval`.
    pub fn take(&self, conn: &Connection, right: &Right, address: &str, now: i64) -> Result<Signed, NotSigned> {
        if right.panel {
            // Another one may have been entered while the body was read.
            if !crate::panel_key::read(conn).is_ok_and(|p| p.is_some_and(|p| p.id() == right.key)) {
                return Err(NotSigned::Part);
            }
            self.use_up(conn, right, now)?;
            return Ok(Signed::Panel(right.key));
        }
        let mut open = self.locked();
        let part = open.get_mut(&right.key).ok_or(NotSigned::Part)?;
        let added = match part.panel {
            None => conn.query_row("SELECT COUNT(*) FROM factors WHERE id = ?1 AND removed_at IS NULL AND address = ?2", params![part.factor, address], |r| r.get::<_, i64>(0)),
            // Another key of the panel ends what was opened through the old one.
            Some(panel) if crate::panel_key::read(conn).is_ok_and(|p| p.is_some_and(|p| p.id() == panel)) => {
                conn.query_row("SELECT COUNT(*) FROM factors WHERE id = ?1 AND removed_at IS NULL AND off_at IS NULL", [part.factor], |r| r.get(0))
            }
            Some(_) => Ok(0),
        };
        if added != Ok(1) {
            open.remove(&right.key);
            return Err(NotSigned::Part);
        }
        self.use_up(conn, right, now)?;
        part.used = (self.steady)();
        Ok(Signed::Part(PartKey { key: right.key, level: right.level }))
    }

    fn use_up(&self, conn: &Connection, right: &Right, now: i64) -> Result<(), NotSigned> {
        self.note_time(conn, now).map_err(|_| NotSigned::Proof(Refusal::Busy))?;
        self.proofs_of(right.person).take(&right.key, &right.nonce, right.time, now).map_err(NotSigned::Proof)
    }

    pub fn close(&self, key: &KeyId) {
        self.locked().remove(key);
    }

    /// Those that were opened with this factor.
    pub fn close_with(&self, factor: i64) {
        self.locked().retain(|_, p| p.factor != factor);
    }

    /// Of an account that is blocked: unblocked, it has none open.
    pub fn close_of(&self, person: i64) {
        self.locked().retain(|_, p| p.person != person);
    }
}

impl Begun {
    pub fn finish(&self, request: &Request, now: i64) -> Result<Right, NotSigned> {
        let later = Later::default();
        let key = self.proof.verify(&self.public_key, self.level, request, now, &later).map_err(NotSigned::Proof)?;
        let (nonce, time) = later.0.get().ok_or(NotSigned::Proof(Refusal::Malformed))?;
        Ok(Right { panel: self.panel, person: self.person, key, level: self.level, nonce, time })
    }
}
