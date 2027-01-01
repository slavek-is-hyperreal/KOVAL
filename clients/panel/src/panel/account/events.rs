//! The event log: everybody's lines for whoever may read them, and what happened to one build for its
//! owner. The sentences are koval-log's, in the language the reader chose here; what others wrote stands
//! in quotation marks, on the page of one line only.

use super::{Screen, NONE};
use crate::panel::others::Opened;
use crate::panel::page::In;
use crate::panel::{Panel, Res, Session};
use crate::view::{self, clean, patch, short_project, Patch};
use koval_client::events::{record, EventPage, EventQuery};
use koval_client::koval_log::pages::moment_or_ago;
use koval_client::koval_log::record::Record;
use koval_client::koval_log::tell::{counted, quoted, story, tell, Told, View};
use koval_client::lang::{Lang, Text};
use koval_client::{text, ErrorCode};
use serde_json::{json, Value};
use std::sync::Arc;

/// Lines on one page.
const LINES: usize = 50;
/// The server reads a part of a long log at a time: so many parts are asked for with one press.
const PARTS: usize = 3;

/// Whose lines.
#[derive(Default)]
enum Of {
    /// Of whoever may read everybody's.
    #[default]
    Everybody,
    /// What this person did and what is theirs.
    Own,
    Build(Box<Opened>),
}

/// What this screen shows for one session.
pub(super) struct Shown {
    lang: Lang,
    of: Of,
    query: EventQuery,
    /// The query as the reader typed it.
    typed: String,
    /// As they stand on the page.
    lines: Vec<Record>,
    told: Vec<Told>,
    /// Where the pages up to this one began.
    began: Vec<Option<String>>,
    next: Option<String>,
    picked: Option<usize>,
}

/// That of the panel's own process, until the reader chooses. Tests begin in
/// English whatever the computer speaks, and ask for Polish by the button.
fn first_language() -> Lang {
    if cfg!(test) { Lang::ENGLISH } else { Lang::from_env() }
}

impl Default for Shown {
    fn default() -> Self {
        Shown { lang: first_language(), of: Of::default(), query: EventQuery::default(), typed: String::new(), lines: vec![], told: vec![], began: vec![], next: None, picked: None }
    }
}

pub(super) fn is_action(a: &str) -> bool {
    matches!(a, "evlog" | "mylog" | "ev_here" | "ev_refresh" | "ev_next" | "ev_prev" | "ev_find" | "ev_all" | "ev_list" | "ev_leave" | "ev_lang" | "ev_person" | "ev_job" | "ev_kind")
        || a.starts_with("ev_pick:")
}

/// This screen without anything on it.
pub(super) fn empty() -> Patch {
    patch! {
        "audits" => false, "log_warn" => "", "ev_rows" => NONE, "ev_view" => "", "ev_note" => "", "ev_warn" => "",
        "ev_head" => "", "ev_whose" => "", "ev_filter" => "", "ev_what" => "", "ev_facts" => "", "ev_said" => "",
    }
}

/// A question as a person types it: `person=7 result=refused since=2h`, or only the values.
/// `all`: of everybody's lines; in their own a person has no one to look for.
fn parse(typed: &str, all: bool, now_ms: i64) -> Result<EventQuery, Text> {
    let mut q = EventQuery { all, foreign: true, ..EventQuery::default() };
    for word in typed.split_whitespace() {
        let (name, value) = match word.split_once('=') {
            Some(pair) => pair,
            None if word.len() == 36 && word.split('-').count() == 5 => ("job", word),
            None if all && word.bytes().all(|b| b.is_ascii_digit()) => ("person", word),
            None if matches!(word, "ok" | "refused" | "failed") => ("result", word),
            None if word.contains('.') => ("event", word),
            None => return Err(text!("not understood: {word}. Write for example: person=7 result=refused since=2h event=sign.in job=<id>", word = clean(word, 40))),
        };
        let wrong = || text!("not understood: {word}. Write for example: person=7 result=refused since=2h event=sign.in job=<id>", word = clean(word, 40));
        let some = |v: &str| Some(v.to_string()).filter(|v| !v.is_empty()).ok_or_else(wrong);
        match name {
            "job" => {
                koval_client::client::check_job_id(value).map_err(|_| wrong())?;
                q.job = Some(value.to_string());
            }
            "person" if all => q.person = Some(value.parse().map_err(|_| wrong())?),
            "plugin" => q.plugin = Some(some(value)?),
            "event" => q.event = Some(some(value)?),
            "result" => q.result = Some(some(value)?),
            "since" => q.since = Some(moment_or_ago(value, now_ms).ok_or_else(wrong)?),
            "until" => q.until = Some(moment_or_ago(value, now_ms).ok_or_else(wrong)?),
            _ => return Err(wrong()),
        }
    }
    Ok(q)
}

/// `2026-12-25 10:07:30` -> `12-25 10:07:30`
fn short(time: &str) -> &str {
    time.get(5..).unwrap_or(time)
}

impl Shown {
    pub(super) fn lang(&self) -> Lang {
        self.lang
    }

    pub(super) fn speak(&mut self, l: Lang) {
        self.lang = l;
    }

    pub(super) fn other_language(&mut self) {
        self.lang = if self.lang == Lang::ENGLISH { Lang::find("pl").unwrap_or(Lang::ENGLISH) } else { Lang::ENGLISH };
    }

    fn say(&self, t: Text) -> String {
        t.show(self.lang)
    }

    /// The words on the buttons and beside them.
    fn labels(&self) -> Patch {
        patch! {
            "ev_l_leave" => self.say(match &self.of {
                Of::Build(_) => text!("< Build"),
                Of::Own => text!("< More"),
                Of::Everybody => text!("< Builds"),
            }),
            "ev_l_refresh" => self.say(text!("Refresh")),
            "ev_l_next" => self.say(if self.in_order() { text!("Later") } else { text!("Older") }),
            "ev_l_prev" => self.say(if self.in_order() { text!("Earlier") } else { text!("Newer") }),
            "ev_l_all" => self.say(text!("Show all")),
            "ev_l_list" => self.say(text!("< Back")),
            "ev_l_person" => self.say(text!("This person")),
            "ev_l_job" => self.say(text!("This build")),
            "ev_l_kind" => self.say(text!("This event")),
            // The other language, in that language.
            "ev_l_lang" => if self.lang == Lang::ENGLISH { "Polski" } else { "English" },
            "ev_said" => self.say(text!("Written by others, not by KOVAL, stands in quotation marks.")),
            "ev_whose" => match &self.of {
                Of::Build(b) => b.warning(In(self.lang)),
                _ => String::new(),
            },
            "ev_head" => match &self.of {
                Of::Build(b) => {
                    let (id, project) = (clean(&b.job.id, 8), quoted(&clean(&short_project(&b.job.project), 30)));
                    self.say(text!("What happened to the build {id} of {project} (times: UTC)", id = id.trim_end_matches('~'), project))
                }
                Of::Own => self.say(text!("What you did and what is yours (UTC). Search, e.g.: result=refused since=2h")),
                Of::Everybody => self.say(text!("What everybody did (UTC). Search, e.g.: person=7 result=refused since=2h")),
            },
        }
    }

    /// The server tells one build from its beginning, everything else from the newest line.
    fn in_order(&self) -> bool {
        self.query.job.is_some()
    }

    fn view(&self) -> View {
        match &self.of {
            Of::Everybody => View::Everybody,
            Of::Build(b) if b.others() => View::Everybody,
            _ => View::Own,
        }
    }

    fn rows(&self) -> Vec<Value> {
        self.told
            .iter()
            .enumerate()
            .map(|(n, t)| {
                let color = match t.severity.as_str() {
                    "error" => "s-failed",
                    "warn" => "s-queued",
                    _ => "c-txt",
                };
                json!({"id": n.to_string(), "cells": [{"t": clean(short(&t.time), 14), "c": "c-dim"}, clean(&self.say(t.who.clone()), 16), {"t": clean(&self.say(counted(t)), 44), "c": color}]})
            })
            .collect()
    }

    /// The list with its buttons; `note` is what stands under it.
    fn list(&self, note: String) -> Patch {
        let mut p = self.labels();
        p.extend(patch! {
            "ev_view" => "list", "ev_mode" => match &self.of {
                Of::Build(_) => "build",
                Of::Own => "own",
                Of::Everybody => "all",
            }, "ev_rows" => self.rows(), "ev_note" => note, "ev_filter" => self.typed,
            "ev_next" => self.next.is_some(), "ev_prev" => self.began.len() > 1, "ev_filtered" => !self.typed.is_empty(),
        });
        p
    }

    /// What the page says beside its lines.
    fn note(&self) -> Text {
        match (self.lines.is_empty(), self.next.is_some(), self.in_order()) {
            (true, true, false) => text!("Nothing that fits in this part of the log; it is not searched to the end. Press Older to go on."),
            (true, true, true) => text!("Nothing in this part of the log yet; it is not searched to the end. Press Later to go on."),
            (true, false, false) if !self.typed.is_empty() => text!("No line of the log fits."),
            (true, false, _) => text!("The log has no line here."),
            _ => text!("Choose a line to see all of it."),
        }
    }

    fn one(&mut self, n: usize) -> Option<Patch> {
        let r = self.lines.get(self.told.get(n)?.line)?;
        self.picked = Some(n);
        let t = tell(r, self.view());
        let mut facts = Vec::new();
        for (name, value) in serde_json::to_value(r).ok()?.as_object()? {
            if !matches!(name.as_str(), "v" | "prev" | "foreign" | "text" | "nonce" | "class" | "seq") {
                facts.push(format!("{name}: {}", clean(&value.as_str().map_or_else(|| value.to_string(), str::to_string), 300)));
            }
        }
        // A build's own page has no numbers of lines.
        if r.seq > 0 {
            facts.push(format!("line: {} {}", clean(&r.class, 10), r.seq));
        }
        facts.extend(t.foreign.iter().map(|(name, words)| format!("{name}: {words}")));
        let (all, build) = (matches!(self.of, Of::Everybody), matches!(self.of, Of::Build(_)));
        Some(patch! {
            "ev_view" => "one", "ev_what" => format!("{}  {}: {}", t.time, self.say(t.who.clone()), self.say(t.what.clone())), "ev_facts" => facts.join("\n"),
            "ev_has_person" => all && r.person.is_some(), "ev_has_job" => !build && r.job.is_some(), "ev_has_kind" => !build,
            "ev_has_words" => !t.foreign.is_empty(), "ev_note" => "", "ev_warn" => "",
        })
    }
}

impl Panel {
    pub(super) async fn events(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &str) -> Res<Patch> {
        let (screen, audits) = {
            let i = s.inner.lock().unwrap();
            (i.account.screen, i.account.audits)
        };
        match action {
            "evlog" => {
                self.with_log(s, |l| *l = Shown { lang: l.lang, query: EventQuery { all: true, foreign: true, ..Default::default() }, ..Shown::default() });
                return Ok(self.first_page(s, audits).await);
            }
            "mylog" => {
                self.with_log(s, |l| *l = Shown { lang: l.lang, of: Of::Own, query: EventQuery { foreign: true, ..Default::default() }, ..Shown::default() });
                return Ok(self.first_page(s, true).await);
            }
            "ev_here" => {
                let Some(b) = s.inner.lock().unwrap().open.clone() else { return Ok(Patch::new()) };
                let others = b.others();
                self.with_log(s, |l| {
                    let query = EventQuery { all: others, job: Some(b.job.id.clone()), foreign: true, ..Default::default() };
                    *l = Shown { lang: l.lang, of: Of::Build(Box::new(b)), query, ..Shown::default() };
                });
                return Ok(self.first_page(s, !others || audits).await);
            }
            _ if screen != Screen::Events => return Ok(Patch::new()),
            _ => {}
        }
        // From here on the log of everybody only for whoever may read it.
        if !audits && self.with_log(s, |l| matches!(l.of, Of::Everybody)) {
            return Ok(self.not_allowed(s));
        }
        let search = |typed: String| {
            let now_ms = crate::panel::now().saturating_mul(1000);
            self.with_log(s, |l| match (matches!(l.of, Of::Build(_)), parse(&typed, matches!(l.of, Of::Everybody), now_ms)) {
                (true, _) => Err(Patch::new()),
                (_, Err(why)) => Err(patch! { "error" => l.say(why) }),
                (_, Ok(query)) => {
                    *l = Shown { lang: l.lang, of: std::mem::take(&mut l.of), query, typed: typed.split_whitespace().collect::<Vec<_>>().join(" "), ..Shown::default() };
                    Ok(())
                }
            })
        };
        let of_picked = |f: &dyn Fn(&Record) -> Option<String>| self.with_log(s, |l| l.picked.and_then(|n| l.told.get(n)).and_then(|t| l.lines.get(t.line)).and_then(f));
        let typed = match action {
            "ev_leave" => {
                return match self.with_log(s, |l| std::mem::take(&mut l.of)) {
                    Of::Build(b) => Ok(self.show(s, *b).await),
                    Of::Own => {
                        self.open(s, Screen::Server, "server").await;
                        Ok(Patch::new())
                    }
                    Of::Everybody => {
                        s.inner.lock().unwrap().open = None;
                        self.show_list(s, true).await
                    }
                };
            }
            "ev_lang" => {
                return Ok(self.with_log(s, |l| {
                    l.other_language();
                    let note = l.say(l.note());
                    match l.picked.and_then(|n| l.one(n)) {
                        Some(one) => l.labels().into_iter().chain(one).collect(),
                        None => l.list(note),
                    }
                }))
            }
            "ev_list" => {
                return Ok(self.with_log(s, |l| {
                    l.picked = None;
                    let note = l.say(l.note());
                    let mut p = l.list(note);
                    p.extend(patch! { "ev_what" => "", "ev_facts" => "", "error" => "" });
                    p
                }))
            }
            "ev_next" => {
                let next = self.with_log(s, |l| l.next.clone().map(|next| l.began.push(Some(next))));
                return Ok(if next.is_some() { self.load(s).await } else { Patch::new() });
            }
            "ev_prev" => {
                let more = self.with_log(s, |l| l.began.len() > 1 && l.began.pop().is_some());
                return Ok(if more { self.load(s).await } else { Patch::new() });
            }
            "ev_refresh" => return Ok(self.first_page(s, true).await),
            "ev_find" => Some(typed.chars().take(300).collect()),
            "ev_all" => Some(String::new()),
            "ev_person" => of_picked(&|r| r.person.map(|n| format!("person={n}"))),
            "ev_job" => of_picked(&|r| r.job.as_ref().map(|j| format!("job={j}"))),
            "ev_kind" => of_picked(&|r| Some(format!("event={}", r.event))),
            a => {
                let n = a.strip_prefix("ev_pick:").and_then(|n| n.parse().ok());
                return Ok(n.and_then(|n| self.with_log(s, |l| l.one(n))).unwrap_or_default());
            }
        };
        let Some(typed) = typed else { return Ok(Patch::new()) };
        Ok(match search(typed) {
            Ok(()) => self.first_page(s, true).await,
            Err(p) => p,
        })
    }

    fn with_log<T>(&self, s: &Session, f: impl FnOnce(&mut Shown) -> T) -> T {
        f(&mut s.inner.lock().unwrap().account.log)
    }

    /// Nobody without the right gets here by the buttons; the right may have been taken away since.
    fn not_allowed(&self, s: &Session) -> Patch {
        s.inner.lock().unwrap().account.audits = false;
        self.with_log(s, |l| {
            *l = Shown { lang: l.lang, ..Shown::default() };
            let mut p = l.labels();
            p.extend(patch! {
                "screen" => "events", "ev_view" => "denied", "ev_rows" => NONE, "ev_what" => "", "ev_facts" => "", "ev_note" => "", "ev_warn" => "", "audits" => false,
                "error" => l.say(text!("Your login may not read the event log of everybody (the right audit.read). What happened to a build of yours stands on its page.")),
            });
            p
        })
    }

    async fn first_page(self: &Arc<Self>, s: &Arc<Session>, allowed: bool) -> Patch {
        let first = self.with_log(s, |l| {
            (l.lines, l.told, l.began, l.next, l.picked) = (vec![], vec![], vec![None], None, None);
            let mut p = l.list(l.say(text!("Loading...")));
            p.extend(patch! { "screen" => "events", "ev_warn" => "", "ev_what" => "", "ev_facts" => "" });
            p
        });
        if !self.enter_screen(s, Screen::Events, first).await {
            return Patch::new();
        }
        if !allowed {
            return self.not_allowed(s);
        }
        self.load(s).await
    }

    /// The page that the last entry of `began` names.
    async fn load(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        let nav = s.nav();
        let (query, mut cursor) = self.with_log(s, |l| (EventQuery { limit: Some(LINES), ..l.query.clone() }, l.began.last().cloned().flatten()));
        let mut got: Res<EventPage> = Ok(EventPage { events: vec![], next: None, damaged: None, writable: true });
        for _ in 0..PARTS {
            let (q, from) = (query.clone(), cursor.clone());
            let part = self.ask(s, move |c| c.events(&q, from.as_deref())).await;
            got = match (got, part) {
                (Ok(before), Ok(mut page)) => {
                    page.damaged = page.damaged.max(before.damaged);
                    Ok(page)
                }
                // What is already found out is not lost: the next press goes on from there.
                (Ok(before), Err(e)) if e.code == ErrorCode::RateLimited && before.next.is_some() => Ok(before),
                (_, part) => part,
            };
            match &got {
                Ok(page) if page.events.is_empty() && page.next.is_some() && s.nav() == nav => cursor = page.next.clone(),
                _ => break,
            }
        }
        if s.nav() != nav {
            return Patch::new();
        }
        let page = match got {
            Ok(page) => page,
            Err(e) if e.code == ErrorCode::Forbidden => return self.not_allowed(s),
            Err(e) => {
                let mut p = self.failed(s, &e);
                let what = match e.code {
                    ErrorCode::RateLimited => text!("The server has too much to do now. Press Refresh in a moment."),
                    ErrorCode::NotFound => text!("The server does not know this build, or is too old to show its log."),
                    ErrorCode::BadRequest => text!("The server does not understand this question; change it."),
                    _ => text!("The log could not be loaded. Press Refresh."),
                };
                if e.code == ErrorCode::RateLimited {
                    p.insert("error".into(), "".into());
                }
                // After a logout the page says so already.
                if p.get("authed") != Some(&json!(false)) {
                    let note = self.with_log(s, |l| l.list(l.say(what)));
                    p.extend(note);
                }
                return p;
            }
        };
        self.with_log(s, |l| {
            // Told in the order of time, shown in the order of the server.
            let newest_first = !l.in_order();
            l.lines = page.events.iter().map(record).collect();
            if newest_first {
                l.lines.reverse();
            }
            l.told = story(&l.lines, l.view());
            if newest_first {
                l.told.reverse();
            }
            (l.next, l.picked) = (page.next, None);
            let warn = match (page.damaged == Some(true), page.writable) {
                (true, true) => l.say(text!("THE LOG IS DAMAGED. On the server: server admin log check")),
                (_, false) => l.say(text!("THE LOG CANNOT BE WRITTEN: no new build and no new right until repaired.")),
                _ => String::new(),
            };
            let mut p = view::cleared();
            p.extend(l.list(l.say(l.note())));
            p.extend(patch! { "ev_warn" => warn, "ev_what" => "", "ev_facts" => "" });
            p
        })
    }
}
