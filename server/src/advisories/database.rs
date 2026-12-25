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
//! The manifest is written by the mirror after a complete download; its
//! `fetched_at` is the date of the data. A copy that is not the one the
//! manifest describes (a missing or extra file, a link, a wrong count) is
//! damaged as a whole. Others write the entries, so one that cannot be read
//! does not end Guard: it is counted and named, and what it speaks of (its
//! package or repository, else its whole ecosystem) is not fully checked.
//! Above a small number the copy is damaged. Everything in it is untrusted.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read as _;
use std::path::Path;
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
}

impl Default for Limits {
    fn default() -> Self {
        Limits { file_bytes: 16 << 20, total_bytes: 4 << 30, files: 500_000, bad_files: 5, debian_releases: DEBIAN_RELEASES.iter().map(|r| r.to_string()).collect() }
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
    let hidden = |c: char| matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    s.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(|c| !c.is_control() && !hidden(*c)).take(max).collect()
}

fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID_BYTES && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"._:+-".contains(&c))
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

/// GitHub's entries write some crates.io bounds short: `0.65` is `0.65.0`.
/// Only bounds of the data are completed, never a version of a build; `0`
/// stays, it stands before every version.
fn whole_version(v: String) -> String {
    let parts: Vec<&str> = v.split('.').collect();
    let number = |p: &&str| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit());
    match parts.len() {
        1 if v != "0" && parts.iter().all(number) => v + ".0.0",
        2 if parts.iter().all(number) => v + ".0",
        _ => v,
    }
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
                            let mut it = e.into_iter().map(|(k, v)| (k, if short { whole_version(v) } else { v }));
                            match (it.next(), it.next()) {
                                (Some((k, v)), None) => match k.as_str() {
                                    "introduced" => Event::Introduced(v),
                                    "fixed" => Event::Fixed(v),
                                    "last_affected" => Event::LastAffected(v),
                                    "limit" => Event::Limit(v),
                                    _ => Event::Unknown,
                                },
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
}

/// A regular file, `None` when it is larger than `max` bytes; links, pipes and
/// devices are refused.
fn read_bounded(path: &Path, max: u64) -> Result<Option<Vec<u8>>, String> {
    let shown = path.display();
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown}: not a regular file"));
    }
    let mut out = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    file.take(max.saturating_add(1)).read_to_end(&mut out).map_err(|e| format!("{shown}: {e}"))?;
    Ok((out.len() as u64 <= max).then_some(out))
}

/// The loaded data.
#[derive(Debug)]
pub struct Database {
    /// As in the manifest: `YYYY-MM-DDTHH:MM:SSZ`.
    pub fetched_at: String,
    pub fetched_unix: i64,
    /// Ecosystem to number of entries.
    pub ecosystems: BTreeMap<String, usize>,
    /// Debian releases that any entry names (`13`).
    pub debian_releases: BTreeSet<String>,
    /// Entries that could not be read, and the first of them by name.
    pub unreadable: usize,
    pub unreadable_entries: Vec<String>,
    /// Ecosystems with an unreadable entry that names nothing.
    pub incomplete: BTreeSet<String>,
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
        let root = dir.canonicalize().map_err(|e| DbError::Missing(format!("{}: {e}", dir.display())))?;
        if !root.join(MANIFEST).exists() {
            return Err(DbError::Missing(format!("{}: no {MANIFEST}", dir.display())));
        }
        Self::read(&root, limits).map_err(DbError::Damaged)
    }

    fn read(root: &Path, limits: &Limits) -> Result<Database, String> {
        let manifest = read_bounded(&root.join(MANIFEST), MAX_MANIFEST_BYTES)?.ok_or_else(|| format!("{MANIFEST}: too large"))?;
        let m: Manifest = serde_json::from_slice(&manifest).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if m.schema != 1 {
            return Err(format!("{MANIFEST}: schema {} is not read by this server", m.schema));
        }
        let fetched_unix = m
            .fetched_at
            .strip_suffix('Z')
            .filter(|s| s.len() == 19 && s.as_bytes().get(10) == Some(&b'T'))
            .and_then(|s| crate::clock::utc_seconds(s).ok())
            .ok_or_else(|| format!("{MANIFEST}: fetched_at is not YYYY-MM-DDTHH:MM:SSZ"))?;
        if m.ecosystems.is_empty() {
            return Err(format!("{MANIFEST}: no ecosystem"));
        }
        let mut db = Database {
            fetched_at: m.fetched_at,
            fetched_unix,
            ecosystems: BTreeMap::new(),
            debian_releases: BTreeSet::new(),
            unreadable: 0,
            unreadable_entries: Vec::new(),
            incomplete: BTreeSet::new(),
            suspect_packages: HashSet::new(),
            suspect_repos: HashSet::new(),
            advisories: Vec::new(),
            by_package: HashMap::new(),
            by_repo: HashMap::new(),
        };
        let (mut files, mut bytes) = (0usize, 0u64);
        let mut versions = HashSet::new();
        for (name, entry) in &m.ecosystems {
            if !ECOSYSTEMS.contains(&name.as_str()) || entry.files == 0 {
                return Err(format!("{MANIFEST}: unknown or empty ecosystem"));
            }
            let dir = root.join(name);
            if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                return Err(format!("{}: not a directory", dir.display()));
            }
            let (mut found, mut bad) = (0usize, 0usize);
            for f in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let path = f.map_err(|e| format!("{}: {e}", dir.display()))?.path();
                files += 1;
                found += 1;
                if files > limits.files {
                    return Err(format!("more than {} files", limits.files));
                }
                if path.extension().is_none_or(|x| x != "json") {
                    return Err(format!("{}: not a .json file", path.display()));
                }
                let data = read_bounded(&path, limits.file_bytes)?;
                bytes += data.as_ref().map_or(limits.file_bytes, |d| d.len() as u64);
                if bytes > limits.total_bytes {
                    return Err(format!("more than {} bytes", limits.total_bytes));
                }
                match data.as_deref().map(parse_advisory) {
                    Some(Ok(a)) => db.add(a, &limits.debian_releases, &mut versions),
                    _ => {
                        bad += 1;
                        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                        db.unreadable_entries.push(clean(&format!("{name}/{file}"), 2 * MAX_ID_BYTES));
                        match data.as_deref().and_then(salvage) {
                            Some((packages, repos)) => {
                                db.suspect_packages.extend(packages);
                                db.suspect_repos.extend(repos);
                            }
                            None => {
                                db.incomplete.insert(name.clone());
                            }
                        }
                    }
                }
            }
            if found != entry.files {
                return Err(format!("{}: {found} files, the manifest says {}", dir.display(), entry.files));
            }
            if bad > limits.bad_files.max(found / 1000) || (bad > 0 && bad * 2 >= found) {
                return Err(format!("{}: {bad} of {found} entries cannot be read", dir.display()));
            }
            db.unreadable += bad;
            db.ecosystems.insert(name.clone(), found);
        }
        // The same report for the same data, whatever the directory order.
        db.unreadable_entries.sort();
        db.unreadable_entries.truncate(MAX_NAMED);
        Ok(db)
    }

    fn add(&mut self, mut a: Advisory, releases: &[String], versions: &mut HashSet<Arc<str>>) {
        a.affected.retain(|f| f.ecosystem.strip_prefix("Debian:").is_none_or(|r| releases.iter().any(|x| x == r)));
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
            if let Some(release) = f.ecosystem.strip_prefix("Debian:") {
                self.debian_releases.insert(release.to_string());
            }
            if !f.ecosystem.is_empty() {
                packages.insert((f.ecosystem.clone(), f.name.clone()));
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

    pub fn of_package<'a>(&'a self, ecosystem: &str, name: &str) -> impl Iterator<Item = &'a Advisory> {
        self.by_package.get(&(ecosystem.to_string(), name.to_string())).into_iter().flatten().map(|&i| &self.advisories[i])
    }

    /// Whether an unreadable entry names this package.
    pub fn suspect_package(&self, ecosystem: &str, name: &str) -> bool {
        self.suspect_packages.contains(&(ecosystem.to_string(), name.to_string()))
    }

    pub fn suspect_repository(&self, repo: &str) -> bool {
        self.suspect_repos.contains(repo)
    }

    /// Advisories with commit ranges of this (normalised) repository.
    pub fn of_repository<'a>(&'a self, repo: &str) -> impl Iterator<Item = &'a Advisory> {
        self.by_repo.get(repo).into_iter().flatten().map(|&i| &self.advisories[i])
    }
}
