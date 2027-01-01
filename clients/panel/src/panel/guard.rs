//! KOVAL Guard in the panel (docs/guard.md): the word in the list of builds,
//! what was found in one build, and the screen of open alerts with the state of
//! the data, in the reader's language. From an alert the newest commit is
//! compared again, and one advisory can be accepted for a time. KOVAL decides;
//! nothing here says that something is safe. Advisory titles and the names of
//! parts are strangers' words: `clean`.

use super::{Panel, Res, Session};
use crate::view::{self, clean, patch, short_project, Patch};
use koval_client::lang::{Lang, Text};
use koval_client::{text, ErrorCode, JobStatusView};
use schema::guard::{GuardAlert, GuardDatabase, GuardExceptionRequest, GuardFinding, GuardReport, GuardStatus, GuardSummary};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Findings in the facts above a log; the log needs the room.
const SHOWN: usize = 4;
const MAX_ROWS: usize = 200;
/// The days that the form offers.
const DAYS: i64 = 30;

/// What this screen holds for one session.
#[derive(Default)]
pub(super) struct State {
    /// From the rights of the login: what the buttons offer. KOVAL checks again.
    pub(super) sees_all: bool,
    allows: bool,
    pub(super) allows_all: bool,
    /// May build, and so end an exception of their own.
    pub(super) builds: bool,
    /// Everybody's alerts, not one's own.
    everybody: bool,
    status: GuardStatus,
    alerts: Vec<GuardAlert>,
    picked: Option<String>,
    /// What was just done, or what the check of the newest commit said.
    said: Option<Said>,
    /// Counts each opening and leaving of the screen: an answer belongs to the
    /// visit that asked. Another language is the same visit.
    visit: u64,
    /// Until the first answer nothing is known, not even that there is nothing.
    loading: bool,
    /// The form is open.
    form: bool,
    /// The day and the reason of an exception for everybody that waits for a yes.
    sure: Option<(String, String)>,
}

enum Said {
    Checking,
    Checked { commit: String, report: Box<GuardReport> },
    Allowed { until: String, everybody: bool },
}

/// An alert has the same number for everybody who builds the program, so a row
/// of somebody else's names the account too.
fn row_id(a: &GuardAlert) -> String {
    let account = a.owner.as_deref().and_then(|o| o.split(' ').next()).map(|n| format!(".{n}")).unwrap_or_default();
    clean(&a.id, 20) + &clean(&account, 20)
}

impl State {
    pub(super) fn new(rights: &HashMap<String, String>) -> State {
        let has = |name: &str, scope: &str| rights.get(name).is_some_and(|s| s == scope || s == "all");
        State { sees_all: has("job.read", "all"), allows: has("guard.allow", "own"), allows_all: has("guard.allow", "all"), builds: has("job.create", "own"), ..State::default() }
    }

    /// On the way to another screen: nothing here is picked or half done.
    pub(super) fn leave(&mut self) {
        self.visit += 1;
        self.close();
    }

    /// Back to the list.
    fn close(&mut self) {
        (self.picked, self.said, self.form, self.sure) = (None, None, false, None);
    }

    fn picked(&self) -> Option<&GuardAlert> {
        self.alerts.iter().find(|a| Some(row_id(a)) == self.picked)
    }
}

pub(super) fn is_action(a: &str) -> bool {
    matches!(a, "guard" | "gd_back" | "gd_lang" | "gd_all" | "gd_own" | "gd_form" | "gd_one" | "gd_allow" | "gd_allow_all" | "gd_allow_yes" | "gd_allow_no" | "gd_check") || a.starts_with("gd_pick:")
}

/// Changes something in KOVAL, or makes it work: one at a time.
pub(super) fn changes(a: &str) -> bool {
    matches!(a, "gd_allow" | "gd_allow_yes" | "gd_check")
}

/// These screens without anything on them.
pub fn cleared() -> Patch {
    patch! { "gd_view" => "", "gd_alert" => "", "gd_facts" => "", "gd_said" => "", "gd_sure" => "", "gd_until" => "", "gd_reason" => "" }
}

/// Nothing of this screen is left when the login ends.
pub(super) fn empty() -> Patch {
    patch! {
        "gd_alerts" => Vec::<String>::new(), "gd_head" => "", "gd_note" => "", "gd_state" => "", "gd_state_bad" => "", "gd_table" => "",
        "gd_can_allow" => false, "gd_can_all" => false, "gd_only_all" => false, "gd_can_everybody" => false, "gd_can_own" => false,
    }
}

/// The column of the build list (ideas/panel-ux.md, 4), in English.
#[cfg(test)]
pub fn cell(g: Option<&GuardSummary>) -> Value {
    cell_in(g, Lang::ENGLISH)
}

/// The same in the reader's language. The column has 13 characters, with the
/// mark of old data.
pub fn cell_in(g: Option<&GuardSummary>, lang: Lang) -> Value {
    let none = GuardSummary { verdict: "not_checked".into(), ..Default::default() };
    let g = g.unwrap_or(&none);
    let (text, class) = match g.verdict.as_str() {
        "refused" => (text!("refused"), "s-failed"),
        "found" => (text!("found {count}", count = g.found), "s-failed"),
        "allowed" => (text!("allowed {count}", count = g.allowed), "s-queued"),
        "none_known" => (text!("none known"), "c-dim"),
        "none_known_partial" if g.unknown == 0 => (text!("not all read"), "c-dim"),
        "none_known_partial" => (text!("{count} unknown", count = g.unknown), "c-dim"),
        "nothing_identified" => (text!("all unknown"), "c-dim"),
        "not_checked" => (text!("not checked"), "c-dim"),
        other => (Text::verbatim(clean(other, 12)), "c-dim"),
    };
    let text = text.show(lang);
    json!({"t": if g.stale { format!("{text} *") } else { text }, "c": class})
}

fn worst_first(f: &GuardFinding) -> (bool, usize) {
    (f.kind != "malicious", ["critical", "high", "unrated", "medium", "low"].iter().position(|s| *s == f.severity).unwrap_or(2))
}

fn part(f: &GuardFinding) -> String {
    clean(&format!("{} {}", f.component, f.version.as_deref().unwrap_or("")), 40)
}

/// Says texts in one language.
#[derive(Clone, Copy)]
struct In(Lang);

impl In {
    fn say(self, t: Text) -> String {
        t.show(self.0)
    }

    fn severity(self, f: &GuardFinding) -> String {
        match (f.kind.as_str(), f.severity.as_str()) {
            ("malicious", _) => self.say(text!("MALICIOUS")),
            (_, "critical") => self.say(text!("critical")),
            (_, "high") => self.say(text!("high")),
            (_, "medium") => self.say(text!("medium")),
            (_, "low") => self.say(text!("low")),
            (_, "unrated") => self.say(text!("not rated")),
            (_, s) => clean(s, 10),
        }
    }

    /// What a person can do about it.
    fn todo(self, f: &GuardFinding) -> String {
        match (f.kind.as_str(), &f.update_to) {
            _ if f.possible => self.say(text!("look at the copy of {part}", part = part(f))),
            ("malicious", _) => self.say(text!("REMOVE {part}", part = part(f))),
            (_, Some(to)) => clean(&self.say(text!("update {part} > {to}", part = part(f), to)), 60),
            ("vulnerability", None) if !f.fixed.is_empty() => self.say(text!("no full fix: {part}", part = part(f))),
            ("notice", None) => self.say(text!("notice: {part}", part = part(f))),
            _ => self.say(text!("no fix yet: {part}", part = part(f))),
        }
    }

    fn data(self, d: &GuardDatabase) -> String {
        match (d.state.as_str(), &d.fetched_at) {
            ("ok", Some(at)) => {
                let at = clean(&at.replace('T', " "), 16);
                self.say(if d.stale { text!("OLD DATA: advisories of {at} UTC", at) } else { text!("Advisories of {at} UTC", at) })
            }
            ("damaged", _) => self.say(text!("The advisories on the server are DAMAGED: nothing is compared")),
            _ => self.say(text!("There are NO advisories on the server: nothing is compared")),
        }
    }

    /// The verdict in one line, and whether it is a bad one.
    fn verdict(self, r: &GuardReport) -> (String, bool) {
        let allowed = r.findings.iter().filter(|f| f.allowed.is_some()).count();
        let open = r.findings.iter().filter(|f| f.allowed.is_none()).count().max(r.findings_count.saturating_sub(allowed));
        let policy = clean(&r.policy, 5);
        let said = match r.verdict.as_str() {
            "refused" if r.code.as_deref() == Some("KV-G0002") => text!("GUARD: REFUSED, it could not be checked. Nothing was built."),
            "refused" => text!("GUARD: REFUSED by the policy ({policy}). Nothing was built.", policy),
            "found" => text!("GUARD: known advisories: {count} (policy: {policy}).", count = open, policy),
            "allowed" => text!("GUARD: only advisories that are allowed for a time."),
            "none_known" => text!("Guard: no known advisory for the {count} parts that were identified.", count = r.compared),
            "none_known_partial" if r.not_compared_count == 0 => text!("Guard: no known advisory for {count} identified parts, but not all advisories or lists could be read.", count = r.compared),
            "none_known_partial" => text!("Guard: no known advisory for {count} identified parts; {unknown} were not identified.", count = r.compared, unknown = r.not_compared_count),
            "nothing_identified" => text!("Guard: no part was identified, so nothing was compared."),
            _ => text!("Guard: not checked."),
        };
        (self.say(said), matches!(r.verdict.as_str(), "refused" | "found") || r.database.stale)
    }

    fn findings(self, r: &GuardReport) -> Vec<String> {
        let mut lines = Vec::new();
        for f in r.findings.iter().take(SHOWN) {
            let mut more = self.severity(f);
            if f.tests_only {
                more += &format!(", {}", self.say(text!("only for tests")));
            }
            if let Some(a) = &f.allowed {
                more += &format!(", {}", self.say(text!("allowed until {day}", day = clean(&a.until, 10))));
            }
            lines.push(format!("  {}  {} ({more})", self.todo(f), clean(&f.id, 24)));
        }
        if r.findings_count > SHOWN {
            lines.push(self.say(text!("  and {count} more: koval job status", count = r.findings_count - SHOWN)));
        }
        lines
    }
}

/// The lines about Guard in the facts of one build: today's verdict, except
/// that a refused build stays refused.
pub(super) fn facts(s: &JobStatusView, lang: Lang) -> Patch {
    let l = In(lang);
    let Some(then) = &s.guard else { return patch! { "d_guard" => "", "d_guard_bad" => "" } };
    let now = s.guard_now.as_ref().map(|n| &n.report).filter(|_| !then.refused);
    let r: &GuardReport = now.unwrap_or(then);
    let (head, bad) = l.verdict(r);
    let since = if now.is_some() { format!(" {}", l.say(text!("Found or changed since the build."))) } else { String::new() };
    let mut lines = vec![format!("{head}{since} {}.", l.data(&r.database))];
    lines.extend(l.findings(r));
    let text = lines.join("\n");
    if bad { patch! { "d_guard_bad" => text, "d_guard" => "" } } else { patch! { "d_guard" => text, "d_guard_bad" => "" } }
}

impl In {
    fn labels(self, g: &State) -> Patch {
        let table = format!("{}{}", if self.0 == Lang::ENGLISH { "en" } else { "pl" }, if g.everybody { "_all" } else { "" });
        patch! {
            "gd_table" => table,
            "gd_title" => self.say(text!("Guard: known vulnerabilities")),
            "gd_l_builds" => self.say(text!("< Builds")),
            "gd_l_refresh" => self.say(text!("Refresh")),
            "gd_l_allowed" => self.say(text!("Allowed")),
            "gd_l_back" => self.say(text!("< Back")),
            "gd_l_everybody" => self.say(text!("Everybody's")),
            "gd_l_own" => self.say(text!("Only mine")),
            "gd_l_check" => self.say(text!("Check newest commit")),
            "gd_l_form" => self.say(text!("Allow until...")),
            "gd_l_allow" => self.say(text!("Allow for me")),
            "gd_l_allow_all" => self.say(text!("Allow for all")),
            "gd_l_allow_yes" => self.say(text!("Yes, for everybody")),
            "gd_l_until" => self.say(text!("Last day (year-month-day, at most 90 days ahead):")),
            "gd_l_reason" => self.say(text!("Why (10 to 200 characters; everybody who builds the program can read it):")),
            "gd_l_warn" => self.say(text!("This repairs nothing: the vulnerability stays in the program.")),
            // The other language, in that language.
            "gd_l_lang" => if self.0 == Lang::ENGLISH { "Polski" } else { "English" },
            "gd_can_everybody" => g.sees_all && !g.everybody,
            "gd_can_own" => g.everybody,
        }
    }

    /// The server's own images, for whoever is shown them.
    fn own_things(self, s: &GuardStatus) -> Option<(String, bool)> {
        let own = s.server.as_ref()?;
        let unread = own.things.iter().any(|t| t.problem.is_some());
        let mut said = match own.findings_count {
            0 if own.complete() => return Some((self.say(text!("The server's build images: nothing known that Debian has repaired.")), false)),
            0 => String::new(),
            n => self.say(text!("The server's build images have {count} known vulnerabilities with a repair: koval guard status.", count = n)) + " ",
        };
        if unread {
            said += &self.say(text!("One of the server's build images could not be read: koval guard status."));
        } else if !own.complete() {
            said += &self.say(text!("The server's build images could NOT be compared completely: koval guard status."));
        }
        Some((said.trim_end().to_string(), true))
    }

    /// The screen: the state of the data, the policy, and one row for each alert.
    fn list(self, g: &State) -> Patch {
        if g.loading {
            let mut p = self.labels(g);
            p.extend(patch! { "gd_view" => "list", "gd_head" => self.say(text!("Loading...")), "gd_note" => "", "gd_state" => "", "gd_state_bad" => "", "gd_alerts" => Vec::<Value>::new() });
            return p;
        }
        let (s, alerts) = (&g.status, &g.alerts);
        let programs: std::collections::BTreeSet<_> = alerts.iter().map(|a| (&a.owner, &a.program)).collect();
        let head = match programs.len() {
            0 => self.say(text!("No open alerts.")),
            n => self.say(text!("Built programs with known advisories: {count}.", count = n)),
        };
        let update = match &s.last_update {
            None => self.say(text!("No update has left a word: is koval-advisories.timer running?")),
            Some(u) if u.ok => self.say(text!("Last look at the source: {at} UTC.", at = clean(&u.tried_at.replace('T', " "), 16))),
            Some(u) => self.say(text!("The last update FAILED ({why}); the older copy is in use.", why = clean(&u.problems.join("; "), 90))),
        };
        let own = self.own_things(s);
        let wrong = s.database.stale || s.database.state != "ok" || s.last_update.as_ref().is_none_or(|u| !u.ok) || !s.taken_back.is_empty() || own.as_ref().is_some_and(|o| o.1);
        let mut state = format!("{}. {update}", self.data(&s.database));
        if !s.taken_back.is_empty() {
            state += &format!(" {}", self.say(text!("The advisories took back {count} of what was found here: look with koval guard status.", count = s.taken_back.len())));
        }
        state.extend(own.map(|o| format!(" {}", o.0)));
        let rows: Vec<Value> = alerts
            .iter()
            .take(MAX_ROWS)
            .map(|a| {
                let last = if g.everybody { a.owner.as_deref().unwrap_or("") } else { &a.finding.id };
                json!({"id": row_id(a), "cells": [
                    {"t": self.severity(&a.finding), "c": if worst_first(&a.finding).1 < 2 || a.finding.kind == "malicious" { "s-failed" } else { "s-queued" }},
                    clean(&self.todo(&a.finding), 34),
                    clean(&short_project(&a.program.project), 14),
                    {"t": clean(last, 18), "c": "c-dim"},
                ]})
            })
            .collect();
        let mut note = self.say(text!("Only published problems in identified parts are found."));
        if s.builds_without_list > 0 {
            note += &format!(" {}", self.say(text!("Older builds without a list of parts: {count}.", count = s.builds_without_list)));
        }
        if alerts.len() > MAX_ROWS {
            note += &format!(" {}", self.say(text!("More: koval guard alerts")));
        }
        let mut p = self.labels(g);
        p.extend(patch! {
            "gd_view" => "list", "gd_head" => format!("{head} {}", self.say(text!("Policy: {policy}.", policy = clean(&s.policy, 5)))), "gd_note" => note,
            "gd_state" => if wrong { "" } else { state.as_str() }, "gd_state_bad" => if wrong { state.as_str() } else { "" },
            "gd_alerts" => rows, "error" => "", "gd_can_allow" => false, "gd_can_all" => false, "gd_only_all" => false,
        });
        p
    }

    fn one(self, g: &State) -> Patch {
        let Some(a) = g.picked() else { return Patch::new() };
        let f = &a.finding;
        let names = clean(&std::iter::once(&f.id).chain(&f.aliases).cloned().collect::<Vec<_>>().join(", "), 60);
        let mut lines = vec![self.say(text!("Program:   {name}", name = clean(&a.program.project, 64)))];
        lines.extend(a.owner.as_ref().map(|who| self.say(text!("Person:    account {who}", who = clean(who, 50)))));
        lines.push(self.say(text!("Advisory:  {names}   Severity: {severity}", names, severity = self.severity(f))));
        lines.push(self.say(text!("Says:      \"{words}\"", words = clean(&f.summary, 200))));
        lines.push(format!("           {}", clean(&f.url, 90)));
        lines.push(" ".into());
        lines.push(self.say(text!("Newest builds that have it:")));
        for b in a.builds.iter().take(5) {
            lines.push(format!("  {}  {}  {}", clean(b.finished_at.as_deref().unwrap_or(""), 10), clean(view::short_ref(&b.git_ref), 24), clean(&b.job, 36)));
        }
        lines.push(" ".into());
        if f.tests_only {
            lines.push(self.say(text!("Only the tests of the project use this part: it does not get into the program.")));
        }
        match (f.kind.as_str(), &f.update_to) {
            ("malicious", _) => lines.push(self.say(text!("Remove the package. It cannot be allowed. Examine a machine that ran this program."))),
            (_, Some(to)) => match command(&f.component, to) {
                Some(command) => {
                    lines.push(self.say(text!("In the project, then commit Cargo.lock and build again:")));
                    lines.push(format!("  {command}"));
                }
                None => lines.push(self.say(text!("Repaired in {versions}.", versions = clean(to, 60)))),
            },
            _ if !f.fixed.is_empty() => {
                let versions = clean(&f.fixed.iter().take(3).cloned().collect::<Vec<_>>().join(", "), 60);
                lines.push(self.say(text!("This one is repaired in {versions}. No version is known that ends everything known about this part.", versions)));
            }
            _ => lines.push(self.say(text!("No repaired version yet."))),
        }
        lines.push(self.say(text!("A new build does not change copies that are already installed.")));
        // Of somebody else's program only everybody's exception would help them, and
        // under the server's own `deny` no other counts.
        let strict = g.status.policy == "deny";
        let (own, all) = (g.allows && a.owner.is_none() && !strict, g.allows_all);
        if strict && !all {
            lines.push(self.say(text!("The server's policy is deny: only an administrator can allow it, for everybody.")));
        }
        let malicious = f.kind == "malicious";
        let mut p = self.labels(g);
        p.extend(patch! {
            "gd_view" => "one", "gd_alert" => format!("{}  {}", clean(&a.id, 20), self.todo(f)), "gd_facts" => lines.join("\n"), "gd_said" => self.said(g),
            "gd_can_allow" => own && !malicious, "gd_can_all" => all && !malicious,
            // The way to the form when only everybody's is possible.
            "gd_only_all" => all && !own && !malicious, "error" => "",
        });
        p
    }

    /// Asked before an exception for everybody.
    fn sure(self, a: &GuardAlert, until: &str) -> String {
        let (id, part, program) = (clean(&a.finding.id, 30), part(&a.finding), clean(&a.program.project, 64));
        self.say(text!("Allow {id} in {part} until {day} for EVERYBODY who builds {program}?", id, part, day = clean(until, 10), program))
    }

    fn said(self, g: &State) -> String {
        match &g.said {
            None => String::new(),
            Some(Said::Checking) => self.say(text!("The newest commit is being fetched and compared. Nothing is built.")),
            Some(Said::Checked { commit, report }) => {
                let mut lines = vec![format!("{} {}", self.say(text!("Newest commit {commit}:", commit = clean(&commit.chars().take(12).collect::<String>(), 12))), self.verdict(report).0)];
                lines.extend(self.findings(report));
                lines.join("\n")
            }
            Some(Said::Allowed { until, everybody }) => {
                let until = clean(until, 10);
                self.say(if *everybody { text!("Allowed until {day} for everybody who builds this program. The alert closes by itself.", day = until) } else { text!("Allowed until {day} for your builds of this program. The alert closes by itself.", day = until) })
            }
        }
    }
}

/// The line that repairs a part. `None` when one of its words is no word of a
/// command: an option, or a text that hides something. Nothing is ever cut off.
fn command(name: &str, to: &str) -> Option<String> {
    let word = |s: &str| koval_client::lang::plain::shell_word(s).filter(|_| !s.starts_with('-'));
    Some(format!("cargo update -p {} --precise {}", word(name)?, word(to)?))
}

impl Panel {
    /// The screen as the state has it now.
    fn guard_screen(s: &Session) -> Patch {
        let mut i = s.inner.lock().unwrap();
        (i.guard.form, i.guard.sure) = (false, None);
        let l = In(i.account.lang());
        if i.guard.picked().is_some() { l.one(&i.guard) } else { l.list(&i.guard) }
    }

    pub(super) async fn guard(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Res<Patch> {
        let word = |k: &str| typed.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
        match action {
            "guard" | "gd_all" | "gd_own" => self.guard_load(s, action).await,
            "gd_lang" => {
                s.inner.lock().unwrap().account.other_language();
                Ok(Self::guard_screen(s))
            }
            "gd_back" => {
                let mut i = s.inner.lock().unwrap();
                i.guard.close();
                drop(i);
                let mut p = view::cleared();
                p.extend(Self::guard_screen(s));
                Ok(p)
            }
            // From the form back to the alert.
            "gd_one" => Ok(Self::guard_screen(s)),
            "gd_form" => {
                let mut i = s.inner.lock().unwrap();
                if i.guard.picked().is_none() || !(i.guard.allows || i.guard.allows_all) {
                    return Ok(Patch::new());
                }
                i.guard.form = true;
                Ok(patch! { "gd_view" => "allow", "gd_until" => view::day(super::now() + DAYS * 86_400), "gd_reason" => "", "error" => "" })
            }
            "gd_allow" => self.guard_allow(s, false, word("gd_until"), word("gd_reason")).await,
            // For everybody: asked again, as every change that others feel.
            "gd_allow_all" => {
                let mut i = s.inner.lock().unwrap();
                let l = In(i.account.lang());
                let Some(a) = i.guard.picked().filter(|_| i.guard.allows_all) else { return Ok(Patch::new()) };
                let (until, reason) = (word("gd_until"), word("gd_reason"));
                if until.is_empty() || reason.is_empty() {
                    return Ok(patch! { "error" => l.say(text!("Give the last day and the reason.")) });
                }
                let text = l.sure(a, &until);
                i.guard.sure = Some((until, reason));
                Ok(patch! { "gd_view" => "sure", "gd_sure" => text, "error" => "" })
            }
            "gd_allow_no" => {
                let sure = s.inner.lock().unwrap().guard.sure.take();
                Ok(sure.map(|(until, reason)| patch! { "gd_view" => "allow", "gd_until" => until, "gd_reason" => reason, "error" => "" }).unwrap_or_default())
            }
            "gd_allow_yes" => {
                let sure = s.inner.lock().unwrap().guard.sure.take();
                match sure {
                    Some((until, reason)) => self.guard_allow(s, true, until, reason).await,
                    None => Ok(Patch::new()),
                }
            }
            "gd_check" => self.guard_check(s).await,
            a => {
                let mut i = s.inner.lock().unwrap();
                let id = a.strip_prefix("gd_pick:").unwrap_or("");
                if !i.guard.alerts.iter().any(|a| row_id(a) == id) {
                    return Ok(Patch::new());
                }
                i.guard.close();
                i.guard.picked = Some(id.to_string());
                drop(i);
                let mut p = view::cleared();
                p.extend(Self::guard_screen(s));
                Ok(p)
            }
        }
    }

    async fn guard_load(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Res<Patch> {
        let (visit, everybody, labels) = {
            let mut i = s.inner.lock().unwrap();
            i.open = None;
            i.account.leave();
            i.guard.everybody = match action {
                "gd_all" => i.guard.sees_all,
                "gd_own" => false,
                _ => i.guard.everybody,
            };
            i.guard.leave();
            i.guard.loading = true;
            (i.guard.visit, i.guard.everybody, In(i.account.lang()).list(&i.guard))
        };
        self.follow(s, self.clone().keep_alive(s.clone()));
        let mut p = view::cleared();
        p.extend(patch! { "screen" => "guard", "cancel" => "" });
        p.extend(labels);
        if !self.push(s, &p).await {
            return Ok(Patch::new());
        }
        let got = self
            .ask(s, move |api| {
                let status = api.guard_status()?;
                Ok((status, api.guard_alerts_of(everybody, false)?))
            })
            .await;
        {
            let mut i = s.inner.lock().unwrap();
            // Neither the answer nor its error belongs on another screen.
            if i.guard.visit != visit {
                return Ok(Patch::new());
            }
            let (status, mut alerts) = got?;
            alerts.sort_by_key(|a| worst_first(&a.finding));
            (i.guard.status, i.guard.alerts, i.guard.loading) = (status, alerts, false);
        }
        Ok(Self::guard_screen(s))
    }

    /// Asked with what the form holds; the rules are KOVAL's, and its answer is
    /// shown. The form stays when it is refused.
    async fn guard_allow(self: &Arc<Self>, s: &Arc<Session>, everybody: bool, until: String, reason: String) -> Res<Patch> {
        let (visit, id, asked, l) = {
            let i = s.inner.lock().unwrap();
            let Some(a) = i.guard.picked() else { return Ok(Patch::new()) };
            let f = &a.finding;
            let asked = GuardExceptionRequest { program: a.program.clone(), advisory: f.id.clone(), component: f.component.clone(), version: f.version.clone().unwrap_or_default(), reason, until: until.clone() };
            (i.guard.visit, i.guard.picked.clone(), asked, In(i.account.lang()))
        };
        if asked.until.is_empty() || asked.reason.is_empty() {
            return Ok(patch! { "error" => l.say(text!("Give the last day and the reason.")) });
        }
        let got = {
            let _busy = super::account::Busy::new(s);
            self.ask(s, move |api| api.guard_allow_of(everybody, &asked)).await
        };
        let away = {
            let i = s.inner.lock().unwrap();
            i.guard.visit != visit || i.guard.picked != id
        };
        if away {
            // The alert closes by itself; a refusal has to be heard.
            return Ok(got.err().map(|e| self.late(s, &l.say(text!("The advisory was NOT allowed")), &e)).unwrap_or_default());
        }
        let form = patch! { "gd_view" => "allow" };
        let refused = |text: String| {
            let mut p = form.clone();
            p.extend(patch! { "error" => text });
            Ok(p)
        };
        match got {
            Ok(e) => {
                s.inner.lock().unwrap().guard.said = Some(Said::Allowed { until: e.until, everybody });
                let mut p = patch! { "gd_until" => "", "gd_reason" => "" };
                p.extend(Self::guard_screen(s));
                Ok(p)
            }
            Err(e) if e.code == ErrorCode::GuardNoRight => refused(l.say(text!("Your roles do not have the right guard.allow; ask an administrator of the server. (KV-G0003)"))),
            Err(e) => {
                let mut p = form.clone();
                p.extend(self.failed(s, &e));
                Ok(p)
            }
        }
    }

    /// `POST /plan` for the newest commit of what the newest build was made of.
    async fn guard_check(self: &Arc<Self>, s: &Arc<Session>) -> Res<Patch> {
        let (visit, id, asked) = {
            let mut i = s.inner.lock().unwrap();
            let Some(a) = i.guard.picked() else { return Ok(Patch::new()) };
            let git_ref = a.builds.first().map_or_else(|| "HEAD".to_string(), |b| b.git_ref.clone());
            let p = a.program.clone();
            // What the program is compiled for changes nothing about its parts.
            let hardware = schema::HardwareProfile::default();
            let asked = schema::JobRequest { hardware, project: p.project, git_ref, binary: p.binary, package: p.package, target: None, pgo_phase: None, cmake_args: None, options: Default::default() };
            i.guard.said = Some(Said::Checking);
            (i.guard.visit, i.guard.picked.clone(), asked)
        };
        // Pushed and not returned: it has to be on screen while KOVAL works.
        if !self.push(s, &Self::guard_screen(s)).await {
            return Ok(Patch::new());
        }
        let got = {
            let _busy = super::account::Busy::new(s);
            self.ask(s, move |api| api.plan(&asked)).await
        };
        let mut i = s.inner.lock().unwrap();
        // Of an alert that is no longer open nobody asks any more.
        if i.guard.visit != visit || i.guard.picked != id {
            return Ok(Patch::new());
        }
        i.guard.said = None;
        // The form that was opened meanwhile stays; the answer waits behind it.
        let form = i.guard.form;
        let text = |i: &super::Inner| In(i.account.lang()).said(&i.guard);
        let plan = match got {
            Ok(plan) => plan,
            Err(e) => {
                drop(i);
                let mut p = self.failed(s, &e);
                p.extend(patch! { "gd_said" => "" });
                return Ok(p);
            }
        };
        i.guard.said = plan.guard.map(|report| Said::Checked { commit: plan.commit, report: Box::new(report) });
        if form {
            return Ok(patch! { "gd_said" => text(&i) });
        }
        drop(i);
        Ok(Self::guard_screen(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding() -> GuardFinding {
        GuardFinding { component: "lettre\u{1b}[2J".into(), version: Some("0.11.23".into()), id: "RUSTSEC-2026-0560".into(), kind: "vulnerability".into(), severity: "unrated".into(), summary: "a\nb\u{202e}".into(), update_to: Some("0.11.26".into()), ..Default::default() }
    }

    fn status(guard: Option<GuardReport>) -> JobStatusView {
        serde_json::from_value(json!({ "status": "done", "queued_at": "t", "started_at": null, "finished_at": null, "error_msg": null, "position": null, "job_type": "standard", "guard": guard })).unwrap()
    }

    #[test]
    fn a_finding_names_its_repair_and_no_word_says_safe() {
        let r = GuardReport { verdict: "found".into(), policy: "warn".into(), findings_count: 6, findings: vec![finding(); 6], ..Default::default() };
        let text = facts(&status(Some(r)), Lang::ENGLISH)["d_guard_bad"].as_str().unwrap().to_string();
        assert!(text.contains("known advisories: 6") && text.contains("update lettre[2J 0.11.23 > 0.11.26") && text.contains("and 2 more"), "{text}");
        assert!(!text.contains('\u{1b}') && text.contains("NO advisories"), "{text}");
        for v in ["refused", "found", "allowed", "none_known", "none_known_partial", "nothing_identified", "not_checked", "new"] {
            let r = GuardReport { verdict: v.into(), ..Default::default() };
            let all = format!("{:?}{}", facts(&status(Some(r)), Lang::ENGLISH), cell(Some(&GuardSummary { verdict: v.into(), ..Default::default() }))).to_lowercase();
            assert!(!["safe", "secure", "clean"].iter().any(|w| all.contains(w)), "{all}");
        }
        assert_eq!(facts(&status(None), Lang::ENGLISH)["d_guard"], "");
        assert_eq!(cell(None)["t"], "not checked");
    }

    #[test]
    fn an_alert_is_plain_lines_that_fit_a_patch() {
        let l = In(Lang::ENGLISH);
        let a = GuardAlert { id: "GA-00000001".into(), finding: finding(), ..Default::default() };
        let of = |a: GuardAlert| State { picked: Some(row_id(&a)), alerts: vec![a], allows: true, ..Default::default() };
        let p = l.one(&of(a.clone()));
        let text = p["gd_facts"].as_str().unwrap();
        assert!(text.contains("Repaired in 0.11.26") && !text.contains("cargo update") && !text.chars().any(|c| c == '\u{1b}' || c == '\u{202e}'));
        assert_eq!((&p["gd_can_allow"], &p["gd_can_all"]), (&json!(true), &json!(false)));
        let plain = GuardAlert { finding: GuardFinding { component: "lettre".into(), ..finding() }, ..a.clone() };
        assert!(l.one(&of(plain))["gd_facts"].as_str().unwrap().contains("cargo update -p lettre --precise 0.11.26"));
        let odd = GuardAlert { finding: GuardFinding { component: "foo;id".into(), ..finding() }, ..a.clone() };
        assert!(l.one(&of(odd))["gd_facts"].as_str().unwrap().contains("-p 'foo;id' --precise"));
        // Of somebody else: whose it is, and nothing to allow for oneself.
        let p = l.one(&of(GuardAlert { owner: Some("7 oidc:bob\u{1b}".into()), ..a.clone() }));
        assert!(p["gd_facts"].as_str().unwrap().contains("account 7 oidc:bob") && p["gd_can_allow"] == json!(false));
        let malicious = GuardAlert { finding: GuardFinding { kind: "malicious".into(), ..finding() }, ..a.clone() };
        assert_eq!(l.one(&State { allows_all: true, ..of(malicious) })["gd_can_all"], json!(false));
        let many = State { alerts: vec![a; 1000], ..Default::default() };
        assert!(serde_json::to_string(&l.list(&many)).unwrap().len() < 64 * 1024);
        assert!(l.list(&State::default())["gd_state_bad"].as_str().unwrap().contains("NO advisories"));
        let status = GuardStatus { taken_back: vec![Default::default()], server: Some(schema::guard::GuardServer { findings_count: 3, ..Default::default() }), ..Default::default() };
        let text = l.list(&State { status, ..Default::default() })["gd_state_bad"].as_str().unwrap().to_string();
        assert!(text.contains("took back 1") && text.contains("have 3 known vulnerabilities"), "{text}");
    }

    /// What was not compared is no good news, and a command to copy is whole or not there.
    #[test]
    fn nothing_that_was_not_looked_at_reads_as_nothing_known() {
        use schema::guard::GuardServer;
        let l = In(Lang::ENGLISH);
        let good = GuardServer { database: GuardDatabase { state: "ok".into(), ..Default::default() }, compared: 5, ..Default::default() };
        let of = |s: GuardServer| l.own_things(&GuardStatus { server: Some(s), ..Default::default() }).unwrap();
        assert!(!of(good.clone()).1);
        for bad in [
            GuardServer { database: GuardDatabase { state: "damaged".into(), ..Default::default() }, ..good.clone() },
            GuardServer { database: GuardDatabase { incomplete: vec!["Debian".into()], ..good.database.clone() }, ..good.clone() },
            GuardServer { compared: 0, ..good.clone() },
            GuardServer { not_compared_count: 1, ..good.clone() },
        ] {
            let (text, wrong) = of(bad);
            assert!(wrong && text.contains("NOT be compared completely") && !text.contains("nothing known"), "{text}");
        }
        let partial = GuardReport { verdict: "none_known_partial".into(), compared: 3, ..Default::default() };
        assert!(l.verdict(&partial).0.contains("not all advisories"));
        assert_eq!(cell(Some(&GuardSummary { verdict: "none_known_partial".into(), ..Default::default() }))["t"], "not all read");
        let (name, version) = ("a".repeat(64), format!("1.0.0-{}", "b".repeat(60)));
        assert_eq!(command(&name, &version).unwrap(), format!("cargo update -p {name} --precise {version}"));
        assert!(command("-Zscript", "1.0.0").is_none() && command("a", "").is_none() && command("a\u{202e}", "1.0.0").is_none());
        let a = GuardAlert { id: "GA-00000001".into(), finding: GuardFinding { update_to: None, fixed: vec!["1.0.1".into()], ..finding() }, ..Default::default() };
        let strict = State { status: GuardStatus { policy: "deny".into(), ..Default::default() }, picked: Some(row_id(&a)), alerts: vec![a], allows: true, allows_all: true, ..Default::default() };
        let p = l.one(&strict);
        assert_eq!((&p["gd_can_allow"], &p["gd_can_all"], &p["gd_only_all"]), (&json!(false), &json!(true), &json!(true)));
        assert!(p["gd_facts"].as_str().unwrap().contains("repaired in 1.0.1. No version is known"));
    }

    /// The word in the list of builds: every verdict in both languages, and in
    /// Polish within the 13 characters of the column.
    #[test]
    fn the_column_speaks_polish() {
        let pl = Lang::find("pl").unwrap();
        for (verdict, english, polish) in [
            ("refused", "refused", "odmowa"),
            ("found", "found 12", "wykryto 12"),
            ("allowed", "allowed 12", "za zgodą 12"),
            ("none_known", "none known", "brak znan."),
            ("none_known_partial", "12 unknown", "niezn. 12"),
            ("nothing_identified", "all unknown", "nieznane"),
            ("not_checked", "not checked", "nie badano"),
        ] {
            let g = GuardSummary { verdict: verdict.into(), found: 12, allowed: 12, unknown: 12, stale: true };
            let (en, pl) = (cell(Some(&g)), cell_in(Some(&g), pl));
            assert_eq!((en["t"].as_str(), pl["t"].as_str()), (Some(&*format!("{english} *")), Some(&*format!("{polish} *"))));
            assert_eq!(en["c"], pl["c"]);
            assert!(pl["t"].as_str().unwrap().chars().count() <= 13, "{polish}");
        }
        let partial = GuardSummary { verdict: "none_known_partial".into(), stale: true, ..Default::default() };
        assert_eq!((cell_in(Some(&partial), pl)["t"].as_str(), cell_in(None, pl)["t"].as_str()), (Some("nie całe *"), Some("nie badano")));
    }

    /// Every word of the screen, in Polish, and no English one left between them.
    #[test]
    fn the_screen_speaks_polish() {
        let l = In(Lang::find("pl").unwrap());
        let a = GuardAlert { id: "GA-00000001".into(), finding: finding(), owner: Some("7 x".into()), ..Default::default() };
        let g = State { picked: Some(row_id(&a)), alerts: vec![a], said: Some(Said::Checked { commit: "abc".into(), report: Default::default() }), ..Default::default() };
        let all = format!("{:?}{:?}{:?}", l.one(&g), l.list(&g), facts(&status(Some(GuardReport { verdict: "found".into(), ..Default::default() })), l.0));
        for english in ["Says", "Person", "Severity", "Newest", "commit Cargo.lock and", "Policy", "Advisories", "known", "Refresh", "Allow", "Loading", "not rated"] {
            assert!(!all.contains(english), "{english}: {all}");
        }
        assert!(all.contains("Odśwież") && all.contains("zaktualizuj lettre") && all.contains("\"gd_table\": String(\"pl\")"), "{all}");
    }
}
