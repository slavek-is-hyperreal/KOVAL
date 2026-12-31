//! The computers and the phone code of this person: what proves that they are
//! here (docs/second-factor.md). A computer is added on the computer itself,
//! where its key is made and stays; the panel says how, and lists.

use super::account::{Busy, Screen};
use super::page::{fields, lang, moment, In, Sheet};
use super::approve::is_code;
use super::{Inner, Panel, Session};
use crate::view::{clean, patch, Patch};
use koval_client::client::{FactorView, FactorsView};
use koval_client::{text, ErrorCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct State {
    loading: bool,
    problem: Option<String>,
    mine: Option<FactorsView>,
    picked: Option<i64>,
    /// The form for the one-time code of a phone.
    form: bool,
    /// A phone that is being set up: the number of the setting up, and the
    /// secret. It leaves the memory with the screen.
    phone: Option<(Value, String, String)>,
    said: Option<String>,
}

impl State {
    /// Off the screen nothing of a secret stays.
    pub fn leave(&mut self) {
        (self.phone, self.form, self.picked) = (None, false, None);
    }
}

fn row(f: &FactorView, l: In) -> Value {
    let (word, class) = if f.off { (text!("SWITCHED OFF"), "s-failed") } else if f.works { (text!("works"), "s-done") } else { (text!("DOES NOT WORK"), "s-failed") };
    let kind = if f.kind == "phone" { text!("phone code") } else { text!("computer") };
    let used = f.used_at.as_deref().map_or_else(|| l.say(text!("never")), moment);
    json!({"id": f.id.to_string(), "cells": [{"t": l.say(word), "c": class}, l.say(kind), clean(&f.name, 26), {"t": used, "c": "c-dim"}]})
}

/// `ABCD EFGH ...`: easier to type.
fn grouped(secret: &str) -> String {
    clean(secret, 64).as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, c) = (lang(i), &i.computers);
    let mut s = Sheet { can: vec!["server"], ..Sheet::default() };
    if c.loading {
        s.head = l.say(text!("Loading..."));
        return s;
    }
    if let Some(why) = &c.problem {
        s.bad = why.clone();
        s.can.push("refresh");
        return s;
    }
    let Some(mine) = &c.mine else { return s };
    let placed = i.approve.server.is_some();
    if let Some((_, secret, address)) = &c.phone {
        s.can = vec!["computers", "f_code", "confirm"];
        s.head = l.say(text!("Your phone: type this into its program for codes"));
        s.big = grouped(secret);
        s.text = l.say(text!("It is shown this once, for 10 minutes. Whoever has it has your codes: no picture of it, no copy. Kind: by time, 6 digits, 30 seconds.\n{address}", address = clean(address, 400)));
        s.note = l.say(text!("Then type the first code that the phone shows. Only after that does it work, and an earlier phone of yours ends."));
        return s;
    }
    if c.form {
        s.can = vec!["computers", "f_once", "phone_code"];
        s.head = l.say(text!("Set up a phone code"));
        s.text = l.say(text!("Ask the server's administrator for a one-time code and tell them your number:\n  {number}\nThe code works once, for 10 minutes, for you alone.", number = clean(&mine.person.subject, 120)));
        return s;
    }
    if let Some(f) = c.picked.and_then(|id| mine.factors.iter().find(|f| f.id == id)) {
        s.can = vec!["computers"];
        s.at = f.id.to_string();
        s.head = clean(&f.name, 64);
        let mut lines = vec![l.say(text!("Added:     {when}", when = moment(&f.made_at))), l.say(text!("Last used: {when}", when = f.used_at.as_deref().map_or_else(|| l.say(text!("never")), moment)))];
        if let Some(key) = &f.key {
            lines.push(l.say(text!("Key:       {key}", key = clean(key, 100))));
        }
        if !f.works {
            lines.push(l.say(text!("! It does not work: it was made for another address of this server, or it is switched off. Add it anew.")));
        }
        if i.approve.part.is_some() {
            lines.push(l.say(text!("\nTaken away it is worth nothing any more. Is it lost? Then take it away now.")));
            s.can.push("remove");
        } else {
            lines.push(l.say(text!("\nIs it lost, or not yours any more? Take it away from another computer that you have added; a stolen sign-in alone cannot do that:")));
            s.big = format!("koval computer remove {}", f.id);
            s.note = l.say(text!("Before that: koval unlock"));
        }
        s.text = lines.join("\n");
        return s;
    }
    s.table = "computers";
    s.rows = mine.factors.iter().map(|f| row(f, l)).collect();
    s.head = c.said.clone().unwrap_or_else(|| l.say(if mine.factors.is_empty() { text!("You have added no computer. Without one you cannot approve a dangerous act.") } else { text!("What proves that it is you, beside your sign-in") }));
    s.text = l.say(text!("Add a computer: ask the server's administrator for a one-time code; your number is {number}. Then, on that computer:", number = clean(&mine.person.subject, 120)));
    s.big = "koval computer add --name laptop".into();
    s.note = l.say(text!("The server is {address}, {identity}: koval has to show the same.", address = clean(&mine.address, 100), identity = clean(&mine.identity, 40)));
    if placed {
        // `false`: this server takes no phone codes.
        if mine.phone_codes == Some(true) {
            s.can.push("phone");
        }
        if i.approve.part.is_some() {
            s.can.push("lock");
        }
    }
    s
}

impl Panel {
    pub(super) async fn open_computers(self: &Arc<Self>, s: &Arc<Session>, said: Option<String>) -> Patch {
        s.inner.lock().unwrap().computers = State { loading: true, said, ..State::default() };
        if !self.open(s, Screen::Computers, "computers").await {
            return Patch::new();
        }
        let nav = s.nav();
        let got = self.ask(s, |c| c.factors()).await;
        if s.nav() != nav {
            return Patch::new();
        }
        if let Err(e) = &got {
            if e.code == ErrorCode::Unauthorized {
                return self.failed(s, e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            i.computers.loading = false;
            match got {
                Ok(v) => i.computers.mine = Some(v),
                Err(e) => i.computers.problem = Some(l.trouble(&e)),
            }
        }
        self.draw(s)
    }

    pub(super) async fn computers(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let given = |k: &str| typed.get(k).map_or("", |v| v.trim());
        let l = lang(&s.inner.lock().unwrap());
        let nav = s.nav();
        match action {
            "x_refresh" => self.open_computers(s, None).await,
            "x_phone" if self.signer(s).is_some() => {
                s.inner.lock().unwrap().computers.form = true;
                self.fresh(s)
            }
            "x_phone_code" => {
                if !s.inner.lock().unwrap().computers.form || given("x_once").is_empty() {
                    return patch! { "error" => l.say(text!("Type the one-time code.")) };
                }
                let got = {
                    let _busy = Busy::new(s);
                    self.signed(s, "/factors/phone", &json!({"code": given("x_once")})).await
                };
                // Left meanwhile: the secret is shown to nobody, and nothing works with it.
                if s.nav() != nav {
                    return Patch::new();
                }
                match got {
                    Ok(v) => {
                        let word = |k: &str| v[k].as_str().unwrap_or("").to_string();
                        s.inner.lock().unwrap().computers.phone = Some((v["setup"].clone(), word("secret"), word("otpauth")));
                        self.fresh(s)
                    }
                    Err(no) => self.not_set(s, &no, l),
                }
            }
            "x_confirm" => {
                let Some(setup) = s.inner.lock().unwrap().computers.phone.as_ref().map(|p| p.0.clone()) else { return Patch::new() };
                if !is_code(given("x_code")) {
                    return patch! { "x_code" => "", "error" => l.say(text!("A code has six digits.")) };
                }
                let got = {
                    let _busy = Busy::new(s);
                    self.signed(s, "/factors/phone/confirm", &json!({"setup": setup, "phone": given("x_code")})).await
                };
                if s.nav() != nav {
                    return Patch::new();
                }
                match got {
                    Ok(_) => self.open_computers(s, Some(l.say(text!("Your phone code works.")))).await,
                    Err(no) => self.not_set(s, &no, l),
                }
            }
            "x_lock" => {
                let got = self.ask(s, |c| c.close_part()).await;
                s.inner.lock().unwrap().approve.part = None;
                // Forgotten here it cannot be used again, whatever KOVAL answered.
                let said = if got.is_ok() { text!("The administrator's part is closed.") } else { text!("The panel has forgotten the key of the administrator's part. KOVAL did not answer; there it ends after 15 minutes.") };
                self.open_computers(s, Some(l.say(said))).await
            }
            "x_remove" => {
                let id = s.inner.lock().unwrap().computers.picked;
                let (Some(id), true) = (id.filter(|id| id.to_string() == given("x_at")), s.inner.lock().unwrap().approve.part.is_some()) else { return Patch::new() };
                let got = {
                    let _busy = Busy::new(s);
                    self.ask(s, move |c| c.remove_factor(id)).await
                };
                match got {
                    Ok(()) if s.nav() == nav => self.open_computers(s, Some(l.say(text!("It is taken away.")))).await,
                    Ok(()) => Patch::new(),
                    Err(e) if e.code == ErrorCode::Unauthorized => self.failed(s, &e),
                    Err(e) => patch! { "error" => l.say(text!("It was NOT taken away: {why}", why = l.trouble(&e))) },
                }
            }
            a => {
                let Some(id) = a.strip_prefix("x_pick:").and_then(|id| id.parse().ok()) else { return Patch::new() };
                s.inner.lock().unwrap().computers.picked = Some(id);
                self.draw(s)
            }
        }
    }

    /// The screen with empty fields.
    fn fresh(&self, s: &Session) -> Patch {
        let mut p = self.draw(s);
        p.extend(fields());
        p
    }

    fn not_set(&self, s: &Session, no: &crate::api::Refusal, l: In) -> Patch {
        if no.e.http_status == Some(401) {
            return self.failed(s, &no.e);
        }
        let why = match no.reason.as_str() {
            "code" => l.say(text!("This one-time code is not valid for you: mistyped, over, used, or for somebody else. Ask for a new one.")),
            "wrong_proof" => l.say(text!("The phone shows another code than KOVAL expects. Wait for the next one; is the clock of the phone right?")),
            "not_found" => l.say(text!("Too late: the 10 minutes are over. Begin again with a new one-time code.")),
            "unavailable" => l.say(text!("This server takes no phone codes yet; its administrator has to set it up.")),
            "place" => l.say(text!("KOVAL does not take this panel's key. Tell the administrator of the server.")),
            "crowded" => l.say(text!("Too many tries in your name within a minute. Were they not yours? Then somebody else is signed in as you.")),
            _ => l.trouble(&no.e),
        };
        let mut p = fields();
        p.insert("error".into(), why.into());
        p
    }
}
