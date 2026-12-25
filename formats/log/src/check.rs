//! `koval log check`: the chains of a folder, the server's own or a copy,
//! however its lines are cut into files. Names the first broken place of each
//! class.
//!
//! What a chain cannot show: a change or cut of the very last line. That needs
//! an anchor from elsewhere: a `file.closed` or `still.here` line, or a head
//! the caller knows ([`Class`] with [`Head`]). The report says up to which
//! `seq` each class is anchored.

use crate::read::{self, Lines};
use crate::record::{Head, Record};
use crate::Class;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Problem {
    /// Not a line of the log.
    Unreadable,
    TooLong,
    /// Lines are missing before this one.
    Missing,
    /// A `seq` that was already there, or out of order.
    Repeated,
    /// `prev` does not match: the line before was changed, or this `prev` was.
    Prev,
    /// The line differs from what a later record says it was.
    Changed,
    /// The class ends before a line that is known to have existed.
    CutOff,
    /// The class starts after 1 and nothing records a deletion.
    StartUnrecorded,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Broken {
    pub class: Option<Class>,
    pub problem: Problem,
    /// The `seq` that was expected there.
    pub seq: u64,
    pub file: Option<PathBuf>,
    /// Line of the file, from 1.
    pub line: u64,
}

#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct Chain {
    pub first: Option<u64>,
    pub head: Option<Head>,
    pub lines: u64,
    /// Lines up to this `seq` are confirmed by a `file.closed` record or by a
    /// head from elsewhere. Those after it could be cut off or changed at the
    /// very end.
    pub anchored: u64,
    /// For a class that does not start at 1: the `seq` of the `lasting` line
    /// that says the lines before it were deleted.
    pub start_recorded_by: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub chains: [Chain; 4],
    /// At most the first place of each class, and the first unreadable lines.
    pub broken: Vec<Broken>,
    /// Files that end in half a line (normal while the server is writing).
    pub unfinished: Vec<PathBuf>,
}

impl Report {
    pub fn is_whole(&self) -> bool {
        self.broken.is_empty()
    }
}

/// How many unreadable lines are named.
const MOST_UNREADABLE: usize = 10;

struct Deleted {
    class: usize,
    first: u64,
    last: u64,
    digest: String,
    /// The `seq` of the `lasting` line that says so.
    by: u64,
}

#[derive(Default)]
struct Anchors {
    /// seq -> digest the line must have.
    at: [BTreeMap<u64, String>; 4],
    deleted: Vec<Deleted>,
    /// (class, seq) about which two records disagree.
    disputed: [Option<u64>; 4],
}

impl Anchors {
    fn need(&mut self, class: usize, seq: u64, digest: &str) {
        match self.at[class].get(&seq) {
            Some(had) if had != digest => {
                let first = self.disputed[class].map_or(seq, |d| d.min(seq));
                self.disputed[class] = Some(first);
            }
            Some(_) => {}
            None => {
                self.at[class].insert(seq, digest.to_string());
            }
        }
    }

    /// Only `lasting` speaks of files, and never of its own; only `ordinary`
    /// holds `still.here`.
    fn learn(&mut self, r: &Record) {
        let of = r.of_class.as_deref().and_then(Class::of_name).filter(|&c| c != Class::Lasting);
        if let (true, Some(c), Some(last), Some(d)) = (r.class == Class::Lasting.name(), of, r.last, &r.last_digest) {
            match r.event.as_str() {
                "file.closed" => self.need(c.index(), last, d),
                "file.deleted" => {
                    self.need(c.index(), last, d);
                    self.deleted.push(Deleted { class: c.index(), first: r.first.unwrap_or(0), last, digest: d.clone(), by: r.seq });
                }
                _ => {}
            }
        }
        if r.class == Class::Ordinary.name() && r.event == "still.here" {
            for (name, h) in r.heads.iter().flatten() {
                if let Some(c) = Class::of_name(name) {
                    self.need(c.index(), h.seq, &h.digest);
                }
            }
        }
    }

    /// Whether the recorded deletions cover everything from 1 to the line
    /// before `seq`, whose digest is `prev`; if so, by which `lasting` line.
    fn start(&self, class: usize, seq: u64, prev: &str) -> Option<u64> {
        let before = seq.checked_sub(1)?;
        let mut ranges: Vec<&Deleted> = self.deleted.iter().filter(|d| d.class == class).collect();
        ranges.sort_by_key(|d| d.first);
        let mut covered = 0;
        for d in &ranges {
            if d.first >= 1 && d.first <= covered + 1 {
                covered = covered.max(d.last);
            }
        }
        ranges.iter().find(|d| covered >= before && d.last == before && d.digest == prev).map(|d| d.by)
    }
}

/// Checks `dir`. `known` are heads from elsewhere (the database, a copy).
pub fn check(dir: &Path, known: &[(Class, Head)]) -> io::Result<Report> {
    let mut report = Report::default();
    let files = read::files(dir)?;
    let mut anchors = Anchors::default();
    let mut unreadable = 0;
    for path in &files {
        for (line, n) in Lines::open(path)?.zip(1u64..) {
            let line = line?;
            if !line.ended && !line.too_long {
                report.unfinished.push(path.clone());
                continue;
            }
            let r = if line.too_long { None } else { read::record(&line.bytes) };
            match r.filter(|r| Class::of_name(&r.class).is_some()) {
                Some(r) => anchors.learn(&r),
                None if unreadable < MOST_UNREADABLE => {
                    unreadable += 1;
                    let problem = if line.too_long { Problem::TooLong } else { Problem::Unreadable };
                    report.broken.push(Broken { class: None, problem, seq: 0, file: Some(path.clone()), line: n });
                }
                None => {}
            }
        }
    }
    for (class, h) in known {
        anchors.need(class.index(), h.seq, &h.digest);
    }
    // Which records confirm a line: not `still.here`, which may stand in the
    // unconfirmed end of its own class.
    let mut confirmed: [BTreeMap<u64, ()>; 4] = Default::default();
    for (class, h) in known {
        confirmed[class.index()].insert(h.seq, ());
    }
    // With a head of `lasting` from elsewhere, only lines up to it confirm.
    let trusted = known.iter().filter(|k| k.0 == Class::Lasting).map(|k| k.1.seq).max().unwrap_or(u64::MAX);
    for path in &files {
        for line in Lines::open(path)? {
            let line = line?;
            let Some(r) = read::record(&line.bytes).filter(|r| line.ended && r.class == Class::Lasting.name() && r.event == "file.closed" && r.seq <= trusted) else { continue };
            if let (Some(c), Some(last)) = (r.of_class.as_deref().and_then(Class::of_name), r.last) {
                confirmed[c.index()].insert(last, ());
            }
        }
    }
    for path in read::odd(dir)? {
        report.broken.push(Broken { class: None, problem: Problem::Unreadable, seq: 0, file: Some(path), line: 0 });
    }
    for (class, files) in Class::ALL.into_iter().zip(read::by_class(&files)?) {
        let i = class.index();
        let mut chain = Chain::default();
        let mut broken = None;
        let mut next: Option<(u64, String)> = None;
        'files: for path in &files {
            for (line, n) in Lines::open(path)?.zip(1u64..) {
                let line = line?;
                if !line.ended {
                    continue;
                }
                let Some(r) = read::record(&line.bytes).filter(|r| r.class == class.name()) else { continue };
                let bad = |problem, seq| Some(Broken { class: Some(class), problem, seq, file: Some(path.clone()), line: n });
                match &next {
                    None => {
                        chain.first = Some(r.seq);
                        if r.seq > 1 {
                            chain.start_recorded_by = anchors.start(i, r.seq, &r.prev);
                        }
                        if !(r.seq == 1 && r.prev == crate::first_prev() || chain.start_recorded_by.is_some()) {
                            broken = bad(Problem::StartUnrecorded, r.seq);
                            break 'files;
                        }
                    }
                    Some((seq, prev)) => {
                        if r.seq != *seq {
                            broken = bad(if r.seq > *seq { Problem::Missing } else { Problem::Repeated }, *seq);
                            break 'files;
                        }
                        if r.prev != *prev {
                            broken = bad(Problem::Prev, *seq);
                            break 'files;
                        }
                    }
                }
                let digest = crate::digest(&line.bytes);
                if anchors.disputed[i] == Some(r.seq) || anchors.at[i].get(&r.seq).is_some_and(|want| *want != digest) {
                    broken = bad(Problem::Changed, r.seq);
                    break 'files;
                }
                if confirmed[i].contains_key(&r.seq) {
                    chain.anchored = r.seq;
                }
                chain.lines += 1;
                chain.head = Some(Head { seq: r.seq, digest: digest.clone() });
                next = Some((r.seq.saturating_add(1), digest));
            }
        }
        if broken.is_none() {
            let end = chain.head.as_ref().map_or(0, |h| h.seq);
            let newest = anchors.at[i].keys().next_back().copied().unwrap_or(0);
            // Deletions take only from the front, so with lines left none of
            // them excuses an end. With none left, they must cover from 1.
            let mut gone = 0;
            if chain.head.is_none() {
                if let Some(digest) = anchors.at[i].get(&newest) {
                    chain.start_recorded_by = anchors.start(i, newest.saturating_add(1), digest);
                    gone = chain.start_recorded_by.map_or(0, |_| newest);
                }
            }
            if let Some(seq) = anchors.disputed[i] {
                broken = Some(Broken { class: Some(class), problem: Problem::Changed, seq, file: None, line: 0 });
            } else if newest > end.max(gone) {
                broken = Some(Broken { class: Some(class), problem: Problem::CutOff, seq: end + 1, file: files.last().cloned(), line: 0 });
            }
        }
        report.broken.extend(broken);
        report.chains[i] = chain;
    }
    Ok(report)
}
