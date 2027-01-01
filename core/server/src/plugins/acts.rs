//! What an administrator does with plugins, publishers and the policy.
//!
//! Everything here but [`disable`] is dangerous, and **nothing here asks
//! whether it was approved**: whoever holds the approval calls these functions
//! inside one write transaction of their own.
//!
//! 1. [`form`] reads the request and looks nothing up.
//! 2. [`state`] is everything the text is made from; `Err` says why the act
//!    is not possible now. Its digest is the snapshot's.
//! 3. [`text`] and [`name`] are made from the state alone; [`moment`] says
//!    what changes by itself.
//! 4. [`apply`] makes the state again. If it is not the one that was shown,
//!    nothing is done ([`Refused::Changed`], 409).
//! 5. After the commit: [`stop_jobs`] at once, [`later`] for the files.
//!
//! No function here begins, commits, touches a file or stops a job, so a
//! transaction that is rolled back has done nothing.

use super::difference::difference;
use super::build;
use super::run;
use super::store::{is_digest, Store};
use super::tables::{self, why, Grants, Policy, Row};
use super::{begin, locked, By, Refused, State};
use crate::acts::act::quoted;
use crate::rolemap::Bundle;
use koval_lang::{text, Text};
use crate::logbook::Logbook;
use koval_log::event::{Act as LogAct, Digest, Entry, Foreign, Ident, Plugin as LogPlugin};
use koval_plugin_check::report::Item;
use koval_plugin_check::{is_error, say, COUNTED, NOT_JUDGED, SINGLE};
use koval_plugin_format::manifest::{is_id, Answer, Manifest, PluginKind, Role};
use koval_plugin_format::package::check_stored;
use koval_plugin_format::publisher::{Publisher, Publishers};
use koval_plugin_format::text::is_plain_line;
use koval_provenance::keys::KeyState;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// The longest reason of a block, in characters.
pub const MAX_REASON: usize = 200;
/// What a stopped job says. The code is the one of a cancelled job.
pub const BLOCKED: &str = koval_lang::known!("KV-C0001: cancelled: an administrator blocked a plugin that this build uses");

/// An act on one object, with a right form. Nothing of it is known to exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// First consent, on again, or other grants for the enabled one.
    Authorize { digest: String, grants: Grants },
    AddPublisher { id: String, file: String },
    /// After a theft: no old key signed the file.
    ReplacePublisher { id: String, file: String },
    /// Signed with the active old keys.
    RenewPublisher { id: String, signed: String },
    Block { digest: String, reason: String },
    Remove { digest: String },
    RevokePublisher { id: String },
    SetPolicy { policy: Policy },
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Authorize {
    Plugin { grants: Grants },
    AddPublisher { file: String },
    ReplacePublisher { file: String },
    RenewPublisher { signed: String },
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Remove {
    Block { reason: String },
    #[serde(rename = "remove")]
    Files {},
    RevokePublisher {},
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetPolicy {
    policy: Policy,
}

/// Reads a request for `action` (a name of the table of actions).
pub fn form(action: &str, object: &str, values: &Value) -> Result<Act, Refused> {
    fn read<T: serde::de::DeserializeOwned>(values: &Value) -> Result<T, Refused> {
        T::deserialize(values).map_err(|_| Refused::Form)
    }
    let digest = || is_digest(object).then(|| object.to_string()).ok_or(Refused::Form);
    let id = || is_id(object).then(|| object.to_string()).ok_or(Refused::Form);
    let own_file = |file: &str| (parse_publisher(file)?.id == object).then_some(()).ok_or(Refused::Form);
    Ok(match action {
        "plugin.authorize" => match read(values)? {
            Authorize::Plugin { grants } => Act::Authorize { digest: digest()?, grants },
            Authorize::AddPublisher { file } => {
                own_file(&file)?;
                Act::AddPublisher { id: id()?, file }
            }
            Authorize::ReplacePublisher { file } => {
                own_file(&file)?;
                Act::ReplacePublisher { id: id()?, file }
            }
            Authorize::RenewPublisher { signed } => Act::RenewPublisher { id: id()?, signed },
        },
        "plugin.remove" => match read(values)? {
            Remove::Block { reason } => {
                if reason.trim().is_empty() || reason.chars().count() > MAX_REASON || !is_plain_line(&reason) {
                    return Err(Refused::Reason);
                }
                Act::Block { digest: digest()?, reason }
            }
            Remove::Files {} => Act::Remove { digest: digest()? },
            Remove::RevokePublisher {} => Act::RevokePublisher { id: id()? },
        },
        "policy.write" if object == "policy" => Act::SetPolicy { policy: read::<SetPolicy>(values)?.policy },
        _ => return Err(Refused::Form),
    })
}

fn parse_publisher(file: &str) -> Result<Publisher, Refused> {
    Ok(Publisher::parse(file.as_bytes())?)
}

// ------------------------------------------------------------------ state

/// Everything the text is made from. Nothing in it changes by itself; so it
/// holds no numbers of jobs.
pub fn state(tx: &Connection, act: &Act) -> Result<Value, Refused> {
    match act {
        Act::Authorize { digest, grants } => authorize_state(tx, digest, grants),
        Act::Block { digest, reason } => {
            let row = find(tx, digest)?;
            if row.is_blocked() {
                return Err(Refused::State(State::Blocked));
            }
            // Unknown when the policy cannot be read: no reason not to block.
            let required = tables::readable_policy(tx)?.map(|p| p.names(&row.id));
            Ok(json!({"do": "block", "digest": digest, "id": row.id, "version": row.version, "publisher": row.publisher, "from": row.state, "reason": reason, "required": required}))
        }
        Act::Remove { digest } => {
            let row = find(tx, digest)?;
            if matches!(row.state, State::Waiting | State::Removed) {
                return Err(Refused::State(row.state));
            }
            // Unless another version answers to the name.
            let last = tables::in_use(tx, &row.id)?.is_none_or(|r| r.digest == *digest);
            if last && tables::policy(tx)?.names(&row.id) {
                return Err(Refused::Required);
            }
            match run::jobs_now(tx, digest)? {
                0 => {}
                n => return Err(Refused::InUse(n)),
            }
            // Only a package that today's rules and keys let in comes back.
            let returns = match readable(tx, digest)? {
                Some(m) => tables::publishers(tx).is_ok_and(|set| tables::key_state(&set, &m) == KeyState::Active),
                None => false,
            };
            // Of a language: what its builds run in afterwards, if that changes.
            let builds = match (row.kind == tables::kind_word(PluginKind::Language), &row.why) {
                (false, _) => Value::Null,
                (true, Some(w)) if row.state == State::Disabled && w == why::REPLACED => Value::Null,
                _ => match build::decides(tx, PluginKind::Language, &row.id, Some(digest))? {
                    // Another version is in use: nothing changes.
                    build::Decides::Plugin(_) => Value::Null,
                    build::Decides::OwnImage if crate::backend::by_id(&row.id).is_none() => json!({"nobody": true}),
                    build::Decides::OwnImage => json!({"own_image": true}),
                    build::Decides::Stopped(r) => json!({"stopped_by": r.version}),
                },
            };
            // Of the compiler pass that builds use: where they have it from afterwards.
            let pass = match (row.kind == tables::kind_word(PluginKind::CompilerPass) && row.id == build::OWN_PASS, &row.why) {
                (false, _) => Value::Null,
                (true, Some(w)) if row.state == State::Disabled && w == why::REPLACED => Value::Null,
                _ => match build::decides(tx, PluginKind::CompilerPass, &row.id, Some(digest))? {
                    build::Decides::Plugin(_) => Value::Null,
                    build::Decides::OwnImage => json!({"own_image": true}),
                    build::Decides::Stopped(r) => json!({"stopped_by": r.version}),
                },
            };
            Ok(json!({"do": "remove", "builds": builds, "pass": pass, "returns": returns, "digest": digest, "id": row.id, "version": row.version, "publisher": row.publisher, "from": row.state}))
        }
        Act::SetPolicy { policy } => {
            check_policy(tx, policy)?;
            Ok(json!({"do": "policy", "before": tables::readable_policy(tx)?, "after": policy}))
        }
        Act::AddPublisher { id, .. } | Act::ReplacePublisher { id, .. } | Act::RenewPublisher { id, .. } | Act::RevokePublisher { id } => publisher_state(tx, act, id),
    }
}

fn find(tx: &Connection, digest: &str) -> Result<Row, Refused> {
    tables::find(tx, digest)?.ok_or(Refused::NotFound)
}

/// The manifest of a record; `None` when the rules of today refuse it.
pub fn readable(conn: &Connection, digest: &str) -> Result<Option<Manifest>, rusqlite::Error> {
    Ok(Manifest::parse(&tables::papers(conn, digest)?.0).ok())
}

fn authorize_state(tx: &Connection, digest: &str, grants: &Grants) -> Result<Value, Refused> {
    let row = find(tx, digest)?;
    match row.state {
        State::Removed => return Err(Refused::State(State::Removed)),
        State::Enabled if row.grants == *grants => return Err(Refused::State(State::Enabled)),
        _ if row.files != tables::GOOD => return Err(Refused::Modified),
        _ => {}
    }
    let publishers = tables::publishers(tx)?;
    let (manifest, signatures) = tables::papers(tx, digest)?;
    // Which key it is comes first: `check_stored` lets retired keys pass,
    // which only a package that was authorized before may have.
    let parsed = Manifest::parse(&manifest)?;
    let key = tables::key_state(&publishers, &parsed);
    let new = row.state == State::Waiting || row.consents == 0;
    if key > KeyState::Retired || (new && key != KeyState::Active) {
        return Err(Refused::Key);
    }
    let m = check_stored(&manifest, &signatures, &publishers, digest)?;
    if !m.sends_to.is_empty() {
        return Err(Refused::Sends);
    }
    for (action, roles) in grants {
        let known = m.api.actions.iter().any(|a| a.name == *action);
        if !known || roles.is_empty() {
            return Err(Refused::Grant(action.clone()));
        }
        if let Some(role) = roles.iter().find(|r| Bundle::from_role(r).is_none()) {
            return Err(Refused::Grant(role.clone()));
        }
    }
    // The policy asks for an id: a new version of another kind would not do
    // what is required of it.
    let policy = tables::policy(tx)?;
    if (policy.languages.contains(&m.id) && m.kind != PluginKind::Language) || (policy.scanners.contains(&m.id) && m.kind != PluginKind::Scanner) {
        return Err(Refused::Required);
    }
    let in_use = tables::in_use(tx, &m.id)?.filter(|r| r.digest != digest);
    let difference = match &in_use {
        None => None,
        Some(r) => readable(tx, &r.digest)?.map(|old| difference(&old, &m)),
    };
    let publisher = publishers.list().iter().find(|p| p.id == m.publisher).map(|p| p.name.clone());
    Ok(json!({
        "do": "plugin", "digest": digest, "id": m.id, "version": m.version, "kind": m.kind, "name": m.name, "summary": m.summary,
        "publisher": m.publisher, "publisher_name": publisher, "signers": m.signers, "key_retired": key == KeyState::Retired,
        "from": row.state, "consented_before": row.consents > 0, "blocked_before": row.blocked_at.is_some(), "reason": row.reason,
        "permissions": m.permissions, "sends_to": m.sends_to, "fetch": m.language.as_ref().map(|l| &l.fetch),
        "reports": m.permission("findings.write") || m.api.routes.iter().any(|r| r.answer != Answer::File),
        "actions": m.api.actions, "grants_before": row.grants, "grants": grants,
        "resources": m.resources, "language": m.language, "provides": m.provides, "scanner": m.scanner, "settings": m.settings,
        "entry": m.entry, "commands": m.commands, "routes": m.api.routes, "renderers": m.renderers, "license": m.license,
        "files": {"count": m.files.len(), "bytes": m.files.iter().map(|f| f.bytes).sum::<u64>(), "image": m.files.iter().filter(|f| matches!(f.role, Role::Rootfs | Role::Drive)).map(|f| f.bytes).sum::<u64>()},
        "findings": found(tx, digest)?, "findings_in_use": match &in_use { Some(r) => found(tx, &r.digest)?, None => Value::Null },
        "in_use": in_use.map(|r| json!({"digest": r.digest, "version": r.version, "grants": r.grants})), "difference": difference,
    }))
}

/// How many findings of one kind the text names.
const NAMED: usize = 3;
const NAMED_ERRORS: usize = 10;

/// What the text says of the findings, and the digest of all of them; `null`
/// when nobody has looked.
fn found(tx: &Connection, digest: &str) -> Result<Value, Refused> {
    let Some((report, sha384)) = tables::findings(tx, digest)? else { return Ok(Value::Null) };
    let mut named: BTreeMap<&str, usize> = BTreeMap::new();
    let mut reasons = BTreeSet::new();
    let first: Vec<&Item> = report
        .findings
        .iter()
        .filter(|i| {
            let n = named.entry(&i.code).or_default();
            *n += 1;
            // What is not examined at all is named as far as it is kept.
            let most = if is_error(&i.code) { NAMED_ERRORS } else if i.code == "c_library" { usize::MAX } else { NAMED };
            // Every reason why something was not judged, once at least.
            let reason = NOT_JUDGED.contains(&i.code.as_str()) && reasons.insert((&i.code, &i.value));
            !COUNTED.contains(&i.code.as_str()) && (*n <= most || reason)
        })
        .collect();
    Ok(json!({"sha384": sha384, "result": report.result(), "totals": report.totals, "hosts": report.hosts, "own": report.own, "first": first}))
}

fn check_policy(tx: &Connection, policy: &Policy) -> Result<(), Refused> {
    for (ids, kind) in [(&policy.languages, PluginKind::Language), (&policy.scanners, PluginKind::Scanner)] {
        let mut seen = BTreeSet::new();
        for id in ids {
            let fits = tables::in_use(tx, id)?.is_some_and(|r| r.kind == tables::kind_word(kind));
            if !fits || !seen.insert(id) {
                return Err(Refused::Policy(id.clone()));
            }
        }
    }
    Ok(())
}

/// The publishers as they would be after `act`.
fn publishers_after(set: &Publishers, act: &Act) -> Result<Publishers, Refused> {
    let mut set = set.clone();
    match act {
        Act::AddPublisher { file, .. } => set.add(parse_publisher(file)?)?,
        Act::ReplacePublisher { file, .. } => set.replace(parse_publisher(file)?)?,
        Act::RenewPublisher { id, signed } => drop(set.renew(id, signed.as_bytes())?),
        Act::RevokePublisher { id } => set.remove(id)?,
        _ => return Err(Refused::Form),
    }
    Ok(set)
}

/// The plugins of `publisher` that the new set blocks, and whether their record
/// cannot be read. Every change of the set can revoke a key, not only a
/// revocation. A manifest that the rules of today refuse says nothing about its
/// keys any more: it is blocked, and never stops the act.
fn blocked_by(tx: &Connection, set: &Publishers, publisher: &str) -> Result<Vec<(Row, bool)>, Refused> {
    let mut blocked = Vec::new();
    for row in tables::list(tx)?.into_iter().filter(|r| r.publisher == publisher && !r.is_blocked()) {
        let manifest = readable(tx, &row.digest)?;
        if manifest.as_ref().is_none_or(|m| tables::key_state(set, m) > KeyState::Retired) {
            blocked.push((row, manifest.is_none()));
        }
    }
    Ok(blocked)
}

fn publisher_state(tx: &Connection, act: &Act, id: &str) -> Result<Value, Refused> {
    let before = tables::publishers(tx)?;
    fn shown(set: &Publishers, id: &str) -> Option<Value> {
        let p = set.list().iter().find(|p| p.id == id)?;
        let keys: Vec<Value> = p.keys.iter().map(|k| json!({"alg": k.alg, "keyid": k.keyid, "status": k.status})).collect();
        Some(json!({"name": p.name, "counter": p.counter, "keys": keys}))
    }
    let old = shown(&before, id);
    if old.is_none() && !matches!(act, Act::AddPublisher { .. }) {
        return Err(Refused::NotFound);
    }
    let after = publishers_after(&before, act)?;
    let blocks: Vec<Value> = blocked_by(tx, &after, id)?.into_iter().map(|(r, unreadable)| json!({"digest": r.digest, "id": r.id, "version": r.version, "unreadable": unreadable})).collect();
    let what = match act {
        Act::AddPublisher { .. } => "add_publisher",
        Act::ReplacePublisher { .. } => "replace_publisher",
        Act::RenewPublisher { .. } => "renew_publisher",
        _ => "revoke_publisher",
    };
    Ok(json!({"do": what, "publisher": id, "before": old, "after": shown(&after, id), "blocks": blocks}))
}

// ------------------------------------------------------------------- text

fn word<'a>(state: &'a Value, field: &str) -> &'a str {
    state[field].as_str().unwrap_or("")
}

fn items<'a>(state: &'a Value, field: &str) -> &'a [Value] {
    state[field].as_array().map_or(&[], Vec::as_slice)
}

fn strings(state: &Value, field: &str) -> Vec<String> {
    items(state, field).iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// What will happen, to what, and the way back: one paragraph each.
pub fn text(state: &Value) -> Vec<Text> {
    let (id, version, digest, publisher) = (word(state, "id"), word(state, "version"), word(state, "digest"), word(state, "publisher"));
    let mut out = Vec::new();
    match word(state, "do") {
        "plugin" => authorize_text(state, &mut out),
        "block" => {
            out.push(text!("Block the plugin {id} {version}, signed by {publisher}. Digest: {digest}", id, version, publisher, digest));
            out.push(text!("Your reason: {reason}", reason = quoted(word(state, "reason"))));
            out.push(text!("Builds that use it now are cancelled. No new one uses it. Programs built with it are not given out any more unless a person insists for one job."));
            if state["required"] == true {
                out.push(text!("The policy requires this plugin: builds that need it will fail."));
            } else if state["required"].is_null() {
                out.push(text!("The stored policy cannot be read, so it is not known whether it requires this plugin."));
            }
            out.push(text!("The way back: authorize it again."));
        }
        "remove" => {
            out.push(text!("Remove the plugin {id} {version}, signed by {publisher}. Digest: {digest}", id, version, publisher, digest));
            out.push(text!("Its files are deleted. Its manifest and signatures are kept, so that old statements can be explained. Stored results of it are not used again."));
            if state["builds"]["own_image"] == true {
                out.push(text!("Afterwards builds of {language} run in the server's own image.", language = id));
            } else if state["builds"]["nobody"] == true {
                out.push(text!("Afterwards nothing here builds {language}: a project that only this plugin knows is refused.", language = id));
            } else if let Some(version) = state["builds"]["stopped_by"].as_str() {
                out.push(text!("Afterwards builds of {language} fail, because of the version {version}, which is switched off or blocked. Authorize a version, or remove that one too.", language = id, version));
            }
            if state["pass"]["own_image"] == true {
                out.push(text!("Afterwards builds with SWARog use the one of the build images. Where they hold none, such builds fail."));
            } else if let Some(version) = state["pass"]["stopped_by"].as_str() {
                out.push(text!("Afterwards SWARog cannot be used, because of the version {version} of this plugin, which is switched off or blocked. Authorize a version, or remove that one too.", version));
            }
            out.push(if state["returns"] == true {
                text!("The way back: import its package again and authorize it.")
            } else {
                text!("There is no way back: a key that signed it is no longer active, or its manifest breaks a rule of today, so its package would be refused.")
            });
        }
        "policy" => policy_text(state, &mut out),
        _ => publisher_text(state, &mut out),
    }
    out
}

fn authorize_text(state: &Value, out: &mut Vec<Text>) {
    let (id, version, digest, publisher) = (word(state, "id"), word(state, "version"), word(state, "digest"), word(state, "publisher"));
    out.push(text!("Authorize the plugin {id} {version}, signed by {publisher}. Digest: {digest}", id, version, publisher, digest));
    out.push(match word(state, "kind") {
        "language" => text!("It is a language: programs are built in its image, which holds the compilers."),
        "compiler-pass" => text!("It is a compiler pass: it changes programs while they are compiled."),
        "scanner" => text!("It is a scanner: it reads finished programs and reports what it finds."),
        _ => text!("It is a notifier: it tells somebody that a build ended."),
    });
    let keys = items(state, "signers").iter().map(|s| word(s, "keyid")).collect::<Vec<_>>().join(", ");
    out.push(text!("The publisher calls themselves {name}. Signed with the keys: {keys}", name = quoted(word(state, "publisher_name")), keys));
    if state["blocked_before"] == true {
        out.push(text!("ATTENTION: this package was blocked. The reason then: {reason}. Your consent takes the block back, also for the programs built with it.", reason = quoted(word(state, "reason"))));
    }
    let d = &state["difference"];
    if d.is_null() && state["in_use"].is_object() {
        out.push(text!("It replaces the version in use, {version}, which is switched off.", version = word(&state["in_use"], "version")));
        out.push(text!("ATTENTION: what is new against that version cannot be shown: the record of it breaks a rule of today."));
    } else if d.is_object() {
        if d["older"] == true {
            out.push(text!("ATTENTION: it is OLDER than the version in use, {version}.", version = word(d, "version")));
        }
        out.push(text!("It replaces the version in use, {version}, which is switched off.", version = word(d, "version")));
        let list = |field: &str| strings(d, field).join(", ");
        for (field, line) in [
            ("permissions_new", text!("NEW, it may also: {what}", what = list("permissions_new"))),
            ("permissions_gone", text!("It no longer asks for: {what}", what = list("permissions_gone"))),
            ("actions_new", text!("NEW, its interface can also: {what}", what = list("actions_new"))),
            ("actions_wider", text!("NEW, until now only for one's own things, now FOR THINGS OF ALL PEOPLE: {what}", what = list("actions_wider"))),
            ("routes_run_new", text!("NEW, a request to these addresses of its interface RUNS THE PLUGIN: {what}", what = list("routes_run_new"))),
            ("routes_new", text!("New or changed addresses of its interface: {what}", what = list("routes_new"))),
            ("actions_gone", text!("Its interface no longer has: {what}", what = list("actions_gone"))),
            ("other", text!("These parts of its manifest differ: {what}", what = list("other"))),
        ] {
            if !items(d, field).is_empty() {
                out.push(line);
            }
        }
        out.push(text!("Files: {new} new, {changed} changed, {gone} gone.", new = items(d, "files_new").len(), changed = items(d, "files_changed").len(), gone = items(d, "files_gone").len()));
    } else if state["from"] != "enabled" {
        out.push(text!("No other version of it is in use."));
    }
    // The list has a line for each file: one step away.
    let mib = |field: &str| state["files"][field].as_u64().unwrap_or(0).div_ceil(1 << 20);
    out.push(text!("It has {count} files, together {all} MiB; {image} MiB of them are its image, with every program in it. The list: koval admin plugin show {digest}", count = state["files"]["count"].as_u64().unwrap_or(0), all = mib("bytes"), image = mib("image"), digest));
    findings_text(state, out);
    out.push(text!("The plugin says of itself: {name}. {summary}", name = quoted(word(state, "name")), summary = quoted(word(state, "summary"))));
    for p in items(state, "permissions") {
        out.push(match word(p, "name").strip_prefix("change.build:") {
            Some(language) => text!("It READS AND CHANGES YOUR SOURCE while it is compiled, in builds of {language}. The plugin says why: {why}", language, why = quoted(word(p, "why"))),
            None => text!("It may: {permission}. The plugin says why: {why}", permission = word(p, "name"), why = quoted(word(p, "why"))),
        });
    }
    let ways = (word(&state["language"], "flags"), word(&state["language"], "fetch"));
    out.push(if word(state, "kind") == "language" && crate::backend::by_id(id).is_some() {
        text!("From then on every build of {language} runs in the image of this plugin.", language = id)
    } else if word(state, "kind") == "language" && crate::backend::by_ways(ways.0, ways.1).is_some() {
        text!("From then on it builds the projects that have its files and that no other language takes first: the policy says who is asked first, then come Rust and C.")
    } else if word(state, "kind") == "scanner" && id == build::OWN_SCANNER {
        text!("From then on it reads the finished programs of every build that is scanned, in a machine of its own and in place of KOVAL's own scan. A build that it does not check fails.")
    } else if word(state, "kind") == "scanner" {
        text!("It reads the finished programs of builds, in a machine of its own, when the policy names it as the required scanner. A build that it does not check then fails.")
    } else if word(state, "kind") == "compiler-pass" && id == build::OWN_PASS {
        text!("From then on builds with SWARog load it from this plugin and not from the build images. Which builds it changes stands below.")
    } else {
        text!("This version of KOVAL uses no such plugin in builds yet.")
    });
    manifest_text(state, out);
    out.push(text!("It sends nothing to other servers."));
    if let Some(fetch) = state["fetch"].as_str().filter(|f| *f != "none") {
        // The one server that `crate::fetch` allows.
        let server = if fetch == "cargo" { "crates.io" } else { "?" };
        out.push(text!("For its builds KOVAL itself fetches dependencies, with {fetch}, from: {server}", fetch, server));
    }
    if state["reports"] == true {
        out.push(text!("Its reports may contain anything it has read, also parts of a program."));
    }
    let grants = state["grants"].as_object();
    for a in items(state, "actions") {
        let roles = grants.and_then(|g| g.get(word(a, "name"))).and_then(Value::as_array);
        let Some(roles) = roles else { continue };
        let roles = roles.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
        let (name, says) = (word(a, "name"), quoted(word(a, "text")));
        out.push(match word(a, "scope") {
            "all" => text!("The roles {roles} may use {name} ON THINGS OF ALL PEOPLE. The plugin says: {says}", roles, name, says),
            _ => text!("The roles {roles} may use {name}. The plugin says: {says}", roles, name, says),
        });
    }
    if grants.is_none_or(|g| g.is_empty()) {
        out.push(text!("No built-in role may use its interface."));
    }
    let given = |action: &str| grants.is_some_and(|g| g.contains_key(action));
    let nobody: Vec<&str> = items(state, "actions").iter().map(|a| word(a, "name")).filter(|a| !given(a)).collect();
    if !nobody.is_empty() {
        out.push(text!("No built-in role may use these actions of it; only a role that root has made in the role file can have them: {actions}", actions = nobody.join(", ")));
    }
    // Rights of the version in use that this consent does not give again.
    let mut ending = Vec::new();
    for (action, roles) in state["in_use"]["grants"].as_object().into_iter().flatten() {
        let now = grants.and_then(|g| g.get(action)).and_then(Value::as_array);
        for role in roles.as_array().into_iter().flatten().filter(|r| !now.is_some_and(|n| n.contains(r))) {
            ending.push(format!("{action} ({})", role.as_str().unwrap_or("?")));
        }
    }
    if !ending.is_empty() {
        out.push(text!("These rights of the version in use end: {rights}", rights = ending.join(", ")));
    }
    if state["grants_before"] != state["grants"] && state["consented_before"] == true {
        let roles = |r: &Value| r.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
        let before: Vec<String> = state["grants_before"].as_object().into_iter().flatten().map(|(action, r)| format!("{action} ({})", roles(r))).collect();
        out.push(if before.is_empty() { text!("Until now no built-in role had a right to it.") } else { text!("Until now these rights were given: {before}", before = before.join(", ")) });
    }
    if state["key_retired"] == true {
        out.push(text!("Its publisher has retired the key that signed it."));
    }
    out.push(text!("No check can prove that a plugin is harmless: a bad one can spoil every program it takes part in."));
    out.push(text!("The way back: switch it off, then build its programs again."));
}

/// What the look into the files at the import found.
fn findings_text(state: &Value, out: &mut Vec<Text>) {
    let found = &state["findings"];
    out.push(match found["result"].as_str() {
        None => return out.push(text!("ATTENTION: KOVAL has NOT LOOKED INTO ITS FILES. Import its package again, or examine it with koval plugin check.")),
        Some("error") => text!("KOVAL looked into its files. Result: ERRORS."),
        Some("incomplete") => text!("KOVAL looked into its files. Result: NOT ALL COULD BE JUDGED."),
        Some("warning") => text!("KOVAL looked into its files. Result: warnings."),
        Some(_) => text!("KOVAL looked into its files and found nothing."),
    });
    let total = |found: &Value, kind: &str| found["totals"][kind].as_u64().unwrap_or(0);
    // What the server saw itself, before any word that comes from the files.
    let own: Vec<Item> = Vec::deserialize(&found["own"]).unwrap_or_default();
    for f in own.iter().filter_map(Item::finding) {
        out.push(text!("KOVAL SAW ITSELF: {what}", what = say::sentence(&f)));
    }
    let first: Vec<Item> = Vec::deserialize(&found["first"]).unwrap_or_default();
    let (errors, others): (Vec<&str>, Vec<&str>) = SINGLE.iter().partition(|k| is_error(k));
    for kind in errors.into_iter().chain(others) {
        let of: Vec<_> = first.iter().filter(|i| i.code == kind).filter_map(Item::finding).collect();
        for f in &of {
            let what = say::sentence(f);
            out.push(if is_error(kind) { text!("ERROR: {what}", what) } else { text!("WARNING: {what}", what) });
        }
        let more = total(found, kind).saturating_sub((of.len() + own.iter().filter(|i| i.code == *kind).count()) as u64);
        if more > 0 {
            out.push(text!("... and {count} more of the kind {kind}. koval plugin check --all lists them.", count = more, kind));
        }
    }
    for kind in COUNTED {
        let number = |found: &Value| if *kind == "address" { found["hosts"].as_u64().unwrap_or(0) } else { total(found, kind) };
        if total(found, kind) == 0 {
            continue;
        }
        let (what, count) = (say::counted(kind), number(found));
        out.push(match &state["findings_in_use"] {
            Value::Null => text!("Counted, not judged: {what}: {count}", what, count),
            before => text!("Counted, not judged: {what}: {count} (version in use: {before})", what, count, before = number(before)),
        });
    }
}

/// The parts of the manifest that decide what it can do or needs, and that no
/// permission names.
fn manifest_text(state: &Value, out: &mut Vec<Text>) {
    let join = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    let hooks = |v: &Value| v.as_array().into_iter().flatten().map(|h| format!("{} {}", word(h, "interface"), word(h, "llvm"))).collect::<Vec<_>>().join(", ");
    if let (Some(memory), Some(seconds)) = (state["resources"]["min_memory_mib"].as_u64(), state["resources"]["default_timeout_secs"].as_u64()) {
        out.push(text!("It wants at least {memory} MiB of memory and proposes a time limit of {seconds} seconds.", memory, seconds));
    }
    let language = &state["language"];
    if language.is_object() {
        out.push(text!("It names these targets: {targets}", targets = join(&language["targets"])));
        let (refused, taken): (Vec<&Value>, Vec<&Value>) = items(language, "detect").iter().partition(|d| d["refuse"].is_string());
        out.push(text!("It takes the projects that have one of these files, the first one decides: {files}", files = taken.iter().map(|d| word(d, "file")).collect::<Vec<_>>().join(", ")));
        for d in refused {
            out.push(text!("It refuses projects with {file} and says why: {why}", file = word(d, "file"), why = quoted(word(d, "refuse"))));
        }
        let or = |name: &str| language[name].as_str().unwrap_or("-").to_string();
        out.push(text!("KOVAL gives it flags as {flags}, cache sizes as {cache}, profile-guided builds for {pgo}; compiler passes, when the project says nothing: {passes}", flags = or("flags"), cache = or("cache_values"), pgo = or("pgo"), passes = or("pass_default")));
        let options = language["options"].as_object().into_iter().flatten();
        let options: Vec<String> = options.map(|(name, o)| format!("{name} ({}, {})", word(o, "type"), o["max_items"])).collect();
        if !options.is_empty() {
            out.push(text!("Options that a project can give it, with the most entries: {options}", options = options.join(", ")));
        }
        if !items(language, "hooks").is_empty() {
            out.push(text!("Its compilers can load passes of the kinds: {hooks}", hooks = hooks(&language["hooks"])));
        }
    }
    if state["provides"].is_array() {
        out.push(text!("It is made for compilers with: {hooks}", hooks = hooks(&state["provides"])));
    }
    if state["scanner"].is_object() {
        out.push(text!("It reads files of the types: {types}", types = join(&state["scanner"]["file_types"])));
    }
    if let Some(entry) = state["entry"].as_str() {
        out.push(text!("The program in its image that is started: {entry}, with: {commands}", entry, commands = join(&state["commands"])));
    }
    for r in items(state, "routes") {
        let (address, needs) = (format!("{} {}", word(r, "method"), word(r, "path")), join(&r["needs"]));
        out.push(match r["job_access"]["action"].as_str() {
            Some(access) => text!("Its interface has the address {address}, for whoever has the rights: {needs}. IT USES THINGS OF A BUILD: {access}", address, needs, access),
            None => text!("Its interface has the address {address}, for whoever has the rights: {needs}", address, needs),
        });
        out.push(match word(r, "answer") {
            "file" => text!("{address} gives a file of the package: {file}", address, file = word(r, "file")),
            "result" if word(state, "kind") != "scanner" => text!("{address} gives what it returned for a build. This version of KOVAL records that only of a scanner: the address finds nothing", address),
            "result" if r["select"].is_null() => text!("{address} gives the recorded result of a build", address),
            "result" => text!("{address} gives this part of the recorded result of a build: {part}", address, part = quoted(word(r, "select"))),
            _ => text!("{address} RUNS THE PLUGIN with what is asked. This version of KOVAL does not do that yet.", address),
        });
        let limit = |name: &str| r["limits"][name].as_u64().map_or("-".to_string(), |n| n.to_string());
        if r["limits"].is_object() {
            out.push(text!("{address} has own limits: {seconds} seconds, a request of {request} KiB, an answer of {answer} KiB", address, seconds = limit("timeout_secs"), request = limit("request_kib"), answer = limit("answer_kib")));
        }
    }
    for (key, s) in state["settings"].as_object().into_iter().flatten() {
        let name = format!("{key}, {}", quoted(word(s, "name")));
        let must = s["required"] != false;
        out.push(match (word(s, "type"), must) {
            ("secret", true) => text!("It NEEDS A SECRET from you: {name}", name),
            ("secret", false) => text!("You can give it A SECRET: {name}", name),
            (_, true) => text!("It needs the name of a server from you: {name}", name),
            (_, false) => text!("You can give it the name of a server: {name}", name),
        });
    }
    for r in items(state, "renderers") {
        let p = &r["plugin"];
        let what = format!("{} {}, {} ({} >= {})", word(p, "id"), word(p, "version"), quoted(word(p, "where")), word(r, "id"), word(r, "min_version"));
        out.push(if r["required"] == true {
            text!("It NEEDS a program for showing it that KOVAL has not checked and does not fetch: {what}", what)
        } else {
            text!("It would like a program for showing it that KOVAL has not checked and does not fetch: {what}", what)
        });
    }
}

fn policy_text(state: &Value, out: &mut Vec<Text>) {
    out.push(text!("Change what builds must use."));
    for (side, after) in [(&state["before"], false), (&state["after"], true)] {
        if side.is_null() {
            out.push(text!("The policy until now cannot be read."));
            continue;
        }
        let list = |field: &str| match strings(side, field) {
            l if l.is_empty() => "-".to_string(),
            l => l.join(", "),
        };
        let (languages, scanners) = (list("languages"), list("scanners"));
        out.push(if after {
            text!("Afterwards: languages in this order: {languages}; required scanners: {scanners}", languages, scanners)
        } else {
            text!("Until now: languages in this order: {languages}; required scanners: {scanners}", languages, scanners)
        });
        out.push(match (after, side["every_file_scanned"] == true) {
            (false, false) => text!("Until now a build may have executable files that no scanner has read."),
            (false, true) => text!("Until now a build fails when no scanner has read an executable file."),
            (true, false) => text!("Afterwards a build may have executable files that no scanner has read."),
            (true, true) => text!("Afterwards a build fails when no scanner has read an executable file."),
        });
    }
    let after = &state["after"];
    if items(after, "scanners").len() > 1 {
        out.push(text!("ATTENTION: this version of KOVAL runs one scanner for each build. While the policy asks for more, EVERY BUILD FAILS."));
    } else if !items(after, "scanners").is_empty() {
        out.push(text!("A build fails when that scanner is switched off or does not check it, and when its project switches the scan off."));
    }
    out.push(text!("The way back: set it as it was."));
}

fn publisher_text(state: &Value, out: &mut Vec<Text>) {
    let id = word(state, "publisher");
    let (before, after) = (&state["before"], &state["after"]);
    let name = quoted(word(if after.is_null() { before } else { after }, "name"));
    match word(state, "do") {
        "add_publisher" => out.push(text!("Believe a new publisher of plugins: {id}, who calls themselves {name}.", id, name)),
        "replace_publisher" => out.push(text!("Give the publisher {id}, who calls themselves {name}, new keys THAT NO OLD KEY SIGNED.", id, name)),
        "renew_publisher" => out.push(text!("Take a new file of the publisher {id}, who calls themselves {name}. The old keys signed it.", id, name)),
        _ => {
            out.push(text!("Revoke the publisher {id}, who calls themselves {name}. The keys can never be used again.", id, name));
            out.push(text!("Their plugins are blocked: builds that use them now are cancelled."));
        }
    }
    if !after.is_null() {
        out.push(text!("Compare these key ids over a second way, not from the place the file came from."));
        for k in items(after, "keys") {
            out.push(text!("Key: {keyid}, state: {status}", keyid = word(k, "keyid"), status = word(k, "status")));
        }
    }
    let blocks = |unreadable: bool| -> Vec<String> {
        items(state, "blocks").iter().filter(|b| b["unreadable"] == unreadable).map(|b| format!("{} {}", word(b, "id"), word(b, "version"))).collect()
    };
    if !blocks(false).is_empty() {
        out.push(text!("These plugins are blocked by it: {blocks}", blocks = blocks(false).join(", ")));
    }
    if !blocks(true).is_empty() {
        out.push(text!("The records of these plugins break a rule of today, so their keys cannot be told; they are blocked too: {blocks}", blocks = blocks(true).join(", ")));
    }
    if after.is_null() {
        out.push(text!("There is no way back: the publisher needs new keys and a new file."));
    } else {
        out.push(text!("A signature says who made a plugin, never that it is good. Each plugin still needs a consent of its own."));
        out.push(text!("The way back: revoke the publisher."));
    }
}

/// How many builds and results stop now. Shown beside the text and no part of the state:
/// it changes by itself.
pub fn moment(tx: &Connection, state: &Value) -> Result<Vec<Text>, Refused> {
    let (mut jobs, mut results) = (0, 0);
    let own = (word(state, "do") == "block").then_some(state);
    for plugin in own.into_iter().chain(items(state, "blocks")) {
        jobs += run::jobs_now(tx, word(plugin, "digest"))?;
        results += run::results_of(tx, word(plugin, "digest"))?;
    }
    let mut out = Vec::new();
    if jobs > 0 {
        out.push(text!("Builds that stop now: {jobs}", jobs));
    }
    if results > 0 {
        out.push(text!("Finished programs that are then given out only to whoever insists: {results}", results));
    }
    Ok(out)
}

/// `doctor 0.1.0`, the id of a publisher, or `policy`: plain letters.
pub fn name(state: &Value) -> String {
    match word(state, "do") {
        "plugin" | "block" | "remove" => format!("{} {}", word(state, "id"), word(state, "version")),
        "policy" => "policy".to_string(),
        _ => word(state, "publisher").to_string(),
    }
}

/// How the log names the object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    pub plugin: Option<LogPlugin>,
    /// For `foreign.publisher`.
    pub publisher: Option<String>,
}

pub fn named(state: &Value) -> Named {
    let plugin = || Some(LogPlugin { id: Ident::new(word(state, "id"))?, version: Ident::new(word(state, "version"))?, digest: Digest::parse(word(state, "digest"))? });
    match word(state, "do") {
        "plugin" | "block" | "remove" => Named { plugin: plugin(), publisher: None },
        "policy" => Named::default(),
        _ => Named { plugin: None, publisher: Some(word(state, "publisher").to_string()) },
    }
}

// --------------------------------------------------------------------- do

/// What is left to do after the commit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct After {
    /// Running jobs to stop, for [`stop_jobs`], under the same lock. After a
    /// crash the start of the server ends every job that was running.
    pub at_once: Vec<String>,
    /// For [`later`], until it succeeds.
    pub later: Option<Value>,
}

/// Does the act, if the state is still `seen`.
pub fn apply(tx: &Connection, act: &Act, seen: &Value, by: By, now: i64) -> Result<After, Refused> {
    if state(tx, act)? != *seen {
        return Err(Refused::Changed);
    }
    let mut after = After::default();
    match act {
        Act::Authorize { digest, grants } => {
            let row = find(tx, digest)?;
            if let Some(old) = tables::in_use(tx, &row.id)?.filter(|r| r.digest != *digest) {
                tables::set_state(tx, &old.digest, State::Disabled, Some(why::REPLACED), None, by, now)?;
            }
            let grants = serde_json::to_string(grants).map_err(|e| Refused::Failed(e.to_string()))?;
            tx.execute(
                "UPDATE plugins SET state = 'enabled', why = NULL, reason = NULL, blocked_at = NULL, grants = ?2, consents = consents + 1,
                    authorized_at = ?3, changed_at = ?3, changed_by = ?4 WHERE digest = ?1",
                params![digest, grants, now, by.number()],
            )?;
        }
        Act::Block { digest, reason } => {
            tables::set_blocked(tx, digest, why::PERSON, Some(reason), by, now)?;
            after.at_once = run::end_jobs(tx, digest, BLOCKED)?;
        }
        Act::Remove { digest } => {
            // Why it was blocked is still asked for by its old results.
            let row = find(tx, digest)?;
            tables::set_state(tx, digest, State::Removed, Some(why::PERSON), row.reason.as_deref(), by, now)?;
            tables::set_files(tx, digest, tables::GONE)?;
            after.later = Some(json!({"remove": digest}));
        }
        Act::SetPolicy { policy } => tables::store_policy(tx, policy, by, now)?,
        Act::AddPublisher { id, .. } | Act::ReplacePublisher { id, .. } | Act::RenewPublisher { id, .. } | Act::RevokePublisher { id } => {
            let set = publishers_after(&tables::publishers(tx)?, act)?;
            let blocked = blocked_by(tx, &set, id)?;
            tables::store_publishers(tx, &set, id, by, now)?;
            for (row, _) in blocked {
                tables::set_blocked(tx, &row.digest, why::PUBLISHER, None, by, now)?;
                after.at_once.extend(run::end_jobs(tx, &row.digest, BLOCKED)?);
            }
            after.at_once.sort();
            after.at_once.dedup();
        }
    }
    Ok(after)
}

/// Tells the running jobs to stop. A job that signs its result already is let
/// finish, as with a cancel request; its result is then one of a blocked
/// plugin.
pub fn stop_jobs(conn: &Connection, jobs: &[String]) -> Result<(), Refused> {
    for job in jobs {
        match crate::live::get(job) {
            Some(live) => drop(live.request_cancel_because(BLOCKED)),
            // No worker runs it: only the record to close.
            None => drop(crate::db::finish_job(conn, job, "cancelled", &crate::clock::now_stored(), Some(BLOCKED))?),
        }
    }
    Ok(())
}

/// Deletes the files of what was removed. It looks at the records again, so
/// that a plugin imported anew in between keeps its files. `Busy` while an
/// import runs; that import deletes them too.
pub fn later(conn: &Mutex<Connection>, store: &Store, _work: &Value) -> Result<(), Refused> {
    store.clean(conn)
}

/// Switches a plugin off at once, inside the caller's transaction; not
/// dangerous, never refused for the policy or for jobs that run: they end with
/// what they began with.
pub fn disable_in(tx: &Connection, digest: &str, by: By, now: i64) -> Result<(), Refused> {
    let row = find(tx, digest)?;
    if row.state != State::Enabled {
        return Err(Refused::State(row.state));
    }
    Ok(tables::set_state(tx, digest, State::Disabled, Some(why::PERSON), None, by, now)?)
}

/// [`disable_in`] with its two lines in the event log; it goes on when they
/// cannot be written. `also`: a record of whoever did it, stored with it.
pub fn disable_now(conn: &Mutex<Connection>, log: &Logbook, digest: &str, by: By, foreign: Foreign, also: &dyn Fn(&Connection) -> Result<(), rusqlite::Error>) -> Result<(), Refused> {
    let row = find(&locked(conn), digest)?;
    if row.state != State::Enabled {
        return Err(Refused::State(row.state));
    }
    let entry = Entry { by: by.in_the_log(), foreign, ..Entry::default() };
    // Beginning and ending wait for the disk: outside the database's lock.
    let begun = log.begun_on(&entry, LogAct::PluginStop, tables::log_object(digest)).ok().flatten();
    let done = (|| {
        let conn = locked(conn);
        let tx = begin(&conn)?;
        disable_in(&tx, digest, by, crate::clock::unix_now())?;
        also(&tx)?;
        crate::logbook::committed(&tx, &begun)?;
        Ok(tx.commit()?)
    })();
    log.finish(&entry, begun, done.is_ok());
    done
}

/// [`disable_in`] in a transaction of its own.
#[cfg(test)]
pub fn disable(conn: &Connection, digest: &str, by: By, now: i64) -> Result<(), Refused> {
    let tx = super::begin(conn)?;
    disable_in(&tx, digest, by, now)?;
    Ok(tx.commit()?)
}
