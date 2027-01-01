//! The store by digest, and how a package gets into it.
//!
//! `<folder>/import/` is where somebody with access to the server lays
//! packages; `<folder>/store/<digest>/<number>` is ours alone. A file of the
//! import folder is asked for by name only, opened once, and never used again.
//!
//! **Who reads what.** The package is a stranger's file. The server opens it
//! and gives the open file to a child in a sandbox (bwrap: no network, no file
//! but the system's programs, read-only), which makes every check of the
//! format and answers with the manifest and the signatures. The server
//! verifies these itself, and then copies the files from the same open file:
//! where they lie and what they hold follows from the signed list alone.
//! **Without the sandbox nothing is imported.**
//!
//! **An import can be repeated.** Copy into `.new-…`, rename to the digest,
//! record: in this order, so that a crash leaves a complete plugin with its
//! record, or folders without one, which [`Store::clean`] deletes. All of it
//! happens under a lock on `store/.lock`, which the child does not get.

use super::tables::{self, Row};
use super::{begin, locked, step, By, Refused, State};
use base64::Engine as _;
use koval_lang::text;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package::{check_name, check_stored, copy_entry, open_file_in, Package};
use koval_plugin_format::publisher::{Publishers, Purpose};
use koval_provenance::keys::KeyState;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha384};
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
const READ_AT_LEAST: Duration = Duration::from_secs(60);
/// Bytes a second that any disk and processor should manage. The child reads
/// the package once; 825 MiB took 13 seconds for reading and copying (release
/// build, one desktop).
const READ_RATE: u64 = 5 << 20;
const CPU_SECONDS: u64 = 600;
const ADDRESS_SPACE: u64 = 2 << 30;
/// Threads and processes together. Tried on Linux 7.0: counted for the
/// sandbox alone, because it is a user namespace of its own.
const PROCESSES: u32 = 32;
const OPEN_FILES: u32 = 64;
/// The largest answer: a manifest, the signatures, in base64.
const MAX_ANSWER: u64 = 4 << 20;
/// What is kept of the child's error messages.
const MAX_SAID: u64 = 4096;
/// The largest request: the set of publishers.
const MAX_ASK: u64 = 64 << 20;

const NEW: &str = ".new-";
const OLD: &str = ".old-";

/// What the child is asked about the file it was given.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    name: String,
    publishers: String,
    /// Digests that somebody has consented to and whose files are not the
    /// right ones any more: good files for exactly these may also be signed
    /// with a key that has retired since.
    agreed: Vec<String>,
}

/// What the child found: a package whose signatures and files are right.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Found {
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
    /// What the look into its files ended with; the findings stand with the
    /// plugin.
    pub result: Option<String>,
}

#[derive(Debug)]
pub struct Store {
    import: PathBuf,
    store: PathBuf,
    pub(super) reserve: u64,
    /// The program that makes the sandbox.
    sandbox: PathBuf,
    /// Tests read in their own process: there is no server binary to start.
    here: bool,
    /// What such a test finds in every package.
    #[cfg(test)]
    pub(super) found_here: Option<String>,
}

/// The held lock of the store. A program that another thread is starting has a
/// copy of every open file for a moment, and a lock lasts as long as a copy:
/// so it is given back in words, not only by closing the file.
pub(super) struct Lock(pub(super) File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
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
        let store = Store { import: folder.join("import"), store: folder.join("store"), reserve, sandbox: "bwrap".into(), here: false, #[cfg(test)] found_here: None };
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

    /// Reads in a process of its own, started by `sandbox`.
    #[cfg(test)]
    pub(super) fn open_with(folder: &Path, sandbox: PathBuf) -> Result<Store, Refused> {
        Ok(Store { sandbox, reserve: 0, ..Store::open(folder)? })
    }

    /// Where packages are put for an import.
    pub fn import_folder(&self) -> &Path {
        &self.import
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
            Ok(()) => Ok(Lock(file)),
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
            // A link is deleted itself, never what it leads to. What cannot be
            // deleted takes room and nothing else: it stops no import.
            let gone = if entry.file_type()?.is_dir() { remove_tree(&entry.path()) } else { std::fs::remove_file(entry.path()) };
            if let Err(e) = gone {
                tracing::warn!("plugin store: {} cannot be deleted, an administrator has to do it: {e}", entry.path().display());
            }
        }
        Ok(())
    }

    fn sync(&self) -> Result<(), Refused> {
        Ok(File::open(&self.store)?.sync_all()?)
    }

    fn ask(&self, conn: &Mutex<Connection>, name: &str) -> Result<Ask, Refused> {
        let conn = locked(conn);
        let publishers = tables::publishers(&conn)?.to_bytes()?;
        Ok(Ask {
            name: name.to_string(),
            publishers: String::from_utf8(publishers).map_err(|e| Refused::Failed(e.to_string()))?,
            agreed: tables::list(&conn)?.into_iter().filter(|r| can_be_mended(r) && r.consents > 0).map(|r| r.digest).collect(),
        })
    }

    fn open_package(&self, name: &str) -> Result<File, Refused> {
        // A name with a folder in it is refused by the format, and not looked for.
        let looked_for = !name.contains(['/', '\0']) && name.len() <= 200;
        if looked_for && !std::fs::symlink_metadata(self.import.join(name)).is_ok_and(|m| m.is_file()) {
            return Err(Refused::NoFile);
        }
        Ok(open_file_in(&self.import, name)?)
    }

    /// Takes the package `name` of the import folder into `waiting`. Takes
    /// long (it reads up to 2 GiB, twice) and holds the database only for
    /// moments: call it where a thread may wait.
    pub fn import(&self, conn: &Mutex<Connection>, name: &str, by: By, now: i64) -> Result<Imported, Refused> {
        let lock = self.lock()?;
        self.clean_locked(conn, &lock)?;
        step("locked");
        let file = self.open_package(name)?;
        let ask = self.ask(conn, name)?;
        let found = if self.here { read_package(&file, &ask) } else { read_in_child(&self.sandbox, &file, &ask) };
        let done = found.and_then(|found| {
            step("read");
            self.take(conn, &file, name, &found, by, now)
        });
        // Nothing of a refused package stays, and nothing of the files that
        // were replaced. What cannot be deleted now goes with the next import.
        if let Err(e) = self.clean_locked(conn, &lock) {
            tracing::warn!("plugin store: {}", e.said().en);
        }
        done
    }

    /// From the child's answer to the record. The answer is believed in
    /// nothing: signatures and rules are looked at here, before the files are
    /// copied and again when they are recorded.
    fn take(&self, conn: &Mutex<Connection>, file: &File, name: &str, found: &Found, by: By, now: i64) -> Result<Imported, Refused> {
        let (manifest_bytes, signatures) = (from_base64(&found.manifest)?, from_base64(&found.signatures)?);
        let digest = Manifest::digest(&manifest_bytes);
        let m = {
            let conn = locked(conn);
            let m = check_stored(&manifest_bytes, &signatures, &tables::publishers(&conn)?, &digest)?;
            check_name(name, &m)?;
            admit(&conn, &m, &digest)?;
            m
        };
        let bytes = unpacked(&m);
        crate::room::Limits { bytes: 0, files: 0, reserve: self.reserve }.room(&self.store, bytes).map_err(|_| Refused::NoRoom)?;
        let new = self.store.join(format!("{NEW}{}", uuid::Uuid::new_v4()));
        copy_all(file, &m, &manifest_bytes, &signatures, &new)?;
        let findings = self.look(&m, &manifest_bytes, &new)?;
        step("looked");

        let conn = locked(conn);
        let tx = begin(&conn)?;
        // A key may have been revoked while the files were copied. Only what is
        // still let in takes the place of the files that are there.
        check_stored(&manifest_bytes, &signatures, &tables::publishers(&tx)?, &digest)?;
        let known = admit(&tx, &m, &digest)?;
        let placed = Placed::put(self, &new, &digest)?;
        step("renamed");
        let mut state = State::Waiting;
        match &known {
            Some(row) if row.state != State::Removed => {
                // Off or blocked it stays.
                state = row.state;
                tx.execute(
                    "UPDATE plugins SET files = 'good', findings = ?4, why = CASE why WHEN 'modified' THEN NULL ELSE why END, changed_by = ?2, changed_at = ?3 WHERE digest = ?1",
                    params![digest, by.number(), now, findings],
                )?;
            }
            Some(_) => {
                tx.execute(
                    "UPDATE plugins SET state = 'waiting', why = NULL, files = 'good', findings = ?4, grants = '{}', imported_at = ?2, changed_at = ?2, changed_by = ?3 WHERE digest = ?1",
                    params![digest, now, by.number(), findings],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, imported_at, changed_at, changed_by, findings)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'waiting', ?9, ?9, ?10, ?11)",
                    params![digest, m.id, m.version, tables::kind_word(m.kind), m.publisher, manifest_bytes, signatures, bytes, now, by.number(), findings],
                )?;
            }
        }
        tx.commit()?;
        placed.stay();
        step("recorded");
        let result = tables::findings(&conn, &digest)?.map(|(r, _)| r.result().to_string());
        Ok(Imported { digest, id: m.id.clone(), version: m.version.clone(), state, result })
    }

    /// The findings as they are stored. They refuse nothing.
    fn look(&self, m: &Manifest, manifest: &[u8], files: &Path) -> Result<Option<String>, Refused> {
        #[cfg(test)]
        if self.here {
            return Ok(self.found_here.clone());
        }
        let work = self.store.join(format!("{NEW}{}", uuid::Uuid::new_v4()));
        let report = super::look::look(&self.sandbox, m, manifest, files, &work, self.reserve)?;
        serde_json::to_string(&report).map(Some).map_err(|e| Refused::Failed(e.to_string()))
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

/// The folder of a plugin with new files. Until [`Placed::stay`] it goes back to
/// what it was when this is dropped, so that files and record change together.
/// A crash in between leaves good files with the old record, which switches
/// nothing on.
struct Placed<'a> {
    store: &'a Store,
    folder: PathBuf,
    /// Where the files are that were there before.
    old: Option<PathBuf>,
    /// The new files are at their place.
    came: bool,
    stays: bool,
}

impl<'a> Placed<'a> {
    fn put(store: &'a Store, new: &Path, digest: &str) -> Result<Placed<'a>, Refused> {
        let mut placed = Placed { store, folder: store.folder(digest), old: None, came: false, stays: false };
        // Of a plugin whose files were found to be modified, or gone.
        if std::fs::symlink_metadata(&placed.folder).is_ok() {
            let old = store.store.join(format!("{OLD}{}", uuid::Uuid::new_v4()));
            std::fs::rename(&placed.folder, &old)?;
            placed.old = Some(old);
            step("aside");
        }
        std::fs::rename(new, &placed.folder)?;
        placed.came = true;
        store.sync()?;
        Ok(placed)
    }

    fn stay(mut self) {
        self.stays = true;
    }
}

impl Drop for Placed<'_> {
    fn drop(&mut self) {
        if self.stays {
            return;
        }
        if self.came {
            // Under a name that the clean-up knows.
            let _ = std::fs::rename(&self.folder, self.store.store.join(format!("{NEW}{}", uuid::Uuid::new_v4())));
        }
        if let Some(old) = &self.old {
            if let Err(e) = std::fs::rename(old, &self.folder).map_err(Refused::from).and_then(|()| self.store.sync()) {
                tracing::error!("plugin store: the files of a plugin could not be put back: {e:?}");
            }
        }
    }
}

/// Its files were not the right ones: the same package again puts good files
/// there.
fn can_be_mended(row: &Row) -> bool {
    matches!(row.state, State::Disabled | State::Blocked) && row.is_modified()
}

fn unpacked(m: &Manifest) -> u64 {
    m.files.iter().fold(0u64, |n, f| n.saturating_add(f.bytes))
}

/// Also a folder with an image that was being unpacked, which may hold closed
/// folders.
pub(super) fn remove_tree(dir: &Path) -> std::io::Result<()> {
    koval_plugin_check::image::open_up(dir);
    std::fs::remove_dir_all(dir)
}

/// The rules for a package whose signatures are right, against the database as
/// it is now. Gives the record that is here already, which then gets good
/// files or, removed before, waits again.
fn admit(conn: &Connection, m: &Manifest, digest: &str) -> Result<Option<Row>, Refused> {
    let known = tables::find(conn, digest)?;
    let mend = known.as_ref().is_some_and(can_be_mended);
    let key = tables::key_state(&tables::publishers(conn)?, m);
    let agreed = mend && known.as_ref().is_some_and(|r| r.consents > 0);
    if key != KeyState::Active && !(agreed && key == KeyState::Retired) {
        return Err(Refused::Key);
    }
    if !tables::can_be_logged(&m.id, &m.version) {
        return Err(Refused::Package(text!("The id or the version of this plugin looks like a secret, so the event log could not name it.").into()));
    }
    if !m.sends_to.is_empty() {
        return Err(Refused::Sends);
    }
    if let Some(first) = tables::list(conn)?.into_iter().find(|r| r.id == m.id && r.publisher != m.publisher) {
        return Err(Refused::OtherPublisher(first.publisher));
    }
    if mend {
        return Ok(known);
    }
    if let Some(row) = known.as_ref().filter(|r| r.state != State::Removed) {
        return Err(Refused::Known(row.state));
    }
    let (packages, waiting) = tables::waiting(conn)?;
    if packages >= super::MAX_WAITING {
        return Err(Refused::TooManyWaiting);
    }
    if unpacked(m) > super::MAX_WAITING_BYTES.saturating_sub(waiting) {
        return Err(Refused::TooMuchWaiting);
    }
    Ok(known)
}

/// Every file into the new folder `new`, under its number, on the disk when
/// this returns.
fn copy_all(file: &File, m: &Manifest, manifest: &[u8], signatures: &[u8], new: &Path) -> Result<(), Refused> {
    std::fs::DirBuilder::new().mode(0o700).create(new)?;
    for index in 0..m.files.len() {
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(new.join(index.to_string()))?;
        let mut full = None;
        let copied = copy_entry(file, m, manifest, signatures, index, &mut Noted { out: &mut out, failed: &mut full });
        // The format does not say which error of the disk it was.
        if let Some(e) = full {
            return Err(e.into());
        }
        copied?;
        out.sync_all()?;
        step("copying");
    }
    Ok(File::open(new)?.sync_all()?)
}

/// Writes, and keeps the error of the disk.
struct Noted<'a> {
    out: &'a mut File,
    failed: &'a mut Option<std::io::Error>,
}

impl Write for Noted<'_> {
    fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
        self.out.write(part).map_err(|e| {
            let kind = e.kind();
            if kind != std::io::ErrorKind::Interrupted {
                *self.failed = Some(e);
            }
            kind.into()
        })
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

/// Reads one hostile file: every check of the format, the files included.
/// Writes nothing. Runs in the child.
fn read_package(file: &File, ask: &Ask) -> Result<Found, Refused> {
    let publishers = Publishers::from_bytes(ask.publishers.as_bytes())?;
    let open = |purpose| Ok::<_, Refused>(Package::from_file(file.try_clone()?, &publishers, purpose));
    let mut package = match open(Purpose::Import)? {
        Ok(p) => p,
        Err(e) => {
            let mut found = Err(e);
            for digest in &ask.agreed {
                if let Ok(p) = open(Purpose::Authorized(digest))? {
                    found = Ok(p);
                    break;
                }
            }
            found?
        }
    };
    check_name(&ask.name, package.manifest())?;
    let verified = package.verify_files()?;
    Ok(Found { manifest: base64(verified.manifest_bytes()), signatures: base64(verified.signatures()) })
}

/// The child: descriptor number `args[0]` is the package, one [`Ask`] comes on
/// its input, one answer goes to its output.
#[expect(clippy::disallowed_methods, reason = "the answer of a helper process")]
pub fn child_main(args: &[String]) -> i32 {
    use std::os::fd::FromRawFd;
    let Some(fd) = args.first().and_then(|n| n.parse::<i32>().ok()).filter(|n| *n > 2) else { return 2 };
    // SAFETY: fcntl only asks; the number is this process's own from here on.
    if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        return 2;
    }
    // SAFETY: open, as just seen, and nothing else in this program owns it.
    let file = unsafe { File::from_raw_fd(fd) };
    let mut asked = Vec::new();
    if std::io::stdin().take(MAX_ASK).read_to_end(&mut asked).is_err() {
        return 1;
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(&asked) else { return 2 };
    let answer = read_package(&file, &ask);
    match serde_json::to_vec(&answer) {
        Ok(a) if std::io::stdout().write_all(&a).is_ok() => 0,
        _ => 1,
    }
}

/// The sandbox, up to the program that runs in it: no network, no process and
/// no file of this computer but its system folders and `folders` (here, there),
/// read-only; no capability;
/// limits of memory and processor time; no byte can be written. (It can empty
/// the file it was given, by opening it again through /proc/self/fd: a package
/// of the import folder, or the stored image of a plugin. That loses the file
/// and brings nothing in: the server compares what it copies.)
pub(super) fn sandbox_args(folders: &[(&Path, &str)]) -> Vec<String> {
    let mut a: Vec<String> = ["--unshare-all", "--die-with-parent", "--clearenv", "--new-session", "--cap-drop", "ALL"].map(String::from).to_vec();
    a.extend(crate::fetch::system_dirs());
    for (from, to) in folders {
        a.extend(["--ro-bind".to_string(), from.to_string_lossy().into_owned(), to.to_string()]);
    }
    // The program is started, and the package read, through /proc/self/fd.
    a.extend(["--proc", "/proc", "--remount-ro", "/", "--chdir", "/", "--"].map(String::from));
    let [prlimit, size, _, core, end] = crate::room::prlimit(&crate::room::Limits { bytes: 0, files: 0, reserve: 0 });
    a.extend([prlimit, size, format!("--as={ADDRESS_SPACE}"), format!("--cpu={CPU_SECONDS}"), format!("--nproc={PROCESSES}"), format!("--nofile={OPEN_FILES}"), core, end]);
    a
}

/// Hands open files on to the program that `command` starts, under the same
/// numbers, and no other: also not one that this process got from the program
/// that started it. Only there: no program that another thread starts gets them.
pub(super) fn hand_on(command: &mut Command, fds: Vec<i32>) {
    use std::os::unix::process::CommandExt;
    // SAFETY: fcntl may be called between fork and exec; whoever calls keeps
    // the files open until the program was started.
    unsafe {
        command.pre_exec(move || {
            if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC) != 0 {
                // Linux before 5.11.
                let mut most = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                if libc::getrlimit(libc::RLIMIT_NOFILE, &mut most) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                for fd in 3..i32::try_from(most.rlim_cur).unwrap_or(i32::MAX) {
                    libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                }
            }
            for fd in &fds {
                if libc::fcntl(*fd, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

/// [`read_package`] in a process of its own, in the sandbox. An answer that is
/// late, too long or not understood is [`Refused::Reader`]; a sandbox that
/// cannot be made is [`Refused::NoSandbox`], and nothing is read without it.
fn read_in_child(sandbox: &Path, file: &File, ask: &Ask) -> Result<Found, Refused> {
    // The running program, also after an upgrade replaced its file.
    let program = File::open("/proc/self/exe")?;
    let (program_fd, file_fd) = (program.as_raw_fd(), file.as_raw_fd());
    let request = serde_json::to_vec(ask).map_err(|e| Refused::Failed(e.to_string()))?;
    let call = [format!("/proc/self/fd/{program_fd}"), SUBCOMMAND.to_string(), file_fd.to_string()];
    let ended = in_sandbox(sandbox, &[], &[&program, file], &call, request, MAX_ANSWER, time_to_read(file.metadata()?.len()))?;
    if !ended.good {
        return Err(Refused::Reader);
    }
    serde_json::from_slice::<Result<Found, Refused>>(&ended.answer).map_err(|_| Refused::Reader)?
}

/// The lock of the store is held meanwhile, so a child that only waits may not
/// have long: a minute, and more for what is large (2 GiB: 8 minutes).
pub(super) fn time_to_read(bytes: u64) -> Duration {
    READ_AT_LEAST + Duration::from_secs(bytes.min(koval_plugin_format::manifest::MAX_ZIP) / READ_RATE)
}

/// How a program in the sandbox ended.
pub(super) struct Ended {
    /// By itself, in time, with status 0 and no longer answer than allowed.
    pub(super) good: bool,
    status: Option<i32>,
    pub(super) answer: Vec<u8>,
    /// The beginning of its error output: its own words.
    said: Vec<u8>,
}

/// Runs `call` in the sandbox of [`sandbox_args`] with these open files, under
/// the numbers they have here. Only a sandbox that cannot be made is an error.
pub(super) fn in_sandbox(sandbox: &Path, folders: &[(&Path, &str)], files: &[&File], call: &[String], request: Vec<u8>, most: u64, timeout: Duration) -> Result<Ended, Refused> {
    let mut command = Command::new(sandbox);
    command.args(sandbox_args(folders)).args(call);
    // For finding bwrap only: the sandbox clears what the program sees.
    command.env_clear().envs(std::env::var_os("PATH").map(|p| ("PATH", p))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hand_on(&mut command, files.iter().map(|f| f.as_raw_fd()).collect());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => {
            tracing::error!("plugin store: {}: {e}", sandbox.display());
            return Err(Refused::NoSandbox);
        }
        Err(e) => return Err(e.into()),
    };
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let errors = std::thread::spawn(move || {
        let mut said = Vec::new();
        if let Some(mut e) = stderr {
            let _ = (&mut e).take(MAX_SAID).read_to_end(&mut said);
            let _ = std::io::copy(&mut e, &mut std::io::sink());
        }
        said
    });
    // Asked and heard at the same time: it may answer before it has read all.
    // A child that ended early is seen by its status.
    let asker = std::thread::spawn(move || drop(stdin.map(|mut i| i.write_all(&request))));
    let reader = std::thread::spawn(move || {
        let mut answer = Vec::new();
        let _ = stdout.map(|o| o.take(most + 1).read_to_end(&mut answer));
        answer
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let _ = asker.join();
    let answer = reader.join().map_err(|_| Refused::Reader)?;
    let said = errors.join().unwrap_or_default();
    let good = status.is_some_and(|s| s.success()) && answer.len() as u64 <= most;
    if !good {
        let words = koval_plugin_format::text::clean_line(&String::from_utf8_lossy(&said), 300);
        tracing::warn!("plugin store: the process in the sandbox ended with {status:?}: {words}");
        if !can_be_made(sandbox) {
            return Err(Refused::NoSandbox);
        }
    }
    Ok(Ended { good, status: status.and_then(|s| s.code()), answer, said })
}

/// Whether the sandbox can start a program that does nothing. Asked after a
/// failure: the words of what ran in it are a stranger's.
fn can_be_made(sandbox: &Path) -> bool {
    let mut command = Command::new(sandbox);
    command.args(sandbox_args(&[])).arg("/usr/bin/true");
    command.env_clear().envs(std::env::var_os("PATH").map(|p| ("PATH", p))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hand_on(&mut command, Vec::new());
    command.status().is_ok_and(|s| s.success())
}

/// What `tool` (unsquashfs) prints for the file `name` of the squashfs image
/// `image`, which a publisher made: read in the sandbox. `None`: there is no
/// such file in it. An image that cannot be read is an error.
pub(crate) fn file_of_image(tool: &str, image: &Path, sha384: &str, name: &str, most: u64) -> Result<Option<Vec<u8>>, Refused> {
    let mut file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(image)?;
    if !file.metadata()?.is_file() {
        return Err(Refused::Modified);
    }
    // The same open file is hashed and then read.
    let mut sha = Sha384::new();
    std::io::copy(&mut file, &mut sha)?;
    if koval_provenance::hex(&sha.finalize()) != sha384 {
        return Err(Refused::Modified);
    }
    let path = format!("/proc/self/fd/{}", file.as_raw_fd());
    // Small caches: the address space is limited.
    let call = [tool, "-processors", "1", "-data-queue", "16", "-frag-queue", "16", "-cat", &path, name].map(String::from);
    let ended = in_sandbox(Path::new("bwrap"), &[], &[&file], &call, Vec::new(), most, Duration::from_secs(60))?;
    match ended.good {
        true => Ok(Some(ended.answer)),
        // How unsquashfs says it (4.6.1; read in its answers, not documented).
        false if ended.status == Some(2) && ended.answer.is_empty() && ended.said.starts_with(b"cat: no matches for ") => Ok(None),
        false => Err(Refused::Reader),
    }
}
