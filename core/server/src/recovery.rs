//! What the server does at start with what its last run left behind.
//!
//! The queue and the running builds live in memory. The rows of the database
//! say which jobs were waiting and which were running: waiting jobs go back
//! into the queue in their old order, running ones end `failed`. A job is
//! never built from a row that does not hold its whole request.
//!
//! This is safe only while no other server uses the database: see
//! [`lock_database`].

use std::fs::File;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use schema::WebhookPayload;

use crate::db;
use crate::queue::Job;

/// A build was running when the server stopped. `KV-I0001` tells clients that
/// the server is the cause, not the project.
pub const INTERRUPTED: &str = koval_lang::known!("KV-I0001: the KOVAL server stopped while this build was running. The project is not at fault: start the job again.");
/// A waiting job whose request is not completely stored.
pub const INCOMPLETE: &str = koval_lang::known!("KV-I0001: the KOVAL server restarted and has no complete record of this waiting job's request. The project is not at fault: start the job again.");
/// A waiting job of an account that was blocked or has expired.
pub const OWNER_INACTIVE: &str = koval_lang::known!("not started: the account that asked for it is not active");

#[derive(Default)]
pub struct Recovery {
    /// Waiting jobs, oldest first.
    pub backlog: Vec<Job>,
    /// How many jobs ended `failed`.
    pub ended: usize,
    /// Webhooks to send for them: once, because a later start no longer finds
    /// these jobs unfinished.
    pub notices: Vec<(WebhookPayload, Vec<(String, String)>)>,
}

/// Takes the lock that says "this database has a running server", or says why
/// not. The lock lasts as long as the returned file and ends with the process,
/// however it ends.
pub fn lock_database(db_path: &Path) -> Result<File, String> {
    let mut name = std::fs::canonicalize(db_path).unwrap_or_else(|_| db_path.to_path_buf()).into_os_string();
    name.push(".lock");
    let path = PathBuf::from(name);
    let mut options = File::options();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path).map_err(|e| format!("cannot open the lock file {}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(format!("another KOVAL server uses this database (lock file {}); one database, one server", path.display()))
        }
        Err(std::fs::TryLockError::Error(e)) => Err(format!("cannot lock {}: {e}", path.display())),
    }
}

/// [`lock_database`], for a start: waits so long while somebody else holds it.
pub fn wait_for_database(db_path: &Path, patience: std::time::Duration) -> Result<File, String> {
    let until = std::time::Instant::now() + patience;
    loop {
        match lock_database(db_path) {
            Err(_) if std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(100)),
            done => return done,
        }
    }
}

struct Row {
    id: String,
    token_id: i64,
    project: String,
    git_ref: String,
    hardware: String,
    status: String,
    job_type: String,
    pgo_source_job_id: Option<String>,
    cmake_args: Option<String>,
    options: Option<String>,
    request: Option<String>,
    error_msg: Option<String>,
}

impl Row {
    /// The job exactly as it was asked for, or `None`.
    fn job(&self) -> Option<Job> {
        let request: db::StoredRequest = serde_json::from_str(self.request.as_deref()?).ok()?;
        let cmake_args: Option<Vec<String>> = match &self.cmake_args {
            Some(json) => Some(serde_json::from_str(json).ok()?),
            None => None,
        };
        let options = match &self.options {
            Some(json) => serde_json::from_str(json).ok()?,
            None => Default::default(),
        };
        // Every field by name: a new one must be restored here.
        Some(Job {
            id: self.id.clone(),
            token_id: self.token_id,
            project: self.project.clone(),
            git_ref: self.git_ref.clone(),
            hardware: serde_json::from_str(&self.hardware).ok()?,
            binary: request.binary,
            package: request.package,
            target: request.target,
            job_type: self.job_type.clone(),
            pgo_source_job_id: self.pgo_source_job_id.clone(),
            cmake_args,
            options,
        })
    }
}

fn unfinished(conn: &Connection) -> Result<Vec<Row>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, token_id, project, git_ref, hardware_json, status, job_type, pgo_source_job_id,
                cmake_args_json, options_json, request_json, error_msg
         FROM jobs WHERE status IN ('queued', 'building') ORDER BY queued_at, rowid",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Row {
            id: r.get(0)?,
            token_id: r.get(1)?,
            project: r.get(2)?,
            git_ref: r.get(3)?,
            hardware: r.get(4)?,
            status: r.get(5)?,
            job_type: r.get(6)?,
            pgo_source_job_id: r.get(7)?,
            cmake_args: r.get(8)?,
            options: r.get(9)?,
            request: r.get(10)?,
            error_msg: r.get(11)?,
        })
    })?;
    rows.collect()
}

/// Settles every job that is `queued` or `building`. Call it before the worker
/// starts and before a request can add a job.
pub fn recover(conn: &Connection) -> Result<Recovery, rusqlite::Error> {
    let now = crate::clock::now();
    let finished_at = crate::clock::stored(now);
    let mut out = Recovery::default();
    for row in unfinished(conn)? {
        let active = db::principal_is_active(conn, row.token_id, now)?;
        let mut status = "failed";
        let reason = if row.status == "building" {
            if row.error_msg.as_deref() == Some(crate::worker::OWNER_REVOKED_MSG) {
                // A revocation was stopping it: it stays stopped.
                status = "cancelled";
                crate::worker::OWNER_REVOKED_MSG
            } else {
                INTERRUPTED
            }
        } else if !active {
            OWNER_INACTIVE
        } else {
            match row.job() {
                Some(job) => {
                    out.backlog.push(job);
                    continue;
                }
                None => INCOMPLETE,
            }
        };
        let changed = conn.execute(
            "UPDATE jobs SET status = ?5, finished_at = ?3, error_msg = ?4 WHERE id = ?1 AND status = ?2",
            params![row.id, row.status, finished_at, reason, status],
        )?;
        if changed != 1 {
            continue;
        }
        out.ended += 1;
        if !active {
            continue;
        }
        let hooks = db::get_webhooks_delivery_info(conn, row.token_id)?;
        if !hooks.is_empty() {
            let payload = WebhookPayload {
                job_id: row.id,
                status: "failed".to_string(),
                finished_at: Some(finished_at.clone()),
                project: row.project,
                sha256: None,
            };
            out.notices.push((payload, hooks));
        }
    }
    Ok(out)
}

/// Removes the work directories of finished jobs of this database: the build
/// and metadata directories under `temp_dir` and the VM directories under
/// `jobs_dir`. Anything else stays, and no link is followed. Returns how many
/// were removed.
pub fn sweep(conn: &Connection, temp_dir: &Path, jobs_dir: &Path) -> usize {
    let in_temp = |name: &str| name.strip_prefix("koval_build_").or_else(|| name.strip_prefix("koval_meta_")).map(str::to_string);
    let in_jobs = |name: &str| Some(crate::worker::job_of_vm_id(name.strip_suffix(".work").unwrap_or(name)));
    sweep_one(conn, temp_dir, in_temp) + sweep_one(conn, jobs_dir, in_jobs)
}

fn sweep_one(conn: &Connection, dir: &Path, job_of: impl Fn(&str) -> Option<String>) -> usize {
    let mut removed = 0;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(&job_of).filter(|id| crate::routes::log::is_job_id(id)) else { continue };
        // `file_type` does not follow a link.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) || !is_finished(conn, &id) {
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!("Cannot remove the old work directory {}: {e}", entry.path().display()),
        }
    }
    removed
}

fn is_finished(conn: &Connection, id: &str) -> bool {
    let status: Result<Option<String>, _> = conn.query_row("SELECT status FROM jobs WHERE id = ?1", params![id], |r| r.get(0)).optional();
    status.ok().flatten().is_some_and(|s| db::is_final_status(&s))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A queued job stored the way the routes store it.
    fn stored(conn: &Connection, token: i64, job: &Job, queued_at: &str) {
        db::insert_job(conn, &job.id, token, &job.project, &job.git_ref, &job.hardware, queued_at, &job.job_type, job.pgo_source_job_id.as_deref())
            .unwrap();
        if let Some(args) = &job.cmake_args {
            db::set_job_cmake_args(conn, &job.id, args).unwrap();
        }
        db::set_job_options(conn, &job.id, &job.options).unwrap();
        db::set_job_request(conn, job).unwrap();
    }

    fn job(id: &str, token_id: i64) -> Job {
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = vec!["sse2".into(), "avx2".into()];
        hardware.memory.total_bytes = 1 << 33;
        Job {
            id: id.into(),
            token_id,
            project: "https://example.invalid/p".into(),
            git_ref: "v1".into(),
            hardware,
            binary: Some("b".into()),
            package: Some("p".into()),
            target: Some("x86_64-unknown-linux-musl".into()),
            job_type: "standard".into(),
            pgo_source_job_id: None,
            cmake_args: Some(vec!["-DA=1".into()]),
            options: schema::BuildOptions { make_args: vec!["A=1".into()], submodules: Some(true), recipe: Some("[cache]\n".into()), ..Default::default() },
        }
    }

    #[test]
    fn a_waiting_job_comes_back_as_it_was_asked_in_the_old_order() {
        let conn = db::init_db(":memory:").unwrap();
        let t = db::insert_token(&conn, "h", "n", "2026-01-01T00:00:00Z").unwrap();
        let (first, second) = (job("z", t), job("a", t));
        stored(&conn, t, &second, "2026-01-01T00:00:02Z");
        stored(&conn, t, &first, "2026-01-01T00:00:01Z");
        let got = recover(&conn).unwrap();
        assert_eq!((got.ended, got.backlog.len()), (0, 2));
        for (got, want) in got.backlog.iter().zip([&first, &second]) {
            assert_eq!(format!("{got:?}"), format!("{want:?}"));
        }
    }

    #[test]
    fn a_row_that_is_not_the_whole_request_is_not_built() {
        let conn = db::init_db(":memory:").unwrap();
        let t = db::insert_token(&conn, "h", "n", "2026-01-01T00:00:00Z").unwrap();
        let damage = [
            "request_json = NULL",
            "request_json = '{\"binary\":null,\"package\":null,\"target\":null,\"later\":1}'",
            "hardware_json = ''",
            "cmake_args_json = 'x'",
            "options_json = 'x'",
        ];
        for (i, set) in damage.iter().enumerate() {
            let id = i.to_string();
            stored(&conn, t, &job(&id, t), "2026-01-01T00:00:00Z");
            conn.execute(&format!("UPDATE jobs SET {set} WHERE id = ?1"), params![id]).unwrap();
        }
        let got = recover(&conn).unwrap();
        assert_eq!((got.backlog.len(), got.ended), (0, damage.len()));
        for i in 0..damage.len() {
            let status = db::get_job_status(&conn, &i.to_string()).unwrap().unwrap();
            assert_eq!((status.status.as_str(), status.error_msg.as_deref()), ("failed", Some(INCOMPLETE)));
        }
        // Nothing is left for a second start.
        assert_eq!(recover(&conn).unwrap().ended, 0);
    }

    #[test]
    fn a_database_has_one_server() {
        let dir = std::env::temp_dir().join(format!("koval_lock_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("koval.db");
        let first = lock_database(&db).unwrap();
        assert!(lock_database(&db).unwrap_err().contains("another KOVAL server"));
        drop(first);
        lock_database(&db).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
