//! Pairing codes and install passes (`docs/api.md`, "Installing on another
//! computer"). A signed-in person makes a code for one project and ref; the
//! installer on the other computer exchanges it for a pass that may make one
//! build of exactly that and fetch its result.
//!
//! One row of `install_grants` is one code and, after the exchange, its pass.
//! Neither is stored: a code as HMAC-SHA-256 under a key that lives only in
//! this process (40 bits could be found from a plain digest in a stolen
//! database; a restart ends the open codes, which live ten minutes anyway), a
//! pass as SHA-384 (256 random bits; it survives a restart).

use std::collections::{HashMap, VecDeque};
use std::io::Read as _;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256, Sha384};

/// How long a code can be typed.
pub const CODE_TTL_S: i64 = 600;
/// How long a pass lives at most.
pub const PASS_TTL_S: i64 = 3600;
/// What is left of a pass once its job has failed or its result was fetched:
/// the installer still asks for the signature.
pub const AFTER_DOWNLOAD_S: i64 = 900;
/// Codes of one person that can be typed at the same time.
pub const OPEN_CODES: i64 = 5;
/// Passes one person gets within an hour.
pub const PASSES_PER_HOUR: i64 = 10;
/// Every pass starts with this; no other route knows it, so it is refused there.
pub const PASS_PREFIX: &str = "kip_";
/// 32 symbols, without 0, 1, I and O.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 8;
/// Rows older than this are removed.
const KEEP_S: i64 = 30 * 24 * 3600;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS install_grants (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            token_id INTEGER NOT NULL REFERENCES tokens(id),
            project TEXT NOT NULL,
            git_ref TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            made_from TEXT NOT NULL,
            code_hash TEXT,
            code_expires INTEGER NOT NULL,
            used_at INTEGER,
            used_from TEXT,
            pass_hash TEXT,
            pass_expires INTEGER,
            job_id TEXT,
            request_hash TEXT,
            ended_at INTEGER,
            note TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_grants_code ON install_grants(code_hash);
        CREATE INDEX IF NOT EXISTS idx_grants_pass ON install_grants(pass_hash);",
    )
}

/// Bytes from the system's random source.
fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

fn code_key() -> &'static [u8; 32] {
    static KEY: OnceLock<[u8; 32]> = OnceLock::new();
    KEY.get_or_init(|| random().expect("no random source"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a person typed, as the code was made: capitals, without dashes and blanks.
fn typed(code: &str) -> String {
    code.chars().filter(|c| !matches!(c, '-' | ' ')).take(2 * CODE_LEN).collect::<String>().to_ascii_uppercase()
}

fn code_hash(code: &str) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(code_key()).expect("any key length");
    mac.update(typed(code).as_bytes());
    hex(&mac.finalize().into_bytes())
}

pub fn pass_hash(pass: &str) -> String {
    hex(&Sha384::digest(pass.as_bytes()))
}

/// `XXXX-XXXX`. 32 divides 256, so every symbol is as likely as any other.
fn new_code() -> std::io::Result<String> {
    let bytes = random::<CODE_LEN>()?;
    let mut code: String = bytes.iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    code.insert(CODE_LEN / 2, '-');
    Ok(code)
}

#[derive(Debug)]
pub enum Refused {
    /// The one answer to a wrong, used, old or foreign code.
    Code,
    /// The pass is unknown, ended, or its maker may not build any more.
    Pass,
    /// A newer token of the maker had no role to build.
    Role,
    TooMany(&'static str),
    Failed(String),
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Self {
        Refused::Failed(e.to_string())
    }
}

impl From<std::io::Error> for Refused {
    fn from(e: std::io::Error) -> Self {
        Refused::Failed(e.to_string())
    }
}

/// The maker's account must still be active. Their rights were asked for when
/// the code was made; a role to build that is later seen to be gone ends the
/// grant ([`note_build_role`]).
const MAKER_ACTIVE: &str = "EXISTS (SELECT 1 FROM tokens t WHERE t.id = install_grants.token_id AND t.is_active = 1)";

pub struct Made {
    pub id: i64,
    pub code: String,
}

/// A new code of `owner` for `project` at `git_ref`. It ends the owner's
/// earlier code for this project, and a pass for it that never built.
pub fn make(conn: &Connection, owner: i64, project: &str, git_ref: &str, from: &str, now: i64) -> Result<Made, Refused> {
    let tx = conn.unchecked_transaction()?;
    // Looked at under the lock that stores: a code outlives the token it is made with.
    if tx.query_row(&format!("SELECT {ROLE_LOST}"), [owner], |r| r.get(0))? {
        return Err(Refused::Role);
    }
    tx.execute("DELETE FROM install_grants WHERE created_at < ?1", [now - KEEP_S])?;
    tx.execute(
        "UPDATE install_grants SET ended_at = ?3, note = COALESCE(note, 'replaced by a newer code')
         WHERE token_id = ?1 AND project = ?2 AND ended_at IS NULL AND job_id IS NULL",
        params![owner, project, now],
    )?;
    let open: i64 = tx.query_row(
        "SELECT COUNT(*) FROM install_grants WHERE token_id = ?1 AND ended_at IS NULL AND used_at IS NULL AND code_expires > ?2",
        params![owner, now],
        |r| r.get(0),
    )?;
    if open >= OPEN_CODES {
        return Err(Refused::TooMany("five codes of yours are waiting; withdraw one first"));
    }
    let code = new_code()?;
    tx.execute(
        "INSERT INTO install_grants (token_id, project, git_ref, created_at, made_from, code_hash, code_expires)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![owner, project, git_ref, now, from, code_hash(&code), now + CODE_TTL_S],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(Made { id, code })
}

/// Why an exchange was refused, for the maker: written after the answer, so
/// that the answer takes as long for a code that exists as for one that does not.
pub struct Note {
    id: i64,
    text: String,
}

impl Note {
    pub fn write(self, conn: &Connection) -> Result<(), rusqlite::Error> {
        eprintln!("install code {}: {}", self.id, self.text);
        conn.execute("UPDATE install_grants SET note = ?2 WHERE id = ?1", params![self.id, self.text]).map(drop)
    }
}

pub struct Exchanged {
    pub pass: String,
    /// The name of who made the code, cleaned for a terminal.
    pub maker: String,
}

/// Characters that cannot be seen but change how a line looks or compares:
/// controls, line separators, marks of direction, and what Unicode calls
/// default ignorable. The one list for what is shown on somebody else's terminal.
pub fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// A name as it is shown on somebody else's terminal: at most 64 characters,
/// and it says when it was longer.
pub fn clean_name(name: &str) -> String {
    let mut clean = name.strip_prefix("oidc:").unwrap_or(name).chars().filter(|c| !invisible(*c) && !matches!(c, '"' | '\\'));
    let mut out: String = clean.by_ref().take(64).collect();
    if clean.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

/// A text of a build as one printable line, without escape sequences.
pub fn one_line(text: &str) -> String {
    let lines = text.split(['\n', '\r']).map(|l| crate::live::clean_line(l.as_bytes()).chars().filter(|c| !invisible(*c)).collect::<String>());
    lines.filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ")
}

/// Exchanges a code for a pass. One statement turns "unused" into "used", so
/// of two exchanges at once one gets a pass.
pub fn exchange(conn: &Connection, code: &str, project: &str, git_ref: &str, from: &str, now: i64) -> Result<Exchanged, (Refused, Option<Note>)> {
    let hash = code_hash(code);
    let pass = format!("{PASS_PREFIX}{}{}", uuid_hex().map_err(failed)?, uuid_hex().map_err(failed)?);
    let taken: Option<(i64, i64)> = conn
        .query_row(
            &format!(
                "UPDATE install_grants SET used_at = ?4, used_from = ?5, pass_hash = ?6, pass_expires = ?7
                 WHERE code_hash = ?1 AND project = ?2 AND git_ref = ?3 AND used_at IS NULL AND ended_at IS NULL
                   AND code_expires > ?4 AND {MAKER_ACTIVE}
                   AND (SELECT COUNT(*) FROM install_grants o WHERE o.token_id = install_grants.token_id AND o.used_at > ?4 - 3600) < {PASSES_PER_HOUR}
                 RETURNING id, token_id"
            ),
            params![hash, project, git_ref, now, from, pass_hash(&pass), now + PASS_TTL_S],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(failed)?;
    let Some((_, owner)) = taken else {
        return Err(why_not(conn, &hash, project, git_ref, from, now).map_err(failed)?);
    };
    let maker: String = conn.query_row("SELECT name FROM tokens WHERE id = ?1", [owner], |r| r.get(0)).map_err(failed)?;
    Ok(Exchanged { pass, maker: clean_name(&maker) })
}

fn failed<E: Into<Refused>>(e: E) -> (Refused, Option<Note>) {
    (e.into(), None)
}

fn uuid_hex() -> std::io::Result<String> {
    Ok(hex(&random::<16>()?))
}

/// The answer to a refused exchange is the same for every reason; the reason
/// goes to the maker (their list) and to the log.
fn why_not(conn: &Connection, hash: &str, project: &str, git_ref: &str, from: &str, now: i64) -> Result<(Refused, Option<Note>), Refused> {
    type Row = (i64, i64, String, String, Option<i64>, Option<i64>, i64);
    let row: Option<Row> = conn
        .query_row(
            "SELECT id, token_id, project, git_ref, used_at, ended_at, code_expires FROM install_grants WHERE code_hash = ?1",
            [hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?;
    let Some((id, owner, p, g, used, ended, expires)) = row else { return Ok((Refused::Code, None)) };
    let mut busy = false;
    let note = if used.is_some() {
        format!("this code was used again, from {from}: somebody else may have seen it")
    } else if ended.is_some() || expires <= now {
        format!("tried from {from} after it had ended")
    } else if p != project || g != git_ref {
        format!("tried from {from} for another project or ref")
    } else {
        let hour: i64 = conn.query_row("SELECT COUNT(*) FROM install_grants WHERE token_id = ?1 AND used_at > ?2 - 3600", params![owner, now], |r| r.get(0))?;
        busy = hour >= PASSES_PER_HOUR;
        format!("refused from {from}")
    };
    let refused = if busy { Refused::TooMany("ten installations in an hour are the limit; try later") } else { Refused::Code };
    Ok((refused, Some(Note { id, text: note })))
}

/// A pass as a handler sees it.
#[derive(Debug, Clone)]
pub struct Pass {
    pub id: i64,
    pub owner: i64,
    pub project: String,
    pub git_ref: String,
    pub job_id: Option<String>,
    pub request_hash: Option<String>,
}

/// The living pass `raw`; looked up again at every request.
pub fn find(conn: &Connection, raw: &str, now: i64) -> Result<Pass, Refused> {
    conn.query_row(
        &format!(
            "SELECT id, token_id, project, git_ref, job_id, request_hash FROM install_grants
             WHERE pass_hash = ?1 AND ended_at IS NULL AND pass_expires > ?2 AND {MAKER_ACTIVE}"
        ),
        params![pass_hash(raw), now],
        |r| Ok(Pass { id: r.get(0)?, owner: r.get(1)?, project: r.get(2)?, git_ref: r.get(3)?, job_id: r.get(4)?, request_hash: r.get(5)? }),
    )
    .optional()?
    .ok_or(Refused::Pass)
}

/// The one build of a pass. `None` for both takes the binding back.
pub fn bind(conn: &Connection, id: i64, job_id: Option<&str>, request_hash: Option<&str>) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE install_grants SET job_id = ?2, request_hash = ?3 WHERE id = ?1", params![id, job_id, request_hash]).map(drop)
}

/// The job has ended for the installer: a few minutes are left.
pub fn wind_down(conn: &Connection, id: i64, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE install_grants SET pass_expires = MIN(pass_expires, ?2) WHERE id = ?1", params![id, now + AFTER_DOWNLOAD_S]).map(drop)
}

/// Ends everything a principal has open (with a revocation).
pub fn end_all_of(conn: &Connection, owner: i64, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE install_grants SET ended_at = ?2, note = 'the account was blocked' WHERE token_id = ?1 AND ended_at IS NULL",
        params![owner, now],
    )
    .map(drop)
}

/// A stored `iat` is at most this far ahead: a provider whose clock was wrong
/// once must not keep a person from making codes for ever.
pub const IAT_AHEAD_S: i64 = 24 * 3600;

/// True when the newest token seen of a principal had no role to build. Both
/// times are the provider's `iat`, so no clock is compared with another; in the
/// same second the token without the role wins.
const ROLE_LOST: &str = "EXISTS (SELECT 1 FROM tokens t WHERE t.id = ?1 AND IFNULL(t.no_build_iat, -1) >= IFNULL(t.build_iat, 0))";

/// Remembers a sign-in of `owner` with or without the role to build. When the
/// newest token has none, what they had open ends. It is the time of issue
/// that counts, not the order in which tokens are shown, also after a restart.
/// A token without `iat` never proves the role newer, and takes it away as if
/// issued now.
pub fn note_build_role(conn: &Connection, owner: i64, build: bool, iat: Option<u64>, now: i64) -> Result<(), rusqlite::Error> {
    let at = iat.map(|t| i64::try_from(t).unwrap_or(i64::MAX).min(now + IAT_AHEAD_S));
    if build {
        let Some(at) = at else { return Ok(()) };
        return conn.execute("UPDATE tokens SET build_iat = ?2 WHERE id = ?1 AND IFNULL(build_iat, 0) < ?2", params![owner, at]).map(drop);
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("UPDATE tokens SET no_build_iat = ?2 WHERE id = ?1 AND IFNULL(no_build_iat, -1) < ?2", params![owner, at.unwrap_or(now)])?;
    tx.execute(
        &format!(
            "UPDATE install_grants SET ended_at = ?2, note = 'the role to build was taken away'
             WHERE token_id = ?1 AND ended_at IS NULL AND {ROLE_LOST}"
        ),
        params![owner, now],
    )?;
    tx.commit()
}

/// The role file gives the role by itself: no token shows whether it is lost,
/// so what tokens showed before does not count. The first sign-in after the
/// line is gone ends what is open, however old its token is.
pub fn build_role_from_file(conn: &Connection, owner: i64) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE tokens SET build_iat = NULL, no_build_iat = NULL WHERE id = ?1 AND (build_iat IS NOT NULL OR no_build_iat IS NOT NULL)", [owner]).map(drop)
}

/// After a restart no open code can be matched: their key is gone.
pub fn end_open_codes(conn: &Connection, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE install_grants SET ended_at = ?1, note = 'the server was restarted' WHERE used_at IS NULL AND ended_at IS NULL",
        [now],
    )
    .map(drop)
}

/// Withdraws one of the owner's codes or passes. `None`: not theirs, or none.
/// `Some`: the job it made, for the caller to stop.
pub fn withdraw(conn: &Connection, owner: i64, id: i64, now: i64) -> Result<Option<Option<String>>, rusqlite::Error> {
    conn.query_row(
        "UPDATE install_grants SET ended_at = COALESCE(ended_at, ?3), note = 'withdrawn' WHERE id = ?1 AND token_id = ?2 RETURNING job_id",
        params![id, owner, now],
        |r| r.get(0),
    )
    .optional()
}

/// A code or pass in its maker's list.
#[derive(Debug, Serialize)]
pub struct Grant {
    pub id: i64,
    /// `code` (not typed yet), `pass` (in use) or `ended`.
    pub state: &'static str,
    pub project: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub made_at: i64,
    pub made_from: String,
    /// Seconds until the code or the pass ends; 0 when it has.
    pub expires_in: i64,
    pub used_from: Option<String>,
    pub job_id: Option<String>,
    pub note: Option<String>,
}

/// The owner's living codes and passes, and those of the last hour that say
/// why they ended.
pub fn list(conn: &Connection, owner: i64, now: i64) -> Result<Vec<Grant>, rusqlite::Error> {
    let mut q = conn.prepare(
        "SELECT id, project, git_ref, created_at, made_from, used_at, used_from, job_id, note, ended_at, code_expires, pass_expires
         FROM install_grants WHERE token_id = ?1 AND (created_at > ?2 - 3600 OR (ended_at IS NULL AND pass_expires > ?2))
         ORDER BY id DESC LIMIT 50",
    )?;
    let rows = q.query_map(params![owner, now], |r| {
        let used: Option<i64> = r.get(5)?;
        let ended: Option<i64> = r.get(9)?;
        let until: i64 = if used.is_some() { r.get(11)? } else { r.get(10)? };
        let left = if ended.is_some() { 0 } else { (until - now).max(0) };
        Ok(Grant {
            id: r.get(0)?,
            state: match (left, used) {
                (0, _) => "ended",
                (_, None) => "code",
                _ => "pass",
            },
            project: r.get(1)?,
            git_ref: r.get(2)?,
            made_at: r.get(3)?,
            made_from: r.get(4)?,
            expires_in: left,
            used_from: r.get(6)?,
            job_id: r.get(7)?,
            note: r.get(8)?,
        })
    })?;
    rows.collect()
}

/// Wrong codes per address: five a minute. There is deliberately no limit for
/// the whole server, or a stranger could switch pairing off for everybody.
/// What that leaves to chance: 32^8 = 2^40 codes; one address gets 50 tries
/// in a code's ten minutes; with L codes open, A addresses hit one with
/// probability A * 50 * L / 2^40 (10 000 addresses and 10 codes: 5 in a
/// million, and the project and ref have to be right too).
pub const WRONG_PER_MINUTE: u32 = 5;
const MINUTE: Duration = Duration::from_secs(60);
const ADDRESSES: usize = 4096;

pub struct Throttle {
    /// What is tried here, for the log.
    what: &'static str,
    wrong: Mutex<HashMap<IpAddr, (Instant, u32)>>,
    logged: Mutex<Option<(Instant, u64)>>,
}

/// IPv4 as it is, IPv6 by its /64 (one host usually has a whole /64).
fn of(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

impl Throttle {
    pub fn named(what: &'static str) -> Throttle {
        Throttle { what, wrong: Default::default(), logged: Default::default() }
    }

    /// Whether a code from this address is looked at.
    pub fn allowed(&self, ip: IpAddr, now: Instant) -> bool {
        let table = self.wrong.lock().unwrap_or_else(|e| e.into_inner());
        !table.get(&of(ip)).is_some_and(|(start, n)| now.saturating_duration_since(*start) < MINUTE && *n >= WRONG_PER_MINUTE)
    }

    pub fn wrong(&self, ip: IpAddr, now: Instant) {
        let mut table = self.wrong.lock().unwrap_or_else(|e| e.into_inner());
        if !table.contains_key(&of(ip)) && table.len() >= ADDRESSES {
            table.retain(|_, (start, _)| now.saturating_duration_since(*start) < MINUTE);
            if table.len() >= ADDRESSES {
                if let Some(oldest) = table.iter().min_by_key(|(_, (start, _))| *start).map(|(a, _)| *a) {
                    table.remove(&oldest);
                }
            }
        }
        let e = table.entry(of(ip)).or_insert((now, 0));
        if now.saturating_duration_since(e.0) >= MINUTE {
            *e = (now, 0);
        }
        e.1 = e.1.saturating_add(1);
        // One line a minute, however many there are.
        let mut logged = self.logged.lock().unwrap_or_else(|e| e.into_inner());
        match &mut *logged {
            Some((since, n)) if now.saturating_duration_since(*since) < MINUTE => *n += 1,
            other => {
                let before = other.map(|(_, n)| n).unwrap_or(0);
                eprintln!("{}: wrong tries (in the minute before: {before})", self.what);
                *other = Some((now, 1));
            }
        }
    }
}

/// The requests of each pass in the last minute, status polls apart. A pass
/// has a count of its own, so whoever holds it cannot use up the requests of
/// its maker, who must be able to withdraw it. In memory: a restart begins a
/// new minute. Only living passes are counted, so the table is small.
#[derive(Default)]
pub struct PassRequests(Mutex<HashMap<(i64, bool), VecDeque<Instant>>>);

impl PassRequests {
    /// Counts one request; false when `limit` were answered in the last minute.
    pub fn allowed(&self, pass: i64, poll: bool, limit: usize, now: Instant) -> bool {
        let recent = |t: &Instant| now.saturating_duration_since(*t) < MINUTE;
        let mut table = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !table.contains_key(&(pass, poll)) {
            table.retain(|_, times| times.back().is_some_and(recent));
        }
        let times = table.entry((pass, poll)).or_default();
        while times.front().is_some_and(|t| !recent(t)) {
            times.pop_front();
        }
        if times.len() >= limit {
            return false;
        }
        times.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const P: &str = "https://example.com/p";

    #[test]
    fn each_pass_has_its_own_minute() {
        let r = PassRequests::default();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert!(r.allowed(1, false, 2, at(0)) && r.allowed(1, false, 2, at(30)));
        assert!(!r.allowed(1, false, 2, at(59)));
        assert!(r.allowed(1, true, 2, at(59)) && r.allowed(2, false, 2, at(59)));
        assert!(r.allowed(1, false, 2, at(61)), "the first one is a minute old");
        assert!(!r.allowed(1, false, 2, at(62)));
        assert!(r.allowed(3, false, 2, at(200)));
        assert_eq!(r.0.lock().unwrap().len(), 1, "old passes are forgotten");
    }

    /// The time of issue decides, and a restart forgets nothing.
    #[test]
    fn an_older_sign_in_makes_no_code_after_a_newer_one_without_the_role() {
        let file = std::env::temp_dir().join(format!("koval_role_{}.db", uuid::Uuid::new_v4()));
        let now = 1_000_000;
        let open = || db::init_db(&file).unwrap();
        let conn = open();
        let id = db::upsert_principal(&conn, "i", "s", db::KIND_PERSON, "oidc:s", "t").unwrap().0.id;
        let living = |conn: &Connection| -> i64 { conn.query_row("SELECT COUNT(*) FROM install_grants WHERE ended_at IS NULL", [], |r| r.get(0)).unwrap() };
        let make = |conn: &Connection| make(conn, id, P, "main", "x", now).map(|m| m.id);

        note_build_role(&conn, id, true, Some(100), now).unwrap();
        make(&conn).unwrap();
        // An older token without the role takes nothing away.
        note_build_role(&conn, id, false, Some(50), now).unwrap();
        assert_eq!(living(&conn), 1);
        make(&conn).unwrap();
        // A newer one does, and the older one with the role changes nothing.
        note_build_role(&conn, id, false, Some(200), now).unwrap();
        assert_eq!(living(&conn), 0);
        drop(conn);
        let conn = open();
        for iat in [Some(100), Some(200), None] {
            note_build_role(&conn, id, true, iat, now).unwrap();
            assert!(matches!(make(&conn), Err(Refused::Role)), "{iat:?}");
        }
        // The role is given back: a token issued later shows it.
        note_build_role(&conn, id, true, Some(201), now).unwrap();
        make(&conn).unwrap();
        // A token without a time counts as issued now.
        note_build_role(&conn, id, false, None, now).unwrap();
        assert_eq!(living(&conn), 0);
        // A time far ahead does not shut a person out for ever.
        note_build_role(&conn, id, false, Some(u64::MAX), now).unwrap();
        let later = now + IAT_AHEAD_S + 1;
        note_build_role(&conn, id, true, Some(later as u64), later).unwrap();
        make(&conn).unwrap();
        std::fs::remove_file(&file).unwrap();
    }
}
