//! The tables of plugins, the version of the whole database, and the lines
//! that the event log gets for each change.

use super::{By, Refused, State};
use crate::rolemap::{Bundle, PluginActions};
use koval_log::event::{Digest, Entry, Event, Foreign, ForeignKey, Ident, Plugin as LogPlugin, Subject};
use koval_log::mask::Masker;
use koval_plugin_check::report::Report;
use koval_plugin_format::manifest::{Manifest, PluginKind};
use koval_plugin_format::publisher::Publishers;
use koval_provenance::keys::{KeyList, KeyState};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha384};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

/// What this server knows of the database, kept in `PRAGMA user_version`. A
/// server older than its database does not start: it would not know what a
/// block or a consent means. Raise it with every table or meaning that an
/// older server must not pass over. 0: before plugins. 1: plugins.
/// 2: findings, which a consent has to show.
pub const DATABASE_VERSION: i64 = 2;

/// Refuses a database of a newer server, before anything in it is changed;
/// then makes the tables. The first thing after opening it.
pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    let found: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if found > DATABASE_VERSION {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISMATCH),
            Some(format!(
                "this database belongs to a newer KOVAL server (version {found}, this server knows {DATABASE_VERSION}); start the newer server. \
                 Ta baza danych należy do nowszego serwera KOVAL (wersja {found}, ten serwer zna {DATABASE_VERSION}); uruchom nowszy serwer."
            )),
        ));
    }
    let tx = super::begin(conn)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS plugins (
            digest TEXT PRIMARY KEY,
            id TEXT NOT NULL,
            version TEXT NOT NULL,
            kind TEXT NOT NULL,
            publisher TEXT NOT NULL,
            manifest BLOB NOT NULL,
            signatures BLOB NOT NULL,
            bytes INTEGER NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('waiting', 'enabled', 'disabled', 'blocked', 'removed')),
            why TEXT,
            files TEXT NOT NULL DEFAULT 'good' CHECK (files IN ('good', 'modified', 'gone')),
            reason TEXT,
            grants TEXT NOT NULL DEFAULT '{}',
            imported_at INTEGER NOT NULL,
            changed_at INTEGER NOT NULL,
            changed_by INTEGER,
            consents INTEGER NOT NULL DEFAULT 0,
            authorized_at INTEGER,
            blocked_at INTEGER,
            findings TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_plugins_id ON plugins(id);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_plugins_in_use ON plugins(id) WHERE state = 'enabled';
        CREATE TABLE IF NOT EXISTS plugin_publishers (one INTEGER PRIMARY KEY CHECK (one = 1), held BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS plugin_publisher_list (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            counter INTEGER NOT NULL,
            known INTEGER NOT NULL CHECK (known IN (0, 1)),
            changed_at INTEGER NOT NULL,
            changed_by INTEGER
        );
        CREATE TABLE IF NOT EXISTS plugin_policy (
            one INTEGER PRIMARY KEY CHECK (one = 1),
            policy TEXT NOT NULL,
            changed_at INTEGER NOT NULL,
            changed_by INTEGER
        );
        CREATE TABLE IF NOT EXISTS job_plugins (
            job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
            digest TEXT NOT NULL REFERENCES plugins(digest),
            PRIMARY KEY (job_id, digest)
        );
        CREATE INDEX IF NOT EXISTS idx_job_plugins ON job_plugins(digest);",
    )?;
    let there: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM pragma_table_info('plugins') WHERE name = 'findings')", [], |r| r.get(0))?;
    if !there {
        tx.execute_batch("ALTER TABLE plugins ADD COLUMN findings TEXT;")?;
    }
    tx.execute_batch(&format!("PRAGMA user_version = {DATABASE_VERSION};"))?;
    tx.commit()
}

/// Why a plugin is off, blocked or removed.
pub mod why {
    /// A person, or root.
    pub const PERSON: &str = "person";
    /// Its files are not those of the manifest.
    pub const MODIFIED: &str = "modified";
    /// Its publisher's key was revoked.
    pub const PUBLISHER: &str = "publisher";
    /// Another version of it was authorized.
    pub const REPLACED: &str = "replaced";
}

/// Which roles may use an action of the plugin.
pub type Grants = BTreeMap<String, BTreeSet<String>>;

/// One plugin, without its manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub digest: String,
    pub id: String,
    pub version: String,
    pub kind: String,
    pub publisher: String,
    pub bytes: u64,
    pub state: State,
    pub why: Option<String>,
    /// `good`, `modified` or `gone`: what is known of its files in the store,
    /// apart from the state, so that no act on the state forgets it.
    pub files: String,
    pub reason: Option<String>,
    pub grants: Grants,
    pub imported_at: i64,
    pub changed_at: i64,
    pub changed_by: Option<i64>,
    /// How often somebody consented to it.
    pub consents: i64,
    pub authorized_at: Option<i64>,
    /// Since when it is blocked; stays when it is removed, ends with a consent.
    pub blocked_at: Option<i64>,
}

impl Row {
    pub fn is_modified(&self) -> bool {
        self.files == MODIFIED
    }

    /// Blocked, or removed and its results are blocked all the same.
    pub fn is_blocked(&self) -> bool {
        self.state == State::Blocked || (self.state == State::Removed && self.blocked_at.is_some())
    }
}

pub const GOOD: &str = "good";
pub const MODIFIED: &str = "modified";
pub const GONE: &str = "gone";

const COLUMNS: &str = "digest, id, version, kind, publisher, bytes, state, why, reason, grants, imported_at, changed_at, changed_by, consents, authorized_at, blocked_at, files";

fn broken(column: usize, what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, what.to_string().into())
}

fn row(r: &rusqlite::Row) -> Result<Row, rusqlite::Error> {
    let grants: String = r.get(9)?;
    Ok(Row {
        digest: r.get(0)?,
        id: r.get(1)?,
        version: r.get(2)?,
        kind: r.get(3)?,
        publisher: r.get(4)?,
        bytes: r.get(5)?,
        state: State::of_word(&r.get::<_, String>(6)?).ok_or_else(|| broken(6, "state"))?,
        why: r.get(7)?,
        reason: r.get(8)?,
        // A spoiled value gives no right, and does not hide the row: lists
        // decide which files stay and whose an id is.
        grants: serde_json::from_str(&grants).unwrap_or_default(),
        imported_at: r.get(10)?,
        changed_at: r.get(11)?,
        changed_by: r.get(12)?,
        consents: r.get(13)?,
        authorized_at: r.get(14)?,
        blocked_at: r.get(15)?,
        files: r.get(16)?,
    })
}

pub fn list(conn: &Connection) -> Result<Vec<Row>, rusqlite::Error> {
    conn.prepare(&format!("SELECT {COLUMNS} FROM plugins ORDER BY id, imported_at DESC, digest"))?.query_map([], row)?.collect()
}

pub fn find(conn: &Connection, digest: &str) -> Result<Option<Row>, rusqlite::Error> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM plugins WHERE digest = ?1"), [digest], row).optional()
}

/// The enabled version of `id`.
pub fn in_use(conn: &Connection, id: &str) -> Result<Option<Row>, rusqlite::Error> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM plugins WHERE id = ?1 AND state = 'enabled'"), [id], row).optional()
}

/// The actions that the enabled plugins declare, each with the built-in roles
/// it was granted to. Looked up at every sign-in, so that a consent, a switch
/// off and a block count from the next request.
pub fn plugin_actions(conn: &Connection) -> Result<PluginActions, rusqlite::Error> {
    let enabled: Vec<(String, String)> =
        conn.prepare_cached("SELECT digest, grants FROM plugins WHERE state = 'enabled'")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut out = PluginActions::new();
    for (digest, grants) in enabled {
        // As in `row`: a spoiled value gives no right.
        let grants: Grants = serde_json::from_str(&grants).unwrap_or_default();
        for action in declared(conn, &digest)?.iter() {
            let roles = grants.get(action).into_iter().flatten().filter_map(|r| Bundle::from_role(r)).collect();
            out.insert(action.clone(), roles);
        }
    }
    Ok(out)
}

/// The names of the actions in the manifest with this digest. The digest says
/// what the manifest is, so it is read once; one that the rules of today
/// refuse declares nothing.
fn declared(conn: &Connection, digest: &str) -> Result<Arc<Vec<String>>, rusqlite::Error> {
    static READ: LazyLock<Mutex<HashMap<String, Arc<Vec<String>>>>> = LazyLock::new(Default::default);
    if let Some(known) = super::locked(&READ).get(digest) {
        return Ok(known.clone());
    }
    let (manifest, _) = papers(conn, digest)?;
    let right = Manifest::digest(&manifest) == digest;
    let actions = Manifest::parse(&manifest).ok().filter(|_| right).map(|m| m.api.actions.iter().map(|a| a.name.clone()).collect());
    let actions: Arc<Vec<String>> = Arc::new(actions.unwrap_or_default());
    if right {
        super::locked(&READ).insert(digest.to_string(), actions.clone());
    }
    Ok(actions)
}

/// The manifest and the signature part, as they were signed.
pub fn papers(conn: &Connection, digest: &str) -> Result<(Vec<u8>, Vec<u8>), rusqlite::Error> {
    conn.query_row("SELECT manifest, signatures FROM plugins WHERE digest = ?1", [digest], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// What was found in its files at the import, and the SHA-384 of the record.
/// `None`: nobody has looked, or the record cannot be read.
pub fn findings(conn: &Connection, digest: &str) -> Result<Option<(Report, String)>, rusqlite::Error> {
    let text: Option<String> = conn.query_row("SELECT findings FROM plugins WHERE digest = ?1", [digest], |r| r.get(0))?;
    Ok(text.and_then(|t| Some((serde_json::from_str::<Report>(&t).ok()?.checked(), koval_provenance::hex(&Sha384::digest(t.as_bytes()))))))
}

/// How many packages wait, and their unpacked bytes.
pub fn waiting(conn: &Connection) -> Result<(u64, u64), rusqlite::Error> {
    conn.query_row("SELECT COUNT(*), IFNULL(SUM(bytes), 0) FROM plugins WHERE state = 'waiting'", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

pub fn kind_word(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Language => "language",
        PluginKind::CompilerPass => "compiler-pass",
        PluginKind::Scanner => "scanner",
        PluginKind::Notifier => "notifier",
    }
}

/// Notes what is known of the files.
pub(super) fn set_files(conn: &Connection, digest: &str, files: &str) -> Result<(), rusqlite::Error> {
    conn.execute("UPDATE plugins SET files = ?2 WHERE digest = ?1", [digest, files]).map(drop)
}

/// Blocks a plugin; one that was removed stays removed, and its results are
/// blocked.
pub(super) fn set_blocked(conn: &Connection, digest: &str, why: &str, reason: Option<&str>, by: By, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE plugins SET state = CASE state WHEN 'removed' THEN state ELSE 'blocked' END, why = ?2, reason = IFNULL(?3, reason),
            blocked_at = IFNULL(blocked_at, ?5), changed_by = ?4, changed_at = ?5 WHERE digest = ?1",
        params![digest, why, reason, by.number(), now],
    )
    .map(drop)
}

/// Moves a plugin into a state. The triggers of the log see it.
pub(super) fn set_state(conn: &Connection, digest: &str, to: State, why: Option<&str>, reason: Option<&str>, by: By, now: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE plugins SET state = ?2, why = ?3, reason = ?4, changed_by = ?5, changed_at = ?6 WHERE digest = ?1",
        params![digest, to.word(), why, reason, by.number(), now],
    )
    .map(drop)
}

// ------------------------------------------------------------- publishers

/// The publishers with their memory of every key. A set that cannot be read is
/// an error, never an empty set: it would forget what was revoked.
pub fn publishers(conn: &Connection) -> Result<Publishers, Refused> {
    let held: Option<Vec<u8>> = conn.query_row("SELECT held FROM plugin_publishers", [], |r| r.get(0)).optional()?;
    match held {
        None => Ok(Publishers::new()),
        Some(bytes) => Publishers::from_bytes(&bytes).map_err(|e| Refused::Failed(format!("the stored publishers: {}", e.text.english()))),
    }
}

/// Stores the set after `id` was changed in it.
pub(super) fn store_publishers(conn: &Connection, set: &Publishers, id: &str, by: By, now: i64) -> Result<(), Refused> {
    let bytes = set.to_bytes()?;
    conn.execute("INSERT INTO plugin_publishers (one, held) VALUES (1, ?1) ON CONFLICT (one) DO UPDATE SET held = excluded.held", [bytes])?;
    match set.list().iter().find(|p| p.id == id) {
        Some(p) => conn.execute(
            "INSERT INTO plugin_publisher_list (id, name, counter, known, changed_at, changed_by) VALUES (?1, ?2, ?3, 1, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, counter = excluded.counter, known = 1, changed_at = excluded.changed_at, changed_by = excluded.changed_by",
            params![id, p.name, p.counter, now, by.number()],
        )?,
        None => conn.execute("UPDATE plugin_publisher_list SET known = 0, changed_at = ?2, changed_by = ?3 WHERE id = ?1", params![id, now, by.number()])?,
    };
    Ok(())
}

/// The strictest state of the keys that signed `manifest`, in today's set: a
/// publisher who is gone, or a key that is gone, counts as revoked. The
/// signatures themselves are checked elsewhere.
pub fn key_state(set: &Publishers, manifest: &Manifest) -> KeyState {
    let Some(p) = set.list().iter().find(|p| p.id == manifest.publisher) else { return KeyState::Revoked };
    let keys = KeyList { keys: p.keys.clone() };
    manifest.signers.iter().map(|s| keys.state(&s.keyid).unwrap_or(KeyState::Revoked)).max().unwrap_or(KeyState::Revoked)
}

// ----------------------------------------------------------------- policy

/// What builds must use. The core decides by it; no plugin can.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Ids of languages, in the order in which they are asked.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Ids of scanners without which a build fails.
    #[serde(default)]
    pub scanners: Vec<String>,
    /// A build fails when an executable file was read by no scanner.
    #[serde(default)]
    pub every_file_scanned: bool,
}

impl Policy {
    pub fn names(&self, id: &str) -> bool {
        self.languages.iter().chain(&self.scanners).any(|n| n == id)
    }
}

pub fn policy(conn: &Connection) -> Result<Policy, Refused> {
    readable_policy(conn)?.ok_or_else(|| Refused::Failed("the stored policy cannot be read".into()))
}

/// `None`: there is one, and it cannot be read. Only for what must go on all
/// the same: a block, and a new policy.
pub(super) fn readable_policy(conn: &Connection) -> Result<Option<Policy>, Refused> {
    let text: Option<String> = conn.query_row("SELECT policy FROM plugin_policy", [], |r| r.get(0)).optional()?;
    Ok(text.map_or(Some(Policy::default()), |t| serde_json::from_str(&t).ok()))
}

pub(super) fn store_policy(conn: &Connection, policy: &Policy, by: By, now: i64) -> Result<(), Refused> {
    let text = serde_json::to_string(policy).map_err(|e| Refused::Failed(e.to_string()))?;
    conn.execute(
        "INSERT INTO plugin_policy (one, policy, changed_at, changed_by) VALUES (1, ?1, ?2, ?3)
         ON CONFLICT (one) DO UPDATE SET policy = excluded.policy, changed_at = excluded.changed_at, changed_by = excluded.changed_by",
        params![text, now, by.number()],
    )?;
    Ok(())
}

// -------------------------------------------------------------------- log

/// Whether the log can name the plugin; otherwise its lines would be lost.
pub(super) fn can_be_logged(id: &str, version: &str) -> bool {
    Ident::new(id).is_some() && Ident::new(version).is_some()
}

/// The triggers that note each change, installed by the event log beside its
/// own (the table of notes is the log's).
pub fn log_triggers(conn: &Connection) -> Result<(), rusqlite::Error> {
    let trigger = |name: &str, on: &str, kind: &str, row: &str, what: &str, digest: &str| {
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS {name};
             CREATE TRIGGER {name} AFTER {on} BEGIN
               INSERT INTO log_notes (kind, person, what, digest) VALUES ({kind}, {row}.changed_by, {what}, {digest});
             END;"
        ))
    };
    let plugin = "NEW.id || ' ' || NEW.version";
    trigger("log_plugin_came", "INSERT ON plugins", "'plugin.waiting'", "NEW", plugin, "NEW.digest")?;
    let state = "UPDATE ON plugins WHEN NEW.state NOT IN ('enabled', 'blocked') AND (NEW.state <> OLD.state OR (NEW.files = 'modified' AND OLD.files = 'good'))";
    trigger("log_plugin_state", state, "'plugin.' || NEW.state", "NEW", plugin, "NEW.digest")?;
    let blocked = "UPDATE ON plugins WHEN (NEW.state = 'blocked' AND OLD.state <> 'blocked') OR (NEW.blocked_at IS NOT NULL AND OLD.blocked_at IS NULL)";
    trigger("log_plugin_blocked", blocked, "'plugin.blocked'", "NEW", plugin, "NEW.digest")?;
    // Good files in place of modified ones are an import.
    trigger("log_plugin_mended", "UPDATE ON plugins WHEN NEW.files = 'good' AND OLD.files = 'modified'", "'plugin.waiting'", "NEW", plugin, "NEW.digest")?;
    trigger("log_plugin_consent", "UPDATE OF consents ON plugins WHEN NEW.consents <> OLD.consents", "'plugin.enabled'", "NEW", plugin, "NEW.digest")?;
    trigger("log_plugin_thrown_away", "DELETE ON plugins", "'plugin.removed'", "OLD", "OLD.id || ' ' || OLD.version", "OLD.digest")?;
    trigger("log_publisher_came", "INSERT ON plugin_publisher_list", "'publisher.known'", "NEW", "NEW.id", "NULL")?;
    trigger("log_publisher_changed", "UPDATE ON plugin_publisher_list", "CASE NEW.known WHEN 1 THEN 'publisher.known' ELSE 'publisher.gone' END", "NEW", "NEW.id", "NULL")?;
    trigger("log_policy_made", "INSERT ON plugin_policy", "'plugin.policy'", "NEW", "NULL", "NULL")?;
    trigger("log_policy_changed", "UPDATE ON plugin_policy", "'plugin.policy'", "NEW", "NULL", "NULL")
}

/// The line of a note that [`log_triggers`] made; `None` for any other note.
pub fn log_line(masker: &Masker, kind: &str, by: Option<i64>, what: Option<&str>, digest: Option<&str>) -> Option<(Entry, Event)> {
    let mut entry = Entry::default();
    match by {
        None => {}
        Some(0) => entry.by = koval_log::event::By::Root,
        Some(n) => entry.by = koval_log::event::By::Person(n.max(0) as u64),
    }
    if let (Some((id, version)), Some(digest)) = (what.and_then(|w| w.split_once(' ')), digest.and_then(Digest::parse)) {
        if let (Some(id), Some(version)) = (Ident::new(id), Ident::new(version)) {
            entry.plugin = Some(LogPlugin { id, version, digest });
        }
    }
    let event = match kind {
        "plugin.waiting" => Event::PluginImport {},
        "plugin.enabled" => Event::PluginAuthorize {},
        "plugin.disabled" => Event::PluginDisable {},
        "plugin.blocked" => Event::PluginBlock {},
        "plugin.removed" => Event::PluginRemove {},
        "publisher.known" | "publisher.gone" => {
            entry.foreign = Foreign::default().add(masker, ForeignKey::Publisher, what.unwrap_or(""));
            if kind == "publisher.known" { Event::PublisherAdd {} } else { Event::PublisherRevoke {} }
        }
        "plugin.policy" => Event::Changed { kind: Subject::Policy, what: Ident::new("plugins")? },
        _ => return None,
    };
    Some((entry, event))
}

/// The name of a plugin in the lines `act.begun`: the beginning of its digest,
/// because the whole does not fit there.
pub fn log_object(digest: &str) -> Option<Ident> {
    Ident::new(digest.get(..39)?)
}
