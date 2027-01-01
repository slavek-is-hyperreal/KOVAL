//! `koval admin notices`: what an administrator has not looked at yet, and how
//! they are told (`docs/notices.md`). Dangerous acts are named after every
//! command until this person has read about them here.

use crate::render::{Output, Painter, Renderer};
use clap::Subcommand;
use koval_client::client::{ChosenNotice, NoticeChoices, UnseenNotices};
use koval_client::error::KovalError;
use koval_client::text::one_line;
use koval_client::{tr, word, ApiClient};
use serde_json::Value;
use std::io::IsTerminal as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// How many acts the server's last answer spoke of.
pub static UNSEEN: LazyLock<Arc<AtomicU64>> = LazyLock::new(Default::default);

#[derive(Subcommand, Debug)]
pub enum NoticeCommand {
    /// How you are told, reason by reason
    Settings,
    /// Another way for one reason, only for yourself. Less of a reason that is told at once at first asks for a dangerous act, which you approve
    Set {
        /// Its name in `koval admin notices settings`
        reason: String,
        /// now, daily, panel or never
        way: String,
    },
}

/// `plain` signs nothing: more notices need no open part, and one that is open
/// for reading only would refuse them.
pub fn run(api: &ApiClient, plain: &ApiClient, command: Option<NoticeCommand>, r: &Renderer) -> Result<Option<Output>, KovalError> {
    match command {
        None => {
            let read = api.notices()?;
            let (acts, notices): (Vec<i64>, Vec<(i64, i64)>) = (read.acts.iter().map(|a| a.id).collect(), read.notices.iter().map(|n| (n.id, n.count)).collect());
            let out = Output::Notices(Box::new(read));
            // A program that reads it has shown it to nobody.
            if r.mode.json || !std::io::stdout().is_terminal() {
                return Ok(Some(out));
            }
            r.emit(&out);
            seen(api, &acts, &notices, r);
            Ok(None)
        }
        Some(NoticeCommand::Settings) => api.notice_choices().map(|c| Some(Output::NoticeChoices(c))),
        Some(NoticeCommand::Set { reason, way }) => Ok(Some(match plain.choose_notice(&reason, &way)? {
            ChosenNotice::Done => Output::NoticeSet { reason, way },
            ChosenNotice::Ask(a) => Output::ActAsked(api.ask_act(&a.act, &a.object, &a.values)?),
        })),
    }
}

fn seen(api: &ApiClient, acts: &[i64], notices: &[(i64, i64)], r: &Renderer) {
    if acts.is_empty() && notices.is_empty() {
        return;
    }
    match api.notices_seen(acts, notices) {
        Ok(Some(left)) => UNSEEN.store(left, Ordering::Relaxed),
        Ok(None) => {
            eprintln!("{} {}", r.painter().yellow(word!("Note:")), tr!("this is shown again until you read it with the administrator's part open: koval unlock, then koval admin notices. So nobody who only has your sign-in can hide it from you."));
            // Said just now.
            UNSEEN.store(0, Ordering::Relaxed);
        }
        // It goes on being told, and here is why.
        Err(e) => eprintln!("{} {}", r.painter().yellow(word!("Note:")), tr!("the server could not be told that you have seen this, so it is shown again: {why}", why = e.message_text()))
    }
}

/// After a command, for people, on stderr.
pub fn warn(r: &Renderer) {
    let count = UNSEEN.load(Ordering::Relaxed);
    if count > 0 && !r.mode.json {
        eprintln!("{} {}", r.painter().yellow(word!("Note:")), tr!("dangerous acts were done that you have not looked at yet ({count}): koval admin notices", count));
    }
}

/// The text in the person's language.
fn own(text: &Value) -> String {
    let lang = if koval_client::lang::current().code() == "pl" { "pl" } else { "en" };
    one_line(text[lang].as_str().unwrap_or(""))
}

pub fn unseen_human(u: &UnseenNotices, p: Painter) -> String {
    if u.acts.is_empty() && u.notices.is_empty() {
        return tr!("There is nothing that you have not looked at.\n");
    }
    let mut out = String::new();
    for a in &u.acts {
        let (at, act, name) = (one_line(&a.at), one_line(&a.act), one_line(&a.name));
        let head = if a.mine { tr!("{at}  {act}  {name}, approved in YOUR name", at, act, name) } else { tr!("{at}  {act}  {name}, approved by account {by}", at, act, name, by = a.by) };
        out += &format!("{}\n", p.red(&head));
        let text = if koval_client::lang::current().code() == "pl" { &a.text.pl } else { &a.text.en };
        for line in text.split('\n').filter(|l| !l.trim().is_empty()) {
            out += &format!("    {}\n", one_line(line));
        }
    }
    let more = u.unseen_acts.saturating_sub(u.acts.len() as u64);
    if more > 0 {
        out += &tr!("And {more} more acts: type it again.\n", more);
    }
    for n in &u.notices {
        out += &format!("{}  {}: {}\n", one_line(&n.last_at), own(&n.text), n.count);
        for l in &n.lines {
            out += &format!("    {}\n", own(l));
        }
        let more = n.count - n.lines.len() as i64;
        if more > 0 && n.reason != "refused" {
            out += &format!("    {}\n", tr!("and {more} more", more));
        }
        if n.reason == "access" {
            out += &format!("    {}\n", tr!("Who it is, and the line for the role file: koval admin access requests"));
        }
    }
    out
}

pub fn choices_human(c: &NoticeChoices, p: Painter) -> String {
    let rows = c.choices.iter().map(|c| vec![one_line(&c.reason), one_line(&c.way), own(&c.text), if c.way == c.first { String::new() } else { tr!("at first: {way}", way = one_line(&c.first)) }]).collect();
    let mut out = crate::render::table(&[word!("REASON"), word!("WAY"), word!("WHAT"), word!("NOTE")], rows, &[0, 0, 60, 0], p, |_, c| c.to_string());
    out += &match (&c.address, c.mail_server) {
        (_, false) => tr!("The server sends no mail: all of it stands only here and in the panel.\n"),
        (Some(a), true) => tr!("Your mail goes to {address}, as your identity provider says.\n", address = one_line(a)),
        (None, true) => tr!("Your identity provider vouches for no address of yours: mail goes to the common mailbox of the administrators.\n"),
    };
    out + &tr!("Ways: now, daily, panel, never. Another one: koval admin notices set REASON WAY\n")
}
