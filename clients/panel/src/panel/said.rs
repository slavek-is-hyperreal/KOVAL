//! What the plugins in use say about one build (docs/api.md, "The interface of
//! a plugin"): any of them, by the addresses that KOVAL names. An answer is the
//! plugin's words and those of the programs that it read, so the head says on
//! every page whose they are, each word stands in quotes, and what KOVAL itself
//! says stands outside of the text.

use super::account::Screen;
use super::others::Opened;
use super::page::{lang, room, In, Pages, Sheet};
use super::{Inner, Panel, Session};
use crate::view::{clean, short_project, Patch};
use koval_client::client::{plugin_path, PluginQuestion};
use koval_client::lang::plain::contained;
use koval_client::{text, ErrorCode, KovalError};
use serde_json::{json, Value};
use std::sync::Arc;

/// How deep a value is unfolded; what lies deeper stands in one line.
const DEPTH: usize = 3;

/// An address of a plugin, with the build in its place.
#[derive(Clone)]
struct Address {
    plugin: String,
    version: String,
    name: String,
    method: String,
    path: String,
}

#[derive(Default)]
pub(super) struct State {
    of: Option<Opened>,
    loading: bool,
    problem: Option<String>,
    all: Vec<Address>,
    /// Addresses that want an answer first to what they are to look for.
    asking: usize,
    picked: Option<Address>,
    answer: Option<Value>,
    /// Entries of the list that stood on the pages before.
    before: u64,
    pages: Pages,
}

fn word<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or("")
}

fn items<'a>(v: &'a Value, field: &str) -> &'a [Value] {
    v[field].as_array().map_or(&[], Vec::as_slice)
}

/// Words of a plugin of one line, in quotes that they cannot close.
fn quoted(s: &str) -> String {
    format!("\"{}\"", contained(&clean(&s.replace('"', "'"), 1000)))
}

fn plain(v: &Value) -> Option<String> {
    Some(match v {
        Value::String(s) => quoted(s),
        Value::Array(a) => a.iter().map(plain).collect::<Option<Vec<_>>>()?.join(", "),
        Value::Object(_) => return None,
        other => other.to_string(),
    })
}

/// One line for each field.
fn unfold(name: &str, v: &Value, deep: usize, out: &mut Vec<String>) {
    let (pad, name) = ("  ".repeat(deep), if name.is_empty() { String::new() } else { format!("{}: ", clean(name, 60)) });
    match (plain(v), v) {
        (Some(line), _) => out.push(format!("{pad}{name}{}", if line.is_empty() { "-" } else { &line })),
        _ if deep >= DEPTH => out.push(format!("{pad}{name}{}", quoted(&v.to_string()))),
        (_, Value::Object(o)) => {
            out.push(format!("{pad}{}", if name.is_empty() { "-" } else { name.trim_end() }));
            o.iter().for_each(|(k, v)| unfold(k, v, deep + 1, out));
        }
        (_, Value::Array(a)) => {
            out.push(format!("{pad}{}", name.trim_end()));
            a.iter().for_each(|v| unfold("", v, deep + 1, out));
        }
        _ => {}
    }
}

/// `before`: so many entries stood on the pages before.
fn words(answer: &Value, before: u64, l: In) -> String {
    let mut out = Vec::new();
    match answer["items"].as_array() {
        Some(list) if list.is_empty() => out.push(l.say(text!("(an empty list)"))),
        Some(list) => list.iter().zip(before + 1..).for_each(|(v, n)| match v {
            Value::Object(o) => {
                out.push(format!("{n}."));
                o.iter().for_each(|(k, v)| unfold(k, v, 1, &mut out));
            }
            v => unfold(&format!("{n}"), v, 0, &mut out),
        }),
        None => unfold("", &answer["value"], 0, &mut out),
    }
    out.join("\n")
}

/// The addresses about a build that this person may ask for it, and how many
/// more there are that need a question first.
fn addresses(all: &Value, of: &Opened) -> (Vec<Address>, usize) {
    let (mut out, mut asking) = (Vec::new(), 0);
    for p in items(all, "plugins") {
        for r in items(p, "routes").iter().filter(|r| r["job"].is_string() && r[if of.others() { "all" } else { "own" }] == true) {
            if !items(r, "required_filter").is_empty() {
                asking += 1;
            } else if let Ok(path) = plugin_path(r, Some(&of.job.id)) {
                out.push(Address { plugin: word(p, "id").into(), version: word(p, "version").into(), name: word(r, "id").into(), method: word(r, "method").into(), path });
            }
        }
    }
    (out, asking)
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, a) = (lang(i), &i.said);
    let mut s = Sheet { can: vec!["back"], ..Sheet::default() };
    let Some(of) = &a.of else { return s };
    (s.head, s.bad) = (a.head(of, l), a.bad(of, l));
    if a.loading {
        s.note = l.say(text!("Loading..."));
        return s;
    }
    if let Some(why) = &a.problem {
        s.bad = under(s.bad, why.clone());
        s.can.push("refresh");
        return s;
    }
    if let Some(v) = &a.answer {
        s.text = a.pages.text();
        a.pages.buttons(&mut s.can);
        let mut note = vec![a.pages.note(l)];
        if let Some(list) = v["items"].as_array() {
            let (shown, total) = (list.len(), v["total"].as_u64().unwrap_or(0));
            note.push(l.say(text!("Entries here: {shown} of {total}.", shown, total)));
        }
        if v["next"].is_u64() {
            s.can.push("entries");
        }
        s.note = note.join(" ").trim().to_string();
        return s;
    }
    if !a.all.is_empty() {
        s.table = "menu";
        s.rows = a.all.iter().enumerate().map(|(n, p)| json!({"id": n.to_string(), "cells": [clean(&p.plugin, 16), {"t": clean(&p.name, 60), "c": "c-dim"}]})).collect();
    }
    s.note = if a.all.is_empty() { l.say(text!("No plugin in use has anything about this build that you may ask for. An administrator lets a role ask when they let a plugin in.")) } else { l.say(text!("Choose what to ask. No program of the plugin runs for it: KOVAL gives what it kept from the build.")) };
    if a.asking > 0 {
        s.note += &format!(" {}", l.say(text!("{count} more need a question of their own: koval plugin call", count = a.asking)));
    }
    s
}

/// Two warnings, each on lines of its own.
fn under(first: String, second: String) -> String {
    [first, second].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
}

impl State {
    pub fn again(&mut self, l: In) {
        if let Some((v, of)) = self.answer.as_ref().zip(self.of.as_ref()) {
            self.pages = Pages::new(&words(v, self.before, l), room(&self.head(of, l), &self.bad(of, l)));
        }
    }

    fn head(&self, of: &Opened, l: In) -> String {
        match &self.picked {
            Some(p) => {
                // The version that has answered; it may be newer than the list.
                let version = self.answer.as_ref().and_then(|v| v["plugin"]["version"].as_str()).unwrap_or(&p.version);
                l.say(text!("The plugin {name} {version} says this ({address}), not KOVAL:", name = clean(&p.plugin, 40), version = clean(version, 20), address = clean(&p.name, 40)))
            }
            None => l.say(text!("What plugins say about the build {id} of {project}", id = clean(&of.job.id, 8).trim_end_matches('~'), project = quoted(&short_project(&of.job.project)))),
        }
    }

    fn bad(&self, of: &Opened, l: In) -> String {
        let partly = self.answer.as_ref().is_some_and(|v| v["complete"] == false);
        under(of.warning(l), if partly { l.say(text!("! This is NOT ALL: a file was not read in full, or only the first findings of a file are listed.")) } else { String::new() })
    }
}

impl Panel {
    /// The addresses, for the build of the report.
    pub(super) async fn open_said(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            let Some(of) = i.report.job.clone() else { return Patch::new() };
            i.said = State { of: Some(of), loading: true, ..State::default() };
        }
        if !self.open(s, Screen::Said, "said").await {
            return Patch::new();
        }
        let nav = s.nav();
        let got = self.ask(s, |c| c.plugins()).await;
        self.answered(s, nav, got, |a, v, _| {
            let Some(of) = &a.of else { return };
            (a.all, a.asking) = addresses(&v, of);
        })
    }

    /// Puts an answer of KOVAL on the screen, when the person is still there.
    fn answered(&self, s: &Session, nav: u64, got: Result<Value, KovalError>, take: impl FnOnce(&mut State, Value, In)) -> Patch {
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
            i.said.loading = false;
            match got {
                Ok(v) => take(&mut i.said, v, l),
                Err(e) => i.said.problem = Some(l.trouble(&e)),
            }
        }
        self.draw(s)
    }

    async fn ask_plugin(self: &Arc<Self>, s: &Arc<Session>, p: Address, after: Option<u64>) -> Patch {
        let others = {
            let a = &mut s.inner.lock().unwrap().said;
            (a.loading, a.problem, a.answer, a.picked) = (true, None, None, Some(p.clone()));
            a.of.as_ref().is_some_and(Opened::others)
        };
        let nav = s.nav();
        let first = self.draw(s);
        if !self.push(s, &first).await {
            return Patch::new();
        }
        // Only a list takes a question, and KOVAL cuts one into pages by itself.
        let q = PluginQuestion { after, ..PluginQuestion::default() };
        let got = self.ask(s, move |c| c.call_plugin(others, &p.method, &p.path, &q)).await;
        self.answered(s, nav, got, |a, v, l| {
            (a.answer, a.before) = (Some(v), after.unwrap_or(0));
            a.again(l);
        })
    }

    pub(super) async fn said(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Patch {
        let (picked, after) = {
            let a = &s.inner.lock().unwrap().said;
            (a.picked.clone(), a.answer.as_ref().and_then(|v| v["next"].as_u64()))
        };
        match (action, picked) {
            ("x_back", None) => return self.open_report(s).await,
            ("x_back", Some(_)) => {
                let a = &mut s.inner.lock().unwrap().said;
                (a.picked, a.answer, a.problem, a.loading) = (None, None, None, false);
            }
            ("x_refresh", None) => return self.open_said(s).await,
            ("x_refresh", Some(p)) => return self.ask_plugin(s, p, None).await,
            ("x_entries", Some(p)) if after.is_some() => return self.ask_plugin(s, p, after).await,
            ("x_next" | "x_prev", _) => s.inner.lock().unwrap().said.pages.turn(action == "x_next"),
            (a, None) => {
                let n = a.strip_prefix("x_pick:").and_then(|n| n.parse::<usize>().ok());
                let Some(p) = n.and_then(|n| s.inner.lock().unwrap().said.all.get(n).cloned()) else { return Patch::new() };
                return self.ask_plugin(s, p, None).await;
            }
            _ => return Patch::new(),
        }
        self.draw(s)
    }
}
