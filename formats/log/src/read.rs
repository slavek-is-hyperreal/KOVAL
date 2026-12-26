//! Reading a folder of the log: lines with a bound, files in the order of
//! their `seq`, and the questions of `koval log`. Memory stays small however
//! large the files are.

use crate::record::Record;
use crate::Class;
use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

pub struct Line {
    /// Without the line end.
    pub bytes: Vec<u8>,
    /// Whether it had one; without, it may be half a line.
    pub ended: bool,
    /// Longer than [`crate::MAX_LINE`]; `bytes` holds only its start.
    pub too_long: bool,
    /// Where it starts.
    pub offset: u64,
}

/// The lines of one file, none taking more than [`crate::MAX_LINE`] bytes of
/// memory.
pub struct Lines<R> {
    from: R,
    offset: u64,
}

/// Opens a file of the log: an ordinary one, whatever took its name since the
/// folder was read. A link is not followed and a pipe is not waited for.
pub fn open_regular(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not an ordinary file"));
    }
    Ok(file)
}

impl Lines<BufReader<File>> {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Lines::new(BufReader::new(open_regular(path)?)))
    }
}

impl<R: BufRead> Lines<R> {
    pub fn new(from: R) -> Self {
        Lines { from, offset: 0 }
    }
}

impl<R: BufRead> Iterator for Lines<R> {
    type Item = io::Result<Line>;

    fn next(&mut self) -> Option<Self::Item> {
        let offset = self.offset;
        let mut bytes = Vec::new();
        let n = match (&mut self.from).take(crate::MAX_LINE as u64 + 1).read_until(b'\n', &mut bytes) {
            Ok(n) => n,
            Err(e) => return Some(Err(e)),
        };
        if n == 0 {
            return None;
        }
        self.offset += n as u64;
        let mut ended = bytes.last() == Some(&b'\n');
        if ended {
            bytes.pop();
        }
        let too_long = bytes.len() > crate::MAX_LINE;
        if too_long && !ended {
            // Skip the rest without keeping it.
            loop {
                let buf = match self.from.fill_buf() {
                    Ok(b) => b,
                    Err(e) => return Some(Err(e)),
                };
                if buf.is_empty() {
                    break;
                }
                let (used, end) = match buf.iter().position(|&b| b == b'\n') {
                    Some(i) => (i + 1, true),
                    None => (buf.len(), false),
                };
                self.from.consume(used);
                self.offset += used as u64;
                if end {
                    ended = true;
                    break;
                }
            }
        }
        Some(Ok(Line { bytes, ended, too_long, offset }))
    }
}

/// The record of a line, or nothing when it is none.
pub fn record(bytes: &[u8]) -> Option<Record> {
    serde_json::from_slice(bytes).ok()
}

/// The files of a folder that hold lines, by name.
pub fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        // `file_type` does not follow a link.
        if p.extension().is_some_and(|x| x == "jsonl") && e.file_type()?.is_file() {
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}

/// What bears the name of a file of the log and is no ordinary file.
pub fn odd(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if p.extension().is_some_and(|x| x == "jsonl") && !e.file_type()?.is_file() {
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}

#[derive(serde::Deserialize)]
struct Peek {
    class: String,
    seq: u64,
}

/// For each class: the files that hold it, in the order of its first `seq`
/// there, however the lines were cut into files.
pub fn by_class(files: &[PathBuf]) -> io::Result<[Vec<PathBuf>; 4]> {
    let mut found: [Vec<(u64, PathBuf)>; 4] = Default::default();
    for path in files {
        let mut first = [None::<u64>; 4];
        for line in Lines::open(path)? {
            let line = line?;
            if let Ok(p) = serde_json::from_slice::<Peek>(&line.bytes) {
                if let Some(c) = Class::of_name(&p.class) {
                    first[c.index()].get_or_insert(p.seq);
                }
            }
        }
        for (i, f) in first.iter().enumerate() {
            if let Some(seq) = f {
                found[i].push((*seq, path.clone()));
            }
        }
    }
    Ok(found.map(|mut v| {
        v.sort();
        v.into_iter().map(|(_, p)| p).collect()
    }))
}

/// The lines of one class, across its files.
struct Stream {
    class: &'static str,
    files: std::vec::IntoIter<PathBuf>,
    lines: Option<Lines<BufReader<File>>>,
}

impl Stream {
    fn next(&mut self) -> io::Result<Option<(Record, Vec<u8>)>> {
        loop {
            let Some(lines) = &mut self.lines else {
                match self.files.next() {
                    Some(p) => self.lines = Some(Lines::open(&p)?),
                    None => return Ok(None),
                }
                continue;
            };
            match lines.next() {
                None => self.lines = None,
                Some(line) => {
                    let line = line?;
                    if let Some(r) = record(&line.bytes).filter(|r| r.class == self.class) {
                        return Ok(Some((r, line.bytes)));
                    }
                }
            }
        }
    }
}

/// What `koval log` asks for. `since` and `until` are compared as text with
/// `time`, so a date alone works; `until` includes what begins with it.
#[derive(Debug, Default, Clone)]
pub struct Filter {
    pub job: Option<String>,
    pub plugin: Option<String>,
    /// Who did it or to whom it was done.
    pub person: Option<u64>,
    pub event: Option<String>,
    pub result: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
}

impl Filter {
    pub fn takes(&self, r: &Record) -> bool {
        let eq = |want: &Option<String>, have: Option<&str>| want.as_deref().is_none_or(|w| have == Some(w));
        eq(&self.job, r.job.as_deref())
            && eq(&self.plugin, r.plugin.as_deref())
            && eq(&self.event, Some(&r.event))
            && eq(&self.result, r.result.as_deref())
            && self.person.is_none_or(|p| r.person == Some(p) || r.target == Some(p))
            && self.since.as_deref().is_none_or(|s| r.time.as_str() >= s)
            && self.until.as_deref().is_none_or(|u| r.time.as_str() <= u || r.time.starts_with(u))
    }
}

/// Calls `take` for each matching line, oldest first; inside a class always in
/// the order of `seq`, also when the clock went back. `take` returns false to
/// stop. Reading does not check the chains: that is [`crate::check`].
pub fn query(dir: &Path, filter: &Filter, mut take: impl FnMut(&Record, &[u8]) -> bool) -> io::Result<()> {
    let mut streams = Vec::new();
    for (files, class) in by_class(&files(dir)?)?.into_iter().zip(Class::ALL) {
        streams.push(Stream { class: class.name(), files: files.into_iter(), lines: None });
    }
    let mut heads = Vec::new();
    for s in &mut streams {
        heads.push(s.next()?);
    }
    loop {
        let oldest = (0..heads.len()).filter(|&i| heads[i].is_some()).min_by(|&a, &b| {
            let t = |i: usize| heads[i].as_ref().map(|h| h.0.time.as_str());
            t(a).cmp(&t(b)).then(a.cmp(&b))
        });
        let Some(i) = oldest else { return Ok(()) };
        let next = streams[i].next()?;
        if let Some((r, bytes)) = std::mem::replace(&mut heads[i], next) {
            if filter.takes(&r) && !take(&r, &bytes) {
                return Ok(());
            }
        }
    }
}

/// A line for `--json` and the API: strangers' words only when asked for,
/// otherwise their number as `foreign_left_out`. Unknown fields stay.
pub fn shown(bytes: &[u8], with_foreign: bool) -> Option<Value> {
    let mut v: Value = serde_json::from_slice(bytes).ok()?;
    let o = v.as_object_mut()?;
    if !with_foreign {
        if let Some(f) = o.remove("foreign") {
            o.insert("foreign_left_out".into(), f.as_object().map_or(1, |f| f.len()).into());
        }
    }
    Some(v)
}
