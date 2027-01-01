//! Plugins on the server: how a package comes in, where it lies, whom we
//! believe, what may run, and what an administrator does with it.
//!
//! | File | Holds |
//! |---|---|
//! | [`tables`] | the tables, the version of the database, the lines of the event log |
//! | [`store`] | import by file name, the store by digest, clean-up |
//! | [`look`] | what is in a package: findings, made at the import |
//! | [`acts`] | the dangerous acts: snapshot, do, way back; and switching off |
//! | [`difference`] | what is new against the version in use |
//! | [`run`] | the only way to the files of a plugin; which job used which plugin |
//! | [`build`] | which plugins a build uses, and what it takes from them |
//! | [`api`] | the interface of a plugin: its addresses, recorded results, pages of lists |
//! | [`scan`] | a scanner reads the finished files in its machine; what it says is checked |
//!
//! **Nothing here gives a right by itself.** An import ends in `waiting`, and
//! nothing that waits can run: [`run::Ready`] is made only from an `enabled`
//! row. Enabling, blocking, removing, publishers and the policy are acts that
//! a person approves elsewhere; [`acts`] does them inside the transaction of
//! whoever holds that approval.
//!
//! States: `waiting` → `enabled` ⇄ `disabled`; `blocked`; `removed` (the files
//! are gone, manifest and signatures are kept for ever). Of one id at most one
//! version is enabled. Files that are not what the manifest lists switch the
//! plugin off (`disabled`, why `modified`); only a new import mends that.

pub mod acts;
pub mod api;
pub mod build;
pub mod difference;
pub mod look;
pub mod run;
pub mod scan;
pub mod store;
pub mod tables;

use koval_lang::{text, Lang, Text};
use koval_plugin_format::text::clean_line;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard};

/// Packages that may wait for consent at the same time.
pub const MAX_WAITING: u64 = 4;
/// Their unpacked files together.
pub const MAX_WAITING_BYTES: u64 = 4 << 30;

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes the write lock at the start, so that nobody writes between looking
/// and doing.
pub(crate) fn begin(conn: &Connection) -> Result<Transaction<'_>, rusqlite::Error> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
}

/// Who did it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Core,
    /// `server admin …` on the server itself.
    Root,
    /// The row in `tokens`.
    Person(i64),
}

impl By {
    pub(crate) fn in_the_log(self) -> koval_log::event::By {
        match self {
            By::Core => koval_log::event::By::Core,
            By::Root => koval_log::event::By::Root,
            By::Person(n) => koval_log::event::By::Person(n.max(0) as u64),
        }
    }

    /// As the tables hold it: nothing, 0, or the row (which begins at 1).
    pub(crate) fn number(self) -> Option<i64> {
        match self {
            By::Core => None,
            By::Root => Some(0),
            By::Person(n) => Some(n),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Waiting,
    Enabled,
    Disabled,
    Blocked,
    Removed,
}

impl State {
    pub const ALL: [State; 5] = [State::Waiting, State::Enabled, State::Disabled, State::Blocked, State::Removed];

    pub fn word(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Enabled => "enabled",
            State::Disabled => "disabled",
            State::Blocked => "blocked",
            State::Removed => "removed",
        }
    }

    pub fn of_word(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|w| w.word() == s)
    }
}

/// A sentence for people in both languages: made where the texts are, read
/// where they are not (another process, a stored record).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    pub en: String,
    pub pl: String,
}

impl From<Text> for Said {
    fn from(t: Text) -> Said {
        Said { en: t.english(), pl: t.show(Lang::find("pl").unwrap_or(Lang::ENGLISH)) }
    }
}

/// Why something was not done. Nothing was changed then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "refused", content = "with", rename_all = "snake_case")]
pub enum Refused {
    /// No plugin with this digest, no publisher with this id.
    NotFound,
    /// No plain file with this name in the import folder.
    NoFile,
    /// This package is here already, in this state.
    Known(State),
    /// What was shown is not what is there now.
    Changed,
    /// Not possible for a plugin in this state.
    State(State),
    /// Another import is running.
    Busy,
    TooManyWaiting,
    TooMuchWaiting,
    /// The disk has no room for the package and the reserve.
    NoRoom,
    /// The id belongs to the publisher who had it first.
    OtherPublisher(String),
    /// The plugin wants to send something.
    Sends,
    /// Refused by the checks of the file format.
    Package(Said),
    /// The files in the store are not those of the manifest.
    Modified,
    /// Jobs that use it now.
    InUse(u64),
    /// The policy names it.
    Required,
    /// Signed with a key that is retired or revoked by now.
    Key,
    /// A grant for something that is no action of this plugin or no role.
    Grant(String),
    Policy(String),
    /// A block needs a reason, in one line.
    Reason,
    /// The request does not have the right form.
    Form,
    /// The process that reads the package did not end well.
    Reader,
    /// The sandbox for that process cannot be made.
    NoSandbox,
    /// The server's fault; the text is for its own messages only.
    Failed(String),
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Refused {
        Refused::Failed(format!("database: {e}"))
    }
}

impl From<std::io::Error> for Refused {
    fn from(e: std::io::Error) -> Refused {
        if matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded) {
            return Refused::NoRoom;
        }
        Refused::Failed(format!("plugin store: {e}"))
    }
}

impl From<koval_plugin_format::Error> for Refused {
    fn from(e: koval_plugin_format::Error) -> Refused {
        if e.kind == koval_plugin_format::Kind::Io {
            return Refused::Failed(format!("plugin package: {}", e.text.english()));
        }
        Refused::Package(e.text.into())
    }
}

impl Refused {
    /// One word for programs.
    pub fn word(&self) -> &'static str {
        match self {
            Refused::NotFound => "not_found",
            Refused::NoFile => "no_file",
            Refused::Known(_) => "known",
            Refused::Changed => "changed",
            Refused::State(_) => "state",
            Refused::Busy => "busy",
            Refused::TooManyWaiting => "too_many_waiting",
            Refused::TooMuchWaiting => "too_much_waiting",
            Refused::NoRoom => "no_room",
            Refused::OtherPublisher(_) => "other_publisher",
            Refused::Sends => "sends",
            Refused::Package(_) => "package",
            Refused::Modified => "modified",
            Refused::InUse(_) => "in_use",
            Refused::Required => "required",
            Refused::Key => "key",
            Refused::Grant(_) => "grant",
            Refused::Policy(_) => "policy",
            Refused::Reason => "reason",
            Refused::Form => "form",
            Refused::Reader => "reader",
            Refused::NoSandbox => "no_sandbox",
            Refused::Failed(_) => "failed",
        }
    }

    /// The HTTP status: 409 when the state of the server is the reason.
    pub fn status(&self) -> u16 {
        match self {
            Refused::NotFound | Refused::NoFile => 404,
            Refused::Package(_) | Refused::Sends | Refused::Reader => 422,
            Refused::Grant(_) | Refused::Policy(_) | Refused::Reason | Refused::Form => 400,
            Refused::NoRoom | Refused::NoSandbox => 503,
            Refused::Failed(_) => 500,
            _ => 409,
        }
    }

    pub fn said(&self) -> Said {
        let text = match self {
            Refused::Package(said) => return said.clone(),
            Refused::NotFound => text!("There is no such plugin or publisher."),
            Refused::NoFile => text!("There is no plain file with this name in the import folder of the server."),
            Refused::Known(state) => text!("This package is on the server already. Its state: {state}", state = state.word()),
            Refused::Changed => text!("Something changed since this was shown. Nothing was done; look at it again."),
            Refused::State(State::Waiting) => text!("This plugin still waits for consent."),
            Refused::State(State::Enabled) => text!("This plugin is enabled."),
            Refused::State(State::Disabled) => text!("This plugin is switched off."),
            Refused::State(State::Blocked) => text!("This plugin is blocked."),
            Refused::State(State::Removed) => text!("This plugin was removed. Only its package can bring it back, and only while the keys that signed it are active."),
            Refused::Busy => text!("Another package is being imported. Try again when it is done."),
            Refused::TooManyWaiting => text!("{count} packages wait for consent already. Authorize one or throw one away first.", count = MAX_WAITING),
            Refused::TooMuchWaiting => text!("The packages that wait for consent would take more than {gib} GiB. Authorize one or throw one away first.", gib = MAX_WAITING_BYTES >> 30),
            Refused::NoRoom => text!("The disk of the server has no room for this package. Nothing was kept."),
            Refused::OtherPublisher(owner) => text!("This plugin id belongs to the publisher {owner}. A package of another publisher is no update of it.", owner = clean_line(owner, 64)),
            Refused::Sends => text!("This plugin wants to send something to servers elsewhere. This version of KOVAL cannot supervise that, so it takes no such plugin."),
            Refused::Modified => text!("The files of this plugin on the server are not the ones that were authorized. It is switched off. Import its package again."),
            Refused::InUse(jobs) => text!("{count} jobs use this plugin now.", count = *jobs),
            Refused::Required => text!("The policy names this plugin. Change the policy first."),
            Refused::Key => text!("A key that signed this package is retired or revoked by now."),
            Refused::Grant(what) => text!("Not an action of this plugin, or not a role: {what}", what = clean_line(what, 80)),
            Refused::Policy(what) => text!("The policy names something that is not an enabled plugin of the right kind, or names it twice: {what}", what = clean_line(what, 80)),
            Refused::Reason => text!("A block needs a reason: one line, at most {max} characters.", max = acts::MAX_REASON),
            Refused::Form => text!("The request does not have the right form."),
            Refused::Reader => text!("The package could not be read within the limits of time and memory."),
            Refused::NoSandbox => text!("The server cannot make the sandbox (bwrap) in which it reads packages, and without it it imports nothing. Its administrator: deploy/setup.sh --check"),
            Refused::Failed(_) => text!("The server could not do this. Its own messages say why."),
        };
        text.into()
    }
}

/// Points at which a test ends the process, to see what a crash leaves, or does
/// something in between.
#[inline]
pub(crate) fn step(_name: &str) {
    #[cfg(test)]
    tests::reached(_name);
    #[cfg(test)]
    if std::env::var("KOVAL_TEST_DIE_AT").is_ok_and(|at| at == _name) {
        // SAFETY: ends the process at once, without any destructor.
        unsafe { libc::_exit(77) }
    }
}

#[cfg(test)]
pub(crate) mod tests;
