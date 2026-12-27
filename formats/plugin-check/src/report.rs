//! Findings as a server stores and shows them: a bounded number of each kind,
//! with the whole count beside it.

use crate::{code, is_error, Checked, Finding, Level, COUNTED, NOT_FROM_FILES, NOT_JUDGED, SINGLE};
use koval_plugin_format::text::clean_line;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many findings of one kind are kept.
const KEEP_SINGLE: usize = 30;
const KEEP_COUNTED: usize = 10;
/// Characters of a path or value that are kept.
const MAX_FILE: usize = 500;
const MAX_VALUE: usize = 300;

/// One finding, as it is written down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub code: String,
    pub file: String,
    pub line: Option<u32>,
    pub value: String,
    /// Whether the image's own package list names the file.
    pub in_package_list: Option<bool>,
}

impl Item {
    /// For [`crate::say::sentence`]; `None` for a kind that this version does
    /// not know.
    pub fn finding(&self) -> Option<Finding> {
        let code = code(&self.code)?;
        let level = if is_error(code) { Level::Error } else { Level::Warning };
        let mut f = Finding::new(level, code, &self.file, &self.value);
        (f.line, f.package) = (self.line, self.in_package_list);
        Some(f)
    }
}

/// The value as a sentence may show it: the number of a system call stands there
/// without quotes, so only its exact form passes.
fn value(i: &Item) -> String {
    let call = || {
        let (number, rest) = i.value.split_once(" at 0x")?;
        let (address, bits) = rest.split_once(' ')?;
        let good = |s: &str, of: fn(&u8) -> bool| (1..=16).contains(&s.len()) && s.as_bytes().iter().all(of);
        (good(number, u8::is_ascii_digit) && good(address, u8::is_ascii_hexdigit) && matches!(bits, "(32-bit)" | "(64-bit)")).then_some(())
    };
    if i.code == "raw_syscall" && call().is_none() {
        return "?".into();
    }
    clean_line(&i.value, MAX_VALUE)
}

/// What was found in one package.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// The first findings of each kind: errors, then the other kinds in the
    /// order of [`SINGLE`] and [`COUNTED`].
    pub findings: Vec<Item>,
    /// Per kind, how many there are.
    pub totals: BTreeMap<String, u64>,
    /// Servers whose addresses were found.
    pub hosts: u64,
}

impl Report {
    pub fn new(found: &Checked) -> Report {
        let items = found.findings.iter().map(|f| Item { code: f.code.into(), file: f.file.clone(), line: f.line, value: f.value.clone(), in_package_list: f.package });
        let totals = found.totals.iter().map(|(code, n)| (code.to_string(), *n as u64)).collect();
        Report { findings: items.collect(), totals, hosts: found.hosts as u64 }.checked()
    }

    /// Adds findings that were made elsewhere.
    pub fn with(mut self, more: &[Finding]) -> Report {
        for f in more {
            *self.totals.entry(f.code.into()).or_default() += 1;
            self.findings.push(Item { code: f.code.into(), file: f.file.clone(), line: f.line, value: f.value.clone(), in_package_list: f.package });
        }
        self.checked()
    }

    /// The same with nothing in it that this crate would not write: known
    /// kinds that files can give, in their order, clean words, bounded numbers. For a report that
    /// comes from a process that read hostile files, or from a database.
    pub fn checked(self) -> Report {
        let mut findings = Vec::new();
        let mut totals = BTreeMap::new();
        for (kinds, keep) in [(SINGLE, KEEP_SINGLE), (COUNTED, KEEP_COUNTED)] {
            for kind in kinds.iter().filter(|k| !NOT_FROM_FILES.contains(k)) {
                let of: Vec<&Item> = self.findings.iter().filter(|i| i.code == *kind).collect();
                let total = self.totals.get(*kind).copied().unwrap_or(0).max(of.len() as u64).min(1 << 32);
                if total > 0 {
                    totals.insert(kind.to_string(), total);
                }
                findings.extend(of.into_iter().take(keep).map(|i| Item { file: clean_line(&i.file, MAX_FILE), value: value(i), ..i.clone() }));
            }
        }
        findings.sort_by_key(|i| !is_error(&i.code));
        Report { findings, totals, hosts: self.hosts.min(1 << 32) }
    }

    /// `error`, `incomplete`, `warning` or `nothing_found`; from the totals, so
    /// that no word of the reader decides it.
    pub fn result(&self) -> &'static str {
        let any = |of: &dyn Fn(&str) -> bool| self.totals.iter().any(|(code, n)| *n > 0 && of(code));
        if any(&is_error) {
            "error"
        } else if any(&|c| NOT_JUDGED.contains(&c)) {
            "incomplete"
        } else if any(&|_| true) {
            "warning"
        } else {
            "nothing_found"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(code: &str, file: &str) -> Item {
        Item { code: code.into(), file: file.into(), line: None, value: "v".into(), in_package_list: None }
    }

    #[test]
    fn a_report_from_elsewhere_is_bounded_and_clean() {
        let mut findings: Vec<Item> = (0..5000).map(|i| item("dlopen", &format!("f{i}"))).collect();
        findings.push(item("made_up", "x"));
        findings.push(item("packed", "a\nb\u{202e}c"));
        findings.push(item("private_key", &"y".repeat(100_000)));
        let r = Report { findings, totals: BTreeMap::from([("made_up".into(), 9), ("dlopen".into(), 3), ("ptrace".into(), u64::MAX)]), hosts: u64::MAX }.checked();
        assert_eq!(r.findings.len(), KEEP_COUNTED + 2);
        assert_eq!((r.totals["dlopen"], r.totals["ptrace"], r.totals.get("made_up")), (5000, 1 << 32, None));
        assert_eq!(r.findings[0].code, "private_key", "errors first");
        assert!(r.findings.iter().all(|i| i.file.chars().count() <= MAX_FILE + 1 && !i.file.contains(['\n', '\u{202e}'])));
        assert_eq!(r.clone().checked(), r);
        assert_eq!(r.result(), "error");
    }

    #[test]
    fn the_result_is_told_by_the_totals() {
        let of = |codes: &[&str]| Report { totals: codes.iter().map(|c| (c.to_string(), 1)).collect(), ..Default::default() }.checked().result();
        assert_eq!(of(&[]), "nothing_found");
        assert_eq!(of(&["dlopen"]), "warning");
        assert_eq!(of(&["dlopen", "not_read"]), "incomplete");
        assert_eq!(of(&["not_judged", "entry_missing"]), "error");
    }

    #[test]
    fn every_kind_has_words_in_both_languages() {
        let pl = koval_lang::Lang::find("pl").unwrap();
        for kind in SINGLE.iter().chain(COUNTED) {
            let f = item(kind, "file").finding().unwrap();
            assert_eq!(f.level == Level::Error, is_error(kind));
            let said = crate::say::sentence(&f);
            assert_ne!(said.english(), said.show(pl), "{kind}");
        }
        for kind in COUNTED {
            assert_ne!(crate::say::counted(kind).english(), crate::say::counted(kind).show(pl), "{kind}");
        }
    }
}
