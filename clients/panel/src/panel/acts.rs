//! Dangerous acts in the panel (docs/frontends.md). The panel asks; a person
//! approves with `koval approve NUMBER`, and the panel sees how it ended. It
//! holds no key of a person, signs nothing for one, and says so.
//!
//! What other programs asked for is told only to a program with a key of its
//! own ([`Panel::signer`]). Without one it is not asked: each such question
//! would be a refusal in the event log.

use super::account::{Busy, Screen};
use super::page::{lang, moment, In, Sheet};
use super::{Inner, Panel, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::client::AskedAct;
use koval_client::lang::Text;
use koval_client::text;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// Between two questions how the acts stand; KOVAL takes one in 2 seconds.
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2500 });
/// Ended acts at the top of the first screen, until this person has looked.
const ENDED: usize = 2;
/// Kept for one session, the newest.
const KEPT: usize = 20;

/// How an act stands, as the server says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Stands {
    Waiting,
    Approved,
    Refused,
    Expired,
    Failed,
    /// The server told of it once and does not any more: over for an hour, or
    /// forgotten. How it ended is not known here.
    Gone,
    /// The number of a link that this panel is not told about.
    Unknown,
    /// The number of a link, and no answer yet.
    Silent,
}

impl Stands {
    fn of(word: &str) -> Stands {
        match word {
            "waiting" => Stands::Waiting,
            "approved" => Stands::Approved,
            "refused" => Stands::Refused,
            "expired" => Stands::Expired,
            "failed" => Stands::Failed,
            _ => Stands::Gone,
        }
    }

    /// Its end is still to come, as far as is known here.
    fn open(self) -> bool {
        matches!(self, Stands::Waiting | Stands::Silent)
    }

    fn word(self) -> (Text, &'static str) {
        match self {
            Stands::Waiting => (text!("WAITS"), "s-queued"),
            Stands::Approved => (text!("done"), "s-done"),
            Stands::Refused => (text!("refused"), "c-dim"),
            Stands::Expired => (text!("too late"), "c-dim"),
            Stands::Failed => (text!("FAILED"), "s-failed"),
            Stands::Gone | Stands::Unknown | Stands::Silent => (text!("not known"), "c-dim"),
        }
    }
}

/// An act that was asked for here, or that a link named.
#[derive(Clone)]
pub(super) struct Wish {
    pub number: String,
    act: String,
    /// What it is about, such as a plugin's name and version.
    about: String,
    /// When it was asked for, by the panel's clock.
    asked: String,
    pub stands: Stands,
    /// From the address of the page: nobody asked for it in this session.
    linked: bool,
    /// Asked for with a key: KOVAL tells such an act only to one, and the others
    /// only without.
    signed: bool,
    /// This person has seen how it ended.
    looked: bool,
}

#[derive(Default)]
pub(super) struct State {
    wishes: Vec<Wish>,
    open: Option<String>,
    /// Computers that work; `None`: not known.
    computers: Option<usize>,
    /// The last question about an act had no answer.
    silent: bool,
}

/// Six digits, as OxiTerm gives them on.
pub(super) fn is_number(n: &str) -> bool {
    n.len() == 6 && n.bytes().all(|b| b.is_ascii_digit())
}

/// What an act does, for people who do not know its name.
fn kind(act: &str) -> Text {
    match act {
        "rights.grant" => text!("give a blocked account its rights back"),
        "admin.lock" => text!("block an administrator"),
        "plugin.authorize" => text!("let a plugin or a publisher in"),
        "plugin.remove" => text!("block or remove a plugin or a publisher"),
        "policy.write" => text!("change the policy"),
        other => Text::verbatim(clean(other, 40)),
    }
}

/// Why an act was not even asked for.
fn not_asked(no: &Refusal, l: In) -> String {
    let why = match no.reason.as_str() {
        "stopped" => text!("You have said that you did not ask for the acts of this panel, so it cannot ask you for a day. koval act ask works."),
        "too_many_waiting" => text!("Three acts of this panel wait for you already. Approve or refuse one first, or wait ten minutes."),
        "too_many_today" => text!("This panel has asked you for twenty acts within a day. koval act ask works."),
        "form" => match &no.text {
            Some(both) => Text::verbatim(clean(l.of(both), 400)),
            None => text!("KOVAL does not take it in this form."),
        },
        _ if no.e.http_status == Some(403) => text!("Your roles do not have this act."),
        _ => Text::verbatim(l.trouble(&no.e)),
    };
    l.say(text!("Nothing was asked for. {why}", why))
}

impl State {
    fn picked(&self) -> Option<&Wish> {
        self.wishes.iter().find(|w| Some(&w.number) == self.open.as_ref())
    }

    /// The act on the screen has ended, and the person sees it.
    pub fn look(&mut self) {
        let open = self.open.clone();
        if let Some(w) = self.wishes.iter_mut().find(|w| Some(&w.number) == open.as_ref()) {
            w.looked |= !w.stands.open();
        }
    }

    /// Wishes whose end is not known yet.
    fn waiting(&self) -> Vec<String> {
        self.wishes.iter().filter(|w| w.stands.open()).map(|w| w.number.clone()).collect()
    }
}

fn row(w: &Wish, l: In) -> Value {
    let (word, class) = w.stands.word();
    json!({"id": w.number, "cells": [{"t": l.say(word), "c": class}, w.number, l.say(kind(&w.act)), {"t": clean(&w.about, 22), "c": "c-dim"}]})
}

/// The lines at the top of the first screen: what waits for this person.
pub(super) fn attention(i: &Inner) -> Patch {
    let l = lang(i);
    let mut rows = Vec::new();
    if i.root.unseen > 0 {
        let said = l.say(text!("! ROOT HAS ACTED on the server past the administrators ({count}). Read it", count = i.root.unseen));
        rows.push(json!({"id": "root", "cells": [{"t": said, "c": "s-failed"}]}));
    }
    // What waits is never left out; KOVAL lets three of a program wait.
    let waits = i.acts.wishes.iter().filter(|w| w.stands == Stands::Waiting);
    let ended: Vec<&Wish> = i.acts.wishes.iter().filter(|w| !w.stands.open() && w.stands != Stands::Unknown && !w.looked).collect();
    for w in waits.chain(ended.iter().take(ENDED).copied()) {
        let (number, what) = (&w.number, kind(&w.act));
        let (said, class) = match w.stands {
            Stands::Waiting => (text!("! {number} WAITS for your approval: {what}", number, what), "s-queued"),
            Stands::Approved => (text!("{number} approved and done: {what}", number, what), "s-done"),
            Stands::Failed => (text!("! {number} FAILED: {what}", number, what), "s-failed"),
            Stands::Refused => (text!("{number} refused: {what}", number, what), "c-dim"),
            Stands::Expired => (text!("{number} too late: {what}", number, what), "c-dim"),
            _ => (text!("? {number} is over, its end is not known here: {what}", number, what), "s-queued"),
        };
        rows.push(json!({"id": number, "cells": [{"t": clean(&l.say(said), 76), "c": class}]}));
    }
    if ended.len() > ENDED {
        let said = l.say(text!("{count} more have ended: Approvals", count = ended.len() - ENDED));
        rows.push(json!({"id": "acts", "cells": [{"t": said, "c": "c-dim"}]}));
    }
    patch! { "att" => rows, "att_note" => if i.asks { l.say(text!("Only koval lists what other programs asked for in your name: koval approve")) } else { String::new() } }
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let l = lang(i);
    match i.acts.picked() {
        None => Sheet {
            table: "acts",
            rows: i.acts.wishes.iter().map(|w| row(w, l)).collect(),
            head: l.say(text!("Dangerous acts that you asked for in this panel")),
            text: if i.acts.wishes.is_empty() { l.say(text!("None since you signed in.")) } else { String::new() },
            note: l.say(text!("An act is dangerous when it gives rights, takes a protection away or destroys something. Any program with your sign-in may ask for one; only you approve it. Only koval lists what other programs asked for in your name: koval approve")),
            can: vec!["server"],
            ..Sheet::default()
        },
        Some(w) => card(w, i, l),
    }
}

/// One act. Its text is not here: KOVAL gives it only to a program with a key.
fn card(w: &Wish, i: &Inner, l: In) -> Sheet {
    let number = &w.number;
    let mut s = Sheet { at: number.clone(), can: vec!["acts"], ..Sheet::default() };
    if w.stands == Stands::Unknown {
        s.head = l.say(text!("Act {number}: this panel cannot show it", number));
        s.text = l.say(text!(
            "You are signed in as {who}. Another program asked for this act, or it is over, or it is not yours: KOVAL does not say which.\n\nDid you ask for something just now? Then look at it on a computer that you have added:",
            who = &i.who
        ));
        s.big = format!("koval approve {number}");
        s.note = l.say(text!("Has somebody sent you this link, and you asked for nothing? Then do nothing. Opening the link has changed nothing."));
        return s;
    }
    if w.stands == Stands::Silent {
        s.head = l.say(text!("Act {number}", number));
        s.bad = l.say(text!("KOVAL does not answer now. How the act stands is not known."));
        s.note = l.say(text!("This screen goes on asking by itself. Opening a link changes nothing."));
        return s;
    }
    let mut lines = vec![l.say(text!("What it does: {what} ({act})", what = kind(&w.act), act = clean(&w.act, 40)))];
    if !w.about.is_empty() {
        lines.push(l.say(text!("About:        {about}", about = &w.about)));
    }
    lines.push(l.say(if w.linked { text!("Asked for:    by this panel, not in this session") } else { text!("Asked for:    here, {when}", when = &w.asked) }));
    let end = match w.stands {
        Stands::Waiting => {
            s.head = l.say(text!("! Act {number}: NOTHING HAS HAPPENED YET", number));
            if i.acts.silent {
                s.bad = l.say(text!("KOVAL does not answer now. How the act stands is not known."));
            } else if i.acts.computers == Some(0) {
                s.bad = l.say(text!("You have added no computer to KOVAL, and without one you cannot approve anything: koval computer add"));
            }
            s.big = format!("koval approve {number}");
            s.note = l.say(text!("koval takes the full text from the server itself, asks for the word in it and for the password of your key, and signs. This panel has no key of yours and signs nothing for you. The act waits 10 minutes, a little longer once you have opened its text. This screen sees the end by itself."));
            text!("Approve or refuse it on a computer that you have added:")
        }
        Stands::Approved => {
            s.head = l.say(text!("Act {number}: approved, and it is done", number));
            text!("You approved it, and KOVAL did it.")
        }
        Stands::Refused => {
            s.head = l.say(text!("Act {number}: refused", number));
            text!("Nothing has happened.")
        }
        Stands::Expired => {
            s.head = l.say(text!("Act {number}: too late", number));
            text!("Its time is over, or the server was restarted. Nothing has happened. If you still want it, ask for it again.")
        }
        Stands::Gone | Stands::Unknown | Stands::Silent => {
            s.head = l.say(text!("? Act {number}: over, and its end is not known here", number));
            text!("KOVAL tells how an act ended for an hour, and that is past. It may have been approved AND DONE. The event log says what happened.")
        }
        Stands::Failed => {
            s.head = l.say(text!("! Act {number}: FAILED", number));
            text!("It was approved, but KOVAL could not do it. Nothing was changed, and it is not tried again. If you still want it, ask for it again.")
        }
    };
    lines.extend([" ".to_string(), l.say(end)]);
    s.text = lines.join("\n");
    s
}

impl Panel {
    /// The list of what was asked for here.
    pub(super) async fn open_acts(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        s.inner.lock().unwrap().acts.open = None;
        if self.open(s, Screen::Acts, "acts").await {
            self.follow(s, self.clone().follow_wishes(s.clone()));
        }
        Patch::new()
    }

    /// One act, by its number: from the list, the first screen, or a link.
    pub(super) async fn open_wish(self: &Arc<Self>, s: &Arc<Session>, number: &str) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            if !i.acts.wishes.iter().any(|w| w.number == number) {
                return Patch::new();
            }
            i.acts.open = Some(number.to_string());
        }
        if self.open(s, Screen::Acts, "acts").await {
            self.follow(s, self.clone().follow_wishes(s.clone()));
        }
        Patch::new()
    }

    /// The number of a link. It is looked up and nothing else: who asked for
    /// it, and whether anything comes of it, is not the link's to say.
    pub(super) async fn note_link(&self, s: &Session, number: &str) {
        let wish = Wish { number: number.into(), act: String::new(), about: String::new(), asked: String::new(), stands: Stands::Silent, linked: true, signed: false, looked: false };
        {
            let mut i = s.inner.lock().unwrap();
            i.acts.wishes.insert(0, wish);
            i.acts.open = Some(number.into());
        }
        self.look_at_wishes(s).await;
    }

    async fn stands(&self, s: &Session, number: &str, signed: bool) -> Result<(String, Stands), Refusal> {
        let token = self.token(s).await?;
        let signer = self.signer(s).filter(|_| signed);
        let (v, _) = self.koval.act(signer.as_deref(), &token, reqwest::Method::GET, &format!("/acts/{number}"), None).await?;
        Ok((v["act"].as_str().unwrap_or("").to_string(), Stands::of(v["status"].as_str().unwrap_or(""))))
    }

    /// Asks how the acts stand that have no end yet. True: something has changed.
    pub(super) async fn look_at_wishes(&self, s: &Session) -> bool {
        let numbers = s.inner.lock().unwrap().acts.waiting();
        let mut changed = false;
        for number in numbers {
            let before = s.inner.lock().unwrap().acts.wishes.iter().find(|w| w.number == number).cloned();
            let Some(before) = before else { continue };
            let mut signed = before.signed;
            let mut got = self.stands(s, &number, signed).await;
            // Nobody knows how the act of a link was asked for.
            if before.stands == Stands::Silent && got.as_ref().is_err_and(|no| no.e.http_status == Some(404)) && self.signer(s).is_some() {
                signed = !signed;
                got = self.stands(s, &number, signed).await;
            }
            let mut i = s.inner.lock().unwrap();
            let (act, new, silent) = match got {
                Ok((act, stands)) => (act, stands, false),
                // Another tab asked a moment ago: no news.
                Err(no) if no.e.http_status == Some(429) => continue,
                Err(no) if no.e.http_status == Some(404) => (before.act, if before.stands == Stands::Silent { Stands::Unknown } else { Stands::Gone }, false),
                Err(_) => (before.act, before.stands, true),
            };
            changed |= new != before.stands || silent != i.acts.silent;
            i.acts.silent = silent;
            if let Some(w) = i.acts.wishes.iter_mut().find(|w| w.number == number) {
                (w.act, w.stands, w.signed) = (act, new, signed);
            }
        }
        changed
    }

    pub(super) async fn follow_wishes(self: Arc<Self>, s: Arc<Session>) {
        let mine = self.ask(&s, |c| c.factors()).await;
        s.inner.lock().unwrap().acts.computers = mine.ok().map(|f| f.factors.iter().filter(|f| f.works && f.kind == "computer").count());
        let mut new = true;
        loop {
            new |= self.look_at_wishes(&s).await;
            let p = if new { self.draw(&s) } else { Patch::new() };
            if new && !self.push(&s, &p).await {
                return;
            }
            new = false;
            if s.inner.lock().unwrap().acts.waiting().is_empty() {
                return self.keep_alive(s).await;
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    pub(super) async fn acts(self: &Arc<Self>, s: &Arc<Session>, action: &str, _state: &HashMap<String, String>) -> Patch {
        match action.strip_prefix("x_pick:") {
            Some(number) => self.open_wish(s, number).await,
            None => Patch::new(),
        }
    }

    /// Asks for a dangerous act and shows where it stands. `about`: its object
    /// in words. Nothing has happened after it.
    pub(super) async fn ask_act(self: &Arc<Self>, s: &Arc<Session>, act: &str, object: &str, values: Value, about: String) -> Patch {
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.asked(s, act, object, values).await
        };
        let (a, signed) = match got {
            Ok(got) => got,
            Err(no) if no.e.http_status == Some(401) => return self.failed(s, &no.e),
            Err(no) => {
                let l = lang(&s.inner.lock().unwrap());
                let said = not_asked(&no, l);
                // Also after the person has left: silence would read as "asked".
                return patch! { "error" => if s.nav() == nav { said } else { format!("{}: {said}", l.say(kind(act))) } };
            }
        };
        {
            let mut i = s.inner.lock().unwrap();
            let asked = moment(&crate::view::stamp(super::now()));
            i.acts.wishes.insert(0, Wish { number: a.number.clone(), act: act.into(), about, asked, stands: Stands::of(&a.status), linked: false, signed, looked: false });
            i.acts.wishes.truncate(KEPT);
        }
        // For whoever has gone elsewhere it waits on the first screen.
        if s.nav() != nav {
            return Patch::new();
        }
        self.open_wish(s, &a.number).await
    }

    async fn asked(&self, s: &Session, act: &str, object: &str, values: Value) -> Result<(AskedAct, bool), Refusal> {
        let token = self.token(s).await?;
        let body = json!({"act": act, "object": object, "values": values});
        let signer = self.signer(s);
        let (v, unwritten) = self.koval.act(signer.as_deref(), &token, reqwest::Method::POST, "/acts", Some(&body)).await?;
        s.inner.lock().unwrap().account.unwritten |= unwritten;
        let a: AskedAct = serde_json::from_value(v).map_err(|_| Refusal::bad())?;
        if is_number(&a.number) { Ok((a, signer.is_some())) } else { Err(Refusal::bad()) }
    }
}

