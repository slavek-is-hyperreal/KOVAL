//! `server admin release LIST --from FOLDER`: the publisher and the plugins of
//! a release, let in without a person, for the installer. What is let in
//! stands in the list, by key ids and digests; the files in the folder are
//! only compared with it. So the list must come with the release and belong to
//! root, never out of the folder.
//!
//! It never goes against what somebody has decided here: what was switched
//! off, blocked, revoked or given other keys stays so, and that is said. A
//! second run changes nothing.

use super::serve::{Answer, Request};
use super::{import, listed, order, say, text_file, unexpected, End, Links, Package, Place};
use crate::acts::root::{Order, Origin, Shown};
use crate::plugins::difference::numbers;
use crate::plugins::store::is_digest;
use crate::plugins::tables::{why, Grants};
use koval_lang::{text, Text};
use koval_plugin_format::manifest::is_id;
use koval_plugin_format::publisher::Publisher;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read as _;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;

const MAX_LIST: u64 = 1 << 20;

/// The form is described in `docs/plugins.md`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    schema: u32,
    release: String,
    publishers: Vec<Named>,
    plugins: Vec<Plugin>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    id: String,
    /// A name in the folder.
    file: String,
    /// The ids of all its keys, no more and no fewer.
    keys: BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plugin {
    id: String,
    version: String,
    file: String,
    digest: String,
    grants: Grants,
}

/// Whether nobody but `me` can have written the list.
fn is_mine(mode: u32, uid: u32, me: u32) -> bool {
    uid == me && mode & 0o022 == 0
}

fn read(path: &Path) -> Result<List, End> {
    let shown = path.display();
    let failed = |e: std::io::Error| End::NotDone(text!("{path}: {why}", path = shown, why = koval_lang::io(&e)));
    let file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(failed)?;
    let meta = file.metadata().map_err(failed)?;
    // SAFETY: cannot fail.
    if !meta.is_file() || !is_mine(meta.mode(), meta.uid(), unsafe { libc::geteuid() }) {
        return Err(End::NotDone(text!("{path} is not taken: the list of a release must be a file of root that nobody else can write, and no link", path = shown)));
    }
    let mut data = Vec::new();
    file.take(MAX_LIST + 1).read_to_end(&mut data).map_err(failed)?;
    let list: List = serde_json::from_slice(&data).map_err(|e| End::NotDone(text!("{path} is no list of a release: {why}", path = shown, why = e)))?;
    check(&list).map_err(|why| End::NotDone(text!("{path} is no list of a release: {why}", path = shown, why)))?;
    Ok(list)
}

fn check(l: &List) -> Result<(), &'static str> {
    let word = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
    // Never a path: what is meant lies in the folder.
    let name = |s: &str| !s.is_empty() && !s.starts_with('.') && !s.contains('/');
    match l {
        _ if l.schema != 1 => Err("schema"),
        _ if !word(&l.release) => Err("release"),
        _ if l.publishers.iter().any(|p| !is_id(&p.id) || p.keys.is_empty()) => Err("publishers"),
        _ if l.plugins.iter().any(|p| !is_id(&p.id) || !word(&p.version) || !is_digest(&p.digest)) => Err("plugins"),
        _ if l.publishers.iter().map(|p| &p.file).chain(l.plugins.iter().map(|p| &p.file)).any(|f| !name(f)) => Err("file"),
        _ => Ok(()),
    }
}

/// What becomes of a plugin of the list.
#[derive(Debug, PartialEq)]
enum Way {
    /// It is in use as the list wants it.
    Is,
    Import,
    Authorize,
    /// Somebody has decided otherwise here.
    Leave(Text),
}

/// `rows`: the plugins of the server.
fn way(rows: &[Value], p: &Plugin) -> Way {
    let mine: Vec<&Value> = rows.iter().filter(|r| r["id"] == p.id.as_str()).collect();
    let is = |r: &Value, state: &str| r["state"] == state;
    let this = mine.iter().find(|r| r["digest"] == p.digest.as_str());
    if let Some(r) = this.filter(|r| is(r, "enabled")) {
        return if r["grants"] == json!(p.grants) { Way::Is } else { Way::Leave(text!("other rights for roles were given to it here")) };
    }
    if this.is_some_and(|r| !is(r, "waiting") || r["consents"] != 0 || !r["blocked_at"].is_null()) {
        return Way::Leave(text!("it was switched off, blocked or removed here"));
    }
    match mine.iter().find(|r| is(r, "enabled")) {
        Some(used) if numbers(used["version"].as_str().unwrap_or("")) > numbers(&p.version) => return Way::Leave(text!("a newer version is in use")),
        Some(_) => {}
        // No version is in use, and somebody wanted that. Waiting ones and
        // those that were replaced say nothing.
        None if mine.iter().any(|r| !r["blocked_at"].is_null() || (!is(r, "waiting") && r["why"] != why::REPLACED)) => return Way::Leave(text!("another version was switched off, blocked or removed here")),
        None => {}
    }
    if this.is_some() { Way::Authorize } else { Way::Import }
}

/// Looks, compares and does: between the two nobody is asked.
fn act(place: &mut Place, o: &Order, origin: &Origin, right: &dyn Fn(&Shown) -> bool) -> Result<(), End> {
    let Answer::Shown { shown } = place.ask(&Request::Show { order: o.clone() })? else { return Err(unexpected()) };
    if !right(&shown) {
        return Err(End::NotDone(text!("the server names something else than the list: nothing was done")));
    }
    match place.ask(&Request::Do { order: o.clone(), digest: shown.digest, origin: origin.clone() })? {
        Answer::Done {} => Ok(()),
        Answer::Changed { .. } => Err(End::NotDone(text!("nothing was done: something changed meanwhile. Run it again"))),
        _ => Err(unexpected()),
    }
}

fn left(what: &str, why: Text) {
    say(&text!("LEFT AS IT IS: {what}: {why}", what, why));
}

pub fn run(path: &Path, from: &Path, origin: Origin) -> Result<(), End> {
    // All of root's files, while the command is still root.
    let list = read(path)?;
    let mut publishers = Vec::new();
    for p in &list.publishers {
        let file = text_file(&from.join(&p.file), Links::Refuse)?;
        let parsed = Publisher::parse(file.as_bytes()).map_err(|e| End::NotDone(e.text))?;
        let keys: BTreeSet<String> = parsed.keys.iter().map(|k| k.keyid.clone()).collect();
        if parsed.id != p.id || keys != p.keys {
            return Err(End::NotDone(text!("the file {file} is not the one of the list, its keys are others: nothing was done", file = &p.file)));
        }
        publishers.push((p, file));
    }
    let packages = list.plugins.iter().map(|p| Package::at(&from.join(&p.file), Links::Refuse)).collect::<Result<Vec<_>, _>>()?;
    let origin = Origin { release: Some(list.release.clone()), ..origin };
    let mut place = Place::find()?;

    let mut open: Vec<String> = Vec::new();
    for (p, file) in publishers {
        let now = listed(&mut place)?;
        if now.revoked.contains(&p.id) {
            left(&p.id, text!("this publisher was revoked here"));
            continue;
        }
        if let Some(known) = now.publishers.iter().find(|k| k["id"] == p.id.as_str()) {
            let keys: BTreeSet<&str> = known["keys"].as_array().into_iter().flatten().filter_map(|k| k["keyid"].as_str()).collect();
            if keys.iter().copied().eq(p.keys.iter().map(String::as_str)) {
                say(&text!("Publisher {id}: known already.", id = &p.id));
            } else {
                left(&p.id, text!("the server knows other keys of this publisher. See server admin publisher renew"));
                open.push(p.id.clone());
            }
            continue;
        }
        act(&mut place, &order("plugin.authorize", &p.id, json!({"do": "add_publisher", "file": file})), &origin, &|s| s.name == p.id)?;
        say(&text!("Publisher {id}: added, by the list of the release {release}.", id = &p.id, release = &list.release));
    }
    for (p, package) in list.plugins.iter().zip(packages) {
        let name = format!("{} {}", p.id, p.version);
        let mut next = way(&listed(&mut place)?.plugins, p);
        if next == Way::Import {
            let came = import(&mut place, package)?;
            if came.digest != p.digest {
                // If this fails it waits, and gets no right by that.
                let _ = place.ask(&Request::ThrowAway { digest: came.digest });
                return Err(End::NotDone(text!("the file {file} is not the one of the list, its digest is another: it was not authorized", file = &p.file)));
            }
            if came.result == "error" {
                left(&name, text!("KOVAL found errors in its files; it waits for a person"));
                open.push(name);
                continue;
            }
            next = way(&listed(&mut place)?.plugins, p);
        }
        match next {
            Way::Is => say(&text!("Plugin {name}: in use already.", name)),
            Way::Leave(why) => left(&name, why),
            Way::Authorize => {
                let o = order("plugin.authorize", &p.digest, json!({"do": "plugin", "grants": p.grants}));
                act(&mut place, &o, &origin, &|s| s.plugin.as_deref() == Some(&p.digest) && s.name == name)?;
                say(&text!("Plugin {name}: authorized, by the list of the release {release}.", name, release = &list.release));
            }
            Way::Import => return Err(unexpected()),
        }
    }
    if open.is_empty() { Ok(()) } else { Err(End::NotDone(text!("these wait for a person: {names}", names = open.join(", ")))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(version: &str, digest: u8) -> Plugin {
        Plugin { id: "c".into(), version: version.into(), file: "f".into(), digest: format!("sha384:{}", format!("{digest:02x}").repeat(48)), grants: Grants::new() }
    }

    fn row(version: &str, digest: u8, state: &str, more: Value) -> Value {
        let mut r = json!({"id": "c", "version": version, "digest": plugin(version, digest).digest, "state": state, "why": null, "consents": 1, "blocked_at": null, "grants": {}});
        r.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        r
    }

    #[test]
    fn a_list_never_goes_against_a_decision() {
        let p = plugin("0.2.0", 2);
        let none = || json!({});
        let new = |more: Value| row("0.2.0", 2, "waiting", json!({"consents": 0, "blocked_at": more["blocked_at"]}));
        for (rows, want) in [
            (vec![], Way::Import),
            (vec![new(none())], Way::Authorize),
            (vec![row("0.2.0", 2, "enabled", none())], Way::Is),
            // An upgrade, and what an upgrade leaves behind.
            (vec![row("0.1.0", 1, "enabled", none())], Way::Import),
            (vec![row("0.1.0", 1, "enabled", none()), row("0.0.9", 9, "disabled", json!({"why": "replaced"})), new(none())], Way::Authorize),
            (vec![row("0.1.0", 1, "disabled", json!({"why": "replaced"}))], Way::Import),
            (vec![row("0.1.0", 1, "waiting", json!({"consents": 0}))], Way::Import),
        ] {
            assert_eq!(way(&rows, &p), want, "{rows:?}");
        }
        for rows in [
            vec![row("0.2.0", 2, "disabled", json!({"why": "person"}))],
            vec![row("0.2.0", 2, "disabled", json!({"why": "replaced"})), row("0.1.0", 1, "enabled", none())],
            vec![row("0.2.0", 2, "blocked", json!({"blocked_at": 5}))],
            vec![row("0.2.0", 2, "removed", none())],
            vec![new(json!({"blocked_at": 5}))],
            // Imported again after it was removed: somebody consented once.
            vec![row("0.2.0", 2, "waiting", none())],
            vec![row("0.2.0", 2, "enabled", json!({"grants": {"c.read": ["koval-read"]}}))],
            vec![row("0.1.0", 1, "disabled", json!({"why": "person"}))],
            vec![row("0.1.0", 1, "blocked", json!({"blocked_at": 5})), new(none())],
            vec![row("0.1.0", 1, "disabled", json!({"why": "modified"}))],
            vec![row("0.10.0", 3, "enabled", none())],
        ] {
            assert!(matches!(way(&rows, &p), Way::Leave(_)), "{rows:?}");
        }
    }

    #[test]
    fn a_list_is_read_strictly_and_is_roots() {
        let good = json!({"schema": 1, "release": "0.1.0", "publishers": [{"id": "koval-project", "file": "publisher.json", "keys": ["a", "b"]}],
            "plugins": [{"id": "c", "version": "0.1.0", "file": "c-0.1.0.kovalplugin", "digest": plugin("0.1.0", 1).digest, "grants": {}}]});
        let of = |v: &Value| serde_json::from_value::<List>(v.clone()).map_err(|_| "form").and_then(|l| check(&l));
        assert_eq!(of(&good), Ok(()));
        for (at, bad) in [
            ("/schema", json!(2)), ("/release", json!("")), ("/release", json!("0.1.0\n")), ("/publishers/0/id", json!("../x")), ("/publishers/0/keys", json!([])),
            ("/publishers/0/file", json!("../publisher.json")), ("/plugins/0/file", json!("/etc/x")), ("/plugins/0/file", json!(".x")), ("/plugins/0/digest", json!("sha384:00")),
            ("/plugins/0", json!({"id": "c"})),
        ] {
            let mut v = good.clone();
            *v.pointer_mut(at).unwrap() = bad;
            assert!(of(&v).is_err(), "{at}");
        }
        // A plugin without a word about rights is no list: they are named or none.
        let mut v = good.clone();
        v["plugins"][0].as_object_mut().unwrap().remove("grants");
        assert!(of(&v).is_err());
        assert!(is_mine(0o100644, 0, 0) && is_mine(0o100600, 0, 0));
        assert!(!is_mine(0o100644, 1000, 0) && !is_mine(0o100664, 0, 0) && !is_mine(0o100646, 0, 0));
    }
}
