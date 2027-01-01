//! KOVAL Guard in the running server (docs/guard.md): the policy, the copy of
//! the advisories in memory, the verdict on a job, and the comparison of what
//! was built with every new copy. What is compared with what is decided in
//! [`crate::advisories`]; nothing here opens a connection to a source.
//!
//! - [`store`]: verdicts and part lists in the database;
//! - [`exceptions`]: what is accepted for a time, and by whom;
//! - [`alerts`]: known advisories in what was already built;
//! - [`problems`]: the findings about a program, each problem once;
//! - [`known`]: what the data once said about parts here and say no more;
//! - [`selfwatch`]: what this server itself runs.

use crate::said::{said, Said};
use crate::advisories::check::{self, Basis, DbState, Finding, Policy, Repairs, Report, Rules, Settings, Unsure, Verdict};
use crate::advisories::components::{Component, Inventory, Source};
use crate::advisories::database::{clean, read_bounded, Database, Folder, DbError, Limits, Severity, MANIFEST};
use crate::advisories::{check::Exception, update};
use crate::queue::Job;
use rusqlite::Connection;
use schema::guard::{GuardAllowed, GuardDatabase, GuardFinding, GuardPart, GuardReport, GuardUpdate, GUARD_SCHEMA};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

pub mod alerts;
pub mod exceptions;
pub mod known;
pub mod problems;
pub mod selfwatch;
pub mod store;

/// A list in a report; `refused` and the counts are of all of them.
const MAX_FINDINGS: usize = 200;
const MAX_PARTS: usize = 100;

type Loaded = Arc<Result<Database, DbError>>;

/// The folder a copy stands in, and the bytes of its manifest.
type Seen = (PathBuf, Vec<u8>);

pub struct Guard {
    pub settings: Settings,
    loaded: RwLock<Loaded>,
    seen: Mutex<Option<Seen>>,
    /// The data all stored builds were last compared with, and when. Not when a
    /// single program was: that would tell everybody when somebody builds.
    compared: Mutex<Option<(String, String)>>,
    /// What each program was last compared by.
    marks: Mutex<HashMap<(i64, schema::guard::GuardProgram), alerts::Mark>>,
    /// What the server itself runs.
    pub server: selfwatch::Watched,
}

/// A verdict, and what is kept of the findings that its list leaves out.
pub(crate) struct Whole {
    pub report: GuardReport,
    pub problems: problems::Problems,
    /// The parts that [`known`] keeps, each with what is known about it.
    pub remember: Vec<problems::Known>,
    /// Where "no finding" says nothing.
    pub unsure: Unsure,
}

static SHARED: OnceLock<Arc<Guard>> = OnceLock::new();

/// Sets the one Guard of this process.
pub fn share(guard: Guard) -> Arc<Guard> {
    SHARED.get_or_init(|| Arc::new(guard)).clone()
}

/// The Guard of the server that owns this database.
pub fn of(conn: &Arc<Mutex<Connection>>) -> Arc<Guard> {
    #[cfg(test)]
    if let Some(g) = test_guards::of(conn) {
        return g;
    }
    let _ = conn;
    // A server that set none (tests of other things): no data, only a warning.
    static NONE: OnceLock<Arc<Guard>> = OnceLock::new();
    SHARED.get().unwrap_or_else(|| NONE.get_or_init(|| Arc::new(Guard::open(Settings::without_data())))).clone()
}

/// Tests run side by side in one process, each with its own database.
#[cfg(test)]
pub mod test_guards {
    use super::*;
    type Owned = (std::sync::Weak<Mutex<Connection>>, Arc<Guard>);
    static ALL: Mutex<Vec<Owned>> = Mutex::new(Vec::new());

    pub fn set(conn: &Arc<Mutex<Connection>>, settings: Settings) -> Arc<Guard> {
        let guard = Arc::new(Guard::open(settings));
        let mut all = ALL.lock().unwrap();
        all.retain(|(c, _)| c.strong_count() > 0 && c.as_ptr() != Arc::as_ptr(conn));
        all.push((Arc::downgrade(conn), guard.clone()));
        guard
    }

    pub fn of(conn: &Arc<Mutex<Connection>>) -> Option<Arc<Guard>> {
        ALL.lock().unwrap().iter().find(|(c, _)| c.as_ptr() == Arc::as_ptr(conn)).map(|(_, g)| g.clone())
    }
}

impl Guard {
    /// Reads the copy once, so that the first job is judged by it.
    pub fn open(settings: Settings) -> Guard {
        let missing = DbError::Missing("not read yet".to_string());
        let guard = Guard { settings, loaded: RwLock::new(Arc::new(Err(missing))), seen: Mutex::default(), compared: Mutex::default(), marks: Mutex::default(), server: Default::default() };
        guard.refresh();
        guard
    }

    pub fn database(&self) -> Loaded {
        self.loaded.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Takes a copy that is not the one in memory. Cheap when nothing changed:
    /// one link and one small file are read.
    pub fn refresh(&self) {
        let dir = &self.settings.dir;
        let now = Folder::open(dir).ok().and_then(|f| Some((f.name.clone(), read_bounded(&f.at().join(MANIFEST), 64 << 10).ok()??)));
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if now.is_some() && *seen == now {
            return;
        }
        let before = self.database();
        let new = Database::refreshed(before.as_ref().as_ref().ok(), dir, &Limits::compared());
        match (&*before, &new) {
            (Ok(old), Ok(db)) if old.revision == db.revision => {}
            (_, Ok(db)) => tracing::info!("Guard: advisories of {} loaded: {:?}", db.fetched_at, db.ecosystems),
            // The words go to the server's own log: they name folders.
            (Err(old), Err(e)) if old == e => {}
            (_, Err(e)) => tracing::warn!(pl = format!("Guard: brak użytecznej kopii ostrzeżeń: {}", e.text()), "Guard: no usable copy of the advisories: {}", e.text()),
        }
        *self.loaded.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(new);
        *seen = now;
    }

    /// The verdict on a list of parts.
    pub(crate) fn check(&self, inventory: &Inventory, policy: Policy, allowed: &[Exception], now_unix: i64) -> GuardReport {
        let data = self.database();
        said(&judged(&self.settings, data.as_ref().as_ref(), inventory, policy, allowed, now_unix), allowed, data.as_ref().as_ref().ok())
    }

    /// [`Guard::check`] with every problem, and what could not be decided.
    pub(crate) fn check_whole(&self, inventory: &Inventory, policy: Policy, allowed: &[Exception], now_unix: i64) -> Whole {
        let data = self.database();
        let db = data.as_ref().as_ref();
        let report = judged(&self.settings, db, inventory, policy, allowed, now_unix);
        let (problems, remember) = problems::of(&report, allowed, db.ok());
        Whole { report: said(&report, allowed, db.ok()), problems, remember, unsure: report.unsure }
    }

    /// The bare comparison of these parts, with no policy that refuses.
    pub(crate) fn compared(&self, components: Vec<Component>) -> Report {
        judged(&self.settings, self.database().as_ref().as_ref(), &Inventory { components, failed: Vec::new() }, Policy::Warn, &[], crate::clock::unix_now())
    }

    /// The state of the data, as `koval guard status` shows it.
    pub fn data(&self) -> GuardDatabase {
        // `off` still reads the state of the copy.
        self.check(&Inventory::default(), Policy::Off, &[], crate::clock::unix_now()).database
    }

    pub fn last_update(&self) -> Option<GuardUpdate> {
        let o = update::last_outcome(&self.settings.dir)?;
        let problems = o.problems.into_iter().map(|(source, p)| told(&source, p)).collect();
        Some(GuardUpdate { tried_at: o.tried_at, ok: o.ok, problems, waiting: o.waiting, less: o.less })
    }

    pub fn compared_at(&self) -> Option<String> {
        self.compared.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|c| c.1.clone())
    }
}

/// A list of parts against these data.
fn judged(settings: &Settings, data: Result<&Database, &DbError>, inventory: &Inventory, policy: Policy, allowed: &[Exception], now_unix: i64) -> Report {
    let rules = Rules { policy, max_age_days: settings.max_age_days, now_unix, allowed, only_admins: settings.floor == Policy::Deny };
    check::check_by(inventory, data, &rules, &check::NoHistory)
}

/// `[guard]` of `koval.toml` or of a recipe. A file can only make the policy
/// stricter, and it cannot accept anything: the project is the one that is
/// judged, and a recipe may be a stranger's.
pub fn file_policy(raw: &str) -> Result<Option<Policy>, Said> {
    let doc: toml::Table = toml::from_str(raw).map_err(|e| said!("Failed to parse koval.toml: {why}", why = e.message()))?;
    let Some(guard) = doc.get("guard") else { return Ok(None) };
    let table = guard.as_table().ok_or("koval.toml: [guard] must be a table")?;
    if let Some(key) = table.keys().find(|k| *k != "policy") {
        let key = clean(key, 40);
        let hint = if key == "allow" { "; an exception is given by the person who builds, never by a file: koval guard allow" } else { "" };
        return Err(said!("koval.toml: [guard] has no key {key}, only policy{hint}", key = format!("{:?}", key), hint));
    }
    let Some(value) = table.get("policy") else { return Ok(None) };
    let word = value.as_str().ok_or("koval.toml: [guard] policy must be \"off\", \"warn\" or \"deny\"")?;
    Policy::parse(word).map(Some).map_err(|e| said!("koval.toml: {e}", e))
}

/// What a job is judged by, besides the job itself.
pub struct Parts<'a> {
    /// The checkout.
    pub root: &'a Path,
    pub backend: &'a dyn crate::backend::BuildBackend,
    pub submodules: &'a [crate::submodules::SubmoduleInfo],
    /// `[[fetch]]`: what else the server fetched for the build.
    pub fetched: &'a [schema::plan::FetchedSource],
    pub commit: &'a str,
}

fn inventory(job: &Job, parts: &Parts) -> Inventory {
    let mut inv = Inventory::default();
    if parts.backend.language().fetch == "cargo" {
        inv.add_cargo_lock(crate::worker::read_project_file(&parts.root.join("Cargo.lock")).map_err(String::from), parts.root);
    } else {
        inv.add_copied_sources();
    }
    inv.add_submodules(parts.submodules);
    for (name, address, algorithm, digest) in crate::fetched::materials(parts.fetched) {
        // An archive has no name that an advisory knows: listed, not compared.
        let source = match algorithm.as_str() {
            "gitCommit" => Source::Submodule { repository: crate::advisories::components::repository(&address), commit: clean(&digest, 64) },
            _ => Source::CopiedSource,
        };
        inv.components.push(Component { tests_only: false, name: clean(&format!("[[fetch]] {name}"), 256), version: None, source });
    }
    inv.add_project(&job.project, parts.commit);
    inv
}

fn judge(guard: &Guard, job: &Job, parts: &Parts, allowed: &[Exception]) -> Result<(Whole, Vec<Component>), Said> {
    let raw = crate::worker::read_project_file(&parts.root.join("koval.toml"))?.unwrap_or_default();
    let asked = job.options.guard.as_ref().and_then(|g| g.policy.as_deref()).map(Policy::parse).transpose()?;
    let recipe = file_policy(job.options.recipe.as_deref().unwrap_or_default()).map_err(crate::recipe::of_recipe)?;
    let policy = [asked, recipe, file_policy(&raw)?].into_iter().flatten().fold(guard.settings.floor, Policy::max);
    let inv = inventory(job, parts);
    Ok((guard.check_whole(&inv, policy, allowed, crate::clock::unix_now()), inv.components))
}

/// The verdict on a job of the worker, stored with the list of its parts. It
/// is made for every job, also for one that the cache answers: yesterday's
/// verdict is not today's. `Err`: the job ends with this message.
pub fn judge_job(conn: &Arc<Mutex<Connection>>, job: &Job, parts: &Parts) -> Result<serde_json::Value, Said> {
    let guard = of(conn);
    let program = store::program_of(job);
    let internal = |e: rusqlite::Error| said!("internal error: the Guard verdict cannot be stored: {e}", e);
    let allowed = {
        let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
        exceptions::for_program(&conn, job.token_id, &program).map_err(internal)?
    };
    let (Whole { report, remember, .. }, components) = judge(&guard, job, parts, &allowed)?;
    // Written out before the database is held.
    let ready = store::Ready::new(&report, &components).map_err(internal)?;
    drop(components);
    {
        let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
        store::put(&conn, &job.id, &program, &ready, &remember).map_err(internal)?;
    }
    match refusal(&report) {
        Some(why) => Err(why),
        None => Ok(serde_json::json!(report)),
    }
}

/// The same for `POST /plan`: nothing is stored, and a refusal is an answer.
pub fn judge_plan(conn: &Arc<Mutex<Connection>>, job: &Job, parts: &Parts) -> Result<GuardReport, Said> {
    let guard = of(conn);
    let mut allowed = {
        let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
        exceptions::for_program(&conn, job.token_id, &store::program_of(job)).map_err(|e| said!("internal error: {e}", e))?
    };
    for a in job.options.guard.iter().flat_map(|g| &g.allow) {
        allowed.push(exceptions::checked(a, false)?);
    }
    judge(&guard, job, parts, &allowed).map(|(whole, _)| whole.report)
}

/// What refuses about one part.
#[derive(Default)]
struct Refused<'a> {
    findings: Vec<&'a GuardFinding>,
}

impl Refused<'_> {
    /// What a person can do. A version is named only when it ends all of it.
    fn way_out(&self) -> Said {
        if self.findings.iter().any(|f| f.kind == "malicious") {
            return said!("listed as MALICIOUS: remove it; it cannot be allowed, and a machine that ran it should be examined");
        }
        if let Some(to) = self.findings[0].update_to.as_deref().filter(|to| self.findings.iter().all(|f| f.update_to.as_deref() == Some(to))) {
            return said!("update it to {to} or newer", to);
        }
        let ends: Vec<Said> = self.findings.iter().filter_map(|f| Some(said!("{file} in {fixed}", file = f.id, fixed = f.fixed.first()?))).take(3).collect();
        match ends.is_empty() {
            true => said!("no fixed version yet"),
            false => said!("no version is known that repairs all of it; repaired alone: {ends}", ends = Said::join(&ends, ", ")),
        }
    }
}

/// The `error_msg` of a job that Guard refuses.
fn refusal(r: &GuardReport) -> Option<Said> {
    let code = r.code.as_deref().filter(|_| r.refused)?;
    if code == check::CODE_UNCHECKED {
        let why: Vec<Said> = r
            .reasons
            .iter()
            .map(|reason| match reason.as_str() {
                "database_missing" => said!("there are no advisories for it on this server"),
                "database_damaged" => said!("the advisories on this server cannot be (completely) read"),
                "database_stale" => said!("the advisories are of {fetched_at} (at most {max_age_days} days old, from a source that still changes)", fetched_at = r.database.fetched_at.as_deref().unwrap_or("?"), max_age_days = r.database.max_age_days),
                "component_list_unreadable" => r.problems.join("; ").into(),
                other => other.into(),
            })
            .collect();
        return Some(said!("{code}: KOVAL Guard could not check the program and the policy is {policy}: {why}", code, policy = r.policy, why = Said::join(&why, "; ")));
    }
    let refusing: Vec<&GuardFinding> = r.findings.iter().filter(|f| f.refuses).collect();
    let mut parts: BTreeMap<(&str, &str), Refused> = BTreeMap::new();
    for f in &refusing {
        let p = parts.entry((&f.component, f.version.as_deref().unwrap_or(""))).or_default();
        p.findings.push(f);
    }
    let one = |(&(name, version), p): (&(&str, &str), &Refused)| {
        let ids: Vec<&str> = p.findings.iter().map(|f| f.id.as_str()).collect();
        let what = p.way_out();
        let more = if ids.len() > 5 { said!(" and {count} more", count = ids.len() - 5) } else { Said::default() };
        said!("{name} {version} ({ids}{more}): {what}", name, version, ids = ids[..ids.len().min(5)].join(", "), more, what)
    };
    let more = if parts.len() > 5 { said!("; and {count} more", count = parts.len() - 5) } else { Said::default() };
    let list: Vec<Said> = parts.iter().take(5).map(one).collect();
    Some(said!("{code}: refused by KOVAL Guard (policy {policy}): {list}{more}", code, policy = r.policy, list = Said::join(&list, "; "), more))
}

/// A problem of the updater for everybody who may read builds. What is about the
/// source is passed on; the rest may name folders of the server, and only its
/// kind is told.
fn told(source: &str, p: update::OutcomeProblem) -> String {
    if matches!(p.code.as_str(), "network" | "source" | "shrunk" | "rewritten" | "busy") {
        return format!("{}: {}", p.code, p.text);
    }
    let source = if source.is_empty() { String::new() } else { format!("{source}: ") };
    format!("{}: {source}a problem on the server itself; its administrator reads more with: journalctl -u koval-advisories", p.code)
}

/// The word of a closed type, as `serde` writes it.
fn word(v: impl serde::Serialize) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn severity(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "critical",
        Severity::High => "high",
        Severity::Unrated => "unrated",
        Severity::Medium => "medium",
        Severity::Low => "low",
    }
}

/// Where the advisory can be read. Made from its id, never from its text.
fn url(id: &str) -> String {
    match id.starts_with("RUSTSEC-") {
        true => format!("https://rustsec.org/advisories/{id}.html"),
        false => format!("https://osv.dev/vulnerability/{id}"),
    }
}

/// One finding in the form that leaves the server.
fn shown(f: &Finding, allowed: &[Exception], update_to: Option<String>) -> GuardFinding {
    GuardFinding {
        component: f.component.name.clone(),
        version: f.component.version.clone(),
        id: f.id.clone(),
        aliases: f.aliases.iter().take(10).cloned().collect(),
        kind: word(f.kind),
        severity: severity(f.severity).to_string(),
        summary: f.summary.clone(),
        fixed: f.fixed.iter().take(10).cloned().collect(),
        update_to,
        possible: f.basis == Basis::SameNameAndVersion,
        refuses: f.refuses,
        tests_only: f.component.tests_only,
        allowed: f.allowed.and_then(|i| allowed.get(i)).map(|e| GuardAllowed { until: e.until.to_string(), reason: e.reason.clone(), by_admin: e.by_admin }),
        url: url(&f.id),
    }
}

/// The report in the form that leaves the server.
fn said(r: &Report, allowed: &[Exception], db: Option<&Database>) -> GuardReport {
    let mut findings: Vec<&Finding> = r.findings.iter().collect();
    // What refuses, then what is open, then the worst; at last by name.
    let order = |a: &&Finding, b: &&Finding| {
        let rank = |f: &Finding| (!f.refuses, f.allowed.is_some(), f.kind, f.component.tests_only, f.severity);
        rank(a).cmp(&rank(b)).then_with(|| (&a.component, &a.id).cmp(&(&b.component, &b.id)))
    };
    if findings.len() > MAX_FINDINGS {
        findings.select_nth_unstable_by(MAX_FINDINGS, order);
        findings.truncate(MAX_FINDINGS);
    }
    findings.sort_by(order);
    let mut repairs = Repairs::default();
    GuardReport {
        schema: GUARD_SCHEMA,
        policy: word(r.policy),
        verdict: word(r.verdict),
        refused: r.refused,
        code: r.code().map(str::to_string),
        reasons: r.reasons.iter().map(word).collect(),
        database: GuardDatabase {
            state: word(r.database.state),
            stale: r.database.stale,
            fetched_at: r.database.fetched_at.clone(),
            age_days: r.database.age_days,
            max_age_days: r.database.max_age_days,
            newest_at: r.database.newest_unix.and_then(|n| crate::clock::Timestamp::from_second(n).ok()).map(crate::clock::stored),
            entries: r.database.ecosystems.clone(),
            held: db.map(|d| d.held.clone()).unwrap_or_default(),
            unreadable: r.database.unreadable,
            unreadable_entries: r.database.unreadable_entries.clone(),
            incomplete: r.database.incomplete.clone(),
        },
        compared: r.compared,
        not_compared_count: r.not_compared.len(),
        not_compared: r.not_compared.iter().take(MAX_PARTS).map(|n| GuardPart { component: n.component.name.clone(), version: n.component.version.clone(), why: word(n.why) }).collect(),
        findings_count: r.findings.len(),
        findings: findings.into_iter().map(|f| shown(f, allowed, repairs.of(f, db))).collect(),
        problems: r.failed.iter().map(|f| f.why.clone()).collect(),
        not_examined: r.not_examined.clone(),
    }
}

/// `koval-server advisories-check <Cargo.lock> <directory>`: a lock file
/// against a copy, without a server. For KOVAL's own CI. Prints the report as
/// JSON; 0: nothing refuses, 5: `deny` would refuse, 2: it could not be done.
#[expect(clippy::print_stdout, clippy::print_stderr, reason = "the answer of a command")]
pub fn check_lock_command(args: &[String]) -> i32 {
    let [lock, dir] = args else {
        eprintln!("usage: koval-server {CHECK_LOCK} <Cargo.lock> <directory of the advisories>\nużycie: koval-server {CHECK_LOCK} <Cargo.lock> <katalog ostrzeżeń>");
        return 2;
    };
    let settings = Settings { floor: Policy::Deny, dir: PathBuf::from(dir), ..Settings::without_data() };
    let mut inv = Inventory::default();
    let root = Path::new(lock).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    inv.add_cargo_lock(std::fs::read_to_string(lock).map(Some).map_err(|e| e.to_string()), root);
    let report = Guard::open(settings).check(&inv, Policy::Deny, &[], crate::clock::unix_now());
    println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    if report.database.state != word(DbState::Ok) || !report.problems.is_empty() || report.verdict == word(Verdict::NothingIdentified) {
        return 2;
    }
    if report.refused {
        5
    } else {
        0
    }
}

pub const CHECK_LOCK: &str = "advisories-check";

#[cfg(test)]
mod tests;
