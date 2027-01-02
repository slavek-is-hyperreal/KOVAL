//! What KOVAL recorded about one build and its page does not show: whether the
//! program fits the processor, what SWARog did and what it could not replace,
//! which plugins took part, and options that may help (docs/api.md, section 2).
//! Names of files, functions and options come from the project: strangers' words.

use super::account::Screen;
use super::page::{lang, room, In, Pages, Sheet};
use super::others::Opened;
use super::{Inner, Panel, Session};
use crate::view::{clean, Patch};
use koval_client::client::{said, GuardParts};
use koval_client::{text, JobStatusView};
use koval_plugin_check::say::quoted;
use serde_json::Value;
use std::sync::Arc;

/// Places named one by one; the rest is counted.
const PLACES: usize = 200;
/// Parts of a program that are shown; `koval` has all.
const PARTS: usize = 2000;

#[derive(Default)]
pub(super) struct State {
    pub job: Option<Opened>,
    loading: bool,
    problem: Option<String>,
    /// The whole status.
    known: Value,
    pages: Pages,
    /// The list of all its parts, as Guard has it.
    parts: Option<GuardParts>,
}

fn items<'a>(v: &'a Value, field: &str) -> &'a [Value] {
    v[field].as_array().map_or(&[], Vec::as_slice)
}

fn word<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or("")
}

/// `ssse3 12, sse4.1 3`
fn counts(v: &Value) -> String {
    let all: Vec<String> = v.as_object().into_iter().flatten().map(|(k, n)| format!("{} {n}", clean(k, 40))).collect();
    if all.is_empty() { "-".into() } else { all.join(", ") }
}

fn number(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

/// Words of a stranger of one line, in quotes that they cannot close.
fn words(s: &str, max: usize) -> String {
    format!("\"{}\"", koval_client::lang::plain::contained(&clean(&s.replace('"', "'"), max)))
}

impl In {
    /// A sentence of the server, in the language of the reader when the server
    /// sent it in both.
    fn sentence(self, m: &Value, english: &str, max: usize) -> String {
        clean(&self.say(said(m, english)).replace('\n', " "), max)
    }

    /// What a program in the build says, always in quotes: also a sentence of
    /// SWARog that the server translates can hold any words in place of a name.
    fn claim(self, m: &Value, english: &str, max: usize) -> String {
        words(&self.say(said(m, english)), max)
    }

    fn report(self, known: &Value, job: &str) -> String {
        let m = &known["build_metadata"];
        let mut out = Vec::new();
        for p in items(known, "blocked_plugins") {
            out.push(self.say(text!("! BLOCKED: an administrator blocked the plugin {name} {version}, which took part in this build. Reason: {reason}. The program is given out only with: koval job download {job} --accept-blocked", name = clean(word(p, "id"), 40), version = clean(word(p, "version"), 20), reason = quoted(word(p, "reason")), job)));
        }
        let status: Option<JobStatusView> = serde_json::from_value(known.clone()).ok();
        if let Some(why) = status.and_then(|s| s.reason(true)) {
            out.push(self.say(text!("It ended with this message:")));
            out.extend(self.say(why).lines().take(PLACES).map(|l| format!("  {}", clean(l, 600))));
        }
        if !m.is_object() {
            out.push(self.say(text!("KOVAL recorded nothing more about this build. That says nothing good and nothing bad.")));
            return out.join("\n");
        }
        let s = &m["swarog"];
        match word(&m["isa_scan"], "status") {
            "not_run" => out.push(self.say(text!("! NOT CHECKED against the processor: {why}", why = self.sentence(m, word(&m["isa_scan"], "reason"), 400)))),
            "incomplete" => out.push(self.say(text!("! Checked against the processor, but NOT ALL OF IT: {why}", why = self.sentence(m, word(&m["isa_scan"], "reason"), 400)))),
            _ if s.is_object() => out.push(self.say(text!("Checked against the processor: every program was read."))),
            _ => {}
        }
        if s.is_object() {
            self.swarog(m, &mut out);
        }
        if let Some(verdict) = m["time_travel"]["verdict"].as_str() {
            out.push(self.say(match verdict {
                "pass" => text!("Run at other dates and times: passed (the build machine says so)."),
                "clock_dependent_failure" => text!("! Run at other dates and times: it FAILS at some of them."),
                _ => text!("! Run at other dates and times: could not be tried."),
            }));
        }
        if let Some(glibc) = m["c_target"]["glibc_required"].as_str() {
            out.push(self.say(text!("Needs the system library glibc {version} or newer.", version = clean(glibc, 20))));
        }
        self.suggestions(&m["suggestions"], job, &mut out);
        for w in items(m, "warnings") {
            out.push(self.say(text!("Warning: {text}", text = self.sentence(m, w.as_str().unwrap_or(""), 600))));
        }
        out.push(self.say(text!("All of it, for programs: koval job status {job} --json", job)));
        out.join("\n")
    }

    /// Each part in one line. Nothing here says that one is good.
    fn parts(self, p: &GuardParts, job: &str) -> String {
        let Some(all) = &p.components else { return self.say(text!("KOVAL kept no list of the parts of this build.")) };
        let mut out = vec![self.say(text!("Parts that Guard found in this build: {count}. What is known about them stands on the page of the build.", count = all.len()))];
        out.extend(all.iter().take(PARTS).map(|c| {
            let tests = if c.tests_only { format!(", {}", self.say(text!("only for tests"))) } else { String::new() };
            format!("  {} {} ({}{tests})", clean(&c.name, 100), clean(c.version.as_deref().unwrap_or(""), 60), clean(&self.say(c.origin()), 200))
        }));
        if all.len() > PARTS {
            out.push(self.say(text!("  and {count} more: koval guard parts {job}", count = all.len() - PARTS, job)));
        }
        out.join("\n")
    }

    fn swarog(self, m: &Value, out: &mut Vec<String>) {
        let s = &m["swarog"];
        let by = &s["scanned_by"];
        out.push(if by.is_object() {
            self.say(text!("Read by the scanner {name} {version}.", name = clean(word(by, "id"), 40), version = clean(word(by, "version"), 20)))
        } else {
            self.say(text!("Read by KOVAL's own scan."))
        });
        out.push(self.say(text!("Processor: {cpu}. Decision: {decision}", cpu = clean(word(s, "target_cpu"), 40), decision = self.sentence(m, word(s, "decision"), 400))));
        let package = &s["package"];
        out.push(match (s["applied"] == true, package.is_object()) {
            (true, true) => self.say(text!("SWARog, which replaces missing instructions: used, from the plugin {name} {version}.", name = clean(word(package, "id"), 40), version = clean(word(package, "version"), 20))),
            (true, false) => self.say(text!("SWARog, which replaces missing instructions: used, from the build image.")),
            _ => self.say(text!("SWARog, which replaces missing instructions: not used.")),
        });
        for f in items(s, "scan") {
            let outside = number(&f["outside"]);
            if outside > 0 {
                out.push(self.say(text!("  {file}: {count} instructions that this processor lacks", file = quoted(word(f, "file")), count = outside)));
            }
        }
        for g in items(s, "guarded") {
            out.push(self.say(text!("  {file}: {count} of them run only after the program has asked the processor (proven)", file = quoted(word(g, "file")), count = number(&g["instructions"]))));
        }
        for u in items(s, "unproven") {
            out.push(self.say(text!("  ! {file}: NOT PROVEN that they never run. Without a test: {unguarded}; not known: {unknown}", file = quoted(word(u, "file")), unguarded = counts(&u["unguarded"]), unknown = counts(&u["unknown"]))));
        }
        let unread = &s["unread"];
        if number(&unread["notable"]) > 0 {
            out.push(self.say(text!("! {count} returned files that can be run or unpacked were read by nobody:", count = number(&unread["notable"]))));
            for f in items(unread, "files").iter().take(20) {
                let what = if word(f, "reason").is_empty() { "kind" } else { "reason" };
                out.push(format!("  {} ({})", quoted(word(f, "file")), self.sentence(m, word(f, what), 60)));
            }
        }
        let report = &s["guest_report"];
        for (which, files) in [("assembly", true), ("inline_assembly", false)] {
            let a = &report[which];
            if !a.is_object() {
                continue;
            }
            let head = if files { text!("Assembly files: {replaced} instructions replaced, {refused} NOT replaced", replaced = number(&a["replaced"]), refused = number(&a["refused"])) } else { text!("Assembly inside the program: {replaced} blocks replaced, {refused} instructions NOT replaced", replaced = number(&a["replaced"]), refused = number(&a["refused"])) };
            out.push(self.say(head));
            let left: Vec<&Value> = items(a, "sites").iter().filter(|p| p["action"] != "replaced").collect();
            for p in left.iter().take(PLACES) {
                let line = number(&p["line"]);
                let at = if line > 0 { format!("{}:{line}", quoted(word(p, "file"))) } else { quoted(word(p, "file")) };
                out.push(self.say(text!("  ! {place}: {instruction} stays, {count} times; the build says: {why}", place = at, instruction = clean(word(p, "instruction"), 40), count = number(&p["count"]).max(1), why = self.claim(m, word(p, "reason"), 300))));
            }
            if left.len() > PLACES {
                out.push(self.say(text!("  and {count} more places", count = left.len() - PLACES)));
            }
            for f in items(a, "files_not_read") {
                out.push(self.say(text!("  ! {file} was not read; the build says: {why}", file = quoted(word(f, "file")), why = self.claim(m, word(f, "reason"), 200))));
            }
        }
        for e in items(s, "exceptions") {
            out.push(self.say(text!("Accepted by an exception in koval.toml: {file}, {reason}", file = quoted(word(e, "file")), reason = quoted(word(e, "reason")))));
        }
        let hint = &s["hint"];
        if let Some(option) = hint["build_option"].as_str() {
            out.push(self.say(text!("SWARog may help. Try: koval build {option}", option = clean(option, 300))));
        }
        for w in items(s, "warnings") {
            out.push(self.say(text!("Warning: {text}", text = self.sentence(m, w.as_str().unwrap_or(""), 600))));
        }
    }

    fn suggestions(self, g: &Value, job: &str, out: &mut Vec<String>) {
        if items(g, "items").is_empty() && items(g, "downloads").is_empty() {
            return;
        }
        out.push(self.say(text!("Options that MAY help. Nobody has tried them, and KOVAL never sets them by itself:")));
        for i in items(g, "items") {
            let why = match word(i, "reason") {
                "feature_switch" => text!("a switch of the project for a processor feature"),
                "dispatch_switch" => text!("a switch that lets the program choose while it runs"),
                "cpu_variable" => text!("the project's own setting for the processor"),
                "wrong_cpu" => text!("your request names another processor"),
                "configuration_name" => text!("the name of a configuration of the project"),
                "build_file_below_root" => text!("the build file lies in this folder"),
                "library_not_returned" => text!("a library that the program needs is not in the result"),
                "assembly_switch" => text!("the project's own assembly, which SWARog cannot change"),
                "submodules_not_fetched" => text!("the project's git submodules were not fetched; their folders were empty"),
                other => koval_client::lang::Text::verbatim(clean(other, 60)),
            };
            out.push(self.say(text!("  {field} = {value}: {why}", field = clean(word(i, "field"), 30), value = quoted(word(i, "value")), why)));
        }
        for d in items(g, "downloads") {
            out.push(self.say(text!("  The build wanted to download {name} from {url}; name it in koval.toml under [[fetch]]", name = quoted(word(d, "name")), url = quoted(d["url"].as_str().unwrap_or_else(|| word(d, "git"))))));
        }
        if g["incomplete"] == true {
            out.push(self.say(text!("  The project was not searched to its end; there may be more.")));
        }
        out.push(self.say(text!("The whole command for the next try: koval job status {job}. As a file for koval build --recipe: koval job status {job} --write-recipe=FILE", job)));
    }
}

fn head(b: &Opened, l: In) -> String {
    l.say(text!("What KOVAL knows about the build {id} of {project}", id = clean(&b.job.id, 8).trim_end_matches('~'), project = quoted(&crate::view::short_project(&b.job.project))))
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, r) = (lang(i), &i.report);
    let mut s = Sheet { can: vec!["build"], ..Sheet::default() };
    let Some(b) = &r.job else { return s };
    (s.head, s.bad) = (head(b, l), b.warning(l));
    if r.loading {
        s.note = l.say(text!("Loading..."));
    } else if let Some(why) = &r.problem {
        s.bad = [s.bad, why.clone()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        s.can.push("refresh");
    } else {
        if r.parts.is_some() {
            s.can = vec!["back"];
        } else if r.known["guard"].is_object() {
            s.can.push("parts");
        }
        if r.parts.is_none() {
            s.can.push("said");
        }
        s.text = r.pages.text();
        s.note = r.pages.note(l);
        r.pages.buttons(&mut s.can);
    }
    s
}

impl State {
    pub fn again(&mut self, l: In) {
        if let Some(b) = self.job.as_ref().filter(|_| !self.loading) {
            let id = b.typed();
            self.pages = Pages::new(&self.parts.as_ref().map_or_else(|| l.report(&self.known, &id), |p| l.parts(p, &id)), room(&head(b, l), &b.warning(l)));
        }
    }
}

impl Panel {
    /// The report of the build on the screen, or again that of the last one.
    pub(super) async fn open_report(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        let job = {
            let mut i = s.inner.lock().unwrap();
            let Some(job) = i.open.clone().or_else(|| i.report.job.clone()) else { return Patch::new() };
            i.report = State { job: Some(job.clone()), loading: true, ..State::default() };
            job
        };
        if !self.open(s, Screen::Report, "report").await {
            return Patch::new();
        }
        let nav = s.nav();
        let got = match self.token(s).await {
            _ if job.others() => self.look_at(s, &job).await,
            Ok(token) => self.koval.known(&job.job.id, &token).await,
            Err(e) => Err(e),
        };
        if s.nav() != nav {
            return Patch::new();
        }
        if let Err(e) = &got {
            if e.code == koval_client::ErrorCode::Unauthorized {
                return self.failed(s, e);
            }
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            i.report.loading = false;
            match got {
                Ok(st) => {
                    i.report.known = st;
                    i.report.again(l);
                }
                Err(e) => i.report.problem = Some(l.trouble(&e)),
            }
        }
        self.draw(s)
    }

    pub(super) async fn report(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Patch {
        match action {
            "x_refresh" => self.open_report(s).await,
            "x_build" => {
                let Some(job) = s.inner.lock().unwrap().report.job.clone() else { return Patch::new() };
                self.show(s, job).await
            }
            "x_parts" => {
                let (nav, job) = (s.nav(), s.inner.lock().unwrap().report.job.clone());
                let Some(job) = job else { return Patch::new() };
                let got = match crate::api::job_path(true, &job.job.id, "guard") {
                    Ok(path) if job.others() => self.admin(s, &path).await,
                    Err(e) => Err(e),
                    _ => self.ask(s, move |c| c.guard_parts(&job.job.id)).await,
                };
                if s.nav() != nav {
                    return Patch::new();
                }
                {
                    let mut i = s.inner.lock().unwrap();
                    let l = lang(&i);
                    match got {
                        Ok(p) => i.report.parts = Some(p),
                        Err(e) => {
                            drop(i);
                            return if e.code == koval_client::ErrorCode::Unauthorized { self.failed(s, &e) } else { crate::view::patch! { "error" => l.trouble(&e) } };
                        }
                    }
                    i.report.again(l);
                }
                self.draw(s)
            }
            "x_said" => self.open_said(s).await,
            "x_back" => {
                {
                    let mut i = s.inner.lock().unwrap();
                    let l = lang(&i);
                    i.report.parts = None;
                    i.report.again(l);
                }
                self.draw(s)
            }
            "x_next" | "x_prev" => {
                s.inner.lock().unwrap().report.pages.turn(action == "x_next");
                self.draw(s)
            }
            _ => Patch::new(),
        }
    }
}
