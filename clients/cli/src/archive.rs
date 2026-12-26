//! Unpacking a build result: `gzip` decompresses, the strict reader
//! (`koval_source::tar`) creates only regular files, directories and links
//! between files of one directory (library names).

use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang::{self, Text};
use koval_client::text;
use koval_source::tar::{self, Refused, MAX_LINK_HOPS};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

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
    drop(out);
    if read.is_err() {
        gzip.kill().ok();
    }
    let status = gzip.wait().map_err(broken)?;
    read?;
    if !status.success() {
        return Err(refused(text!("the compressed data is damaged")));
    }
    Ok(())
}

/// Ctrl+C removes the directory between entries, not inside one.
fn read_tar(out: &mut impl Read, into: &Path, limits: Limits) -> Result<(), KovalError> {
    let step = || {
        crate::interrupt::checkpoint();
        crate::interrupt::hold()
    };
    let bytes = limits.size_mib.saturating_mul(1 << 20);
    tar::unpack(out, into, tar::Limits { bytes, entries: limits.entries }, tar::Links::SameDirectory, step).map_err(|r| said(r, limits))
}

/// The reason in the person's language.
fn said(r: Refused, limits: Limits) -> KovalError {
    let line = |s: &str| text::one_line(s);
    match r {
        Refused::Unreadable(e) => broken(e),
        Refused::NameNotUtf8 => refused(text!("a name is not UTF-8")),
        Refused::AbsolutePath { name } => refused(text!("'{shown}' is an absolute path", shown = line(&name))),
        Refused::Leaves { name } => refused(text!("'{shown}' leaves the target directory", shown = line(&name))),
        Refused::EntryTooLarge => refused(text!("an entry is too large")),
        Refused::CutShort => refused(text!("it is cut short")),
        Refused::RecordTooLarge => refused(text!("a name record is too large")),
        Refused::BadPax => refused(text!("a pax header is malformed")),
        Refused::Layout { key } => refused(text!("it holds a sparse file ('{key}'), which programs unpack differently", key = line(&key))),
        Refused::NamedByTwoRecords => refused(text!("an entry has two records for its name")),
        Refused::AfterEnd => refused(text!("there is data after its end")),
        Refused::BadChecksum => refused(text!("a header has a wrong checksum")),
        Refused::BadSize => refused(text!("a header has a bad size")),
        Refused::BadMode => refused(text!("a header has a bad mode")),
        Refused::TooManyRecords => refused(text!("it has too many name records in a row")),
        Refused::Data { name } => refused(text!("'{shown}' is a directory or link with data", shown = line(&name))),
        Refused::NotAFileName { name } => refused(text!("'{shown}' is not a file name", shown = line(&name))),
        Refused::LinkNotUtf8 => refused(text!("a link target is not UTF-8")),
        Refused::NamedTwice { name } => refused(text!("'{shown}' is named twice", shown = line(&name))),
        Refused::ThroughLink { name } => refused(text!("an entry's path passes through the link '{path}'", path = line(&name))),
        Refused::LinkCycle { name } => refused(text!("the link '{path}' is part of a cycle", path = line(&name))),
        Refused::LinkWithoutFile { name } => refused(text!("the link '{path}' does not end at a file of the archive", path = line(&name))),
        Refused::TooManyEntries { entries } => refused(text!("it has more than {entries} entries", entries))
            .with_hint(text!("Raise the limit with --max-entries N --force (the archive is already downloaded).")),
        Refused::TooLarge { .. } => refused(text!("its files are larger than {size_mib} MiB in total", size_mib = limits.size_mib))
            .with_hint(text!("Raise the limit with --max-size MIB --force (the archive is already downloaded).")),
        Refused::HardLink { name } => refused(text!("'{shown}' is {what}", shown = line(&name), what = text!("a hard link"))),
        Refused::NeitherFileNorDirectory { name } => refused(text!("'{shown}' is {what}", shown = line(&name), what = text!("neither a file nor a directory"))),
        Refused::LinkTarget { name, to } => refused(text!("the link '{shown}' points to '{to}', not to a file name in its directory", shown = line(&name), to = line(&to))),
        Refused::LinkHops { name } => refused(text!("the link '{path}' goes through more than {limit} other links", path = line(&name), limit = MAX_LINK_HOPS)),
        Refused::CannotWrite { name, error } => refused(text!("'{shown}' cannot be written ({e})", shown = line(&name), e = lang::io(&error))),
    }
}
