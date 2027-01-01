//! The returned files that the ISA scan did not read, named in the job
//! metadata (`build_metadata.swarog.unread`).
//!
//! The scan reads x86 programs and libraries. Whatever else a build returns
//! goes to the caller unchecked, so it is listed; what can be run or unpacked
//! is "notable" and is also said in a warning.

use crate::said::{said, Said};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde::Serialize;

/// Files listed, at most; the counts are of all of them.
const LIST_MAX: usize = 100;
/// Files named in the warning.
const WARNING_MAX: usize = 5;
/// Characters of a file name that are kept.
const NAME_MAX: usize = 200;

/// The sentence of the warning; the job log picks warnings by it.
pub const NOT_READ: &str = "were not read by the ISA scan";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Starts with `#!`.
    Script,
    /// A file at the top of the result with the execute bit and no `#!`.
    Executable,
    /// An ELF file for a machine other than x86.
    OtherElf,
    /// A PE, Mach-O or WebAssembly program.
    OtherProgram,
    /// An archive or a compressed file.
    Archive,
    /// An x86 program or library that the scan could not read.
    UnscannedX86,
    /// A C or C++ header.
    Header,
    /// Anything else: text and data.
    Other,
}

impl Kind {
    /// Whether it can be run or unpacked.
    fn notable(self) -> bool {
        !matches!(self, Kind::Header | Kind::Other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnreadFile {
    /// Path in the artifact, without control and invisible characters.
    pub file: String,
    pub kind: Kind,
    pub reason: Said,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Unread {
    pub total: u64,
    /// Those that can be run or unpacked.
    pub notable: u64,
    pub by_kind: BTreeMap<Kind, u64>,
    /// The notable files first, then by path; at most [`LIST_MAX`].
    pub files: Vec<UnreadFile>,
}

impl Unread {
    /// The one warning about the notable files; `None` when there are none.
    pub fn warning(&self) -> Option<Said> {
        if self.notable == 0 {
            return None;
        }
        let named: Vec<Said> = self
            .files
            .iter()
            .filter(|f| f.kind.notable())
            .take(WARNING_MAX)
            .map(|f| said!("{file} ({reason})", file = f.file, reason = f.reason))
            .collect();
        let more = self.notable - named.len() as u64;
        let more = if more == 0 { Said::default() } else { said!(", and {more} more", more) };
        Some(said!("{count} returned file(s) that can be run or unpacked were not read by the ISA scan, so they were not checked against the target CPU: {named}{more} \
             (see swarog.unread)", count = self.notable, named = Said::join(&named, ", "), more))
    }
}

/// Lists the files of `dir` (see `outputs::files`) that are not in `read`.
pub fn list(dir: &Path, read: &BTreeSet<&str>) -> Result<Unread, Said> {
    let mut all = Vec::new();
    for name in crate::outputs::files(dir)? {
        if read.contains(name.as_str()) {
            continue;
        }
        let (kind, reason) = classify(&dir.join(&name), &name).map_err(|e| format!("Failed to read build outputs: {e}"))?;
        all.push(UnreadFile { file: clean(&name), kind, reason });
    }
    let mut unread = Unread { total: all.len() as u64, ..Default::default() };
    for f in &all {
        unread.notable += u64::from(f.kind.notable());
        *unread.by_kind.entry(f.kind).or_insert(0) += 1;
    }
    // Stable: the paths stay sorted.
    all.sort_by_key(|f| !f.kind.notable());
    all.truncate(LIST_MAX);
    unread.files = all;
    Ok(unread)
}

/// As other names from the build: no control characters (a newline would forge
/// a line of the job log), no bidirectional or zero-width ones, bounded.
fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !koval_lang::plain::hides(*c))
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .take(NAME_MAX)
        .collect()
}

fn classify(path: &Path, name: &str) -> std::io::Result<(Kind, Said)> {
    let file = std::fs::File::open(path)?;
    let executable = file.metadata()?.permissions().mode() & 0o111 != 0;
    let mut head = Vec::new();
    // The magic of tar stands at offset 257.
    file.take(512).read_to_end(&mut head)?;
    let is = |kind, reason: Said| Ok((kind, reason));
    if head.starts_with(b"#!") {
        return is(Kind::Script, said!("script"));
    }
    if head.starts_with(b"\x7fELF") {
        return match elf_machine(&head) {
            Some(3 | 62) => is(Kind::UnscannedX86, said!("x86 program the scan could not read")),
            Some(m) => Ok((Kind::OtherElf, said!("ELF for {machine_name}", machine_name = machine_name(m)))),
            None => is(Kind::OtherElf, said!("ELF with a cut header")),
        };
    }
    let static_library = head.starts_with(b"!<arch>\n") || head.starts_with(b"!<thin>\n");
    if static_library && name.ends_with(".a") {
        return if head.len() > 8 { is(Kind::UnscannedX86, said!("static library the scan could not read")) } else { is(Kind::Other, said!("empty library")) };
    }
    if [&b"MZ"[..], b"\0asm", b"\xfe\xed\xfa\xce", b"\xfe\xed\xfa\xcf", b"\xce\xfa\xed\xfe", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"]
        .iter()
        .any(|m| head.starts_with(m))
    {
        return is(Kind::OtherProgram, said!("program for another system"));
    }
    let compressed = [&b"\x1f\x8b"[..], b"\xfd7zXZ\0", b"\x28\xb5\x2f\xfd", b"BZh", b"\x04\x22\x4d\x18"].iter().any(|m| head.starts_with(m));
    // Manual pages are installed compressed.
    let manual = name.starts_with("share/man/") || name.starts_with("share/info/");
    let container = [&b"PK\x03\x04"[..], b"7z\xbc\xaf\x27\x1c", b"Rar!\x1a\x07"].iter().any(|m| head.starts_with(m))
        || head.get(257..262) == Some(b"ustar");
    if static_library || container || (compressed && !manual) {
        return is(Kind::Archive, said!("archive"));
    }
    if executable && !name.contains('/') {
        return is(Kind::Executable, said!("executable file"));
    }
    let lower = name.to_ascii_lowercase();
    if [".h", ".hh", ".hpp", ".hxx"].iter().any(|e| lower.ends_with(e)) {
        return is(Kind::Header, said!("header"));
    }
    is(Kind::Other, said!("text or data"))
}

fn elf_machine(head: &[u8]) -> Option<u16> {
    let m = [*head.get(18)?, *head.get(19)?];
    Some(if head[5] == 1 { u16::from_le_bytes(m) } else { u16::from_be_bytes(m) })
}

fn machine_name(m: u16) -> Said {
    match m {
        8 => "MIPS",
        20 => "PowerPC",
        21 => "PowerPC 64",
        22 => "S390",
        40 => "ARM",
        183 => "AArch64",
        243 => "RISC-V",
        247 => "BPF",
        258 => "LoongArch",
        _ => return said!("machine {m}", m),
    }
    .into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_is_one_readable_line() {
        assert_eq!(super::clean("a\n\u{61c}b\u{ad}\u{202e}c"), "a\u{fffd}bc");
    }
}
