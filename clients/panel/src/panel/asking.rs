//! Somebody who is signed in at the provider and has no role here: their number,
//! the field for an invitation password, and whether a request of theirs waits
//! (docs/api.md, "Requests for access"). It says what KOVAL answers to
//! `GET /access/request` and nothing else, and no other screen opens from here:
//! [`super::Inner::outside`] is looked at before every press.

use super::account::{Busy, Screen};
use super::page::{fields, lang, Sheet};
use super::{Inner, Panel, Res, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::access::{moment, refused, MyAccess};
use koval_client::lang::Text;
use koval_client::{text, ErrorCode, KovalError};
use reqwest::Method;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// Anybody with an account at the provider can hold such a session.
const MAX_OUTSIDE: usize = if cfg!(test) { 2 } else { 64 };

#[derive(Default)]
pub(super) struct State {
    mine: Option<MyAccess>,
    /// How the last try ended, and whether well.
    said: Option<(bool, Text)>,
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, a) = (lang(i), &i.asking);
    let mut s = Sheet { can: vec!["leave", "again"], head: l.say(text!("You are signed in, but you have no role here")), ..Sheet::default() };
    match &a.said {
        Some((true, t)) => s.note = l.say(t.clone()),
        Some((false, t)) => s.bad = l.say(t.clone()),
        None => {}
    }
    let Some(mine) = &a.mine else { return s };
    // A cleaned number would be another person's.
    let number = if mine.number.bytes().all(|b| b.is_ascii_graphic()) { mine.number.clone() } else { l.say(text!("it has an unusual form and cannot be shown; tell an administrator")) };
    let about = l.say(text!("Your number: {number}\nProvider:    {issuer}\n\nThe number is what an administrator needs to give you a role. It is no secret.", number, issuer = clean(&mine.issuer, 200)));
    let state = match mine.waiting_since {
        Some(at) => text!("Your request of {when} waits for the administrators. KOVAL does not tell you how they decide. Have you been given a role? Then press Look again.", when = moment(at)),
        None => {
            s.can.extend(["f_invite", "send"]);
            text!("No request of yours waits. Have you an invitation password from an administrator? Type it below; it works once. It gives no right: the administrators then see your request, with your name and address as your provider gives them. Without a password, tell an administrator your number.")
        }
    };
    s.text = format!("{about}\n\n{}", l.say(state));
    s
}

impl Panel {
    /// KOVAL does not let this person in. Is it because they have no role? Then
    /// they stay on the one screen for it; `why` is given back in every other case.
    pub(super) async fn outside(self: &Arc<Self>, s: &Arc<Session>, why: KovalError) -> Res<Patch> {
        let Ok(mine) = self.my_access(s).await else { return Err(why) };
        if mine.has_role {
            return Err(why);
        }
        let others = self.sessions.lock().unwrap().values().filter(|o| o.id != s.id).cloned().collect::<Vec<_>>();
        if others.iter().filter(|o| o.inner.lock().unwrap().outside).count() >= MAX_OUTSIDE {
            return Err(KovalError::new(ErrorCode::Infra, "the panel is full, try again later"));
        }
        {
            let mut i = s.inner.lock().unwrap();
            i.outside = true;
            i.account.screen = Screen::Asking;
            i.asking = State { mine: Some(mine), said: None };
        }
        // An act is nothing for somebody without a role.
        self.links.lock().unwrap().remove(&s.id);
        self.follow(s, self.clone().keep_alive(s.clone()));
        let mut p = super::logged_out("");
        p.extend(self.draw(s));
        let polish = lang(&s.inner.lock().unwrap()).polish();
        p.extend(patch! { "authed" => true, "screen" => "asking", "x_view" => "on", "title" => "", "pl" => polish });
        Ok(p)
    }

    async fn my_access(&self, s: &Session) -> Res<MyAccess> {
        self.koval.get("/access/request", Some(&self.token(s).await?)).await
    }

    /// Every press of such a session ends here.
    pub(super) async fn asking(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        match action {
            "lang" => {
                s.inner.lock().unwrap().account.other_language();
                let mut p = self.draw(s);
                p.insert("pl".into(), lang(&s.inner.lock().unwrap()).polish().into());
                p
            }
            "x_again" => {
                let _busy = Busy::new(s);
                // A role that the provider gives stands only in a new token. Where it
                // renews nothing the old one is asked with.
                let _ = self.renewed(s).await;
                s.inner.lock().unwrap().asking.said = None;
                self.look_again(s).await
            }
            "x_send" => self.send_password(s, typed.get("x_invite").map_or("", |v| v.trim())).await,
            _ => self.draw(s),
        }
    }

    /// What KOVAL says now; whoever has a role by then goes in.
    async fn look_again(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        let e = match self.my_access(s).await {
            Ok(mine) if mine.has_role => match self.come_in(s).await {
                Ok(p) => return p,
                Err(e) => e,
            },
            Ok(mine) => {
                s.inner.lock().unwrap().asking.mine = Some(mine);
                return self.draw(s);
            }
            Err(e) => e,
        };
        self.not_looked(s, &e)
    }

    fn not_looked(&self, s: &Session, e: &KovalError) -> Patch {
        if matches!(e.code, ErrorCode::Unauthorized | ErrorCode::LoginRequired) {
            return self.failed(s, e);
        }
        let mut p = self.draw(s);
        p.insert("error".into(), lang(&s.inner.lock().unwrap()).trouble(e).into());
        p
    }

    /// The password goes into one request and leaves the page, whatever comes of it.
    async fn send_password(self: &Arc<Self>, s: &Arc<Session>, password: &str) -> Patch {
        let l = lang(&s.inner.lock().unwrap());
        // Five wrong ones close the door for a day, so nothing empty is sent.
        if password.is_empty() {
            return patch! { "error" => l.say(text!("Type the invitation password. Nothing was sent.")) };
        }
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            match self.token(s).await {
                Ok(token) => self.koval.act(None, &token, Method::POST, "/access/request", Some(&json!({"password": password}))).await.map(drop),
                Err(e) => Err(Refusal::from(e)),
            }
        };
        let (said, look) = match got {
            Ok(()) => ((true, text!("Your request is made, and the password is used up.")), true),
            Err(no) if no.e.http_status == Some(401) => return self.failed(s, &no.e),
            Err(no) => match refused(&no.reason) {
                Some(t) => ((false, t), matches!(no.reason.as_str(), "waiting" | "has_role")),
                // A lost answer says nothing about what KOVAL did, so it is asked.
                None if matches!(no.e.code, ErrorCode::Network | ErrorCode::Timeout | ErrorCode::BadResponse) => ((false, text!("The answer of KOVAL was lost. What stands below is what it says now; if no request waits, type the password again.")), true),
                None => ((false, Text::verbatim(l.trouble(&no.e.without_secret(password)))), false),
            },
        };
        s.inner.lock().unwrap().asking.said = Some(said);
        let mut p = if s.nav() != nav { Patch::new() } else if look { self.look_again(s).await } else { self.draw(s) };
        let in_now = p.get("screen").is_some();
        if !in_now {
            p.extend(fields());
        }
        p
    }
}
