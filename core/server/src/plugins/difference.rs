//! What is new in a package against the version in use. The administrator
//! reads this first, so nothing that differs may be missing: what has no
//! field of its own here is named in `other`.

use koval_plugin_format::manifest::{Answer, ManifestData, Route, Scope};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Difference {
    /// The version in use.
    pub version: String,
    /// The new package has a lower version number.
    pub older: bool,
    pub permissions_new: Vec<String>,
    pub permissions_gone: Vec<String>,
    pub actions_new: Vec<String>,
    pub actions_gone: Vec<String>,
    /// There before for one's own things, now for the things of all people.
    pub actions_wider: Vec<String>,
    /// New addresses of its interface, and those that answer in another way.
    pub routes_new: Vec<String>,
    /// Addresses where a request runs the plugin and did not before.
    pub routes_run_new: Vec<String>,
    pub files_new: Vec<String>,
    pub files_changed: Vec<String>,
    pub files_gone: Vec<String>,
    /// Every other part of the manifest that is not the same.
    pub other: Vec<String>,
}

/// `1.2.10` after `1.2.9`; the format allows only numbers.
pub fn numbers(version: &str) -> Vec<u64> {
    let mut n: Vec<u64> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    n.resize(3.max(n.len()), 0);
    n
}

fn only_in<'a>(a: &BTreeSet<&'a str>, b: &BTreeSet<&'a str>) -> Vec<String> {
    a.difference(b).map(|s| s.to_string()).collect()
}

pub fn difference(old: &ManifestData, new: &ManifestData) -> Difference {
    let permissions = |m: &ManifestData| -> BTreeMap<String, String> { m.permissions.iter().map(|p| (p.name.clone(), p.why.clone())).collect() };
    let (old_permissions, new_permissions) = (permissions(old), permissions(new));
    fn names(m: &BTreeMap<String, String>) -> BTreeSet<&str> {
        m.keys().map(String::as_str).collect()
    }
    fn actions(m: &ManifestData) -> BTreeSet<&str> {
        m.api.actions.iter().map(|a| a.name.as_str()).collect()
    }
    fn files(m: &ManifestData) -> BTreeMap<&str, &str> {
        m.files.iter().map(|f| (f.path.as_str(), f.sha384.as_str())).collect()
    }
    let (old_files, new_files) = (files(old), files(new));
    let (old_paths, new_paths) = (old_files.keys().copied().collect(), new_files.keys().copied().collect());

    // The rest by name, from the written form, so that a field added to the
    // format later is not passed over.
    let parts = |m: &ManifestData| match serde_json::to_value(m) {
        Ok(serde_json::Value::Object(o)) => o,
        _ => Default::default(),
    };
    let (old_parts, new_parts) = (parts(old), parts(new));
    let fields: BTreeSet<&String> = old_parts.keys().chain(new_parts.keys()).collect();
    let other = fields.into_iter().filter(|f| !matches!(f.as_str(), "version" | "created" | "files") && old_parts.get(*f) != new_parts.get(*f)).cloned().collect();

    // With what it answered before, when that is another way.
    let before = |r: &Route| old.api.routes.iter().find(|o| (&o.method, &o.path) == (&r.method, &r.path)).map(|o| o.answer);
    let route = |r: &Route| match before(r) {
        Some(a) if a != r.answer => format!("{} {} ({} -> {})", r.method, r.path, a.word(), r.answer.word()),
        _ => format!("{} {}", r.method, r.path),
    };

    Difference {
        version: old.version.clone(),
        older: numbers(&new.version) < numbers(&old.version),
        permissions_new: only_in(&names(&new_permissions), &names(&old_permissions)),
        permissions_gone: only_in(&names(&old_permissions), &names(&new_permissions)),
        actions_new: only_in(&actions(new), &actions(old)),
        actions_gone: only_in(&actions(old), &actions(new)),
        actions_wider: new.api.actions.iter().filter(|a| a.scope == Scope::All && old.api.actions.iter().any(|o| o.name == a.name && o.scope != Scope::All)).map(|a| a.name.clone()).collect(),
        routes_new: new.api.routes.iter().filter(|r| !old.api.routes.contains(r)).map(route).collect(),
        routes_run_new: new.api.routes.iter().filter(|r| r.answer == Answer::Run && before(r) != Some(Answer::Run)).map(route).collect(),
        files_new: only_in(&new_paths, &old_paths),
        files_changed: new_files.iter().filter(|(p, d)| old_files.get(*p).is_some_and(|o| o != *d)).map(|(p, _)| p.to_string()).collect(),
        files_gone: only_in(&old_paths, &new_paths),
        other,
    }
}
