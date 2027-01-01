//! The acts about plugins: `plugin.authorize`, `plugin.remove` and
//! `policy.write`. What each of them is, shows and does stands in
//! [`crate::plugins::acts`]; here it only meets the engine.

use super::act::{After, Approval, Asked, Asker, DangerousAct, Line, Named, Snapshot, Stop};
use crate::plugins::store::Store;
use crate::plugins::{acts, By, Refused, Said};
use koval_lang::{text, Text};
use koval_log::event::ForeignKey;
use rusqlite::Connection;
use serde_json::Value;
use std::sync::{Arc, Mutex};

pub fn all(store: &Arc<Store>) -> Vec<Box<dyn DangerousAct>> {
    [Kind::Authorize, Kind::Remove, Kind::Policy].into_iter().map(|kind| Box::new(PluginAct { kind, store: store.clone() }) as Box<dyn DangerousAct>).collect()
}

#[derive(Clone, Copy)]
enum Kind {
    /// Consent, on again, other grants, and publishers that are believed.
    Authorize,
    /// Block, remove, revoke a publisher.
    Remove,
    Policy,
}

struct PluginAct {
    kind: Kind,
    store: Arc<Store>,
}

impl From<Said> for Line {
    fn from(s: Said) -> Line {
        Line { en: s.en, pl: s.pl }
    }
}

fn stop(e: Refused) -> Stop {
    match e {
        Refused::Failed(why) => Stop::Failed(why),
        e => Stop::Impossible(e.said().into()),
    }
}

/// For the server's own messages.
fn why(e: Refused) -> String {
    match e {
        Refused::Failed(why) => why,
        e => e.said().en,
    }
}

fn lines(texts: Vec<Text>) -> Vec<Line> {
    texts.into_iter().map(Line::from).collect()
}

impl DangerousAct for PluginAct {
    fn action(&self) -> &'static str {
        match self.kind {
            Kind::Authorize => "plugin.authorize",
            Kind::Remove => "plugin.remove",
            Kind::Policy => "policy.write",
        }
    }

    fn sentence(&self) -> Text {
        match self.kind {
            Kind::Authorize => text!("Allowing a plugin, or believing its publisher, must be approved by you in KOVAL."),
            Kind::Remove => text!("Blocking or removing a plugin, or revoking its publisher, must be approved by you in KOVAL."),
            Kind::Policy => text!("Changing what builds must use must be approved by you in KOVAL."),
        }
    }

    fn form(&self, object: &str, values: &Value) -> Result<(), Line> {
        acts::form(self.action(), object, values).map(drop).map_err(|e| e.said().into())
    }

    fn look(&self, tx: &Connection, asked: &Asked) -> Result<Snapshot, Stop> {
        let act = acts::form(self.action(), &asked.object, &asked.values).map_err(stop)?;
        let facts = acts::state(tx, &act).map_err(stop)?;
        let named = acts::named(&facts);
        Ok(Snapshot {
            name: acts::name(&facts),
            lines: lines(acts::text(&facts)),
            moment: lines(acts::moment(tx, &facts).map_err(stop)?),
            named: Named { plugin: named.plugin, words: named.publisher.map(|p| (ForeignKey::Publisher, p)).into_iter().collect(), ..Named::default() },
            facts,
        })
    }

    fn apply(&self, tx: &Connection, approval: &Approval) -> Result<After, String> {
        let asked = approval.asked;
        let act = acts::form(self.action(), &asked.object, &asked.values).map_err(why)?;
        let by = match asked.by {
            Asker::Person(id) => By::Person(id),
            Asker::Root => By::Root,
        };
        let after = acts::apply(tx, &act, approval.facts, by, crate::clock::unix_now()).map_err(why)?;
        let jobs = after.at_once;
        let at_once = move |conn: &Connection| {
            if let Err(e) = acts::stop_jobs(conn, &jobs) {
                tracing::error!("plugins: {}", why(e));
            }
        };
        Ok(After { at_once: Some(Box::new(at_once)), later: after.later })
    }

    fn later(&self, conn: &Mutex<Connection>, work: &Value) -> Result<(), String> {
        acts::later(conn, &self.store, work).map_err(why)
    }
}
