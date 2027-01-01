//! The only way to the files of a plugin, and which job used which plugin.
//!
//! [`Ready`] is made only here, only from an `enabled` row, in the transaction
//! that writes down the job. So a block either sees the job and stops it, or
//! comes first and nothing starts. The files are hashed **while they are
//! copied**, and only the copy is used: what lies in the store is never
//! trusted by path, size or date.

use super::store::Store;
use super::tables::{self, why, Row};
use super::{begin, locked, By, Refused, State};
use koval_plugin_format::manifest::{FileEntry, Manifest};
use koval_plugin_format::package::check_stored;
use koval_provenance::keys::KeyState;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha384};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Mutex;

/// A plugin that one job may use.
#[derive(Debug)]
pub struct Ready {
    digest: String,
    manifest: Manifest,
    job: String,
    /// This start wrote the job down; else it was a result of the plugin before.
    new: bool,
}

impl Ready {
    /// Checks signatures and keys again and writes down that `job` uses the
    /// plugin.
    pub fn start(conn: &Mutex<Connection>, digest: &str, job: &str) -> Result<Ready, Refused> {
        let conn = locked(conn);
        let tx = begin(&conn)?;
        let manifest = allowed(&tx, digest)?;
        let new = tx.execute("INSERT OR IGNORE INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [job, digest])? == 1;
        tx.commit()?;
        Ok(Ready { digest: digest.to_string(), manifest, job: job.to_string(), new })
    }

    /// The job is no result of the plugin after all.
    pub fn not_used(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        if self.new {
            conn.execute("DELETE FROM job_plugins WHERE job_id = ?1 AND digest = ?2", [&self.job, &self.digest])?;
        }
        Ok(())
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Copies file number `index` of the manifest to the new file `to` and
    /// compares it on the way. Any difference switches the plugin off and
    /// leaves no copy. A job that began goes on when the plugin is switched
    /// off or replaced, and not when it is blocked.
    pub fn copy(&self, conn: &Mutex<Connection>, store: &Store, index: usize, to: &Path, now: i64) -> Result<(), Refused> {
        let row = tables::find(&locked(conn), &self.digest)?.ok_or(Refused::NotFound)?;
        if matches!(row.state, State::Blocked | State::Removed | State::Waiting) {
            return Err(Refused::State(row.state));
        }
        let entry = self.manifest.files.get(index).ok_or(Refused::NotFound)?;
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
        let same = copy_checked(&store.file(&self.digest, index), &mut out, entry.bytes, &entry.sha384);
        if matches!(same, Ok(true)) {
            return Ok(());
        }
        // Only the file made above.
        let _ = std::fs::remove_file(to);
        same?;
        modified(&locked(conn), &self.digest, now)?;
        Err(Refused::Modified)
    }
}

/// The small file `entry`, number `index` of an enabled plugin, compared with the
/// manifest like every other. One that differs switches the plugin off.
pub(super) fn read(conn: &Connection, store: &Store, digest: &str, entry: &FileEntry, index: usize) -> Result<Vec<u8>, Refused> {
    let mut text = Vec::new();
    if copy_checked(&store.file(digest, index), &mut text, entry.bytes, &entry.sha384)? {
        return Ok(text);
    }
    modified(conn, digest, crate::clock::unix_now())?;
    Err(Refused::Modified)
}

/// [`read`] for an answer: the database is not held while the file is read.
pub fn data(conn: &Mutex<Connection>, store: &Store, digest: &str, entry: &FileEntry, index: usize) -> Result<Vec<u8>, Refused> {
    let mut text = Vec::new();
    if copy_checked(&store.file(digest, index), &mut text, entry.bytes, &entry.sha384)? {
        return Ok(text);
    }
    modified(&locked(conn), digest, crate::clock::unix_now())?;
    Err(Refused::Modified)
}

/// The manifest of a plugin that may run now: enabled, its signatures right, its
/// keys not revoked, nothing to send. It may be another moment before it does,
/// so [`Ready::start`] asks again.
pub fn allowed(conn: &Connection, digest: &str) -> Result<Manifest, Refused> {
    let row = tables::find(conn, digest)?.ok_or(Refused::NotFound)?;
    if row.state != State::Enabled {
        return Err(Refused::State(row.state));
    }
    let (manifest, signatures) = tables::papers(conn, digest)?;
    let publishers = tables::publishers(conn)?;
    let manifest = check_stored(&manifest, &signatures, &publishers, digest)?;
    if tables::key_state(&publishers, &manifest) > KeyState::Retired {
        return Err(Refused::Key);
    }
    if !manifest.sends_to.is_empty() {
        return Err(Refused::Sends);
    }
    Ok(manifest)
}

/// `Ok(false)`: what lies there is not the file. An error is the disk's.
fn copy_checked(from: &Path, out: &mut impl Write, bytes: u64, sha384: &str) -> Result<bool, Refused> {
    let mut file = match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(from) {
        Ok(f) => f,
        // Missing, a link, or a file in place of the folder.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() != bytes {
        return Ok(false);
    }
    let mut sha = Sha384::new();
    let mut left = bytes;
    let mut part = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut part)?;
        if n == 0 {
            break;
        }
        // Longer than it was when it was opened.
        let Some(rest) = left.checked_sub(n as u64) else { return Ok(false) };
        left = rest;
        sha.update(&part[..n]);
        out.write_all(&part[..n])?;
    }
    Ok(left == 0 && koval_provenance::hex(&sha.finalize()) == sha384)
}

/// Its files are not the authorized ones: off, until the package was imported
/// again and somebody agreed again.
pub(super) fn modified(conn: &Connection, digest: &str, now: i64) -> Result<(), Refused> {
    let tx = begin(conn)?;
    let row = tables::find(&tx, digest)?.ok_or(Refused::NotFound)?;
    if row.files == tables::GOOD {
        // One update, so that the log gets one line.
        let off = matches!(row.state, State::Enabled | State::Disabled);
        tx.execute(
            "UPDATE plugins SET files = 'modified', state = CASE ?2 WHEN 1 THEN 'disabled' ELSE state END, why = CASE ?2 WHEN 1 THEN ?3 ELSE why END,
                changed_by = ?4, changed_at = ?5 WHERE digest = ?1",
            params![digest, off, why::MODIFIED, By::Core.number(), now],
        )?;
    }
    Ok(tx.commit()?)
}

// ------------------------------------------------------------------- jobs

/// How many jobs use the plugin at this moment.
pub(super) fn jobs_now(conn: &Connection, digest: &str) -> Result<u64, rusqlite::Error> {
    conn.query_row(
        "SELECT COUNT(*) FROM job_plugins p JOIN jobs j ON j.id = p.job_id WHERE p.digest = ?1 AND j.status IN ('queued', 'building')",
        [digest],
        |r| r.get(0),
    )
}

/// Ends the waiting jobs that use the plugin and writes the reason into the
/// running ones, which are returned: they are told after the commit.
pub(super) fn end_jobs(conn: &Connection, digest: &str, because: &str) -> Result<Vec<String>, rusqlite::Error> {
    const USES: &str = "id IN (SELECT job_id FROM job_plugins WHERE digest = ?1)";
    conn.execute(
        &format!("UPDATE jobs SET status = 'cancelled', finished_at = ?2, error_msg = ?3 WHERE status = 'queued' AND {USES}"),
        params![digest, crate::clock::now_stored(), because],
    )?;
    conn.execute(&format!("UPDATE jobs SET error_msg = ?2 WHERE status = 'building' AND {USES}"), params![digest, because])?;
    conn.prepare(&format!("SELECT id FROM jobs WHERE status = 'building' AND {USES} ORDER BY id"))?.query_map([digest], |r| r.get(0))?.collect()
}

/// The plugins of `job` that are blocked, or were when they were removed. Its
/// program is given out only when the person says so for this one job, and a
/// profile of it starts no new job.
pub fn blocked_plugins(conn: &Connection, job: &str) -> Result<Vec<Row>, rusqlite::Error> {
    let used: Vec<String> = conn.prepare("SELECT digest FROM job_plugins WHERE job_id = ?1 ORDER BY digest")?.query_map([job], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut blocked = Vec::new();
    for digest in used {
        blocked.extend(tables::find(conn, &digest)?.filter(|r| r.blocked_at.is_some()));
    }
    Ok(blocked)
}

/// Whether the result of `job` may answer another request: every plugin that
/// took part is enabled now.
pub fn cache_may_serve(conn: &Connection, job: &str) -> Result<bool, rusqlite::Error> {
    conn.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM job_plugins j JOIN plugins p ON p.digest = j.digest WHERE j.job_id = ?1 AND p.state <> 'enabled')",
        [job],
        |r| r.get(0),
    )
}

/// `job` is answered with what the cache of `owner` holds under `key`: it is
/// then a result of the same plugins. Call it under the lock that looked into
/// the cache, so that a block comes before or stops the job.
pub fn take_from_cache(conn: &Connection, owner: i64, key: &str, job: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR IGNORE INTO job_plugins (job_id, digest)
         SELECT ?3, p.digest FROM job_plugins p JOIN user_cache c ON c.job_id = p.job_id WHERE c.token_id = ?1 AND c.cache_key = ?2",
        params![owner, key, job],
    )
    .map(drop)
}

/// `job` uses what `from` made: it is then a result of the same plugins.
pub fn take_from_job(conn: &Connection, from: &str, job: &str) -> Result<(), rusqlite::Error> {
    conn.execute("INSERT OR IGNORE INTO job_plugins (job_id, digest) SELECT ?2, digest FROM job_plugins WHERE job_id = ?1", [from, job]).map(drop)
}

/// (id, version, digest) of every plugin that `job` is a result of.
pub fn plugins_of(conn: &Connection, job: &str) -> Result<Vec<(String, String, String)>, rusqlite::Error> {
    conn.prepare("SELECT p.id, p.version, p.digest FROM job_plugins j JOIN plugins p ON p.digest = j.digest WHERE j.job_id = ?1 ORDER BY p.id, p.digest")?
        .query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect()
}

/// Finished jobs whose program the plugin took part in.
pub(super) fn results_of(conn: &Connection, digest: &str) -> Result<u64, rusqlite::Error> {
    conn.query_row("SELECT COUNT(*) FROM job_plugins p JOIN jobs j ON j.id = p.job_id WHERE p.digest = ?1 AND j.status = 'done'", [digest], |r| r.get(0))
}

/// The newest jobs that the plugin took part in, (id, status), at most `most`.
pub fn jobs_of(conn: &Connection, digest: &str, most: u32) -> Result<Vec<(String, String)>, rusqlite::Error> {
    conn.prepare("SELECT j.id, j.status FROM job_plugins p JOIN jobs j ON j.id = p.job_id WHERE p.digest = ?1 ORDER BY j.queued_at DESC, j.id LIMIT ?2")?
        .query_map(params![digest, most], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}
