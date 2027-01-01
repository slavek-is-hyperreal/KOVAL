//! What Guard does not hold against a build for a time: one's own exceptions,
//! or everybody's, and ending one (docs/guard.md). Ending makes KOVAL stricter.
//! Reasons and names of parts are strangers' words.

use super::account::{Busy, Screen};
use super::page::{lang, moment, In, Sheet};
use super::{Inner, Panel, Session};
use crate::view::{clean, patch, short_project, Patch};
use koval_client::lang::Text;
use koval_client::{text, ErrorCode};
use schema::guard::GuardException;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

const MAX_ROWS: usize = 200;

#[derive(Default)]
pub(super) struct State {
    everybody: bool,
    loading: bool,
    problem: Option<String>,
    list: Vec<GuardException>,
    picked: Option<i64>,
    /// Ending it was pressed once.
    sure: bool,
    said: Option<Text>,
}

fn why_over(e: &GuardException) -> Option<Text> {
    Some(match e.ended_why.as_deref() {
        None if e.active => return None,
        None => text!("its last day is past"),
        Some("right_lost") => text!("whoever gave it lost the right"),
        Some("account_blocked") => text!("the account of whoever gave it is blocked"),
        Some("token_over") => text!("the break-glass token is over"),
        Some(_) => text!("whoever gave it can no longer sign in"),
    })
}

fn row(e: &GuardException, l: In) -> Value {
    let end = if why_over(e).is_some() { l.say(text!("over")) } else { clean(&e.until, 10) };
    json!({"id": e.id.to_string(), "cells": [clean(&e.advisory, 20), clean(&format!("{} {}", e.component, e.version), 26), clean(&short_project(&e.program.project), 18), {"t": end, "c": if e.active { "s-queued" } else { "c-dim" }}]})
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, a) = (lang(i), &i.allowed);
    let mut s = Sheet { can: vec!["guard"], ..Sheet::default() };
    if a.loading {
        s.head = l.say(text!("Loading..."));
        return s;
    }
    if let Some(why) = &a.problem {
        s.bad = why.clone();
        s.can.push("refresh");
        return s;
    }
    if let Some(e) = a.picked.and_then(|id| a.list.iter().find(|e| e.id == id)) {
        s.can = vec!["back"];
        s.at = e.id.to_string();
        s.head = l.say(text!("Allowed for a time: {advisory} in {part}", advisory = clean(&e.advisory, 30), part = clean(&format!("{} {}", e.component, e.version), 50)));
        if a.sure {
            s.bad = l.say(if e.by_admin { text!("End it now, for EVERYBODY? The next build of this program is judged without it.") } else { text!("End it now? The next build of this program is judged without it.") });
            s.can.push("yes");
            return s;
        }
        let program: Vec<&str> = std::iter::once(e.program.project.as_str()).chain(e.program.package.as_deref()).chain(e.program.binary.as_deref()).collect();
        let mut lines = vec![l.say(text!("Program:  {name}", name = clean(&program.join(", "), 200)))];
        lines.push(l.say(text!("Until:    {day}", day = clean(&e.until, 10))));
        lines.extend(why_over(e).map(|why| l.say(text!("Over:     {why}", why))));
        lines.push(l.say(if e.by_admin { text!("For:      everybody who builds this program") } else { text!("For:      the builds of one person") }));
        lines.extend(e.given_by.as_ref().map(|by| l.say(text!("Given by: account {by}", by = clean(by, 60)))));
        lines.push(l.say(text!("Given:    {when}", when = moment(&e.made_at))));
        lines.push(l.say(text!("Why:      \"{reason}\"", reason = clean(&e.reason.replace('"', "'"), 220))));
        lines.push(l.say(text!("\nIt repairs nothing: the vulnerability stays in the program.")));
        s.text = lines.join("\n");
        // An own one is ended with the right to build, one of others with the right to allow.
        if e.active && if a.everybody { i.guard.allows_all } else { i.guard.builds } {
            s.can.push("end");
        }
        return s;
    }
    s.table = "allowed";
    s.rows = a.list.iter().take(MAX_ROWS).map(|e| row(e, l)).collect();
    s.head = a.said.as_ref().map(|t| l.say(t.clone())).unwrap_or_else(|| l.say(match (a.list.is_empty(), a.everybody) {
        (true, _) => text!("Nothing is allowed here"),
        (false, true) => text!("What is allowed for a time, of everybody"),
        (false, false) => text!("What you have allowed for a time"),
    }));
    s.note = l.say(text!("An exception lets a build pass although a part of it has a known vulnerability. It repairs nothing."));
    if a.list.len() > MAX_ROWS {
        s.note += &format!(" {}", l.say(text!("{count} more are not shown: koval guard allowed", count = a.list.len() - MAX_ROWS)));
    }
    s.can.push("refresh");
    if a.everybody {
        s.can.push("own");
    } else if i.guard.sees_all {
        s.can.push("everybody");
    }
    s
}

impl Panel {
    pub(super) async fn open_allowed(self: &Arc<Self>, s: &Arc<Session>, everybody: bool, said: Option<Text>) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            let everybody = everybody && i.guard.sees_all;
            i.allowed = State { everybody, loading: true, said, ..State::default() };
        }
        if !self.open(s, Screen::Allowed, "allowed").await {
            return Patch::new();
        }
        let (nav, everybody) = (s.nav(), s.inner.lock().unwrap().allowed.everybody);
        let got = self.ask(s, move |c| c.guard_exceptions_of(everybody)).await;
        if s.nav() != nav {
            return Patch::new();
        }
        if let Err(e) = &got {
            if matches!(e.code, ErrorCode::Unauthorized | ErrorCode::LoginRequired) {
                return self.failed(s, e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            i.allowed.loading = false;
            match got {
                Ok(list) => i.allowed.list = list,
                Err(e) => i.allowed.problem = Some(l.trouble(&e)),
            }
        }
        self.draw(s)
    }

    pub(super) async fn allowed(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let (everybody, picked, sure) = {
            let i = s.inner.lock().unwrap();
            (i.allowed.everybody, i.allowed.picked, i.allowed.sure)
        };
        // A press on an older picture was about another one.
        let this = picked.filter(|id| typed.get("x_at").is_some_and(|at| *at == id.to_string()));
        match (action, this) {
            ("x_refresh", _) => return self.open_allowed(s, everybody, None).await,
            ("x_everybody" | "x_own", _) => return self.open_allowed(s, action == "x_everybody", None).await,
            ("x_back", _) => {
                let a = &mut s.inner.lock().unwrap().allowed;
                if sure { a.sure = false } else { a.picked = None }
            }
            ("x_end", Some(_)) => s.inner.lock().unwrap().allowed.sure = true,
            ("x_yes", Some(id)) if sure => return self.end_exception(s, everybody, id).await,
            (a, _) => {
                let Some(id) = a.strip_prefix("x_pick:").and_then(|id| id.parse().ok()) else { return Patch::new() };
                let a = &mut s.inner.lock().unwrap().allowed;
                (a.picked, a.sure, a.said) = (Some(id), false, None);
            }
        }
        self.draw(s)
    }

    async fn end_exception(self: &Arc<Self>, s: &Arc<Session>, everybody: bool, id: i64) -> Patch {
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.ask(s, move |c| c.guard_disallow_of(everybody, id)).await
        };
        let l = lang(&s.inner.lock().unwrap());
        match got {
            Ok(()) if s.nav() == nav => self.open_allowed(s, everybody, Some(text!("It is over: the next build is judged without it"))).await,
            Ok(()) => Patch::new(),
            Err(e) if matches!(e.code, ErrorCode::Unauthorized | ErrorCode::LoginRequired) => self.failed(s, &e),
            Err(e) => patch! { "error" => l.say(text!("It was NOT ended: {why}", why = l.trouble(&e))) },
        }
    }
}
