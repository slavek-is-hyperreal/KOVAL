//! `koval-server advisories-update <dir>`: brings the local copy of the public
//! advisories up to date. It runs outside the build path, as a user of its own
//! that cannot read the database, the settings or the builds
//! (deploy/systemd/koval-advisories.service).
//!
//! Source: the exports of OSV (<https://google.github.io/osv.dev/data/>).
//! `<ecosystem>/modified_id.csv` lists every entry with the time of its last
//! change; `<ecosystem>/all.zip` holds them all, `<ecosystem>/<id>.json` one.
//! A request names an ecosystem or an entry of the public list, never anything
//! about this server or what is built on it.
//!
//! ```text
//! <dir>/current -> copies/<time>   what the server reads (`database`)
//! <dir>/copies/<time>/<ecosystem>.index    id, last change, whether it says anything
//! <dir>/koval-update.json          how the last run ended
//! ```
//!
//! A new copy is made beside the old one, read as the server reads it, and only
//! then named `current`. Whatever goes wrong leaves the old copy with its date.
//! The source is not believed blindly: a list that suddenly gets much shorter,
//! entries that are mostly withdrawn or emptied, and entries older than those
//! already here are refused, and so are many entries that within a month speak of
//! less than before ([`check::says_less`]), so that Guard cannot be switched off
//! from outside without a word.

use super::archive;
use super::check;
use super::database::{self, Database, Limits, MANIFEST};
use crate::clock::{self, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const SUBCOMMAND: &str = "advisories-update";
pub const HOST: &str = "https://osv-vulnerabilities.storage.googleapis.com";
pub const CURRENT: &str = "current";
pub const RESULT: &str = "koval-update.json";
/// What is fetched. `Debian` waits for the comparison of the guest images.
pub const FETCHED: &[&str] = &["crates.io", "Debian"];

/// A first copy has nothing to be compared with. In December 2026 the source
/// had 3200 and 80000 entries that say something.
const LEAST: &[(&str, usize)] = &[("crates.io", 2_500), ("Debian", 50_000)];

const MAX_LIST_BYTES: u64 = 64 << 20;
const MAX_ZIP_BYTES: u64 = 512 << 20;
const MAX_ENTRY_BYTES: u64 = 16 << 20;
const MAX_ENTRIES: usize = 400_000;
const MAX_TOTAL_BYTES: u64 = 3 << 30;
/// Up to so many changed entries are fetched one by one.
const MAX_SINGLE: usize = 500;
/// Sources whose entries are watched for saying less than before. Debian's are
/// not: each repair there ends an open range, and whole releases are written anew.
const WATCHED: &[&str] = &["crates.io"];
/// For so long an entry that says less is counted.
const LESS_SECS: i64 = 30 * 86_400;
/// Old advisories about much used crates that no honest copy is without: entry,
/// crate, a version it speaks of. Only a first copy is held against them; later
/// ones are compared with the copy before.
const WELL_KNOWN: &[(&str, &str, &str)] = &[
    ("RUSTSEC-2019-0009", "smallvec", "0.6.6"),
    ("RUSTSEC-2020-0071", "time", "0.1.43"),
    ("RUSTSEC-2020-0159", "chrono", "0.4.19"),
    ("RUSTSEC-2021-0003", "smallvec", "1.6.0"),
    ("RUSTSEC-2021-0078", "hyper", "0.14.9"),
    ("RUSTSEC-2022-0013", "regex", "1.5.4"),
    ("RUSTSEC-2022-0093", "ed25519-dalek", "1.0.1"),
    ("RUSTSEC-2023-0018", "remove_dir_all", "0.7.0"),
    ("RUSTSEC-2024-0003", "h2", "0.4.1"),
    ("RUSTSEC-2024-0336", "rustls", "0.21.10"),
];
/// So many of them may have been withdrawn since.
const WELL_KNOWN_GONE: usize = 2;
/// The whole run; the unit stops it a little later.
const RUN_TIME: Duration = Duration::from_secs(25 * 60);
/// An entry may claim to be from this far ahead.
const MAX_SKEW_SECS: i64 = 86_400;

/// Why a run ended without a new copy. The word is for programs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub code: &'static str,
    pub text: String,
}

fn problem(code: &'static str, text: impl Into<String>) -> Problem {
    Problem { code, text: text.into() }
}

type Res<T> = Result<T, Problem>;

fn disk(what: &Path) -> impl Fn(std::io::Error) -> Problem + '_ {
    move |e| problem("disk", format!("{}: {e}", what.display()))
}

pub enum Answer {
    NotModified,
    Missing,
    Body { bytes: Vec<u8>, etag: Option<String> },
}

/// Where the exports come from.
pub trait Origin {
    /// `path` under the bucket; `etag`: answer [`Answer::NotModified`] when it
    /// is still the same; more than `max` bytes is an error.
    fn get(&self, path: &str, etag: Option<&str>, max: u64) -> Result<Answer, String>;
}

/// The bucket over https: no redirects, no proxy of the environment.
pub struct Https {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
    base: String,
    until: Instant,
}

impl Https {
    pub fn new() -> Result<Https, String> {
        Https::at(HOST, true, RUN_TIME)
    }

    fn at(base: &str, https_only: bool, time: Duration) -> Result<Https, String> {
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(koval_tls::config())
            .https_only(https_only)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .referer(false)
            .user_agent("koval-advisories")
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        Ok(Https { runtime, client, base: base.to_string(), until: Instant::now() + time })
    }

    async fn once(&self, path: &str, etag: Option<&str>, max: u64) -> Result<Answer, (bool, String)> {
        let again = |e: reqwest::Error| match koval_tls::nothing_in_common(&e) {
            true => (false, format!("{path}: {}", koval_tls::NOTHING_IN_COMMON)),
            false => (true, format!("{path}: {}", e.without_url())),
        };
        let mut request = self.client.get(format!("{}/{path}", self.base));
        if let Some(etag) = etag {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let mut answer = request.send().await.map_err(again)?;
        match answer.status().as_u16() {
            200 => {}
            304 if etag.is_some() => return Ok(Answer::NotModified),
            404 => return Ok(Answer::Missing),
            n => return Err((n >= 500 || n == 429, format!("{path}: HTTP {n}"))),
        }
        let too_large = || (false, format!("{path}: larger than {max} bytes"));
        if answer.content_length().is_some_and(|n| n > max) {
            return Err(too_large());
        }
        let etag = answer.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).filter(|v| v.len() <= 200).map(str::to_string);
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(again)? {
            if bytes.len() as u64 + chunk.len() as u64 > max {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Answer::Body { bytes, etag })
    }
}

impl Origin for Https {
    fn get(&self, path: &str, etag: Option<&str>, max: u64) -> Result<Answer, String> {
        let late = || format!("{path}: the update took too long");
        for turn in 0u64.. {
            let left = self.until.checked_duration_since(Instant::now()).ok_or_else(late)?;
            let answer = self.runtime.block_on(async { tokio::time::timeout(left, self.once(path, etag, max)).await });
            match answer.map_err(|_| late())? {
                Ok(a) => return Ok(a),
                Err((true, _)) if turn < 2 => std::thread::sleep(Duration::from_secs(2 + 3 * turn)),
                Err((_, why)) => return Err(why),
            }
        }
        Err(late())
    }
}

/// What the index keeps of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Known {
    modified: Timestamp,
    /// Not withdrawn, and names versions or commits.
    active: bool,
}

type Index = BTreeMap<String, Known>;

fn read_index(copy: &Path, ecosystem: &str) -> Option<Index> {
    let text = std::fs::read_to_string(copy.join(format!("{ecosystem}.index"))).ok()?;
    text.lines()
        .map(|l| {
            let mut f = l.split('\t');
            let (id, modified, active) = (f.next()?, clock::parse_stored(f.next()?)?, f.next()? == "1");
            database::file_id_ok(id).then(|| (id.to_string(), Known { modified, active }))
        })
        .collect()
}

fn write_index(copy: &Path, ecosystem: &str, index: &Index) -> Res<()> {
    let text: String = index.iter().map(|(id, k)| format!("{id}\t{}\t{}\n", clock::stored(k.modified), u8::from(k.active))).collect();
    let path = copy.join(format!("{ecosystem}.index"));
    std::fs::write(&path, text).map_err(disk(&path))
}

/// Entries that the source lists and does not give out, each with the second in
/// which that was first seen.
type Waits = BTreeMap<String, i64>;

/// Beside the index and not in the manifest, which has to stay small.
fn read_waits(copy: &Path, ecosystem: &str) -> Waits {
    let text = std::fs::read_to_string(copy.join(format!("{ecosystem}.waiting"))).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('\t')).filter(|(id, _)| database::file_id_ok(id)).filter_map(|(id, at)| Some((id.to_string(), at.parse().ok()?))).collect()
}

fn write_waits(copy: &Path, ecosystem: &str, waits: &Waits) -> Res<()> {
    let text: String = waits.iter().map(|(id, at)| format!("{id}\t{at}\n")).collect();
    put(&copy.join(format!("{ecosystem}.waiting")), text.as_bytes())
}

/// `id`, last change and whether it says anything; `None`: not an entry.
fn facts(bytes: &[u8]) -> Option<(String, Known)> {
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        modified: String,
        withdrawn: Option<String>,
        #[serde(default)]
        affected: Vec<Affected>,
    }
    #[derive(Deserialize)]
    struct Affected {
        #[serde(default)]
        ranges: Vec<Range>,
        #[serde(default)]
        versions: Vec<serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct Range {
        #[serde(default)]
        events: Vec<BTreeMap<String, serde::de::IgnoredAny>>,
    }
    let e: Entry = serde_json::from_slice(bytes).ok()?;
    let says = |a: &Affected| !a.versions.is_empty() || a.ranges.iter().any(|r| r.events.iter().any(|e| e.contains_key("introduced")));
    let active = e.withdrawn.is_none() && e.affected.iter().any(says);
    Some((e.id, Known { modified: clock::parse_stored(&e.modified)?, active }))
}

/// `<time>,<id>` per line.
fn read_list(bytes: &[u8]) -> Result<BTreeMap<String, Timestamp>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the list of entries is not text")?;
    let mut out = BTreeMap::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let entry = line.split_once(',').and_then(|(time, id)| Some((id.to_string(), clock::parse_stored(time)?)));
        let (id, time) = entry.filter(|(id, _)| database::file_id_ok(id)).ok_or("the list of entries has a line that is not an entry")?;
        if out.insert(id, time).is_some() {
            return Err("the list of entries names one twice".to_string());
        }
        if out.len() > MAX_ENTRIES {
            return Err(format!("the list names more than {MAX_ENTRIES} entries"));
        }
    }
    if out.is_empty() {
        return Err("the list of entries is empty".to_string());
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Manifest {
    schema: u32,
    fetched_at: String,
    ecosystems: BTreeMap<String, Part>,
}

/// One ecosystem of the manifest. The server reads `files`, `checked_at` and
/// `newest`; the rest is for the next run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Part {
    files: usize,
    #[serde(default)]
    checked_at: String,
    /// The last change of the newest entry: a source that never changes any
    /// more is seen here, whatever it answers.
    #[serde(default)]
    newest: String,
    /// Which content this is: the time of the run that brought it.
    #[serde(default)]
    revision: String,
    #[serde(default)]
    list_etag: Option<String>,
    /// Entries here that the source does not list any more.
    #[serde(default)]
    vanished: usize,
    /// Entries that the source lists as changed and does not give out yet.
    #[serde(default)]
    waiting: usize,
    /// The most entries that ever said something: small steps down are still
    /// measured from here.
    #[serde(default)]
    most: usize,
    /// Entries that say less than before, with the second in which that came.
    #[serde(default)]
    less: BTreeMap<String, i64>,
}

/// How the last run ended, for the server and for people.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub schema: u32,
    pub tried_at: String,
    pub ok: bool,
    /// Ecosystem to what went wrong with it (`""`: the copy as a whole).
    #[serde(default)]
    pub problems: BTreeMap<String, OutcomeProblem>,
    /// Ecosystem to entries that the source lists as new or changed and does
    /// not (yet) give out: a cache on the way, or something worse.
    #[serde(default)]
    pub waiting: BTreeMap<String, usize>,
    /// Ecosystem to entries that within the last 30 days came to say less than
    /// before, and were taken.
    #[serde(default)]
    pub less: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutcomeProblem {
    pub code: String,
    pub text: String,
}

fn second(t: Timestamp) -> String {
    format!("{}Z", &clock::stored(t)[..19])
}

/// Written under another name first, so that a reader sees all or nothing.
fn put(path: &Path, bytes: &[u8]) -> Res<()> {
    let new = path.with_extension("new");
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, path)).map_err(disk(path))
}

fn put_json(path: &Path, value: &impl Serialize) -> Res<()> {
    put(path, &serde_json::to_vec_pretty(value).expect("strings and numbers"))
}

/// One ecosystem of the copy that is there.
struct Old {
    dir: PathBuf,
    part: Part,
    index: Index,
    waits: Waits,
}

/// What the manifest keeps of one look at the list.
#[derive(Default)]
struct Seen {
    etag: Option<String>,
    vanished: usize,
    waits: Waits,
}

/// What a run found for one ecosystem.
enum Found {
    /// Nothing new. The list may still be another one.
    Same(Seen),
    New { index: Index, seen: Seen, less: BTreeMap<String, i64> },
}

pub struct Updater<'a> {
    pub root: PathBuf,
    pub origin: &'a dyn Origin,
    pub now: Timestamp,
    /// The administrator has looked: take a much smaller list.
    pub accept_smaller: bool,
    pub ecosystems: &'a [&'a str],
    /// The fewest entries of a first copy.
    pub least: &'a [(&'a str, usize)],
    /// What a first copy of crates.io has to find ([`WELL_KNOWN`]).
    pub well_known: &'a [(&'a str, &'a str, &'a str)],
}

fn active(index: &Index) -> usize {
    index.values().filter(|k| k.active).count()
}

/// More than 2 percent (and more than 20) fewer.
fn much_fewer(new: usize, old: usize) -> bool {
    old.saturating_sub(new) > (old / 50).max(20) || (old > 0 && new == 0)
}

/// More than 3 percent (and more than 20) that say less than a month ago. Of
/// RustSec's 1100 advisories it was never more than 20 in 30 days since 2022;
/// withdrawals at GitHub add up to 25.
fn many_less(less: usize, entries: usize) -> bool {
    less > (entries * 3 / 100).max(20)
}

impl Updater<'_> {
    /// One run. `Ok(true)`: there is a new copy; `Ok(false)`: the copy is
    /// still what the source has, and its date moved.
    pub fn run(&self) -> Result<bool, Vec<Problem>> {
        let lock = self.lock().map_err(|e| vec![e])?;
        let result = self.locked_run();
        // Said aloud: a child of this process may still hold a copy of the file.
        let _ = lock.unlock();
        result
    }

    fn locked_run(&self) -> Result<bool, Vec<Problem>> {
        let result = self.clear().and_then(|()| self.update());
        let result = self.clear().and(result);
        let problems: BTreeMap<String, OutcomeProblem> = match &result {
            Ok((_, failed)) => failed.iter().map(|(eco, p)| (eco.clone(), OutcomeProblem { code: p.code.into(), text: p.text.clone() })).collect(),
            Err(p) => BTreeMap::from([(String::new(), OutcomeProblem { code: p.code.into(), text: p.text.clone() })]),
        };
        let outcome = Outcome { schema: 1, tried_at: second(self.now), ok: problems.is_empty(), problems, waiting: self.counted(|p| p.waiting), less: self.counted(|p| self.lately(p).len()) };
        put_json(&self.root.join(RESULT), &outcome).map_err(|e| vec![e])?;
        match result {
            Ok((new, failed)) if failed.is_empty() => Ok(new),
            Ok((_, failed)) => Err(failed.into_values().collect()),
            Err(p) => Err(vec![p]),
        }
    }

    /// A number of each part of the copy, where it is not 0.
    fn counted(&self, number: impl Fn(&Part) -> usize) -> BTreeMap<String, usize> {
        let parts = self.old().map(|(_, m)| m.ecosystems).unwrap_or_default();
        parts.into_iter().map(|(name, p)| (name, number(&p))).filter(|(_, n)| *n > 0).collect()
    }

    /// The entries of `part` that came to say less in the last 30 days.
    fn lately(&self, part: &Part) -> BTreeMap<String, i64> {
        let since = self.now.as_second() - LESS_SECS;
        part.less.iter().filter(|(_, at)| **at > since).map(|(id, at)| (id.clone(), *at)).collect()
    }

    /// Until when a part is current: never past the first look at a change that
    /// the source still keeps back, so that such a copy grows old. A new entry
    /// that is here and cannot be read is told by the server itself.
    fn current_until(&self, waits: &Waits, index: &Index) -> String {
        let unread = |id: &String| index.get(id).is_some_and(|k| k.modified == Timestamp::UNIX_EPOCH);
        let first = waits.iter().filter(|(id, _)| !unread(id)).filter_map(|(_, at)| Timestamp::from_second(*at).ok()).min();
        second(first.map_or(self.now, |f| f.min(self.now)))
    }

    fn lock(&self) -> Res<std::fs::File> {
        let copies = self.root.join("copies");
        std::fs::create_dir_all(&copies).map_err(disk(&copies))?;
        let path = self.root.join("lock");
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(disk(&path))?;
        file.try_lock().map_err(|_| problem("busy", "another update is running"))?;
        Ok(file)
    }

    fn old(&self) -> Option<(PathBuf, Manifest)> {
        let copy = self.root.join(CURRENT).canonicalize().ok().filter(|c| c.is_dir())?;
        let m: Manifest = serde_json::from_slice(&std::fs::read(copy.join(MANIFEST)).ok()?).ok()?;
        (m.schema == 1).then_some((copy, m))
    }

    fn update(&self) -> Res<(bool, BTreeMap<String, Problem>)> {
        match self.attempt(self.old()) {
            // Without the old copy nothing is compared with it, so it is left
            // out only when it cannot be read itself.
            Err(p) if p.code == "damaged" && self.old().is_some_and(|(copy, _)| Database::load_with(&copy, &Limits::everything()).is_err()) => self.attempt(None),
            r => r,
        }
    }

    fn attempt(&self, old: Option<(PathBuf, Manifest)>) -> Res<(bool, BTreeMap<String, Problem>)> {
        let name = clock::stored(self.now)[..19].replace([':', '-'], "");
        let copies = self.root.join("copies");
        let (made, part) = (copies.join(&name), copies.join(format!("{name}.part")));
        self.remove(&part)?;
        std::fs::create_dir(&part).map_err(disk(&part))?;
        let mut manifest = Manifest { schema: 1, ..Default::default() };
        let mut failed = BTreeMap::new();
        let mut unchanged = Vec::new();
        let mut firsts = false;
        for eco in self.ecosystems.iter().copied() {
            let old = old.as_ref().and_then(|(copy, m)| Some(Old { dir: copy.join(eco), part: m.ecosystems.get(eco)?.clone(), index: read_index(copy, eco)?, waits: read_waits(copy, eco) }));
            let first = old.is_none();
            let found = self.ecosystem(eco, old.as_ref(), &part);
            match (found, old) {
                (Ok(Found::New { index, seen, less }), o) => {
                    let changed = |active: bool| index.values().filter(|k| k.active || !active).map(|k| k.modified).max();
                    // A change of what was withdrawn is no sign of life.
                    let newest = changed(true).or(changed(false)).map(clock::stored).unwrap_or_default();
                    let now = self.current_until(&seen.waits, &index);
                    firsts |= first && eco == "crates.io";
                    let before = o.as_ref().filter(|_| !self.accept_smaller).map_or(0, |o| o.part.most);
                    manifest.ecosystems.insert(eco.to_string(), Part { files: index.len(), checked_at: now, newest, revision: name.clone(), list_etag: seen.etag, vanished: seen.vanished, waiting: seen.waits.len(), most: active(&index).max(before), less });
                    write_index(&part, eco, &index)?;
                    write_waits(&part, eco, &seen.waits)?;
                }
                (Ok(Found::Same(seen)), Some(mut o)) => {
                    let p = Part { checked_at: self.current_until(&seen.waits, &o.index), list_etag: seen.etag, vanished: seen.vanished, waiting: seen.waits.len(), ..o.part.clone() };
                    manifest.ecosystems.insert(eco.to_string(), p);
                    o.waits = seen.waits;
                    unchanged.push((eco, o));
                }
                (Ok(Found::Same(_)), None) => return Err(problem("source", format!("{eco}: \"not modified\" without a copy here"))),
                // Not a word against the source: the copy here has to be cured first.
                (Err(p), _) if p.code == "damaged" => return Err(p),
                (Err(p), o) => {
                    failed.insert(eco.to_string(), Problem { code: p.code, text: format!("{eco}: {}", p.text) });
                    self.remove(&part.join(eco))?;
                    if let Some(o) = o {
                        manifest.ecosystems.insert(eco.to_string(), o.part.clone());
                        unchanged.push((eco, o));
                    }
                }
            }
        }
        // What the copy in use has is never left out of the next one: better an
        // older copy than one that says nothing about a source.
        let in_use = self.old().map(|(_, m)| m.ecosystems).unwrap_or_default();
        if let Some(p) = failed.iter().find(|(eco, _)| in_use.contains_key(*eco) && !manifest.ecosystems.contains_key(*eco)).map(|(_, p)| p.clone()) {
            return Err(p);
        }
        // The date of the whole is that of its oldest part.
        manifest.fetched_at = manifest.ecosystems.values().map(|p| p.checked_at.clone()).min().unwrap_or_default();
        if manifest.ecosystems.is_empty() {
            self.remove(&part)?;
            return Ok((false, failed));
        }
        if let (Some((copy, _)), true) = (&old, unchanged.len() == manifest.ecosystems.len()) {
            self.remove(&part)?;
            // A new date only for a copy that the server can read.
            Database::load_with(copy, &Limits::everything()).map_err(|e| problem("damaged", format!("the copy here cannot be used: {}", e.text())))?;
            for (eco, o) in &unchanged {
                write_waits(copy, eco, &o.waits)?;
            }
            put_json(&copy.join(MANIFEST), &manifest)?;
            return Ok((false, failed));
        }
        for (eco, o) in &unchanged {
            let to = part.join(eco);
            std::fs::create_dir(&to).map_err(disk(&to))?;
            for id in o.index.keys() {
                link(&o.dir, &to, id)?;
            }
            write_index(&part, eco, &o.index)?;
            write_waits(&part, eco, &o.waits)?;
        }
        put_json(&part.join(MANIFEST), &manifest)?;
        // Read back exactly as the server will, before it can be seen.
        let db = Database::load_with(&part, &Limits::everything()).map_err(|e| problem("damaged", format!("the new copy cannot be used: {}", e.text())))?;
        if firsts && !self.accept_smaller {
            let lost: Vec<&str> = self.well_known.iter().filter(|(id, name, version)| !check::finds(&db, id, name, version)).map(|w| w.0).collect();
            if lost.len() > WELL_KNOWN_GONE {
                return Err(problem("rewritten", format!("old, well-known advisories do not say any more what they said ({}): not taken. If this is right: {SUBCOMMAND} <dir> --accept-smaller", lost.join(", "))));
            }
        }
        drop(db);
        sync(&part)?;
        std::fs::rename(&part, &made).map_err(disk(&made))?;
        let link = self.root.join("current.new");
        if std::fs::symlink_metadata(&link).is_ok() {
            std::fs::remove_file(&link).map_err(disk(&link))?;
        }
        std::os::unix::fs::symlink(Path::new("copies").join(&name), &link).map_err(disk(&link))?;
        let current = self.root.join(CURRENT);
        std::fs::rename(&link, &current).map_err(disk(&current))?;
        // The one before stays: a server may be reading it now.
        let before = old.as_ref().map(|(copy, _)| copy.clone());
        for e in std::fs::read_dir(&copies).map_err(disk(&copies))?.flatten() {
            if e.file_name() != name.as_str() && Some(e.path().canonicalize().unwrap_or_default()) != before {
                self.remove(&e.path())?;
            }
        }
        Ok((true, failed))
    }

    /// Removes what an interrupted run left.
    fn clear(&self) -> Res<()> {
        let copies = self.root.join("copies");
        for e in std::fs::read_dir(&copies).map_err(disk(&copies))?.flatten() {
            if e.path().extension().is_some_and(|x| x == "part") {
                self.remove(&e.path())?;
            }
        }
        Ok(())
    }

    /// Removes one folder under `copies/`.
    fn remove(&self, path: &Path) -> Res<()> {
        debug_assert!(path.starts_with(self.root.join("copies")));
        match std::fs::remove_dir_all(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(disk(path)(e)),
            _ => Ok(()),
        }
    }

    /// Puts the entries of `eco` into `<part>/<eco>`, unless nothing changed.
    fn ecosystem(&self, eco: &str, old: Option<&Old>, part: &Path) -> Res<Found> {
        let source = |e: String| problem("source", e);
        let etag = old.and_then(|o| o.part.list_etag.as_deref());
        let (bytes, etag) = match self.origin.get(&format!("{eco}/modified_id.csv"), etag, MAX_LIST_BYTES).map_err(|e| problem("network", e))? {
            Answer::NotModified => return Ok(Found::Same(old.map(|o| Seen { etag: o.part.list_etag.clone(), vanished: o.part.vanished, waits: o.waits.clone() }).unwrap_or_default())),
            Answer::Missing => return Err(source("the source has no list of this ecosystem".into())),
            Answer::Body { bytes, etag } => (bytes, etag),
        };
        let list = read_list(&bytes).map_err(source)?;
        let empty = Index::new();
        let known = old.map_or(&empty, |o| &o.index);
        if !self.accept_smaller && known.keys().filter(|id| !list.contains_key(*id)).count() > (known.len() / 50).max(20) {
            return Err(problem("shrunk", format!("the source lists {} entries, here are {}: not taken. If this is right: {SUBCOMMAND} <dir> --accept-smaller", list.len(), known.len())));
        }
        let missing = |index: &Index| -> Vec<String> { list.iter().filter(|(id, t)| index.get(*id).is_none_or(|k| k.modified < **t)).map(|(id, _)| id.clone()).collect() };
        let gone = |index: &Index| index.keys().filter(|id| !list.contains_key(*id)).count();
        let waits = |index: &Index| -> Waits {
            let first = |id: &String| old.filter(|_| !self.accept_smaller).and_then(|o| o.waits.get(id)).copied().unwrap_or(self.now.as_second());
            missing(index).into_iter().map(|id| (id.clone(), first(&id))).collect()
        };
        let wanted = missing(known);
        // An accepted shorter list also drops here what the source has not.
        let drop = self.accept_smaller && gone(known) > 0;
        if wanted.is_empty() && old.is_some() && !drop {
            return Ok(Found::Same(Seen { etag, vanished: gone(known), waits: Waits::new() }));
        }
        let dir = part.join(eco);
        std::fs::create_dir(&dir).map_err(disk(&dir))?;
        let mut new = Index::new();
        let mut less = old.map(|o| self.lately(&o.part)).unwrap_or_default();
        let watched = WATCHED.contains(&eco);
        let latest = clock::unix_now().max(self.now.as_second()) + MAX_SKEW_SECS;
        // Takes an entry when it is newer than the one here.
        let mut take = |new: &mut Index, id: &str, bytes: Vec<u8>| -> Result<(), String> {
            let before = known.get(id);
            let k = match facts(&bytes) {
                Some((named, _)) if named != id => return Err(format!("{id}: the file holds the entry {}", database::clean(&named, 64))),
                Some((_, k)) if k.modified.as_second() > latest => return Err(format!("{id}: changed in the future")),
                Some((_, k)) => k,
                // Not readable: the older one is better; without one the
                // server says that something could not be read.
                None if before.is_some() => return Ok(()),
                None => Known { modified: Timestamp::UNIX_EPOCH, active: false },
            };
            if before.is_some_and(|b| b.modified >= k.modified) {
                return Ok(());
            }
            if let Some(o) = old.filter(|_| watched && before.is_some_and(|b| b.active)) {
                let read = |bytes: &[u8]| database::parse_advisory(bytes).ok();
                let was = database::read_bounded(&o.dir.join(format!("{id}.json")), MAX_ENTRY_BYTES).ok().flatten().and_then(|b| read(&b));
                // One that Guard cannot read any more says nothing.
                if was.is_some_and(|was| read(&bytes).is_none_or(|new| check::says_less(&was, &new))) {
                    less.insert(id.to_string(), self.now.as_second());
                }
            }
            std::fs::write(dir.join(format!("{id}.json")), bytes).map_err(|e| format!("{id}: {e}"))?;
            new.insert(id.to_string(), k);
            Ok(())
        };
        let mut single = wanted;
        if single.len() > MAX_SINGLE || old.is_none() {
            let zip = match self.origin.get(&format!("{eco}/all.zip"), None, MAX_ZIP_BYTES).map_err(|e| problem("network", e))? {
                Answer::Body { bytes, .. } => bytes,
                _ => return Err(source("the source has no archive of this ecosystem".into())),
            };
            let bounds = archive::Bounds { files: MAX_ENTRIES, file_bytes: MAX_ENTRY_BYTES as usize, total_bytes: MAX_TOTAL_BYTES };
            archive::each(&zip, &bounds, |id, bytes| take(&mut new, id, bytes)).map_err(source)?;
            single.retain(|id| list.get(id).is_some_and(|t| new.get(id).or(known.get(id)).is_none_or(|k| k.modified < *t && k.modified != Timestamp::UNIX_EPOCH)));
            if single.len() > MAX_SINGLE {
                return Err(source(format!("the archive lacks {} entries of the list", single.len())));
            }
        }
        for id in &single {
            match self.origin.get(&format!("{eco}/{id}.json"), None, MAX_ENTRY_BYTES).map_err(|e| problem("network", e))? {
                Answer::Body { bytes, .. } => take(&mut new, id, bytes).map_err(source)?,
                // Listed a moment ago, gone now: the next run looks again.
                _ => continue,
            }
        }
        if new.is_empty() && old.is_some() && !drop {
            self.remove(&dir)?;
            return Ok(Found::Same(Seen { etag: None, vanished: gone(known), waits: waits(known) }));
        }
        let least = self.least.iter().find(|l| l.0 == eco).map_or(1, |l| l.1);
        if old.is_none() && active(&new) < least {
            return Err(problem("shrunk", format!("the source has fewer than {least} entries that say something: not taken")));
        }
        let old_dir = old.map(|o| o.dir.as_path());
        let mut index = new;
        for (id, k) in known.iter() {
            if !index.contains_key(id) && !(drop && !list.contains_key(id)) {
                link(old_dir.expect("known entries have a folder"), &dir, id)?;
                index.insert(id.clone(), *k);
            }
        }
        let most = old.map_or(0, |o| o.part.most.max(active(known)));
        if !self.accept_smaller && much_fewer(active(&index), most) {
            return Err(problem("shrunk", format!("{} entries say something, there were {most}: not taken. If this is right: {SUBCOMMAND} <dir> --accept-smaller", active(&index))));
        }
        if self.accept_smaller {
            less.clear();
        } else if many_less(less.len(), known.len()) {
            let some: Vec<&str> = less.keys().take(5).map(String::as_str).collect();
            return Err(problem("rewritten", format!("{} entries say less than 30 days ago ({}, ...): not taken. If this is right: {SUBCOMMAND} <dir> --accept-smaller", less.len(), some.join(", "))));
        }
        // An older file than the list says (a cache on the way) is looked for
        // again next time: then the list must not count as seen.
        let waits = waits(&index);
        let seen = Seen { etag: etag.filter(|_| waits.is_empty()), vanished: gone(&index), waits };
        Ok(Found::New { index, seen, less })
    }
}

fn link(from: &Path, to: &Path, id: &str) -> Res<()> {
    let name = format!("{id}.json");
    std::fs::hard_link(from.join(&name), to.join(&name)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => problem("damaged", format!("{name} is missing in the old copy")),
        _ => disk(to)(e),
    })
}

/// Everything of the file system on the disk, before the copy gets its name.
fn sync(dir: &Path) -> Res<()> {
    use std::os::fd::AsRawFd as _;
    let file = std::fs::File::open(dir).map_err(disk(dir))?;
    // SAFETY: a call on an open descriptor.
    match unsafe { libc::syncfs(file.as_raw_fd()) } {
        0 => Ok(()),
        _ => Err(disk(dir)(std::io::Error::last_os_error())),
    }
}

/// The result of the last run beside the copy that `dir` (the link) names.
pub fn last_outcome(dir: &Path) -> Option<Outcome> {
    let bytes = database::read_bounded(&dir.parent()?.join(RESULT), 64 << 10).ok()??;
    let mut o: Outcome = serde_json::from_slice(&bytes).ok()?;
    o.tried_at = database::clean(&o.tried_at, 40);
    o.waiting = o.waiting.into_iter().take(10).map(|(k, n)| (database::clean(&k, 40), n)).collect();
    o.less = o.less.into_iter().take(10).map(|(k, n)| (database::clean(&k, 40), n)).collect();
    o.problems = o.problems.into_iter().take(10).map(|(k, p)| (database::clean(&k, 40), OutcomeProblem { code: database::clean(&p.code, 40), text: database::clean(&p.text, 300) })).collect();
    Some(o)
}

#[expect(clippy::print_stdout, reason = "the answer of a command")]
fn both(english: &str, polish: &str) {
    println!("{english}\n{polish}");
}

/// The command. Exit code 0: the data are current.
#[expect(clippy::print_stderr, reason = "the answer of a command")]
pub fn command(args: &[String]) -> i32 {
    let accept_smaller = args.iter().any(|a| a == "--accept-smaller");
    let dirs: Vec<&String> = args.iter().filter(|a| *a != "--accept-smaller").collect();
    let [dir] = dirs[..] else {
        eprintln!("usage: koval-server {SUBCOMMAND} <directory> [--accept-smaller]\nużycie: koval-server {SUBCOMMAND} <katalog> [--accept-smaller]");
        return 2;
    };
    if dir.starts_with('-') || !Path::new(dir).is_absolute() {
        eprintln!("{SUBCOMMAND}: the directory must be an absolute path\n{SUBCOMMAND}: katalog musi być ścieżką bezwzględną");
        return 2;
    }
    let origin = match Https::new() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{SUBCOMMAND}: {e}");
            return 1;
        }
    };
    let updater = Updater { root: PathBuf::from(dir), origin: &origin, now: clock::now(), accept_smaller, ecosystems: FETCHED, least: LEAST, well_known: WELL_KNOWN };
    match updater.run() {
        Ok(true) => both("There is a new copy of the advisories.", "Jest nowa kopia ostrzeżeń."),
        Ok(false) => both("The copy of the advisories is up to date.", "Kopia ostrzeżeń jest aktualna."),
        Err(problems) => {
            eprintln!("The advisories were not (all) updated; the copy from before stays, with its date.\nNie zaktualizowano (wszystkich) ostrzeżeń; zostaje poprzednia kopia, ze swoją datą.");
            problems.iter().for_each(|p| eprintln!("{}: {}", p.code, p.text));
            return 1;
        }
    }
    0
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
