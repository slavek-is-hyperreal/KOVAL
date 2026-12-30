//! The verdict and the parts of every job. A list of parts is kept once,
//! however many jobs have the same.

use crate::advisories::components::Component;
use crate::queue::Job;
use rusqlite::{params, Connection, OptionalExtension};
use schema::guard::{GuardProgram, GuardReport, GuardSummary};
use sha2::{Digest, Sha256};

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guard_lists (digest TEXT PRIMARY KEY, components TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS guard_jobs (
            job_id TEXT PRIMARY KEY,
            project TEXT NOT NULL,
            package TEXT,
            binary TEXT,
            list TEXT NOT NULL,
            report TEXT NOT NULL,
            judged_at TEXT NOT NULL,
            now_report TEXT,
            now_at TEXT,
            seq INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE,
            FOREIGN KEY(list) REFERENCES guard_lists(digest)
         );
         CREATE INDEX IF NOT EXISTS idx_guard_jobs_list ON guard_jobs(list);
         CREATE INDEX IF NOT EXISTS idx_guard_jobs_program ON guard_jobs(project);
         CREATE TABLE IF NOT EXISTS guard_count (one INTEGER PRIMARY KEY CHECK (one = 1), n INTEGER NOT NULL);",
    )?;
    // The version before kept this table without the column: by the clock then.
    let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('guard_jobs') WHERE name = 'seq'", [], |r| r.get(0))?;
    if !there {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE guard_jobs ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
             UPDATE guard_jobs SET seq = o.n FROM (SELECT g.job_id AS id, ROW_NUMBER() OVER (ORDER BY IFNULL(j.finished_at, g.judged_at), g.job_id) AS n FROM guard_jobs g LEFT JOIN jobs j ON j.id = g.job_id) AS o WHERE job_id = o.id;
             INSERT OR REPLACE INTO guard_count (one, n) SELECT 1, IFNULL(MAX(seq), 0) FROM guard_jobs;
             COMMIT;",
        )?;
    }
    super::exceptions::migrate(conn)?;
    super::known::migrate(conn)?;
    super::selfwatch::migrate(conn)?;
    super::alerts::migrate(conn)
}

/// The program a job builds. The address in one form, without credentials.
pub fn program_of(job: &Job) -> GuardProgram {
    program(&job.project, job.package.as_deref(), job.binary.as_deref())
}

pub fn program(project: &str, package: Option<&str>, binary: Option<&str>) -> GuardProgram {
    let set = |v: Option<&str>| v.filter(|v| !v.is_empty()).map(str::to_string);
    GuardProgram { project: crate::advisories::components::repository(project), package: set(package), binary: set(binary) }
}

/// A verdict and its list of parts as they are stored, made before anybody
/// waits for the database.
pub struct Ready {
    list: String,
    digest: String,
    report: String,
    verdict: String,
}

impl Ready {
    pub fn new(report: &GuardReport, components: &[Component]) -> Result<Ready, rusqlite::Error> {
        let json = |v: serde_json::Result<String>| v.map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)));
        let list = json(serde_json::to_string(components))?;
        let digest = format!("{:x}", Sha256::digest(list.as_bytes()));
        Ok(Ready { list, digest, report: json(serde_json::to_string(report))?, verdict: report.verdict.clone() })
    }
}

/// Stores the verdict on a job, with its line for the event log. Each gets the
/// next number, never one that was given before: which build is the newer one
/// does not depend on the clock.
pub fn put(conn: &Connection, job: &str, program: &GuardProgram, ready: &Ready, remember: &[super::problems::Known]) -> Result<(), rusqlite::Error> {
    let tx = conn.unchecked_transaction()?;
    let seq: i64 = tx.query_row("INSERT INTO guard_count (one, n) VALUES (1, 1) ON CONFLICT DO UPDATE SET n = n + 1 RETURNING n", [], |r| r.get(0))?;
    tx.execute("INSERT OR IGNORE INTO guard_lists (digest, components) VALUES (?1, ?2)", params![ready.digest, ready.list])?;
    tx.execute(
        "INSERT OR REPLACE INTO guard_jobs (job_id, project, package, binary, list, report, judged_at, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![job, program.project, program.package, program.binary, ready.digest, ready.report, crate::clock::now_stored(), seq],
    )?;
    let owner: i64 = tx.query_row("SELECT token_id FROM jobs WHERE id = ?1", [job], |r| r.get(0))?;
    super::known::keep(&tx, remember, Some(owner))?;
    super::exceptions::note(&tx, "guard.verdict", Some(owner), Some(job), &ready.verdict);
    tx.commit()
}

/// Today's verdict and when it was made.
type Today = Option<(GuardReport, String)>;

/// The verdict of the job's own time, and today's when it is another one.
pub fn reports(conn: &Connection, job: &str) -> Result<Option<(GuardReport, Today)>, rusqlite::Error> {
    let row: Option<(String, Option<String>, Option<String>)> =
        conn.query_row("SELECT report, now_report, now_at FROM guard_jobs WHERE job_id = ?1", [job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let Some((report, now, at)) = row else { return Ok(None) };
    let read = |s: &str| serde_json::from_str::<GuardReport>(s).ok();
    Ok(read(&report).map(|r| (r, now.as_deref().and_then(read).zip(at))))
}

/// The parts of a job, as they were compared.
pub fn components(conn: &Connection, list: &str) -> Result<Vec<Component>, rusqlite::Error> {
    let text = list_text(conn, list)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}

/// The same, not read yet. An error is one of the database, not of the list.
pub fn list_text(conn: &Connection, list: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row("SELECT components FROM guard_lists WHERE digest = ?1", [list], |r| r.get(0)).optional()
}

pub fn list_of(conn: &Connection, job: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row("SELECT list FROM guard_jobs WHERE job_id = ?1", [job], |r| r.get(0)).optional()
}

pub fn summary(r: &GuardReport) -> GuardSummary {
    let allowed = r.findings.iter().filter(|f| f.allowed.is_some()).count();
    GuardSummary { verdict: r.verdict.clone(), found: r.findings_count.saturating_sub(allowed), allowed, unknown: r.not_compared_count + r.problems.len(), stale: r.database.stale }
}

/// Adds the verdict to each build of a list: today's, but a refusal stays one.
pub fn fill(conn: &Connection, jobs: &mut [schema::JobSummary]) {
    for j in jobs {
        j.guard = reports(conn, &j.id).ok().flatten().map(|(then, now)| match now {
            Some((now, _)) if !then.refused => summary(&now),
            _ => summary(&then),
        });
    }
}

/// `guard` and `guard_now` of a job's status.
pub fn add_to_status(conn: &Connection, job: &str, status: &mut serde_json::Value) {
    if let Ok(Some((then, now))) = reports(conn, job) {
        status["guard"] = serde_json::json!(then);
        if let Some((now, at)) = now {
            status["guard_now"] = serde_json::json!({ "compared_at": at, "report": now });
        }
    }
}
