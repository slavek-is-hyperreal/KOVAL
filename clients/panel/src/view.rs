//! What the screens show: pure functions from API data to state patches.
//! Project names, refs, errors and logs come from users and builds, so every
//! value passes `clean`.

use koval_client::lang::Lang;
use koval_client::{text, JobStatusView};
use schema::{JobSummary, TokenRecord, WebhookRecord};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;

pub type Patch = Map<String, Value>;

/// A patch from `"key" => value` pairs.
macro_rules! patch {
    ($($k:expr => $v:expr),* $(,)?) => {{
        let mut p = $crate::view::Patch::new();
        $(p.insert(($k).to_string(), serde_json::json!($v));)*
        p
    }};
}
pub(crate) use patch;

/// The time as the server writes it, UTC.
pub fn stamp(secs: i64) -> String {
    let (h, m, s) = (secs.rem_euclid(86_400) / 3600, secs.rem_euclid(3600) / 60, secs.rem_euclid(60));
    format!("{}T{h:02}:{m:02}:{s:02}+00:00", day(secs))
}

/// OxiTerm ignores a patch of more than 100 keys as a whole and takes 64 KiB in
/// a push. What opens a screen goes last, so that it opens filled; what closes
/// the session goes first, so that nothing stands there while the rest comes.
pub fn parts(p: &Patch) -> Vec<Patch> {
    const KEYS: usize = 90;
    const BYTES: usize = 48 * 1024;
    let opens = |k: &str| matches!(k, "authed" | "screen");
    let ends = p.get("authed").is_some_and(|v| v == false);
    let mut keys: Vec<&String> = p.keys().collect();
    keys.sort_by_key(|k| opens(k) != ends);
    let mut out = vec![Patch::new()];
    let mut bytes = 0;
    for k in keys {
        let more = k.len() + p[k].to_string().len();
        if out.last().is_some_and(|l| !l.is_empty() && (l.len() >= KEYS || bytes + more > BYTES)) {
            out.push(Patch::new());
            bytes = 0;
        }
        bytes += more;
        if let Some(l) = out.last_mut() {
            l.insert(k.clone(), p[k].clone());
        }
    }
    out
}

#[test]
fn a_large_patch_goes_in_parts_and_in_order() {
    let mut p = Patch::new();
    for n in 0..150 {
        p.insert(format!("k{n}"), "v".into());
    }
    p.insert("big".into(), "x".repeat(40_000).into());
    p.insert("big2".into(), "x".repeat(40_000).into());
    p.insert("screen".into(), "acts".into());
    for (authed, first) in [(true, false), (false, true)] {
        p.insert("authed".into(), authed.into());
        let all = parts(&p);
        assert!(all.len() >= 3 && all.iter().all(|a| a.len() <= 100 && serde_json::to_string(a).unwrap().len() <= 64 * 1024));
        let at = if first { all.first() } else { all.last() }.unwrap();
        assert!(at.contains_key("screen") && at.contains_key("authed"));
        assert_eq!(all.into_iter().flatten().collect::<Patch>(), p);
    }
    assert_eq!(parts(&Patch::new()).len(), 1);
}

/// One printable line of at most `max` characters: no control, bidirectional
/// or zero-width characters; tabs become spaces.
pub fn clean(s: &str, max: usize) -> String {
    let keep = |c: char| !koval_client::lang::plain::invisible(c);
    let mut it = s.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| keep(*c));
    let mut out: String = it.by_ref().take(max).collect();
    if it.next().is_some() {
        out.pop();
        out.push('~');
    }
    out
}

/// `https://github.com/owner/name.git` -> `owner/name`.
pub fn short_project(p: &str) -> String {
    let p = p.trim_end_matches('/').trim_end_matches(".git");
    let mut parts: Vec<&str> = p.rsplit('/').take(2).filter(|s| !s.is_empty()).collect();
    parts.reverse();
    parts.join("/")
}

/// A full commit id is cut to 12 characters.
pub fn short_ref(r: &str) -> &str {
    if r.len() >= 40 && r.bytes().all(|b| b.is_ascii_hexdigit()) { &r[..12] } else { r }
}

/// Unix seconds of an RFC 3339 time; `None` for anything else.
pub fn unix(t: &str) -> Option<i64> {
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<i64>().ok();
    let (y, m, d, h, mi, s) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let zone = t.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone.as_bytes().first()? {
        b'Z' | b'z' => 0,
        sign @ (b'+' | b'-') => {
            let min = zone.get(1..3)?.parse::<i64>().ok()? * 60 + zone.get(4..6)?.parse::<i64>().ok()?;
            if *sign == b'-' { -min } else { min }
        }
        _ => return None,
    };
    // days since 1970-01-01 of a proleptic Gregorian date; the year starts in March
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 719_469;
    Some(days * 86_400 + h * 3600 + mi * 60 + s - offset * 60)
}

pub fn span(secs: i64) -> String {
    match secs.max(0) {
        s @ 0..=59 => format!("{s} s"),
        s @ 60..=3599 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

pub fn ago_in(t: &str, now: i64, lang: Lang) -> String {
    let said = match unix(t).map(|u| (now - u).max(0)) {
        None => return String::new(),
        Some(0..=59) => text!("just now"),
        Some(s @ 60..=3599) => text!("{count} min ago", count = s / 60),
        Some(s @ 3600..=86_399) => text!("{count} h ago", count = s / 3600),
        Some(86_400..=172_799) => text!("1 day ago"),
        Some(s) => text!("{count} days ago", count = s / 86_400),
    };
    said.show(lang)
}

/// The class of the cell keeps the server's word.
pub fn status_cell(status: &str, lang: Lang) -> Value {
    let class: String = clean(status, 10).chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    json!({"t": status_in(status, lang), "c": format!("s-{class}")})
}

fn status_in(status: &str, lang: Lang) -> String {
    let said = match status {
        "done" => text!("done"),
        "building" => text!("building"),
        "queued" => text!("queued"),
        "failed" => text!("failed"),
        "cancelled" => text!("cancelled"),
        other => return clean(other, 10),
    };
    said.show(lang)
}

pub fn is_final(status: &str) -> bool {
    matches!(status, "done" | "failed" | "cancelled")
}

/// The build list: rows of the `builds` table (OxiTerm U.Table items).
pub fn builds(jobs: &[JobSummary], now: i64, lang: Lang) -> Patch {
    let rows: Vec<Value> = jobs
        .iter()
        .map(|j| {
            json!({
                "id": clean(&j.id, 36),
                "cells": [
                    status_cell(&j.status, lang),
                    crate::panel::guard::cell_in(j.guard.as_ref(), lang),
                    clean(&short_project(&j.project), 28),
                    {"t": clean(short_ref(&j.git_ref), 14), "c": "c-dim"},
                    {"t": ago_in(&j.queued_at, now, lang), "c": "c-dim"},
                ],
            })
        })
        .collect();
    patch! {
        "title" => match jobs.len() { 0 => text!("builds"), 1 => text!("1 build"), n => text!("builds: {count}", count = n) }.show(lang),
        "no_jobs" => jobs.is_empty(),
        "builds" => rows,
    }
}

/// What was typed or shown on the webhook and token screens, and their messages: emptied on every way off
/// them, so that no secret and no token stays in the page. Nor does the log of a build, or whose it was.
pub fn cleared() -> Patch {
    let mut p = crate::panel::guard::cleared();
    p.extend(crate::panel::page::empty());
    p.extend(patch! {
        "wh_url" => "", "wh_secret" => "", "wh_sel" => "", "wh_info" => "",
        "ic_project" => "", "ic_ref" => "", "ic_what" => "", "ic_code" => "", "ic_left" => "", "ic_command" => "", "ic_server" => "",
        "ic_warn" => "", "ic_warn_pl" => "", "ic_sel" => "", "ic_can" => "", "ic_info" => "",
        "tk_sel" => "", "tk_warn" => "", "tk_can" => "", "tk_info" => "",
        "log_text" => "", "log_note" => "", "d_whose" => false, "d_can" => Vec::<&str>::new(), "d_sure" => "",
        "error" => "",
    });
    p
}

/// A patch is at most 64 KiB; the command line lists the rest.
const MAX_ROWS: usize = 200;

/// `2027-01-31` of a time in seconds, UTC.
pub fn day(secs: i64) -> String {
    // The days of the Gregorian calendar, counted from 1 March of the year 0.
    let days = secs.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let (month, day) = (if m < 10 { m + 3 } else { m - 9 }, of_year - (153 * m + 2) / 5 + 1);
    format!("{:04}-{month:02}-{day:02}", year + era * 400 + i64::from(month <= 2))
}

#[test]
fn a_day_is_that_of_the_calendar() {
    for (secs, said) in [(0, "1970-01-01"), (951_782_400, "2000-02-29"), (951_868_800, "2000-03-01"), (1_798_761_599, "2026-12-31"), (1_798_761_600, "2027-01-01"), (4_107_542_400, "2100-03-01")] {
        assert_eq!(day(secs), said);
    }
}

fn date(t: &str) -> String {
    clean(&t.chars().take(10).collect::<String>(), 10)
}

fn rows_note(n: usize, empty: &str, command: &str) -> String {
    match n {
        0 => empty.into(),
        n if n > MAX_ROWS => format!("{} more are not shown: {command}", n - MAX_ROWS),
        _ => "Choose one to see what can be done with it.".into(),
    }
}

pub fn webhooks(list: &[WebhookRecord]) -> Patch {
    let rows: Vec<Value> = list
        .iter()
        .take(MAX_ROWS)
        .map(|w| json!({"id": w.id.to_string(), "cells": [clean(&w.url, 62), {"t": date(&w.created_at), "c": "c-dim"}]}))
        .collect();
    patch! {
        "webhooks" => rows,
        "wh_note" => rows_note(list.len(), "No webhooks yet. KOVAL can call an address when your build ends.", "koval webhook list"),
    }
}

pub fn tokens(list: &[TokenRecord]) -> Patch {
    let rows: Vec<Value> = list
        .iter()
        .take(MAX_ROWS)
        .map(|t| {
            json!({"id": t.id.to_string(), "cells": [
                clean(&t.name, 40),
                if t.oidc { "account" } else { "break-glass" },
                {"t": if t.active { "active" } else { "blocked" }, "c": if t.active { "s-done" } else { "s-failed" }},
                {"t": date(&t.created_at), "c": "c-dim"},
            ]})
        })
        .collect();
    patch! {
        "tokens" => rows,
        "tk_note" => rows_note(list.len(), "Nobody has signed in yet.", "koval token list"),
    }
}

/// Why the build failed, in one line, which ends with the build's own words
/// when its log has them. "cancelled on request" only repeats the status.
pub fn error(s: &JobStatusView, l: Lang) -> String {
    let said = s.reason(true).filter(|_| s.status.status != "cancelled").map(|t| t.show(l)).unwrap_or_default();
    clean(said.lines().find(|l| !l.trim().is_empty()).unwrap_or(""), 400)
}

/// The facts above the log of one build.
pub fn build(job: &JobSummary, s: &JobStatusView, now: i64, l: Lang) -> Patch {
    let st = &s.status;
    let took = |end: i64| st.started_at.as_deref().and_then(unix).map(|b| span(end - b));
    let info = match st.status.as_str() {
        "queued" => match st.position {
            Some(n) => text!("number {n} in the queue, {when}", n, when = ago_in(&st.queued_at, now, l)),
            None => text!("waiting in the queue"),
        },
        "building" => text!("running for {time}", time = took(now).unwrap_or_default()),
        _ => {
            let end = st.finished_at.as_deref().and_then(unix);
            let when = st.finished_at.as_deref().map(|t| ago_in(t, now, l)).unwrap_or_default();
            let sha = s.artifact_sha256.as_deref().map(|h| format!(", sha256 {}", clean(h, 17))).unwrap_or_default();
            match end.and_then(took) {
                Some(time) => text!("took {time}, finished {when}{sha}", time, when, sha),
                None => text!("finished {when}{sha}", when, sha),
            }
        }
    };
    patch! {
        "d_title" => text!("build {id}", id = clean(&job.id, 8).trim_end_matches('~')).show(l),
        "d_st" => clean(&st.status, 10),
        "d_proj" => clean(&short_project(&job.project), 34),
        "d_ref" => clean(short_ref(&job.git_ref), 24),
        "d_info" => info.show(l),
        "d_error" => error(s, l),
        "d_recipe" => s.recipe.as_ref().map(|r| text!("built with a recipe, sha384 {digest}", digest = clean(&r.sha384, 17)).show(l)).unwrap_or_default(),
        "error" => "",
    }
}

/// The newest part of a build log, small enough for one state patch
/// (OxiTerm accepts 64 KiB per string). One text, not a list: a patch
/// replaces a list whole, and one text is cheaper to lay out.
#[derive(Default)]
pub struct LogTail {
    lines: VecDeque<String>,
    bytes: usize,
    cut: bool,
    /// Nothing will follow.
    pub ended: bool,
    /// Of somebody else's build.
    others: bool,
}

impl LogTail {
    const MAX_LINES: usize = 200;
    const MAX_BYTES: usize = 32 * 1024;
    const MAX_LINE: usize = 400;

    pub fn of(others: bool) -> LogTail {
        LogTail { others, ..LogTail::default() }
    }

    pub fn push(&mut self, line: &str) {
        // an empty text node has no height
        let l = match clean(line, Self::MAX_LINE) {
            l if l.trim().is_empty() => " ".to_string(),
            l => l,
        };
        self.bytes += l.len();
        self.lines.push_back(l);
        while self.lines.len() > Self::MAX_LINES || self.bytes > Self::MAX_BYTES {
            self.bytes -= self.lines.pop_front().map_or(0, |l| l.len());
            self.cut = true;
        }
    }

    /// `log_note` is a word; the page has the sentence for it, in both languages.
    pub fn patch(&self) -> Patch {
        let note = match (self.lines.is_empty(), self.cut) {
            (true, _) if self.ended => "none",
            (true, _) => "empty",
            (_, true) if self.others => "cut_others",
            (_, true) => "cut",
            _ => "",
        };
        let text: Vec<&str> = self.lines.iter().map(String::as_str).collect();
        patch! { "log_text" => text.join("\n"), "log_note" => note }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(i: usize, status: &str) -> JobSummary {
        JobSummary {
            id: format!("{i:08}-0000-0000-0000-000000000000"),
            project: format!("https://example.org/team/project-{i}.git"),
            git_ref: "main".into(),
            status: status.into(),
            queued_at: "2026-12-19T10:00:00Z".into(),
            started_at: None,
            finished_at: None,
            guard: None,
        }
    }

    #[test]
    fn times() {
        assert_eq!(unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix("2000-02-29T12:00:00+00:00"), Some(951_825_600));
        assert_eq!(unix("2026-12-19T18:00:00.123456789+01:00"), Some(1_797_699_600));
        assert_eq!(unix("2026-12-19T17:00:00Z"), Some(1_797_699_600));
        for bad in ["", "now", "2026-12-19", "2026-12-19T17:00:00", "ąąąąąąąąąąąą"] {
            assert_eq!(unix(bad), None, "{bad}");
        }
    }

    #[test]
    fn untrusted_text_is_one_plain_line() {
        assert_eq!(clean("a\u{1b}[31m\u{202e}b\tc\r\n", 99), "a[31mb c");
        assert_eq!(clean("a\u{61c}\u{2060}b", 99), "ab");
        assert_eq!(clean("abcdef", 4), "abc~");
        assert_eq!(clean("abcd", 4), "abcd");
    }

    #[test]
    fn names_are_shortened() {
        assert_eq!(short_project("https://github.com/a/b.git"), "a/b");
        assert_eq!(short_project("/srv/b/"), "srv/b");
        assert_eq!(short_ref(&"a".repeat(40)), "aaaaaaaaaaaa");
        assert_eq!(short_ref("v1.2"), "v1.2");
    }

    #[test]
    fn list_rows_are_table_items() {
        let mut j = job(1, "failed\u{1b}");
        j.project = "https://x/a/b.git".into();
        let p = builds(&[j], 1_797_699_600, Lang::ENGLISH);
        assert_eq!(p["builds"][0]["cells"][0], json!({"t": "failed", "c": "s-failed"}));
        assert_eq!(p["builds"][0]["cells"][2], "a/b");
        assert_eq!(p["builds"][0]["id"], "00000001-0000-0000-0000-000000000000");
        assert_eq!(builds(&[], 0, Lang::ENGLISH)["builds"], json!([]));
    }

    #[test]
    fn a_build_says_that_a_recipe_was_used() {
        let status = |more: Value| {
            let mut v = json!({"status": "queued", "queued_at": "2026-12-19T10:00:00Z", "job_type": "standard"});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value::<JobStatusView>(v).unwrap()
        };
        assert_eq!(build(&job(1, "queued"), &status(json!({})), 0, Lang::ENGLISH)["d_recipe"], "");
        let p = build(&job(1, "queued"), &status(json!({"recipe": {"sha384": "ab".repeat(48)}})), 0, Lang::ENGLISH);
        assert_eq!(p["d_recipe"], "built with a recipe, sha384 abababababababab~");
    }

    #[test]
    fn log_tail_fits_into_a_patch() {
        let mut t = LogTail::default();
        assert_eq!(t.patch()["log_note"], "empty");
        t.ended = true;
        assert_eq!(t.patch()["log_note"], "none");
        for i in 0..5000 {
            t.push(&format!("{i} {}", "\u{1f980}".repeat(500)));
        }
        let body = serde_json::to_string(&t.patch()).unwrap();
        assert!(body.len() < 64 * 1024, "{}", body.len());
        assert!(body.contains("4999 ") && !body.contains("\"0 "));
        assert!(t.patch()["log_text"].as_str().unwrap().lines().count() <= 200);
    }
}
