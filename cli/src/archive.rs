//! Unpacking a build result. The archive is read here, entry by entry, so
//! that nothing but regular files and directories with safe relative names is
//! ever created; `gzip` only decompresses.

use koval_core::error::{ErrorCode, KovalError};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

const BLOCK: usize = 512;
/// Largest long-name or pax record read into memory.
const MAX_RECORD: u64 = 64 * 1024;

fn refused(what: impl std::fmt::Display) -> KovalError {
    KovalError::new(ErrorCode::LocalIo, format!("archive not unpacked: {what}")).with_hint("Nothing of the archive was kept unpacked.")
}

fn broken(e: std::io::Error) -> KovalError {
    refused(format!("it cannot be read ({e})"))
}

/// Unpacks the gzip-compressed tar `archive` into the empty directory `into`.
/// On an error the caller removes `into`.
pub fn extract(archive: &Path, into: &Path) -> Result<(), KovalError> {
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
        .map_err(|e| KovalError::new(ErrorCode::LocalIo, format!("cannot run gzip, which unpacking needs: {e}")))?;
    let mut out = gzip.stdout.take().expect("piped");
    let read = read_tar(&mut out, into);
    // The rest must be read, or gzip cannot finish and report a damaged file.
    let drained = if read.is_ok() { std::io::copy(&mut out, &mut std::io::sink()).map(|_| ()) } else { Ok(()) };
    drop(out);
    let status = gzip.wait().map_err(broken)?;
    read?;
    drained.map_err(broken)?;
    if !status.success() {
        return Err(refused("the compressed data is damaged"));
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
    let text = std::str::from_utf8(name).map_err(|_| refused("a name is not UTF-8"))?;
    let shown = koval_core::text::one_line(text);
    if text.starts_with('/') {
        return Err(refused(format!("'{shown}' is an absolute path")));
    }
    let mut path = PathBuf::new();
    for c in Path::new(text).components() {
        match c {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return Err(refused(format!("'{shown}' leaves the target directory"))),
        }
    }
    Ok(path)
}

/// Reads the data of an entry and its padding into `sink`.
fn copy_data(tar: &mut impl Read, size: u64, sink: &mut impl Write) -> Result<(), KovalError> {
    let padded = size.checked_add(BLOCK as u64 - 1).ok_or_else(|| refused("an entry is too large"))? / BLOCK as u64 * BLOCK as u64;
    let copied = std::io::copy(&mut tar.by_ref().take(size), sink).map_err(broken)?;
    let skipped = std::io::copy(&mut tar.by_ref().take(padded - size), &mut std::io::sink()).map_err(broken)?;
    if copied != size || skipped != padded - size {
        return Err(refused("it is cut short"));
    }
    Ok(())
}

fn record(tar: &mut impl Read, size: u64) -> Result<Vec<u8>, KovalError> {
    if size > MAX_RECORD {
        return Err(refused("a name record is too large"));
    }
    let mut data = Vec::new();
    copy_data(tar, size, &mut data)?;
    Ok(data)
}

/// The `path` and `size` records of a pax extended header.
fn pax(data: &[u8], name: &mut Option<Vec<u8>>, size: &mut Option<u64>) -> Result<(), KovalError> {
    let bad = || refused("a pax header is malformed");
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
            b"path" => *name = Some(pair[eq + 1..].to_vec()),
            b"size" => *size = Some(std::str::from_utf8(&pair[eq + 1..]).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?),
            _ => {}
        }
        rest = &rest[len..];
    }
    Ok(())
}

fn read_tar(tar: &mut impl Read, into: &Path) -> Result<(), KovalError> {
    let (mut long_name, mut pax_size) = (None, None);
    loop {
        // Ctrl+C removes the directory between entries, not inside one.
        crate::interrupt::checkpoint();
        let _entry = crate::interrupt::hold();
        let mut h = [0u8; BLOCK];
        // An archive ends with zero blocks; without them it is cut short.
        tar.read_exact(&mut h).map_err(broken)?;
        if h.iter().all(|b| *b == 0) {
            return Ok(());
        }
        if !checksum_matches(&h) {
            return Err(refused("a header has a wrong checksum"));
        }
        let mut size = number(&h[124..136]).ok_or_else(|| refused("a header has a bad size"))?;
        match h[156] {
            b'L' => {
                let data = record(tar, size)?;
                long_name = Some(until_nul(&data).to_vec());
                continue;
            }
            b'x' => {
                let data = record(tar, size)?;
                pax(&data, &mut long_name, &mut pax_size)?;
                continue;
            }
            _ => {}
        }
        size = pax_size.take().unwrap_or(size);
        let name = long_name.take().unwrap_or_else(|| {
            let (name, prefix) = (until_nul(&h[..100]), until_nul(&h[345..500]));
            if &h[257..263] == b"ustar\0" && !prefix.is_empty() {
                [prefix, b"/", name].concat()
            } else {
                name.to_vec()
            }
        });
        let kind = h[156];
        let shown = koval_core::text::one_line(&String::from_utf8_lossy(&name));
        let what = match kind {
            b'0' | 0 | b'5' => None,
            b'1' => Some("a hard link"),
            b'2' | b'K' => Some("a symbolic link"),
            _ => Some("neither a file nor a directory"),
        };
        if let Some(what) = what {
            return Err(refused(format!("'{shown}' is {what}")));
        }
        let path = safe_path(&name)?;
        let full = into.join(&path);
        let io = |e: std::io::Error| refused(format!("'{shown}' cannot be written ({e})"));
        if kind == b'5' {
            std::fs::create_dir_all(&full).map_err(io)?;
            copy_data(tar, size, &mut std::io::sink())?;
            continue;
        }
        if path.as_os_str().is_empty() || name.ends_with(b"/") {
            return Err(refused(format!("'{shown}' is not a file name")));
        }
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mode = number(&h[100..108]).ok_or_else(|| refused("a header has a bad mode"))?;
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
