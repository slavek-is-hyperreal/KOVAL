//! The `.kovalplugin` file (`PROTOCOL.md` beside this crate describes the
//! talk with a plugin's VM).
//!
//! One file per plugin: a header of 32 bytes, one manifest in canonical JSON,
//! two signatures over the manifest (ML-DSA-87 and SLH-DSA-SHA2-256s) and a
//! strict zip. The manifest lists every file with its size and SHA-384, and
//! from that list exactly one zip follows. The zip is therefore never
//! interpreted: the expected bytes are computed and compared.
//!
//! This crate reads, checks, writes and signs. It has no server, no command
//! line and no network. Every input is hostile: sizes are bounded before
//! memory is taken, nothing panics on any bytes, and no file is ever named
//! after what a package says (extracted files are numbered).
//!
//! | Module | Holds |
//! |---|---|
//! | [`package`] | the header, the order of checks, reading, extracting, writing, signing |
//! | [`manifest`] | the manifest and the rules of each kind of plugin |
//! | [`function`] | the functional description |
//! | [`protocol`] | what the core asks a plugin's VM, and the answer |
//! | [`publisher`] | publisher files, key states, renewal |
//! | [`zip`] | the one zip that a file list allows |
//! | [`text`] | the one cleaner for texts of authors and plugins |

pub mod function;
pub mod manifest;
pub mod package;
mod po;
pub mod protocol;
pub mod publisher;
pub mod text;
mod unicode;
pub mod zip;

pub use koval_lang::{current, Text};

koval_lang::languages!("pl");

/// What kind of refusal an [`Error`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A file could not be read or written.
    Io,
    /// Not a package: header, lengths, or the file name.
    Format,
    /// A publisher file, an unknown, foreign, retired or revoked key.
    Publisher,
    /// A signature is missing, of another algorithm, or does not verify.
    Signature,
    /// The manifest breaks a rule.
    Manifest,
    /// The zip is not the one the file list allows, or a file differs from it.
    Zip,
    /// A documentation or translation file of the package cannot be used.
    Content,
    /// Not the package that was authorized.
    NotAuthorized,
}

/// A refusal, with a text for people in every language of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: Kind,
    pub text: Text,
}

impl Error {
    pub fn new(kind: Kind, text: Text) -> Error {
        Error { kind, text }
    }

    pub(crate) fn io(e: &std::io::Error) -> Error {
        Error::new(Kind::Io, koval_lang::io(e))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text.show(koval_lang::current()))
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
