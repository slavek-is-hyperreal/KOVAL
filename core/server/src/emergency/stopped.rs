//! Root's command while no server runs: it does the server's part itself, as
//! the user the database belongs to, and holds the server's own lock meanwhile.

use super::serve::{Answer, Request, Served};
use crate::acts::{self, Engine};
use crate::factors::{Facts, Service};
use crate::logbook::{self, Logbook};
use crate::plugins::store::{Store, SETTING};
use koval_lang::{text, Text};
use rusqlite::{Connection, OptionalExtension as _};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The settings that decide where the server writes what. Root's command is
/// called with the database alone; with others than the server's it would begin
/// a second log and a second store.
const SETTINGS: [&str; 11] = [
    "KOVAL_LOG_DIR", "KOVAL_LOG_FILE_MIB", "KOVAL_LOG_REFUSED_MIB", "KOVAL_LOG_ORDINARY_MIB", "KOVAL_LOG_ADDRESS_MIB", "KOVAL_LOG_REFUSED_DAYS",
    "KOVAL_LOG_ORDINARY_DAYS", "KOVAL_LOG_ADDRESS_DAYS", "KOVAL_LOG_RESERVE_MIB", "KOVAL_LOG_FREE_MIB", SETTING,
];
const FACT: &str = "root_settings";
/// Another command of root, or a server that has just begun to start.
const PATIENCE: Duration = Duration::from_secs(5);

/// Kept by the server at each start, for this module.
pub fn remember(conn: &Connection, store: &Path, get: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let mut all: BTreeMap<&str, String> = SETTINGS.into_iter().filter_map(|k| Some((k, get(k).filter(|v| !v.trim().is_empty())?))).collect();
    let log = std::path::absolute(logbook::Settings::from_lookup(get)?.dir).map_err(|e| e.to_string())?;
    let path = |p: &Path| p.to_str().map(str::to_string).ok_or("the path of a folder is no text (UTF-8)");
    all.insert("KOVAL_LOG_DIR", path(&log)?);
    all.insert(SETTING, path(store)?);
    let text = serde_json::to_string(&all).map_err(|e| e.to_string())?;
    conn.execute("INSERT OR REPLACE INTO server_facts (name, value) VALUES (?1, ?2)", [FACT, &text]).map(drop).map_err(|e| e.to_string())
}

fn remembered(conn: &Connection) -> Result<Option<BTreeMap<String, String>>, rusqlite::Error> {
    let text: Option<String> = conn.query_row("SELECT value FROM server_facts WHERE name = ?1", [FACT], |r| r.get(0)).optional()?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
}

fn never_started() -> Text {
    text!("this version of the server has not run on this database yet: start it once, then ask again")
}

/// The import folder, when no server is there to say it.
pub fn import_folder(db: &Path) -> Result<String, Text> {
    let conn = open(db)?;
    let settings = remembered(&conn).map_err(|e| database(&e))?.ok_or_else(never_started)?;
    let store = settings.get(SETTING).ok_or_else(never_started)?;
    Ok(Path::new(store).join("import").display().to_string())
}

fn database(e: &rusqlite::Error) -> Text {
    text!("the database failed: {why}", why = e)
}

fn open(db: &Path) -> Result<Connection, Text> {
    crate::admin::open_existing(&db.to_string_lossy()).map_err(|e| Text::verbatim(e.to_string()))
}

/// Does one request, start to end: the lock is not held while a person reads.
pub fn answer(db: &Path, request: &Request) -> Result<Answer, Text> {
    // Said before a lock is made beside nothing.
    if !db.exists() {
        open(db)?;
    }
    let until = Instant::now() + PATIENCE;
    let _lock = loop {
        match crate::recovery::lock_database(db) {
            Ok(lock) => break lock,
            Err(e) if Instant::now() >= until => return Err(text!("nothing was done: a server has started meanwhile, or another command is at work ({why}). Type the command again", why = e)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    let conn = open(db)?;
    let facts = Facts::read(&conn).map_err(|e| database(&e))?.ok_or_else(never_started)?;
    let settings = remembered(&conn).map_err(|e| database(&e))?.ok_or_else(never_started)?;
    let get = |k: &str| settings.get(k).cloned();
    let store = Store::from_lookup(&get).map_err(|e| Text::verbatim(e.said().en))?;
    // A look needs no log; opening it writes what the last server left open.
    let looks = matches!(request, Request::Show { .. } | Request::Plugins {} | Request::Record { .. });
    let log = if looks { Logbook::default() } else { Logbook::open_for_root(logbook::Settings::from_lookup(&get).map_err(Text::verbatim)?.config(), &conn).map_err(Text::verbatim)? };
    // Nobody proves anything here: only who has a computer is asked.
    let factors = Arc::new(Service::new(facts.name(), Err(Text::verbatim(""))).with_phones(crate::phones::Phones::again(&conn)));
    let store = Arc::new(store);
    let engine = Engine::with_factors(&facts.address, factors).with_acts(acts::plugins::all(&store));
    let served = Served { conn: Arc::new(Mutex::new(conn)), engine: Arc::new(engine), store, log };
    let answer = served.answer(request);
    if !looks {
        served.log.close_for_root(&served.conn);
    }
    Ok(answer)
}
