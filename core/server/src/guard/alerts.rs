//! Known advisories in what was already built. After every new copy of the
//! data, every finished build and every changed exception, the lists of all
//! finished builds are compared again.
//!
//! An alert is about one advisory in one program of one person. It is open
//! while the newest build for any machine and target has the part, and closes
//! by a build without it, by an exception, or when the advisory is taken back.

use super::problems::{alarming, names, Problems};
use super::{exceptions, known, store, Guard, Whole};
use crate::advisories::check::{crate_name, Policy};
use crate::advisories::components::{Component, Inventory};
use crate::clock;
use rusqlite::{params, Connection};
use schema::guard::{GuardAlert, GuardAlertEvent, GuardBuild, GuardFinding, GuardProgram, GuardReport, GuardTakenBackEvent};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub const EVENT: &str = "guard.alert";
/// Alerts in one webhook, and builds in one alert.
const MAX_SENT: usize = 50;
const MAX_BUILDS: usize = 50;
/// So many builds get today's verdict while the database is held.
const BATCH: usize = 50;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guard_alerts (
            owner INTEGER NOT NULL,
            id TEXT NOT NULL,
            project TEXT NOT NULL,
            package TEXT,
            binary TEXT,
            component TEXT NOT NULL,
            finding TEXT NOT NULL,
            builds TEXT NOT NULL,
            opened_at TEXT NOT NULL,
            closed_at TEXT,
            closed_why TEXT,
            PRIMARY KEY (owner, id),
            FOREIGN KEY(owner) REFERENCES tokens(id)
         );",
    )
}

/// One finished build with a list of its parts.
struct Built {
    list: String,
    build: GuardBuild,
}

/// (person, program)
type Whose = (i64, GuardProgram);

/// The finished builds of one program of one person, the oldest first: in the
/// order in which they were judged, whatever the clock said.
fn finished(conn: &Mutex<Connection>, (owner, program): &Whose) -> Result<Vec<Built>, rusqlite::Error> {
    type Row = (String, GuardBuild, Option<String>);
    let rows: Vec<Row> = locked(conn)
        .prepare_cached(
            "SELECT g.list, j.id, j.git_ref, j.resolved_commit, j.request_json, j.hardware_json, j.finished_at
             FROM guard_jobs g JOIN jobs j ON j.id = g.job_id
             WHERE j.status = 'done' AND j.token_id = ?1 AND g.project = ?2 AND g.package IS ?3 AND g.binary IS ?4 AND json_extract(g.report, '$.policy') <> 'off' ORDER BY g.seq, j.finished_at, j.id",
        )?
        .query_map(params![owner, program.project, program.package, program.binary], |r| {
            let build = GuardBuild { job: r.get(1)?, git_ref: r.get(2)?, commit: r.get(3)?, target: None, machine: r.get(5)?, finished_at: r.get(6)? };
            Ok((r.get(0)?, build, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?;
    // The database is free again: this reads a profile for every build.
    let mut machines: HashMap<String, String> = HashMap::new();
    let machine = |hardware: String| {
        // Without what differs each time the same machine is measured.
        let profile = serde_json::from_str::<schema::HardwareProfile>(&hardware).ok();
        let same = profile.and_then(|p| serde_json::to_string(&crate::cache::normalize_hardware(&p)).ok()).unwrap_or(hardware);
        format!("{:x}", Sha256::digest(same.as_bytes()))[..12].to_string()
    };
    let built = rows.into_iter().map(|(list, mut build, request)| {
        build.target = request.and_then(|j| serde_json::from_str::<crate::db::StoredRequest>(&j).ok()).and_then(|q| q.target);
        let hardware = std::mem::take(&mut build.machine);
        build.machine = machines.entry(hardware.clone()).or_insert_with(|| machine(hardware)).clone();
        Built { list, build }
    });
    Ok(built.collect())
}

/// The newest build for each machine and target.
fn newest_of(all: &[Built]) -> BTreeMap<(&str, Option<&str>), &Built> {
    all.iter().map(|b| ((b.build.machine.as_str(), b.build.target.as_deref()), b)).collect()
}

fn alert_id(p: &GuardProgram, f: &GuardFinding) -> String {
    let text = serde_json::json!([p.project, p.package, p.binary, f.component, f.id]).to_string();
    format!("GA-{}", &format!("{:x}", Sha256::digest(text.as_bytes()))[..8])
}

struct Row {
    alert: GuardAlert,
    open: bool,
}

/// The open ones first, then the worst, then the newest; at most `limit`.
fn rows(conn: &Connection, owner: Option<i64>, of: Option<&GuardProgram>, open_only: bool, limit: Option<usize>) -> Result<Vec<Row>, rusqlite::Error> {
    conn.prepare(
        "SELECT owner, guard_alerts.id, project, package, binary, finding, builds, opened_at, closed_at, closed_why, tokens.name FROM guard_alerts LEFT JOIN tokens ON tokens.id = owner
         WHERE (?1 IS NULL OR owner = ?1) AND (?2 = 0 OR closed_at IS NULL) AND (?3 IS NULL OR (project = ?3 AND package IS ?4 AND binary IS ?5))
         ORDER BY closed_at IS NOT NULL, finding ->> '$.kind' IS NOT 'malicious',
            CASE finding ->> '$.severity' WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'unrated' THEN 2 WHEN 'medium' THEN 3 WHEN 'low' THEN 4 ELSE 2 END,
            opened_at DESC, guard_alerts.id LIMIT IFNULL(?6, -1)",
    )?
    .query_map(params![owner, open_only, of.map(|p| &p.project), of.and_then(|p| p.package.as_ref()), of.and_then(|p| p.binary.as_ref()), limit], |r| {
        let closed_at: Option<String> = r.get(8)?;
        let open = closed_at.is_none();
        let json = |i: usize| r.get::<_, String>(i);
        let alert = GuardAlert {
            id: r.get(1)?,
            state: if open { "open" } else { "closed" }.to_string(),
            program: GuardProgram { project: r.get(2)?, package: r.get(3)?, binary: r.get(4)? },
            finding: serde_json::from_str(&json(5)?).unwrap_or_default(),
            builds: serde_json::from_str(&json(6)?).unwrap_or_default(),
            opened_at: r.get(7)?,
            closed_at,
            closed_why: r.get(9)?,
            owner: match owner {
                None => Some(format!("{} {}", r.get::<_, i64>(0)?, crate::advisories::database::clean(&r.get::<_, Option<String>>(10)?.unwrap_or_default(), 100))),
                Some(_) => None,
            },
        };
        Ok(Row { alert, open })
    })?
    .collect()
}

/// For `GET /guard/alerts`: the open ones first, and of them the worst.
pub fn list(conn: &Connection, owner: Option<i64>, open_only: bool, limit: usize) -> Result<Vec<GuardAlert>, rusqlite::Error> {
    Ok(rows(conn, owner, None, open_only, Some(limit))?.into_iter().map(|r| r.alert).collect())
}

pub fn open_count(conn: &Connection, owner: i64) -> Result<usize, rusqlite::Error> {
    conn.query_row("SELECT COUNT(*) FROM guard_alerts WHERE owner = ?1 AND closed_at IS NULL", [owner], |r| r.get(0))
}

fn locked(conn: &Mutex<Connection>) -> std::sync::MutexGuard<'_, Connection> {
    conn.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the comparison of one program depends on.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Mark {
    /// The data, and the exceptions that hold for it today.
    judged_by: String,
    /// The number of its finished builds, and the sum of their own numbers: one
    /// that goes and another that comes do not make up for each other.
    builds: String,
}

/// The marks of all programs. Asked every few seconds: it reads no reports.
fn marks(conn: &Connection, revision: &str) -> Result<BTreeMap<Whose, Mark>, rusqlite::Error> {
    let allowed = exceptions::in_force(conn)?;
    conn.prepare_cached(
        "SELECT j.token_id, g.project, g.package, g.binary, COUNT(*), SUM(g.seq), MAX(g.seq) FROM guard_jobs g JOIN jobs j ON j.id = g.job_id
         WHERE j.status = 'done' GROUP BY j.token_id, g.project, g.package, g.binary",
    )?
    .query_map([], |r| {
        let whose: Whose = (r.get(0)?, GuardProgram { project: r.get(1)?, package: r.get(2)?, binary: r.get(3)? });
        let ids: Vec<i64> = allowed.get(&whose.1).into_iter().flatten().filter(|e| e.by_admin || e.owner == whose.0).map(|e| e.id).collect();
        Ok((whose, Mark { judged_by: format!("{revision}|{ids:?}"), builds: format!("{}|{}|{}", r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?) }))
    })?
    .collect()
}

/// Compares what changed: every program after new data, else only the ones with
/// a new build or another exception, so that nobody makes the server look at the
/// builds of all others. Returns what to send.
pub fn tick(guard: &Guard, conn: &Arc<Mutex<Connection>>) -> Result<Vec<Message>, rusqlite::Error> {
    guard.refresh();
    let loaded = guard.database();
    // Without data nothing is known, and no alert is over.
    let Ok(db) = loaded.as_ref() else { return Ok(Vec::new()) };
    // Neither when the clock stands before the day of the data.
    let now = guard.data();
    if now.state != "ok" {
        return Ok(Vec::new());
    }
    if !now.stale {
        exceptions::mark_over(&locked(conn))?;
    }
    let mut seen = guard.marks.lock().unwrap_or_else(|e| e.into_inner());
    let mut messages = Vec::new();
    let known_by = guard.compared.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|c| c.0.clone());
    let new_data = known_by.as_deref() != Some(&db.revision);
    if new_data {
        let Some(back) = known::compare(guard, conn)? else { return Ok(messages) };
        if !back.is_empty() {
            let hooks = administrators_hooks(&locked(conn))?;
            let event = GuardTakenBackEvent { schema: 1, event: known::EVENT.into(), sent_at: clock::now_stored(), count: back.len(), findings: back.into_iter().take(MAX_SENT).collect() };
            messages.extend((!hooks.is_empty()).then(|| Message { hooks, body: serde_json::json!(event) }));
        }
    }
    let now = marks(&locked(conn), &db.revision)?;
    seen.retain(|whose, _| now.contains_key(whose));
    let mut opened: BTreeMap<i64, Vec<GuardAlert>> = BTreeMap::new();
    for (whose, mark) in now {
        let before = seen.get(&whose);
        if before == Some(&mark) {
            continue;
        }
        let all_builds = before.is_none_or(|b| b.judged_by != mark.judged_by);
        // One that fails is tried again; the others are not held up, and what they
        // opened is sent.
        match compare(guard, conn, &whose, all_builds) {
            Ok(Some(alerts)) => {
                if !alerts.is_empty() {
                    opened.entry(whose.0).or_default().extend(alerts);
                }
                seen.insert(whose, mark);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("Guard: the builds of a program could not be compared: {e}"),
        }
    }
    if new_data {
        *guard.compared.lock().unwrap_or_else(|e| e.into_inner()) = Some((db.revision.clone(), clock::now_stored()));
    }
    for (owner, mut alerts) in opened {
        let hooks = crate::db::get_webhooks_delivery_info(&locked(conn), owner)?;
        let count = alerts.len();
        alerts.truncate(MAX_SENT);
        if !hooks.is_empty() {
            messages.push(Message { hooks, body: serde_json::json!(GuardAlertEvent { schema: 1, event: EVENT.into(), sent_at: clock::now_stored(), count, alerts }) });
        }
    }
    Ok(messages)
}

/// The webhooks of the administrators: people whose newest sign-in made them
/// one, and break-glass tokens in force.
pub(super) fn administrators_hooks(conn: &Connection) -> Result<Vec<(String, String)>, rusqlite::Error> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM tokens LEFT JOIN act_people ON person = id WHERE (kind = 'person' AND admin = 1) OR kind = 'break_glass' ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut hooks = Vec::new();
    for id in ids {
        if crate::db::principal_is_active(conn, id, clock::now())? {
            hooks.extend(crate::db::get_webhooks_delivery_info(conn, id)?);
        }
    }
    Ok(hooks)
}

pub struct Message {
    pub hooks: Vec<(String, String)>,
    pub body: serde_json::Value,
}

impl Message {
    pub(super) fn send(self, runtime: &tokio::runtime::Handle) {
        drop(runtime.spawn(crate::webhook::deliver_event(self.body.to_string().into_bytes(), self.hooks)));
    }
}

/// Compares the builds of one program and returns the alerts that opened;
/// `None` when there were no usable data, so that nothing was looked at. The
/// database is held for short times only: builds and answers go on meanwhile.
/// `all_builds`: each gets today's verdict, not only the newest ones.
fn compare(guard: &Guard, conn: &Mutex<Connection>, whose: &Whose, all_builds: bool) -> Result<Option<Vec<GuardAlert>>, rusqlite::Error> {
    let (owner, program) = whose;
    let all = finished(conn, whose)?;
    let newest = newest_of(&all);
    let looked_at: Vec<&Built> = if all_builds { all.iter().collect() } else { newest.values().copied().collect() };
    let allowed = exceptions::for_program(&locked(conn), *owner, program)?;
    // The same parts are compared once.
    let mut reports: HashMap<&str, (Whole, Vec<Component>)> = HashMap::new();
    let mut unreadable: HashSet<&str> = HashSet::new();
    for b in &looked_at {
        if reports.contains_key(b.list.as_str()) || unreadable.contains(b.list.as_str()) {
            continue;
        }
        // An error of the database ends this look, and it is tried again; a list
        // that is not one stays so.
        let text = store::list_text(&locked(conn), &b.list)?;
        let Some(components) = text.and_then(|t| serde_json::from_str::<Vec<Component>>(&t).ok()) else {
            unreadable.insert(&b.list);
            continue;
        };
        let inventory = Inventory { components, failed: Vec::new() };
        let whole = guard.check_whole(&inventory, Policy::Warn, &allowed, clock::unix_now());
        if whole.unsure.everything {
            return Ok(None);
        }
        for some in whole.remember.chunks(BATCH) {
            let conn = locked(conn);
            let tx = conn.unchecked_transaction()?;
            known::keep(&tx, some, None)?;
            tx.commit()?;
        }
        reports.insert(&b.list, (Whole { remember: Vec::new(), ..whole }, inventory.components));
    }
    for some in looked_at.chunks(BATCH) {
        let conn = locked(conn);
        let tx = conn.unchecked_transaction()?;
        for b in some {
            if let Some((whole, _)) = reports.get(b.list.as_str()) {
                note_today(&tx, &b.build.job, whole)?;
            }
        }
        tx.commit()?;
    }
    // The problems of the newest builds, each with the builds that have it.
    let mut problems = Problems::default();
    let mut builds: Vec<Vec<GuardBuild>> = Vec::new();
    // An alert is over only when somebody looked: not when a list or the
    // data about its part could not be read.
    let unread = newest.values().any(|b| !reports.contains_key(b.list.as_str()));
    let looked: Vec<(&Built, &Whole, &Vec<Component>)> = newest.values().filter_map(|b| reports.get(b.list.as_str()).map(|(w, c)| (*b, w, c))).collect();
    for (b, whole, _) in &looked {
        for f in whole.problems.iter().filter(|f| alarming(f)) {
            let at = problems.put(f.clone());
            builds.resize(builds.len().max(at + 1), Vec::new());
            if builds[at].last().is_none_or(|l| l.job != b.build.job) {
                builds[at].push(b.build.clone());
            }
        }
    }
    let conn = locked(conn);
    let tx = conn.unchecked_transaction()?;
    let known = rows(&tx, Some(*owner), Some(program), false, None)?;
    // The first of each name, so an open one before one that is over.
    let mut by_name: HashMap<(String, &str), usize> = HashMap::new();
    for (i, r) in known.iter().enumerate() {
        let part = crate_name(&r.alert.finding.component);
        for n in names(&r.alert.finding) {
            by_name.entry((part.clone(), n)).or_insert(i);
        }
    }
    let mut opened = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (finding, mut list) in problems.iter().cloned().zip(builds) {
        list.sort_by(|a, b| b.finished_at.cmp(&a.finished_at));
        list.truncate(MAX_BUILDS);
        // The same advisory may have got another main name since.
        let part = crate_name(&finding.component);
        let old = names(&finding).filter_map(|n| by_name.get(&(part.clone(), n.as_str()))).min().map(|i| &known[*i]);
        let id = old.map_or_else(|| alert_id(program, &finding), |r| r.alert.id.clone());
        if !seen.insert(id.clone()) {
            continue;
        }
        let text = (serde_json::json!(finding).to_string(), serde_json::json!(list).to_string());
        if finding.allowed.is_some() {
            if old.is_some_and(|r| r.open) {
                close(&tx, *owner, &id, "allowed")?;
            }
            continue;
        }
        if old.is_some_and(|r| r.open) {
            tx.execute("UPDATE guard_alerts SET finding = ?3, builds = ?4 WHERE owner = ?1 AND id = ?2 AND (finding <> ?3 OR builds <> ?4)", params![owner, id, text.0, text.1])?;
            continue;
        }
        let now = clock::now_stored();
        tx.execute(
            "INSERT OR REPLACE INTO guard_alerts (owner, id, project, package, binary, component, finding, builds, opened_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![owner, id, program.project, program.package, program.binary, finding.component, text.0, text.1, now],
        )?;
        exceptions::note(&tx, "guard.alert", Some(*owner), None, &id);
        opened.push(GuardAlert { id, state: "open".into(), program: program.clone(), finding, opened_at: now, builds: list, ..Default::default() });
    }
    for r in known.iter().filter(|r| r.open && !seen.contains(&r.alert.id)) {
        let f = &r.alert.finding;
        if unread || looked.iter().any(|(_, w, _)| w.unsure.about(&f.component)) {
            continue;
        }
        // Of a part that goes by a commit, only when the alert was about that part: a
        // fork in the place of a crate ends what was known about the crate.
        let commits: Vec<&Component> = looked.iter().flat_map(|(_, w, _)| w.unsure.commits()).filter(|c| c.name == f.component).collect();
        if known::was_about(&tx, f, &commits)? {
            continue;
        }
        // The part is still there, and yet nothing: the data changed, not the program.
        let part = |c: &Component| c.name == r.alert.finding.component && c.version == r.alert.finding.version;
        let same = looked.iter().any(|(.., parts)| parts.iter().any(part));
        close(&tx, *owner, &r.alert.id, if same { "advisory_changed" } else { "rebuilt" })?;
    }
    // Written before anything is sent: an alert is sent once at most, as the
    // end of a build is.
    tx.commit()?;
    Ok(Some(opened))
}

fn close(conn: &Connection, owner: i64, id: &str, why: &str) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE guard_alerts SET closed_at = ?3, closed_why = ?4 WHERE owner = ?1 AND id = ?2 AND closed_at IS NULL", params![owner, id, clock::now_stored(), why])?;
    exceptions::note(conn, "guard.alert_closed", Some(owner), None, id);
    Ok(())
}

/// Keeps today's verdict on a build when it is not the one of its own time.
fn note_today(conn: &Connection, job: &str, Whole { report: now, problems, unsure, .. }: &Whole) -> Result<(), rusqlite::Error> {
    let Some((then, today)) = store::reports(conn, job)? else { return Ok(()) };
    let what = |r: &GuardReport| {
        let names: Vec<(&str, &str, bool)> = r.findings.iter().map(|f| (f.component.as_str(), f.id.as_str(), f.allowed.is_some())).collect();
        serde_json::json!([names, r.findings_count, r.not_compared_count]).to_string()
    };
    let shown = today.as_ref().map_or(&then, |t| &t.0);
    // A finding is missing, because less could be looked at: the last answer stays.
    let gone: Vec<&GuardFinding> = shown.findings.iter().filter(|f| problems.find(f).is_none()).collect();
    if gone.iter().any(|f| unsure.about(&f.component)) {
        return Ok(());
    }
    let cut_off = shown.findings.len() < shown.findings_count && now.findings_count < shown.findings_count;
    if cut_off && unsure.packages() {
        return Ok(());
    }
    for c in unsure.commits().filter(|c| cut_off || gone.iter().any(|f| !f.possible && f.component == c.name)) {
        if known::has(conn, c)? {
            return Ok(());
        }
    }
    let verdict = if now.refused { "found" } else { &now.verdict };
    if what(shown) == what(now) && shown.verdict == verdict {
        return Ok(());
    }
    // Lists that could not be read then are not in the list that is compared now.
    let mut now = GuardReport { problems: then.problems.clone(), policy: then.policy.clone(), ..now.clone() };
    // The program exists: what is learned later is a finding, no refusal.
    if now.refused {
        (now.refused, now.code, now.reasons, now.verdict) = (false, None, Vec::new(), "found".to_string());
    }
    conn.execute("UPDATE guard_jobs SET now_report = ?2, now_at = ?3 WHERE job_id = ?1", params![job, serde_json::json!(now).to_string(), clock::now_stored()])?;
    Ok(())
}

/// So long a build that a newer one replaced keeps its verdict and its list.
const KEEP_DAYS: i64 = 180;
/// So long an alert that is over is kept.
const KEEP_CLOSED_DAYS: i64 = 365;

/// Removes what nobody compares any more: the lists and verdicts of builds from
/// before [`KEEP_DAYS`] that a newer build for the same machine and target
/// replaced, or that did not succeed. The newest builds stay however old they
/// are: their alerts depend on them. The signed statement and the event log keep
/// the verdict of every build.
pub fn clean_up(conn: &Mutex<Connection>, now: clock::Timestamp) -> Result<usize, rusqlite::Error> {
    let before = |days: i64| clock::stored(now - clock::secs(86_400 * days));
    let old = before(KEEP_DAYS);
    let mut gone: Vec<String> = locked(conn)
        .prepare("SELECT job_id FROM guard_jobs JOIN jobs ON id = job_id WHERE finished_at < ?1 AND (status <> 'done' OR json_extract(report, '$.policy') = 'off')")?
        .query_map([&old], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let programs: Vec<Whose> = marks(&locked(conn), "")?.into_keys().collect();
    for whose in programs {
        let all = finished(conn, &whose)?;
        let newest: HashSet<&str> = newest_of(&all).values().map(|b| b.build.job.as_str()).collect();
        let replaced = all.iter().filter(|b| b.build.finished_at.as_ref().is_some_and(|at| *at < old) && !newest.contains(b.build.job.as_str()));
        gone.extend(replaced.map(|b| b.build.job.clone()));
    }
    for some in gone.chunks(BATCH) {
        let conn = locked(conn);
        let tx = conn.unchecked_transaction()?;
        for job in some {
            tx.execute("DELETE FROM guard_jobs WHERE job_id = ?1", [job])?;
        }
        tx.commit()?;
    }
    let conn = locked(conn);
    conn.execute("DELETE FROM guard_lists WHERE NOT EXISTS (SELECT 1 FROM guard_jobs WHERE list = digest)", [])?;
    conn.execute("DELETE FROM guard_alerts WHERE closed_at < ?1", [before(KEEP_CLOSED_DAYS)])?;
    conn.execute("DELETE FROM guard_known WHERE gone_at < ?1", [before(KEEP_DAYS)])?;
    Ok(gone.len())
}

/// Forgets what no build here has any more, by a clock that fits the data: far
/// ahead of them everything would look old.
pub fn forget_old(guard: &Guard, conn: &Mutex<Connection>) -> Result<(), rusqlite::Error> {
    let data = guard.data();
    if data.state != "ok" || data.stale {
        return Ok(());
    }
    known::forget(&locked(conn), KEEP_DAYS)
}

/// Looks for a new copy and for changes, for as long as the server runs.
pub fn watch(guard: Arc<Guard>, conn: Arc<Mutex<Connection>>) {
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut cleaned: Option<clock::Date> = None;
        loop {
            match tick(&guard, &conn) {
                Ok(messages) => {
                    for m in messages {
                        m.send(&runtime);
                    }
                }
                Err(e) => tracing::warn!("Guard: the stored builds could not be compared: {e}"),
            }
            // Once a day, and after each start.
            if cleaned != Some(clock::today()) {
                match clean_up(&conn, clock::now()) {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(pl = format!("Guard: usunięto listy części starych budowań: {n}."), "Guard: removed the lists of parts of {n} old builds."),
                    Err(e) => tracing::warn!("Guard: old lists of parts could not be removed: {e}"),
                }
                if let Err(e) = forget_old(&guard, &conn) {
                    tracing::warn!("Guard: old findings could not be removed: {e}");
                }
                cleaned = Some(clock::today());
            }
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    });
}
