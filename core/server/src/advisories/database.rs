//! The local copy of the advisory data:
//!
//! ```text
//! <dir>/koval-advisories.json   {"schema":1,"fetched_at":"2026-12-24T03:00:00Z",
//!                                "ecosystems":{"crates.io":{"files":N},...}}
//! <dir>/crates.io/*.json        one OSV entry per file
//! <dir>/Debian/*.json
//! <dir>/GIT/*.json
//! ```
//!
//! The manifest is written by [`super::update`] after a complete download; its
//! `fetched_at` is the date of the data. A copy that is not the one the
//! manifest describes (a missing or extra file, a link, a wrong count) is
//! damaged as a whole. Others write the entries, so one that cannot be read
//! does not end Guard: it is counted and named, and what it speaks of (its
//! package or repository, else its whole ecosystem) is not fully checked.
//! Above a small number the copy is damaged. Everything in it is untrusted.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MANIFEST: &str = "koval-advisories.json";
/// Data directories a manifest may name (the OSV ecosystem names).
pub const ECOSYSTEMS: &[&str] = &["crates.io", "Debian", "GIT"];

const MAX_MANIFEST_BYTES: u64 = 64 << 10;
const MAX_ID_BYTES: usize = 128;
const MAX_SUMMARY_CHARS: usize = 300;
/// Unreadable entries that a report names.
const MAX_NAMED: usize = 20;
/// The Debian releases of the guest images; others are not kept in memory.
pub const DEBIAN_RELEASES: &[&str] = &["12", "13"];

/// Bounds of one load.
#[derive(Debug, Clone)]
pub struct Limits {
    pub file_bytes: u64,
    pub total_bytes: u64,
    pub files: usize,
    /// Unreadable entries of one ecosystem that are tolerated (or one in a
    /// thousand, whichever is more; never half of them).
    pub bad_files: usize,
    pub debian_releases: Vec<String>,
    /// Ecosystems that are read; the others are only named ([`Database::held`]).
    pub read: &'static [&'static str],
    /// Only these packages (ecosystem with its release, name) are kept.
    pub only: Option<Arc<HashSet<(String, String)>>>,
}

/// What a build is compared with. Debian's entries are for what the server itself
/// runs ([`crate::guard::selfwatch`]); kept in memory they would cost 340 MB.
pub const COMPARED: &[&str] = &["crates.io", "GIT"];

impl Limits {
    /// What the server reads.
    pub fn compared() -> Self {
        Limits { read: COMPARED, ..Self::everything() }
    }

    pub fn everything() -> Self {
        Self::default()
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits { file_bytes: 16 << 20, total_bytes: 4 << 30, files: 500_000, bad_files: 5, debian_releases: DEBIAN_RELEASES.iter().map(|r| r.to_string()).collect(), read: ECOSYSTEMS, only: None }
    }
}

/// Why there is no database. The text may name host paths: it is for the
/// server's log, not for a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    /// No copy was ever put there.
    Missing(String),
    Damaged(String),
}

impl DbError {
    pub fn text(&self) -> &str {
        match self {
            DbError::Missing(t) | DbError::Damaged(t) => t,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Critical,
    High,
    /// The data gives no rating. Never shown as low.
    Unrated,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeKind {
    Semver,
    Ecosystem,
    Git,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Introduced(String),
    Fixed(String),
    LastAffected(String),
    /// Ends before this version, which nobody called repaired: a last affected
    /// version that the entry writes short.
    Before(String),
    Limit(String),
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Range {
    pub kind: RangeKind,
    /// Normalised ([`super::components::repository`]); GIT ranges only.
    pub repo: Option<String>,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone)]
pub struct Affected {
    /// Empty when the entry names only commits.
    pub ecosystem: String,
    pub name: String,
    pub ranges: Vec<Range>,
    /// Shared between entries: the Debian data repeat them.
    pub versions: Vec<Arc<str>>,
    /// A notice such as "unmaintained" (RustSec `informational`).
    pub notice: bool,
}

#[derive(Debug, Clone)]
pub struct Advisory {
    pub id: String,
    pub aliases: Vec<String>,
    pub summary: String,
    pub severity: Severity,
    pub withdrawn: bool,
    /// The CVEs that a Debian security notice (`DSA`, `DLA`) repairs.
    pub bundle: Vec<String>,
    pub affected: Vec<Affected>,
}

/// Removes control, line and text-direction characters and cuts to `max`.
pub fn clean(s: &str, max: usize) -> String {
    s.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(|c| !koval_lang::plain::invisible(*c)).take(max).collect()
}

fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID_BYTES && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"._:+-".contains(&c))
}

/// An id that may be the name of a file: it starts with a letter or digit.
pub fn file_id_ok(s: &str) -> bool {
    id_ok(s) && s.as_bytes()[0].is_ascii_alphanumeric()
}

#[derive(Deserialize)]
struct RawAdvisory {
    id: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    upstream: Vec<String>,
    summary: Option<String>,
    details: Option<String>,
    withdrawn: Option<String>,
    database_specific: Option<serde_json::Value>,
    #[serde(default)]
    affected: Vec<RawAffected>,
}

#[derive(Deserialize)]
struct RawAffected {
    package: Option<RawPackage>,
    #[serde(default)]
    ranges: Vec<RawRange>,
    #[serde(default)]
    versions: Vec<String>,
    database_specific: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawPackage {
    ecosystem: String,
    name: String,
}

#[derive(Deserialize)]
struct RawRange {
    #[serde(rename = "type")]
    kind: String,
    repo: Option<String>,
    #[serde(default)]
    events: Vec<BTreeMap<String, String>>,
}

/// One event of a range.
fn event(name: &str, v: String) -> Event {
    match name {
        "introduced" => Event::Introduced(v),
        "fixed" => Event::Fixed(v),
        "last_affected" => Event::LastAffected(v),
        "limit" => Event::Limit(v),
        _ => Event::Unknown,
    }
}

/// GitHub's entries write some crates.io bounds short. A repair in `0.65` is
/// `0.65.0`; what begins with `0.65` begins with its first pre-release, and what
/// ends with it ends before the first pre-release of `0.66.0`. Only bounds of the
/// data are completed, never a version of a build. A beginning at `0` stays: it
/// stands before every version, and only a beginning can (OSV schema).
fn crate_event(name: &str, v: String) -> Event {
    let parts: Vec<&str> = v.split('.').collect();
    let number = |p: &&str| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && (p.len() == 1 || !p.starts_with('0'));
    if parts.len() > 2 || !parts.iter().all(number) || (v == "0" && name == "introduced") {
        return event(name, v);
    }
    if name == "last_affected" {
        let next = |p: &str| p.parse::<u64>().ok().and_then(|n| n.checked_add(1));
        let end = match parts[..] {
            [major] => next(major).map(|n| format!("{n}.0.0-0")),
            [major, minor] => next(minor).map(|n| format!("{major}.{n}.0-0")),
            _ => None,
        };
        return end.map_or(Event::Unknown, Event::Before);
    }
    let whole = v.clone() + &".0".repeat(3 - parts.len());
    event(name, if name == "introduced" { whole + "-0" } else { whole })
}

/// An event of commits: whole hashes (OSV schema), `0` for a beginning and `*`
/// for a limit. Another word is no commit.
fn commit_event(name: &str, v: String) -> Event {
    let hash = matches!(v.len(), 40 | 64) && v.bytes().all(|b| b.is_ascii_hexdigit());
    match (name, v.as_str()) {
        ("introduced", "0") | ("limit", "*") => event(name, v),
        _ if hash => event(name, v.to_ascii_lowercase()),
        _ => Event::Unknown,
    }
}

/// crates.io knows a crate by its name without regard to case and to `-` or
/// `_`; the entries spell some in several ways. Other names are exact.
fn letter(ecosystem: &str, c: u8) -> u8 {
    match c {
        _ if ecosystem != "crates.io" => c,
        b'-' => b'_',
        _ => c.to_ascii_lowercase(),
    }
}

pub fn same_name(ecosystem: &str, a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(a, b)| letter(ecosystem, a) == letter(ecosystem, b))
}

/// What the packages are found by.
pub fn key(ecosystem: &str, name: &str) -> (String, String) {
    let name = if ecosystem == "crates.io" { name.to_ascii_lowercase().replace('-', "_") } else { name.to_string() };
    (ecosystem.to_string(), name)
}

/// Reads one OSV entry.
pub fn parse_advisory(bytes: &[u8]) -> Result<Advisory, String> {
    let raw: RawAdvisory = serde_json::from_slice(bytes).map_err(|e| format!("not an OSV entry: {e}"))?;
    let mut aliases = raw.aliases;
    // Debian's per-CVE entries name their CVE as `upstream`. Other entries
    // may bundle many upstream problems, which are not other names of them.
    let mut bundle = Vec::new();
    if raw.id.starts_with("DEBIAN-CVE-") {
        aliases.extend(raw.upstream);
    } else if raw.id.starts_with("DSA-") || raw.id.starts_with("DLA-") {
        bundle = raw.upstream.into_iter().filter(|u| u.starts_with("CVE-") && id_ok(u)).collect();
    }
    aliases.sort();
    aliases.dedup();
    aliases.retain(|a| *a != raw.id);
    if !id_ok(&raw.id) || !aliases.iter().all(|a| id_ok(a)) {
        return Err("an advisory id that is not an id".to_string());
    }
    let text = |v: &Option<serde_json::Value>, key: &str| v.as_ref().and_then(|v| v.get(key)).and_then(|v| v.as_str()).map(str::to_string);
    let severity = match text(&raw.database_specific, "severity").map(|s| s.to_ascii_uppercase()).as_deref() {
        Some("CRITICAL") => Severity::Critical,
        Some("HIGH") => Severity::High,
        Some("MODERATE" | "MEDIUM") => Severity::Medium,
        Some("LOW") => Severity::Low,
        _ => Severity::Unrated,
    };
    let notice_all = text(&raw.database_specific, "informational").is_some();
    let affected = raw
        .affected
        .into_iter()
        .map(|a| {
            let notice = notice_all || text(&a.database_specific, "informational").is_some();
            let (ecosystem, name) = a.package.map(|p| (p.ecosystem, p.name)).unwrap_or_default();
            let crates = ecosystem == "crates.io";
            let ranges = a
                .ranges
                .into_iter()
                .map(|r| {
                    let kind = match r.kind.as_str() {
                        "SEMVER" => RangeKind::Semver,
                        "ECOSYSTEM" => RangeKind::Ecosystem,
                        "GIT" => RangeKind::Git,
                        _ => RangeKind::Unknown,
                    };
                    let short = crates && matches!(kind, RangeKind::Semver | RangeKind::Ecosystem);
                    let events = r
                        .events
                        .into_iter()
                        .map(|e| {
                            let mut it = e.into_iter();
                            match (it.next(), it.next()) {
                                (Some((k, v)), None) if kind == RangeKind::Git => commit_event(&k, v),
                                (Some((k, v)), None) if short => crate_event(&k, v),
                                (Some((k, v)), None) => event(&k, v),
                                _ => Event::Unknown,
                            }
                        })
                        .collect();
                    Range { kind, repo: r.repo.map(|u| super::components::repository(&u)), events }
                })
                .collect();
            Affected { ecosystem, name, ranges, versions: a.versions.into_iter().map(Arc::from).collect(), notice }
        })
        .collect();
    let summary = clean(raw.summary.as_deref().or(raw.details.as_deref()).unwrap_or(""), MAX_SUMMARY_CHARS);
    Ok(Advisory { id: raw.id, aliases, summary, severity, withdrawn: raw.withdrawn.is_some(), bundle, affected })
}

/// Packages (ecosystem, name) and repositories.
type Named = (Vec<(String, String)>, Vec<String>);

/// What an entry that cannot be read speaks of: packages and repositories.
/// `None` when any part of it names neither.
fn salvage(bytes: &[u8]) -> Option<Named> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let (mut packages, mut repos) = (Vec::new(), Vec::new());
    for a in value.get("affected")?.as_array().filter(|a| !a.is_empty())? {
        let text = |key: &str| a.get("package")?.get(key)?.as_str().map(str::to_string);
        let package = text("ecosystem").zip(text("name"));
        let named: Vec<String> =
            a.get("ranges").and_then(|r| r.as_array()).into_iter().flatten().filter_map(|r| r.get("repo")?.as_str()).map(super::components::repository).collect();
        if package.is_none() && named.is_empty() {
            return None;
        }
        packages.extend(package);
        repos.extend(named);
    }
    Some((packages, repos))
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    fetched_at: String,
    ecosystems: BTreeMap<String, ManifestEntry>,
}

#[derive(Deserialize)]
struct ManifestEntry {
    files: usize,
    /// When this part was last compared with the source; without it the date of
    /// the whole.
    checked_at: Option<String>,
    /// The last change of its newest entry.
    newest: Option<String>,
    #[serde(default)]
    revision: String,
}

/// `YYYY-MM-DDTHH:MM:SSZ`
fn date(s: &str) -> Result<i64, String> {
    s.strip_suffix('Z')
        .filter(|s| s.len() == 19 && s.as_bytes().get(10) == Some(&b'T'))
        .and_then(|s| crate::clock::utc_seconds(s).ok())
        .ok_or_else(|| format!("{MANIFEST}: a date that is not YYYY-MM-DDTHH:MM:SSZ"))
}

impl Manifest {
    fn open(root: &Path) -> Result<Manifest, String> {
        let bytes = read_bounded(&root.join(MANIFEST), MAX_MANIFEST_BYTES)?.ok_or_else(|| format!("{MANIFEST}: too large"))?;
        let m: Manifest = serde_json::from_slice(&bytes).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if m.schema != 1 {
            return Err(format!("{MANIFEST}: schema {} is not read by this server", m.schema));
        }
        if m.ecosystems.is_empty() {
            return Err(format!("{MANIFEST}: no ecosystem"));
        }
        if m.ecosystems.iter().any(|(name, e)| !ECOSYSTEMS.contains(&name.as_str()) || e.files == 0) {
            return Err(format!("{MANIFEST}: unknown or empty ecosystem"));
        }
        Ok(m)
    }

    /// (date, its seconds, last change of the newest entry) of the parts read:
    /// each the oldest of them.
    fn dates(&self, read: &[&str]) -> Result<(String, i64, Option<i64>), String> {
        let mut oldest: Option<(i64, &str)> = None;
        let mut newest: Option<i64> = None;
        for e in self.ecosystems.iter().filter(|(n, _)| read.contains(&n.as_str())).map(|(_, e)| e) {
            let at = e.checked_at.as_deref().unwrap_or(&self.fetched_at);
            let seconds = date(at)?;
            if oldest.is_none_or(|o| seconds < o.0) {
                oldest = Some((seconds, at));
            }
            if let Some(n) = &e.newest {
                let n = crate::clock::parse_stored(n).ok_or_else(|| format!("{MANIFEST}: newest is not a time"))?.as_second();
                newest = Some(newest.map_or(n, |o| o.min(n)));
            }
        }
        let (seconds, at) = oldest.map_or_else(|| date(&self.fetched_at).map(|s| (s, self.fetched_at.as_str())), Ok)?;
        Ok((at.to_string(), seconds, newest))
    }

    /// Which content the parts read have, whatever their dates.
    fn revision(&self, root: &Path, read: &[&str]) -> String {
        let parts = self.ecosystems.iter().filter(|(n, _)| read.contains(&n.as_str()));
        let known: Vec<String> = parts.map(|(n, e)| if e.revision.is_empty() { format!("{n}@{}@{}", root.display(), self.fetched_at) } else { format!("{n}@{}", e.revision) }).collect();
        known.join(" ")
    }
}

/// A folder that is held open, so that what is read in it stays in it whatever
/// becomes of its name: another user writes there.
pub struct Folder {
    held: std::fs::File,
    /// Its name when it was opened: for people, and to tell copies apart.
    pub name: PathBuf,
}

impl Folder {
    fn hold(path: &Path, name: PathBuf) -> Result<Folder, String> {
        let flags = libc::O_DIRECTORY | libc::O_NOFOLLOW;
        let held = std::fs::File::options().read(true).custom_flags(flags).open(path).map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP | libc::ENOTDIR) => format!("{}: not a directory", name.display()),
            _ => format!("{}: {e}", name.display()),
        })?;
        Ok(Folder { held, name })
    }

    /// The folder that `dir` (a link) names. It has to lie beside the link or
    /// below: that is asked of the folder that was opened.
    pub fn open(dir: &Path) -> Result<Folder, String> {
        let at = |p: &Path| p.canonicalize().map_err(|e| format!("{}: {e}", p.display()));
        let home = at(dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?;
        let mut folder = Folder::hold(&at(dir)?, dir.to_path_buf())?;
        folder.name = std::fs::read_link(folder.at()).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !folder.name.starts_with(home) {
            return Err(format!("{}: a link that leads out of its folder", dir.display()));
        }
        Ok(folder)
    }

    /// A folder in this one, by its name; never a link.
    fn sub(&self, name: &str) -> Result<Folder, String> {
        Folder::hold(&self.at().join(name), self.name.join(name))
    }

    /// The way to the open folder itself.
    pub fn at(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.held.as_raw_fd()))
    }

    /// A message with the name instead of that way.
    fn told(&self, text: String) -> String {
        text.replace(&format!("{}/", self.at().display()), &format!("{}/", self.name.display()))
    }
}

/// A regular file, `None` when it is larger than `max` bytes; links, pipes and
/// devices are refused.
pub(crate) fn read_bounded(path: &Path, max: u64) -> Result<Option<Vec<u8>>, String> {
    let shown = path.display();
    // Asked of what was opened, not of the name: another user writes this
    // folder. Without O_NONBLOCK a pipe would hold the server up.
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file = std::fs::File::options().read(true).custom_flags(flags).open(path).map_err(|e| match e.raw_os_error() {
        Some(libc::ELOOP) => format!("{shown}: not a regular file"),
        _ => format!("{shown}: {e}"),
    })?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("{shown}: not a regular file"));
    }
    let mut out = Vec::new();
    file.take(max.saturating_add(1)).read_to_end(&mut out).map_err(|e| format!("{shown}: {e}"))?;
    Ok((out.len() as u64 <= max).then_some(out))
}

/// What the manifest of a copy says of these ecosystems.
pub struct Dates {
    pub fetched_at: String,
    pub fetched_unix: i64,
    pub newest_unix: Option<i64>,
    /// Names the content.
    pub revision: String,
}

/// Reads only the manifest of a copy.
pub fn manifest_of(dir: &Path, read: &[&str]) -> Result<Dates, DbError> {
    let root = Folder::open(dir).map_err(DbError::Missing)?;
    if !root.at().join(MANIFEST).exists() {
        return Err(DbError::Missing(format!("{}: no {MANIFEST}", dir.display())));
    }
    let of = || {
        let m = Manifest::open(&root.at())?;
        let (fetched_at, fetched_unix, newest_unix) = m.dates(read)?;
        Ok(Dates { fetched_at, fetched_unix, newest_unix, revision: m.revision(&root.name, read) })
    };
    of().map_err(DbError::Damaged)
}

/// The loaded data. Cloning shares the entries.
#[derive(Debug, Clone)]
pub struct Database {
    /// As in the manifest: `YYYY-MM-DDTHH:MM:SSZ`.
    pub fetched_at: String,
    pub fetched_unix: i64,
    /// The last change of the newest entry.
    pub newest_unix: Option<i64>,
    /// Names the content: the same after a run that found nothing new.
    pub revision: String,
    /// Ecosystems of the copy that were not read, with their entries.
    pub held: BTreeMap<String, usize>,
    /// Ecosystem to number of entries.
    pub ecosystems: BTreeMap<String, usize>,
    /// Debian releases that any entry names (`13`).
    pub debian_releases: BTreeSet<String>,
    /// Entries that could not be read, and the first of them by name.
    pub unreadable: usize,
    pub unreadable_entries: Vec<String>,
    /// Ecosystems with an unreadable entry that names nothing.
    pub incomplete: BTreeSet<String>,
    entries: Arc<Entries>,
}

#[derive(Debug, Default)]
struct Entries {
    suspect_packages: HashSet<(String, String)>,
    suspect_repos: HashSet<String>,
    advisories: Vec<Advisory>,
    by_package: HashMap<(String, String), Vec<usize>>,
    by_repo: HashMap<String, Vec<usize>>,
}

impl Database {
    pub fn load(dir: &Path) -> Result<Database, DbError> {
        Self::load_with(dir, &Limits::default())
    }

    pub fn load_with(dir: &Path, limits: &Limits) -> Result<Database, DbError> {
        // Resolved once: the mirror replaces the copy by moving a link, and
        // one load must not mix two copies.
        let root = Folder::open(dir).map_err(DbError::Missing)?;
        if !root.at().join(MANIFEST).exists() {
            return Err(DbError::Missing(format!("{}: no {MANIFEST}", dir.display())));
        }
        let db = Self::read(&root, limits).map_err(|e| DbError::Damaged(root.told(e)))?;
        if db.ecosystems.is_empty() {
            return Err(DbError::Missing(format!("{}: only {:?}, nothing that is compared", dir.display(), db.held.keys())));
        }
        Ok(db)
    }

    fn read(root: &Folder, limits: &Limits) -> Result<Database, String> {
        let m = Manifest::open(&root.at())?;
        let (fetched_at, fetched_unix, newest_unix) = m.dates(limits.read)?;
        let mut db = Database {
            fetched_at,
            fetched_unix,
            newest_unix,
            revision: m.revision(&root.name, limits.read),
            held: BTreeMap::new(),
            ecosystems: BTreeMap::new(),
            debian_releases: BTreeSet::new(),
            unreadable: 0,
            unreadable_entries: Vec::new(),
            incomplete: BTreeSet::new(),
            entries: Arc::default(),
        };
        let mut entries = Entries::default();
        let (mut files, mut bytes) = (0usize, 0u64);
        let mut versions = HashSet::new();
        // Found as everywhere else: a crate has one name in several spellings.
        let only: Option<HashSet<(String, String)>> = limits.only.as_ref().map(|o| o.iter().map(|(eco, name)| key(eco, name)).collect());
        for (name, entry) in &m.ecosystems {
            if !limits.read.contains(&name.as_str()) {
                db.held.insert(name.clone(), entry.files);
                continue;
            }
            let held = root.sub(name)?;
            let dir = held.at();
            let (mut found, mut bad) = (0usize, 0usize);
            for f in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", held.name.display()))? {
                let path = f.map_err(|e| format!("{}: {e}", held.name.display()))?.path();
                files += 1;
                found += 1;
                if files > limits.files {
                    return Err(format!("more than {} files", limits.files));
                }
                if path.extension().is_none_or(|x| x != "json") {
                    return Err(held.told(format!("{}: not a .json file", path.display())));
                }
                let data = read_bounded(&path, limits.file_bytes).map_err(|e| held.told(e))?;
                bytes += data.as_ref().map_or(limits.file_bytes, |d| d.len() as u64);
                if bytes > limits.total_bytes {
                    return Err(format!("more than {} bytes", limits.total_bytes));
                }
                match data.as_deref().map(parse_advisory) {
                    Some(Ok(a)) => entries.add(a, limits, only.as_ref(), &mut versions, &mut db.debian_releases),
                    _ => {
                        bad += 1;
                        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                        db.unreadable_entries.push(clean(&format!("{name}/{file}"), 2 * MAX_ID_BYTES));
                        match data.as_deref().and_then(salvage) {
                            Some((packages, repos)) => {
                                entries.suspect_packages.extend(packages.iter().map(|(eco, name)| key(eco, name)));
                                entries.suspect_repos.extend(repos);
                            }
                            None => {
                                db.incomplete.insert(name.clone());
                            }
                        }
                    }
                }
            }
            if found != entry.files {
                return Err(format!("{}: {found} files, the manifest says {}", held.name.display(), entry.files));
            }
            if bad > limits.bad_files.max(found / 1000) || (bad > 0 && bad * 2 >= found) {
                return Err(format!("{}: {bad} of {found} entries cannot be read", held.name.display()));
            }
            db.unreadable += bad;
            db.ecosystems.insert(name.clone(), found);
        }
        // The same report for the same data, whatever the directory order.
        db.unreadable_entries.sort();
        db.unreadable_entries.truncate(MAX_NAMED);
        db.entries = Arc::new(entries);
        Ok(db)
    }

    /// The copy in `dir` as it is now: `self` with other dates when its content
    /// is still the one that `self` holds, else it is read.
    pub fn refreshed(this: Option<&Database>, dir: &Path, limits: &Limits) -> Result<Database, DbError> {
        if let (Some(db), Ok(root)) = (this, Folder::open(dir)) {
            if let Ok(m) = Manifest::open(&root.at()) {
                if m.revision(&root.name, limits.read) == db.revision {
                    let (fetched_at, fetched_unix, newest_unix) = m.dates(limits.read).map_err(DbError::Damaged)?;
                    let held = m.ecosystems.iter().filter(|(n, _)| !limits.read.contains(&n.as_str())).map(|(n, e)| (n.clone(), e.files)).collect();
                    return Ok(Database { fetched_at, fetched_unix, newest_unix, held, ..db.clone() });
                }
            }
        }
        Self::load_with(dir, limits)
    }

    pub fn of_package<'a>(&'a self, ecosystem: &str, name: &str) -> impl Iterator<Item = &'a Advisory> {
        self.entries.by_package.get(&key(ecosystem, name)).into_iter().flatten().map(|&i| &self.entries.advisories[i])
    }

    #[cfg(test)]
    pub fn all(&self) -> &[Advisory] {
        &self.entries.advisories
    }

    /// (name, version) of a package that the test data call malicious.
    #[cfg(test)]
    pub fn of_malicious(&self) -> Option<(String, String)> {
        let f = &self.entries.advisories.iter().find(|a| a.id.starts_with("MAL-"))?.affected[0];
        Some((f.name.clone(), f.versions.first().map_or("1.0.0".to_string(), |v| v.to_string())))
    }

    /// Whether an unreadable entry names this package.
    pub fn suspect_package(&self, ecosystem: &str, name: &str) -> bool {
        self.entries.suspect_packages.contains(&key(ecosystem, name))
    }

    pub fn suspect_repository(&self, repo: &str) -> bool {
        self.entries.suspect_repos.contains(repo)
    }

    /// Advisories with commit ranges of this (normalised) repository.
    pub fn of_repository<'a>(&'a self, repo: &str) -> impl Iterator<Item = &'a Advisory> {
        self.entries.by_repo.get(repo).into_iter().flatten().map(|&i| &self.entries.advisories[i])
    }
}

impl Entries {
    fn add(&mut self, mut a: Advisory, limits: &Limits, only: Option<&HashSet<(String, String)>>, versions: &mut HashSet<Arc<str>>, found: &mut BTreeSet<String>) {
        a.affected.retain(|f| f.ecosystem.strip_prefix("Debian:").is_none_or(|r| limits.debian_releases.iter().any(|x| x == r)));
        // The data speak of a release also when no entry names a package that is asked for.
        found.extend(a.affected.iter().filter_map(|f| f.ecosystem.strip_prefix("Debian:")).map(str::to_string));
        if let Some(only) = only {
            a.affected.retain(|f| only.contains(&key(&f.ecosystem, &f.name)));
        }
        if a.affected.is_empty() {
            return;
        }
        for v in a.affected.iter_mut().flat_map(|f| f.versions.iter_mut()) {
            match versions.get(v) {
                Some(shared) => *v = shared.clone(),
                None => {
                    versions.insert(v.clone());
                }
            }
        }
        let i = self.advisories.len();
        let mut packages = BTreeSet::new();
        let mut repos = BTreeSet::new();
        for f in &a.affected {
            if !f.ecosystem.is_empty() {
                packages.insert(key(&f.ecosystem, &f.name));
            }
            repos.extend(f.ranges.iter().filter(|r| r.kind == RangeKind::Git).filter_map(|r| r.repo.clone()));
        }
        for p in packages {
            self.by_package.entry(p).or_default().push(i);
        }
        for r in repos {
            self.by_repo.entry(r).or_default().push(i);
        }
        self.advisories.push(a);
    }
}
