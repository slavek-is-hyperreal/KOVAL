//! Reading the server's own folder a page at a time, while it is written:
//! newest first, or one stretch of time in order. A page reads a bounded number
//! of bytes for a bounded time and says where the next one goes on. It takes
//! no lock: a file that rotates or is deleted meanwhile is no error.
//!
//! The names of the files say what they hold (`<class>-<first seq>-<day>.jsonl`),
//! so this is not for a copy that was cut into files in another way; that is
//! [`crate::read`] and [`crate::check`].

use crate::read::{self, Filter};
use crate::record::Record;
use crate::{Class, MAX_LINE};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Read at once.
const BLOCK: u64 = 256 * 1024;

/// A place between two lines: the first `seq` of a file, as its name says it,
/// and a byte of that file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct At {
    pub file: u64,
    pub byte: u64,
}

/// Where a query goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    /// Towards older lines, from here.
    Back([At; 4]),
    /// Towards newer lines, from the first to the second: what was written
    /// after the query began is not in it.
    Forward([At; 4], [At; 4]),
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub lines: usize,
    /// Of the lines given back.
    pub bytes: usize,
    /// Read from the files.
    pub read: u64,
    pub until: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Page {
    /// In the order of the query.
    pub lines: Vec<(Record, Vec<u8>)>,
    /// `None`: everything was looked at. The page may have no lines and still
    /// have this.
    pub next: Option<Place>,
    /// Something on the way was not a line of the log.
    pub damaged: bool,
    pub read: u64,
}

/// What a page is about.
pub struct Query<'a> {
    /// `since` and `until` in the form of `time`, or its beginning.
    pub filter: &'a Filter,
    /// Looked at after the filter.
    pub also: &'a dyn Fn(&Record) -> bool,
    pub classes: &'a [Class],
}

struct Named {
    first: u64,
    day: String,
    path: PathBuf,
}

/// The files of each class, by their first `seq`.
fn named(dir: &Path) -> io::Result<[Vec<Named>; 4]> {
    let mut out: [Vec<Named>; 4] = Default::default();
    for path in read::files(dir)? {
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let mut parts = name.splitn(3, '-');
        let (Some(class), Some(first), Some(day)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let (Some(class), Ok(first)) = (Class::of_name(class), first.parse()) else { continue };
        if day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()) {
            out[class.index()].push(Named { first, day: day.to_string(), path });
        }
    }
    for files in &mut out {
        files.sort_by_key(|f| f.first);
    }
    Ok(out)
}

/// Parts of a line, one of each group has to be there: a quick look before the
/// line is taken apart. The writer puts no space between names and values.
fn marks(filter: &Filter) -> Vec<Vec<String>> {
    let text = |name: &str, v: &Option<String>| v.as_ref().map(|v| vec![format!("\"{name}\":{}", serde_json::Value::from(v.as_str()))]);
    let person = filter.person.map(|n| vec![format!("\"person\":{n}"), format!("\"target\":{n}")]);
    [text("job", &filter.job), text("plugin", &filter.plugin), text("event", &filter.event), text("result", &filter.result), person].into_iter().flatten().collect()
}

/// The time of a line, without taking it apart. Inside a stranger's words the
/// quotes would be escaped.
fn time_of(line: &str) -> Option<&str> {
    let at = line.find("\"time\":\"")? + 8;
    line[at..].split('"').next()
}

/// Something else bears the name of a file of the log.
fn not_a_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_file())
}

struct Open {
    file: File,
    first: u64,
    /// `buf` holds the bytes of the file from here.
    from: u64,
    buf: Vec<u8>,
    /// Backwards: what is before it in `buf` is not given yet. Forwards: what
    /// is after it.
    cut: usize,
    /// Reading forwards ends here.
    end: u64,
    /// Inside a line that is too long, or whose end is not known.
    skipping: bool,
}

enum Step {
    Line(Vec<u8>),
    /// Not a line of the log.
    Bad,
    /// The file is finished.
    End,
    /// Another block has to be read.
    More,
}

impl Open {
    fn at(&self) -> At {
        At { file: self.first, byte: self.from + self.cut as u64 }
    }

    fn step_back(&mut self) -> Step {
        let ready = &self.buf[..self.cut];
        if self.skipping {
            // What is behind the last line end is no whole line.
            match ready.iter().rposition(|&b| b == b'\n') {
                Some(i) => {
                    self.cut = i + 1;
                    self.skipping = false;
                }
                None if self.from == 0 => return Step::End,
                None => {
                    self.cut = 0;
                    return Step::More;
                }
            }
        }
        let ready = &self.buf[..self.cut];
        if ready.is_empty() {
            return if self.from == 0 { Step::End } else { Step::More };
        }
        let body = &ready[..ready.len() - 1];
        let start = match body.iter().rposition(|&b| b == b'\n') {
            Some(i) => i + 1,
            None if self.from == 0 => 0,
            None if body.len() <= MAX_LINE => return Step::More,
            None => {
                self.cut = 0;
                self.skipping = true;
                return Step::Bad;
            }
        };
        let line = body[start..].to_vec();
        self.cut = start;
        if line.len() > MAX_LINE { Step::Bad } else { Step::Line(line) }
    }

    fn step_forward(&mut self) -> Step {
        loop {
            let ready = &self.buf[self.cut..];
            let at_end = self.from + self.buf.len() as u64 >= self.end;
            match ready.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    let line = ready[..i].to_vec();
                    self.cut += i + 1;
                    if std::mem::take(&mut self.skipping) {
                        continue;
                    }
                    return if line.len() > MAX_LINE { Step::Bad } else { Step::Line(line) };
                }
                // Half a line: the server is writing it.
                None if at_end => return Step::End,
                None if ready.len() <= MAX_LINE && !self.skipping => return Step::More,
                None => {
                    self.cut = self.buf.len();
                    return if std::mem::replace(&mut self.skipping, true) { Step::More } else { Step::Bad };
                }
            }
        }
    }

    /// Reads one block more; how many bytes.
    fn fill(&mut self, back: bool) -> io::Result<u64> {
        if back {
            let n = BLOCK.min(self.from);
            let mut block = vec![0; n as usize];
            self.file.read_exact_at(&mut block, self.from - n)?;
            block.extend_from_slice(&self.buf[..self.cut]);
            self.cut += n as usize;
            self.from -= n;
            self.buf = block;
            Ok(n)
        } else {
            let have = self.from + self.buf.len() as u64;
            let n = BLOCK.min(self.end.saturating_sub(have));
            let mut block = vec![0; n as usize];
            self.file.read_exact_at(&mut block, have)?;
            self.from += self.cut as u64;
            self.buf.drain(..self.cut);
            self.cut = 0;
            self.buf.append(&mut block);
            Ok(n)
        }
    }
}

/// A line that is asked for, and the place right before it.
struct Found {
    record: Record,
    line: Vec<u8>,
    before: At,
}

struct Stream<'a> {
    class: &'static str,
    /// In the order of reading, the next one last.
    files: Vec<Named>,
    open: Option<Open>,
    /// Where to go on when the page ends.
    at: At,
    /// In the first file this byte, not its end (or beginning).
    start: At,
    end: At,
    back: bool,
    /// A page reads at least one block of each class, so that every page
    /// brings the query on.
    begun: bool,
    query: &'a Query<'a>,
    marks: &'a [Vec<String>],
}

const DONE_BACK: At = At { file: 0, byte: 0 };
const DONE_FORWARD: At = At { file: u64::MAX, byte: 0 };

impl Stream<'_> {
    /// The next line that is asked for, or `None` at the end of the class or
    /// of what a page may read (`Budget::spent`).
    fn next(&mut self, budget: &mut Budget) -> io::Result<Option<Found>> {
        loop {
            let Some(open) = &mut self.open else {
                let Some(next) = self.files.pop() else {
                    self.at = if self.back { DONE_BACK } else { DONE_FORWARD };
                    return Ok(None);
                };
                self.open = self.open(&next, budget)?;
                if let Some(o) = &self.open {
                    self.at = o.at();
                }
                continue;
            };
            let step = if self.back { open.step_back() } else { open.step_forward() };
            match step {
                Step::End => self.open = None,
                Step::More => {
                    if self.begun && budget.over() {
                        self.at = open.at();
                        return Ok(None);
                    }
                    match open.fill(self.back) {
                        Ok(n) => {
                            budget.used += n;
                            self.begun = true;
                        }
                        // Shorter than a moment ago: a crash's half line was cut off.
                        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => self.open = None,
                        Err(e) => return Err(e),
                    }
                }
                Step::Bad => budget.damaged = true,
                Step::Line(line) => {
                    let at = open.at();
                    match self.wanted(&line) {
                        Ok(Some(record)) => {
                            self.at = at;
                            let long = line.len() as u64 + 1;
                            let byte = if self.back { at.byte + long } else { at.byte - long };
                            return Ok(Some(Found { record, line, before: At { byte, ..at } }));
                        }
                        Ok(None) => {}
                        Err(()) => budget.damaged = true,
                    }
                }
            }
        }
    }

    fn open(&self, f: &Named, budget: &mut Budget) -> io::Result<Option<Open>> {
        let file = match read::open_regular(&f.path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) if not_a_file(&f.path) => {
                budget.damaged = true;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let size = file.metadata()?.len();
        let end = if self.end.file == f.first { self.end.byte.min(size) } else { size };
        let place = match (self.start.file == f.first, self.back) {
            (true, _) => self.start.byte.min(end),
            (false, true) => end,
            (false, false) => 0,
        };
        // Between two lines only if a line ends right before.
        let mut before = [0];
        let whole = place == 0 || file.read_exact_at(&mut before, place - 1).is_ok() && before[0] == b'\n';
        Ok(Some(Open { file, first: f.first, from: place, buf: Vec::new(), cut: 0, end, skipping: !whole }))
    }

    /// `Err`: not a line of the log.
    fn wanted(&self, line: &[u8]) -> Result<Option<Record>, ()> {
        let text = std::str::from_utf8(line).map_err(|_| ())?;
        if !(text.starts_with("{\"") && text.ends_with('}')) {
            return Err(());
        }
        if !self.marks.iter().all(|any| any.iter().any(|m| text.contains(m.as_str()))) {
            return Ok(None);
        }
        if let Some(t) = time_of(text) {
            let f = self.query.filter;
            if f.since.as_deref().is_some_and(|s| t < s) || f.until.as_deref().is_some_and(|u| t > u && !t.starts_with(u)) {
                return Ok(None);
            }
        }
        let r = read::record(line).filter(|r| r.class == self.class).ok_or(())?;
        Ok(Some(r).filter(|r| self.query.filter.takes(r) && (self.query.also)(r)))
    }
}

struct Budget {
    used: u64,
    most: u64,
    until: Option<Instant>,
    damaged: bool,
}

impl Budget {
    fn over(&self) -> bool {
        self.used >= self.most || self.until.is_some_and(|t| Instant::now() >= t)
    }
}

/// The newest lines, newest first, for the first page.
pub fn newest() -> Place {
    Place::Back([At { file: u64::MAX, byte: u64::MAX }; 4])
}

/// In order, from the beginning up to what is there now.
pub fn from_the_beginning(dir: &Path) -> io::Result<Place> {
    let mut end = [DONE_BACK; 4];
    for (end, files) in end.iter_mut().zip(named(dir)?) {
        if let Some(last) = files.last() {
            match std::fs::symlink_metadata(&last.path) {
                Ok(m) => *end = At { file: last.first, byte: m.len() },
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(Place::Forward([DONE_BACK; 4], end))
}

/// One page of `query` from `place` on.
///
/// `since` skips whole files by the day in their names, exactly. `until` does
/// too: after the clock was put back over midnight, lines that stand in the
/// file of the later day are not found by it.
pub fn page(dir: &Path, query: &Query, place: &Place, limits: &Limits) -> io::Result<Page> {
    let day = |t: &Option<String>| t.as_ref().map(|t| t.chars().take(10).filter(char::is_ascii_digit).collect::<String>());
    let (since, until) = (day(&query.filter.since), day(&query.filter.until));
    let (back, starts, ends) = match place {
        Place::Back(at) => (true, *at, [DONE_FORWARD; 4]),
        Place::Forward(at, end) => (false, *at, *end),
    };
    let marks = marks(query.filter);
    let mut streams = Vec::new();
    for (class, mut files) in Class::ALL.into_iter().zip(named(dir)?) {
        let i = class.index();
        let (start, end) = (starts[i], ends[i]);
        files.retain(|f| {
            query.classes.contains(&class)
                && if back { f.first <= start.file } else { f.first >= start.file && f.first <= end.file }
                // A file has no line of a later day than its name.
                && since.as_ref().is_none_or(|s| f.day.as_str() >= s.as_str())
                && until.as_ref().is_none_or(|u| f.day.as_str() <= u.as_str())
        });
        if !back {
            files.reverse();
        }
        streams.push(Stream { class: class.name(), files, open: None, at: start, start, end, back, begun: false, query, marks: &marks });
    }
    let damaged = !read::odd(dir)?.is_empty();
    let mut budget = Budget { used: 0, most: limits.read, until: limits.until, damaged };
    let mut out = Page::default();
    // The place of each class before its waiting line.
    let mut places = starts;
    let mut heads: Vec<Option<Found>> = Vec::new();
    let mut size = 0;
    let finished = |s: &Stream| s.at == if s.back { DONE_BACK } else { DONE_FORWARD };
    let mut stopped = false;
    for (i, s) in streams.iter_mut().enumerate() {
        let head = s.next(&mut budget)?;
        places[i] = head.as_ref().map_or(s.at, |h| h.before);
        stopped |= head.is_none() && !finished(s);
        heads.push(head);
    }
    // A class that was not looked through could still have a line that comes
    // before all others.
    while !stopped {
        let first = (0..4).filter(|&i| heads[i].is_some()).min_by(|&a, &b| {
            let t = |i: usize| heads[i].as_ref().map(|h| h.record.time.as_str());
            let order = t(a).cmp(&t(b)).then(a.cmp(&b));
            if back { order.reverse() } else { order }
        });
        let Some(i) = first else { break };
        let Some(head) = heads[i].take() else { break };
        if out.lines.len() >= limits.lines || !out.lines.is_empty() && size + head.line.len() > limits.bytes {
            stopped = true;
            break;
        }
        size += head.line.len();
        out.lines.push((head.record, head.line));
        heads[i] = streams[i].next(&mut budget)?;
        places[i] = heads[i].as_ref().map_or(streams[i].at, |h| h.before);
        stopped = heads[i].is_none() && !finished(&streams[i]);
    }
    (out.damaged, out.read) = (budget.damaged, budget.used);
    out.next = stopped.then_some(if back { Place::Back(places) } else { Place::Forward(places, ends) });
    Ok(out)
}

/// A moment as a person or a program writes it, in the form of `time`: a day,
/// `2026-12-25T10`, `…T10:07`, `…T10:07:30` (all UTC) stay as they are; with a
/// zone it is turned into UTC.
pub fn moment(s: &str) -> Option<String> {
    let shape = b"0000-00-00T00:00:00.000Z";
    let s = s.trim();
    let fits = s.is_ascii() && s.len() <= shape.len() && s.bytes().zip(shape).all(|(b, &want)| if want == b'0' { b.is_ascii_digit() } else { b == want });
    if fits && matches!(s.len(), 10 | 13 | 16 | 19 | 24) {
        // The rest of the shape makes a whole time, so `2026-13-40` is refused.
        let whole = format!("{s}{}", &"0000-00-00T00:00:00.000Z"[s.len()..]);
        return whole.parse::<jiff::Timestamp>().ok().map(|_| s.to_string());
    }
    s.parse::<jiff::Timestamp>().ok().filter(|t| t.as_millisecond() >= 0).map(|t| crate::event::stamp(t.as_millisecond()))
}

/// [`moment`], or how long ago: `30m`, `2h`, `7d`.
pub fn moment_or_ago(s: &str, now_ms: i64) -> Option<String> {
    let s = s.trim();
    let unit = match s.chars().last()? {
        's' => 1_000,
        'm' => 60_000,
        'h' => 3_600_000,
        'd' => 86_400_000,
        _ => return moment(s),
    };
    let n: i64 = s[..s.len() - 1].parse().ok().filter(|n| *n >= 0)?;
    Some(crate::event::stamp(now_ms.saturating_sub(n.saturating_mul(unit)).max(0)))
}
