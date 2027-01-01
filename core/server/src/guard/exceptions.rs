//! What is accepted for a time: one advisory, for one version of one part, in
//! one program. The person who builds gives it for their own builds. When the
//! administrator's own policy is `deny`, only an administrator's counts; theirs
//! holds for everybody who builds the program. Never for a malicious package
//! ([`crate::advisories::check`]).
//!
//! An exception is only as good as the right (`guard.allow`) of the one who gave
//! it: it ends when a sign-in shows that the right is gone, when the account is
//! blocked, when the role file or the identity provider no longer knows the
//! person, and with the end of a break-glass token.

use crate::advisories::check::Exception;
use crate::advisories::database::{clean, file_id_ok};
use crate::clock;
use rusqlite::{params, Connection, OptionalExtension};
use schema::guard::{GuardAllow, GuardException, GuardProgram};
use std::collections::BTreeMap;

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
         );
         CREATE INDEX IF NOT EXISTS idx_guard_exceptions_open ON guard_exceptions(owner) WHERE ended_at IS NULL;",
    )?;
    // The version before kept this table without the column.
    let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('guard_exceptions') WHERE name = 'ended_why'", [], |r| r.get(0))?;
    if !there {
        conn.execute("ALTER TABLE guard_exceptions ADD COLUMN ended_why TEXT", [])?;
    }
    let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('guard_exceptions') WHERE name = 'over'", [], |r| r.get(0))?;
    if !there {
        conn.execute("ALTER TABLE guard_exceptions ADD COLUMN over INTEGER NOT NULL DEFAULT 0", [])?;
    }
    Ok(())
}

/// Why an exception ended before its day, though nobody withdrew it.
pub const RIGHT_LOST: &str = "right_lost";
pub const ACCOUNT_BLOCKED: &str = "account_blocked";
pub const PROVIDER_CHANGED: &str = "provider_changed";
/// Said of a break-glass token whose time is over; never stored.
const TOKEN_OVER: &str = "token_over";
/// So long an exception that ended this way is shown.
const DAYS_SHOWN: i64 = 30;

/// The right as one person has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub own: bool,
    pub all: bool,
}

/// Ends the exceptions of `owner` that are no longer covered by what they hold.
/// Asked at each request: it only writes when there is something to end.
pub fn follow_right(conn: &Connection, owner: i64, held: Held, why: &str) -> Result<(), rusqlite::Error> {
    let ids: Vec<i64> = conn
        .prepare_cached("SELECT id FROM guard_exceptions WHERE owner = ?1 AND ended_at IS NULL AND ((by_admin = 1 AND ?2 = 0) OR (by_admin = 0 AND ?3 = 0))")?
        .query_map(params![owner, held.all, held.own || held.all], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in ids {
        conn.execute("UPDATE guard_exceptions SET ended_at = ?2, ended_why = ?3 WHERE id = ?1", params![id, clock::now_stored(), why])?;
        note(conn, "guard.allow_ended", Some(owner), None, &id.to_string());
    }
    Ok(())
}

/// At the start and when the role file was read again: people who do not sign
/// in any more show no lost role by themselves. `map`: what is in force.
pub fn follow_file(conn: &Connection, map: &crate::rolemap::RoleMap) -> Result<(), rusqlite::Error> {
    use crate::rolemap::Scope;
    let people: Vec<(i64, String, Option<String>, bool)> = conn
        .prepare("SELECT id, subject, newest_rights, IFNULL(admin, 0) FROM tokens LEFT JOIN act_people ON person = id WHERE subject IS NOT NULL AND id IN (SELECT owner FROM guard_exceptions WHERE ended_at IS NULL)")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    for (owner, subject, brought, admin) in people {
        let holds = |scope: Scope| {
            // Of a provider that does not say when a token was made nothing is kept.
            let had = brought.as_deref().is_none_or(|b| b.split(' ').filter_map(|r| r.rsplit_once(':')).any(|(n, s)| n == "guard.allow" && Scope::from_word(s) >= Some(scope)));
            // An administrator has the right also when the line that is kept is of a
            // version that did not know it (`acts::follow_file` has looked).
            admin || map.file_gives(&subject, "guard.allow", scope) || had && map.token_can_give("guard.allow", scope)
        };
        follow_right(conn, owner, Held { own: holds(Scope::Own), all: holds(Scope::All) }, RIGHT_LOST)?;
    }
    Ok(())
}

/// Writes down that a last day, or the time of the token that gave it, is over, so
/// that a clock that goes back does not bring an exception back.
pub fn mark_over(conn: &Connection) -> Result<(), rusqlite::Error> {
    let today = clock::today().to_string();
    let open: Vec<(i64, String, Option<String>)> = conn
        .prepare_cached("SELECT e.id, e.until, t.expires_at FROM guard_exceptions e JOIN tokens t ON t.id = e.owner WHERE e.over = 0 AND e.ended_at IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (id, until, expires_at) in open {
        if until < today || !counts(true, expires_at) {
            conn.execute("UPDATE guard_exceptions SET over = 1 WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

/// Whether an account counts: not blocked, and its token not over.
fn counts(active: bool, expires_at: Option<String>) -> bool {
    active && expires_at.is_none_or(|e| clock::parse_stored(&e).is_some_and(|e| clock::now() < e))
}

/// One that holds today.
pub struct InForce {
    pub id: i64,
    pub owner: i64,
    pub by_admin: bool,
}

/// The exceptions in force today, by program.
pub fn in_force(conn: &Connection) -> Result<BTreeMap<GuardProgram, Vec<InForce>>, rusqlite::Error> {
    let mut out: BTreeMap<GuardProgram, Vec<InForce>> = BTreeMap::new();
    let mut q = conn.prepare_cached(
        "SELECT e.id, e.owner, e.by_admin, e.project, e.package, e.binary, t.is_active, t.expires_at FROM guard_exceptions e JOIN tokens t ON t.id = e.owner
         WHERE e.ended_at IS NULL AND e.over = 0 AND e.until >= ?1 ORDER BY e.id",
    )?;
    let mut rows = q.query([clock::today().to_string()])?;
    while let Some(r) = rows.next()? {
        if counts(r.get(6)?, r.get(7)?) {
            let program = GuardProgram { project: r.get(3)?, package: r.get(4)?, binary: r.get(5)? };
            out.entry(program).or_default().push(InForce { id: r.get(0)?, owner: r.get(1)?, by_admin: r.get(2)? });
        }
    }
    Ok(out)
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
            tracing::error!(pl = format!("dziennik zdarzeń: nie udało się zanotować wiersza: {e}"), "event log: a line could not be noted: {e}");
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
        "SELECT advisory, component, version, reason, until, by_admin, is_active, expires_at FROM guard_exceptions e JOIN tokens t ON t.id = e.owner
         WHERE ended_at IS NULL AND over = 0 AND project = ?1 AND package IS ?2 AND binary IS ?3 AND (owner = ?4 OR by_admin = 1) ORDER BY by_admin DESC, until DESC, e.id",
    )?
    .query_map(params![program.project, program.package, program.binary, owner], |r| {
        let day = counts(r.get(6)?, r.get(7)?).then_some(r.get::<_, String>(4)?);
        Ok((day, Exception { advisory: r.get(0)?, component: r.get(1)?, version: r.get(2)?, reason: r.get(3)?, until: clock::today(), by_admin: r.get(5)? }))
    })?
    // A day that cannot be read is no exception.
    .filter_map(|row| row.map(|(day, e)| day.and_then(|d| clock::parse_date(&d)).map(|until| Exception { until, ..e })).transpose())
    .collect()
}

/// The exceptions of one person, or of all with who gave them (`owner` is
/// `None`). Also those that lately ended with the right behind them: whoever
/// relied on one can see why the build is refused.
pub fn list(conn: &Connection, owner: Option<i64>) -> Result<Vec<GuardException>, rusqlite::Error> {
    let (today, since) = (clock::today().to_string(), clock::stored(clock::now() - clock::secs(86_400 * DAYS_SHOWN)));
    conn.prepare(
        "SELECT e.id, project, package, binary, advisory, component, version, reason, until, made_at, by_admin, ended_why, is_active, expires_at, t.id, t.name, over
         FROM guard_exceptions e JOIN tokens t ON t.id = e.owner
         WHERE (ended_at IS NULL OR (ended_why IS NOT NULL AND ended_at >= ?2)) AND (?1 IS NULL OR owner = ?1) ORDER BY ended_at IS NOT NULL, until DESC, e.id DESC LIMIT 1000",
    )?
    .query_map(params![owner, since], |r| {
        let until: String = r.get(8)?;
        let ended_why: Option<String> = r.get(11)?;
        let ended_why = ended_why.or(if counts(r.get(12)?, r.get(13)?) { None } else { Some(TOKEN_OVER.to_string()) });
        let given_by = if owner.is_none() { Some(format!("{} {}", r.get::<_, i64>(14)?, clean(&r.get::<_, String>(15)?, 100))) } else { None };
        Ok(GuardException {
            id: r.get(0)?,
            program: GuardProgram { project: r.get(1)?, package: r.get(2)?, binary: r.get(3)? },
            advisory: r.get(4)?,
            component: r.get(5)?,
            version: r.get(6)?,
            reason: r.get(7)?,
            active: ended_why.is_none() && until >= today && !r.get::<_, bool>(16)?,
            until,
            made_at: r.get(9)?,
            by_admin: r.get(10)?,
            ended_why,
            given_by,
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
