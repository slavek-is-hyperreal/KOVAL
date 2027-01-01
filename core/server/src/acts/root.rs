//! Acts of root on the server itself (`docs/emergency.md`): the same acts,
//! snapshots, texts and transaction as [`Engine::approve`], without a wish and
//! without a factor. Who may come this way is decided by `crate::emergency`.
//!
//! What was done stays in `root_acts`, written with the change, and each
//! administrator is shown it until they have seen it (`root_acts_seen`).

use super::act::{Asked, Asker, Line, Snapshot, Stop};
use super::{begin, digest_of, joined, locked, stopped, Doing, Engine, No, Record};
use crate::logbook::Logbook;
use koval_log::event::{Entry, Factor};
use rusqlite::{params, Connection, OptionalExtension as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;

/// Shown and kept of a claimed name, in characters.
const MAX_NAME: usize = 64;
/// Acts in one answer for an administrator.
pub const LISTED: i64 = 100;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    // `release`: the release whose list of digests decided, without a person.
    // `sudo`: the name that the command found in its environment; a claim.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS root_acts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            mark TEXT NOT NULL UNIQUE,
            at INTEGER NOT NULL,
            act TEXT NOT NULL,
            name TEXT NOT NULL,
            release TEXT,
            sudo TEXT,
            en TEXT NOT NULL,
            pl TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS root_acts_seen (
            act INTEGER NOT NULL REFERENCES root_acts(id),
            person INTEGER NOT NULL REFERENCES tokens(id),
            at INTEGER NOT NULL,
            PRIMARY KEY (act, person)
        ) WITHOUT ROWID;",
    )
}

/// What is asked for, as [`super::DangerousAct::form`] reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub act: String,
    pub object: String,
    pub values: Value,
}

/// How root came to it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    /// `SUDO_USER`: a claim, whoever is root can set it.
    pub sudo: Option<String>,
    /// The release whose list named the object; no person has read the text.
    pub release: Option<String>,
}

impl Origin {
    /// Names as they are kept: one line, nothing hidden, not long.
    pub fn cleaned(&self) -> Origin {
        let clean = |s: &Option<String>| {
            let s: String = s.as_deref()?.chars().filter(|c| !crate::passes::invisible(*c)).take(MAX_NAME).collect();
            Some(s).filter(|s| !s.is_empty())
        };
        Origin { sudo: clean(&self.sudo), release: clean(&self.release) }
    }

    fn factor(&self) -> Factor {
        if self.release.is_some() { Factor::ReleaseList } else { Factor::Root }
    }
}

/// What root reads before it is done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// Over everything the text is made from; [`Engine::root_do`] wants it back.
    pub digest: String,
    /// What root types: the name with its version.
    pub name: String,
    /// The digest of the plugin's manifest, where the act is about a plugin.
    pub plugin: Option<String>,
    pub text: Line,
}

/// Why root's act was not done.
#[derive(Debug)]
pub enum NotDone {
    /// It is another text now.
    Changed(Box<Shown>),
    No(No),
}

impl From<No> for NotDone {
    fn from(no: No) -> NotDone {
        NotDone::No(no)
    }
}

impl From<rusqlite::Error> for NotDone {
    fn from(e: rusqlite::Error) -> NotDone {
        NotDone::No(e.into())
    }
}

/// The row that is stored with the change.
pub(super) struct Row<'a> {
    /// Random, so that the row of just this act is found again.
    mark: String,
    at: i64,
    act: &'a str,
    name: &'a str,
    text: &'a Line,
    pub(super) origin: Origin,
}

impl<'a> Row<'a> {
    fn new(at: i64, act: &'a str, name: &'a str, text: &'a Line, origin: &Origin) -> Row<'a> {
        Row { mark: uuid::Uuid::new_v4().to_string(), at, act, name, text, origin: origin.cleaned() }
    }

    pub(super) fn write(&self, tx: &Connection) -> Result<usize, rusqlite::Error> {
        tx.execute(
            "INSERT INTO root_acts (mark, at, act, name, release, sudo, en, pl) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![self.mark, self.at, self.act, self.name, self.origin.release, self.origin.sudo, self.text.en, self.text.pl],
        )
    }

    pub(super) fn is_there(&self, conn: &Connection) -> Result<bool, rusqlite::Error> {
        conn.query_row("SELECT COUNT(*) > 0 FROM root_acts WHERE mark = ?1", [&self.mark], |r| r.get(0))
    }
}

/// The record of what root did beside the dangerous acts, in the caller's
/// transaction. `act`: a word for programs.
pub fn note(tx: &Connection, act: &str, name: &str, text: &Line, origin: &Origin) -> Result<(), rusqlite::Error> {
    Row::new(crate::clock::unix_now(), act, name, text, origin).write(tx).map(drop)
}

/// A row for an administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub id: i64,
    pub at: i64,
    pub act: String,
    pub name: String,
    pub release: Option<String>,
    pub sudo: Option<String>,
    pub text: Line,
}

const TOLD: &str = "SELECT id, at, act, name, release, sudo, en, pl FROM root_acts";

fn told(r: &rusqlite::Row) -> Result<Told, rusqlite::Error> {
    Ok(Told { id: r.get(0)?, at: r.get(1)?, act: r.get(2)?, name: r.get(3)?, release: r.get(4)?, sudo: r.get(5)?, text: Line { en: r.get(6)?, pl: r.get(7)? } })
}

/// The newest acts of root, newest first; only those before `before`.
pub fn list(conn: &Connection, before: Option<i64>) -> Result<Vec<Told>, rusqlite::Error> {
    conn.prepare(&format!("{TOLD} WHERE id < ?1 ORDER BY id DESC LIMIT ?2"))?.query_map([before.unwrap_or(i64::MAX), LISTED], told)?.collect()
}

/// What this person has not seen yet, oldest first, and how many there are.
pub fn unseen(conn: &Connection, person: i64) -> Result<(Vec<Told>, i64), rusqlite::Error> {
    const NEW: &str = "WHERE NOT EXISTS (SELECT 1 FROM root_acts_seen s WHERE s.act = root_acts.id AND s.person = ?1)";
    let some = conn.prepare(&format!("{TOLD} {NEW} ORDER BY id LIMIT ?2"))?.query_map([person, LISTED], told)?.collect::<Result<_, _>>()?;
    Ok((some, conn.query_row(&format!("SELECT COUNT(*) FROM root_acts {NEW}"), [person], |r| r.get(0))?))
}

pub fn count_unseen(conn: &Connection, person: i64) -> Result<i64, rusqlite::Error> {
    conn.query_row("SELECT (SELECT COUNT(*) FROM root_acts) - (SELECT COUNT(*) FROM root_acts_seen WHERE person = ?1)", [person], |r| r.get(0))
}

/// This person has seen just these; it counts for nobody else.
pub fn seen(conn: &Connection, person: i64, ids: &[i64]) -> Result<(), rusqlite::Error> {
    let tx = begin(conn)?;
    for id in ids {
        let there = tx.query_row("SELECT 1 FROM root_acts WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some();
        if there {
            tx.execute("INSERT OR IGNORE INTO root_acts_seen (act, person, at) VALUES (?1, ?2, ?3)", params![id, person, crate::clock::unix_now()])?;
        }
    }
    tx.commit()
}

impl Engine {
    /// The snapshot and the text of root's act, as they are now.
    fn root_look(&self, tx: &Connection, order: &Order) -> Result<(Asked, Snapshot, Shown), No> {
        let act = self.act(&order.act)?;
        if order.object.len() > super::MAX_OBJECT || order.values.to_string().len() > super::MAX_VALUES || !order.values.is_object() {
            return Err(No::Form(koval_lang::text!("The object or the values are too long, or the values are no JSON object.").into()));
        }
        act.form(&order.object, &order.values).map_err(No::Form)?;
        let asked = Asked { by: Asker::Root, object: order.object.clone(), values: order.values.clone() };
        let look = || -> Result<(Snapshot, String), Stop> {
            let s = act.look(tx, &asked)?;
            let digest = digest_of(json!({
                "schema": 1, "server": self.server, "by": "root", "act": order.act, "object": asked.object, "values": asked.values,
                "facts": s.facts, "name": s.name, "lines": s.lines,
            }))?;
            Ok((s, format!("sha384:{}", koval_provenance::hex(&digest))))
        };
        let (s, digest) = look().map_err(stopped)?;
        let lines: Vec<Line> = [self.heading(&order.act)].into_iter().chain(s.lines.iter().cloned()).chain(s.moment.iter().cloned()).collect();
        let shown = Shown { digest, name: s.name.clone(), plugin: s.named.plugin.as_ref().map(|p| p.digest.as_str().to_string()), text: joined(&lines) };
        Ok((asked, s, shown))
    }

    /// What would happen. Changes nothing.
    pub fn root_show(&self, conn: &Connection, order: &Order) -> Result<Shown, No> {
        let tx = begin(conn)?;
        self.root_look(&tx, order).map(|(_, _, shown)| shown)
    }

    /// Does it, once, if it is still what `digest` was made over.
    pub fn root_do(&self, conn: &Mutex<Connection>, order: &Order, digest: &str, origin: &Origin, log: &Logbook) -> Result<(), NotDone> {
        let mut ending = None;
        let done = self.root_locked(&locked(conn), order, digest, origin, log, &mut ending);
        if let Some((begun, done)) = ending {
            if !log.finish(&Entry { by: Asker::Root.by(), ..Entry::default() }, Some(begun), done) {
                tracing::error!(pl = "root: dziennik zdarzeń nie ma zakończenia tej czynności; zapisze je następny start", "root: the event log has no ending for this act; the next start writes it");
            }
        }
        #[cfg(test)]
        self.cut_at(super::Cut::AfterDone)?;
        if done? {
            // It is done; what is left is repeated at the next start.
            if let Err(e) = self.finish_work(conn) {
                tracing::error!("acts: {e}");
            }
        }
        Ok(())
    }

    fn root_locked(&self, conn: &Connection, order: &Order, digest: &str, origin: &Origin, log: &Logbook, ending: &mut Option<(crate::event_log::Begun, bool)>) -> Result<bool, NotDone> {
        let tx = begin(conn)?;
        let (asked, snapshot, shown) = self.root_look(&tx, order)?;
        if shown.digest != digest {
            return Err(NotDone::Changed(Box::new(shown)));
        }
        let act = self.act(&order.act)?;
        let record = Record::Root(Row::new(self.wall(), act.action(), &shown.name, &shown.text, origin));
        let doing = Doing { act, record, asked: &asked, snapshot: &snapshot, digest, factor: origin.factor(), secrets: &Default::default() };
        Ok(self.carry_out(conn, tx, doing, log, ending)?)
    }
}
