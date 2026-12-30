//! The findings about a program, each problem once. A lock file can name one
//! crate in thousands of versions and spellings; an alert is about one advisory
//! in one program, whatever the number of versions that have it.

use super::shown;
use crate::advisories::check::{crate_name, Basis, Exception, Finding, Kind, Repairs, Report};
use crate::advisories::components::{Component, Source};
use crate::advisories::database::Database;
use schema::guard::GuardFinding;
use std::collections::HashMap;

/// Of one problem in one program so many versions of the part are remembered.
pub const MAX_VERSIONS: usize = 20;

/// One part and what is known about it.
#[derive(Debug, Clone)]
pub struct Known {
    pub part: Component,
    pub findings: Vec<GuardFinding>,
}

/// Findings that share a part and one of their names are one problem.
#[derive(Default)]
pub struct Problems {
    list: Vec<GuardFinding>,
    /// (name of the part, name of an advisory) to a place in the list.
    by_name: HashMap<(String, String), usize>,
}

pub fn names(f: &GuardFinding) -> impl Iterator<Item = &String> {
    std::iter::once(&f.id).chain(&f.aliases)
}

/// What an alert is about: neither a notice nor a mere "possibly".
pub fn alarming(f: &GuardFinding) -> bool {
    f.kind != "notice" && !f.possible
}

impl Problems {
    pub fn iter(&self) -> impl Iterator<Item = &GuardFinding> {
        self.list.iter()
    }

    pub fn find(&self, f: &GuardFinding) -> Option<usize> {
        let part = crate_name(&f.component);
        names(f).find_map(|n| self.by_name.get(&(part.clone(), n.clone())).copied())
    }

    /// Takes one in and returns its place. Of two versions of one part the one
    /// stays that is open as long as one is, and the one in the program before
    /// that of the tests.
    pub fn put(&mut self, f: GuardFinding) -> usize {
        let rank = |f: &GuardFinding| (!alarming(f), f.allowed.is_some(), f.tests_only);
        let at = self.find(&f).unwrap_or(self.list.len());
        let part = crate_name(&f.component);
        for n in names(&f) {
            self.by_name.entry((part.clone(), n.clone())).or_insert(at);
        }
        match self.list.get_mut(at) {
            Some(old) if rank(old) > rank(&f) => *old = f,
            Some(_) => {}
            None => self.list.push(f),
        }
        at
    }
}

/// Parts of which an advisory can speak for certain: by name and version in a
/// public registry, or by commit.
fn certain(c: &Component) -> bool {
    matches!(c.source, Source::CratesIo | Source::Debian { .. } | Source::Git { .. } | Source::Submodule { .. } | Source::Project { .. })
}

/// The problems of a report, and the parts to remember with them. The report
/// lists the findings of one part one after the other.
pub fn of(r: &Report, allowed: &[Exception], db: Option<&Database>) -> (Problems, Vec<Known>) {
    let (mut problems, mut repairs) = (Problems::default(), Repairs::default());
    let mut remember: Vec<Known> = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    // The same thing about another version of the part: seen, and as what.
    let mut seen: HashMap<(usize, *const _, bool, bool), usize> = HashMap::new();
    let mut versions: HashMap<usize, usize> = HashMap::new();
    for some in r.findings.chunk_by(|a, b| std::sync::Arc::ptr_eq(&a.component, &b.component)) {
        let c = &some[0].component;
        let fresh = names.len();
        let name = *names.entry(crate_name(&c.name)).or_insert(fresh);
        let mut known = Vec::new();
        for f in some {
            let about: &crate::advisories::check::About = f;
            let mut full = |f: &Finding| shown(f, allowed, repairs.of(f, db));
            let at = *seen.entry((name, about as *const _, f.allowed.is_some(), c.tests_only)).or_insert_with(|| problems.put(full(f)));
            if f.kind == Kind::Notice || f.basis != Basis::Exact || !certain(c) {
                continue;
            }
            let n = versions.entry(at).or_default();
            *n += 1;
            if *n <= MAX_VERSIONS {
                known.push(full(f));
            }
        }
        if !known.is_empty() {
            // The same part, whoever uses it.
            remember.push(Known { part: Component { tests_only: false, ..(**c).clone() }, findings: known });
        }
    }
    (problems, remember)
}
