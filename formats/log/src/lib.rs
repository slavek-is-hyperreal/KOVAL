//! KOVAL's event log (`docs/log.md`): one JSON line per event, four classes,
//! each with its own files and its own chain. Form, masking, check and reading
//! live here, for the server and `koval` alike; writing files is the server's.

pub mod check;
pub mod event;
pub mod mask;
pub mod pages;
pub mod read;
pub mod record;
pub mod report;
pub mod schema;
pub mod tell;

koval_lang::languages!("pl");

use sha2::{Digest as _, Sha384};

/// The longest line, without its end. The writer never passes it and a reader
/// takes no more into memory.
pub const MAX_LINE: usize = 48 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Kept for ever.
    Lasting,
    /// Refusals and asks to send.
    Refused,
    /// The rest.
    Ordinary,
    /// Network addresses, apart from everything else.
    Address,
}

impl Class {
    pub const ALL: [Class; 4] = [Class::Lasting, Class::Refused, Class::Ordinary, Class::Address];

    pub fn name(self) -> &'static str {
        match self {
            Class::Lasting => "lasting",
            Class::Refused => "refused",
            Class::Ordinary => "ordinary",
            Class::Address => "address",
        }
    }

    pub fn of_name(s: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|c| c.name() == s)
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `sha384:` and 96 hex digits.
pub fn digest(bytes: &[u8]) -> String {
    format!("sha384:{}", hex(&Sha384::digest(bytes)))
}

/// The `prev` of the first line of a class.
pub fn first_prev() -> String {
    format!("sha384:{}", "0".repeat(96))
}
