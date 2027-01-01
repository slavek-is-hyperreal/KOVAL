//! Builds of everybody, for whoever has `job.read:all`: what `koval` does with
//! `--all`. They stand on a screen of their own and never in one's own list.
//! The page of such a build is that of one's own, with three differences:
//!
//! - It says all the time that the build is not the reader's, and whose it is.
//! - Its log is not read before somebody presses for it: each reading is a line
//!   in KOVAL's event log, and is counted (docs/notices.md, `reading`). So the
//!   panel never reads one again by itself either.
//! - What a person presses is signed with the open part; what the panel asks
//!   again and again, the state every few seconds, never is. Where KOVAL does
//!   not take that question it is not repeated, and the person presses Refresh.

use super::account::{Busy, Screen};
use super::page::{lang, In, Sheet};
use super::{By, Inner, Panel, Session};
use crate::api::job_path;
use crate::view::{ago_in, clean, patch, short_project, status_cell, Patch};
use koval_client::events::{record, EventQuery};
use koval_client::lang::plain::contained;
use koval_client::lang::Text;
use koval_client::{text, ErrorCode, KovalError};
use schema::JobSummary;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Parts of a long event log that are searched for who asked for the builds.
const PARTS: usize = 3;

/// A build on the page, and whose it is.
#[derive(Clone)]
pub(super) struct Opened {
    pub job: JobSummary,
    /// `None`: the reader's own.
    pub of: Option<Whose>,
}

impl Opened {
    pub fn own(job: JobSummary) -> Opened {
        Opened { job, of: None }
    }

    pub fn others(&self) -> bool {
        self.of.is_some()
    }

    /// The job as it is typed after a command of `koval`.
    pub fn typed(&self) -> String {
        let id = clean(&self.job.id, 64);
        if self.others() { format!("{id} --all") } else { id }
    }

    /// What stands on every page about somebody else's build; empty for one's own.
    pub fn warning(&self, l: In) -> String {
        self.of.as_ref().map(|w| l.say(text!("! NOT YOURS: a build of {whose}. Reading its log, its program or what plugins say is written down and counted.", whose = w.say(l)))).unwrap_or_default()
    }
}

/// An account, as far as KOVAL tells it to this reader.
#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Whose {
    account: Option<u64>,
    name: Option<String>,
}

impl Whose {
    /// At most 30 letters of it, which fit in one line of a phone. The name comes from the identity provider: a stranger's word, in quotes
    /// that it cannot close. The number is KOVAL's.
    pub fn say(&self, l: In) -> String {
        match (self.account, &self.name) {
            (Some(n), Some(name)) => l.say(text!("{name} (account {n})", name = quoted(name, 30), n)),
            (Some(n), None) => l.say(text!("account {n}", n)),
            (None, _) => l.say(text!("an account that is not known here")),
        }
    }

    fn cell(&self, l: In) -> String {
        match (self.account, &self.name) {
            (_, Some(name)) => quoted(name, 16),
            (Some(n), None) => l.say(text!("account {n}", n)),
            (None, None) => l.say(text!("not known")),
        }
    }
}

fn quoted(name: &str, max: usize) -> String {
    format!("\"{}\"", contained(&clean(&name.replace('"', "'"), max)))
}

#[derive(Default)]
pub(super) struct State {
    /// `job.read:all`, and `job.cancel:all`.
    pub may: bool,
    may_cancel: bool,
    loading: bool,
    problem: Option<String>,
    list: Vec<JobSummary>,
    /// Who asked for a build, from the event log.
    accounts: HashMap<String, u64>,
    names: HashMap<u64, String>,
    /// Cancelling this build was pressed once.
    sure: Option<String>,
    /// The log of the build on the page is being read.
    pub reading: bool,
    /// Why something was not done. It stays until the next press: the state of
    /// the build, which comes every few seconds, sends an empty message with it.
    pub trouble: Option<Text>,
    /// KOVAL does not tell the panel any more how that build stands: its word for why.
    pub stale: Option<&'static str>,
}

impl State {
    pub fn new(rights: &HashMap<String, String>) -> State {
        let all = |name: &str| rights.get(name).is_some_and(|scope| scope == "all");
        State { may: all("job.read"), may_cancel: all("job.cancel"), ..State::default() }
    }

    fn whose(&self, job: &str) -> Whose {
        let account = self.accounts.get(job).copied();
        Whose { account, name: account.and_then(|n| self.names.get(&n).cloned()) }
    }
}

fn is_own(i: &Inner, job: &str) -> bool {
    i.jobs.iter().any(|j| j.id == job)
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, o) = (lang(i), &i.others);
    let mut s = Sheet { can: vec!["server"], ..Sheet::default() };
    s.head = l.say(text!("The newest builds of EVERYBODY on this server"));
    if o.loading {
        s.note = l.say(text!("Loading..."));
        return s;
    }
    s.can.push("refresh");
    if let Some(why) = &o.problem {
        s.bad = why.clone();
        return s;
    }
    s.bad = l.say(text!("! These are things of OTHERS. Whoever reads a log or a program here is written down and counted."));
    s.table = "others";
    let now = super::now();
    s.rows = o.list.iter().map(|j| {
        let whose = if is_own(i, &j.id) { json!({"t": l.say(text!("yours")), "c": "c-dim"}) } else { json!(o.whose(&j.id).cell(l)) };
        json!({"id": clean(&j.id, 36), "cells": [status_cell(&j.status, l.0), whose, clean(&short_project(&j.project), 28), {"t": ago_in(&j.queued_at, now, l.0), "c": "c-dim"}]})
    }).collect();
    s.note = match (o.list.is_empty(), i.account.audits()) {
        (true, _) => l.say(text!("Nobody has built anything here yet.")),
        (_, false) => l.say(text!("Whose a build is stands in the event log, which your roles do not let you read (audit.read).")),
        _ => l.say(text!("The newest 50. Nothing here is renewed by itself. In koval: koval job list --all")),
    };
    s
}

/// What the page of a build has beside that of one's own: whose it is, and its buttons.
pub(super) fn beside(i: &Inner) -> Patch {
    let l = lang(i);
    let Some(b) = i.open.as_ref().filter(|b| b.others()) else { return patch! { "d_whose" => false } };
    let over = i.facts.as_ref().is_some_and(|(id, st)| *id == b.job.id && crate::view::is_final(&st.status.status));
    let sure = !over && i.others.sure.as_ref() == Some(&b.job.id);
    let mut can = vec!["others"];
    if sure {
        can.extend(["keep", "yes"]);
    } else {
        if i.account.audits() {
            can.push("events");
        }
        can.push("report");
        if !i.others.reading {
            can.push("log");
        }
        can.push("again");
        if i.others.may_cancel && !over {
            can.push("cancel");
        }
    }
    let question = text!("! Cancel the build of {whose}? It is NOT yours. What is built so far is lost, and its owner sees that an administrator did it.", whose = b.of.as_ref().map(|w| w.say(l)).unwrap_or_default());
    // The button for one's own stays away.
    let mut p = patch! { "d_whose" => b.warning(l), "d_can" => can, "d_sure" => if sure { l.say(question) } else { String::new() }, "cancel" => "" };
    let stale = || i.others.stale.map(|code| text!("This page does not renew itself any more, and shows what was there before. Press Refresh. ({code})", code));
    p.insert("error".into(), i.others.trouble.clone().or_else(stale).map(|t| l.say(t)).unwrap_or_default().into());
    p
}

impl Panel {
    /// A document under `/admin` that a person has just asked for.
    pub(super) async fn admin<T: DeserializeOwned>(&self, s: &Session, path: &str) -> Result<T, KovalError> {
        let (v, _) = self.act(s, By::Administrator, reqwest::Method::GET, path, None).await.map_err(|no| *no.e)?;
        serde_json::from_value(v).map_err(|_| KovalError::new(ErrorCode::BadResponse, "unexpected answer from KOVAL"))
    }

    pub(super) async fn open_others(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            if !i.others.may {
                return Patch::new();
            }
            let o = &mut i.others;
            (o.loading, o.problem, o.list, o.sure) = (true, None, vec![], None);
        }
        if !self.open(s, Screen::Others, "others").await {
            return Patch::new();
        }
        let nav = s.nav();
        let got: Result<Vec<JobSummary>, KovalError> = self.admin(s, "/admin/jobs").await;
        // After it, so that none of one's own is missing there.
        let got = match got {
            Ok(list) => self.load_jobs(s).await.map(|()| list),
            Err(e) => Err(e),
        };
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(list) => {
                self.find_accounts(s, &list).await;
                if s.nav() != nav {
                    return Patch::new();
                }
                let o = &mut s.inner.lock().unwrap().others;
                (o.loading, o.list) = (false, list);
            }
            Err(e) if matches!(e.code, ErrorCode::Unauthorized | ErrorCode::LoginRequired) => return self.failed(s, &e),
            Err(e) => {
                let mut i = s.inner.lock().unwrap();
                let l = lang(&i);
                (i.others.loading, i.others.problem) = (false, Some(l.trouble(&e)));
            }
        }
        self.draw(s)
    }

    /// Who asked for these builds. KOVAL's list does not say it; its event log
    /// does, with the number of the account, and the accounts have the names.
    /// What cannot be found out stays "not known": it holds nothing up.
    async fn find_accounts(&self, s: &Session, jobs: &[JobSummary]) {
        let (audits, oldest) = {
            let i = s.inner.lock().unwrap();
            let unknown = jobs.iter().filter(|j| !is_own(&i, &j.id) && !i.others.accounts.contains_key(&j.id));
            (i.account.audits(), unknown.filter_map(|j| j.queued_at.get(..10)).min().map(str::to_string))
        };
        let Some(since) = oldest.filter(|_| audits) else { return };
        let q = EventQuery { all: true, event: Some("job.created".into()), since: Some(since), limit: Some(500), ..EventQuery::default() };
        let mut cursor = None;
        for _ in 0..PARTS {
            let (q, from) = (q.clone(), cursor.take());
            let Ok(page) = self.ask(s, move |c| c.events(&q, from.as_deref())).await else { break };
            let accounts = &mut s.inner.lock().unwrap().others.accounts;
            accounts.extend(page.events.iter().map(record).filter(|r| r.event == "job.created").filter_map(|r| Some((r.job?, r.person?))));
            cursor = page.next;
            if cursor.is_none() || jobs.iter().all(|j| accounts.contains_key(&j.id)) {
                break;
            }
        }
        let nameless = {
            let o = &s.inner.lock().unwrap().others;
            jobs.iter().filter_map(|j| o.accounts.get(&j.id)).any(|n| !o.names.contains_key(n))
        };
        if nameless {
            // Needs a right of its own; without it the number stands there.
            if let Ok(all) = self.ask(s, |c| c.list_tokens()).await {
                let names = all.into_iter().filter_map(|t| Some((u64::try_from(t.id).ok()?, t.name.strip_prefix("oidc:").unwrap_or(&t.name).to_string())));
                s.inner.lock().unwrap().others.names = names.collect();
            }
        }
    }

    /// The rows of the list.
    pub(super) async fn others(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Patch {
        if action == "x_refresh" {
            return self.open_others(s).await;
        }
        let picked = {
            let i = s.inner.lock().unwrap();
            let job = action.strip_prefix("x_pick:").and_then(|id| i.others.list.iter().find(|j| j.id == id));
            job.map(|j| Opened { job: j.clone(), of: (!is_own(&i, &j.id)).then(|| i.others.whose(&j.id)) })
        };
        match picked {
            Some(b) => self.show(s, b).await,
            None => Patch::new(),
        }
    }

    /// The page of a build, one's own or not. A refusal stands on the screen that one is on.
    pub(super) async fn show(self: &Arc<Self>, s: &Arc<Session>, b: Opened) -> Patch {
        let others = b.others();
        match self.open_one(s, b).await {
            Err(e) if others && !matches!(e.code, ErrorCode::Unauthorized | ErrorCode::LoginRequired) => {
                let l = lang(&s.inner.lock().unwrap());
                patch! { "error" => l.trouble(&e) }
            }
            got => got.unwrap_or_else(|e| self.failed(s, &e)),
        }
    }

    /// The buttons on the page of somebody else's build.
    pub(super) async fn of_others(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Patch {
        let Some(b) = s.inner.lock().unwrap().open.clone().filter(Opened::others) else { return Patch::new() };
        let sure = {
            let o = &mut s.inner.lock().unwrap().others;
            o.trouble = None;
            o.sure.take().is_some_and(|id| id == b.job.id)
        };
        match action {
            "ot_log" => {
                let mut p = patch! { "log_text" => "", "log_note" => "loading" };
                {
                    let mut i = s.inner.lock().unwrap();
                    i.others.reading = true;
                    p.extend(beside(&i));
                }
                // Pushed and not returned: the log must come after it. It ends with the
                // page, or when KOVAL closes it: then somebody presses again.
                if self.push(s, &p).await {
                    self.follow(s, self.clone().follow_build(s.clone(), b, true));
                }
                return Patch::new();
            }
            "ot_again" => return self.show(s, b).await,
            "ot_cancel" => {
                let i = &mut s.inner.lock().unwrap();
                i.others.sure = i.others.may_cancel.then(|| b.job.id.clone());
            }
            "ot_yes" if sure => return self.cancel_of_others(s, &b).await,
            // "ot_no", or a yes to what nobody asked.
            _ => {}
        }
        beside(&s.inner.lock().unwrap())
    }

    async fn cancel_of_others(self: &Arc<Self>, s: &Arc<Session>, b: &Opened) -> Patch {
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            match job_path(true, &b.job.id, "cancel") {
                Ok(path) => self.act(s, By::Administrator, reqwest::Method::POST, &path, None).await,
                Err(e) => Err(e.into()),
            }
        };
        let l = lang(&s.inner.lock().unwrap());
        if let Err(no) = got {
            if no.e.code == ErrorCode::Unauthorized {
                return self.failed(s, &no.e);
            }
            let why = text!("It was NOT cancelled: {why}", why = l.why(&no));
            if s.nav() != nav {
                // Also after the person has left: silence would read as "cancelled".
                return patch! { "error" => l.say(why) };
            }
            s.inner.lock().unwrap().others.trouble = Some(why);
        }
        if s.nav() != nav {
            return Patch::new();
        }
        // How it stands now, also when it was over already.
        let mut all = self.status_patch(s, b, true).await.map(|(p, _)| p).unwrap_or_default();
        all.extend(beside(&s.inner.lock().unwrap()));
        all
    }

    /// The first look at somebody else's build, signed while the part is open.
    pub(super) async fn look_at(&self, s: &Session, b: &Opened) -> Result<Value, KovalError> {
        self.admin(s, &job_path(true, &b.job.id, "status")?).await
    }
}
