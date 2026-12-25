//! Unpacking a build result. The archive is read here, entry by entry, so
//! that only regular files, directories and links between files of one
//! directory (library names) are ever created, all with safe relative names;
//! `gzip` only decompresses.

use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang::{self, Text};
use koval_client::text;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

const BLOCK: usize = 512;
/// Largest long-name or pax record read into memory.
const MAX_RECORD: u64 = 64 * 1024;
/// Name and link records in a row before an entry.
const MAX_RECORDS_IN_A_ROW: u32 = 4;
/// Links followed from a link to its file, as the server allows.
const MAX_LINK_HOPS: usize = 8;
/// Padding accepted after the end of the archive.
const MAX_TRAILING: u64 = 1 << 20;
/// Default limits; a build in the server's VM returns at most 512 MiB.
pub const MAX_SIZE_MIB: u64 = 2048;
pub const MAX_ENTRIES: u64 = 200_000;

/// What unpacking may create at most.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub size_mib: u64,
    pub entries: u64,
}

fn refused(what: impl Into<Text>) -> KovalError {
    KovalError::new(ErrorCode::LocalIo, text!("archive not unpacked: {what}", what = what.into()))
        .with_hint(text!("Nothing of the archive was kept unpacked."))
}

fn broken(e: std::io::Error) -> KovalError {
    refused(text!("it cannot be read ({e})", e = lang::io(&e)))
}

/// Unpacks the gzip-compressed tar `archive` into the empty directory `into`.
/// On an error the caller removes `into`.
pub fn extract(archive: &Path, into: &Path, limits: Limits) -> Result<(), KovalError> {
    let file = std::fs::File::open(archive).map_err(broken)?;
    let mut command = Command::new("gzip");
    // Ctrl+C is koval's to answer: the terminal must not stop gzip first.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut gzip = command
        .args(["-dc"])
        .stdin(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot run gzip, which unpacking needs: {e}", e = lang::io(&e))))?;
    let mut out = gzip.stdout.take().expect("piped");
    let read = read_tar(&mut out, into, limits);
    // The rest must be read, or gzip cannot finish and report a damaged file.
    let drained = if read.is_ok() { std::io::copy(&mut (&mut out).take(MAX_TRAILING + 1), &mut std::io::sink()) } else { Ok(0) };
    drop(out);
    let status = gzip.wait().map_err(broken)?;
    read?;
    if drained.map_err(broken)? > MAX_TRAILING {
        return Err(refused(text!("there is data after its end")));
    }
    if !status.success() {
        return Err(refused(text!("the compressed data is damaged")));
    }
    Ok(())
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
    u64::from_str_radix(text, 8).ok()
}

fn until_nul(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]
}

fn checksum_matches(h: &[u8; BLOCK]) -> bool {
    let sum: u64 = h.iter().enumerate().map(|(i, b)| u64::from(if (148..156).contains(&i) { b' ' } else { *b })).sum();
    number(&h[148..156]) == Some(sum)
}

/// The path of an entry below the target directory.
fn safe_path(name: &[u8]) -> Result<PathBuf, KovalError> {
    let text = std::str::from_utf8(name).map_err(|_| refused(text!("a name is not UTF-8")))?;
    let shown = koval_client::text::one_line(text);
    if text.starts_with('/') {
        return Err(refused(text!("'{shown}' is an absolute path", shown)));
    }
    let mut path = PathBuf::new();
    for c in Path::new(text).components() {
        match c {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return Err(refused(text!("'{shown}' leaves the target directory", shown))),
        }
    }
    Ok(path)
}

/// Reads the data of an entry and its padding into `sink`.
fn copy_data(tar: &mut impl Read, size: u64, sink: &mut impl Write) -> Result<(), KovalError> {
    let padded = size.checked_add(BLOCK as u64 - 1).ok_or_else(|| refused(text!("an entry is too large")))? / BLOCK as u64 * BLOCK as u64;
    let copied = std::io::copy(&mut tar.by_ref().take(size), sink).map_err(broken)?;
    let skipped = std::io::copy(&mut tar.by_ref().take(padded - size), &mut std::io::sink()).map_err(broken)?;
    if copied != size || skipped != padded - size {
        return Err(refused(text!("it is cut short")));
    }
    Ok(())
}

fn record(tar: &mut impl Read, size: u64) -> Result<Vec<u8>, KovalError> {
    if size > MAX_RECORD {
        return Err(refused(text!("a name record is too large")));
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
fn pax(data: &[u8], next: &mut Extended) -> Result<(), KovalError> {
    let bad = || refused(text!("a pax header is malformed"));
    let mut rest = data;
    while !rest.is_empty() {
        let space = rest.iter().position(|c| *c == b' ').ok_or_else(bad)?;
        let len: usize = std::str::from_utf8(&rest[..space]).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
        if len <= space + 1 || len > rest.len() || rest[len - 1] != b'\n' {
            return Err(bad());
        }
        let pair = &rest[space + 1..len - 1];
        let eq = pair.iter().position(|c| *c == b'=').ok_or_else(bad)?;
        match &pair[..eq] {
            b"path" => next.name = Some(pair[eq + 1..].to_vec()),
            b"linkpath" => next.link = Some(pair[eq + 1..].to_vec()),
            b"size" => next.size = Some(std::str::from_utf8(&pair[eq + 1..]).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?),
            _ => {}
        }
        rest = &rest[len..];
    }
    Ok(())
}

/// The links of an archive (path to target name) and the directories that
/// entries are below.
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

/// Makes the links, after every file: nothing is ever written through one.
/// A link must end, directly or through other links of the archive, at a
/// regular file of the same archive in its own directory.
fn make_links(seen: &Seen, into: &Path) -> Result<(), KovalError> {
    let shown = |p: &Path| koval_client::text::one_line(&p.to_string_lossy());
    for (path, target) in &seen.links {
        if seen.parents.contains(path) {
            return Err(refused(text!("an entry's path passes through the link '{path}'", path = shown(path))));
        }
        let mut at = path.with_file_name(target);
        let mut passed = BTreeSet::from([path.clone()]);
        while let Some(next) = seen.links.get(&at) {
            if !passed.insert(at.clone()) {
                return Err(refused(text!("the link '{path}' is part of a cycle", path = shown(path))));
            }
            if passed.len() > MAX_LINK_HOPS + 1 {
                return Err(refused(text!("the link '{path}' goes through more than {limit} other links", path = shown(path), limit = MAX_LINK_HOPS)));
            }
            at = at.with_file_name(next);
        }
        if !seen.files.contains(&at) {
            return Err(refused(text!("the link '{path}' does not end at a file of the archive", path = shown(path))));
        }
    }
    for (path, target) in &seen.links {
        crate::interrupt::checkpoint();
        let _entry = crate::interrupt::hold();
        let full = into.join(path);
        let io = |e: std::io::Error| refused(text!("'{path}' cannot be written ({e})", path = shown(path), e = lang::io(&e)));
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

fn read_tar(tar: &mut impl Read, into: &Path, limits: Limits) -> Result<(), KovalError> {
    let mut next = Extended::default();
    let mut seen = Seen::default();
    let (mut records, mut entries, mut total) = (0, 0u64, 0u64);
    loop {
        // Ctrl+C removes the directory between entries, not inside one.
        crate::interrupt::checkpoint();
        let _entry = crate::interrupt::hold();
        let mut h = [0u8; BLOCK];
        // An archive ends with zero blocks; without them it is cut short.
        tar.read_exact(&mut h).map_err(broken)?;
        if h.iter().all(|b| *b == 0) {
            drop(_entry);
            return make_links(&seen, into);
        }
        if !checksum_matches(&h) {
            return Err(refused(text!("a header has a wrong checksum")));
        }
        let mut size = number(&h[124..136]).ok_or_else(|| refused(text!("a header has a bad size")))?;
        if matches!(h[156], b'L' | b'K' | b'x') {
            records += 1;
            if records > MAX_RECORDS_IN_A_ROW {
                return Err(refused(text!("it has too many name records in a row")));
            }
            let data = record(tar, size)?;
            match h[156] {
                b'L' => next.name = Some(until_nul(&data).to_vec()),
                b'K' => next.link = Some(until_nul(&data).to_vec()),
                _ => pax(&data, &mut next)?,
            }
            continue;
        }
        records = 0;
        let extended = std::mem::take(&mut next);
        size = extended.size.unwrap_or(size);
        let name = extended.name.unwrap_or_else(|| {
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
            return Err(refused(text!("it has more than {entries} entries", entries = limits.entries)).with_hint(text!("Raise the limit with --max-entries N --force (the archive is already downloaded).")));
        }
        let shown = koval_client::text::one_line(&String::from_utf8_lossy(&name));
        let what = match kind {
            b'0' | 0 | b'2' | b'5' => None,
            b'1' => Some(text!("a hard link")),
            _ => Some(text!("neither a file nor a directory")),
        };
        if let Some(what) = what {
            return Err(refused(text!("'{shown}' is {what}", shown, what)));
        }
        // Data of a directory or link would be written nowhere and counted nowhere.
        if matches!(kind, b'2' | b'5') && size != 0 {
            return Err(refused(text!("'{shown}' is a directory or link with data", shown)));
        }
        let path = safe_path(&name)?;
        let full = into.join(&path);
        let io = |e: std::io::Error| refused(text!("'{shown}' cannot be written ({e})", shown, e = lang::io(&e)));
        seen.below(&path);
        if kind == b'5' {
            std::fs::create_dir_all(&full).map_err(io)?;
            continue;
        }
        if path.as_os_str().is_empty() || name.ends_with(b"/") {
            return Err(refused(text!("'{shown}' is not a file name", shown)));
        }
        if kind == b'2' {
            let target = extended.link.unwrap_or_else(|| until_nul(&h[157..257]).to_vec());
            let target = std::str::from_utf8(&target).map_err(|_| refused(text!("a link target is not UTF-8")))?;
            if target.is_empty() || target.contains('/') || target == "." || target == ".." {
                let to = koval_client::text::one_line(target);
                return Err(refused(text!("the link '{shown}' points to '{to}', not to a file name in its directory", shown, to)));
            }
            if seen.links.insert(path, target.to_string()).is_some() {
                return Err(refused(text!("'{shown}' is named twice", shown)));
            }
            continue;
        }
        total = total.saturating_add(size);
        if total > limits.size_mib.saturating_mul(1 << 20) {
            return Err(refused(text!("its files are larger than {size_mib} MiB in total", size_mib = limits.size_mib)).with_hint(text!("Raise the limit with --max-size MIB --force (the archive is already downloaded).")));
        }
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        seen.files.insert(path);
        let mode = number(&h[100..108]).ok_or_else(|| refused(text!("a header has a bad mode")))?;
        let mut options = std::fs::OpenOptions::new();
        // create_new: a second entry of the same name is refused.
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // Of the archive's permissions only "executable" is taken over.
            options.mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 });
        }
        let mut file = options.open(&full).map_err(io)?;
        copy_data(tar, size, &mut file)?;
    }
}
