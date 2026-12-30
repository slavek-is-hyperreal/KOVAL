//! The policy, the matching and the report.

use super::components::{Component, Failure, Inventory, Source};
use super::database::{key, same_name, Advisory, Database, DbError, Event, Range, RangeKind, Severity};
use super::version::{self, Scheme};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const DEFAULT_MAX_AGE_DAYS: u32 = 3;
/// Refused because of what is in the program.
pub const CODE_REFUSED: &str = "KV-G0001";
/// Refused because the check could not be made (`deny`).
pub const CODE_UNCHECKED: &str = "KV-G0002";
const MAX_GIT_EVENTS: usize = 2000;
/// A clock of the mirror may run this far ahead.
pub const MAX_SKEW_SECS: i64 = 86_400;
/// Both sources change nearly every day. One that has been silent for longer
/// may be held still by somebody, whatever date the last look has.
pub const MAX_SILENCE_SECS: i64 = 14 * 86_400;

// ---- policy -----------------------------------------------------------------

/// In order of strictness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Off,
    Warn,
    Deny,
}

impl Policy {
    pub fn word(self) -> &'static str {
        match self {
            Policy::Off => "off",
            Policy::Warn => "warn",
            Policy::Deny => "deny",
        }
    }

    pub fn parse(s: &str) -> Result<Policy, String> {
        match s {
            "off" => Ok(Policy::Off),
            "warn" => Ok(Policy::Warn),
            "deny" => Ok(Policy::Deny),
            _ => Err(format!("guard policy must be off, warn or deny, not {:?}", super::database::clean(s, 32))),
        }
    }
}

/// The administrator's floor, raised by the request and by the project.
/// `project` is the value in `koval.toml`: the repository that is judged can
/// never lower anything, and a value that is not a policy is an error.
pub fn effective(floor: Policy, request: Option<Policy>, project: Option<&str>) -> Result<Policy, String> {
    let project = project.map(Policy::parse).transpose().map_err(|e| format!("koval.toml: {e}"))?;
    Ok([request, project].into_iter().flatten().fold(floor, Policy::max))
}

/// What the administrator sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub floor: Policy,
    pub max_age_days: u32,
    pub dir: PathBuf,
}

impl Settings {
    /// No copy, and only a warning.
    pub fn without_data() -> Settings {
        Settings { floor: Policy::Warn, max_age_days: DEFAULT_MAX_AGE_DAYS, dir: PathBuf::from("/nonexistent/advisories/current") }
    }

    /// `policy`, `max_age`, `dir`: the three variables; `db`: `KOVAL_DB`.
    pub fn from_values(policy: Option<&str>, max_age: Option<&str>, dir: Option<&str>, db: &str) -> Result<Settings, String> {
        let set = |v: Option<&str>| v.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
        let floor = set(policy).map_or(Ok(Policy::Warn), |p| Policy::parse(&p))?;
        let max_age_days = set(max_age).map_or(Ok(DEFAULT_MAX_AGE_DAYS), |a| a.parse().map_err(|_| "KOVAL_GUARD_MAX_AGE_DAYS is not a number of days".to_string()))?;
        let beside_db = Path::new(db).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).join("advisories").join(super::update::CURRENT);
        Ok(Settings { floor, max_age_days, dir: set(dir).map_or(beside_db, PathBuf::from) })
    }

    pub fn from_env() -> Result<Settings, String> {
        let var = |n: &str| std::env::var(n).ok();
        Settings::from_values(
            var("KOVAL_GUARD_POLICY").as_deref(),
            var("KOVAL_GUARD_MAX_AGE_DAYS").as_deref(),
            var("KOVAL_ADVISORIES_DIR").as_deref(),
            var("KOVAL_DB").as_deref().unwrap_or("koval.db"),
        )
    }
}

// ---- the report -------------------------------------------------------------

/// The words of `ideas/panel-ux.md` section 4. Old data keeps the word and sets `database.stale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Refused,
    Found,
    /// Only findings that an exception covers are left.
    Allowed,
    NoneKnown,
    NoneKnownPartial,
    NothingIdentified,
    NotChecked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Malicious,
    VulnerableFixed,
    /// Under `deny` this one needs an exception.
    VulnerableUnfixed,
    DatabaseMissing,
    DatabaseDamaged,
    DatabaseStale,
    ComponentListUnreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DbState {
    Ok,
    Missing,
    Damaged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseInfo {
    pub state: DbState,
    /// Older than `max_age_days`, or its source is silent.
    pub stale: bool,
    pub fetched_at: Option<String>,
    pub age_days: Option<i64>,
    pub max_age_days: u32,
    /// The last change of the newest entry, in seconds.
    pub newest_unix: Option<i64>,
    /// Ecosystem to number of entries.
    pub ecosystems: BTreeMap<String, usize>,
    /// Entries of the data that could not be read; the first of them by name.
    pub unreadable: usize,
    pub unreadable_entries: Vec<String>,
    /// Ecosystems that are not fully checked: nobody can say what one of
    /// their unreadable entries speaks of.
    pub incomplete: Vec<String>,
}

/// In the order of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Malicious,
    Vulnerability,
    Notice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The advisory speaks of this very component.
    Exact,
    /// A git dependency, or a crate that lies in the project, with the name and
    /// version of an affected crate. It may be repaired without a new version
    /// number, or be another one: told, never refused.
    SameNameAndVersion,
}

/// What the data say about a part, whichever part of that name and version it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub id: String,
    /// Its other names.
    pub aliases: Vec<String>,
    pub kind: Kind,
    #[serde(with = "severity")]
    pub severity: Severity,
    pub summary: String,
    /// Versions (or commits) above this one that the finding does not cover.
    pub fixed: Vec<String>,
    pub basis: Basis,
}

/// One thing that is known about one part. A lock file can name one crate in
/// thousands of versions, so what they have in common is held once.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "Flat", into = "Flat")]
pub struct Finding {
    pub component: Arc<Component>,
    pub refuses: bool,
    /// Its place in the list of exceptions.
    pub allowed: Option<usize>,
    /// Everything that is known about this part, and the place in it.
    all: Arc<[About]>,
    at: usize,
}

impl Deref for Finding {
    type Target = About;
    fn deref(&self) -> &About {
        &self.all[self.at]
    }
}

impl Finding {
    /// All that is known about the same part.
    pub fn all(&self) -> &Arc<[About]> {
        &self.all
    }
}

impl PartialEq for Finding {
    fn eq(&self, o: &Finding) -> bool {
        (&self.component, self.refuses, self.allowed, &**self) == (&o.component, o.refuses, o.allowed, &**o)
    }
}

impl Eq for Finding {}

/// A finding as it is written.
#[derive(Serialize, Deserialize)]
struct Flat {
    component: Component,
    #[serde(flatten)]
    about: About,
    refuses: bool,
    allowed: Option<usize>,
}

impl From<Flat> for Finding {
    fn from(f: Flat) -> Finding {
        Finding { component: Arc::new(f.component), refuses: f.refuses, allowed: f.allowed, all: Arc::new([f.about]), at: 0 }
    }
}

impl From<Finding> for Flat {
    fn from(f: Finding) -> Flat {
        Flat { component: (*f.component).clone(), about: (*f).clone(), refuses: f.refuses, allowed: f.allowed }
    }
}

/// One advisory that is accepted for one version of one part, for a time. A
/// malicious package is never accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exception {
    /// Any of its names.
    pub advisory: String,
    pub component: String,
    pub version: String,
    pub reason: String,
    /// The last day.
    pub until: crate::clock::Date,
    pub by_admin: bool,
}

impl Exception {
    fn is_for(&self, c: &Component) -> bool {
        c.name == self.component && c.version.as_deref() == Some(&self.version)
    }

    fn names(&self, a: &About) -> bool {
        a.id == self.advisory || a.aliases.contains(&self.advisory)
    }
}

/// What a check goes by.
#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    pub policy: Policy,
    pub max_age_days: u32,
    pub now_unix: i64,
    /// Those that hold for this program.
    pub allowed: &'a [Exception],
    /// The administrator's floor is `deny`: only their exceptions count.
    pub only_admins: bool,
}

mod severity {
    use super::Severity::{self, *};
    use serde::{Deserialize as _, Deserializer, Serializer};

    const NAMES: [(Severity, &str); 5] = [(Critical, "critical"), (High, "high"), (Unrated, "unrated"), (Medium, "medium"), (Low, "low")];

    pub fn serialize<S: Serializer>(v: &Severity, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(NAMES.iter().find(|n| n.0 == *v).map_or("unrated", |n| n.1))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Severity, D::Error> {
        let s = String::deserialize(d)?;
        Ok(NAMES.iter().find(|n| n.1 == s).map_or(Unrated, |n| n.0))
    }
}

/// Why a component was not compared (or not completely).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    OtherRegistry,
    GitSource,
    LocalPath,
    NoSourcePackage,
    UnknownLibrary,
    CopiedSource,
    NoDataForEcosystem,
    ReleaseNotInData,
    NoDataForRepository,
    CommitHistoryNeeded,
    UnreadableVersion,
    UnreadableRange,
    /// An entry of the data that names it could not be read.
    UnreadableEntry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotCompared {
    pub component: Component,
    pub why: Why,
}

/// The one result of a check, for the job, the provenance, the CLI and the
/// panel. No floats; lists are in a fixed order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub schema: u32,
    pub policy: Policy,
    pub verdict: Verdict,
    pub refused: bool,
    pub reasons: Vec<Reason>,
    pub database: DatabaseInfo,
    /// Components compared completely.
    pub compared: usize,
    /// Parts of the project itself: not dependencies, not counted as unknown.
    pub own: usize,
    pub not_compared: Vec<NotCompared>,
    pub findings: Vec<Finding>,
    pub failed: Vec<Failure>,
    /// Parts of a program that this stage does not list at all.
    pub not_examined: Vec<String>,
    /// Where "no finding" says nothing.
    #[serde(skip)]
    pub unsure: Unsure,
}

/// The parts about which these data cannot say that nothing is known: there were
/// no usable data, or they lack or cannot read what they may say of the part. An
/// alert about such a part is not over, and nothing was taken back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unsure {
    pub everything: bool,
    /// Packages of a registry or of Debian, by name.
    packages: BTreeSet<String>,
    /// Parts that go by a commit. A crate of the same name is another part.
    commits: BTreeSet<Component>,
}

impl Unsure {
    fn add(&mut self, c: &Component) {
        match commit_of(c) {
            Some(_) => drop(self.commits.insert(Component { tests_only: false, ..c.clone() })),
            None => drop(self.packages.insert(crate_name(&c.name))),
        }
    }

    /// Of a package of a registry or of Debian.
    pub fn about(&self, name: &str) -> bool {
        self.everything || self.packages.contains(&crate_name(name))
    }

    pub fn about_part(&self, c: &Component) -> bool {
        match commit_of(c) {
            Some(_) => self.everything || self.commits.iter().any(|x| x.name == c.name && x.source == c.source && x.version == c.version),
            None => self.about(&c.name),
        }
    }

    pub fn packages(&self) -> bool {
        self.everything || !self.packages.is_empty()
    }

    pub fn commits(&self) -> impl Iterator<Item = &Component> {
        self.commits.iter()
    }
}

/// A name as crates are found by it.
pub fn crate_name(name: &str) -> String {
    key("crates.io", name).1
}

impl Report {
    pub fn code(&self) -> Option<&'static str> {
        let finding = |r: &Reason| matches!(r, Reason::Malicious | Reason::VulnerableFixed | Reason::VulnerableUnfixed);
        self.refused.then(|| if self.reasons.iter().any(finding) { CODE_REFUSED } else { CODE_UNCHECKED })
    }
}

// ---- matching ---------------------------------------------------------------

/// Whether `ancestor` is `commit` or lies before it, as far as the caller has
/// the history of `repo`. The fetch of a build is shallow: `None`.
pub trait History {
    fn is_ancestor(&self, repo: &str, ancestor: &str, commit: &str) -> Option<bool>;

    /// It knows nothing: all commits that the data do not name are alike.
    fn none(&self) -> bool {
        false
    }
}

pub struct NoHistory;

impl History for NoHistory {
    fn is_ancestor(&self, _: &str, _: &str, _: &str) -> Option<bool> {
        None
    }

    fn none(&self) -> bool {
        true
    }
}

/// `None`: cannot be decided.
type Answer = Option<bool>;

/// Any yes is yes; else any unknown is unknown.
fn any(answers: impl IntoIterator<Item = Answer>) -> Answer {
    let mut out = Some(false);
    for a in answers {
        match a {
            Some(true) => return a,
            None => out = None,
            _ => {}
        }
    }
    out
}

/// The OSV evaluation of one version range: its events in the order of their
/// versions, each opening or ending what is affected.
///
/// The schema leaves open what holds when several events have one version, and
/// entries need not be in order. Beginnings and ends at one version are counted
/// against each other, with one more beginning when the range is open before it:
/// `[a, x)` and `[x, b)` join, and `[x, x)` alone is nothing, wherever the entry
/// has them. Where that says "not affected" and the same events taken in the order
/// of the entry say "affected", the entry can mean two things: undecided.
fn in_range(scheme: Scheme, v: &str, events: &[Event]) -> Answer {
    // Only a beginning can stand before every version (`introduced: "0"`).
    let first = |x: &str, e: &Event| x == "0" && matches!(e, Event::Introduced(_));
    let mut sorted: Vec<(&str, &Event)> = Vec::new();
    let mut limits = Vec::new();
    for e in events {
        let (Event::Introduced(x) | Event::Fixed(x) | Event::LastAffected(x) | Event::Before(x) | Event::Limit(x)) = e else { return None };
        if !first(x, e) && !(x == "*" && matches!(e, Event::Limit(_))) && !version::readable(scheme, x) {
            return None;
        }
        match e {
            Event::Limit(x) => limits.push(x.as_str()),
            _ => sorted.push((x, e)),
        }
    }
    if !sorted.iter().any(|(_, e)| matches!(e, Event::Introduced(_))) {
        return None;
    }
    let order = |a: &(&str, &Event), b: &(&str, &Event)| match (first(a.0, a.1), first(b.0, b.1)) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => version::compare(scheme, a.0, b.0).unwrap_or(Ordering::Equal),
    };
    sorted.sort_by(order);
    // Whether it is open: as counted, and in the order of the entry.
    let (mut counted, mut in_order) = (false, false);
    for at in sorted.chunk_by(|a, b| order(a, b).is_eq()) {
        let here = if first(at[0].0, at[0].1) { Ordering::Greater } else { version::compare(scheme, v, at[0].0)? };
        if here.is_lt() {
            break;
        }
        let count = |which: fn(&Event) -> bool| at.iter().filter(|(_, e)| which(e)).count();
        let begins = count(|e| matches!(e, Event::Introduced(_)));
        // The last affected version itself is still affected.
        let last = count(|e| matches!(e, Event::LastAffected(_)));
        let ends = count(|e| matches!(e, Event::Fixed(_) | Event::Before(_))) + if here.is_gt() { last } else { 0 };
        counted = usize::from(counted) + begins > ends;
        for (_, e) in at {
            match e {
                Event::Introduced(_) => in_order = true,
                Event::LastAffected(_) if !here.is_gt() => {}
                _ => in_order = false,
            }
        }
    }
    let affected = (counted || !in_order).then_some(counted);
    let below_a_limit = limits.is_empty() || limits.iter().any(|l| *l == "*" || version::compare(scheme, v, l).is_some_and(Ordering::is_lt));
    if below_a_limit { affected } else { Some(false) }
}

/// The same for commits. Without history only the commits that the data names
/// are decided.
fn in_git_range(range: &Range, commit: &str, history: &dyn History) -> Answer {
    // Every start is paired with every end: a bound on what others write.
    if range.events.len() > MAX_GIT_EVENTS {
        return None;
    }
    let repo = range.repo.as_deref().unwrap_or("");
    let (mut introduced, mut ends, mut limits) = (Vec::new(), Vec::new(), Vec::new());
    for e in &range.events {
        match e {
            Event::Introduced(c) => introduced.push(c.as_str()),
            Event::Fixed(c) => ends.push((c.as_str(), false)),
            Event::LastAffected(c) => ends.push((c.as_str(), true)),
            // No limit at all.
            Event::Limit(c) if c == "*" => {}
            Event::Limit(c) => limits.push(c.as_str()),
            Event::Before(_) | Event::Unknown => return None,
        }
    }
    let begins = introduced.contains(&commit);
    let end = ends.iter().filter(|(c, _)| *c == commit).map(|(_, last)| *last).max();
    match (begins, end) {
        (_, Some(true)) | (true, None) => return Some(true),
        // Repaired and introduced by one commit: only what else there is could say more.
        (true, Some(false)) if introduced.len() > 1 => return None,
        (_, Some(false)) => return Some(false),
        (false, None) => {}
    }
    let before = |a: &str, b: &str| if a == "0" || a == b { Some(true) } else { history.is_ancestor(repo, a, b) };
    let inside = any(introduced.iter().map(|i| {
        if !before(i, commit)? {
            return Some(false);
        }
        // Ended: a fix (or the last affected commit) between it and this one.
        let ended = any(ends.iter().map(|(end, _)| if before(end, commit)? { before(i, end) } else { Some(false) }));
        ended.map(|e| !e)
    }));
    // Only what a limit is built on; whether that is the limit itself, too, the
    // schema says in two ways.
    let limited = if limits.is_empty() { Some(true) } else { any(limits.iter().map(|l| if *l == commit { None } else { before(commit, l) })) };
    match (inside, limited) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// What one advisory says about one component.
struct Match {
    affected: Answer,
    notice: bool,
    fixed: Vec<String>,
}

fn match_version(a: &Advisory, ecosystem: &str, name: &str, scheme: Scheme, v: &str, collect_fixed: bool) -> Option<Match> {
    let entries: Vec<_> = a.affected.iter().filter(|f| f.ecosystem == ecosystem && same_name(ecosystem, &f.name, name)).collect();
    if entries.is_empty() {
        return None;
    }
    let mut out = Match { affected: Some(false), notice: true, fixed: Vec::new() };
    let answers: Vec<(Answer, bool)> = entries
        .iter()
        .map(|f| {
            let listed = f.versions.iter().any(|x| x.as_ref() == v || version::compare(scheme, x, v) == Some(Ordering::Equal));
            let ranges: Vec<&Range> = f.ranges.iter().filter(|r| r.kind != RangeKind::Git).collect();
            let answer = if listed {
                Some(true)
            } else if ranges.is_empty() && f.versions.is_empty() {
                None
            } else {
                any(ranges.iter().map(|r| if r.kind == RangeKind::Unknown { None } else { in_range(scheme, v, &r.events) }))
            };
            if collect_fixed {
                out.fixed.extend(ranges.iter().flat_map(|r| &r.events).filter_map(|e| match e {
                    Event::Fixed(x) => Some(x.clone()),
                    _ => None,
                }));
            }
            (answer, f.notice)
        })
        .collect();
    out.affected = any(answers.iter().map(|a| a.0));
    out.notice = answers.iter().filter(|a| a.0 != Some(false)).all(|a| a.1);
    Some(out)
}

fn match_commit(a: &Advisory, repo: &str, commit: &str, history: &dyn History) -> Option<Match> {
    let mut answers = Vec::new();
    let mut fixed = Vec::new();
    let mut notice = true;
    for f in &a.affected {
        for r in f.ranges.iter().filter(|r| r.kind == RangeKind::Git && r.repo.as_deref() == Some(repo)) {
            let answer = in_git_range(r, commit, history);
            notice &= f.notice || answer == Some(false);
            answers.push(answer);
            fixed.extend(r.events.iter().filter_map(|e| match e {
                Event::Fixed(x) => Some(x.clone()),
                _ => None,
            }));
        }
    }
    (!answers.is_empty()).then(|| Match { affected: any(answers), notice, fixed })
}

/// The ecosystem, order and version of a component with a package name.
fn package(c: &Component) -> Option<(String, Scheme, &str)> {
    let v = c.version.as_deref()?;
    match &c.source {
        Source::CratesIo | Source::Git { .. } | Source::Path | Source::Own => Some(("crates.io".to_string(), Scheme::Semver, v)),
        Source::Debian { release } => Some((format!("Debian:{release}"), Scheme::Debian, v)),
        _ => None,
    }
}

fn commit_of(c: &Component) -> Option<(&str, &str)> {
    match &c.source {
        Source::Git { repository, commit } | Source::Submodule { repository, commit } | Source::Project { repository, commit } => Some((repository, commit)),
        _ => None,
    }
}

#[cfg(test)]
pub fn says_at(a: &Advisory, ecosystem: &str, name: &str, v: &str) -> Option<bool> {
    let scheme = if ecosystem == "crates.io" { Scheme::Semver } else { Scheme::Debian };
    match_version(a, ecosystem, name, scheme, v, false)?.affected
}

/// How many different questions these components are.
#[cfg(test)]
pub fn questions(inventory: &Inventory, db: &Database) -> usize {
    let mut m = Matcher::new(db, &NoHistory);
    inventory.components.iter().for_each(|c| drop(m.answer(c)));
    m.answers.len()
}

/// Whether the entry `id` speaks of this version of a crate, as a build would
/// be told.
pub fn finds(db: &Database, id: &str, name: &str, v: &str) -> bool {
    let of = |a: &&Advisory| a.id == id && !a.withdrawn;
    db.of_package("crates.io", name).filter(of).any(|a| match_version(a, "crates.io", name, Scheme::Semver, v, false).is_some_and(|m| m.affected == Some(true)))
}

/// So many bounds and versions of one entry are looked at; the longest real one
/// has 1407.
const MAX_PROBED: usize = 5_000;

fn calls_malicious(a: &Advisory) -> bool {
    a.id.starts_with("MAL-") || a.aliases.iter().any(|n| n.starts_with("MAL-"))
}

/// Whether the entry `new` speaks of less than `old` did, its earlier state: a
/// version, a commit or a package that was affected and is not (or no longer
/// readably) so, or a vulnerability that is now only a notice. An advisory that
/// gets its first repaired version counts too: from outside it looks the same.
pub fn says_less(old: &Advisory, new: &Advisory) -> bool {
    if old.withdrawn {
        return false;
    }
    if new.withdrawn || (calls_malicious(old) && !calls_malicious(new)) {
        return true;
    }
    let size = |a: &Advisory| a.affected.iter().map(|f| f.versions.len() + f.ranges.iter().map(|r| 1 + r.events.len()).sum::<usize>()).sum::<usize>();
    if size(new) > MAX_PROBED {
        return size(old) <= MAX_PROBED;
    }
    let less = |before: Option<Match>, after: Option<Match>| match (before, after) {
        (Some(b), Some(a)) => b.affected == Some(true) && (a.affected != Some(true) || (a.notice && !b.notice)),
        (Some(b), None) => b.affected == Some(true),
        (None, _) => false,
    };
    let both = || old.affected.iter().chain(&new.affected);
    let packages: BTreeSet<(&str, &str)> = old.affected.iter().filter(|f| !f.ecosystem.is_empty()).map(|f| (f.ecosystem.as_str(), f.name.as_str())).collect();
    let narrower = packages.into_iter().any(|(eco, name)| {
        let scheme = if eco.starts_with("Debian") { Scheme::Debian } else { Scheme::Semver };
        // Where the answer can change: at a bound, just after a last affected
        // version, before all and after all of them.
        let mut probes: BTreeSet<String> = ["0.0.0-0", "999999999.0.0"].map(str::to_string).into();
        for f in both().filter(|f| f.ecosystem == eco && same_name(eco, &f.name, name)) {
            for e in f.ranges.iter().filter(|r| r.kind != RangeKind::Git).flat_map(|r| &r.events) {
                match e {
                    Event::Introduced(v) | Event::Fixed(v) | Event::Before(v) | Event::Limit(v) => drop(probes.insert(v.clone())),
                    Event::LastAffected(v) => probes.extend([v.clone(), version::after(scheme, v)]),
                    Event::Unknown => {}
                }
            }
        }
        for f in old.affected.iter().filter(|f| f.ecosystem == eco && same_name(eco, &f.name, name)) {
            probes.extend(f.versions.iter().map(|v| v.to_string()));
        }
        let at = |a: &Advisory, v: &str| match_version(a, eco, name, scheme, v, false);
        probes.iter().any(|v| less(at(old, v), at(new, v)))
    });
    narrower || {
        let git = || both().flat_map(|f| &f.ranges).filter(|r| r.kind == RangeKind::Git && r.events.len() <= MAX_GIT_EVENTS);
        let probes: BTreeSet<(&str, &str)> = git()
            .flat_map(|r| r.events.iter().map(move |e| (r.repo.as_deref().unwrap_or(""), e)))
            .filter_map(|(repo, e)| match e {
                Event::Introduced(c) | Event::Fixed(c) | Event::LastAffected(c) | Event::Limit(c) => Some((repo, c.as_str())),
                Event::Before(_) | Event::Unknown => None,
            })
            .collect();
        probes.into_iter().any(|(repo, c)| less(match_commit(old, repo, c, &NoHistory), match_commit(new, repo, c, &NoHistory)))
    }
}

struct Hit<'a> {
    advisory: &'a Advisory,
    found: Match,
    basis: Basis,
}

/// Hits that share a name are one finding.
fn group(hits: Vec<Hit>) -> Vec<(BTreeSet<String>, Vec<Hit>)> {
    let mut groups: Vec<(BTreeSet<String>, Vec<Hit>)> = Vec::new();
    for h in hits {
        let mut names: BTreeSet<String> = h.advisory.aliases.iter().cloned().collect();
        names.insert(h.advisory.id.clone());
        let mut members = vec![h];
        let mut rest = Vec::new();
        for (n, m) in groups {
            if n.is_disjoint(&names) {
                rest.push((n, m));
            } else {
                names.extend(n);
                members.extend(m);
            }
        }
        rest.push((names, members));
        groups = rest;
    }
    groups
}

/// A Debian security notice that repairs several CVEs is left out when each of
/// them is a finding of its own.
fn without_repeated_bundles(mut groups: Vec<(BTreeSet<String>, Vec<Hit>)>) -> Vec<(BTreeSet<String>, Vec<Hit>)> {
    let bundle = |hits: &[Hit]| hits.iter().all(|h| !h.advisory.bundle.is_empty());
    let covered: BTreeSet<String> = groups.iter().filter(|g| !bundle(&g.1)).flat_map(|g| g.0.iter().cloned()).collect();
    groups.retain(|g| !bundle(&g.1) || !g.1.iter().flat_map(|h| &h.advisory.bundle).all(|cve| covered.contains(cve)));
    groups
}

/// The name a finding goes by.
fn main_name(names: &BTreeSet<String>) -> String {
    let rank = |n: &&String| ["MAL-", "RUSTSEC-", "CVE-", "GHSA-"].iter().position(|p| n.starts_with(p)).unwrap_or(4);
    names.iter().min_by_key(rank).cloned().unwrap_or_default()
}

fn about(c: &Component, names: BTreeSet<String>, hits: Vec<Hit>) -> About {
    let id = main_name(&names);
    let kind = if names.iter().any(|n| n.starts_with("MAL-")) {
        Kind::Malicious
    } else if hits.iter().all(|h| h.found.notice) {
        Kind::Notice
    } else {
        Kind::Vulnerability
    };
    let basis = if hits.iter().any(|h| h.basis == Basis::Exact) { Basis::Exact } else { Basis::SameNameAndVersion };
    let mut fixed: Vec<String> = hits.iter().flat_map(|h| h.found.fixed.clone()).collect();
    // An exact finding about a commit names commits, which have no version order.
    if let (Some((eco, scheme, v)), false) = (package(c), basis == Basis::Exact && commit_of(c).is_some()) {
        // A version that another name of the same problem still covers is no repair.
        fixed.retain(|x| {
            version::compare(scheme, x, v) == Some(Ordering::Greater)
                && hits.iter().all(|h| match_version(h.advisory, &eco, &c.name, scheme, x, false).is_none_or(|m| m.affected == Some(false)))
        });
        fixed.sort_by(|a, b| version::compare(scheme, a, b).unwrap_or(Ordering::Equal));
    } else {
        // What the name and version alone found may name versions.
        fixed.retain(|x| x.len() >= 40 && x.bytes().all(|b| b.is_ascii_hexdigit()));
        fixed.sort();
    }
    fixed.dedup();
    if kind == Kind::Malicious {
        fixed.clear();
    }
    let severity = hits.iter().map(|h| h.advisory.severity).filter(|s| *s != Severity::Unrated).min().unwrap_or(Severity::Unrated);
    let summary = hits.iter().find(|h| h.advisory.id == id).unwrap_or(&hits[0]).advisory.summary.clone();
    let aliases = names.into_iter().filter(|n| *n != id).collect();
    About { id, aliases, kind, severity, summary, fixed, basis }
}

/// One component against the data: its hits, why it is not completely compared
/// (`Err(None)`: a part of the project without data, not an unknown), and
/// whether the data lack something that they may say of it.
fn compare<'a>(c: &Component, db: &'a Database, history: &dyn History) -> (Vec<Hit<'a>>, Result<(), Option<Why>>, bool) {
    let mut hits = Vec::new();
    let mut undecided = None;
    let mut take = |advisory: &'a Advisory, found: Option<Match>, basis: Basis, why: Why| {
        if let Some(found) = found {
            match found.affected {
                Some(true) => hits.push(Hit { advisory, found, basis }),
                Some(false) => {}
                None => undecided = Some(why),
            }
        }
    };
    let has = |e: &str| db.ecosystems.contains_key(e);
    let versions = |basis: Basis, take: &mut dyn FnMut(&'a Advisory, Option<Match>, Basis, Why)| -> Result<(), Option<Why>> {
        let Some((eco, scheme, v)) = package(c) else { return Err(Some(Why::UnreadableVersion)) };
        if !has(eco.split(':').next().unwrap_or("")) {
            return Err(Some(Why::NoDataForEcosystem));
        }
        if let Source::Debian { release } = &c.source {
            if !db.debian_releases.contains(release) {
                return Err(Some(Why::ReleaseNotInData));
            }
        }
        if !version::readable(scheme, v) {
            return Err(Some(Why::UnreadableVersion));
        }
        for a in db.of_package(&eco, &c.name).filter(|a| !a.withdrawn) {
            take(a, match_version(a, &eco, &c.name, scheme, v, true), basis, Why::UnreadableRange);
        }
        Ok(())
    };
    let commits = |take: &mut dyn FnMut(&'a Advisory, Option<Match>, Basis, Why)| -> Result<(), Option<Why>> {
        let Some((repo, commit)) = commit_of(c) else { return Err(None) };
        if db.of_repository(repo).next().is_none() {
            return Err(Some(if has("GIT") { Why::NoDataForRepository } else { Why::NoDataForEcosystem }));
        }
        for a in db.of_repository(repo).filter(|a| !a.withdrawn) {
            take(a, match_commit(a, repo, commit, history), Basis::Exact, Why::CommitHistoryNeeded);
        }
        Ok(())
    };
    let mut lacking = false;
    let done = match &c.source {
        Source::CratesIo | Source::Debian { .. } => versions(Basis::Exact, &mut take),
        // Both: what the data says of the commit must not hide what it says of
        // a crate with this name and version, and the other way round.
        Source::Git { .. } => {
            let _ = versions(Basis::SameNameAndVersion, &mut take);
            commits(&mut take).map_err(|_| {
                lacking = true;
                Some(Why::GitSource)
            })
        }
        Source::Submodule { .. } => commits(&mut take),
        // Without data, the project's own commit is not an unknown part.
        Source::Project { .. } => commits(&mut take).map_err(|_| {
            lacking = true;
            None
        }),
        // A copy of a crate that lies in the project, among its own crates or not:
        // only its name and version can be compared, so that is told and never
        // refuses. A crate of the project may bear any name.
        Source::Own | Source::Path => {
            let _ = versions(Basis::SameNameAndVersion, &mut take);
            Err((c.source == Source::Path).then_some(Why::LocalPath))
        }
        Source::OtherRegistry { .. } => Err(Some(Why::OtherRegistry)),
        Source::GuestBinary => Err(Some(Why::NoSourcePackage)),
        Source::SharedLibrary => Err(Some(Why::UnknownLibrary)),
        Source::CopiedSource => Err(Some(Why::CopiedSource)),
    };
    lacking |= undecided.is_some() || matches!(done, Err(Some(Why::NoDataForEcosystem | Why::ReleaseNotInData | Why::NoDataForRepository | Why::UnreadableVersion)));
    let mut done = done.and_then(|()| undecided.map_or(Ok(()), |w| Err(Some(w))));
    let in_project = matches!(c.source, Source::Own | Source::Path);
    let suspect = !in_project && package(c).is_some_and(|(eco, ..)| db.suspect_package(&eco, &c.name)) || commit_of(c).is_some_and(|(repo, _)| db.suspect_repository(repo));
    if suspect {
        (done, lacking) = (Err(Some(Why::UnreadableEntry)), true);
    }
    // An entry that nobody could read and that names nothing may speak of it.
    lacking |= match (&c.source, commit_of(c)) {
        (Source::CratesIo, _) => db.incomplete.contains("crates.io"),
        (Source::Debian { .. }, _) => db.incomplete.contains("Debian"),
        (_, Some(_)) => !db.incomplete.is_empty(),
        _ => false,
    };
    (hits, done, lacking)
}

/// Where a version stands between all those that the data name for a package:
/// two at one place get the same answer.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Place {
    /// At the n-th of them, or before it.
    Crate(usize, bool),
    /// By its text: of Debian no list has one package in many versions.
    Text(String),
    Unreadable,
}

/// What the answer about a component depends on.
#[derive(PartialEq, Eq, Hash)]
struct Asked {
    source: std::mem::Discriminant<Source>,
    package: Option<((String, String), Place)>,
    /// A repository that the data know, and the commit when it matters which.
    commit: Option<(String, Option<String>)>,
}

/// The answer, without the component.
#[derive(Clone)]
struct Answered {
    all: Arc<[About]>,
    done: Result<(), Option<Why>>,
    lacking: bool,
}

/// Compares components; the same question is answered once.
struct Matcher<'a> {
    db: &'a Database,
    history: &'a dyn History,
    /// The versions that the data name for a crate, in their order.
    named: HashMap<(String, String), Vec<&'a str>>,
    answers: HashMap<Asked, Answered>,
    nothing: Arc<[About]>,
}

impl<'a> Matcher<'a> {
    fn new(db: &'a Database, history: &'a dyn History) -> Matcher<'a> {
        Matcher { db, history, named: HashMap::new(), answers: HashMap::new(), nothing: Arc::new([]) }
    }

    fn place(&mut self, eco: &str, scheme: Scheme, name: &str, v: &str) -> Place {
        if !version::readable(scheme, v) {
            return Place::Unreadable;
        }
        if scheme == Scheme::Debian {
            return Place::Text(v.to_string());
        }
        let db = self.db;
        let order = |a: &str, b: &str| version::compare(scheme, a, b).unwrap_or(Ordering::Equal);
        let named = self.named.entry(key(eco, name)).or_insert_with(|| {
            let of = db.of_package(eco, name).flat_map(|a| &a.affected).filter(|f| f.ecosystem == eco && same_name(eco, &f.name, name));
            let bounds = |e: &'a Event| match e {
                Event::Introduced(x) | Event::Fixed(x) | Event::LastAffected(x) | Event::Before(x) | Event::Limit(x) => Some(x.as_str()),
                Event::Unknown => None,
            };
            let events = |f: &'a super::database::Affected| f.ranges.iter().filter(|r| r.kind != RangeKind::Git).flat_map(|r| &r.events).filter_map(bounds);
            let mut all: Vec<&str> = of.flat_map(|f| events(f).chain(f.versions.iter().map(|v| v.as_ref()))).filter(|x| version::readable(scheme, x)).collect();
            all.sort_by(|a, b| order(a, b));
            all.dedup_by(|a, b| order(a, b).is_eq());
            all
        });
        match named.binary_search_by(|x| order(x, v)) {
            Ok(i) => Place::Crate(i, true),
            Err(i) => Place::Crate(i, false),
        }
    }

    fn answer(&mut self, c: &Component) -> Answered {
        let (db, history) = (self.db, self.history);
        // Most crates are named by no entry: that is answered as fast as it is looked up.
        if c.source == Source::CratesIo && db.of_package("crates.io", &c.name).next().is_none() {
            let (_, done, lacking) = compare(c, db, history);
            return Answered { all: self.nothing.clone(), done, lacking };
        }
        let package = package(c).map(|(eco, scheme, v)| (key(&eco, &c.name), self.place(&eco, scheme, &c.name, v)));
        let commit = commit_of(c).filter(|(repo, _)| db.of_repository(repo).next().is_some() || db.suspect_repository(repo)).map(|(repo, commit)| {
            let named = |e: &Event| matches!(e, Event::Introduced(x) | Event::Fixed(x) | Event::LastAffected(x) | Event::Limit(x) if x == commit);
            let mut of_repo = db.of_repository(repo).flat_map(|a| &a.affected).flat_map(|f| &f.ranges).filter(|r| r.repo.as_deref() == Some(repo));
            let matters = !history.none() || of_repo.any(|r| r.events.iter().any(named));
            (repo.to_string(), matters.then(|| commit.to_string()))
        });
        let asked = Asked { source: std::mem::discriminant(&c.source), package, commit };
        let ask = || {
            let (hits, done, lacking) = compare(c, db, history);
            let mut all: Vec<About> = without_repeated_bundles(group(hits)).into_iter().map(|(names, hits)| about(c, names, hits)).collect();
            all.sort_by(|a, b| a.id.cmp(&b.id));
            Answered { all: all.into(), done, lacking }
        };
        self.answers.entry(asked).or_insert_with(ask).clone()
    }
}

/// Which version of a part ends what is known about it.
#[derive(Default)]
pub struct Repairs {
    /// By what is known about a part; that is kept, so that its address stays its own.
    known: HashMap<*const About, (Arc<[About]>, Option<String>)>,
    clean: HashMap<(String, String), bool>,
}

impl Repairs {
    /// The lowest repaired version above the one in the program that no entry
    /// speaks of, notices aside. `None`: nobody knows one; a single entry may
    /// have an end nevertheless ([`About::fixed`]). Debian repairs one weakness
    /// after the other, so there it is the version that ends all that have an end.
    pub fn of(&mut self, f: &Finding, db: Option<&Database>) -> Option<String> {
        let open = |a: &&About| a.kind != Kind::Notice;
        match (&f.component.source, f.basis) {
            (Source::Debian { .. }, _) => {
                f.fixed.first()?;
                let order = |a: &&String, b: &&String| version::compare(Scheme::Debian, a, b).unwrap_or(Ordering::Equal);
                return f.all.iter().filter(open).filter_map(|a| a.fixed.first()).max_by(order).cloned();
            }
            // Commits have no order: only when there is one thing with one end.
            (Source::Git { .. }, Basis::Exact) => return (f.all.iter().filter(open).count() <= 1 && f.fixed.len() == 1).then(|| f.fixed[0].clone()),
            (Source::CratesIo | Source::Git { .. } | Source::Path | Source::Own, _) => {}
            _ => return None,
        }
        let db = db?;
        if f.kind == Kind::Notice {
            return self.lowest(db, &f.component.name, f.fixed.iter().collect());
        }
        if let Some((_, to)) = self.known.get(&f.all.as_ptr()) {
            return to.clone();
        }
        let ends = f.all.iter().filter(open).filter(|a| a.basis == f.basis).flat_map(|a| &a.fixed).collect();
        let to = self.lowest(db, &f.component.name, ends);
        self.known.insert(f.all.as_ptr(), (f.all.clone(), to.clone()));
        to
    }

    fn lowest(&mut self, db: &Database, name: &str, mut ends: Vec<&String>) -> Option<String> {
        let pre = |v: &str| v.split('+').next().is_some_and(|v| v.contains('-'));
        ends.sort_by(|a, b| pre(a).cmp(&pre(b)).then_with(|| version::compare(Scheme::Semver, a, b).unwrap_or(Ordering::Equal)));
        ends.dedup();
        ends.into_iter().find(|v| self.is_clean(db, name, v)).cloned()
    }

    fn is_clean(&mut self, db: &Database, name: &str, v: &str) -> bool {
        const ECO: &str = "crates.io";
        let says = |a: &Advisory| match_version(a, ECO, name, Scheme::Semver, v, false).is_some_and(|m| m.affected != Some(false) && !m.notice);
        *self.clean.entry((crate_name(name), v.to_string())).or_insert_with(|| !db.of_package(ECO, name).filter(|a| !a.withdrawn).any(says))
    }
}

/// The age of data in days, and whether they count as old.
pub fn age(now_unix: i64, fetched_unix: i64, newest_unix: Option<i64>, max_age_days: u32) -> (i64, bool) {
    let age = now_unix.saturating_sub(fetched_unix);
    let silent = newest_unix.is_some_and(|n| now_unix.saturating_sub(n) > MAX_SILENCE_SECS);
    (age.max(0) / 86_400, age > i64::from(max_age_days) * 86_400 || silent)
}

/// [`check_by`] without exceptions.
#[cfg(test)]
pub fn check(inventory: &Inventory, db: Result<&Database, &DbError>, policy: Policy, max_age_days: u32, now_unix: i64, history: &dyn History) -> Report {
    check_by(inventory, db, &Rules { policy, max_age_days, now_unix, allowed: &[], only_admins: false }, history)
}

/// Compares `inventory` with the data as they are at `now_unix`.
pub fn check_by(inventory: &Inventory, db: Result<&Database, &DbError>, rules: &Rules, history: &dyn History) -> Report {
    let Rules { policy, max_age_days, now_unix, .. } = *rules;
    let mut r = Report {
        schema: 1,
        policy,
        verdict: Verdict::NotChecked,
        refused: false,
        reasons: Vec::new(),
        database: DatabaseInfo { state: DbState::Missing, stale: false, fetched_at: None, age_days: None, max_age_days, newest_unix: None, ecosystems: BTreeMap::new(), unreadable: 0, unreadable_entries: Vec::new(), incomplete: Vec::new() },
        compared: 0,
        own: 0,
        not_compared: Vec::new(),
        findings: Vec::new(),
        failed: inventory.failed.clone(),
        // The guest's libc and compiler runtime (G3), and the toolchain.
        not_examined: vec!["guest_image_packages".to_string(), "toolchain".to_string()],
        unsure: Unsure { everything: true, ..Unsure::default() },
    };
    let db = match db {
        Ok(db) => {
            let age = now_unix.saturating_sub(db.fetched_unix);
            r.database.fetched_at = Some(db.fetched_at.clone());
            r.database.ecosystems = db.ecosystems.clone();
            r.database.unreadable = db.unreadable;
            r.database.unreadable_entries = db.unreadable_entries.clone();
            r.database.incomplete = db.incomplete.iter().cloned().collect();
            r.database.newest_unix = db.newest_unix;
            // Data from the future: a wrong clock or a forged date.
            if age < -MAX_SKEW_SECS {
                r.database.state = DbState::Damaged;
                None
            } else {
                r.database.state = DbState::Ok;
                let (days, stale) = self::age(now_unix, db.fetched_unix, db.newest_unix, max_age_days);
                (r.database.age_days, r.database.stale) = (Some(days), stale);
                Some(db)
            }
        }
        Err(DbError::Missing(_)) => None,
        Err(DbError::Damaged(_)) => {
            r.database.state = DbState::Damaged;
            None
        }
    };
    if policy == Policy::Off {
        return r;
    }
    let mut components = inventory.components.clone();
    components.sort();
    components.dedup();
    let today = crate::clock::Timestamp::from_second(now_unix).map(crate::clock::date_of).ok();
    let holds = |e: &Exception| today.is_some_and(|t| t <= e.until) && (e.by_admin || !rules.only_admins);
    if let Some(db) = db {
        r.unsure.everything = false;
        let mut matcher = Matcher::new(db, history);
        for c in components {
            let Answered { all, done, lacking } = matcher.answer(&c);
            if lacking {
                r.unsure.add(&c);
            }
            let c = Arc::new(c);
            let exceptions: Vec<(usize, &Exception)> = if all.is_empty() { Vec::new() } else { rules.allowed.iter().enumerate().filter(|(_, e)| e.is_for(&c) && holds(e)).collect() };
            for (at, a) in all.iter().enumerate() {
                let allowed = exceptions.iter().find(|(_, e)| a.kind != Kind::Malicious && e.names(a)).map(|(i, _)| *i);
                // What only tests use does not get into the program: a warning. A
                // malicious package refuses there too.
                let refuses = a.basis == Basis::Exact && allowed.is_none() && (a.kind == Kind::Malicious || (policy == Policy::Deny && a.kind == Kind::Vulnerability && !c.tests_only));
                r.findings.push(Finding { component: c.clone(), refuses, allowed, all: all.clone(), at });
            }
            match done {
                Ok(()) => r.compared += 1,
                Err(None) => r.own += 1,
                Err(Some(why)) => r.not_compared.push(NotCompared { component: (*c).clone(), why }),
            }
        }
    }
    let why = |f: &Finding| match f.kind {
        Kind::Malicious => Reason::Malicious,
        _ if f.fixed.is_empty() => Reason::VulnerableUnfixed,
        _ => Reason::VulnerableFixed,
    };
    r.reasons = r.findings.iter().filter(|f| f.refuses).map(why).collect::<BTreeSet<_>>().into_iter().collect();
    if policy == Policy::Deny {
        match r.database.state {
            DbState::Missing => r.reasons.push(Reason::DatabaseMissing),
            DbState::Damaged => r.reasons.push(Reason::DatabaseDamaged),
            DbState::Ok if r.database.stale => r.reasons.push(Reason::DatabaseStale),
            DbState::Ok => {}
        }
        // Data that lack a whole ecosystem or release are missing for a program
        // that needs them.
        let uncovered = |n: &NotCompared| matches!(n.why, Why::NoDataForEcosystem | Why::ReleaseNotInData) && matches!(n.component.source, Source::CratesIo | Source::Debian { .. });
        if r.not_compared.iter().any(uncovered) {
            r.reasons.push(Reason::DatabaseMissing);
        }
        // What only tests use refuses only when it may be malicious.
        let harmless = |c: &Component| c.tests_only && !db.is_some_and(|db| db.of_package("crates.io", &c.name).any(|a| !a.withdrawn && calls_malicious(a)));
        let registry = |n: &&NotCompared| matches!(n.component.source, Source::CratesIo | Source::Debian { .. }) && !harmless(&n.component);
        // It may be the entry that calls the package malicious; and a range
        // that cannot be read may be the one that this version is in.
        if r.not_compared.iter().any(|n| n.why == Why::UnreadableEntry) || r.not_compared.iter().filter(registry).any(|n| n.why == Why::UnreadableRange) {
            r.reasons.push(Reason::DatabaseDamaged);
        }
        let odd: Vec<String> = r.not_compared.iter().filter(registry).filter(|n| n.why == Why::UnreadableVersion).map(|n| format!("{} {}", n.component.name, n.component.version.as_deref().unwrap_or("?"))).collect();
        if !odd.is_empty() {
            let more = if odd.len() > 5 { format!(" and {} more", odd.len() - 5) } else { String::new() };
            r.failed.push(Failure { list: "cargo_lock".to_string(), why: super::database::clean(&format!("a version that cannot be read: {}{more}", odd[..odd.len().min(5)].join(", ")), 300) });
        }
        if !r.failed.is_empty() {
            r.reasons.push(Reason::ComponentListUnreadable);
        }
    }
    r.reasons.sort();
    r.reasons.dedup();
    r.refused = !r.reasons.is_empty();
    let unknown = !r.not_compared.is_empty() || !r.failed.is_empty() || !r.database.incomplete.is_empty();
    r.verdict = if r.refused {
        Verdict::Refused
    } else if db.is_none() {
        Verdict::NotChecked
    } else if r.findings.iter().any(|f| f.allowed.is_none()) {
        Verdict::Found
    } else if !r.findings.is_empty() {
        Verdict::Allowed
    } else if r.compared == 0 {
        Verdict::NothingIdentified
    } else if unknown {
        Verdict::NoneKnownPartial
    } else {
        Verdict::NoneKnown
    };
    r
}
