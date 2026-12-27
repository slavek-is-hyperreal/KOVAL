//! What is in a plugin package, as findings: hints for whoever decides, never
//! a proof. Everything in a package is hostile.
//!
//! - [`package`] looks at a package file, as `koval plugin check` does.
//! - [`images`] and [`read()`] do the same in two steps, for files that somebody
//!   took out of a package already: the store of the server. [`images`] starts
//!   programs in a sandbox and reads no file, so a server may call it itself.
//!   [`read()`] reads hostile files with the rights of its process: a server
//!   does it in a process of its own, in a sandbox that has only these files.
//!
//! **[`read()`] and [`package`] need a process with one thread.** They fork a
//! child ([`limited`]), which may do anything only when no other thread held a
//! lock.
//!
//! | Module | Holds |
//! |---|---|
//! | [`check`] | the order of the work, and which finding follows from what is seen |
//! | [`image`] | unpacking a root image or drive: `unsquashfs` in `bwrap` |
//! | [`limited`] | reading in a child with limits of memory and time |
//! | [`inspect`], [`elf`] | what one file does, as far as its bytes tell |
//! | [`report`] | the findings as they are stored: bounded, and checked when read |
//! | [`say`] | the findings in words, in every language |

pub mod check;
pub mod elf;
pub mod image;
pub mod inspect;
pub mod limited;
pub mod report;
pub mod say;

pub use check::{images, package, read, Checked, Older, Tree};

use koval_lang::Text;
use koval_plugin_format::text::clean_line;
use std::path::{Path, PathBuf};

koval_lang::languages!("pl");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    /// Stable, one of [`SINGLE`] or [`COUNTED`], `unsigned` or
    /// `signer_not_checked`.
    pub code: &'static str,
    pub file: String,
    /// The path as it is, not shortened: what makes two findings one.
    pub raw: String,
    pub line: Option<u32>,
    pub value: String,
    /// Against the older version, when one was given.
    pub new: Option<bool>,
    /// Whether the image's own package list names the file.
    pub package: Option<bool>,
    /// The sentence of a refusal, in the reader's language.
    pub text: Option<Text>,
    /// Seen by the process that looks, not told by the one that read the
    /// hostile files. No number of other findings pushes it away.
    pub own: bool,
}

impl Finding {
    pub fn new(level: Level, code: &'static str, file: &str, value: &str) -> Finding {
        Finding { level, code, file: clean_line(file, 8192), raw: file.to_string(), line: None, value: clean_line(value, 300), new: None, package: None, text: None, own: false }
    }

    /// The same, seen by this process itself.
    pub fn own(self) -> Finding {
        Finding { own: true, ..self }
    }

    /// What makes findings of one kind say the same: one address, one program
    /// that calls past the C library, one reason.
    pub fn group(&self) -> &str {
        group(self.code, &self.file, &self.value)
    }
}

pub(crate) fn group<'a>(code: &str, file: &'a str, value: &'a str) -> &'a str {
    if code == "raw_syscall" { file } else { value }
}

/// The kinds that are shown one by one, errors first; all others are counted.
pub const SINGLE: &[&str] = &[
    "refused", "private_key", "entry_missing", "no_pass_hook", "wrong_llvm", "other_plugin", "publisher_changed", "not_read", "not_judged", "new_permission",
    "new_destination", "older_version", "new_keys", "entry_network", "preload", "script_address", "raw_syscall", "packed", "fetch_script", "eval_decoded",
    "unknown_llvm", "no_package_list", "new_action", "new_route", "changed_field", "removed_file", "c_library",
];
pub const COUNTED: &[&str] = &["network_imports", "dlopen", "ptrace", "mount", "unknown_syscall", "other_machine", "key_in_program", "setid", "fetcher", "unpackaged", "address", "omitted", "changed_file"];
/// Kinds that say a part was not looked at or cannot be judged.
pub const NOT_JUDGED: &[&str] = &["not_read", "not_judged"];

/// Kinds that come from comparing two packages, or from the format's own
/// refusal: reading files gives none of them.
pub const NOT_FROM_FILES: &[&str] = &[
    "refused", "other_plugin", "publisher_changed", "new_permission", "new_destination", "older_version", "new_keys", "new_action", "new_route", "changed_field", "removed_file",
    "changed_file",
];

/// The stable code with this name; signing and listing kinds are not sent by
/// the reading child.
pub fn code(name: &str) -> Option<&'static str> {
    SINGLE.iter().chain(COUNTED).find(|c| **c == name).copied()
}

/// Whether a finding of this kind is an error.
pub fn is_error(code: &str) -> bool {
    ["refused", "private_key", "entry_missing", "no_pass_hook", "wrong_llvm", "other_plugin", "publisher_changed"].contains(&code)
}

/// `error`, `incomplete`, `warning` or `nothing_found`; never "safe".
pub fn result(findings: &[Finding]) -> &'static str {
    if findings.iter().any(|f| f.level == Level::Error) {
        "error"
    } else if findings.iter().any(|f| NOT_JUDGED.contains(&f.code)) {
        "incomplete"
    } else if !findings.is_empty() {
        "warning"
    } else {
        "nothing_found"
    }
}

/// Why there are no findings.
#[derive(Debug)]
pub enum Error {
    Io(PathBuf, std::io::Error),
    /// The older package cannot be read as one.
    OldUnreadable,
    /// A signal came, see [`image::catch_interrupts`].
    Interrupted,
}

impl Error {
    fn io(path: &Path, e: std::io::Error) -> Error {
        Error::Io(path.to_path_buf(), e)
    }
}

/// A new folder for this run, removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Result<TempDir, Error> {
        use std::os::unix::fs::DirBuilderExt;
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let base = std::env::temp_dir();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("koval-plugin-{}-{now}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| Error::io(&dir, e))?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        image::open_up(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
