//! What a dangerous act has to say about itself, and what the core and the
//! factor tell it. An act decides nothing about approval; the engine
//! ([`super::engine`]) knows nothing about plugins, accounts or keys.

use crate::rolemap::Scope;
use koval_lang::{Lang, Text};
use koval_log::event::{Factor, ForeignKey, Ident, Plugin};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Mutex;
use zeroize::Zeroizing;

/// What somebody asked for, as it was asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    /// The row of the person who asked. Only the same person approves.
    pub by: i64,
    pub object: String,
    pub values: Value,
}

/// Why no text can be made, or nothing done.
#[derive(Debug)]
pub enum Stop {
    /// The act is not possible now. The person reads why; the program that
    /// asked learns nothing of it, and the wish goes on waiting.
    Impossible(Line),
    /// The database failed.
    Failed(String),
}

impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Stop {
        Stop::Failed(e.to_string())
    }
}

/// Secrets the person typed beside the word (a plugin's). Never in a wish, a
/// snapshot, a text or a log.
pub type Secrets = BTreeMap<String, Zeroizing<String>>;

/// An approved act, for [`DangerousAct::apply`].
pub struct Approval<'a> {
    pub asked: &'a Asked,
    /// The snapshot's facts, equal to those the person has read.
    pub facts: &'a Value,
    pub factor: Factor,
    pub secrets: &'a Secrets,
}

/// Something done under the same lock of the database, right after the commit.
/// It is lost with the process: only for what lives in the process.
pub type AtOnce = Box<dyn FnOnce(&Connection) + Send>;

/// What is left to do after the commit.
#[derive(Default)]
pub struct After {
    pub at_once: Option<AtOnce>,
    /// Stored in the same transaction and given to [`DangerousAct::later`]
    /// until that succeeds, also after a restart: the files of a purge.
    pub later: Option<Value>,
}

/// How the log names the object of an act.
#[derive(Debug, Clone, Default)]
pub struct Named {
    /// What has a name the core knows, such as the id of a signing key.
    pub object: Option<Ident>,
    /// An account or another number of the database.
    pub target: Option<u64>,
    pub plugin: Option<Plugin>,
    /// Words of strangers, such as a publisher's name; masked by the log.
    pub words: Vec<(ForeignKey, String)>,
    /// How many things, for a list: the files of a purge.
    pub count: Option<u64>,
}

/// One paragraph in both languages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub en: String,
    pub pl: String,
}

impl From<Text> for Line {
    fn from(t: Text) -> Line {
        Line { en: t.english(), pl: t.show(Lang::find("pl").unwrap_or(Lang::ENGLISH)) }
    }
}

/// What an act finds when it looks at the database.
pub struct Snapshot {
    /// Everything the text is made from. Nothing in it may change by itself
    /// (times, counters of others), or no text would hold.
    pub facts: Value,
    /// The name with its version, in letters any keyboard has, the same in
    /// both languages: `doctor 0.1.0`, `policy`. Never a name a stranger chose
    /// freely. The engine adds four characters of the digest.
    pub name: String,
    /// What will happen, to what, and what cannot be undone. Made from `facts`
    /// alone; words of strangers go through [`quoted`].
    pub lines: Vec<Line>,
    /// Shown too, but no difference when it changes: how many jobs stop now,
    /// and whatever the one an act is against can change at will.
    pub moment: Vec<Line>,
    pub named: Named,
}

/// One dangerous action of the table (`rolemap::ACTIONS`).
///
/// [`Self::form`] has no database, so asking looks nothing up.
pub trait DangerousAct: Send + Sync {
    /// Its name in the table of actions, where it is marked dangerous.
    fn action(&self) -> &'static str;

    /// The scope of the action the person's roles must have.
    fn scope(&self) -> Scope {
        Scope::All
    }

    /// Whether a phone code may confirm it; not so for `factor.enrol`.
    fn by_phone(&self) -> bool {
        true
    }

    /// The fixed sentence a program gets for this kind of act.
    fn sentence(&self) -> Text;

    /// Whether object and values have the right form. Says only what is wrong
    /// with the form. An act that needs a secret refuses it here by name: it
    /// is typed later ([`Approval::secrets`]).
    fn form(&self, object: &str, values: &Value) -> Result<(), Line>;

    /// The snapshot; made again before the act is done, and on any difference
    /// but [`Snapshot::moment`] nothing is done.
    fn look(&self, tx: &Connection, asked: &Asked) -> Result<Snapshot, Stop>;

    /// The change itself, inside the engine's transaction: no `BEGIN`, no
    /// `COMMIT`, nothing outside the database. On an error all of it is taken
    /// back and the wish is `failed`.
    fn apply(&self, tx: &Connection, approval: &Approval) -> Result<After, String>;

    /// Finishes [`After::later`]. It may have been done in part, or wholly,
    /// before; called without the lock, repeated at every start until `Ok`.
    fn later(&self, _conn: &Mutex<Connection>, _work: &Value) -> Result<(), String> {
        Ok(())
    }
}

/// A stranger's words for a text: on one line, in quotation marks, without
/// what hides, turns or covers what stands around them. Nothing is cut.
pub fn quoted(words: &str) -> String {
    let (mut clean, mut marks, mut turns) = (String::new(), 0, false);
    for c in words.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !crate::passes::invisible(*c)) {
        // Two accents are writing; a pile of them reaches into other lines.
        marks = if is_mark(c) { marks + 1 } else { 0 };
        if marks <= 2 {
            clean.push(if c == '"' { '\'' } else { c });
        }
        turns |= is_right_to_left(c);
    }
    // First strong isolate and its end (Unicode Standard Annex 9, 2.6): letters
    // written from the right keep their order inside and change none outside.
    if turns {
        clean = format!("\u{2068}{clean}\u{2069}");
    }
    format!("\"{clean}\"")
}

/// The blocks "Combining Diacritical Marks" and their supplements.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// The blocks of scripts that are written from the right.
fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}
