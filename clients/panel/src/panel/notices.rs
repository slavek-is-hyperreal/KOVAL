//! What this administrator has not looked at yet, and how they are told of it
//! (docs/notices.md). All of it is one text in pages; only what stood on the
//! page to its end is told to KOVAL as seen, each notice with the number it
//! counted there, and only when the person says so.

use super::account::{Busy, Screen};
use super::acts::kind;
use super::page::{lang, moment, whole, In, Pages, Sheet, LINES};
use super::{By, Inner, Panel, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::client::{ActToAsk, NoticeChoice, NoticeChoices, UnseenNotices};
use koval_client::lang::Text;
use koval_client::text;
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default, Clone, PartialEq)]
enum Look {
    #[default]
    Unseen,
    /// Every reason, and how this person is told.
    Ways,
    /// One reason.
    One(String),
}

#[derive(Default)]
pub(super) struct State {
    /// This person has notices.
    pub may: bool,
    /// Dangerous acts that they have not looked at, as the server's newest answer says.
    pub unseen: u64,
    look: Look,
    loading: bool,
    problem: Option<String>,
    read: Option<UnseenNotices>,
    pages: Pages,
    /// KOVAL did not say what there is beside what stands here.
    unsure: bool,
    /// Acts, then notices: whether the page can show it at all.
    shows: Vec<bool>,
    /// Another one with each text, so that a press belongs to its own.
    text: u64,
    /// KOVAL wants the administrator's part open before it puts anything away.
    part: bool,
    choices: Option<NoticeChoices>,
    said: Option<Text>,
}

impl In {
    /// A text of KOVAL in both languages.
    fn own(self, v: &Value) -> &str {
        v[if self.polish() { "pl" } else { "en" }].as_str().unwrap_or("")
    }

    /// What to do when only the open part puts something away.
    pub(super) fn needs_part(self, i: &Inner, command: &str) -> String {
        self.say(if i.approve.server.is_some() {
            text!("NOT put away: you have a second factor here, and a sign-in alone cannot hide this from you. Type a code from your phone, open the administrator's part and press again. Or on your computer: koval unlock, then {command}", command)
        } else {
            text!("NOT put away: you have a second factor here, and a sign-in alone cannot hide this from you. On your computer: koval unlock, then {command}", command)
        })
    }
}

/// Each entry as it is read, and whether the page can show it.
fn entries(read: &UnseenNotices, l: In) -> Vec<(String, bool)> {
    let shown = |head: String, body: String| match whole(&body) {
        _ if body.trim().is_empty() => (head, true),
        Some(body) => (format!("{head}\n{body}"), true),
        None => (format!("{head}\n{}", l.say(text!("! The text holds signs that this panel cannot show, so nothing of it is shown and it stays here. Look at it with: koval admin notices"))), false),
    };
    let acts = read.acts.iter().map(|a| {
        let head = l.say(text!("! {when}  DANGEROUS ACT: {what}: {name}", when = moment(&a.at), what = kind(&a.act), name = clean(&a.name, 80)));
        let factor = match a.factor.as_str() {
            "phone" => text!("phone code"),
            "computer" => text!("computer"),
            other => Text::verbatim(clean(other, 20)),
        };
        let who = if a.mine { text!("Approved in YOUR name with: {factor}. Was it not you? Then somebody else is signed in as you.", factor) } else { text!("Approved by account {by} with: {factor}.", by = a.by, factor) };
        shown(format!("{head}\n{}", l.say(who)), l.of(&a.text).to_string())
    });
    let notices = read.notices.iter().map(|n| {
        let head = l.say(text!("{when}  {what}: {count}", when = moment(&n.last_at), what = clean(l.own(&n.text), 100), count = n.count));
        let mut lines: Vec<String> = n.lines.iter().map(|x| format!("- {}", l.own(x))).collect();
        let more = n.count - n.lines.len() as i64;
        // Refused sign-ins are counted in one line.
        if more > 0 && n.reason != "refused" {
            lines.push(l.say(text!("- and {count} more", count = more)));
        }
        shown(head, lines.join("\n"))
    });
    acts.chain(notices).collect()
}

impl State {
    /// The text from its beginning, also in another language.
    pub fn again(&mut self, l: In) {
        let all = self.read.as_ref().map(|r| entries(r, l)).unwrap_or_default();
        self.shows = all.iter().map(|e| e.1).collect();
        self.pages = Pages::of(&all.into_iter().map(|e| e.0).collect::<Vec<_>>(), LINES - 1);
        self.text += 1;
    }

    fn at(&self) -> String {
        format!("{} {}", self.text, self.pages.seen())
    }

    /// The entries that stood on the page to their end.
    fn seen(&self) -> Vec<usize> {
        self.pages.ended().into_iter().filter(|n| self.shows.get(*n) == Some(&true)).collect()
    }
}

/// The ways of the server in a word, and whole.
fn way(word: &str) -> (Text, Text) {
    match word {
        "now" => (text!("at once"), text!("at once, by mail")),
        "daily" => (text!("daily"), text!("in the daily summary")),
        "panel" => (text!("only here"), text!("no mail: only in the panel and in koval")),
        "never" => (text!("never"), text!("never; the event log keeps it all the same")),
        "invited" => (text!("at once, mine"), text!("my own invitations at once, the others daily")),
        other => (Text::verbatim(clean(other, 14)), Text::verbatim(clean(other, 40))),
    }
}

fn ways_of(c: &NoticeChoice) -> Vec<&'static str> {
    let mut all = vec!["now", "daily", "panel", "never"];
    if c.first == "invited" {
        all.insert(1, "invited");
    }
    all
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, n) = (lang(i), &i.notices);
    let mut s = Sheet { can: vec![if n.look == Look::Unseen { "server" } else { "notices" }], ..Sheet::default() };
    if n.loading {
        s.head = l.say(text!("Loading..."));
        return s;
    }
    if let Some(why) = &n.problem {
        s.bad = why.clone();
        s.can.push("refresh");
        return s;
    }
    match &n.look {
        Look::Unseen => unseen(&mut s, i, l),
        Look::Ways => ways(&mut s, n, l),
        Look::One(reason) => {
            let Some(c) = n.choices.iter().flat_map(|c| &c.choices).find(|c| &c.reason == reason) else { return s };
            s.can = vec!["back"];
            s.head = l.say(text!("{what}: how do you want to be told?", what = clean(l.own(&c.text), 60)));
            s.table = "ways";
            s.rows = ways_of(c)
                .into_iter()
                .map(|w| {
                    let ((word, what), now) = (way(w), w == c.way);
                    let what = if now { text!("NOW: {what}", what) } else { what };
                    json!({"id": format!("{reason}={w}"), "cells": [{"t": l.say(word), "c": if now { "s-done" } else { "c-txt" }}, {"t": l.say(what), "c": if now { "s-done" } else { "c-dim" }}]})
                })
                .collect();
            s.note = l.say(if c.at_once {
                text!("Press the way you want. More counts at once. LESS of this, or later, is a dangerous act: the panel only asks for it, and nothing changes before you approve it. Else whoever has your sign-in would first of all make you deaf.")
            } else {
                text!("Press the way you want; it counts at once, and for you alone.")
            });
        }
    }
    s
}

fn unseen(s: &mut Sheet, i: &Inner, l: In) {
    let n = &i.notices;
    let Some(read) = &n.read else { return };
    if n.unsure {
        s.bad = l.say(text!("What you had read is put away. KOVAL did NOT answer what else there is; unread dangerous acts: {count}. Press Refresh in a minute.", count = read.unseen_acts));
        s.can.push("refresh");
        return;
    }
    if n.shows.is_empty() {
        s.head = l.say(text!("There is nothing that you have not looked at."));
        s.note = l.say(text!("Here stands what an administrator should know of: dangerous acts of everybody, changed second factors, trouble of the server. It stays until you have read it, also with all mail switched off."));
        s.can.push("ways");
        return;
    }
    s.head = l.say(text!("What you have not looked at"));
    if read.unseen_acts > 0 {
        s.bad = l.say(text!("! Dangerous acts among it: {count}", count = read.unseen_acts));
    }
    if n.part && i.approve.part.is_none() {
        s.note = l.needs_part(i, "koval admin notices");
        s.can.push("refresh");
        if i.approve.server.is_some() {
            s.can.extend(["f_code", "open"]);
        }
        return;
    }
    s.text = n.pages.text();
    s.at = n.at();
    n.pages.buttons(&mut s.can);
    let seen = n.seen().len();
    if seen > 0 {
        s.can.push("seen");
    }
    let asked = i.access.may && read.notices.iter().any(|n| n.reason == "access");
    if asked {
        s.can.push("access");
    }
    // There is room for one of them beside the others.
    if !asked && !s.can.contains(&"prev") {
        s.can.push("ways");
    }
    let mut note = vec![n.pages.note(l), l.say(text!("Read to the end so far: {count} of {all}. Only that is put away.", count = seen, all = n.shows.len()))];
    if read.unseen_acts > read.acts.len() as u64 || read.notices.len() >= 100 {
        note.push(l.say(text!("More comes after these.")));
    }
    note.retain(|x| !x.is_empty());
    s.note = note.join("  ");
}

fn ways(s: &mut Sheet, n: &State, l: In) {
    let Some(c) = &n.choices else { return };
    s.table = "choices";
    s.head = l.say(n.said.clone().unwrap_or_else(|| text!("How you are told, reason by reason. Press one to change it")));
    s.rows = c.choices.iter().map(|c| json!({"id": c.reason, "cells": [{"t": l.say(way(&c.way).0), "c": if c.way == "never" { "c-dim" } else { "s-done" }}, clean(l.own(&c.text), 58)]})).collect();
    s.note = l.say(match (&c.address, c.mail_server) {
        (_, false) => text!("This server sends NO MAIL: nobody has set a mail server, so all of it stands only here and in koval."),
        (Some(a), true) => text!("Your mail goes to {address}, as your identity provider says.", address = clean(a, 100)),
        (None, true) => text!("Your identity provider vouches for NO ADDRESS of yours: your mail goes to the common mailbox of the administrators, if the server has one."),
    });
}

impl Panel {
    /// Goes to the screen at `look` and asks KOVAL anew.
    async fn notices_at(self: &Arc<Self>, s: &Arc<Session>, look: Look, said: Option<Text>) -> Patch {
        {
            let n = &mut s.inner.lock().unwrap().notices;
            *n = State { may: n.may, unseen: n.unseen, text: n.text, look: look.clone(), loading: true, said, ..State::default() };
        }
        if !self.open(s, Screen::Notices, "notices").await {
            return Patch::new();
        }
        let nav = s.nav();
        let path = if look == Look::Unseen { "/notices" } else { "/notices/choices" };
        let got = self.act(s, By::Administrator, Method::GET, path, None).await;
        if s.nav() != nav {
            return Patch::new();
        }
        if let Err(no) = &got {
            if no.e.http_status == Some(401) {
                return self.failed(s, &no.e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            let n = &mut i.notices;
            n.loading = false;
            let taken = got.and_then(|(v, _)| {
                if look == Look::Unseen { n.read = Some(serde_json::from_value(v).map_err(|_| Refusal::bad())?) } else { n.choices = Some(serde_json::from_value(v).map_err(|_| Refusal::bad())?) }
                Ok(())
            });
            if let Err(no) = taken {
                n.problem = Some(l.why(&no));
            }
            if let Some(read) = &n.read {
                n.unseen = read.unseen_acts;
            }
            n.again(l);
        }
        self.draw(s)
    }

    pub(super) async fn open_notices(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        self.notices_at(s, Look::Unseen, None).await
    }

    pub(super) async fn notices(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let given = |k: &str| typed.get(k).map_or("", |v| v.trim());
        let look = s.inner.lock().unwrap().notices.look.clone();
        match (action, &look) {
            ("x_refresh", Look::Unseen) => self.open_notices(s).await,
            ("x_refresh" | "x_ways", _) => self.notices_at(s, Look::Ways, None).await,
            ("x_open", Look::Unseen) => self.open_part(s, given("x_code")).await,
            ("x_seen", Look::Unseen) => self.notices_seen(s, given("x_at")).await,
            ("x_next" | "x_prev", Look::Unseen) => {
                s.inner.lock().unwrap().notices.pages.turn(action == "x_next");
                self.draw(s)
            }
            ("x_back", Look::One(_)) => {
                s.inner.lock().unwrap().notices.look = Look::Ways;
                self.draw(s)
            }
            (a, Look::Ways) => {
                let Some(reason) = a.strip_prefix("x_pick:") else { return Patch::new() };
                {
                    let n = &mut s.inner.lock().unwrap().notices;
                    if !n.choices.iter().flat_map(|c| &c.choices).any(|c| c.reason == reason) {
                        return Patch::new();
                    }
                    (n.look, n.said) = (Look::One(reason.into()), None);
                }
                self.draw(s)
            }
            (a, Look::One(reason)) => match a.strip_prefix("x_set:").and_then(|r| r.split_once('=')) {
                // A row of an older picture was about another reason.
                Some((of, word)) if of == reason => self.choose(s, reason, word).await,
                _ => Patch::new(),
            },
            _ => Patch::new(),
        }
    }

    /// `at`: the text and how far it was read when the button was pressed.
    async fn notices_seen(self: &Arc<Self>, s: &Arc<Session>, at: &str) -> Patch {
        let body = {
            let i = s.inner.lock().unwrap();
            let n = &i.notices;
            let Some(read) = n.read.as_ref().filter(|_| n.at() == at) else { return Patch::new() };
            let (mut acts, mut notices) = (Vec::new(), Vec::new());
            for k in n.seen() {
                match (read.acts.get(k), k.checked_sub(read.acts.len()).and_then(|k| read.notices.get(k))) {
                    (Some(a), _) => acts.push(a.id),
                    (None, Some(x)) => notices.push(json!({"id": x.id, "count": x.count})),
                    (None, None) => {}
                }
            }
            if acts.is_empty() && notices.is_empty() {
                return Patch::new();
            }
            json!({"acts": acts, "notices": notices})
        };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            // Never with the panel's own key: that is a place and no open part.
            self.act(s, By::Administrator, Method::POST, "/notices/seen", Some(&body)).await
        };
        if s.nav() != nav {
            // It goes on being told, so nothing is hidden by silence.
            return Patch::new();
        }
        match got {
            Ok((v, _)) => self.put_away(s, v["unseen_acts"].as_u64().unwrap_or(0)).await,
            Err(no) if matches!(no.reason.as_str(), "part" | "read_only") => {
                s.inner.lock().unwrap().notices.part = true;
                self.draw(s)
            }
            Err(no) if no.e.http_status == Some(401) => self.failed(s, &no.e),
            Err(no) => {
                let l = lang(&s.inner.lock().unwrap());
                patch! { "error" => l.say(text!("Not put away: {why}", why = l.why(&no))) }
            }
        }
    }

    /// What KOVAL has put away is not called an error, whatever comes of the next
    /// question: what else there is, what has come since, a notice that has grown.
    async fn put_away(self: &Arc<Self>, s: &Arc<Session>, left: u64) -> Patch {
        let nav = s.nav();
        let new = self.act(s, By::Administrator, Method::GET, "/notices", None).await;
        if s.nav() != nav {
            return Patch::new();
        }
        if let Err(no) = &new {
            if no.e.http_status == Some(401) {
                return self.failed(s, &no.e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            let n = &mut i.notices;
            match new.ok().and_then(|(v, _)| serde_json::from_value::<UnseenNotices>(v).ok()) {
                Some(new) => n.read = Some(new),
                None => (n.unsure, n.read) = (true, Some(UnseenNotices { unseen_acts: left, acts: vec![], notices: vec![] })),
            }
            n.unseen = n.read.as_ref().map_or(left, |r| r.unseen_acts);
            n.again(l);
        }
        self.draw(s)
    }

    /// Another way for one reason. Less of one that is told at once KOVAL does
    /// not take from here: then the panel asks for the act.
    async fn choose(self: &Arc<Self>, s: &Arc<Session>, reason: &str, word: &str) -> Patch {
        let (l, what) = {
            let i = s.inner.lock().unwrap();
            let Some(c) = i.notices.choices.iter().flat_map(|c| &c.choices).find(|c| c.reason == reason) else { return Patch::new() };
            if !ways_of(c).contains(&word) || c.way == word {
                return Patch::new();
            }
            (lang(&i), clean(lang(&i).own(&c.text), 60))
        };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.act(s, By::Administrator, Method::POST, "/notices/choices", Some(&json!({"reason": reason, "way": word}))).await
        };
        let here = s.nav() == nav;
        match got {
            Ok(_) if here => {
                {
                    // Not asked again: KOVAL counts requests by the minute.
                    let n = &mut s.inner.lock().unwrap().notices;
                    if let Some(c) = n.choices.iter_mut().flat_map(|c| &mut c.choices).find(|c| c.reason == reason) {
                        c.way = word.into();
                    }
                    (n.look, n.said) = (Look::Ways, Some(text!("Changed: {what}: {how}", what, how = way(word).0)));
                }
                self.draw(s)
            }
            Ok(_) => Patch::new(),
            Err(no) if no.e.http_status == Some(401) => self.failed(s, &no.e),
            Err(no) if here && no.reason == "notice_lower" => match serde_json::from_value::<ActToAsk>(no.body["ask"].clone()) {
                Ok(a) => self.ask_act(s, &a.act, &a.object, a.values, format!("{what}: {}", l.say(way(word).0))).await,
                Err(_) => patch! { "error" => l.trouble(&Refusal::bad().e) },
            },
            Err(no) => {
                let why = if no.reason == "notice_lower" { l.say(text!("this takes your approval; press it again and stay on the screen")) } else { l.why(&no) };
                patch! { "error" => l.say(text!("{what}: your notices were NOT changed: {why}", what, why)) }
            }
        }
    }
}
