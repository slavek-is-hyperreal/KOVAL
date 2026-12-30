//! What the advisories have ever said about the parts of the builds here,
//! refused builds included. When new data no longer say it of the very same
//! part, that is told to the administrator: the source took something back, or
//! somebody rewrote it. The verdicts follow the data in either case.

use super::{exceptions, Guard};
use crate::advisories::check::Policy;
use crate::advisories::components::{Component, Inventory, Source};
use crate::clock;
use rusqlite::{params, Connection};
use schema::guard::{GuardFinding, GuardTakenBack};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The webhook for administrators.
pub const EVENT: &str = "guard.taken_back";

/// For so long it is shown.
const DAYS_SHOWN: i64 = 30;
const MAX_SHOWN: usize = 100;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guard_known (
            part TEXT NOT NULL,
            advisory TEXT NOT NULL,
            finding TEXT NOT NULL,
            gone_at TEXT,
            PRIMARY KEY(part, advisory)
         );",
    )
}

fn json(v: &impl serde::Serialize) -> Result<String, rusqlite::Error> {
    serde_json::to_string(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Parts of which an advisory can speak for certain: by name and version in a
/// public registry, or by commit.
fn certain(c: &Component) -> bool {
    matches!(c.source, Source::CratesIo | Source::Debian { .. } | Source::Git { .. } | Source::Submodule { .. } | Source::Project { .. })
}

/// Keeps the findings about these parts.
pub fn keep(conn: &Connection, components: &[Component], findings: &[GuardFinding]) -> Result<(), rusqlite::Error> {
    for f in findings.iter().filter(|f| super::alerts::alarming(f)) {
        for c in components.iter().filter(|c| c.name == f.component && c.version == f.version && certain(c)) {
            // The same part, whoever uses it.
            let part = json(&Component { tests_only: false, ..c.clone() })?;
            let old = of_part(conn, &part)?.into_iter().find(|(_, o, _)| super::alerts::same_problem(o, f));
            if old.as_ref().is_some_and(|(_, o, gone)| o == f && !gone) {
                continue;
            }
            let name = old.map_or_else(|| f.id.clone(), |(name, ..)| name);
            conn.execute("INSERT INTO guard_known (part, advisory, finding) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET finding = ?3, gone_at = NULL", params![part, name, json(f)?])?;
        }
    }
    Ok(())
}

fn of_part(conn: &Connection, part: &str) -> Result<Vec<(String, GuardFinding, bool)>, rusqlite::Error> {
    let rows = conn.prepare_cached("SELECT advisory, finding, gone_at IS NOT NULL FROM guard_known WHERE part = ?1")?.query_map([part], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().map(|(name, f, gone)| (name, serde_json::from_str(&f).unwrap_or_default(), gone)).collect())
}

/// Looks at all of them with the data as they are now, and returns what these no
/// longer say.
pub fn compare(guard: &Guard, conn: &Mutex<Connection>) -> Result<Vec<GuardTakenBack>, rusqlite::Error> {
    let locked = || conn.lock().unwrap_or_else(|e| e.into_inner());
    let rows: Vec<(String, String, String, bool)> = locked()
        .prepare("SELECT part, advisory, finding, gone_at IS NOT NULL FROM guard_known")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let mut now: BTreeMap<String, (Vec<GuardFinding>, bool)> = BTreeMap::new();
    let (mut gone, mut again) = (Vec::new(), Vec::new());
    for (part, name, finding, was_gone) in rows {
        let (Ok(component), Ok(finding)) = (serde_json::from_str::<Component>(&part), serde_json::from_str::<GuardFinding>(&finding)) else { continue };
        let (found, undecided) = now.entry(part.clone()).or_insert_with(|| {
            let inventory = Inventory { components: vec![component], failed: Vec::new() };
            let whole = guard.check_whole(&inventory, Policy::Warn, &[], clock::unix_now());
            (whole.report.findings, !whole.undecided.is_empty())
        });
        let still = found.iter().any(|f| f.kind != "notice" && super::alerts::same_problem(f, &finding));
        match (still, was_gone) {
            // Without data about the part nobody took anything back.
            (false, false) if !*undecided => gone.push((part, name, finding)),
            (true, true) => again.push((part, name)),
            _ => {}
        }
    }
    let (conn, at) = (locked(), clock::now_stored());
    let tx = conn.unchecked_transaction()?;
    for (part, name) in &again {
        tx.execute("UPDATE guard_known SET gone_at = NULL WHERE part = ?1 AND advisory = ?2", params![part, name])?;
    }
    for (part, name, _) in &gone {
        tx.execute("UPDATE guard_known SET gone_at = ?3 WHERE part = ?1 AND advisory = ?2", params![part, name, at])?;
        exceptions::note(&tx, "guard.taken_back", None, None, name);
    }
    tx.commit()?;
    for (.., f) in &gone {
        let what = format!("{} ({} {})", f.id, f.component, f.version.as_deref().unwrap_or(""));
        eprintln!("Guard: the advisories no longer say {what}, which was found here; look whether that is right: koval guard status\nGuard: ostrzeżenia nie mówią już {what}, co tu znaleziono; sprawdź, czy słusznie: koval guard status");
    }
    Ok(gone.into_iter().map(|(.., f)| told(f, at.clone())).collect())
}

fn told(f: GuardFinding, at: String) -> GuardTakenBack {
    GuardTakenBack { id: f.id, component: f.component, version: f.version, severity: f.severity, url: f.url, at }
}

/// What the data took back lately, the newest first.
pub fn taken_back(conn: &Connection) -> Result<Vec<GuardTakenBack>, rusqlite::Error> {
    let since = clock::stored(clock::now() - clock::secs(86_400 * DAYS_SHOWN));
    let rows = conn
        .prepare("SELECT finding, gone_at FROM guard_known WHERE gone_at >= ?1 ORDER BY gone_at DESC, part, advisory LIMIT ?2")?
        .query_map(params![since, MAX_SHOWN], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().map(|(f, at)| (serde_json::from_str::<GuardFinding>(&f).unwrap_or_default(), at)).map(|(f, at)| told(f, at)).collect())
}
