//! What this server itself runs, compared with the same advisories as the
//! builds: the Debian packages in its build images and the Cargo of its Rust
//! image. The kernel of the VMs, Firecracker and the Rust compiler are named with
//! their versions; the data here do not speak of them.
//!
//! Debian lists every weakness, also the hundreds of a fresh image that it has
//! not repaired. Only one that has a repair is an alert: a new image ends it. The
//! others are counted.
//!
//! The data of Debian are large, so they are read for this alone, reduced to the
//! packages that are here, and let go again.

use super::{alerts, exceptions, Guard, MAX_FINDINGS};
use crate::advisories::check::{self, Kind, Policy, Repairs, MAX_SKEW_SECS};
use crate::advisories::components::{debian_packages, Component, Inventory, Source};
use crate::advisories::database::{clean, manifest_of, Database, DbError, Dates, Limits};
use crate::clock;
use rusqlite::{params, Connection};
use schema::guard::{GuardFinding, GuardServer, GuardServerEvent, GuardServerFinding, GuardServerThing};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const EVENT: &str = "guard.server_alert";
const READ: &[&str] = &["crates.io", "Debian"];
const MAX_SENT: usize = 50;
/// So long a program that looks into one of the files may take, and so much of
/// its answer is read (`worker::run_with_timeout` keeps no more).
const SECONDS: u64 = 120;
const MAX_ANSWER: usize = 16 << 20;
/// So much of the file of a kernel is searched for its version.
const MAX_KERNEL: u64 = if cfg!(test) { 4 << 20 } else { 256 << 20 };

/// Where the things are that the server runs. Those that are not set are left out.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// `image_c`, `image_rust`: the root images of the settings.
    pub images: Vec<(&'static str, PathBuf)>,
    /// `block_<name>`: the blocks of the settings, which list their packages as
    /// an image does.
    pub blocks: Vec<(String, PathBuf)>,
    pub kernel: Option<PathBuf>,
    pub firecracker: Option<PathBuf>,
}

impl Places {
    pub fn of(cfg: &crate::sandbox::Config) -> Places {
        if cfg.mode == crate::sandbox::Mode::HostUnsafeDev {
            return Places::default();
        }
        let images = [("image_rust", Some(cfg.rootfs.clone()).filter(|p| !p.as_os_str().is_empty())), ("image_c", cfg.rootfs_c.clone())];
        let blocks = cfg.installed.iter().map(|(name, p)| (format!("block_{name}"), p.clone())).collect();
        Places { blocks, images: images.into_iter().filter_map(|(w, p)| Some((w, p?))).collect(), kernel: Some(cfg.kernel.clone()), firecracker: Some(cfg.firecracker.clone()) }
    }

    /// Changes when one of the files is another one.
    fn mark(&self) -> String {
        let files = self.images.iter().map(|i| &i.1).chain(self.blocks.iter().map(|b| &b.1)).chain(&self.kernel).chain(&self.firecracker);
        files.map(|p| format!("{}:{:?};", p.display(), which(p))).collect()
    }
}

/// Which file a name stands for now: another one has another answer, also of the
/// same size and time.
fn which(p: &Path) -> Option<(u64, u64, u64, i64, i64)> {
    std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

/// What a program says about a file, within limits of time and size.
fn answer(program: &Path, args: &[&str], seconds: u64) -> Result<Vec<u8>, String> {
    let program = program.to_str().ok_or("a path that is not text")?;
    let out = crate::worker::run_with_timeout(program, args, &Default::default(), Path::new("."), seconds).map_err(|e| e.to_string())?;
    match out.status.success() && !out.stdout.is_empty() && out.stdout.len() < MAX_ANSWER {
        true => Ok(out.stdout),
        false => Err("no answer that can be read".to_string()),
    }
}

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guard_server (
            component TEXT NOT NULL,
            version TEXT NOT NULL,
            advisory TEXT NOT NULL,
            since TEXT NOT NULL,
            PRIMARY KEY(component, version, advisory)
         );",
    )
}

/// One file of a root image. The image is of the server's administrator.
fn of_image(image: &Path, name: &str) -> Result<String, String> {
    let tool = ["/usr/bin/unsquashfs", "/usr/sbin/unsquashfs", "/bin/unsquashfs"].into_iter().find(|p| Path::new(p).is_file()).ok_or("unsquashfs is not installed")?;
    let path = image.to_str().ok_or("a path that is not text")?;
    let bytes = answer(Path::new(tool), &["-cat", path, name], SECONDS).map_err(|_| format!("the image has no {name}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// What an image holds: its Debian packages and its Cargo.
fn parts_of_image(read: &dyn Fn(&str) -> Result<String, String>) -> Result<(Vec<Component>, Option<String>), String> {
    let system = read("etc/os-release")?;
    let line = |key: &str| system.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim_matches('"').to_string());
    let release = line("VERSION_ID=").filter(|r| line("ID=").as_deref() == Some("debian") && !r.is_empty()).ok_or("the image is not of Debian")?;
    let mut parts = debian_packages(&read("var/lib/dpkg/status")?, &release)?;
    // The manifest of the Rust release, as rustup installs by it.
    let rust = read("etc/koval/channel-rust-*.toml").ok();
    let version = |package: &str| {
        let (_, rest) = rust.as_ref()?.split_once(&format!("\n[pkg.{package}]\n"))?;
        let word = rest.lines().take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix("version = \""))?;
        Some(clean(word.split([' ', '"']).next()?, 40))
    };
    parts.extend(version("cargo").map(|v| Component { tests_only: false, name: "cargo".into(), version: Some(v), source: Source::CratesIo }));
    Ok((parts, version("rust")))
}

/// `Linux version 6.18.71 ...` in the file of a kernel.
fn kernel_version(path: &Path) -> Option<String> {
    const WORD: &[u8] = b"Linux version ";
    // A kernel says it early; whatever else stands there is not read to its end.
    let mut file = std::fs::File::open(path).ok()?.take(MAX_KERNEL);
    let (mut held, mut piece) = (Vec::new(), vec![0; 1 << 20]);
    loop {
        let n = file.read(&mut piece).ok()?;
        if n == 0 {
            return None;
        }
        held.extend_from_slice(&piece[..n]);
        for at in held.windows(WORD.len() + 40).enumerate().filter(|(_, w)| w.starts_with(WORD)).map(|(i, _)| i + WORD.len()) {
            let word: String = held[at..at + 40].iter().map(|b| char::from(*b)).take_while(|c| c.is_ascii_alphanumeric() || ".-+".contains(*c)).collect();
            if word.starts_with(|c: char| c.is_ascii_digit()) {
                return Some(word);
            }
        }
        // The word may stand across two pieces.
        held.drain(..held.len().saturating_sub(WORD.len() + 40));
    }
}

fn firecracker_version(path: &Path) -> Option<String> {
    let text = String::from_utf8_lossy(&answer(path, &["--version"], SECONDS).ok()?).into_owned();
    Some(clean(text.lines().next()?.strip_prefix("Firecracker v")?, 40))
}

fn file_name(p: &Path) -> String {
    clean(&p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(), 100)
}

/// Reads one file of an image.
type Read<'a> = &'a dyn Fn(&Path, &str) -> Result<String, String>;

/// The things with their versions, and each part with the images it is in.
fn look(places: &Places, read: Read) -> (Vec<GuardServerThing>, BTreeMap<Component, BTreeSet<String>>) {
    let mut things = Vec::new();
    let mut parts: BTreeMap<Component, BTreeSet<String>> = BTreeMap::new();
    let blocks = places.blocks.iter().map(|(what, path)| (what.as_str(), path));
    for (what, path) in places.images.iter().map(|(what, path)| (*what, path)).chain(blocks) {
        let mut thing = GuardServerThing { what: what.to_string(), file: file_name(path), compared: true, ..Default::default() };
        // The files are read one by one: all have to come from the same image.
        let before = which(path);
        let all = parts_of_image(&|name| read(path, name)).and_then(|all| if which(path) == before { Ok(all) } else { Err("the image was replaced while it was read".to_string()) });
        match all {
            Ok((found, rust)) => {
                thing.parts = found.len();
                for c in found {
                    parts.entry(c).or_default().insert(what.to_string());
                }
                // The image for Rust has to name its Cargo; the other has none.
                let cargo = parts.iter().any(|(c, places)| c.source == Source::CratesIo && places.contains(what));
                if what == "image_rust" && !cargo {
                    thing.problem = Some("the image does not name the version of its Cargo".to_string());
                }
                things.push(thing);
                things.extend(rust.map(|v| GuardServerThing { what: "rust".into(), version: Some(v), ..Default::default() }));
            }
            Err(why) => {
                (thing.compared, thing.problem) = (false, Some(why));
                things.push(thing);
            }
        }
    }
    for (what, path, version) in [("kernel", &places.kernel, kernel_version as fn(&Path) -> _), ("firecracker", &places.firecracker, firecracker_version)] {
        things.extend(path.as_ref().map(|p| GuardServerThing { what: what.into(), file: file_name(p), version: version(p), ..Default::default() }));
    }
    (things, parts)
}

/// What the last look found, and what it depends on.
#[derive(Default)]
pub struct Watched {
    /// What was looked at last, and what could be read of it.
    seen: Mutex<Option<(String, Vec<GuardServerThing>)>>,
    found: Mutex<Option<GuardServer>>,
}

impl Watched {
    pub fn found(&self) -> Option<GuardServer> {
        self.found.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The same data have another date, or have got old.
    fn dated(&self, guard: &Guard, data: &Dates) {
        if let Some(s) = self.found.lock().unwrap_or_else(|e| e.into_inner()).as_mut().filter(|s| s.database.state == "ok") {
            let (age, stale) = check::age(clock::unix_now(), data.fetched_unix, data.newest_unix, guard.settings.max_age_days);
            (s.database.fetched_at, s.database.age_days, s.database.stale) = (Some(data.fetched_at.clone()), Some(age), stale);
        }
    }

    /// The data went away since the last look: what was found stays, and it is no
    /// longer said that nothing else is known.
    fn without_data(&self, missing: bool) {
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(s) = self.found.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            s.database.state = if missing { "missing" } else { "damaged" }.to_string();
        }
    }
}

/// Looks again when the data or one of the files is new. Returns what to send.
pub fn tick(guard: &Guard, places: &Places, conn: &Mutex<Connection>) -> Result<Vec<alerts::Message>, rusqlite::Error> {
    tick_by(guard, places, conn, &of_image)
}

fn tick_by(guard: &Guard, places: &Places, conn: &Mutex<Connection>, read: Read) -> Result<Vec<alerts::Message>, rusqlite::Error> {
    if places.images.is_empty() && places.blocks.is_empty() {
        return Ok(Vec::new());
    }
    let data = match manifest_of(&guard.settings.dir, READ) {
        // A date from the future: nothing would be compared.
        Ok(m) if clock::unix_now().saturating_sub(m.fetched_unix) >= -MAX_SKEW_SECS => m,
        other => {
            guard.server.without_data(matches!(other, Err(DbError::Missing(_))));
            return Ok(Vec::new());
        }
    };
    guard.server.dated(guard, &data);
    // Only a new date of the same data: nothing is read again.
    let mark = format!("{}|{}", data.revision, places.mark());
    let mut seen = guard.server.seen.lock().unwrap_or_else(|e| e.into_inner());
    let last = seen.as_ref().filter(|s| s.0 == mark).map(|s| &s.1);
    if last.is_some_and(|things| things.iter().all(|t| t.problem.is_none())) {
        return Ok(Vec::new());
    }
    let (things, parts) = look(places, read);
    // An image that could not be read is looked at each time, for its file does not
    // change when the reason is another; the data are read again only when it can.
    if last == Some(&things) {
        return Ok(Vec::new());
    }
    let (read, messages) = compare(guard, conn, things.clone(), &parts)?;
    // Data that could not be used are tried again.
    *seen = read.then_some((mark, things));
    Ok(messages)
}

/// Compares, keeps the answer and what is new in it. False: there were no usable data.
fn compare(guard: &Guard, conn: &Mutex<Connection>, things: Vec<GuardServerThing>, parts: &BTreeMap<Component, BTreeSet<String>>) -> Result<(bool, Vec<alerts::Message>), rusqlite::Error> {
    let only = parts.keys().map(|c| (if let Source::Debian { release } = &c.source { format!("Debian:{release}") } else { "crates.io".into() }, c.name.clone()));
    // The releases of these images, whichever they are.
    let releases: BTreeSet<&String> = parts.keys().filter_map(|c| if let Source::Debian { release } = &c.source { Some(release) } else { None }).collect();
    let limits = Limits { read: READ, only: Some(Arc::new(only.collect())), debian_releases: releases.into_iter().cloned().collect(), ..Limits::everything() };
    let loaded = Database::load_with(&guard.settings.dir, &limits);
    if let Err(e) = &loaded {
        tracing::warn!("Guard: what the server runs could not be compared: {}", e.text());
    }
    let inventory = Inventory { components: parts.keys().cloned().collect(), failed: Vec::new() };
    let judged = super::judged(&guard.settings, loaded.as_ref(), &inventory, Policy::Warn, &[], clock::unix_now());
    let report = super::said(&judged, &[], loaded.as_ref().ok());
    let mut repairs = Repairs::default();
    let findings = judged.findings.iter().filter(|f| f.kind != Kind::Notice).map(|f| super::shown(f, &[], repairs.of(f, loaded.as_ref().ok())));
    let (repaired, open): (Vec<GuardFinding>, Vec<GuardFinding>) = findings.partition(|f| !f.fixed.is_empty() || f.kind == "malicious");
    let usable = !judged.unsure.everything;
    let at = clock::now_stored();
    let mut new = Vec::new();
    let mut findings = Vec::new();
    {
        let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.unchecked_transaction()?;
        // An image or data that could not be read end nothing.
        if usable && things.iter().all(|t| t.problem.is_none()) {
            let now: BTreeSet<(&str, &str, &str)> = repaired.iter().map(key).collect();
            let known: Vec<(String, String, String)> =
                tx.prepare("SELECT component, version, advisory FROM guard_server")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
            for (c, v, a) in known.iter().filter(|(c, v, a)| !now.contains(&(c.as_str(), v.as_str(), a.as_str())) && !judged.unsure.about(c)) {
                tx.execute("DELETE FROM guard_server WHERE component = ?1 AND version = ?2 AND advisory = ?3", params![c, v, a])?;
            }
        }
        for f in repaired {
            let (component, version, advisory) = key(&f);
            let is_new = tx.execute("INSERT OR IGNORE INTO guard_server (component, version, advisory, since) VALUES (?1, ?2, ?3, ?4)", params![component, version, advisory, at])? == 1;
            let since = tx.query_row("SELECT since FROM guard_server WHERE component = ?1 AND version = ?2 AND advisory = ?3", params![component, version, advisory], |r| r.get(0))?;
            if is_new {
                exceptions::note(&tx, EVENT, None, None, advisory);
            }
            let places: BTreeSet<&String> = parts.iter().filter(|(c, _)| c.name == f.component && c.version == f.version).flat_map(|(_, p)| p).collect();
            let found = GuardServerFinding { places: places.into_iter().cloned().collect(), since, finding: f };
            if is_new {
                new.push(found.clone());
            }
            findings.push(found);
        }
        tx.commit()?;
    }
    let server = GuardServer {
        checked_at: at.clone(),
        database: report.database,
        things,
        compared: report.compared,
        not_compared_count: report.not_compared_count,
        findings_count: findings.len(),
        findings: findings.into_iter().take(MAX_FINDINGS).collect(),
        without_repair: open.len(),
    };
    *guard.server.found.lock().unwrap_or_else(|e| e.into_inner()) = Some(server);
    if new.is_empty() {
        return Ok((usable, Vec::new()));
    }
    tracing::warn!(
        pl = format!("Guard: znane podatności z poprawką w tym, czego używa ten serwer: {}: koval guard status", new.len()),
        "Guard: {} known vulnerabilities with a repair in what this server runs: koval guard status",
        new.len()
    );
    let hooks = alerts::administrators_hooks(&conn.lock().unwrap_or_else(|e| e.into_inner()))?;
    let event = GuardServerEvent { schema: 1, event: EVENT.into(), sent_at: at, count: new.len(), findings: new.into_iter().take(MAX_SENT).collect() };
    let message = (!hooks.is_empty()).then(|| alerts::Message { hooks, body: serde_json::json!(event) });
    Ok((usable, message.into_iter().collect()))
}

fn key(f: &GuardFinding) -> (&str, &str, &str) {
    (&f.component, f.version.as_deref().unwrap_or(""), &f.id)
}

/// A thread of its own: reading the data takes a while, and alerts about builds
/// do not wait for it.
pub fn watch(guard: Arc<Guard>, places: Places, conn: Arc<Mutex<Connection>>) {
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || loop {
        match tick(&guard, &places, &conn) {
            Ok(messages) => messages.into_iter().for_each(|m| m.send(&runtime)),
            Err(e) => tracing::warn!("Guard: what the server runs could not be compared: {e}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
    });
}

#[cfg(test)]
#[path = "selfwatch_tests.rs"]
mod tests;
