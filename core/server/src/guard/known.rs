//! What the advisories have ever said about the parts of the builds here,
//! refused builds included. When new data no longer say it of the very same
//! part, that is told to the administrator: the source took something back, or
//! somebody rewrote it. The verdicts follow the data in either case.

use super::problems::{names, Known};
use super::{exceptions, Guard};
use crate::advisories::check::{Finding, Kind};
use crate::advisories::components::{Component, Source};
use crate::clock;
use rusqlite::{params, Connection};
use schema::guard::{GuardFinding, GuardTakenBack};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// The webhook for administrators.
pub const EVENT: &str = "guard.taken_back";

/// For so long it is shown.
const DAYS_SHOWN: i64 = 30;
const MAX_SHOWN: usize = 100;
/// So many rows one person can bring by builds that did not end well; the log of
/// the server says when that is reached. A finished build brings all of its own.
const MAX_OF_ONE: i64 = 5000;
/// Rows that are compared at a time.
const PAGE: usize = 2000;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guard_known (
            part TEXT NOT NULL,
            advisory TEXT NOT NULL,
            finding TEXT NOT NULL,
            gone_at TEXT,
            PRIMARY KEY(part, advisory)
         );",
    )?;
    // The version before kept this table without them.
    for (column, kind) in [("brought_by", "INTEGER"), ("seen_at", "TEXT")] {
        let there: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('guard_known') WHERE name = ?1", [column], |r| r.get(0))?;
        if !there {
            conn.execute(&format!("ALTER TABLE guard_known ADD COLUMN {column} {kind}"), [])?;
        }
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_guard_known_by ON guard_known(brought_by) WHERE brought_by IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_guard_known_advisory ON guard_known(advisory);")
}

fn json(v: &impl serde::Serialize) -> Result<String, rusqlite::Error> {
    serde_json::to_string(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Keeps what is known about these parts. `by`: the person whose build brings
/// them; `None` when the build is finished and stands in the lists.
pub fn keep(conn: &Connection, parts: &[Known], by: Option<i64>) -> Result<(), rusqlite::Error> {
    let now = clock::now();
    let (today, day_ago) = (clock::stored(now), clock::stored(now - clock::secs(86_400)));
    let mut room = match by {
        Some(who) => MAX_OF_ONE - conn.query_row("SELECT COUNT(*) FROM guard_known WHERE brought_by = ?1", [who], |r| r.get::<_, i64>(0))?,
        None => i64::MAX,
    };
    let mut full = false;
    for Known { part, findings } in parts {
        let part = json(part)?;
        let old = of_part(conn, &part)?;
        for f in findings {
            let text = json(f)?;
            let same = old.iter().find(|o| o.text == text).or_else(|| old.iter().find(|o| names(&o.finding).any(|n| names(f).any(|m| n == m))));
            let Some(o) = same else {
                if room <= 0 {
                    // What is already here is still seen again.
                    if std::mem::replace(&mut full, true) {
                        continue;
                    }
                    let by = by.unwrap_or(0);
                    tracing::warn!(
                        pl = format!("Guard: konto {by} wniosło {MAX_OF_ONE} znalezisk budowaniami, które się nie udały; dalszych się nie zapamiętuje"),
                        "Guard: account {by} has brought {MAX_OF_ONE} findings by builds that did not end well; more are not remembered"
                    );
                    continue;
                }
                room -= conn.execute("INSERT INTO guard_known (part, advisory, finding, brought_by, seen_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO UPDATE SET finding = ?3, gone_at = NULL", params![part, f.id, text, by, today])? as i64;
                continue;
            };
            // A finished build makes the row its own.
            let (owned, seen) = (by.is_none() && o.brought, o.seen_at.as_deref().is_none_or(|at| at < day_ago.as_str()));
            if o.text != text || o.gone || owned || seen {
                conn.execute(
                    "UPDATE guard_known SET finding = ?3, gone_at = NULL, seen_at = ?4, brought_by = CASE WHEN ?5 THEN NULL ELSE brought_by END WHERE part = ?1 AND advisory = ?2",
                    params![part, o.name, text, today, by.is_none()],
                )?;
            }
        }
    }
    Ok(())
}

/// Whether a finding was made here about one of these parts, which go by a commit:
/// about the same repository, for a project has another commit each time.
pub fn was_about(conn: &Connection, finding: &GuardFinding, parts: &[&Component]) -> Result<bool, rusqlite::Error> {
    let repository = |c: &Component| match &c.source {
        Source::Git { repository, .. } | Source::Submodule { repository, .. } | Source::Project { repository, .. } => Some(repository.clone()),
        _ => None,
    };
    if parts.is_empty() {
        return Ok(false);
    }
    for name in names(finding) {
        let rows: Vec<String> = conn.prepare_cached("SELECT part FROM guard_known WHERE advisory = ?1")?.query_map([name], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let of: Vec<Component> = rows.iter().filter_map(|t| serde_json::from_str(t).ok()).collect();
        if of.iter().any(|k| repository(k).is_some() && k.name == finding.component && parts.iter().any(|p| p.name == k.name && repository(p) == repository(k))) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether anything was found here about this very part.
pub fn has(conn: &Connection, part: &Component) -> Result<bool, rusqlite::Error> {
    conn.prepare_cached("SELECT 1 FROM guard_known WHERE part = ?1")?.exists([json(part)?])
}

/// Removes what no build here has had for `days`: the newest builds are compared
/// with all new data, so theirs is seen again and again. Counted back from the last
/// time that anything was seen, for without new data nothing is. A time that is
/// still to come was written by a wrong clock and counts as now.
pub fn forget(conn: &Connection, days: i64) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE guard_known SET seen_at = ?1 WHERE seen_at IS NULL OR seen_at > ?1", [clock::now_stored()])?;
    let last: Option<String> = conn.query_row("SELECT MAX(seen_at) FROM guard_known", [], |r| r.get(0))?;
    if let Some(last) = last.and_then(|l| clock::parse_stored(&l)) {
        conn.execute("DELETE FROM guard_known WHERE seen_at < ?1", [clock::stored(last - clock::secs(86_400 * days))])?;
    }
    Ok(())
}

/// One row about a part.
struct Old {
    name: String,
    text: String,
    finding: GuardFinding,
    gone: bool,
    brought: bool,
    seen_at: Option<String>,
}

fn of_part(conn: &Connection, part: &str) -> Result<Vec<Old>, rusqlite::Error> {
    conn.prepare_cached("SELECT advisory, finding, gone_at IS NOT NULL, brought_by IS NOT NULL, seen_at FROM guard_known WHERE part = ?1")?
        .query_map([part], |r| {
            let text: String = r.get(1)?;
            Ok(Old { name: r.get(0)?, finding: serde_json::from_str(&text).unwrap_or_default(), text, gone: r.get(2)?, brought: r.get(3)?, seen_at: r.get(4)? })
        })?
        .collect()
}

/// Looks at all of them with the data as they are now, and returns what these no
/// longer say; `None` when there are no usable data to look at.
pub fn compare(guard: &Guard, conn: &Mutex<Connection>) -> Result<Option<Vec<GuardTakenBack>>, rusqlite::Error> {
    type Row = (String, String, String, bool);
    let locked = || conn.lock().unwrap_or_else(|e| e.into_inner());
    let (mut gone, mut again) = (Vec::new(), Vec::new());
    let mut last: (String, String) = Default::default();
    loop {
        let rows: Vec<Row> = locked()
            .prepare_cached("SELECT part, advisory, finding, gone_at IS NOT NULL FROM guard_known WHERE (part, advisory) > (?1, ?2) ORDER BY part, advisory LIMIT ?3")?
            .query_map(params![last.0, last.1, PAGE], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        let Some((part, name, ..)) = rows.last() else { break };
        last = (part.clone(), name.clone());
        let parts: HashMap<&str, Component> = rows.iter().filter_map(|r| Some((r.0.as_str(), serde_json::from_str(&r.0).ok()?))).collect();
        let report = guard.compared(parts.values().cloned().collect());
        if report.unsure.everything {
            return Ok(None);
        }
        let mut found: BTreeMap<&Component, Vec<&Finding>> = BTreeMap::new();
        report.findings.iter().filter(|f| f.kind != Kind::Notice).for_each(|f| found.entry(&*f.component).or_default().push(f));
        for (part, name, finding, was_gone) in &rows {
            let (Some(component), Ok(finding)) = (parts.get(part.as_str()), serde_json::from_str::<GuardFinding>(finding)) else { continue };
            let still = found.get(component).into_iter().flatten().any(|f| names(&finding).any(|n| *n == f.id || f.aliases.contains(n)));
            match (still, was_gone) {
                // Without data about the part nobody took anything back.
                (false, false) if !report.unsure.about_part(component) => gone.push((part.clone(), name.clone(), finding)),
                (true, true) => again.push((part.clone(), name.clone())),
                _ => {}
            }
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
        tracing::warn!(pl = format!("Guard: ostrzeżenia nie mówią już {what}, co tu znaleziono; sprawdź, czy słusznie: koval guard status"), "Guard: the advisories no longer say {what}, which was found here; look whether that is right: koval guard status");
    }
    Ok(Some(gone.into_iter().map(|(.., f)| told(f, at.clone())).collect()))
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
