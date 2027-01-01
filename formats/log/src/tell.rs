//! A line of the log as a sentence for a person, in any language there is a
//! file for: the same words in `koval` and in the panel. Everything here comes
//! from a server that the reader may not trust, so every value is made one
//! plain line, and what a stranger wrote stands apart in [`Told::foreign`].

use crate::record::Record;
use koval_lang::{text, Text};
use std::time::Duration;

/// What the reader may know: their own things, or everybody's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Own,
    Everybody,
}

/// One or more lines as a person reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    /// `2026-12-25 10:07:30`, UTC.
    pub time: String,
    pub who: Text,
    pub what: Text,
    /// Words of strangers, each in quotation marks that they cannot close.
    pub foreign: Vec<(String, String)>,
    pub job: Option<String>,
    /// info, warn or error; a failure is at least warn.
    pub severity: String,
    /// The same request again and again is told once.
    pub times: u64,
    /// Which of the lines given to [`story`] this is, the last of those told once.
    pub line: usize,
}

/// One line without control, bidirectional and zero-width characters, at most
/// `max` characters.
pub fn clean(s: &str, max: usize) -> String {
    let mut chars = s.chars().filter(|&c| !koval_lang::plain::hides(c)).map(|c| if c.is_control() { '\u{fffd}' } else { c });
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.pop();
        out.push('~');
    }
    out
}

/// In quotation marks; those inside, and backslashes, are marked. To be shown
/// as it is: cleaning it again would let words from the right turn others round.
pub fn quoted(s: &str) -> String {
    format!("\"{}\"", koval_lang::plain::contained(&clean(s, 500).replace('\\', "\\\\").replace('"', "\\\"")))
}

fn id(s: &Option<String>) -> String {
    clean(s.as_deref().unwrap_or("?"), 80)
}

fn size(n: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64 / 1024.0;
    let mut unit = 0;
    while v >= 1024.0 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

fn span(ms: u64) -> String {
    let s = Duration::from_millis(ms).as_secs();
    match s {
        0 => format!("{ms} ms"),
        1..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// `(12.3 MiB)` after a sentence, when the size is known.
fn sized(what: Text, bytes: Option<u64>) -> Text {
    match bytes {
        Some(n) => text!("{what} ({size})", what, size = size(n)),
        None => what,
    }
}

/// An action of the permission table.
fn action(word: &str) -> Text {
    match word {
        "self.read" => text!("reading one's own data"),
        "job.read" => text!("reading a build and its log"),
        "artifact.read" => text!("downloading a program"),
        "job.plan" => text!("planning a build"),
        "job.create" => text!("starting a build"),
        "job.cancel" => text!("cancelling a build"),
        "guard.allow" => text!("accepting a known advisory"),
        "pgo.read" => text!("reading a profile"),
        "pgo.write" => text!("sending a profile"),
        "webhook.create" => text!("adding a webhook"),
        "webhook.read" => text!("reading webhooks"),
        "webhook.delete" => text!("deleting a webhook"),
        "account.read" => text!("reading accounts"),
        "account.block" => text!("blocking an account"),
        "plugin.read" => text!("reading about plugins"),
        "plugin.action" => text!("asking a plugin"),
        "plugin.import" => text!("importing a plugin"),
        "plugin.stop" => text!("disabling a plugin"),
        "plugin.authorize" => text!("authorizing a plugin"),
        "plugin.remove" => text!("removing a plugin"),
        "cache.purge" => text!("emptying the cache"),
        "pair.create" => text!("making an install code"),
        "pair.revoke" => text!("withdrawing an install code"),
        "factor.read" => text!("reading second factors"),
        "factor.remove" => text!("removing a second factor"),
        "factor.enrol" => text!("adding a second factor"),
        "notice.write" => text!("changing notices"),
        "notice.lower" => text!("getting fewer notices"),
        "invite.write" => text!("invitations and requests for access"),
        "audit.read" => text!("reading the event log"),
        "admin.lock" => text!("locking an administrator out"),
        "policy.write" => text!("changing the policy"),
        "rights.grant" => text!("unblocking an account"),
        "key.revoke" => text!("revoking a signing key"),
        "data.purge" => text!("deleting data of others"),
        other => Text::from(clean(other, 60)),
    }
}

fn why(word: &Option<String>) -> Text {
    match word.as_deref().unwrap_or("other") {
        "not_signed_in" => text!("not signed in"),
        "wrong_role" => text!("wrong role"),
        "no_permission" => text!("no permission"),
        "not_listed" => text!("not on the list"),
        "bad_request" => text!("bad request"),
        "expired" => text!("expired"),
        "size" => text!("too large"),
        "rate" => text!("too often"),
        "blocked" => text!("the account is blocked"),
        "disabled" => text!("disabled"),
        "timeout" => text!("out of time"),
        "crash" => text!("crashed"),
        "no_factor" => text!("no second factor"),
        "wrong_proof" => text!("wrong proof"),
        "wrong_code" => text!("wrong code"),
        "by_owner" => text!("by its owner"),
        "by_admin" => text!("by an administrator"),
        "full_log" => text!("the log is full"),
        "other" => text!("another reason"),
        new => Text::from(clean(new, 40)),
    }
}

/// Events about a thing that belongs to `person`; who asked for it stands on
/// an `access` line.
fn about_a_thing(event: &str) -> bool {
    let family = event.split('.').next().unwrap_or("");
    matches!(family, "job" | "cache" | "code" | "pass" | "invitation" | "request") || event == "fetch"
}

fn who(r: &Record, view: View) -> Text {
    // Somebody else holds the pass; it acts for the one who made it.
    if let ("access" | "download", Some(n)) = (r.event.as_str(), r.grant) {
        return text!("install pass {n}", n);
    }
    match (r.by.as_deref(), r.person, view) {
        (Some("root"), ..) if r.factor.as_deref() == Some("release-list") => text!("release list, by root on the server"),
        (Some("root"), ..) => text!("root on the server"),
        (_, Some(n), View::Everybody) if about_a_thing(&r.event) => text!("belongs to {n}", n),
        (_, Some(n), View::Everybody) => text!("person {n}", n),
        (_, Some(_), View::Own) if about_a_thing(&r.event) => text!("yours"),
        (_, Some(_), View::Own) => text!("you"),
        // The server does not tell an owner which one.
        (Some("person"), None, _) => text!("an administrator"),
        (_, None, _) => text!("the server"),
    }
}

/// `doctor 0.1.0`
fn plugin(r: &Record) -> String {
    format!("{} {}", id(&r.plugin), id(&r.version))
}

fn what(r: &Record) -> Text {
    let n = |v: Option<u64>| v.unwrap_or(0);
    let act = || action(r.act.as_deref().unwrap_or("?"));
    let about = |what: Text| match r.target {
        Some(target) => text!("{what}, person {target}", what, target),
        None => what,
    };
    match r.event.as_str() {
        "sign.in" => text!("signed in"),
        "sign.refused" => text!("sign-in refused: {why}", why = why(&r.why)),
        // The line says what was decided, not that something was read: the
        // answer may still have been "not found".
        "access" => {
            let what = match (&r.what, r.action.as_deref().unwrap_or("?")) {
                // First: an author chooses the name of a route.
                (Some(what), "plugin.action") => text!("the address {route} of the plugin {plugin}", route = clean(what, 80), plugin = plugin(r)),
                (Some(what), _) if what == "accept-blocked" => text!("downloading a result that a blocked plugin took part in"),
                (_, word) => action(word),
            };
            match r.allowed {
                Some(true) => text!("request allowed: {what}", what),
                _ => text!("request refused: {what}", what),
            }
        }
        "job.created" => text!("build queued"),
        "job.started" => text!("build started"),
        "job.ended" => match r.result.as_deref() {
            Some("ok") => sized(text!("build done in {time}", time = span(n(r.ms))), r.bytes),
            _ => text!("build failed after {time}", time = span(n(r.ms))),
        },
        "job.cancelled" => match r.why.as_deref() {
            Some("other") | None => text!("build cancelled"),
            Some(_) => text!("build cancelled: {why}", why = why(&r.why)),
        },
        "fetch" => text!("sources fetched"),
        "cache.hit" => text!("found in the cache, not built again"),
        "cache.stored" => sized(text!("result kept in the cache"), r.bytes),
        "cache.purged" => text!("cache emptied: {count} results, {size}", count = n(r.count), size = size(n(r.bytes))),
        "sign" => match &r.key {
            Some(_) => text!("result signed with the key {key}", key = id(&r.key)),
            None => text!("result signed"),
        },
        "download" => sized(text!("result downloaded"), r.bytes),
        "webhook.sent" => match r.result.as_deref() {
            Some("ok") => text!("webhook sent"),
            _ => text!("webhook could not be sent"),
        },
        "code.made" => text!("install code {n} made", n = n(r.grant)),
        "pass.given" => text!("install code {n} used", n = n(r.grant)),
        "pass.used" => text!("install code {n} started a build", n = n(r.grant)),
        "code.withdrawn" => text!("install code {n} withdrawn", n = n(r.grant)),
        "invitation.made" => text!("invitation {n} made", n = n(r.grant)),
        "invitation.withdrawn" => text!("invitation {n} withdrawn", n = n(r.grant)),
        "request.made" => text!("request for access {n} came in", n = n(r.grant)),
        "request.closed" => text!("request for access {n} closed", n = n(r.grant)),
        "password.wrong" => text!("wrong invitation password"),
        "break_glass.made" => text!("break-glass token made"),
        "guard.verdict" => match r.what.as_deref().unwrap_or("") {
            "refused" => text!("KOVAL Guard refused the build"),
            "found" => text!("known vulnerabilities in the program"),
            "allowed" => text!("only accepted advisories in the program"),
            "none_known" => text!("no known advisory for the identified parts"),
            "none_known_partial" => text!("no known advisory for the identified parts; some were not identified"),
            "nothing_identified" => text!("no part of the program was identified, nothing was compared"),
            _ => text!("the program was not compared with known advisories"),
        },
        "guard.alert" => text!("alert {id}: a built program has a known vulnerability", id = id(&r.what)),
        "guard.alert_closed" => text!("alert {id} is over", id = id(&r.what)),
        "guard.taken_back" => text!("the source no longer says what it said about a part that is used here: {id}", id = id(&r.what)),
        "guard.server_alert" => text!("the server's own images have a known vulnerability with a repair: {id}", id = id(&r.what)),
        "guard.allowed" => text!("a known advisory was accepted for a time (exception {id})", id = id(&r.what)),
        "guard.allow_ended" => text!("exception {id} for a known advisory was ended", id = id(&r.what)),
        "factor.code" => text!("one-time code for a second factor made"),
        "factor.code_tried" => text!("ATTENTION: many wrong one-time codes for a second factor"),
        "factor.code_foreign" => text!("ATTENTION: typed a one-time code for a second factor that was made for somebody else"),
        "factor.added" => match r.what.as_deref() {
            Some("first") => text!("FIRST second factor added"),
            _ => text!("another second factor added"),
        },
        "factor.removed" => text!("second factor removed"),
        "factor.off" => text!("ATTENTION: phone code switched off after ten wrong ones"),
        "part.opened" => match r.what.as_deref() {
            Some("full") => text!("administrator's part opened"),
            _ => text!("administrator's part opened for reading"),
        },
        "factor.denied" => text!("second factor refused: {why}", why = why(&r.why)),
        "account.unblocked" => about(text!("account unblocked on the server")),
        "roles.loaded" => text!("role file taken"),
        "roles.refused" => text!("role file refused"),
        "key.made" => text!("new signing key {key}", key = id(&r.key)),
        "key.revoked" => text!("signing key {key} revoked", key = id(&r.key)),
        "act.asked" => text!("a program asks for: {act}; nothing has happened yet", act = act()),
        "act.denied" => match &r.act {
            Some(_) => text!("not approved: {act}: {why}", act = act(), why = why(&r.why)),
            None => text!("not approved: {why}", why = why(&r.why)),
        },
        "act.refused" => text!("the person said no to: {act}", act = act()),
        "act.disowned" => text!("\"I did not ask for this\": {act}; {count} requests of that program ended", act = act(), count = n(r.count)),
        "act.begun" => about(text!("begins: {act}", act = act())),
        "act.done" => text!("done: {act}", act = act()),
        "act.not_done" => text!("NOT done: {act}", act = act()),
        "account.block" => about(text!("account blocked")),
        "plugin.import" => text!("plugin {plugin} imported; it does nothing before a consent", plugin = plugin(r)),
        "plugin.authorize" => text!("plugin {plugin} authorized", plugin = plugin(r)),
        "plugin.disable" => text!("plugin {plugin} switched off", plugin = plugin(r)),
        "plugin.block" => text!("plugin {plugin} BLOCKED", plugin = plugin(r)),
        "plugin.remove" => text!("plugin {plugin} removed", plugin = plugin(r)),
        "publisher.add" => text!("publisher of plugins added or renewed"),
        "publisher.revoke" => text!("publisher of plugins REVOKED"),
        "changed" if r.what.as_deref() == Some("plugins") => text!("policy changed: which languages and scanners builds must use"),
        "changed" => text!("setting changed: {what}", what = id(&r.what)),
        "server.start" => text!("server started, version {version}", version = id(&r.version)),
        "server.stop" => text!("server stopped, version {version}", version = id(&r.version)),
        "still.here" => text!("sign of life of the log"),
        "status.polls" => text!("states of builds asked for {count} times in one minute", count = n(r.count)),
        "refusals.counted" => text!("{count} more refusals, only counted", count = n(r.count)),
        "callers.unknown" => text!("{count} requests without a valid identity from {address}", count = n(r.count), address = id(&r.address)),
        "address" => text!("address {address} of the line {of}", address = id(&r.address), of = id(&r.of)),
        "lines.lost" => text!("{count} LINES WERE LOST: they could not be written", count = n(r.count)),
        "recovered" => text!("half a line set aside after a crash, in {file}", file = id(&r.file)),
        "restored" => text!("server restored from a backup"),
        "file.closed" => text!("file of the log finished: {file}", file = id(&r.file)),
        "file.deleted" => text!("old file of the log deleted: {file}", file = id(&r.file)),
        "" => text!("a line that this version cannot read"),
        // What a newer server writes, and what a plugin does while it runs:
        // the server's own sentence.
        other => {
            let said = if r.text.is_empty() { clean(other, 60) } else { clean(&r.text, 200) };
            match &r.plugin {
                Some(plugin) => text!("plugin {plugin}: {said}", plugin = clean(plugin, 80), said),
                None => Text::from(said),
            }
        }
    }
}

fn time(t: &str) -> String {
    let t = clean(t, 24);
    match (t.get(..10), t.get(11..19)) {
        (Some(day), Some(hour)) => format!("{day} {hour}"),
        _ => t,
    }
}

pub fn tell(r: &Record, view: View) -> Told {
    Told {
        time: time(&r.time),
        who: who(r, view),
        what: what(r),
        foreign: r.foreign.iter().flatten().map(|(k, v)| (clean(k, 20), quoted(v))).collect(),
        job: r.job.as_deref().map(|j| clean(j, 36)),
        severity: if r.severity == "info" && r.result.as_deref() == Some("failed") { "warn".into() } else { clean(&r.severity, 5) },
        times: 1,
        line: 0,
    }
}

/// Lines in the order of time. A request that repeats right after itself is
/// told once, with its last time: reading a log makes such lines.
pub fn story<'a>(lines: impl IntoIterator<Item = &'a Record>, view: View) -> Vec<Told> {
    let mut out: Vec<Told> = Vec::new();
    let mut before: Option<&Record> = None;
    for (line, r) in lines.into_iter().enumerate() {
        let key = |r: &'a Record| (&r.event, &r.by, r.person, r.grant, &r.job, &r.action, &r.scope, r.allowed);
        let again = r.event == "access" && before.is_some_and(|b| key(b) == key(r));
        match out.last_mut() {
            Some(last) if again => {
                last.times += 1;
                last.time = time(&r.time);
                last.line = line;
            }
            _ => out.push(Told { line, ..tell(r, view) }),
        }
        before = Some(r);
    }
    out
}

/// The sentence with what repeats.
pub fn counted(t: &Told) -> Text {
    match t.times {
        1 => t.what.clone(),
        times => text!("{what} ({times} times)", what = t.what.clone(), times),
    }
}
