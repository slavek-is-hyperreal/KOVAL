//! The store by digest, and how a package gets into it.
//!
//! `<folder>/import/` is where somebody with access to the server lays
//! packages; `<folder>/store/<digest>/<number>` is ours alone. A file of the
//! import folder is asked for by name only, opened once, and never used again.
//!
//! **An import can be repeated.** Extract into `.new-…`, rename to the digest,
//! record: in this order, so that a crash leaves a complete plugin with its
//! record, or folders without one, which [`Store::clean`] deletes. All of it
//! happens under a lock on `store/.lock`. The child that reads the package
//! holds the same lock, so nobody cleans under a child that outlived a crash.

use super::tables::{self, Row};
use super::{begin, locked, step, By, Refused, State};
use base64::Engine as _;
use koval_lang::text;
use koval_plugin_format::package::{check_stored, Package};
use koval_plugin_format::publisher::{Publishers, Purpose};
use koval_plugin_format::Kind;
use koval_provenance::keys::KeyState;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// First argument of the server binary that reads one package.
pub const SUBCOMMAND: &str = "__plugin-read";
/// The folder with `import/` and `store/`; by default `plugin-store` beside
/// the database (not `plugins`: that is the folder of the sources, where a
/// server for development has its database).
pub const SETTING: &str = "KOVAL_PLUGIN_DIR";

/// Limits of the child that reads a package.
const TIMEOUT: Duration = Duration::from_secs(900);
const CPU_SECONDS: u64 = 600;
const ADDRESS_SPACE: u64 = 4 << 30;
/// The largest answer: a manifest, the signatures, in base64.
const MAX_ANSWER: u64 = 4 << 20;
/// The largest request: the set of publishers.
const MAX_ASK: u64 = 64 << 20;

const NEW: &str = ".new-";
const OLD: &str = ".old-";

/// What the child is asked.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    folder: PathBuf,
    name: String,
    publishers: String,
    /// The new folder for the files.
    dest: PathBuf,
    /// Digests that are here, with their state.
    here: Vec<(String, State)>,
    /// Digests whose files are to be replaced by good ones.
    mend: Vec<String>,
    /// How many packages and bytes may still wait.
    packages: u64,
    bytes: u64,
    /// Bytes that stay free on the disk.
    reserve: u64,
    /// Tests: as if the name had been a plain file a moment ago.
    #[serde(default)]
    looked_at: bool,
}

/// What the child found: a package whose signatures and files are right, its
/// files in the folder that was named.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Found {
    digest: String,
    manifest: String,
    signatures: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub digest: String,
    pub id: String,
    pub version: String,
    /// `waiting`, or the state that a plugin keeps which only got good files.
    pub state: State,
}

pub struct Store {
    import: PathBuf,
    store: PathBuf,
    pub(super) reserve: u64,
    /// Tests read in their own process: there is no server binary to start.
    here: bool,
}

/// The held lock of the store. A program that another thread is starting has a
/// copy of every open file for a moment, and a lock lasts as long as a copy:
/// so it is given back in words, not only by closing the file.
pub(super) struct Lock(Option<File>);

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            let _ = file.unlock();
        }
    }
}

impl Lock {
    /// As when the server is killed: the file is only closed.
    #[cfg(test)]
    pub(super) fn killed(mut self) {
        self.0 = None;
    }
}

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn from_base64(text: &str) -> Result<Vec<u8>, Refused> {
    base64::engine::general_purpose::STANDARD.decode(text).map_err(|_| Refused::Reader)
}

/// `sha384:` and 96 hex digits.
pub fn is_digest(s: &str) -> bool {
    s.strip_prefix("sha384:").is_some_and(is_folder)
}

/// The name of a plugin's folder: the hex digits of its digest.
fn is_folder(s: &str) -> bool {
    s.len() == 96 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Store {
    /// The folders, made if they are missing. The store must be a folder of
    /// this user that nobody else can enter, never a link.
    pub fn open(folder: &Path) -> Result<Store, Refused> {
        let reserve = crate::room::Limits::from_env().reserve;
        let store = Store { import: folder.join("import"), store: folder.join("store"), reserve, here: false };
        for (dir, mode) in [(folder, 0o750), (&store.import, 0o750), (&store.store, 0o700)] {
            match std::fs::DirBuilder::new().mode(mode).create(dir) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        }
        let meta = std::fs::symlink_metadata(&store.store)?;
        // SAFETY: geteuid has no conditions.
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(Refused::Failed(format!("{} must be a folder of the server's user with mode 0700, not a link", store.store.display())));
        }
        Ok(store)
    }

    /// The folder of [`SETTING`], or `plugin-store` beside the database.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Store, Refused> {
        let set = |name: &str| get(name).filter(|v| !v.trim().is_empty());
        let folder = set(SETTING).map(PathBuf::from).unwrap_or_else(|| {
            let db = set("KOVAL_DB").unwrap_or_else(|| "koval.db".to_string());
            Path::new(&db).parent().unwrap_or(Path::new("")).join("plugin-store")
        });
        Store::open(&std::path::absolute(folder)?)
    }

    #[cfg(test)]
    pub(super) fn open_here(folder: &Path, reserve: u64) -> Result<Store, Refused> {
        Ok(Store { here: true, reserve, ..Store::open(folder)? })
    }

    fn folder(&self, digest: &str) -> PathBuf {
        self.store.join(digest.strip_prefix("sha384:").unwrap_or(digest))
    }

    pub(super) fn file(&self, digest: &str, index: usize) -> PathBuf {
        self.folder(digest).join(index.to_string())
    }

    pub(super) fn lock(&self) -> Result<Lock, Refused> {
        let file = std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(self.store.join(".lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock(Some(file))),
            Err(std::fs::TryLockError::WouldBlock) => Err(Refused::Busy),
            Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// Deletes what no record holds: call at start. An import does it too.
    pub fn clean(&self, conn: &Mutex<Connection>) -> Result<(), Refused> {
        let lock = self.lock()?;
        self.clean_locked(conn, &lock)
    }

    fn clean_locked(&self, conn: &Mutex<Connection>, _: &Lock) -> Result<(), Refused> {
        let kept: Vec<String> = tables::list(&locked(conn))?.into_iter().filter(|r| r.state != State::Removed).map(|r| r.digest).collect();
        for entry in std::fs::read_dir(&self.store)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { continue };
            let left = name.starts_with(NEW) || name.starts_with(OLD) || (is_folder(&name) && !kept.iter().any(|d| d[7..] == name));
            if !left {
                continue;
            }
            // A link is deleted itself, never what it leads to.
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(entry.path())?;
            } else {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn sync(&self) -> Result<(), Refused> {
        Ok(File::open(&self.store)?.sync_all()?)
    }

    fn ask(&self, conn: &Mutex<Connection>, name: &str) -> Result<Ask, Refused> {
        let conn = locked(conn);
        let (packages, bytes) = tables::waiting(&conn)?;
        let rows = tables::list(&conn)?;
        let mend: Vec<String> = rows.iter().filter(|r| can_be_mended(r)).map(|r| r.digest.clone()).collect();
        let publishers = tables::publishers(&conn)?.to_bytes()?;
        Ok(Ask {
            folder: self.import.clone(),
            name: name.to_string(),
            publishers: String::from_utf8(publishers).map_err(|e| Refused::Failed(e.to_string()))?,
            dest: self.store.join(format!("{NEW}{}", uuid::Uuid::new_v4())),
            here: rows.iter().filter(|r| r.state != State::Removed && !can_be_mended(r)).map(|r| (r.digest.clone(), r.state)).collect(),
            mend,
            packages: super::MAX_WAITING.saturating_sub(packages),
            bytes: super::MAX_WAITING_BYTES.saturating_sub(bytes),
            reserve: self.reserve,
            looked_at: false,
        })
    }

    /// As if the name had been a plain file when it was looked at.
    #[cfg(test)]
    pub(super) fn ask_too_late(&self, conn: &Mutex<Connection>, name: &str) -> Ask {
        Ask { looked_at: true, ..self.ask(conn, name).unwrap() }
    }

    /// Takes the package `name` of the import folder into `waiting`. Takes
    /// long (it reads up to 2 GiB) and holds the database only at both ends:
    /// call it where a thread may wait.
    pub fn import(&self, conn: &Mutex<Connection>, name: &str, by: By, now: i64) -> Result<Imported, Refused> {
        let lock = self.lock()?;
        self.clean_locked(conn, &lock)?;
        step("locked");
        let ask = self.ask(conn, name)?;
        let found = if self.here { read_package(&ask) } else { read_in_child(&ask, &lock) };
        let done = found.and_then(|found| {
            step("read");
            self.take(conn, &ask, &found, by, now)
        });
        // Nothing of a refused package stays, and nothing of the files that
        // were replaced. What cannot be deleted now goes with the next import.
        if let Err(e) = self.clean_locked(conn, &lock) {
            eprintln!("plugin store: {}", e.said().en);
        }
        done
    }

    /// From the read files to the record. Everything that may have changed
    /// while the package was read is looked at again.
    fn take(&self, conn: &Mutex<Connection>, ask: &Ask, found: &Found, by: By, now: i64) -> Result<Imported, Refused> {
        if !is_digest(&found.digest) {
            return Err(Refused::Reader);
        }
        let (manifest_bytes, signatures) = (from_base64(&found.manifest)?, from_base64(&found.signatures)?);
        let folder = self.folder(&found.digest);
        // Of a plugin whose files were found to be modified, or gone.
        if std::fs::symlink_metadata(&folder).is_ok() {
            std::fs::rename(&folder, self.store.join(format!("{OLD}{}", uuid::Uuid::new_v4())))?;
            step("aside");
        }
        std::fs::rename(&ask.dest, &folder)?;
        self.sync()?;
        step("renamed");

        let conn = locked(conn);
        let tx = begin(&conn)?;
        let publishers = tables::publishers(&tx)?;
        let m = check_stored(&manifest_bytes, &signatures, &publishers, &found.digest)?;
        if tables::key_state(&publishers, &m) != KeyState::Active {
            return Err(Refused::Key);
        }
        if !m.sends_to.is_empty() {
            return Err(Refused::Sends);
        }
        let owner: Vec<Row> = tables::list(&tx)?.into_iter().filter(|r| r.id == m.id && r.publisher != m.publisher).collect();
        if let Some(first) = owner.into_iter().next() {
            return Err(Refused::OtherPublisher(first.publisher));
        }
        let imported = |state| Imported { digest: found.digest.clone(), id: m.id.clone(), version: m.version.clone(), state };
        let known = tables::find(&tx, &found.digest)?;
        if known.as_ref().is_some_and(can_be_mended) {
            // Off or blocked it stays.
            tx.execute(
                "UPDATE plugins SET files = 'good', why = CASE why WHEN 'modified' THEN NULL ELSE why END, changed_by = ?2, changed_at = ?3 WHERE digest = ?1",
                params![found.digest, by.number(), now],
            )?;
            tx.commit()?;
            step("recorded");
            return Ok(imported(known.map_or(State::Disabled, |r| r.state)));
        }
        if let Some(row) = known.as_ref().filter(|r| r.state != State::Removed) {
            return Err(Refused::Known(row.state));
        }
        let bytes = m.files.iter().fold(0u64, |n, f| n.saturating_add(f.bytes));
        let (packages, waiting) = tables::waiting(&tx)?;
        room_to_wait(super::MAX_WAITING.saturating_sub(packages), super::MAX_WAITING_BYTES.saturating_sub(waiting), bytes)?;
        if known.is_some() {
            tx.execute(
                "UPDATE plugins SET state = 'waiting', why = NULL, files = 'good', grants = '{}', imported_at = ?2, changed_at = ?2, changed_by = ?3 WHERE digest = ?1",
                params![found.digest, now, by.number()],
            )?;
        } else {
            tx.execute(
                "INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, imported_at, changed_at, changed_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'waiting', ?9, ?9, ?10)",
                params![found.digest, m.id, m.version, tables::kind_word(m.kind), m.publisher, manifest_bytes, signatures, bytes, now, by.number()],
            )?;
        }
        tx.commit()?;
        step("recorded");
        Ok(imported(State::Waiting))
    }

    /// Throws a package away that waits. One that was authorized before keeps
    /// its record, because old statements name it, and so does one that was
    /// ever blocked: importing it anew must not wash that off.
    pub fn throw_away(&self, conn: &Mutex<Connection>, digest: &str, by: By, now: i64) -> Result<(), Refused> {
        let lock = self.lock()?;
        {
            let conn = locked(conn);
            let tx = begin(&conn)?;
            let row = tables::find(&tx, digest)?.ok_or(Refused::NotFound)?;
            if row.state != State::Waiting {
                return Err(Refused::State(row.state));
            }
            if row.consents > 0 || row.blocked_at.is_some() {
                tables::set_state(&tx, digest, State::Removed, Some(tables::why::PERSON), row.reason.as_deref(), by, now)?;
                tables::set_files(&tx, digest, tables::GONE)?;
            } else {
                // The line of the log names who throws it away.
                tx.execute("UPDATE plugins SET changed_by = ?2 WHERE digest = ?1", params![digest, by.number()])?;
                tx.execute("DELETE FROM plugins WHERE digest = ?1", [digest])?;
            }
            tx.commit()?;
        }
        step("thrown_away");
        self.clean_locked(conn, &lock)
    }
}

/// Its files were not the right ones: the same package again puts good files
/// there.
fn can_be_mended(row: &Row) -> bool {
    matches!(row.state, State::Disabled | State::Blocked) && row.is_modified()
}

fn room_to_wait(packages: u64, bytes: u64, needed: u64) -> Result<(), Refused> {
    if packages == 0 {
        return Err(Refused::TooManyWaiting);
    }
    if needed > bytes {
        return Err(Refused::TooMuchWaiting);
    }
    Ok(())
}

/// Reads one hostile file: every check of the format, then the files into the
/// new folder. Runs in the child.
pub(super) fn read_package(ask: &Ask) -> Result<Found, Refused> {
    let publishers = Publishers::from_bytes(ask.publishers.as_bytes())?;
    // A name with a folder in it is refused by the format, and not looked for.
    let looked_for = !ask.looked_at && !ask.name.contains(['/', '\0']) && ask.name.len() <= 200;
    if looked_for && !std::fs::symlink_metadata(ask.folder.join(&ask.name)).is_ok_and(|m| m.is_file()) {
        return Err(Refused::NoFile);
    }
    let mut package = Package::open_in(&ask.folder, &ask.name, &publishers, Purpose::Import)?;
    let (id, version) = (&package.manifest().id, &package.manifest().version);
    if !tables::can_be_logged(id, version) {
        return Err(Refused::Package(text!("The id or the version of this plugin looks like a secret, so the event log could not name it.").into()));
    }
    if !package.manifest().sends_to.is_empty() {
        return Err(Refused::Sends);
    }
    if let Some((_, state)) = ask.here.iter().find(|(d, _)| d == package.digest()) {
        return Err(Refused::Known(*state));
    }
    let needed = package.unpacked_bytes();
    if !ask.mend.iter().any(|d| d == package.digest()) {
        room_to_wait(ask.packages, ask.bytes, needed)?;
    }
    let disk = crate::room::Limits { bytes: 0, files: 0, reserve: ask.reserve };
    let store = ask.dest.parent().unwrap_or(Path::new("/"));
    disk.room(store, needed).map_err(|_| Refused::NoRoom)?;
    let verified = package.extract(&ask.dest).map_err(|e| {
        // The format does not say which error of the disk it was.
        if e.kind == Kind::Io && disk.room(store, needed).is_err() { Refused::NoRoom } else { e.into() }
    })?;
    Ok(Found { digest: verified.digest().to_string(), manifest: base64(verified.manifest_bytes()), signatures: base64(verified.signatures()) })
}

/// Lets the program that `command` starts hold the lock too, until it ends.
pub(super) fn hold_in(command: &mut Command, lock: &Lock) {
    use std::os::unix::process::CommandExt;
    let Some(fd) = lock.0.as_ref().map(File::as_raw_fd) else { return };
    // SAFETY: fcntl may be called between fork and exec; the descriptor is
    // open in the child, a copy of the one that `lock` keeps open here.
    unsafe {
        command.pre_exec(move || if libc::fcntl(fd, libc::F_SETFD, 0) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) });
    }
}

/// The child: one [`Ask`] on its input, one answer on its output.
pub fn child_main() -> i32 {
    let mut asked = Vec::new();
    if std::io::stdin().take(MAX_ASK).read_to_end(&mut asked).is_err() {
        return 1;
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(&asked) else { return 2 };
    let answer = read_package(&ask);
    match serde_json::to_vec(&answer) {
        Ok(a) if std::io::stdout().write_all(&a).is_ok() => 0,
        _ => 1,
    }
}

/// [`read_package`] in a process of its own, with limits of memory, time and
/// file size, without the server's environment. An answer that is late, too
/// long or not understood is [`Refused::Reader`].
fn read_in_child(ask: &Ask, lock: &Lock) -> Result<Found, Refused> {
    let mut line: Vec<String> = Vec::new();
    let [prlimit, size, _, core, end] = crate::room::prlimit(&crate::room::Limits { bytes: koval_plugin_format::manifest::MAX_ZIP, files: 0, reserve: 0 });
    if Path::new(&prlimit).is_file() {
        line.extend([prlimit, size, format!("--as={ADDRESS_SPACE}"), format!("--cpu={CPU_SECONDS}"), core, end]);
    }
    line.extend([format!("/proc/{}/exe", std::process::id()), SUBCOMMAND.to_string()]);
    let mut command = Command::new(&line[0]);
    command.args(&line[1..]).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // The reserve is looked at on the disk of the database too.
    if let Some(db) = std::env::var_os("KOVAL_DB") {
        command.env("KOVAL_DB", db);
    }
    hold_in(&mut command, lock);
    let request = serde_json::to_vec(ask).map_err(|e| Refused::Failed(e.to_string()))?;
    let mut child = command.spawn()?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let reader = std::thread::spawn(move || {
        // A child that ended early is seen by its status.
        let _ = stdin.map(|mut i| i.write_all(&request));
        let mut answer = Vec::new();
        let _ = stdout.map(|o| o.take(MAX_ANSWER + 1).read_to_end(&mut answer));
        answer
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let answer = reader.join().map_err(|_| Refused::Reader)?;
    if !status.is_some_and(|s| s.success()) || answer.len() as u64 > MAX_ANSWER {
        return Err(Refused::Reader);
    }
    serde_json::from_slice::<Result<Found, Refused>>(&answer).map_err(|_| Refused::Reader)?
}
