//! The returned files that the ISA scan did not read, named in the job
//! metadata (`build_metadata.swarog.unread`).
//!
//! The scan reads x86 programs and libraries. Whatever else a build returns
//! goes to the caller unchecked, so it is listed; what can be run or unpacked
//! is "notable" and is also said in a warning.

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
    pub reason: String,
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
    pub fn warning(&self) -> Option<String> {
        if self.notable == 0 {
            return None;
        }
        let named: Vec<String> = self
            .files
            .iter()
            .filter(|f| f.kind.notable())
            .take(WARNING_MAX)
            .map(|f| format!("{} ({})", f.file, f.reason))
            .collect();
        let more = self.notable - named.len() as u64;
        let more = if more == 0 { String::new() } else { format!(", and {more} more") };
        Some(format!(
            "{} returned file(s) that can be run or unpacked {NOT_READ}, so they were not checked against the target CPU: {}{more} \
             (see swarog.unread)",
            self.notable,
            named.join(", ")
        ))
    }
}

/// Lists the files of `dir` (see `outputs::files`) that are not in `read`.
pub fn list(dir: &Path, read: &BTreeSet<&str>) -> Result<Unread, String> {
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
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .take(NAME_MAX)
        .collect()
}

fn classify(path: &Path, name: &str) -> std::io::Result<(Kind, String)> {
    let file = std::fs::File::open(path)?;
    let executable = file.metadata()?.permissions().mode() & 0o111 != 0;
    let mut head = Vec::new();
    // The magic of tar stands at offset 257.
    file.take(512).read_to_end(&mut head)?;
    let said = |kind, reason: &str| Ok((kind, reason.to_string()));
    if head.starts_with(b"#!") {
        return said(Kind::Script, "script");
    }
    if head.starts_with(b"\x7fELF") {
        return match elf_machine(&head) {
            Some(3 | 62) => said(Kind::UnscannedX86, "x86 program the scan could not read"),
            Some(m) => Ok((Kind::OtherElf, format!("ELF for {}", machine_name(m)))),
            None => said(Kind::OtherElf, "ELF with a cut header"),
        };
    }
    let static_library = head.starts_with(b"!<arch>\n") || head.starts_with(b"!<thin>\n");
    if static_library && name.ends_with(".a") {
        return if head.len() > 8 { said(Kind::UnscannedX86, "static library the scan could not read") } else { said(Kind::Other, "empty library") };
    }
    if [&b"MZ"[..], b"\0asm", b"\xfe\xed\xfa\xce", b"\xfe\xed\xfa\xcf", b"\xce\xfa\xed\xfe", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"]
        .iter()
        .any(|m| head.starts_with(m))
    {
        return said(Kind::OtherProgram, "program for another system");
    }
    let compressed = [&b"\x1f\x8b"[..], b"\xfd7zXZ\0", b"\x28\xb5\x2f\xfd", b"BZh", b"\x04\x22\x4d\x18"].iter().any(|m| head.starts_with(m));
    // Manual pages are installed compressed.
    let manual = name.starts_with("share/man/") || name.starts_with("share/info/");
    let container = [&b"PK\x03\x04"[..], b"7z\xbc\xaf\x27\x1c", b"Rar!\x1a\x07"].iter().any(|m| head.starts_with(m))
        || head.get(257..262) == Some(b"ustar");
    if static_library || container || (compressed && !manual) {
        return said(Kind::Archive, "archive");
    }
    if executable && !name.contains('/') {
        return said(Kind::Executable, "executable file");
    }
    let lower = name.to_ascii_lowercase();
    if [".h", ".hh", ".hpp", ".hxx"].iter().any(|e| lower.ends_with(e)) {
        return said(Kind::Header, "header");
    }
    said(Kind::Other, "text or data")
}

fn elf_machine(head: &[u8]) -> Option<u16> {
    let m = [*head.get(18)?, *head.get(19)?];
    Some(if head[5] == 1 { u16::from_le_bytes(m) } else { u16::from_be_bytes(m) })
}

fn machine_name(m: u16) -> String {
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
        _ => return format!("machine {m}"),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_is_one_readable_line() {
        assert_eq!(super::clean("a\n\u{61c}b\u{ad}\u{202e}c"), "a\u{fffd}bc");
    }
}
