//! What is accepted for a time: one advisory, for one version of one part, in
//! one program. The person who builds gives it for their own builds. When the
//! administrator's own policy is `deny`, only an administrator's counts; theirs
//! holds for everybody who builds the program. Never for a malicious package
//! ([`crate::advisories::check`]).

use crate::advisories::check::Exception;
use crate::advisories::database::{clean, file_id_ok};
use crate::clock;
use rusqlite::{params, Connection, OptionalExtension};
use schema::guard::{GuardAllow, GuardException, GuardProgram};

const MAX_DAYS: i64 = 90;
/// Those of one person that are still in force.
pub const MAX_ACTIVE: i64 = 500;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guard_exceptions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner INTEGER NOT NULL,
            project TEXT NOT NULL,
            package TEXT,
            binary TEXT,
            advisory TEXT NOT NULL,
            component TEXT NOT NULL,
            version TEXT NOT NULL,
            reason TEXT NOT NULL,
            until TEXT NOT NULL,
            made_at TEXT NOT NULL,
            by_admin INTEGER NOT NULL,
            ended_at TEXT,
            FOREIGN KEY(owner) REFERENCES tokens(id)
         );",
    )
}

/// Reads and checks what somebody asks for. The message is for them.
pub fn checked(a: &GuardAllow, by_admin: bool) -> Result<Exception, String> {
    if !file_id_ok(&a.advisory) {
        return Err("guard: the advisory is not an advisory id such as RUSTSEC-2026-0707".to_string());
    }
    if a.advisory.starts_with("MAL-") {
        return Err("guard: a malicious package can never be allowed".to_string());
    }
    let plain = |s: &str| !s.is_empty() && clean(s, 256) == s;
    if !plain(&a.component) || !plain(&a.version) {
        return Err("guard: an exception names one package and one version of it".to_string());
    }
    let reason = a.reason.trim();
    if !(10..=200).contains(&reason.chars().count()) || clean(reason, 200) != reason {
        return Err("guard: an exception needs a reason of 10 to 200 characters, in one line".to_string());
    }
    let until = clock::parse_date(&a.until).ok_or("guard: an exception needs its last day as YYYY-MM-DD")?;
    let days = clock::days_between(clock::today(), until);
    if !(0..=MAX_DAYS).contains(&days) {
        return Err(format!("guard: the last day of an exception is today or at most {MAX_DAYS} days ahead"));
    }
    Ok(Exception { advisory: a.advisory.clone(), component: a.component.clone(), version: a.version.clone(), reason: reason.to_string(), until, by_admin })
}

/// Whether `owner` may have `more` of them.
pub fn room(conn: &Connection, owner: i64, more: usize) -> Result<(), String> {
    let active: i64 = conn
        .query_row("SELECT COUNT(*) FROM guard_exceptions WHERE owner = ?1 AND ended_at IS NULL AND until >= ?2", params![owner, clock::today().to_string()], |r| r.get(0))
        .map_err(|e| format!("Database error: {e}"))?;
    if active + more as i64 > MAX_ACTIVE {
        return Err(format!("guard: at most {MAX_ACTIVE} exceptions at a time"));
    }
    Ok(())
}

/// A line of the event log with the person it belongs to: who did it, or whose
/// program it is about. Without a person only an administrator sees it.
pub(super) fn note(conn: &Connection, kind: &str, who: Option<i64>, job: Option<&str>, what: &str) {
    let done = conn.execute("INSERT INTO log_notes (kind, person, job, what) VALUES (?1, ?2, ?3, ?4)", params![kind, who, job, what]);
    if let Err(e) = done.as_ref().map_err(|e| e.to_string()) {
        // The tests of other things have no such table.
        if !e.contains("no such table") {
            eprintln!("event log: a line could not be noted: {e}\ndziennik zdarzeń: nie udało się zanotować wiersza: {e}");
        }
    }
}

/// Stores one; the same one again only changes its reason and its end.
pub fn add(conn: &Connection, owner: i64, program: &GuardProgram, e: &Exception) -> Result<i64, String> {
    let internal = |e: rusqlite::Error| format!("Database error: {e}");
    room(conn, owner, 1)?;
    let tx = conn.unchecked_transaction().map_err(internal)?;
    tx.execute(
        "UPDATE guard_exceptions SET ended_at = ?9 WHERE ended_at IS NULL AND owner = ?1 AND project = ?2 AND package IS ?3 AND binary IS ?4 AND advisory = ?5 AND component = ?6 AND version = ?7 AND by_admin = ?8",
        params![owner, program.project, program.package, program.binary, e.advisory, e.component, e.version, e.by_admin, clock::now_stored()],
    )
    .map_err(internal)?;
    tx.execute(
        "INSERT INTO guard_exceptions (owner, project, package, binary, advisory, component, version, reason, until, made_at, by_admin) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![owner, program.project, program.package, program.binary, e.advisory, e.component, e.version, e.reason, e.until.to_string(), clock::now_stored(), e.by_admin],
    )
    .map_err(internal)?;
    let id = tx.last_insert_rowid();
    note(&tx, "guard.allowed", Some(owner), None, &id.to_string());
    tx.commit().map_err(internal)?;
    Ok(id)
}

/// Those that hold for what `owner` builds of `program`.
pub fn for_program(conn: &Connection, owner: i64, program: &GuardProgram) -> Result<Vec<Exception>, rusqlite::Error> {
    conn.prepare(
        "SELECT advisory, component, version, reason, until, by_admin FROM guard_exceptions
         WHERE ended_at IS NULL AND project = ?1 AND package IS ?2 AND binary IS ?3 AND (owner = ?4 OR by_admin = 1) ORDER BY by_admin DESC, until DESC, id",
    )?
    .query_map(params![program.project, program.package, program.binary, owner], |r| {
        Ok((r.get::<_, String>(4)?, Exception { advisory: r.get(0)?, component: r.get(1)?, version: r.get(2)?, reason: r.get(3)?, until: clock::today(), by_admin: r.get(5)? }))
    })?
    // A day that cannot be read is no exception.
    .filter_map(|row| row.map(|(day, e)| clock::parse_date(&day).map(|until| Exception { until, ..e })).transpose())
    .collect()
}

/// The exceptions of one person, or of all (`owner` is `None`).
pub fn list(conn: &Connection, owner: Option<i64>) -> Result<Vec<GuardException>, rusqlite::Error> {
    let today = clock::today().to_string();
    conn.prepare(
        "SELECT id, project, package, binary, advisory, component, version, reason, until, made_at, by_admin FROM guard_exceptions
         WHERE ended_at IS NULL AND (?1 IS NULL OR owner = ?1) ORDER BY until DESC, id DESC LIMIT 1000",
    )?
    .query_map([owner], |r| {
        let until: String = r.get(8)?;
        Ok(GuardException {
            id: r.get(0)?,
            program: GuardProgram { project: r.get(1)?, package: r.get(2)?, binary: r.get(3)? },
            advisory: r.get(4)?,
            component: r.get(5)?,
            version: r.get(6)?,
            reason: r.get(7)?,
            active: until >= today,
            until,
            made_at: r.get(9)?,
            by_admin: r.get(10)?,
        })
    })?
    .collect()
}

/// `owner` ends one of their own, or anybody's (`others`). False: there is none.
pub fn end(conn: &Connection, id: i64, owner: i64, others: bool) -> Result<bool, rusqlite::Error> {
    let of: Option<i64> = conn.query_row("SELECT owner FROM guard_exceptions WHERE id = ?1 AND ended_at IS NULL", [id], |r| r.get(0)).optional()?;
    if of.is_none_or(|o| o != owner && !others) {
        return Ok(false);
    }
    let done = conn.execute("UPDATE guard_exceptions SET ended_at = ?2 WHERE id = ?1 AND ended_at IS NULL", params![id, clock::now_stored()])? == 1;
    note(conn, "guard.allow_ended", Some(owner), None, &id.to_string());
    Ok(done)
}
