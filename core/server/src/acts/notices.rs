//! `notice.lower`: a person gets less, or later, of a reason that is told at
//! once at first (`crate::notices`). Only for oneself: nobody silences another
//! one, root neither.

use super::act::{After, Approval, Asked, Asker, DangerousAct, Line, Named, Snapshot, Stop};
use crate::notices::{self, Choice, Reason};
use crate::rolemap::Scope;
use koval_lang::{text, Text};
use koval_log::event::Ident;
use rusqlite::Connection;
use serde_json::{json, Value};

pub struct NoticeLower;

fn read(object: &str, values: &Value) -> Option<(&'static Reason, Choice)> {
    let reason = notices::find(object).filter(|r| r.is_at_once())?;
    let way = values.as_object().filter(|v| v.len() == 1)?.get("way")?.as_str()?;
    Some((reason, Choice::of(reason, way)?))
}

impl DangerousAct for NoticeLower {
    fn action(&self) -> &'static str {
        "notice.lower"
    }

    fn scope(&self) -> Scope {
        Scope::Own
    }

    fn sentence(&self) -> Text {
        text!("Getting fewer notices must be approved by you in KOVAL.")
    }

    fn form(&self, object: &str, values: &Value) -> Result<(), Line> {
        read(object, values).map(drop).ok_or_else(|| text!("The object must be a reason that is told at once at first, and the values {example}.", example = r#"{"way": "daily"}"#).into())
    }

    fn look(&self, tx: &Connection, asked: &Asked) -> Result<Snapshot, Stop> {
        let (reason, new) = read(&asked.object, &asked.values).ok_or_else(|| Stop::Failed("not the form that was checked".into()))?;
        let Asker::Person(person) = asked.by else {
            return Err(Stop::Impossible(text!("Each administrator sets only their own notices. Root sets the mail server as a whole.").into()));
        };
        let old = notices::choice(tx, person, reason)?;
        if !notices::lowers(reason, old, new) {
            return Err(Stop::Impossible(text!("That is not less than you get now: set it in the ordinary way.").into()));
        }
        let lines = vec![
            text!("YOU are told less, or later, of this: {reason}.", reason = reason.text()).into(),
            text!("Until now: {old}. From now on: {new}.", old = old.text(), new = new.text()).into(),
            text!("It is of what shows an attack. Whoever has your sign-in would want just this, so that you do not notice.").into(),
            text!("The event log keeps everything, and dangerous acts go on being shown at the start of the panel and by koval.").into(),
            text!("Way back: koval admin notices set {reason} {old}", reason = reason.word, old = old.word()).into(),
        ];
        Ok(Snapshot {
            facts: json!({"person": person, "reason": reason.word, "from": old.word(), "to": new.word()}),
            name: format!("notice {}", reason.word),
            lines,
            moment: Vec::new(),
            named: Named { object: Ident::new(reason.word), target: u64::try_from(person).ok(), ..Named::default() },
        })
    }

    fn apply(&self, tx: &Connection, approval: &Approval) -> Result<After, String> {
        let (reason, new) = read(&approval.asked.object, &approval.asked.values).ok_or("no reason")?;
        let Asker::Person(person) = approval.asked.by else { return Err("not a person's".into()) };
        let old = Choice::of(reason, approval.facts["from"].as_str().unwrap_or_default()).ok_or("no way")?;
        notices::write(tx, person, reason, old, new).map_err(|e| e.to_string())?;
        Ok(After::default())
    }
}
