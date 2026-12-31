//! The local socket between root's command and the server that runs.
//!
//! It lies beside the database, as the lock does: whoever sees the one sees the
//! other, also in a container. Nothing about its place is believed. The kernel
//! says who is at the other end (`SO_PEERCRED`, unix(7): the user at the time of
//! `connect`, or of `listen`), and each side asks it before it reads a byte:
//! the server takes orders from root alone, the command talks only to the user
//! the database belongs to, so that a socket somebody else has put there
//! gets nothing and is believed nothing.
//!
//! One line of JSON for each question and answer. A line without its end is no
//! order: whatever is cut in the middle does nothing. What was begun is finished
//! whether or not somebody still waits for the answer.

use super::serve::{Answer, Greeting, Request, Served, PROTOCOL};
use koval_lang::{text, Text};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::{AsRawFd as _, FromRawFd as _, RawFd};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest line. Room for a publisher's file and for the list of plugins.
const MAX_LINE: usize = 4 << 20;
/// Commands of root at the same time.
const MOST: usize = 8;

/// How long each side waits.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// For the next question: a person reads meanwhile.
    pub question: Duration,
    /// For the rest of a line that has begun, and for sending one.
    pub line: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience { question: Duration::from_secs(900), line: Duration::from_secs(30) }
    }
}

/// `koval.db` -> `koval.db.admin`, of the file itself where the path is a link.
pub fn beside(db: &Path) -> PathBuf {
    let mut name = std::fs::canonicalize(db).unwrap_or_else(|_| db.to_path_buf()).into_os_string();
    name.push(".admin");
    name.into()
}

/// A path to a file of an open folder. The name of a socket has room for 107
/// bytes (unix(7)), less than many a folder.
fn within(folder: &File, path: &Path) -> std::io::Result<PathBuf> {
    let name = path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
    Ok(PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd())).join(name))
}

fn folder(path: &Path) -> std::io::Result<File> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    File::options().read(true).custom_flags(libc::O_DIRECTORY).open(dir)
}

/// The user at the other end.
fn peer(s: &UnixStream) -> std::io::Result<u32> {
    let mut who = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: a place for the answer with its length, and an open socket.
    let done = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, std::ptr::from_mut(&mut who).cast(), &mut len) };
    if done != 0 || len as usize != std::mem::size_of::<libc::ucred>() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(who.uid)
}

/// One line, whole. `None`: the other side has gone, also in the middle of one.
fn line<T: DeserializeOwned>(s: &mut UnixStream, first: Duration, rest: Duration) -> std::io::Result<Option<T>> {
    let mut all = Vec::new();
    let mut until = Instant::now() + first;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        s.set_read_timeout(Some(left))?;
        let mut some = [0u8; 16 * 1024];
        let n = match s.read(&mut some) {
            Ok(0) => return Ok(None),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if all.is_empty() {
            until = Instant::now() + rest;
        }
        all.extend(&some[..n]);
        if let Some(end) = all.iter().position(|b| *b == b'\n') {
            // Each side waits for the answer before it goes on: more is not
            // of this protocol.
            if end + 1 != all.len() {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            return serde_json::from_slice(&all[..end]).map(Some).map_err(|_| std::io::ErrorKind::InvalidData.into());
        }
        if all.len() > MAX_LINE {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
    }
}

fn send(s: &mut UnixStream, what: &impl Serialize, patience: Duration) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    s.set_write_timeout(Some(patience))?;
    s.write_all(&line)
}

// ----------------------------------------------------------------- server

/// Opens the door, once all is ready, and answers in threads of its own.
/// `root`: who may give orders; 0, but for a test. Needs the lock of the
/// database: a socket that lies there is then of a server that is gone.
pub fn open(db: &Path, served: Served, root: u32, patience: Patience) -> std::io::Result<()> {
    let listener = bind(&beside(db))?;
    let at_work = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new().name("root".into()).spawn(move || loop {
        let Ok((stream, _)) = listener.accept() else {
            // Such as too many open files: not a busy loop.
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        welcome(stream, &served, root, patience, &at_work);
    })?;
    Ok(())
}

fn bind(path: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = folder(path)?;
    let at = within(&folder, path)?;
    match std::fs::symlink_metadata(&at) {
        Ok(m) if m.file_type().is_socket() => std::fs::remove_file(&at)?,
        // Not ours to delete.
        Ok(_) => return Err(std::io::ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(&at)?;
    // Others get no order through anyway; so they need not even come in.
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

fn welcome(mut stream: UnixStream, served: &Served, root: u32, patience: Patience, at_work: &Arc<AtomicUsize>) {
    // Nothing is read from anybody else, and nobody else takes a place. The
    // answer fits into the empty buffer of a new connection: no wait.
    let is_root = peer(&stream).is_ok_and(|uid| uid == root);
    let greeting = Greeting {
        koval_admin: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").into(),
        root: is_root,
        import: if is_root { served.store.import_folder().display().to_string() } else { String::new() },
    };
    if send(&mut stream, &greeting, Duration::from_millis(100)).is_err() || !is_root {
        return;
    }
    let place = Place(at_work.clone());
    if at_work.fetch_add(1, Ordering::SeqCst) >= MOST {
        return;
    }
    let served = served.clone();
    let _ = std::thread::Builder::new().name("root".into()).spawn(move || {
        let _place = place;
        while let Ok(Some(request)) = line::<Request>(&mut stream, patience.question, patience.line) {
            if send(&mut stream, &served.answer(&request), patience.line).is_err() {
                break;
            }
        }
    });
}

struct Place(Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------- command

/// What stands beside the database.
pub enum Found {
    Server(UnixStream),
    /// Nobody listens there.
    Nobody,
}

/// Knocks. `owner`: whose the database is. Nothing is read or sent yet, so root
/// can give up its rights first.
pub fn knock(db: &Path, owner: u32) -> Result<Found, Text> {
    let path = beside(db);
    let strange = |e: std::io::Error| text!("the socket {path} cannot be used: {why}", path = path.display(), why = koval_lang::io(&e));
    let folder = match folder(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Found::Nobody),
        other => other.map_err(strange)?,
    };
    // The file itself is held open and looked at, so that it is the same one
    // that is connected to. A link leads nowhere.
    let name = std::ffi::CString::new(path.file_name().unwrap_or_default().as_encoded_bytes()).map_err(|e| strange(e.into()))?;
    // SAFETY: an open folder and a name that ends with zero.
    let fd: RawFd = unsafe { libc::openat(folder.as_raw_fd(), name.as_ptr(), libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        let e = std::io::Error::last_os_error();
        return if e.kind() == std::io::ErrorKind::NotFound { Ok(Found::Nobody) } else { Err(strange(e)) };
    }
    // SAFETY: opened just now and nobody else's.
    let socket = unsafe { File::from_raw_fd(fd) };
    if !socket.metadata().map_err(strange)?.file_type().is_socket() {
        return Err(text!("{path} is no socket: somebody has put something else there. Nothing was done", path = path.display()));
    }
    let stream = match UnixStream::connect(format!("/proc/self/fd/{}", socket.as_raw_fd())) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Ok(Found::Nobody),
        Err(e) => return Err(strange(e)),
    };
    let there = peer(&stream).map_err(strange)?;
    // Root's own server on a database that was given to somebody else.
    if there != owner && there != 0 {
        return Err(text!("at {path} answers user {there}, not the server's user {owner}: somebody has put another socket there. Nothing was done", path = path.display(), there, owner));
    }
    Ok(Found::Server(stream))
}

/// Whether a server holds the lock of this database. Nothing is made, and a
/// link or a pipe is not followed: root asks this.
pub fn is_locked(db: &Path) -> bool {
    let mut name = std::fs::canonicalize(db).unwrap_or_else(|_| db.to_path_buf()).into_os_string();
    name.push(".lock");
    let Ok(file) = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(name) else { return false };
    file.metadata().is_ok_and(|m| m.is_file()) && matches!(file.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock))
}

/// The owner of a file, not of what a link leads to.
pub fn owner(path: &Path) -> std::io::Result<u32> {
    std::fs::symlink_metadata(path).map(|m| m.uid())
}

/// The conversation with a server.
pub struct Talk {
    stream: UnixStream,
    pub greeting: Greeting,
}

/// Longest wait for an act: it waits for the database and the disk.
const ACT: Duration = Duration::from_secs(300);
/// An import reads and copies gigabytes.
const IMPORT: Duration = Duration::from_secs(3600);

impl Talk {
    pub fn begin(mut stream: UnixStream, patience: Duration) -> Result<Talk, Text> {
        let greeting: Greeting = match line(&mut stream, patience, patience) {
            Ok(Some(g)) => g,
            _ => return Err(text!("the server does not answer at its socket: nothing was done. Look at its messages, and try again")),
        };
        if greeting.koval_admin != PROTOCOL {
            return Err(text!("the server that runs is of version {version} and does not understand this command: nothing was done. Restart the server, then type the command again", version = super::danger::plain(&greeting.version)));
        }
        if !greeting.root {
            return Err(text!("the server takes this only from root: nothing was done. Type the same command with sudo; for a server in a container, as root inside it"));
        }
        Ok(Talk { stream, greeting })
    }

    /// An error says whether it is known that nothing was done.
    pub fn ask(&mut self, request: &Request) -> Result<Answer, (bool, Text)> {
        let changes = !matches!(request, Request::Show { .. } | Request::Plugins {} | Request::Record { .. });
        // Without its end the line is no order.
        send(&mut self.stream, request, Duration::from_secs(30)).map_err(|_| (true, text!("the server has closed the connection: nothing was done")))?;
        let patience = if matches!(request, Request::Import { .. }) { IMPORT } else { ACT };
        match line(&mut self.stream, patience, patience) {
            Ok(Some(answer)) => Ok(answer),
            _ if changes => Err((false, text!("the answer of the server was lost: IT IS NOT KNOWN WHETHER IT WAS DONE. Look before you do it again: server admin record, server admin plugin list"))),
            _ => Err((true, text!("the answer of the server was lost: nothing was done"))),
        }
    }
}

#[cfg(test)]
#[path = "door_tests.rs"]
mod tests;
