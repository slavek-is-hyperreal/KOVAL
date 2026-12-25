//! What a check of the chains says to a person, for `server admin log check`
//! and `koval log check` alike.

use crate::check::Report;
use crate::record::Head;
use crate::tell::clean;
use crate::Class;
use koval_lang::{text, Text};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Whole,
    Broken,
    /// No line of the log was there, so nothing was checked.
    Empty,
}

impl Verdict {
    pub fn of(report: &Report) -> Verdict {
        match (report.is_whole(), report.chains.iter().map(|c| c.lines).sum()) {
            (false, _) => Verdict::Broken,
            (true, 0u64) => Verdict::Empty,
            _ => Verdict::Whole,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Verdict::Whole => "whole",
            Verdict::Broken => "broken",
            Verdict::Empty => "empty",
        }
    }
}

/// A name in a folder somebody else wrote may hold anything.
pub fn shown(p: &Path) -> String {
    clean(&p.display().to_string().escape_debug().to_string(), 4096)
}

/// `lasting:12:sha384:…`
pub fn parse_head(s: &str) -> Option<(Class, Head)> {
    let (class, rest) = s.split_once(':')?;
    let (seq, digest) = rest.split_once(':')?;
    crate::event::Digest::parse(digest)?;
    Some((Class::of_name(class)?, Head { seq: seq.parse().ok()?, digest: digest.to_string() }))
}

pub fn head_word(class: Class, head: &Head) -> String {
    format!("{}:{}:{}", class.name(), head.seq, head.digest)
}

/// The lines of the report; the last one is the verdict.
pub fn said(folder: &Path, report: &Report) -> Vec<Text> {
    let at = shown(folder);
    let mut said = Vec::new();
    for (class, chain) in Class::ALL.into_iter().zip(&report.chains) {
        let (name, count, anchored) = (class.name(), chain.lines, chain.anchored);
        let last = chain.head.as_ref().map_or(0, |h| h.seq);
        said.push(text!("{name}: {count} lines up to number {last}, confirmed by another record up to {anchored}", name, count, last, anchored));
        if let Some(head) = &chain.head {
            said.push(Text::from(format!("  --head {}", head_word(class, head))));
        }
        if let Some(by) = chain.start_recorded_by {
            said.push(text!("{name}: older lines were deleted, says line {by} of lasting", name, by));
        }
    }
    for path in &report.unfinished {
        said.push(text!("{file} ends in half a line (normal while the server writes)", file = shown(path)));
    }
    for b in &report.broken {
        let file = b.file.as_ref().map_or_else(String::new, |f| shown(f));
        let (class, problem) = (b.class.map_or("?", |c| c.name()), format!("{:?}", b.problem));
        said.push(text!("BROKEN: {class}, {problem}, expected number {seq}: {file} line {line}", class, problem, seq = b.seq, file, line = b.line));
    }
    said.push(match Verdict::of(report) {
        Verdict::Broken => text!("The log in {at} is NOT whole.", at),
        Verdict::Empty => text!("{at} holds no line of the event log: nothing was checked.", at),
        Verdict::Whole => text!("The chains in {at} are whole. A change or a cut of the very last lines of a class shows only against another record.", at),
    });
    said
}
