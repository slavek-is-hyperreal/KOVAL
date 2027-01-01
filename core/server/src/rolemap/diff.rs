//! What a new mapping changes, as data and as text, for `server admin roles
//! check` and `reload`. Effects are compared, not lines of text.

use super::actions::Bundle;
use super::decide::{By, Kind, Limit, Right, Source};
use super::file::{Algorithm, Allow, Client, PluginActions, RoleMap, Service};
use super::json::shown;
use koval_lang::{text, Lang, Text};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Issuer,
    Audience,
    Algorithm,
    Token,
    RolesAt,
    ClientAt,
    SubjectAt,
    MapLine,
    Person,
    Client,
    Service,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub what: What,
    /// The provider's role, the subject, the client; empty for the provider's fields.
    pub key: String,
    pub gives_more: bool,
    /// To be shown in red: more rights, other persons, a weaker signature.
    pub red: bool,
    pub text: Text,
}

/// One line of `map`, `people` or `services` of the new mapping with its rights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub what: What,
    pub key: String,
    pub rights: Vec<Right>,
    /// Of a service: what its rights, those of its token included, are cut to.
    pub ceiling: Vec<Bundle>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    changes: Vec<Change>,
    entries: Vec<Entry>,
    notes: Vec<Text>,
}

// What is data here is for task 6b, which shows it in its own frame.
#[cfg_attr(not(test), allow(dead_code))]
impl Comparison {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn gives_more(&self) -> bool {
        self.changes.iter().any(|c| c.gives_more)
    }

    /// The whole report as plain text. A line that starts with `!` is one to
    /// show in red.
    pub fn show(&self, lang: Lang) -> String {
        self.show_changes(lang) + &self.show_entries(lang)
    }

    /// Only what is different.
    pub fn show_changes(&self, lang: Lang) -> String {
        let mut out = Vec::new();
        out.push(if self.changes.is_empty() { text!("No change of rights.") } else { text!("Changes:") }.show(lang));
        for c in &self.changes {
            out.push(format!("{} {}", if c.red { "!" } else { " " }, c.text.show(lang)));
        }
        out.join("\n") + "\n"
    }

    /// Only what the new mapping says.
    pub fn show_entries(&self, lang: Lang) -> String {
        let mut out = Vec::new();
        out.push(text!("Rights of each line of the new mapping, before the ceiling of a program:").show(lang));
        for e in &self.entries {
            let key = shown(&e.key);
            let head = match e.what {
                What::Person => text!("person {key}", key),
                What::Service => text!("service {key}, ceiling {ceiling}", key, ceiling = e.ceiling.iter().map(|b| b.role()).collect::<Vec<_>>().join(", ")),
                _ => text!("role of the provider {key}", key),
            };
            out.push(format!("  {}:", head.show(lang)));
            for r in &e.rights {
                let right = format!("{}:{}", r.action(), r.scope().word());
                let roles = r.from().iter().map(|s| s.role.as_str()).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
                out.push(format!("    {}", text!("{right} from {roles}", right, roles).show(lang)));
            }
        }
        out.extend(self.notes.iter().map(|n| n.show(lang)));
        out.join("\n") + "\n"
    }
}

type Rights = BTreeSet<(String, u8)>;

/// Rights as a set in which `all` contains `own`.
fn as_set(rights: &[Right]) -> Rights {
    let mut out = Rights::new();
    for r in rights {
        for level in 0..=r.scope() as u8 {
            out.insert((r.action().to_string(), level));
        }
    }
    out
}

struct Line {
    rights: Vec<Right>,
    /// Ceiling of a service, part of what it may do.
    ceiling: Option<BTreeSet<Bundle>>,
}

fn lines(m: &RoleMap, plugins: &PluginActions) -> BTreeMap<(u8, String), Line> {
    let p = &m.provider;
    let sources = |roles: &[String], by: By| roles.iter().map(|r| Source { role: r.clone(), by: by.clone() }).collect::<Vec<_>>();
    let mut out = BTreeMap::new();
    for (theirs, roles) in &p.map {
        let rights = m.rights_of(&sources(roles, By::Map(theirs.clone())), Kind::Person, None, plugins);
        out.insert((0, theirs.clone()), Line { rights, ceiling: None });
    }
    for (subject, roles) in &p.people {
        let rights = m.rights_of(&sources(roles, By::People), Kind::Person, None, plugins);
        out.insert((1, subject.clone()), Line { rights, ceiling: None });
    }
    for s in &p.services {
        let limit = Limit { ceiling: &s.ceiling, protected: false };
        let rights = m.rights_of(&sources(&s.roles, By::Service), Kind::Service, Some(limit), plugins);
        out.insert((2, service_key(s)), Line { rights, ceiling: Some(s.ceiling.clone()) });
    }
    out
}

fn service_key(s: &Service) -> String {
    match &s.subject {
        Some(subject) => format!("{} / {subject}", s.client),
        None => s.client.clone(),
    }
}

fn names(ceiling: &BTreeSet<Bundle>) -> String {
    ceiling.iter().map(|b| b.role()).collect::<Vec<_>>().join(", ")
}

fn highest(ceiling: &BTreeSet<Bundle>) -> Option<Bundle> {
    ceiling.last().copied()
}

/// What `new` changes compared with `old`. Every action of a plugin that a
/// role of either file names counts as one that gives something, whether the
/// plugin is enabled today or not.
pub fn compare(old: &RoleMap, new: &RoleMap, plugins: &PluginActions) -> Comparison {
    let mut plugins = plugins.clone();
    for allow in old.roles.values().chain(new.roles.values()).flatten() {
        if let Allow::Plugin(name) = allow {
            plugins.entry(name.clone()).or_default();
        }
    }
    let plugins = &plugins;
    let mut changes = Vec::new();
    let (a, b) = (&old.provider, &new.provider);
    let mut field = |what: What, name: &str, from: String, to: String, red: bool| {
        if from != to {
            let (from, to) = (shown(&from), shown(&to));
            let text = text!("{name}: {from} becomes {to}", name, from, to);
            // A field that changes what is read may give rights to somebody.
            changes.push(Change { what, key: String::new(), gives_more: red, red, text });
        }
    };
    let path = |p: &[String]| p.join(" / ");
    field(What::Issuer, "issuer", a.issuer.clone(), b.issuer.clone(), true);
    field(What::Audience, "audience", a.audience.clone().unwrap_or_default(), b.audience.clone().unwrap_or_default(), true);
    field(What::Algorithm, "sign_in_algs", a.algorithm.name().into(), b.algorithm.name().into(), b.algorithm == Algorithm::Rs256);
    field(What::Token, "token", format!("{:?}", a.token).to_lowercase(), format!("{:?}", b.token).to_lowercase(), true);
    field(What::RolesAt, "roles_at", path(&a.roles_at), path(&b.roles_at), true);
    field(What::ClientAt, "client_at", path(&a.client_at), path(&b.client_at), true);
    // Another place means other persons.
    field(What::SubjectAt, "subject_at", path(&a.subject_at), path(&b.subject_at), true);

    let (before, after) = (lines(old, plugins), lines(new, plugins));
    for key in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let empty = Line { rights: Vec::new(), ceiling: None };
        let was = before.get(key);
        let is = after.get(key);
        let (x, y) = (as_set(&was.unwrap_or(&empty).rights), as_set(&is.unwrap_or(&empty).rights));
        let ceiling = |l: Option<&Line>| l.and_then(|l| l.ceiling.clone());
        if x == y && was.is_some() == is.is_some() && ceiling(was) == ceiling(is) {
            continue;
        }
        let gives_more = !y.is_subset(&x) || is.is_some() && ceiling(is).as_ref().and_then(highest) > ceiling(was).as_ref().and_then(highest);
        let what = [What::MapLine, What::Person, What::Service][usize::from(key.0)];
        let name = shown(&key.1);
        let line = match what {
            What::Person => text!("person {name}", name),
            What::Service => text!("service {name}", name),
            _ => text!("role of the provider {name}", name),
        };
        let text = match (was, is) {
            (None, _) => text!("{line}: new", line = line),
            (_, None) => text!("{line}: removed", line = line),
            _ if gives_more => text!("{line}: gets more rights", line = line),
            _ => text!("{line}: changed, no more rights", line = line),
        };
        changes.push(Change { what, key: key.1.clone(), gives_more, red: gives_more, text });
    }

    let clients = |m: &RoleMap| m.provider.clients.iter().map(|c| (c.name.clone(), c.clone())).collect::<BTreeMap<String, Client>>();
    let (before, after_clients) = (clients(old), clients(new));
    for key in before.keys().chain(after_clients.keys()).collect::<BTreeSet<_>>() {
        let (was, is) = (before.get(key), after_clients.get(key));
        let name = shown(key);
        let (gives_more, text) = match (was, is) {
            (None, Some(c)) => (true, text!("program {name}: new, ceiling {ceiling}", name, ceiling = names(&c.ceiling))),
            (Some(_), None) => (false, text!("program {name}: removed", name)),
            (Some(w), Some(c)) if (&w.id, &w.ceiling, w.protected) != (&c.id, &c.ceiling, c.protected) => {
                let more = highest(&c.ceiling) > highest(&w.ceiling) || c.protected && !w.protected || w.id != c.id;
                let (ceiling, id, protected) = (names(&c.ceiling), shown(&c.id), c.protected);
                (more, text!("program {name}: now called {id} at the provider, ceiling {ceiling}, protected place {protected}", name, id, ceiling, protected))
            }
            _ => continue,
        };
        changes.push(Change { what: What::Client, key: key.clone(), gives_more, red: gives_more, text });
    }

    let entries = after
        .into_iter()
        .map(|((kind, key), l)| Entry { what: [What::MapLine, What::Person, What::Service][usize::from(kind)], key, rights: l.rights, ceiling: l.ceiling.into_iter().flatten().collect() })
        .collect();

    let mut notes = vec![text!("Note: roles that the provider adds in a token are not known here.")];
    for s in &new.provider.services {
        if highest(&s.ceiling) > Some(Bundle::Build) {
            let name = shown(&service_key(s));
            notes.push(text!("! The service {name} may do more than build and has no own factor: whoever runs the provider can use it.", name));
        }
    }
    notes.extend(new.warnings().iter().cloned());
    Comparison { changes, entries, notes }
}
