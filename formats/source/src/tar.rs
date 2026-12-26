//! Unpacking a tar archive of a stranger. It is read here, entry by entry, so
//! that only regular files, directories and symbolic links that [`Links`]
//! permits are ever created, all with safe relative names.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const BLOCK: usize = 512;
/// Largest long-name or pax record read into memory.
const MAX_RECORD: u64 = 64 * 1024;
/// Keys of pax headers by which other programs give an entry another name,
/// size or content than its header says (sparse files; libarchive 3.7.7,
/// `pax_attribute`). An archive must be the same for everyone who looks at it.
const LAYOUT: [&[u8]; 3] = [b"GNU.sparse", b"SCHILY.realsize", b"SUN.holesdata"];
/// Name and link records in a row before an entry.
const MAX_RECORDS_IN_A_ROW: usize = 4;
/// Links followed from a link to its file, as the server allows.
pub const MAX_LINK_HOPS: usize = 8;
/// Zeros accepted after the end of the archive.
const MAX_TRAILING: u64 = 1 << 20;

/// What unpacking may create at most.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// All files together, with the records that carry long names.
    pub bytes: u64,
    pub entries: u64,
}

/// Which symbolic links an archive may hold. They are made last, so nothing
/// is ever written through one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Links {
    /// To a file of the same directory (library names).
    SameDirectory,
    /// To any relative path that stays inside the archive, also one that does
    /// not exist (trees of sources have such links). `..` may only stand at the
    /// beginning: behind a name it could lead out through another link. Who
    /// moves a part of the tree elsewhere changes what `..` means.
    Inside,
}

/// Why an archive was not unpacked. Names are as the archive has them.
#[derive(Debug)]
pub enum Refused {
    Unreadable(std::io::Error),
    NameNotUtf8,
    AbsolutePath { name: String },
    Leaves { name: String },
    EntryTooLarge,
    CutShort,
    RecordTooLarge,
    BadPax,
    /// A key of [`LAYOUT`].
    Layout { key: String },
    NamedByTwoRecords,
    AfterEnd,
    BadChecksum,
    BadSize,
    BadMode,
    TooManyRecords,
    TooManyEntries { entries: u64 },
    TooLarge { bytes: u64 },
    HardLink { name: String },
    NeitherFileNorDirectory { name: String },
    Data { name: String },
    NotAFileName { name: String },
    LinkNotUtf8,
    LinkTarget { name: String, to: String },
    NamedTwice { name: String },
    ThroughLink { name: String },
    LinkCycle { name: String },
    LinkHops { name: String },
    LinkWithoutFile { name: String },
    CannotWrite { name: String, error: std::io::Error },
}

/// For one line of a message.
fn one_line(s: &str) -> String {
    s.chars().take(300).map(|c| if koval_lang::plain::invisible(c) { '?' } else { c }).collect()
}

/// In English, for the server; `koval` has its own texts.
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        use Refused::*;
        let n = |s: &String| one_line(s);
        match self {
            Unreadable(e) => write!(f, "it cannot be read ({e})"),
            NameNotUtf8 => f.write_str("a name is not UTF-8"),
            AbsolutePath { name } => write!(f, "'{}' is an absolute path", n(name)),
            Leaves { name } => write!(f, "'{}' leaves the target directory", n(name)),
            EntryTooLarge => f.write_str("an entry is too large"),
            CutShort => f.write_str("it is cut short"),
            RecordTooLarge => f.write_str("a name record is too large"),
            BadPax => f.write_str("a pax header is malformed"),
            Layout { key } => write!(f, "it holds a sparse file ('{}'), which programs unpack differently", n(key)),
            NamedByTwoRecords => f.write_str("an entry has two records for its name"),
            AfterEnd => f.write_str("there is data after its end"),
            BadChecksum => f.write_str("a header has a wrong checksum"),
            BadSize => f.write_str("a header has a bad size"),
            BadMode => f.write_str("a header has a bad mode"),
            TooManyRecords => f.write_str("it has too many name records in a row"),
            TooManyEntries { entries } => write!(f, "it has more than {entries} entries"),
            TooLarge { bytes } => write!(f, "its files are larger than {} MiB in total", bytes >> 20),
            HardLink { name } => write!(f, "'{}' is a hard link", n(name)),
            NeitherFileNorDirectory { name } => write!(f, "'{}' is neither a file nor a directory", n(name)),
            Data { name } => write!(f, "'{}' is a directory or link with data", n(name)),
            NotAFileName { name } => write!(f, "'{}' is not a file name", n(name)),
            LinkNotUtf8 => f.write_str("a link target is not UTF-8"),
            LinkTarget { name, to } => write!(f, "the link '{}' points to '{}', which is not permitted", n(name), n(to)),
            NamedTwice { name } => write!(f, "'{}' is named twice", n(name)),
            ThroughLink { name } => write!(f, "an entry's path passes through the link '{}'", n(name)),
            LinkCycle { name } => write!(f, "the link '{}' is part of a cycle", n(name)),
            LinkHops { name } => write!(f, "the link '{}' goes through more than {MAX_LINK_HOPS} other links", n(name)),
            LinkWithoutFile { name } => write!(f, "the link '{}' does not end at a file of the archive", n(name)),
            CannotWrite { name, error } => write!(f, "'{}' cannot be written ({error})", n(name)),
        }
    }
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A numeric header field: octal, or base-256 when the first bit is set.
fn number(field: &[u8]) -> Option<u64> {
    if field.first()? & 0x80 != 0 {
        return field.iter().enumerate().try_fold(0u64, |n, (i, b)| {
            let b = if i == 0 { b & 0x7f } else { *b };
            n.checked_mul(256)?.checked_add(b.into())
        });
    }
    let text = std::str::from_utf8(field).ok()?.trim_matches(|c| c == ' ' || c == '\0');
    if text.is_empty() {
        return Some(0);
    }
    // No sign: other readers do not know one.
    text.bytes().all(|b| b.is_ascii_digit()).then(|| u64::from_str_radix(text, 8).ok())?
}

fn until_nul(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]
}

fn checksum_matches(h: &[u8; BLOCK]) -> bool {
    let sum: u64 = h.iter().enumerate().map(|(i, b)| u64::from(if (148..156).contains(&i) { b' ' } else { *b })).sum();
    number(&h[148..156]) == Some(sum)
}

/// The path of an entry below the target directory.
fn safe_path(name: &[u8]) -> Result<PathBuf, Refused> {
    let text = std::str::from_utf8(name).map_err(|_| Refused::NameNotUtf8)?;
    if text.starts_with('/') {
        return Err(Refused::AbsolutePath { name: text.to_string() });
    }
    let mut path = PathBuf::new();
    for c in Path::new(text).components() {
        match c {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return Err(Refused::Leaves { name: text.to_string() }),
        }
    }
    Ok(path)
}

/// Reads the data of an entry and its padding into `sink`.
fn copy_data(tar: &mut impl Read, size: u64, sink: &mut impl Write) -> Result<(), Refused> {
    let padded = size.checked_add(BLOCK as u64 - 1).ok_or(Refused::EntryTooLarge)? / BLOCK as u64 * BLOCK as u64;
    let copied = std::io::copy(&mut tar.by_ref().take(size), sink).map_err(Refused::Unreadable)?;
    let skipped = std::io::copy(&mut tar.by_ref().take(padded - size), &mut std::io::sink()).map_err(Refused::Unreadable)?;
    if copied != size || skipped != padded - size {
        return Err(Refused::CutShort);
    }
    Ok(())
}

fn record(tar: &mut impl Read, size: u64) -> Result<Vec<u8>, Refused> {
    if size > MAX_RECORD {
        return Err(Refused::RecordTooLarge);
    }
    let mut data = Vec::new();
    copy_data(tar, size, &mut data)?;
    Ok(data)
}

/// What the records before an entry say about it.
#[derive(Default)]
struct Extended {
    name: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
}

/// The `path`, `linkpath` and `size` records of a pax extended header.
fn pax(data: &[u8], next: &mut Extended) -> Result<(), Refused> {
    let bad = || Refused::BadPax;
    let mut rest = data;
    while !rest.is_empty() {
        let space = rest.iter().position(|c| *c == b' ').ok_or_else(bad)?;
        let len: usize = std::str::from_utf8(&rest[..space]).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
        if len <= space + 1 || len > rest.len() || rest[len - 1] != b'\n' {
            return Err(bad());
        }
        let pair = &rest[space + 1..len - 1];
        let eq = pair.iter().position(|c| *c == b'=').ok_or_else(bad)?;
        let (key, value) = (&pair[..eq], &pair[eq + 1..]);
        if LAYOUT.iter().any(|l| key.starts_with(l)) {
            return Err(Refused::Layout { key: String::from_utf8_lossy(key).into_owned() });
        }
        // An empty value takes back what was said before; a repeated key too.
        let once = |had: bool| if had || value.is_empty() { Err(bad()) } else { Ok(()) };
        match key {
            b"path" => {
                once(next.name.is_some())?;
                next.name = Some(value.to_vec());
            }
            b"linkpath" => {
                once(next.link.is_some())?;
                next.link = Some(value.to_vec());
            }
            b"size" => {
                once(next.size.is_some() || !value.iter().all(u8::is_ascii_digit))?;
                next.size = Some(std::str::from_utf8(value).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?);
            }
            _ => {}
        }
        rest = &rest[len..];
    }
    Ok(())
}

/// The links of an archive (path to target) and the directories that entries
/// are below.
#[derive(Default)]
struct Seen {
    files: BTreeSet<PathBuf>,
    links: BTreeMap<PathBuf, String>,
    parents: BTreeSet<PathBuf>,
}

impl Seen {
    fn below(&mut self, path: &Path) {
        self.parents.extend(path.ancestors().skip(1).map(Path::to_path_buf));
    }
}

/// Whether a link at `path` with this target stays inside the tree that `path`
/// is relative to ([`Links::Inside`]).
pub fn stays_inside(path: &Path, target: &str) -> bool {
    target_ok(path, target, Links::Inside)
}

/// Whether the text of a link's target is permitted for the link at `path`.
fn target_ok(path: &Path, target: &str, links: Links) -> bool {
    match links {
        Links::SameDirectory => !(target.is_empty() || target.contains('/') || target == "." || target == ".."),
        Links::Inside => {
            let (mut depth, mut named) = (path.components().count() - 1, false);
            !target.is_empty()
                && !target.contains('\0')
                && Path::new(target).components().all(|c| match c {
                    Component::Normal(_) => {
                        named = true;
                        true
                    }
                    Component::CurDir => true,
                    Component::ParentDir if depth > 0 && !named => {
                        depth -= 1;
                        true
                    }
                    _ => false,
                })
        }
    }
}

/// Makes the links, after every file. With [`Links::SameDirectory`] a link
/// must end, directly or through other links of the archive, at a regular file
/// of the same archive.
fn make_links<H>(seen: &Seen, into: &Path, links: Links, step: &impl Fn() -> H) -> Result<(), Refused> {
    for (path, target) in &seen.links {
        let name = || shown(path);
        if seen.parents.contains(path) {
            return Err(Refused::ThroughLink { name: name() });
        }
        if links == Links::Inside {
            continue;
        }
        let mut at = path.with_file_name(target);
        let mut passed = BTreeSet::from([path.clone()]);
        while let Some(next) = seen.links.get(&at) {
            if !passed.insert(at.clone()) {
                return Err(Refused::LinkCycle { name: name() });
            }
            if passed.len() > MAX_LINK_HOPS + 1 {
                return Err(Refused::LinkHops { name: name() });
            }
            at = at.with_file_name(next);
        }
        if !seen.files.contains(&at) {
            return Err(Refused::LinkWithoutFile { name: name() });
        }
    }
    for (path, target) in &seen.links {
        let _entry = step();
        let full = into.join(path);
        let io = |error: std::io::Error| Refused::CannotWrite { name: shown(path), error };
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        // Fails when a file or directory has the name.
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &full).map_err(io)?;
        #[cfg(not(unix))]
        return Err(io(std::io::Error::other(format!("links to '{target}' need a Unix system"))));
    }
    Ok(())
}

/// Reads on after the end mark: only zeros may follow, so that nobody finds
/// more in the archive than was unpacked.
fn end(tar: &mut impl Read) -> Result<(), Refused> {
    let (mut chunk, mut all) = ([0u8; 8192], 0u64);
    loop {
        let n = match tar.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Refused::Unreadable(e)),
        };
        all += n as u64;
        if all > MAX_TRAILING || chunk[..n].iter().any(|b| *b != 0) {
            return Err(Refused::AfterEnd);
        }
    }
}

/// Unpacks `tar`, read to its end, into the empty directory `into`. On an error the caller removes `into`. `step` is called before each
/// entry; what it returns is dropped when the entry is complete.
pub fn unpack<H>(tar: &mut impl Read, into: &Path, limits: Limits, links: Links, step: impl Fn() -> H) -> Result<(), Refused> {
    let mut next = Extended::default();
    let mut seen = Seen::default();
    let (mut entries, mut total) = (0u64, 0u64);
    // The kinds of the records before the next entry.
    let mut records: Vec<u8> = Vec::new();
    loop {
        let entry = step();
        let mut h = [0u8; BLOCK];
        // An archive ends with zero blocks; without them it is cut short.
        tar.read_exact(&mut h).map_err(Refused::Unreadable)?;
        if h.iter().all(|b| *b == 0) {
            drop(entry);
            end(tar)?;
            return make_links(&seen, into, links, &step);
        }
        if !checksum_matches(&h) {
            return Err(Refused::BadChecksum);
        }
        let mut size = number(&h[124..136]).ok_or(Refused::BadSize)?;
        if matches!(h[156], b'L' | b'K' | b'x' | b'g') {
            // Which of two records counts is not the same for every program.
            let names = |k: &u8| matches!(k, b'L' | b'K' | b'x');
            if names(&h[156]) && records.iter().any(|k| *k == h[156] || (names(k) && (*k == b'x' || h[156] == b'x'))) {
                return Err(Refused::NamedByTwoRecords);
            }
            records.push(h[156]);
            if records.len() > MAX_RECORDS_IN_A_ROW {
                return Err(Refused::TooManyRecords);
            }
            total = total.saturating_add(size);
            if total > limits.bytes {
                return Err(Refused::TooLarge { bytes: limits.bytes });
            }
            let data = record(tar, size)?;
            match h[156] {
                b'L' => next.name = Some(until_nul(&data).to_vec()),
                b'K' => next.link = Some(until_nul(&data).to_vec()),
                // For the whole archive: `git archive` puts the commit there.
                // One that would name or measure every entry is refused.
                b'g' => {
                    let mut all = Extended::default();
                    pax(&data, &mut all)?;
                    if all.name.is_some() || all.link.is_some() || all.size.is_some() {
                        return Err(Refused::BadPax);
                    }
                }
                _ => pax(&data, &mut next)?,
            }
            continue;
        }
        records.clear();
        let extended = std::mem::take(&mut next);
        size = extended.size.unwrap_or(size);
        let raw_name = extended.name.unwrap_or_else(|| {
            let (name, prefix) = (until_nul(&h[..100]), until_nul(&h[345..500]));
            if &h[257..263] == b"ustar\0" && !prefix.is_empty() {
                [prefix, b"/", name].concat()
            } else {
                name.to_vec()
            }
        });
        let kind = h[156];
        entries += 1;
        if entries > limits.entries {
            return Err(Refused::TooManyEntries { entries: limits.entries });
        }
        let name = || String::from_utf8_lossy(&raw_name).into_owned();
        match kind {
            b'0' | 0 | b'2' | b'5' => {}
            b'1' => return Err(Refused::HardLink { name: name() }),
            _ => return Err(Refused::NeitherFileNorDirectory { name: name() }),
        }
        // Data of a directory or link would be written nowhere and counted nowhere.
        if matches!(kind, b'2' | b'5') && size != 0 {
            return Err(Refused::Data { name: name() });
        }
        let path = safe_path(&raw_name)?;
        let full = into.join(&path);
        let io = |error: std::io::Error| Refused::CannotWrite { name: name(), error };
        seen.below(&path);
        if kind == b'5' {
            std::fs::create_dir_all(&full).map_err(io)?;
            continue;
        }
        if path.as_os_str().is_empty() || raw_name.ends_with(b"/") {
            return Err(Refused::NotAFileName { name: name() });
        }
        if kind == b'2' {
            let target = extended.link.unwrap_or_else(|| until_nul(&h[157..257]).to_vec());
            let target = std::str::from_utf8(&target).map_err(|_| Refused::LinkNotUtf8)?;
            if !target_ok(&path, target, links) {
                return Err(Refused::LinkTarget { name: name(), to: target.to_string() });
            }
            if seen.links.insert(path, target.to_string()).is_some() {
                return Err(Refused::NamedTwice { name: name() });
            }
            continue;
        }
        total = total.saturating_add(size);
        if total > limits.bytes {
            return Err(Refused::TooLarge { bytes: limits.bytes });
        }
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        seen.files.insert(path);
        let mode = number(&h[100..108]).ok_or(Refused::BadMode)?;
        let mut options = std::fs::OpenOptions::new();
        // create_new: a second entry of the same name is refused.
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // Of the archive's permissions only "executable" is taken over.
            options.mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = mode;
        let mut file = options.open(&full).map_err(io)?;
        copy_data(tar, size, &mut file)?;
        drop(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One ustar entry.
    fn entry(name: &str, kind: u8, link: &str, data: &[u8]) -> Vec<u8> {
        let mut h = vec![0u8; BLOCK];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000644");
        h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        h[156] = kind;
        h[157..157 + link.len()].copy_from_slice(link.as_bytes());
        h[257..263].copy_from_slice(b"ustar\0");
        h[148..156].fill(b' ');
        let sum: u64 = h.iter().map(|b| u64::from(*b)).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        h.extend_from_slice(data);
        h.resize(h.len().div_ceil(BLOCK) * BLOCK, 0);
        h
    }

    fn read(parts: &[Vec<u8>], links: Links) -> (PathBuf, Result<(), Refused>) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let into = std::env::temp_dir().join(format!("koval_tar_{}_{n}", std::process::id()));
        std::fs::create_dir_all(&into).unwrap();
        let mut all = parts.concat();
        all.extend([0; 2 * BLOCK]);
        let r = unpack(&mut &all[..], &into, Limits { bytes: 1000, entries: 10 }, links, || ());
        (into, r)
    }

    #[test]
    fn a_global_header_is_passed_over_only_when_it_names_no_entry() {
        let comment = b"52 comment=0123456789abcdef0123456789abcdef01234567\n";
        let (d, r) = read(&[entry("pax_global_header", b'g', "", comment), entry("p/a", b'0', "", b"x")], Links::Inside);
        r.unwrap();
        assert_eq!(std::fs::read(d.join("p/a")).unwrap(), b"x");
        for bad in [&b"12 path=a/b\n"[..], b"14 linkpath=a\n", b"10 size=1\n"] {
            let (_, r) = read(&[entry("g", b'g', "", bad), entry("a", b'0', "", b"x")], Links::Inside);
            assert!(matches!(r, Err(Refused::BadPax)), "{r:?}");
        }
    }

    /// One `x` or `g` record with these keys.
    fn keys(kind: u8, all: &[(&str, &str)]) -> Vec<u8> {
        let mut data = Vec::new();
        for (key, value) in all {
            let body = format!(" {key}={value}\n");
            let mut n = body.len() + 1;
            while n.to_string().len() + body.len() != n {
                n = n.to_string().len() + body.len();
            }
            data.extend(format!("{n}{body}").bytes());
        }
        entry("x", kind, "", &data)
    }

    /// Keys by which other readers give an entry another name, size or content.
    #[test]
    fn an_archive_that_other_readers_unpack_differently_is_refused() {
        for (key, value) in [
            ("GNU.sparse.name", "b"), ("GNU.sparse.size", "1"), ("GNU.sparse.realsize", "1"), ("GNU.sparse.map", "0,1"), ("GNU.sparse.major", "1"),
            ("GNU.sparse", "1"), ("SCHILY.realsize", "1"), ("SUN.holesdata", "1 2"),
        ] {
            for kind in [b'x', b'g'] {
                assert!(read(&[keys(kind, &[(key, value)]), entry("a", b'0', "", b"x")], Links::Inside).1.is_err(), "{key}");
            }
        }
        // What ordinary programs write beside them.
        let usual = [("mtime", "1.5"), ("SCHILY.dev", "1"), ("SCHILY.xattr.user.x", "y"), ("LIBARCHIVE.creationtime", "1"), ("hdrcharset", "BINARY")];
        read(&[keys(b'x', &usual), entry("a", b'0', "", b"x")], Links::Inside).1.unwrap();
    }

    #[test]
    fn an_entry_is_named_once() {
        let (long, path) = (entry("L", b'L', "", b"from-l\0"), keys(b'x', &[("path", "from-x")]));
        for before in [
            vec![long.clone(), path.clone()], vec![path.clone(), long.clone()], vec![long.clone(), long.clone()], vec![path.clone(), path.clone()],
            vec![keys(b'x', &[("path", "a"), ("path", "b")])], vec![keys(b'x', &[("path", "")])], vec![keys(b'x', &[("size", "+1")])],
        ] {
            let all = [before, vec![entry("h", b'0', "", b"x")]].concat();
            assert!(read(&all, Links::Inside).1.is_err());
        }
        // A long name and a long link target belong to one entry.
        let link = [entry("K", b'K', "", b"to\0"), long, entry("h", b'2', "x", b"")];
        let (d, r) = read(&link, Links::Inside);
        r.unwrap();
        assert_eq!(std::fs::read_link(d.join("from-l")).unwrap(), Path::new("to"));
    }

    #[test]
    fn records_count_as_size() {
        let much = keys(b'x', &[("comment", &"c".repeat(600))]);
        let two = [much.clone(), entry("a", b'0', "", b""), much, entry("b", b'0', "", b"")];
        assert!(matches!(read(&two, Links::Inside).1, Err(Refused::TooLarge { .. })));
    }

    #[test]
    fn links_of_a_source_tree_stay_inside() {
        let link = |name: &str, to: &str| entry(name, b'2', to, b"");
        for (name, to) in [("p/a", "b"), ("p/a", "../q/b"), ("p/d/e", "../../p"), ("p/a", "./x/y"), ("a", "missing")] {
            read(&[link(name, to)], Links::Inside).1.unwrap();
        }
        for (name, to) in [("p/a", "/etc/passwd"), ("a", ".."), ("a", "../x"), ("p/a", "../../x"), ("p/a", "b/../../../x"), ("p/a", "l/../x"), ("a", "")] {
            assert!(matches!(read(&[link(name, to)], Links::Inside).1, Err(Refused::LinkTarget { .. })), "{name} {to}");
        }
        assert!(read(&[link("p/a", "../q/b")], Links::SameDirectory).1.is_err());
    }

    #[test]
    fn nothing_is_written_through_a_link() {
        for parts in [
            [entry("d", b'2', "e", b""), entry("d/f", b'0', "", b"x")],
            [entry("d/f", b'0', "", b"x"), entry("d", b'2', "e", b"")],
        ] {
            let r = read(&parts, Links::Inside).1;
            assert!(matches!(r, Err(Refused::ThroughLink { .. })), "{r:?}");
        }
        // A link and a file of one name.
        assert!(read(&[entry("a", b'0', "", b"x"), entry("a", b'2', "b", b"")], Links::Inside).1.is_err());
    }

    #[test]
    fn devices_paths_and_sizes_are_refused() {
        for kind in *b"1346S" {
            assert!(read(&[entry("a", kind, "b", b"")], Links::Inside).1.is_err(), "{kind}");
        }
        for name in ["/a", "../a", "a/../../b"] {
            assert!(read(&[entry(name, b'0', "", b"x")], Links::Inside).1.is_err(), "{name}");
        }
        assert!(matches!(read(&[entry("a", b'0', "", &[0; 1001])], Links::Inside).1, Err(Refused::TooLarge { .. })));
        let many: Vec<Vec<u8>> = (0..11).map(|i| entry(&format!("f{i}"), b'0', "", b"")).collect();
        assert!(matches!(read(&many, Links::Inside).1, Err(Refused::TooManyEntries { entries: 10 })));
    }
}
