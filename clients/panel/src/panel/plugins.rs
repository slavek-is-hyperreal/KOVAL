//! The plugins of the server (docs/plugins.md): which there are, what each may
//! do and what KOVAL found in it, who builds what. Importing, throwing away and
//! switching off happen at once; everything else is only asked for
//! ([`Panel::ask_act`]). Names, reasons and paths are the publisher's words.

use super::account::{Busy, Screen};
use super::page::{fields, lang, In, Pages, Sheet, LINES};
use super::{Inner, Panel, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::lang::Text;
use koval_client::text;
use koval_plugin_check::report::Item;
use koval_plugin_check::say::{counted, quoted, sentence};
use koval_plugin_check::{is_error, COUNTED};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Lines of text under a table.
const UNDER: usize = 5;

#[derive(Clone, Copy, PartialEq, Default)]
enum Look {
    #[default]
    List,
    Import,
    Publishers,
    Publisher,
    Policy,
    One,
    /// What can be done with it.
    Do,
    Sure(Deed),
}

/// What can be done with one plugin.
#[derive(Clone, Copy, PartialEq)]
enum Deed {
    Authorize,
    ThrowAway,
    Disable,
    Block,
    Remove,
}

const DEEDS: [(&str, Deed); 5] = [("authorize", Deed::Authorize), ("throw_away", Deed::ThrowAway), ("disable", Deed::Disable), ("block", Deed::Block), ("remove", Deed::Remove)];

#[derive(Default)]
pub(super) struct State {
    look: Look,
    loading: bool,
    /// `GET /admin/plugins`.
    all: Value,
    /// `GET /admin/plugins/{digest}` of the one that is open.
    one: Value,
    publisher: Option<String>,
    pages: Pages,
    problem: Option<String>,
    /// What was done just now.
    said: Option<String>,
    /// The file that KOVAL reads now.
    pub importing: Option<String>,
    /// How an import ended, until this person has looked: good or not, and the words.
    pub imported: Option<(bool, Text)>,
    /// The choice of the form of the policy.
    every: bool,
}

fn word<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or("")
}

fn items<'a>(v: &'a Value, field: &str) -> &'a [Value] {
    v[field].as_array().map_or(&[], Vec::as_slice)
}

fn list_of(v: &Value) -> String {
    let all: Vec<&str> = v.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if all.is_empty() { "-".into() } else { clean(&all.join(", "), 1000) }
}

fn is_digest(d: &str) -> bool {
    d.strip_prefix("sha384:").is_some_and(|h| h.len() == 96 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

fn name(row: &Value) -> String {
    format!("{} {}", clean(word(row, "id"), 40), clean(word(row, "version"), 20))
}

fn state(s: &str) -> (Text, &'static str) {
    match s {
        "waiting" => (text!("waits"), "s-queued"),
        "enabled" => (text!("in use"), "s-done"),
        "disabled" => (text!("off"), "c-dim"),
        "blocked" => (text!("BLOCKED"), "s-failed"),
        "removed" => (text!("removed"), "c-dim"),
        other => (Text::verbatim(clean(other, 10)), "c-txt"),
    }
}

fn kind(k: &str) -> Text {
    match k {
        "language" => text!("language"),
        "scanner" => text!("scanner"),
        "compiler-pass" => text!("compiler pass"),
        "notifier" => text!("notifier"),
        other => Text::verbatim(clean(other, 14)),
    }
}

fn found(r: &str) -> Text {
    match r {
        "error" => text!("ERRORS"),
        "incomplete" => text!("NOT ALL COULD BE JUDGED"),
        "warning" => text!("warnings"),
        "nothing_found" => text!("nothing found (that is no proof)"),
        _ => text!("NOBODY HAS LOOKED"),
    }
}

/// Who does a job of the server, as `plugins::build::decides` of the server
/// decides it: a version in use; else one that somebody let in and that is off
/// or blocked now stops it; else KOVAL's own. A version that an update
/// replaced stops nothing.
enum Decides<'a> {
    Plugin(&'a Value),
    Own,
    Stopped(&'a Value),
}

fn decides<'a>(plugins: &'a [Value], kind: &str, id: &str) -> Decides<'a> {
    let mine = || plugins.iter().filter(|r| word(r, "id") == id && word(r, "kind") == kind);
    if let Some(r) = mine().find(|r| r["state"] == "enabled") {
        return Decides::Plugin(r);
    }
    let replaced = |r: &Value| r["state"] == "disabled" && r["why"] == "replaced";
    let stops = |r: &&Value| r["consents"].as_i64().unwrap_or(0) > 0 && matches!(word(r, "state"), "disabled" | "blocked") && !replaced(r);
    mine().find(stops).map_or(Decides::Own, Decides::Stopped)
}

impl In {
    /// Which plugin builds which language, who reads the results, and where
    /// SWARog comes from. The second: something of it fails builds.
    fn who_does_what(self, all: &Value) -> (Vec<String>, bool) {
        let plugins = items(all, "plugins");
        let policy = &all["policy"];
        let (mut lines, mut bad) = (Vec::new(), false);
        // The sentence, and whether something fails.
        let line = |what: String, by: Decides, own: Text| {
            let failing = matches!(by, Decides::Stopped(_));
            let said = match by {
                Decides::Plugin(r) => text!("{what}: the plugin {name}", what, name = name(r)),
                Decides::Own => text!("{what}: {own}", what, own),
                Decides::Stopped(r) => text!("! {what}: FAILS, because the plugin {name} is {state}", what, name = name(r), state = state(word(r, "state")).0),
            };
            (self.say(said), failing)
        };
        let mut all_of = Vec::new();
        let mut ids: Vec<&str> = items(policy, "languages").iter().filter_map(Value::as_str).chain(["rust", "c"]).collect();
        ids.extend(plugins.iter().filter(|r| word(r, "kind") == "language").map(|r| word(r, "id")));
        let mut seen = std::collections::BTreeSet::new();
        for id in ids.into_iter().filter(|id| seen.insert(*id)) {
            let by = decides(plugins, "language", id);
            if matches!(by, Decides::Own) && !matches!(id, "rust" | "c") {
                continue;
            }
            all_of.push(line(self.say(text!("Builds of {language}", language = clean(id, 20))), by, text!("KOVAL's own image")));
        }
        let scanners = items(policy, "scanners");
        match scanners {
            [] => all_of.push(line(self.say(text!("Reads the finished programs")), decides(plugins, "scanner", "doctor"), text!("KOVAL's own scan"))),
            [one] => {
                let id = one.as_str().unwrap_or("");
                match decides(plugins, "scanner", id) {
                    Decides::Own => {
                        all_of.push((self.say(text!("! Reads the finished programs: EVERY BUILD FAILS, the policy wants the scanner {id} and it is not let in", id = clean(id, 40))), true));
                    }
                    by => all_of.push(line(self.say(text!("Reads the finished programs")), by, Text::verbatim(""))),
                }
            }
            more => {
                all_of.push((self.say(text!("! Reads the finished programs: EVERY BUILD FAILS, the policy wants {count} scanners and this KOVAL runs one", count = more.len())), true));
            }
        }
        all_of.push(line("SWARog".into(), decides(plugins, "compiler-pass", "swarog"), text!("the one in the build image, if that holds one; this list cannot tell")));
        for (said, failing) in all_of {
            lines.push(said);
            bad |= failing;
        }
        (lines, bad)
    }

    /// Everything the server told about one plugin, for reading in pages.
    fn all_of(self, v: &Value) -> String {
        let (row, m, seen) = (&v["plugin"], &v["manifest"], &v["findings"]);
        let mut out = vec![self.say(text!("{name}: {state}; {kind}; publisher {publisher}", name = name(row), state = state(word(row, "state")).0, kind = kind(word(row, "kind")), publisher = clean(word(row, "publisher"), 40)))];
        if let Some(reason) = row["reason"].as_str() {
            out.push(self.say(text!("Reason: {reason}", reason = quoted(reason))));
        }
        if row["why"] == "modified" || row["files"] == "modified" {
            out.push(self.say(text!("! KOVAL switched it off: its files are not those that were let in.")));
        }
        out.push(self.say(text!("What KOVAL found in its files: {result}", result = found(word(seen, "result")))));
        let list = |field: &str| -> Vec<Item> { items(seen, field).iter().filter_map(|i| serde_json::from_value(i.clone()).ok()).collect() };
        let (own, rest) = (list("own"), list("list"));
        for f in own.iter().filter_map(Item::finding) {
            out.push(self.say(text!("  KOVAL SAW ITSELF: {finding}", finding = sentence(&f))));
        }
        for i in rest.iter().filter(|i| !COUNTED.contains(&i.code.as_str())) {
            let Some(f) = i.finding() else { continue };
            out.push(self.say(if is_error(&i.code) { text!("  ERROR: {finding}", finding = sentence(&f)) } else { text!("  warning: {finding}", finding = sentence(&f)) }));
        }
        for (code, n) in seen["totals"].as_object().into_iter().flatten() {
            let (n, listed) = (n.as_u64().unwrap_or(0), own.iter().chain(&rest).filter(|i| i.code == *code).count() as u64);
            if COUNTED.contains(&code.as_str()) {
                let n = if code == "address" { seen["hosts"].as_u64().unwrap_or(n) } else { n };
                out.push(format!("  {}: {n}", self.say(counted(code))));
            } else if n > listed {
                out.push(self.say(text!("  and {count} more of the kind {kind}", count = n - listed, kind = clean(code, 40))));
            }
        }
        if m.is_object() {
            out.push(self.say(text!("It says of itself: {name}. {summary}", name = quoted(word(m, "name")), summary = quoted(word(m, "summary")))));
            for x in items(m, "permissions") {
                out.push(self.say(text!("May: {permission}, because: {why}", permission = clean(word(x, "name"), 60), why = quoted(word(x, "why")))));
            }
            for x in items(m, "sends_to") {
                out.push(self.say(text!("Sends to: {server}", server = quoted(x["host"].as_str().unwrap_or_else(|| word(x, "host_from_setting"))))));
            }
            for x in items(&m["api"], "actions") {
                let action = word(x, "name");
                out.push(self.say(text!("Offers {action}: {text}. Roles that may use it: {roles}", action = clean(action, 60), text = quoted(word(x, "text")), roles = list_of(&row["grants"][action]))));
            }
        } else {
            out.push(self.say(text!("! Its record breaks a rule of this version of KOVAL, so it cannot be shown and does not start.")));
        }
        let d = &v["difference"];
        if d.is_object() {
            out.push(self.say(text!("Compared with the version in use, {version}:", version = clean(word(d, "version"), 20))));
            for (field, name) in [
                ("permissions_new", text!("new permissions")),
                ("actions_new", text!("new actions")),
                ("actions_wider", text!("now for things of all people")),
                ("routes_run_new", text!("addresses that now run the plugin")),
                ("routes_new", text!("new or changed addresses")),
                ("permissions_gone", text!("permissions no longer asked for")),
                ("actions_gone", text!("actions that are gone")),
                ("files_new", text!("new files")),
                ("files_changed", text!("changed files")),
                ("files_gone", text!("files that are gone")),
                ("other", text!("other parts that differ")),
            ] {
                if !items(d, field).is_empty() {
                    out.push(format!("  {}: {}", self.say(name), list_of(&d[field])));
                }
            }
            if d["older"] == true {
                out.push(self.say(text!("  ! It is OLDER than the version in use.")));
            }
        }
        out.push(self.say(text!("Builds it took part in (at most 200 are counted): {count}", count = items(v, "jobs").len())));
        out.push(self.say(text!("Digest: {digest}", digest = clean(word(row, "digest"), 110))));
        for f in items(m, "files") {
            out.push(self.say(text!("File {path} ({role}), {bytes} bytes, SHA-384 {sha384}", path = quoted(word(f, "path")), role = clean(word(f, "role"), 20), bytes = f["bytes"].as_u64().unwrap_or(0), sha384 = clean(word(f, "sha384"), 96))));
        }
        out.join("\n")
    }

    fn deed(self, d: Deed) -> (Text, Text) {
        match d {
            Deed::Authorize => (text!("! Let it in"), text!("asks for your approval; then builds use it")),
            Deed::ThrowAway => (text!("Throw it away"), text!("at once; the package can be imported again")),
            Deed::Disable => (text!("Switch it off"), text!("at once; running builds end with it, new ones do not get it")),
            Deed::Block => (text!("! Block it"), text!("asks for your approval; then its builds stop, its programs are held back")),
            Deed::Remove => (text!("! Remove it"), text!("asks for your approval; then its files are gone")),
        }
    }
}

/// What the state of a plugin allows.
fn deeds(row: &Value) -> &'static [Deed] {
    match word(row, "state") {
        "waiting" => &[Deed::Authorize, Deed::ThrowAway, Deed::Block],
        "enabled" => &[Deed::Disable, Deed::Authorize, Deed::Block, Deed::Remove],
        "disabled" => &[Deed::Authorize, Deed::Block, Deed::Remove],
        "blocked" => &[Deed::Authorize, Deed::Remove],
        _ => &[],
    }
}

/// `doctor.report.read=koval-read, ...` as the act takes it.
fn grants(typed: &str) -> Result<Value, String> {
    let mut all: Map<String, Value> = Map::new();
    for one in typed.split([' ', ',']).filter(|w| !w.is_empty()) {
        let Some((action, role)) = one.split_once('=').filter(|(a, r)| !a.is_empty() && !r.is_empty()) else { return Err(clean(one, 60)) };
        if let Some(roles) = all.entry(action).or_insert_with(|| json!([])).as_array_mut().filter(|r| !r.contains(&json!(role))) {
            roles.push(json!(role));
        }
    }
    Ok(Value::Object(all))
}

fn words(typed: &str) -> Vec<&str> {
    typed.split([' ', ',']).filter(|w| !w.is_empty()).collect()
}

pub(super) fn sheet(i: &Inner) -> Sheet {
    let (l, p) = (lang(i), &i.plugins);
    let mut s = Sheet { can: vec!["plugins"], ..Sheet::default() };
    if p.look == Look::List {
        s.can = vec!["server"];
    }
    if p.loading {
        s.head = l.say(text!("Loading..."));
        return s;
    }
    if let Some(why) = &p.problem {
        s.bad = why.clone();
        s.can.push("refresh");
        return s;
    }
    let row = &p.one["plugin"];
    match p.look {
        Look::List => list(&mut s, p, l),
        Look::Import => {
            s.head = l.say(text!("Import a plugin"));
            s.text = l.say(text!("Somebody with access to the server puts the file into its import folder:\n  KOVAL_PLUGIN_DIR/import, by default plugin-store/import beside the database\nType its name here, without a path. A package gets no right by the import: KOVAL reads it, and it waits until you let it in. That can take minutes; you can go on meanwhile."));
            s.can.extend(["f_file", "import_yes"]);
        }
        Look::Publishers => {
            s.table = "publishers";
            s.head = l.say(text!("Publishers: whose plugins this server takes"));
            match p.all["publishers"].as_array() {
                None => s.bad = l.say(text!("The stored publishers cannot be read; the server's own messages say why.")),
                Some(all) if all.is_empty() => s.text = l.say(text!("None, so this server takes no plugin.")),
                Some(all) => s.rows = all.iter().map(|one| json!({"id": word(one, "id"), "cells": [clean(word(one, "id"), 30), clean(&quoted(word(one, "name")), 40), {"t": items(&one["keys"], "keys").len().to_string(), "c": "c-dim"}]})).collect(),
            }
            s.note = l.say(text!("Add one, or give one new keys, on your computer, where you have its file: koval admin plugin publisher add FILE. Compare the key ids over a second way first."));
        }
        Look::Publisher => {
            let Some(one) = items(&p.all, "publishers").iter().find(|o| p.publisher.as_deref() == o["id"].as_str()) else { return s };
            s.can[0] = "publishers";
            s.head = l.say(text!("Publisher {id}", id = clean(word(one, "id"), 60)));
            s.text = p.pages.text();
            p.pages.buttons(&mut s.can);
            s.note = l.say(text!("Revoking is for good: every plugin of this publisher is blocked, and builds that need one fail."));
            s.can.push("revoke");
            s.at = word(one, "id").to_string();
        }
        Look::Policy => policy(&mut s, p, l),
        Look::One => {
            s.head = name(row);
            s.text = p.pages.text();
            s.note = p.pages.note(l);
            p.pages.buttons(&mut s.can);
            if !deeds(row).is_empty() {
                s.can.push("do");
            }
        }
        Look::Do => {
            s.can = vec!["back"];
            s.table = "menu";
            s.head = l.say(text!("{name}: what can be done", name = name(row)));
            s.rows = deeds(row)
                .iter()
                .filter_map(|d| {
                    let (id, (name, what)) = (DEEDS.iter().find(|x| x.1 == *d)?.0, l.deed(*d));
                    Some(json!({"id": id, "cells": [l.say(name), {"t": l.say(what), "c": "c-dim"}]}))
                })
                .collect();
            s.note = l.say(text!("! marks a dangerous act: this panel only asks for it, and nothing happens before you approve it."));
        }
        Look::Sure(d) => sure(&mut s, p, d, l),
    }
    if matches!(p.look, Look::One | Look::Do | Look::Sure(_)) {
        s.at = word(row, "digest").to_string();
    }
    s
}

fn list(s: &mut Sheet, p: &State, l: In) {
    s.table = "plugins";
    let plugins = items(&p.all, "plugins");
    s.rows = plugins
        .iter()
        .map(|r| {
            let (said, class) = state(word(r, "state"));
            // A row has an id of 64 characters at most; a digest is longer.
            json!({"id": word(r, "digest").get(7..71).unwrap_or(""), "cells": [{"t": l.say(said), "c": class}, name(r), l.say(kind(word(r, "kind"))), {"t": clean(word(r, "publisher"), 20), "c": "c-dim"}]})
        })
        .collect();
    let (does, bad) = l.who_does_what(&p.all);
    let under = p.pages.clone();
    s.head = match (&p.said, &p.importing) {
        (Some(said), _) => said.clone(),
        (None, Some(file)) => l.say(text!("KOVAL reads {file}; that can take minutes", file = quoted(file))),
        _ if plugins.is_empty() => l.say(text!("There are no plugins on this server.")),
        _ => l.say(text!("Plugins")),
    };
    if bad {
        s.bad = l.say(text!("Some builds fail now; read below."));
    }
    if under.is_empty() { s.text = does.join("\n") } else { s.text = under.text() }
    p.pages.buttons(&mut s.can);
    s.can.extend(["publishers", "policy"]);
    if p.importing.is_none() {
        s.can.push("import");
    }
}

fn policy(s: &mut Sheet, p: &State, l: In) {
    s.head = l.say(text!("Policy: what every build must keep to"));
    let now = &p.all["policy"];
    if !now.is_object() {
        s.bad = l.say(text!("The stored policy cannot be read; the server's own messages say why. A new one is not offered here, because it would replace what nobody can see."));
        return;
    }
    s.text = l.say(text!(
        "In force: languages {languages}; scanners {scanners}; every file that can be run was read: {every}\nLanguages: ids in the order in which they are asked whose a project is, then rust, c, the others. Scanner: at most one; once it is named, no build passes without it.",
        languages = list_of(&now["languages"]),
        scanners = list_of(&now["scanners"]),
        every = if now["every_file_scanned"] == true { text!("yes") } else { text!("no") }
    ));
    s.note = l.say(if p.every { text!("New: a build FAILS when a file that can be run was read by no scanner. The whole old policy is replaced.") } else { text!("New: files that no scanner read are only named. The whole old policy is replaced.") });
    s.can.extend(["f_langs", "f_scan", "every", "ask"]);
    s.at = "policy".into();
}

fn sure(s: &mut Sheet, p: &State, d: Deed, l: In) {
    let row = &p.one["plugin"];
    let what = name(row);
    s.can = vec!["do"];
    let (head, body, button) = match d {
        Deed::Authorize => {
            let offers: Vec<String> = items(&p.one["manifest"]["api"], "actions").iter().map(|a| l.say(text!("  {action}; its author proposes: {roles}", action = clean(word(a, "name"), 60), roles = list_of(&a["suggest"])))).collect();
            let body = if offers.is_empty() {
                l.say(text!("It offers nothing that a role could be allowed to use. The text that you approve holds all that it may do and what KOVAL found in it."))
            } else {
                s.can.push("f_grants");
                l.say(text!("Which roles may use what it offers? Write ACTION=ROLE, with blanks between them; what is not named is not given.\n{offers}", offers = offers.join("\n")))
            };
            (text!("Ask to let {name} in?", name = what), body, "ask")
        }
        Deed::ThrowAway => (text!("Throw {name} away?", name = what), l.say(text!("It was never in use, so no build misses it.")), "yes"),
        Deed::Disable => (text!("Switch {name} off?", name = what), l.say(text!("It happens at once. Builds that run now end with it. New builds that need it FAIL until you let a version in again or remove this one: KOVAL does not quietly take its own image instead.")), "yes"),
        Deed::Block => {
            s.can.push("f_reason");
            (text!("Ask to block {name}?", name = what), l.say(text!("After your approval its running builds are stopped, and its programs are given out only to whoever says that they want them all the same. Everybody who asks for one reads your reason (at most 200 characters):")), "ask")
        }
        Deed::Remove => (text!("Ask to remove {name}?", name = what), l.say(text!("After your approval its files are gone from the server. The text that you approve says what builds use afterwards.")), "ask"),
    };
    s.head = l.say(head);
    s.text = body;
    s.can.push(button);
}

impl Panel {
    /// `done`: what has just happened; it stays above the list.
    pub(super) async fn open_plugins(self: &Arc<Self>, s: &Arc<Session>, done: Option<String>) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            let (importing, imported) = (i.plugins.importing.take(), i.plugins.imported.take());
            let l = lang(&i);
            let said = done.or_else(|| imported.map(|(_, t)| l.say(t)));
            i.plugins = State { importing, said, loading: true, ..State::default() };
        }
        if !self.open(s, Screen::Plugins, "plugins").await {
            return Patch::new();
        }
        self.load_plugins(s).await
    }

    async fn load_plugins(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        let nav = s.nav();
        let got = self.ask(s, |c| c.admin_plugins()).await;
        if s.nav() != nav {
            return Patch::new();
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            i.plugins.loading = false;
            match got {
                Ok(v) => {
                    let (does, _) = l.who_does_what(&v);
                    i.plugins.pages = Pages::new(&does.join("\n"), UNDER);
                    i.plugins.all = v;
                }
                Err(e) if e.code == koval_client::ErrorCode::Unauthorized => {
                    drop(i);
                    return self.failed(s, &e);
                }
                Err(e) => i.plugins.problem = Some(l.trouble(&e)),
            }
        }
        self.draw(s)
    }

    /// Another part of the screen, from what is known; the fields are empty or as given.
    fn plugins_look(&self, s: &Session, look: Look, given: Patch) -> Patch {
        {
            let mut i = s.inner.lock().unwrap();
            i.plugins.look = look;
            i.plugins.said = None;
        }
        self.plugins_pages(s);
        let mut p = self.draw(s);
        p.extend(fields());
        p.extend(given);
        p
    }

    /// The text of the look in pages, in the language of now.
    pub(super) fn plugins_pages(&self, s: &Session) {
        let mut i = s.inner.lock().unwrap();
        let l = lang(&i);
        let p = &mut i.plugins;
        p.pages = match p.look {
            Look::List => Pages::new(&l.who_does_what(&p.all).0.join("\n"), UNDER),
            Look::One => Pages::new(&l.all_of(&p.one), LINES),
            Look::Publisher => match items(&p.all, "publishers").iter().find(|o| p.publisher.as_deref() == o["id"].as_str()) {
                Some(o) => {
                    let keys = items(&o["keys"], "keys").iter().map(|k| l.say(text!("Key {id} ({algorithm}): {status}", id = clean(word(k, "keyid"), 100), algorithm = clean(word(k, "alg"), 30), status = clean(word(k, "status"), 20))));
                    let head = l.say(text!("They call themselves {name}. Their file has the number {counter}.", name = quoted(word(o, "name")), counter = o["counter"].as_u64().unwrap_or(0)));
                    Pages::new(&std::iter::once(head).chain(keys).collect::<Vec<_>>().join("\n"), LINES - 2)
                }
                None => Pages::default(),
            },
            _ => Pages::default(),
        };
    }

    async fn open_plugin(self: &Arc<Self>, s: &Arc<Session>, short: &str) -> Patch {
        let nav = s.nav();
        let digest = {
            let mut i = s.inner.lock().unwrap();
            let found = items(&i.plugins.all, "plugins").iter().map(|r| word(r, "digest").to_string()).find(|d| is_digest(d) && d.get(7..71) == Some(short));
            let Some(d) = found else { return Patch::new() };
            (i.plugins.look, i.plugins.loading, i.plugins.said) = (Look::One, true, None);
            d
        };
        if !self.push(s, &self.draw(s)).await {
            return Patch::new();
        }
        let got = self.ask(s, move |c| c.admin_plugin(&digest)).await;
        if s.nav() != nav {
            return Patch::new();
        }
        {
            let mut i = s.inner.lock().unwrap();
            let l = lang(&i);
            i.plugins.loading = false;
            match got {
                Ok(v) => i.plugins.one = v,
                Err(e) if e.code == koval_client::ErrorCode::Unauthorized => {
                    drop(i);
                    return self.failed(s, &e);
                }
                Err(e) => i.plugins.problem = Some(l.trouble(&e)),
            }
        }
        self.plugins_pages(s);
        self.draw(s)
    }

    pub(super) async fn plugins(self: &Arc<Self>, s: &Arc<Session>, action: &str, typed: &HashMap<String, String>) -> Patch {
        let given = |k: &str| typed.get(k).map_or("", |v| v.trim());
        let (look, at) = {
            let i = s.inner.lock().unwrap();
            if i.plugins.loading {
                return Patch::new();
            }
            (i.plugins.look, sheet(&i).at)
        };
        // A press on an older picture, of another plugin or publisher.
        if matches!(action, "x_yes" | "x_ask" | "x_revoke") && given("x_at") != at {
            return Patch::new();
        }
        match (action, look) {
            ("x_refresh", _) => self.open_plugins(s, None).await,
            ("x_next" | "x_prev", _) => {
                s.inner.lock().unwrap().plugins.pages.turn(action == "x_next");
                self.draw(s)
            }
            ("x_import", Look::List) => self.plugins_look(s, Look::Import, Patch::new()),
            ("x_import_yes", Look::Import) => self.import(s, given("x_file")).await,
            ("x_publishers", Look::List | Look::Publisher) => self.plugins_look(s, Look::Publishers, Patch::new()),
            ("x_policy", Look::List) => {
                let given = {
                    let mut i = s.inner.lock().unwrap();
                    let now = i.plugins.all["policy"].clone();
                    i.plugins.every = now["every_file_scanned"] == true;
                    let list = |f: &str| if items(&now, f).is_empty() { String::new() } else { list_of(&now[f]) };
                    patch! { "x_langs" => list("languages"), "x_scan" => list("scanners") }
                };
                self.plugins_look(s, Look::Policy, given)
            }
            ("x_every", Look::Policy) => {
                let mut i = s.inner.lock().unwrap();
                i.plugins.every = !i.plugins.every;
                drop(i);
                self.draw(s)
            }
            ("x_ask", Look::Policy) => {
                let every = s.inner.lock().unwrap().plugins.every;
                let (languages, scanners) = (words(given("x_langs")), words(given("x_scan")));
                let l = lang(&s.inner.lock().unwrap());
                if scanners.len() > 1 {
                    return patch! { "error" => l.say(text!("One scanner at most: with two of them every build fails.")) };
                }
                let about = l.say(text!("languages {languages}; scanners {scanners}", languages = list_of(&json!(languages)), scanners = list_of(&json!(scanners))));
                self.ask_act(s, "policy.write", "policy", json!({"policy": {"languages": languages, "scanners": scanners, "every_file_scanned": every}}), about).await
            }
            ("x_revoke", Look::Publisher) => self.ask_act(s, "plugin.remove", &at, json!({"do": "revoke_publisher"}), at.clone()).await,
            ("x_do", Look::One | Look::Sure(_)) => self.plugins_look(s, Look::Do, Patch::new()),
            ("x_back", Look::Do) => self.plugins_look(s, Look::One, Patch::new()),
            ("x_yes", Look::Sure(d @ (Deed::ThrowAway | Deed::Disable))) => self.at_once(s, d, at).await,
            ("x_ask", Look::Sure(d)) => {
                let (l, about) = {
                    let i = s.inner.lock().unwrap();
                    (lang(&i), name(&i.plugins.one["plugin"]))
                };
                let (act, values) = match d {
                    Deed::Authorize => match grants(given("x_grants")) {
                        Ok(g) => ("plugin.authorize", json!({"do": "plugin", "grants": g})),
                        Err(word) => return patch! { "error" => l.say(text!("Not understood: {word}. Write for example doctor.report.read=koval-read", word)) },
                    },
                    Deed::Block if given("x_reason").is_empty() => return patch! { "error" => l.say(text!("Give the reason.")) },
                    Deed::Block => ("plugin.remove", json!({"do": "block", "reason": given("x_reason")})),
                    Deed::Remove => ("plugin.remove", json!({"do": "remove"})),
                    _ => return Patch::new(),
                };
                self.ask_act(s, act, &at, values, about).await
            }
            (a, Look::List | Look::Publishers | Look::Do) => {
                let Some(id) = a.strip_prefix("x_pick:") else { return Patch::new() };
                match look {
                    Look::List => self.open_plugin(s, id).await,
                    Look::Publishers => {
                        s.inner.lock().unwrap().plugins.publisher = Some(id.to_string());
                        self.plugins_look(s, Look::Publisher, Patch::new())
                    }
                    _ => {
                        let (now, d) = (s.inner.lock().unwrap().plugins.one["plugin"].clone(), DEEDS.iter().find(|d| d.0 == id).map(|d| d.1));
                        let Some(d) = d.filter(|d| deeds(&now).contains(d)) else { return Patch::new() };
                        // What is given now, so that asking again for a version takes nothing away unsaid.
                        let had: Vec<String> = now["grants"].as_object().into_iter().flatten().flat_map(|(a, roles)| roles.as_array().into_iter().flatten().filter_map(move |r| Some(format!("{a}={}", r.as_str()?)))).collect();
                        self.plugins_look(s, Look::Sure(d), patch! { "x_grants" => clean(&had.join(" "), 1000) })
                    }
                }
            }
            _ => Patch::new(),
        }
    }

    /// What needs no approval: throwing away and switching off.
    async fn at_once(self: &Arc<Self>, s: &Arc<Session>, d: Deed, digest: String) -> Patch {
        let nav = s.nav();
        let what = name(&s.inner.lock().unwrap().plugins.one["plugin"]);
        let got = {
            let _busy = Busy::new(s);
            let (method, path) = if d == Deed::Disable { (reqwest::Method::POST, format!("/admin/plugins/{digest}/disable")) } else { (reqwest::Method::DELETE, format!("/admin/plugins/{digest}")) };
            match self.token(s).await {
                Ok(token) => self.koval.act(self.signer(s).as_deref(), &token, method, &path, None).await,
                Err(e) => Err(e.into()),
            }
        };
        let l = lang(&s.inner.lock().unwrap());
        match got {
            Ok((_, unwritten)) => {
                s.inner.lock().unwrap().account.unwritten |= unwritten;
                if s.nav() != nav {
                    return Patch::new();
                }
                let said = if d == Deed::Disable { text!("{name} is switched off.", name = what) } else { text!("{name} is thrown away.", name = what) };
                self.open_plugins(s, Some(l.say(said))).await
            }
            Err(no) if no.e.http_status == Some(401) => self.failed(s, &no.e),
            // Also after the person has left: silence would read as done.
            Err(no) => {
                let why = refused(&no, l);
                patch! { "error" => l.say(if d == Deed::Disable { text!("{name} was NOT switched off: {why}", name = what, why) } else { text!("{name} was NOT thrown away: {why}", name = what, why) }) }
            }
        }
    }

    /// KOVAL reads a package for minutes, so nobody waits for it: the end is
    /// told on this screen, and at the top of the first one.
    async fn import(self: &Arc<Self>, s: &Arc<Session>, file: &str) -> Patch {
        let l = lang(&s.inner.lock().unwrap());
        if file.is_empty() || file.contains(['/', '\\']) {
            return patch! { "error" => l.say(text!("Give the name of the file, without a path.")) };
        }
        {
            let mut i = s.inner.lock().unwrap();
            if i.plugins.importing.is_some() {
                return Patch::new();
            }
            i.plugins.importing = Some(clean(file, 100));
        }
        let (panel, session, file) = (self.clone(), s.clone(), file.to_string());
        tokio::spawn(async move {
            let got = match panel.token(&session).await {
                Ok(token) => panel.koval.act(panel.signer(&session).as_deref(), &token, reqwest::Method::POST, "/admin/plugins/import", Some(&json!({"file": file}))).await,
                Err(e) => Err(e.into()),
            };
            let here = {
                let mut i = session.inner.lock().unwrap();
                i.plugins.importing = None;
                let l = lang(&i);
                i.plugins.imported = Some(match got {
                    Ok((v, unwritten)) => {
                        i.account.unwritten |= unwritten;
                        (true, text!("{name} is imported and waits for you. Found in its files: {result}", name = name(&v), result = found(word(&v, "result"))))
                    }
                    Err(no) => (false, text!("{file} was NOT imported: {why}", file = quoted(&file), why = refused(&no, l))),
                });
                i.account.screen == Screen::Plugins && i.plugins.look == Look::List && !i.plugins.loading
            };
            if panel.get(session.id).is_none() {
                return;
            }
            if here {
                {
                    let mut i = session.inner.lock().unwrap();
                    let l = lang(&i);
                    i.plugins.said = i.plugins.imported.take().map(|(_, t)| l.say(t));
                }
                let p = panel.load_plugins(&session).await;
                panel.push(&session, &p).await;
            }
        });
        self.open_plugins(s, None).await
    }
}

/// Why KOVAL did not, in the reader's language where it says it in both.
fn refused(no: &Refusal, l: In) -> String {
    match &no.text {
        Some(both) => clean(l.of(both), 400),
        None => l.trouble(&no.e),
    }
}
