//! The one cleaner for texts of authors, plugins and projects, so that API,
//! command line, panel and log show the same.
//!
//! A manifest or a file of a package that holds a forbidden character is
//! refused ([`is_line`], [`is_block`]); a text produced later is cleaned
//! ([`clean_line`], [`clean_block`]).

/// Control, direction, invisible and private characters. Escape sequences
/// begin with a control character and are refused with it.
pub fn forbidden(c: char) -> bool {
    c.is_control()
        || matches!(u32::from(c),
            // soft hyphen, combining grapheme joiner, Arabic letter mark
            0x00AD | 0x034F | 0x061C
            // fillers and invisible vowels
            | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x2800 | 0x3164 | 0xFFA0
            // Mongolian and other variation selectors
            | 0x180B..=0x180F | 0xFE00..=0xFE0F
            // zero width, direction marks, line and paragraph separators,
            // embeddings, overrides, isolates, invisible operators
            | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F
            // byte order mark, interlinear annotation, music format characters
            | 0xFEFF | 0xFFF0..=0xFFFB | 0x1D173..=0x1D17A
            // tags and the variation selectors supplement
            | 0xE0000..=0xE0FFF
            // private use and noncharacters
            | 0xE000..=0xF8FF | 0xF0000..=0x10FFFF | 0xFDD0..=0xFDEF)
        || u32::from(c) & 0xFFFE == 0xFFFE
}

/// Whether `s` is one line without forbidden characters.
pub fn is_line(s: &str) -> bool {
    !s.chars().any(forbidden)
}

/// Like [`is_line`], with line ends and tabs.
pub fn is_block(s: &str) -> bool {
    !s.chars().any(|c| c != '\n' && c != '\t' && forbidden(c))
}

fn clean(s: &str, max_chars: usize, block: bool) -> String {
    s.chars()
        .take(max_chars)
        .map(|c| match c {
            '\n' | '\t' if block => c,
            '\n' | '\t' | '\r' => ' ',
            c if forbidden(c) => '\u{FFFD}',
            c => c,
        })
        .collect()
}

/// `s` as one line of at most `max_chars` characters: line ends and tabs
/// become spaces, other forbidden characters U+FFFD.
pub fn clean_line(s: &str, max_chars: usize) -> String {
    clean(s, max_chars, false)
}

/// Like [`clean_line`], keeping line ends and tabs.
pub fn clean_block(s: &str, max_chars: usize) -> String {
    clean(s, max_chars, true)
}
