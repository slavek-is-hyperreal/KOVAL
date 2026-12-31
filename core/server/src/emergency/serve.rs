//! What root's command may ask, and who does it: [`Served::answer`], in the
//! server that runs, or in the command itself while none does. Whoever calls it
//! has made sure that it is root who asks ([`super::door`]) or that no server
//! runs ([`super::stopped`]).

use crate::acts::act::Line;
use crate::acts::root::{self, NotDone, Order, Origin, Shown, Told};
use crate::acts::{Engine, No};
use crate::logbook::Logbook;
use crate::plugins::store::Store;
use crate::plugins::{acts, locked, tables, By, Refused};
use koval_lang::{text, Text};
use crate::panel_key::PanelKey;
use koval_log::event::{By as LogBy, Entry, Event, Foreign, ForeignKey, Ident, Subject};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

/// What the two programs say to each other. A change that an older one would
/// misunderstand gets a new number.
pub const PROTOCOL: u32 = 1;

/// The first line, from the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Greeting {
    pub koval_admin: u32,
    pub version: String,
    /// Whether it takes orders from this caller: only from root.
    pub root: bool,
    /// The import folder of the plugins, as the server sees it.
    #[serde(default)]
    pub import: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// What would happen. Changes nothing.
    Show { order: Order },
    /// Does what [`Request::Show`] has shown.
    Do { order: Order, digest: String, origin: Origin },
    /// Plugins, publishers, policy.
    Plugins {},
    /// A file name in the import folder.
    Import { file: String },
    ThrowAway { digest: String },
    /// Not dangerous, so without a frame.
    Disable { digest: String, origin: Origin },
    /// The panel's key; `None` takes it away.
    PanelKey { key: Option<PanelKey>, origin: Origin },
    /// What root has done, newest first.
    Record { before: Option<i64> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Shown { shown: Shown },
    /// Nothing was done; this is the text now.
    Changed { shown: Shown },
    Done {},
    Plugins { plugins: Vec<Value>, publishers: Vec<Value>, revoked: Vec<String>, policy: Value },
    Imported { digest: String, id: String, version: String, state: String, result: Option<String> },
    Record { acts: Vec<Told> },
    /// Nothing was done.
    No { word: String, text: Line },
    /// It is not known whether it was done.
    Unknown { text: Line },
}

impl Answer {
    fn no(word: &str, text: impl Into<Line>) -> Answer {
        Answer::No { word: word.into(), text: text.into() }
    }
}

/// The parts of a server that root's acts need.
#[derive(Clone)]
pub struct Served {
    pub conn: Arc<Mutex<Connection>>,
    pub engine: Arc<Engine>,
    pub store: Arc<Store>,
    pub log: Logbook,
}

fn failed(why: &str) -> Text {
    text!("the server could not do this: {why}", why = super::danger::plain(why))
}

fn refused(e: Refused) -> Answer {
    match e {
        Refused::Failed(why) => Answer::no("failed", failed(&why)),
        e => Answer::no(e.word(), e.said()),
    }
}

fn no(e: No) -> Answer {
    match e {
        No::Form(line) => Answer::no("form", line),
        No::Impossible(line) => Answer::no("impossible", line),
        No::UnknownAct => Answer::no("unknown_act", text!("this server has no act of this name")),
        No::Log => Answer::no("log", text!("nothing was done: the event log cannot be written. Make room on its disk, or see docs/log.md")),
        No::Undone => Answer::no("undone", text!("it failed and nothing was changed. The server's own messages say why")),
        // Only a COMMIT that the database did not explain ends so after the
        // line was begun.
        No::Failed(why) => Answer::Unknown { text: text!("the server could not do this, or does not know whether it did: {why}", why = super::danger::plain(&why)).into() },
        other => Answer::no("failed", failed(&format!("{other:?}"))),
    }
}

impl Served {
    /// Never panics: a request that does is answered like any other failure.
    pub fn answer(&self, request: &Request) -> Answer {
        catch_unwind(AssertUnwindSafe(|| self.answer_it(request))).unwrap_or_else(|_| Answer::Unknown { text: text!("the server stopped in the middle of this; its own messages say where").into() })
    }

    fn answer_it(&self, request: &Request) -> Answer {
        match request {
            Request::Show { order } => match self.engine.root_show(&locked(&self.conn), order) {
                Ok(shown) => Answer::Shown { shown },
                Err(No::Failed(why)) => Answer::no("failed", failed(&why)),
                Err(e) => no(e),
            },
            Request::Do { order, digest, origin } => {
                // A list names publishers and plugins, and nothing else.
                let of_a_list = order.act == "plugin.authorize" && ["add_publisher", "plugin"].iter().any(|d| order.values["do"] == *d);
                if origin.release.is_some() && !of_a_list {
                    return Answer::no("release", text!("the list of a release can only add publishers and authorize plugins"));
                }
                match self.engine.root_do(&self.conn, order, digest, origin, &self.log) {
                    Ok(()) => Answer::Done {},
                    Err(NotDone::Changed(shown)) => Answer::Changed { shown: *shown },
                    Err(NotDone::No(e)) => no(e),
                }
            }
            Request::Plugins {} => self.plugins().unwrap_or_else(refused),
            Request::Import { file } => match self.store.import(&self.conn, file, By::Root, crate::clock::unix_now()) {
                Ok(i) => Answer::Imported { digest: i.digest, id: i.id, version: i.version, state: i.state.word().into(), result: i.result },
                Err(e) => refused(e),
            },
            Request::ThrowAway { digest } => self.store.throw_away(&self.conn, digest, By::Root, crate::clock::unix_now()).map_or_else(refused, |()| Answer::Done {}),
            Request::Disable { digest, origin } => self.disable(digest, &origin.cleaned()).map_or_else(refused, |()| Answer::Done {}),
            Request::PanelKey { key, origin } => self.panel_key(key.clone(), &origin.cleaned()).unwrap_or_else(|e| Answer::no("failed", failed(&e.to_string()))),
            Request::Record { before } => match root::list(&locked(&self.conn), *before) {
                Ok(acts) => Answer::Record { acts },
                Err(e) => Answer::no("failed", failed(&e.to_string())),
            },
        }
    }

    fn plugins(&self) -> Result<Answer, Refused> {
        let conn = locked(&self.conn);
        let value = |v: Result<Value, serde_json::Error>| v.map_err(|e| Refused::Failed(e.to_string()));
        let plugins = tables::list(&conn)?.into_iter().map(|r| value(serde_json::to_value(r))).collect::<Result<_, _>>()?;
        let publishers = tables::publishers(&conn)?.list().iter().map(|p| json!({"id": p.id, "name": p.name, "keys": p.keys})).collect();
        let revoked = conn.prepare("SELECT id FROM plugin_publisher_list WHERE known = 0 ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(Answer::Plugins { plugins, publishers, revoked, policy: value(serde_json::to_value(tables::policy(&conn)?))? })
    }

    fn panel_key(&self, key: Option<PanelKey>, origin: &Origin) -> Result<Answer, rusqlite::Error> {
        let key = match key.map(PanelKey::checked).transpose() {
            Ok(key) => key,
            Err(why) => return Ok(Answer::no("form", why)),
        };
        // To take it away is possible also without a log.
        if key.is_some() && !self.log.may_give() {
            return Ok(no(No::Log));
        }
        let (name, line) = match &key {
            Some(k) => (k.name(), text!("The panel has a new key: {id}.", id = k.id())),
            None => ("none".into(), text!("The panel has no key any more.")),
        };
        {
            let conn = locked(&self.conn);
            let tx = crate::acts::begin(&conn)?;
            crate::panel_key::write(&tx, key.as_ref())?;
            root::note(&tx, "panel.key", &name, &line.into(), origin)?;
            tx.commit()?;
        }
        if let Some(what) = Ident::new(if key.is_some() { "panel-key" } else { "panel-key-none" }) {
            self.log.record(&Entry { by: LogBy::Root, ..Entry::default() }, Event::Changed { kind: Subject::Key, what });
        }
        Ok(Answer::Done {})
    }

    fn disable(&self, digest: &str, origin: &Origin) -> Result<(), Refused> {
        let row = tables::find(&locked(&self.conn), digest)?.ok_or(Refused::NotFound)?;
        let name = format!("{} {}", row.id, row.version);
        let line = Line::from(text!("The plugin {name} was switched off. Digest: {digest}", name, digest));
        let foreign = match &origin.sudo {
            Some(sudo) => self.log.foreign(Foreign::default(), ForeignKey::Sudo, sudo),
            None => Foreign::default(),
        };
        acts::disable_now(&self.conn, &self.log, digest, By::Root, foreign, &|tx| root::note(tx, "plugin.stop", &name, &line, origin))
    }
}
