//! KOVAL Guard in the panel (docs/guard.md): the word in the list of builds,
//! what was found in one build, and the screen of open alerts with the state
//! of the data. KOVAL decides; nothing here says that something is safe.
//! Advisory titles and the names of parts are strangers' words: `clean`.

use super::account::plain;
use super::{blocking, Panel, Res, Session};
use crate::view::{self, clean, patch, short_project, Patch};
use koval_client::{ApiClient, JobStatusView, StaticToken};
use schema::guard::{GuardAlert, GuardDatabase, GuardFinding, GuardReport, GuardStatus, GuardSummary};
use serde_json::{json, Value};
use std::sync::Arc;

/// Findings in the facts above a log; the log needs the room.
const SHOWN: usize = 4;
const MAX_ROWS: usize = 200;

pub(super) fn is_action(a: &str) -> bool {
    matches!(a, "guard" | "gd_back") || a.starts_with("gd_pick:")
}

/// These screens without anything on them.
pub fn cleared() -> Patch {
    patch! { "gd_view" => "", "gd_alert" => "", "gd_facts" => "" }
}

/// The column of the build list (ideas/panel-ux.md, 4).
pub fn cell(g: Option<&GuardSummary>) -> Value {
    let Some(g) = g else { return json!({"t": "not checked", "c": "c-dim"}) };
    let (text, class) = match g.verdict.as_str() {
        "refused" => ("refused".to_string(), "s-failed"),
        "found" => (format!("found {}", g.found), "s-failed"),
        "allowed" => (format!("allowed {}", g.allowed), "s-queued"),
        "none_known" => ("none known".to_string(), "c-dim"),
        "none_known_partial" => (format!("{} unknown", g.unknown), "c-dim"),
        "nothing_identified" => ("all unknown".to_string(), "c-dim"),
        "not_checked" => ("not checked".to_string(), "c-dim"),
        other => (clean(other, 12), "c-dim"),
    };
    json!({"t": if g.stale { format!("{text} *") } else { text }, "c": class})
}

fn worst_first(f: &GuardFinding) -> (bool, usize) {
    (f.kind != "malicious", ["critical", "high", "unrated", "medium", "low"].iter().position(|s| *s == f.severity).unwrap_or(2))
}

fn part(f: &GuardFinding) -> String {
    clean(&format!("{} {}", f.component, f.version.as_deref().unwrap_or("")), 40)
}

fn severity(f: &GuardFinding) -> String {
    match (f.kind.as_str(), f.severity.as_str()) {
        ("malicious", _) => "MALICIOUS".into(),
        (_, "unrated") => "not rated".into(),
        (_, s) => clean(s, 10),
    }
}

/// What a person can do about it.
fn todo(f: &GuardFinding) -> String {
    match (f.kind.as_str(), &f.update_to) {
        _ if f.possible => format!("look at the copy of {}", part(f)),
        ("malicious", _) => format!("REMOVE {}", part(f)),
        (_, Some(to)) => clean(&format!("update {} > {to}", part(f)), 60),
        ("notice", None) => format!("notice: {}", part(f)),
        _ => format!("no fix yet: {}", part(f)),
    }
}

fn data(d: &GuardDatabase) -> String {
    match (d.state.as_str(), &d.fetched_at) {
        ("ok", Some(at)) => {
            let at = clean(&at.replace('T', " "), 16);
            if d.stale { format!("OLD DATA: advisories of {at} UTC") } else { format!("Advisories of {at} UTC") }
        }
        ("damaged", _) => "The advisories on the server are DAMAGED: nothing is compared".into(),
        _ => "There are NO advisories on the server: nothing is compared".into(),
    }
}

/// The lines about Guard in the facts of one build: today's verdict, except
/// that a refused build stays refused.
pub fn facts(s: &JobStatusView) -> Patch {
    let Some(then) = &s.guard else { return patch! { "d_guard" => "", "d_guard_bad" => "" } };
    let now = s.guard_now.as_ref().map(|n| &n.report).filter(|_| !then.refused);
    let r: &GuardReport = now.unwrap_or(then);
    let open = r.findings.iter().filter(|f| f.allowed.is_none()).count().max(r.findings_count.saturating_sub(r.findings.iter().filter(|f| f.allowed.is_some()).count()));
    let head = match r.verdict.as_str() {
        "refused" if r.code.as_deref() == Some("KV-G0002") => "GUARD: REFUSED, it could not be checked. Nothing was built.".to_string(),
        "refused" => format!("GUARD: REFUSED by the policy ({}). Nothing was built.", clean(&r.policy, 5)),
        "found" => format!("GUARD: {open} known {} (policy: {}).", if open == 1 { "advisory" } else { "advisories" }, clean(&r.policy, 5)),
        "allowed" => "GUARD: only advisories that are allowed for a time.".to_string(),
        "none_known" => format!("Guard: no known advisory for the {} parts that were identified.", r.compared),
        "none_known_partial" => format!("Guard: no known advisory for {} identified parts; {} were not identified.", r.compared, r.not_compared_count),
        "nothing_identified" => "Guard: no part was identified, so nothing was compared.".to_string(),
        _ => "Guard: not checked.".to_string(),
    };
    let since = if now.is_some() { " Found or changed since the build." } else { "" };
    let mut lines = vec![format!("{head}{since} {}.", data(&r.database))];
    for f in r.findings.iter().take(SHOWN) {
        let allowed = f.allowed.as_ref().map(|a| format!(", allowed until {}", clean(&a.until, 10))).unwrap_or_default();
        let allowed = if f.tests_only { format!(", only for tests{allowed}") } else { allowed };
        lines.push(format!("  {}  {} ({}{allowed})", todo(f), clean(&f.id, 24), severity(f)));
    }
    if r.findings_count > SHOWN {
        lines.push(format!("  and {} more: koval job status", r.findings_count - SHOWN));
    }
    let bad = matches!(r.verdict.as_str(), "refused" | "found") || r.database.stale;
    let text = lines.join("\n");
    if bad { patch! { "d_guard_bad" => text, "d_guard" => "" } } else { patch! { "d_guard" => text, "d_guard_bad" => "" } }
}

/// The screen: the state of the data, the policy, and one row for each alert.
fn screen(s: &GuardStatus, alerts: &[GuardAlert]) -> Patch {
    let programs: std::collections::BTreeSet<_> = alerts.iter().map(|a| &a.program).collect();
    let head = match programs.len() {
        0 => "No open alerts.".to_string(),
        1 => "1 built program has known advisories.".to_string(),
        n => format!("{n} built programs have known advisories."),
    };
    let update = match &s.last_update {
        None => "No update has left a word: is koval-advisories.timer running?".to_string(),
        Some(u) if u.ok => format!("Last look at the source: {} UTC.", clean(&u.tried_at.replace('T', " "), 16)),
        Some(u) => format!("The last update FAILED ({}); the older copy is in use.", clean(&u.problems.join("; "), 90)),
    };
    let wrong = s.database.stale || s.database.state != "ok" || s.last_update.as_ref().is_none_or(|u| !u.ok) || !s.taken_back.is_empty();
    let mut state = format!("{}. {update}", data(&s.database));
    if !s.taken_back.is_empty() {
        state += &format!(" The advisories took back {} of what was found here: look with koval guard status.", s.taken_back.len());
    }
    let rows: Vec<Value> = alerts
        .iter()
        .take(MAX_ROWS)
        .map(|a| json!({"id": clean(&a.id, 20), "cells": [
            {"t": severity(&a.finding), "c": if worst_first(&a.finding).1 < 2 || a.finding.kind == "malicious" { "s-failed" } else { "s-queued" }},
            clean(&todo(&a.finding), 34),
            clean(&short_project(&a.program.project), 14),
            {"t": clean(&a.finding.id, 18), "c": "c-dim"},
        ]}))
        .collect();
    let mut note = "Only published problems in identified parts are found.".to_string();
    if s.builds_without_list > 0 {
        note += &format!(" {} older builds have no list of parts.", s.builds_without_list);
    }
    if alerts.len() > MAX_ROWS {
        note += " More: koval guard alerts";
    }
    patch! {
        "gd_view" => "list", "gd_head" => format!("{head} Policy: {}.", clean(&s.policy, 5)), "gd_note" => note,
        "gd_state" => if wrong { "" } else { state.as_str() }, "gd_state_bad" => if wrong { state.as_str() } else { "" },
        "gd_alerts" => rows, "error" => "",
    }
}

fn one(a: &GuardAlert) -> Patch {
    let f = &a.finding;
    let mut lines = vec![
        format!("Program:   {}", clean(&a.program.project, 64)),
        format!("Advisory:  {}   Severity: {}", clean(&std::iter::once(&f.id).chain(&f.aliases).cloned().collect::<Vec<_>>().join(", "), 60), severity(f)),
        format!("Says:      \"{}\"", clean(&f.summary, 200)),
        format!("           {}", clean(&f.url, 90)),
        String::from(" "),
        "Newest builds that have it:".into(),
    ];
    for b in a.builds.iter().take(5) {
        lines.push(format!("  {}  {}  {}", clean(b.finished_at.as_deref().unwrap_or(""), 10), clean(view::short_ref(&b.git_ref), 24), clean(&b.job, 36)));
    }
    lines.push(" ".into());
    if f.tests_only {
        lines.push("Only the tests of the project use this part: it does not get into the program.".into());
    }
    match (f.kind.as_str(), &f.update_to) {
        ("malicious", _) => lines.push("Remove the package. It cannot be allowed. Examine a machine that ran this program.".into()),
        (_, Some(to)) => {
            let word = |s: &str, n| koval_client::lang::plain::shell_word(&clean(s, n)).unwrap_or_default();
            lines.push("In the project, then commit Cargo.lock and build again:".into());
            lines.push(format!("  cargo update -p {} --precise {}", word(&f.component, 60), word(to, 30)));
        }
        _ => lines.push("No repaired version yet.".into()),
    }
    if f.kind != "malicious" {
        lines.push("To accept it for a time (this repairs nothing): koval guard allow --help".into());
    }
    lines.push("A new build does not change copies that are already installed.".into());
    let mut p = view::cleared();
    p.extend(patch! { "gd_view" => "one", "gd_alert" => format!("{}  {}", clean(&a.id, 20), todo(f)), "gd_facts" => lines.join("\n") });
    p
}

impl Panel {
    pub(super) async fn guard(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Res<Patch> {
        if let Some(id) = action.strip_prefix("gd_pick:") {
            let i = s.inner.lock().unwrap();
            return Ok(i.alerts.iter().find(|a| a.id == id).map(one).unwrap_or_default());
        }
        if action == "gd_back" {
            let mut p = view::cleared();
            p.extend(patch! { "gd_view" => "list" });
            return Ok(p);
        }
        let nav = {
            let mut i = s.inner.lock().unwrap();
            i.open = None;
            i.account.leave();
            i.nav
        };
        self.follow(s, self.clone().keep_alive(s.clone()));
        let mut p = view::cleared();
        p.extend(patch! { "screen" => "guard", "cancel" => "", "gd_view" => "list", "gd_head" => "Loading...", "gd_note" => "", "gd_state" => "", "gd_state_bad" => "", "gd_alerts" => Vec::<Value>::new() });
        if !self.push(s, &p).await {
            return Ok(Patch::new());
        }
        let (token, url) = (self.token(s).await?, self.koval.base().to_string());
        let (status, mut alerts) = blocking(move || {
            let api = ApiClient::new(Some(url), &StaticToken(Some(token)))?;
            Ok((api.guard_status()?, api.guard_alerts(false)?))
        })
        .await
        .map_err(plain)?;
        alerts.sort_by_key(|a| worst_first(&a.finding));
        let p = screen(&status, &alerts);
        let mut i = s.inner.lock().unwrap();
        if i.nav != nav {
            return Ok(Patch::new());
        }
        i.alerts = alerts;
        Ok(p)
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
        let text = facts(&status(Some(r)))["d_guard_bad"].as_str().unwrap().to_string();
        assert!(text.contains("6 known advisories") && text.contains("update lettre[2J 0.11.23 > 0.11.26") && text.contains("and 2 more"), "{text}");
        assert!(!text.contains('\u{1b}') && text.contains("NO advisories"), "{text}");
        for v in ["refused", "found", "allowed", "none_known", "none_known_partial", "nothing_identified", "not_checked", "new"] {
            let r = GuardReport { verdict: v.into(), ..Default::default() };
            let all = format!("{:?}{}", facts(&status(Some(r))), cell(Some(&GuardSummary { verdict: v.into(), ..Default::default() }))).to_lowercase();
            assert!(!["safe", "secure", "clean"].iter().any(|w| all.contains(w)), "{all}");
        }
        assert_eq!(facts(&status(None))["d_guard"], "");
        assert_eq!(cell(None)["t"], "not checked");
    }

    #[test]
    fn an_alert_is_plain_lines_that_fit_a_patch() {
        let a = GuardAlert { id: "GA-00000001".into(), finding: finding(), ..Default::default() };
        let p = one(&a);
        assert!(p["gd_facts"].as_str().unwrap().contains("--precise 0.11.26"));
        let odd = GuardAlert { finding: GuardFinding { component: "foo;id".into(), ..finding() }, ..Default::default() };
        assert!(one(&odd)["gd_facts"].as_str().unwrap().contains("-p 'foo;id' --precise"));
        assert!(!p["gd_facts"].as_str().unwrap().chars().any(|c| c == '\u{1b}' || c == '\u{202e}'));
        let many = vec![a; 1000];
        assert!(serde_json::to_string(&screen(&GuardStatus::default(), &many)).unwrap().len() < 64 * 1024);
        let back = GuardStatus { taken_back: vec![Default::default()], ..Default::default() };
        assert!(screen(&back, &[])["gd_state_bad"].as_str().unwrap().contains("took back 1"));
        assert!(screen(&GuardStatus::default(), &[])["gd_state_bad"].as_str().unwrap().contains("NO advisories"));
    }
}
