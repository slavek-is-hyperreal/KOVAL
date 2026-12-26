//! Known advisories in what was already built. After every new copy of the
//! data, every finished build and every changed exception, the lists of all
//! finished builds are compared again.
//!
//! An alert is about one advisory in one program of one person. It is open
//! while the newest build for any machine and target has the part, and closes
//! by a build without it, by an exception, or when the advisory is taken back.

use super::{exceptions, known, store, Guard, Whole, MAX_FINDINGS};
use crate::advisories::check::Policy;
use crate::advisories::components::{Component, Inventory};
use crate::clock;
use rusqlite::{params, Connection};
use schema::guard::{GuardAlert, GuardAlertEvent, GuardBuild, GuardFinding, GuardProgram, GuardReport};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub const EVENT: &str = "guard.alert";
/// Alerts in one webhook, and builds in one alert.
const MAX_SENT: usize = 50;
const MAX_BUILDS: usize = 50;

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
    owner: i64,
    program: GuardProgram,
    list: String,
    build: GuardBuild,
}

/// (person, program)
type Whose = (i64, GuardProgram);

fn finished(conn: &Connection) -> Result<Vec<Built>, rusqlite::Error> {
    // Without what differs each time the same machine is measured.
    let machine = |hardware: String| {
        let profile = serde_json::from_str::<schema::HardwareProfile>(&hardware).ok();
        let same = profile.and_then(|p| serde_json::to_string(&crate::cache::normalize_hardware(&p)).ok()).unwrap_or(hardware);
        format!("{:x}", Sha256::digest(same.as_bytes()))[..12].to_string()
    };
    conn.prepare(
        "SELECT j.token_id, g.project, g.package, g.binary, g.list, j.id, j.git_ref, j.resolved_commit, j.request_json, j.hardware_json, j.finished_at
         FROM guard_jobs g JOIN jobs j ON j.id = g.job_id WHERE j.status = 'done' AND json_extract(g.report, '$.policy') <> 'off' ORDER BY j.finished_at, j.id",
    )?
    .query_map([], |r| {
        let request: Option<crate::db::StoredRequest> = r.get::<_, Option<String>>(8)?.and_then(|j| serde_json::from_str(&j).ok());
        Ok(Built {
            owner: r.get(0)?,
            program: GuardProgram { project: r.get(1)?, package: r.get(2)?, binary: r.get(3)? },
            list: r.get(4)?,
            build: GuardBuild { job: r.get(5)?, git_ref: r.get(6)?, commit: r.get(7)?, target: request.and_then(|q| q.target), machine: machine(r.get(9)?), finished_at: r.get(10)? },
        })
    })?
    .collect()
}

fn names(f: &GuardFinding) -> impl Iterator<Item = &String> {
    std::iter::once(&f.id).chain(&f.aliases)
}

pub(super) fn same_problem(a: &GuardFinding, b: &GuardFinding) -> bool {
    a.component == b.component && names(a).any(|n| names(b).any(|m| n == m))
}

/// What an alert is about: neither a notice nor a mere "possibly".
pub(super) fn alarming(f: &GuardFinding) -> bool {
    f.kind != "notice" && !f.possible
}

fn alert_id(p: &GuardProgram, f: &GuardFinding) -> String {
    let text = serde_json::json!([p.project, p.package, p.binary, f.component, f.id]).to_string();
    format!("GA-{}", &format!("{:x}", Sha256::digest(text.as_bytes()))[..8])
}

struct Row {
    alert: GuardAlert,
    open: bool,
}

fn rows(conn: &Connection, owner: Option<i64>, open_only: bool) -> Result<Vec<(i64, Row)>, rusqlite::Error> {
    conn.prepare(
        "SELECT owner, id, project, package, binary, finding, builds, opened_at, closed_at, closed_why FROM guard_alerts
         WHERE (?1 IS NULL OR owner = ?1) AND (?2 = 0 OR closed_at IS NULL) ORDER BY closed_at IS NOT NULL, opened_at DESC, id",
    )?
    .query_map(params![owner, open_only], |r| {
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
        };
        Ok((r.get(0)?, Row { alert, open }))
    })?
    .collect()
}

/// For `GET /guard/alerts`: the open ones first.
pub fn list(conn: &Connection, owner: Option<i64>, open_only: bool, limit: usize) -> Result<Vec<GuardAlert>, rusqlite::Error> {
    let severity = |f: &GuardFinding| (f.kind != "malicious", ["critical", "high", "unrated", "medium", "low"].iter().position(|s| *s == f.severity));
    let mut all: Vec<GuardAlert> = rows(conn, owner, open_only)?.into_iter().map(|(_, r)| r.alert).collect();
    all.sort_by_key(|a| (a.closed_at.is_some(), severity(&a.finding)));
    all.truncate(limit);
    Ok(all)
}

pub fn open_count(conn: &Connection, owner: i64) -> Result<usize, rusqlite::Error> {
    conn.query_row("SELECT COUNT(*) FROM guard_alerts WHERE owner = ?1 AND closed_at IS NULL", [owner], |r| r.get(0))
}

fn locked(conn: &Mutex<Connection>) -> std::sync::MutexGuard<'_, Connection> {
    conn.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the result of a comparison depends on: the data, the finished builds,
/// and the exceptions that hold today.
fn state(conn: &Connection, revision: &str) -> Result<String, rusqlite::Error> {
    let builds: (i64, Option<String>) = conn.query_row("SELECT COUNT(*), MAX(j.finished_at) FROM guard_jobs g JOIN jobs j ON j.id = g.job_id WHERE j.status = 'done'", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let allowed: (i64, Option<i64>) =
        conn.query_row("SELECT COUNT(*), MAX(id) FROM guard_exceptions WHERE ended_at IS NULL AND until >= ?1", [clock::today().to_string()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(format!("{revision}|{builds:?}|{allowed:?}"))
}

/// Compares when something changed. Returns what to send: per person their
/// webhooks and the message.
pub fn tick(guard: &Guard, conn: &Arc<Mutex<Connection>>) -> Result<Vec<Message>, rusqlite::Error> {
    guard.refresh();
    let loaded = guard.database();
    // Without data nothing is known, and no alert is over.
    let Ok(db) = loaded.as_ref() else { return Ok(Vec::new()) };
    let now = state(&locked(conn), &db.revision)?;
    let mut compared = guard.compared.lock().unwrap_or_else(|e| e.into_inner());
    if compared.as_ref().is_some_and(|c| c.0 == now) {
        return Ok(Vec::new());
    }
    known::compare(guard, &locked(conn))?;
    let messages = compare(guard, conn)?;
    *compared = Some((now, clock::now_stored()));
    Ok(messages)
}

pub struct Message {
    pub hooks: Vec<(String, String)>,
    pub event: GuardAlertEvent,
}

fn compare(guard: &Guard, conn: &Arc<Mutex<Connection>>) -> Result<Vec<Message>, rusqlite::Error> {
    let all = finished(&locked(conn))?;
    // The same parts in the same program are compared once.
    let mut reports: HashMap<(Whose, String), (Whole, Vec<Component>)> = HashMap::new();
    let mut newest: BTreeMap<Whose, BTreeMap<(String, Option<String>), usize>> = BTreeMap::new();
    for (i, b) in all.iter().enumerate() {
        let whose = (b.owner, b.program.clone());
        newest.entry(whose.clone()).or_default().insert((b.build.machine.clone(), b.build.target.clone()), i);
        let key = (whose, b.list.clone());
        if reports.contains_key(&key) {
            continue;
        }
        // The lock is held for one list at a time: builds go on meanwhile.
        let (components, allowed) = {
            let conn = locked(conn);
            let Ok(components) = store::components(&conn, &b.list) else { continue };
            (components, exceptions::for_program(&conn, b.owner, &b.program)?)
        };
        let report = guard.check_whole(&Inventory { components: components.clone(), failed: Vec::new() }, Policy::Warn, &allowed, clock::unix_now());
        reports.insert(key, (report, components));
    }
    let conn = locked(conn);
    let tx = conn.unchecked_transaction()?;
    for (whole, components) in reports.values() {
        known::keep(&tx, components, &whole.report.findings)?;
    }
    for b in &all {
        if let Some((whole, _)) = reports.get(&((b.owner, b.program.clone()), b.list.clone())) {
            note_today(&tx, &b.build.job, whole)?;
        }
    }
    let mut opened: BTreeMap<i64, Vec<GuardAlert>> = BTreeMap::new();
    let mut before: HashMap<Whose, Vec<Row>> = HashMap::new();
    for (owner, row) in rows(&tx, None, false)? {
        before.entry((owner, row.alert.program.clone())).or_default().push(row);
    }
    let mut seen: HashSet<(i64, String)> = HashSet::new();
    for (whose, builds) in &newest {
        // The problems of the newest builds, each with the builds that have it.
        let mut problems: Vec<(GuardFinding, Vec<GuardBuild>)> = Vec::new();
        // An alert is over only when somebody looked: not when a list or the
        // data about its part could not be read.
        let mut unread = false;
        let mut undecided: BTreeSet<&str> = BTreeSet::new();
        for b in builds.values().map(|&i| &all[i]) {
            let Some((Whole { report, undecided: names }, _)) = reports.get(&(whose.clone(), b.list.clone())) else {
                unread = true;
                continue;
            };
            undecided.extend(names.iter().map(String::as_str));
            for f in report.findings.iter().filter(|f| alarming(f)) {
                match problems.iter_mut().find(|(p, _)| same_problem(p, f)) {
                    Some((p, list)) => {
                        list.push(b.build.clone());
                        // Two versions of one part: open as long as one is.
                        if p.allowed.is_some() && f.allowed.is_none() {
                            *p = f.clone();
                        }
                    }
                    None => problems.push((f.clone(), vec![b.build.clone()])),
                }
            }
        }
        let known = before.remove(whose).unwrap_or_default();
        let (owner, program) = whose;
        for (finding, mut list) in problems {
            list.dedup_by(|a, b| a.job == b.job);
            list.sort_by(|a, b| b.finished_at.cmp(&a.finished_at));
            list.truncate(MAX_BUILDS);
            // The same advisory may have got another main name since.
            let old = known.iter().find(|r| same_problem(&r.alert.finding, &finding));
            let id = old.map_or_else(|| alert_id(program, &finding), |r| r.alert.id.clone());
            if !seen.insert((*owner, id.clone())) {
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
            opened.entry(*owner).or_default().push(GuardAlert { id, state: "open".into(), program: program.clone(), finding, opened_at: now, closed_at: None, closed_why: None, builds: list });
        }
        for r in known.iter().filter(|r| r.open && !seen.contains(&(*owner, r.alert.id.clone()))) {
            if unread || undecided.contains(r.alert.finding.component.as_str()) {
                continue;
            }
            // The part is still there, and yet nothing: the data changed, not the program.
            let part = |c: &Component| c.name == r.alert.finding.component && c.version == r.alert.finding.version;
            let same = builds.values().any(|&i| reports.get(&(whose.clone(), all[i].list.clone())).is_some_and(|(_, parts)| parts.iter().any(part)));
            close(&tx, *owner, &r.alert.id, if same { "advisory_changed" } else { "rebuilt" })?;
        }
    }
    let mut messages = Vec::new();
    for (owner, mut alerts) in opened {
        let hooks = crate::db::get_webhooks_delivery_info(&tx, owner)?;
        let count = alerts.len();
        alerts.truncate(MAX_SENT);
        if !hooks.is_empty() {
            messages.push(Message { hooks, event: GuardAlertEvent { schema: 1, event: EVENT.into(), sent_at: clock::now_stored(), count, alerts } });
        }
    }
    // Written before anything is sent: an alert is sent once at most, as the
    // end of a build is.
    tx.commit()?;
    Ok(messages)
}

fn close(conn: &Connection, owner: i64, id: &str, why: &str) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE guard_alerts SET closed_at = ?3, closed_why = ?4 WHERE owner = ?1 AND id = ?2 AND closed_at IS NULL", params![owner, id, clock::now_stored(), why])?;
    exceptions::note(conn, "guard.alert_closed", Some(owner), None, id);
    Ok(())
}

/// Keeps today's verdict on a build when it is not the one of its own time.
fn note_today(conn: &Connection, job: &str, Whole { report: now, undecided }: &Whole) -> Result<(), rusqlite::Error> {
    let Some((then, today)) = store::reports(conn, job)? else { return Ok(()) };
    let what = |r: &GuardReport| {
        let names: Vec<(&str, &str, bool)> = r.findings.iter().map(|f| (f.component.as_str(), f.id.as_str(), f.allowed.is_some())).collect();
        serde_json::json!([names, r.findings_count, r.not_compared_count]).to_string()
    };
    let shown = today.as_ref().map_or(&then, |t| &t.0);
    // Fewer findings, because less could be looked at: the last answer stays.
    if !undecided.is_empty() && now.findings_count < shown.findings_count {
        return Ok(());
    }
    let mut now = now.clone();
    now.findings.truncate(MAX_FINDINGS);
    let now = &now;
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

/// Looks for a new copy and for changes, for as long as the server runs.
pub fn watch(guard: Arc<Guard>, conn: Arc<Mutex<Connection>>) {
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || loop {
        match tick(&guard, &conn) {
            Ok(messages) => {
                for m in messages {
                    match serde_json::to_vec(&m.event) {
                        Ok(body) => drop(runtime.spawn(crate::webhook::deliver_event(body, m.hooks))),
                        Err(e) => eprintln!("Guard: an alert cannot be sent: {e}"),
                    }
                }
            }
            Err(e) => eprintln!("Guard: the stored builds could not be compared: {e}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(20));
    });
}
