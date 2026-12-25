//! The file of the stored login. Several `koval` may use it at once: whoever
//! changes it holds the lock beside it from reading to writing, because a
//! provider may take each refresh token only once.

use crate::error::{ErrorCode, KovalError};
use crate::lang;
use crate::text;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Longer than a refresh or a sign-out can take: two requests with 15 s to
/// begin the answer and 15 s to end it.
const LOCK_WAIT: Duration = Duration::from_secs(65);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredSession {
    pub issuer: String,
    pub client_id: String,
    pub refresh_token: String,
    #[serde(default)]
    pub access_token: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub access_expires_at: u64,
}

/// `$KOVAL_OIDC_SESSION` else `oidc-session.json` next to the config file.
pub fn session_path() -> PathBuf {
    if let Ok(p) = std::env::var("KOVAL_OIDC_SESSION") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    crate::Config::file_path().with_file_name("oidc-session.json")
}

pub fn load_session(path: &Path) -> Option<StoredSession> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Replaces the session file; waits for another `koval` that is changing it.
pub fn save_session(path: &Path, s: &StoredSession) -> Result<(), KovalError> {
    SessionLock::take(path)?.save(s)
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut p: OsString = path.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

/// The right to change the session file. The empty lock file stays: if it were
/// deleted, two processes could hold locks on two files of the same name.
pub(crate) struct SessionLock {
    path: PathBuf,
    _file: File,
}

impl SessionLock {
    pub(crate) fn take(path: &Path) -> Result<SessionLock, KovalError> {
        Self::take_within(path, LOCK_WAIT)
    }

    fn take_within(path: &Path, wait: Duration) -> Result<SessionLock, KovalError> {
        let failed = |e: &std::io::Error| KovalError::new(ErrorCode::LocalIo, text!("cannot lock the stored login: {io}", io = lang::io(e)));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot create config directory: {io}", io = lang::io(&e))))?;
        }
        let file = private(OpenOptions::new().write(true).create(true).truncate(false)).open(beside(path, ".lock")).map_err(|e| failed(&e))?;
        let begun = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(SessionLock { path: path.to_path_buf(), _file: file }),
                Err(TryLockError::Error(e)) if e.kind() != std::io::ErrorKind::Interrupted => return Err(failed(&e)),
                Err(_) if begun.elapsed() < wait => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => {
                    return Err(KovalError::new(ErrorCode::LocalIo, text!("another koval has been using the stored login for {seconds} s", seconds = wait.as_secs()))
                        .with_hint(text!("Look for a koval that hangs or is stopped (Ctrl+Z), end it and try again.")));
                }
            }
        }
    }

    pub(crate) fn load(&self) -> Option<StoredSession> {
        load_session(&self.path)
    }

    /// Writes the session with mode 0600 from the first byte (no chmod race),
    /// through a temporary file of its own name and an atomic rename.
    pub(crate) fn save(&self, s: &StoredSession) -> Result<(), KovalError> {
        let io = |e: std::io::Error| KovalError::new(ErrorCode::LocalIo, text!("cannot write session file: {io}", io = lang::io(&e)));
        self.sweep();
        let json = serde_json::to_string_pretty(s).map_err(|e| KovalError::new(ErrorCode::LocalIo, e.to_string()))?;
        let mut random = [0u8; 8];
        getrandom::getrandom(&mut random).map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no system randomness: {e}", e)))?;
        let tmp = beside(&self.path, &format!(".{}.{:016x}.tmp", std::process::id(), u64::from_ne_bytes(random)));
        let mut file = private(OpenOptions::new().write(true).create_new(true)).open(&tmp).map_err(io)?;
        let written = file.write_all(json.as_bytes()).and_then(|()| file.sync_all());
        drop(file);
        written.and_then(|()| std::fs::rename(&tmp, &self.path)).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
    }

    /// Deletes the session file and what an interrupted command left.
    pub(crate) fn delete(&self) -> std::io::Result<()> {
        self.sweep();
        std::fs::remove_file(&self.path)
    }

    /// Temporary files of this session: nobody else writes one while the lock
    /// is held, so they are left from a command that was killed. Earlier
    /// versions used one fixed name.
    fn sweep(&self) {
        let earlier = self.path.with_extension("tmp");
        if earlier != self.path {
            let _ = std::fs::remove_file(earlier);
        }
        let (Some(dir), Some(name)) = (self.path.parent(), self.path.file_name().and_then(|n| n.to_str())) else { return };
        let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(|n| is_temporary(n, name)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// `<session file>.<process id>.<16 hex digits>.tmp`
fn is_temporary(name: &str, session: &str) -> bool {
    let middle = name.strip_prefix(session).and_then(|n| n.strip_prefix('.')).and_then(|n| n.strip_suffix(".tmp"));
    middle.and_then(|m| m.split_once('.')).is_some_and(|(pid, random)| {
        !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && random.len() == 16 && random.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("koval-client-session-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn session() -> StoredSession {
        StoredSession { issuer: "https://idp.example".into(), client_id: "c".into(), refresh_token: "rt".into(), access_token: None, access_expires_at: 0 }
    }

    #[test]
    fn what_a_killed_command_left_is_removed_and_nothing_else() {
        let d = dir("sweep");
        let path = d.join("s.json");
        let (left, others) = (["s.json.12.0123456789abcdef.tmp", "s.tmp"], ["s.json.bak", "s.json.x.0123456789abcdef.tmp", "s.json.12.tmp", "t.json.12.0123456789abcdef.tmp"]);
        for n in left.iter().chain(&others) {
            std::fs::write(d.join(n), "x").unwrap();
        }
        save_session(&path, &session()).unwrap();
        assert!(left.iter().all(|n| !d.join(n).exists()));
        assert!(others.iter().all(|n| d.join(n).exists()));
        assert_eq!(load_session(&path), Some(session()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_session_file_may_be_called_tmp() {
        let d = dir("name");
        let path = d.join("login.tmp");
        save_session(&path, &session()).unwrap();
        SessionLock::take(&path).unwrap().delete().unwrap();
        assert!(!path.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_write_that_fails_leaves_no_temporary_file() {
        let d = dir("failed");
        // a directory cannot be replaced by a file
        let path = d.join("s.json");
        std::fs::create_dir(&path).unwrap();
        assert_eq!(save_session(&path, &session()).unwrap_err().code, ErrorCode::LocalIo);
        let mut names: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["s.json", "s.json.lock"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn waiting_for_the_lock_ends() {
        let d = dir("wait");
        let path = d.join("s.json");
        let held = SessionLock::take(&path).unwrap();
        let e = SessionLock::take_within(&path, Duration::from_millis(120)).err().expect("two holders");
        assert!(e.code == ErrorCode::LocalIo && e.hint.is_some(), "{e}");
        drop(held);
        SessionLock::take_within(&path, Duration::ZERO).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }
}
