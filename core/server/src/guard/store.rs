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
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE,
            FOREIGN KEY(list) REFERENCES guard_lists(digest)
         );
         CREATE INDEX IF NOT EXISTS idx_guard_jobs_list ON guard_jobs(list);
         CREATE INDEX IF NOT EXISTS idx_guard_jobs_program ON guard_jobs(project);",
    )?;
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

/// Stores the verdict on a job, with its line for the event log.
pub fn put(conn: &Connection, job: &str, program: &GuardProgram, report: &GuardReport, components: &[Component]) -> Result<(), rusqlite::Error> {
    let json = |v: serde_json::Result<String>| v.map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)));
    let list = json(serde_json::to_string(components))?;
    let digest = format!("{:x}", Sha256::digest(list.as_bytes()));
    let report_json = json(serde_json::to_string(report))?;
    let tx = conn.unchecked_transaction()?;
    tx.execute("INSERT OR IGNORE INTO guard_lists (digest, components) VALUES (?1, ?2)", params![digest, list])?;
    tx.execute(
        "INSERT OR REPLACE INTO guard_jobs (job_id, project, package, binary, list, report, judged_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![job, program.project, program.package, program.binary, digest, report_json, crate::clock::now_stored()],
    )?;
    super::known::keep(&tx, components, &report.findings)?;
    let owner = tx.query_row("SELECT token_id FROM jobs WHERE id = ?1", [job], |r| r.get(0))?;
    super::exceptions::note(&tx, "guard.verdict", Some(owner), Some(job), &report.verdict);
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
    let text: String = conn.query_row("SELECT components FROM guard_lists WHERE digest = ?1", [list], |r| r.get(0))?;
    serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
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
