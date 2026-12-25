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
    /// Lines up to this `seq` are confirmed by a record outside their own
    /// successor. Those after it could be cut off or changed at the very end.
    pub anchored: u64,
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

struct Anchors {
    /// seq -> digest the line must have.
    at: [BTreeMap<u64, String>; 4],
    /// (class index, last seq, digest) of deleted files.
    deleted: Vec<(usize, u64, String)>,
}

impl Anchors {
    fn learn(&mut self, r: &Record) {
        if let (Some(c), Some(last), Some(d)) = (r.of_class.as_deref().and_then(Class::of_name), r.last, &r.last_digest) {
            match r.event.as_str() {
                "file.closed" => {
                    self.at[c.index()].insert(last, d.clone());
                }
                "file.deleted" => self.deleted.push((c.index(), last, d.clone())),
                _ => {}
            }
        }
        if r.event == "still.here" {
            for (name, h) in r.heads.iter().flatten() {
                if let Some(c) = Class::of_name(name) {
                    self.at[c.index()].insert(h.seq, h.digest.clone());
                }
            }
        }
    }
}

/// Checks `dir`. `known` are heads from elsewhere (the database, a copy).
pub fn check(dir: &Path, known: &[(Class, Head)]) -> io::Result<Report> {
    let mut report = Report::default();
    let files = read::files(dir)?;
    let mut anchors = Anchors { at: Default::default(), deleted: Vec::new() };
    let mut unreadable = 0;
    for path in &files {
        let mut n = 0;
        for line in Lines::open(path)? {
            let line = line?;
            n += 1;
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
        anchors.at[class.index()].insert(h.seq, h.digest.clone());
    }
    for (class, files) in Class::ALL.into_iter().zip(read::by_class(&files)?) {
        let i = class.index();
        let mut chain = Chain::default();
        let mut broken = None;
        let mut next: Option<(u64, String)> = None;
        'files: for path in &files {
            let mut n = 0;
            for line in Lines::open(path)? {
                let line = line?;
                n += 1;
                if !line.ended {
                    continue;
                }
                let Some(r) = read::record(&line.bytes).filter(|r| r.class == class.name()) else { continue };
                let bad = |problem, seq| Some(Broken { class: Some(class), problem, seq, file: Some(path.clone()), line: n });
                match &next {
                    None => {
                        chain.first = Some(r.seq);
                        let recorded = r.seq == 1 && r.prev == crate::first_prev()
                            || anchors.deleted.iter().any(|d| d.0 == i && d.1.checked_add(1) == Some(r.seq) && d.2 == r.prev);
                        if !recorded {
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
                if let Some(want) = anchors.at[i].get(&r.seq) {
                    if *want != digest {
                        broken = bad(Problem::Changed, r.seq);
                        break 'files;
                    }
                    chain.anchored = r.seq;
                }
                chain.lines += 1;
                chain.head = Some(Head { seq: r.seq, digest: digest.clone() });
                next = Some((r.seq.saturating_add(1), digest));
            }
        }
        if broken.is_none() {
            let end = chain.head.as_ref().map_or(0, |h| h.seq);
            let deleted = anchors.deleted.iter().filter(|d| d.0 == i).map(|d| d.1).max().unwrap_or(0);
            if anchors.at[i].keys().next_back().is_some_and(|&last| last > end.max(deleted)) {
                broken = Some(Broken { class: Some(class), problem: Problem::CutOff, seq: end + 1, file: files.last().cloned(), line: 0 });
            }
        }
        report.broken.extend(broken);
        report.chains[i] = chain;
    }
    Ok(report)
}
