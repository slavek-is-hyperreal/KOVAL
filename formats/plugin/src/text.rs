//! The one cleaner for texts of authors, plugins and projects, so that API,
//! command line, panel and log show the same.
//!
//! A manifest or a file of a package that holds a forbidden character is
//! refused ([`is_line`], [`is_block`]); a text produced later is cleaned
//! ([`clean_line`], [`clean_block`]).

use crate::unicode::{INVISIBLE, MARKS};

/// The most combining marks one letter may carry.
const MAX_MARKS: usize = 4;

fn within(table: &[(u32, u32)], c: char) -> bool {
    let c = u32::from(c);
    let i = table.partition_point(|&(_, end)| end < c);
    table.get(i).is_some_and(|&(start, _)| start <= c)
}

/// Control, direction, invisible and private characters. Escape sequences
/// begin with a control character and are refused with it.
pub fn forbidden(c: char) -> bool {
    within(INVISIBLE, c)
}

/// No letter carries a pile of marks that would reach into other lines.
pub(crate) fn few_marks(s: &str) -> bool {
    let mut run = 0;
    s.chars().all(|c| {
        run = if within(MARKS, c) { run + 1 } else { 0 };
        run <= MAX_MARKS
    })
}

/// A text that cannot pretend to be a second line: [`is_line`], no space but
/// U+0020, never two in a row, and few marks on a letter. For every text of a
/// manifest, a translation and a publisher's name.
pub fn is_plain_line(s: &str) -> bool {
    is_line(s) && few_marks(s) && !s.contains("  ") && s.chars().all(|c| c == ' ' || !c.is_whitespace())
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
    let mut out = String::new();
    let (mut marks, mut space) = (0, false);
    let mut left = max_chars;
    for c in s.chars() {
        if left == 0 {
            break;
        }
        let c = match c {
            '\n' | '\t' if block => c,
            '\n' | '\t' | '\r' => ' ',
            c if forbidden(c) => '\u{FFFD}',
            c if !block && c.is_whitespace() => ' ',
            c => c,
        };
        marks = if within(MARKS, c) { marks + 1 } else { 0 };
        if marks > MAX_MARKS || (!block && space && c == ' ') {
            continue;
        }
        space = c == ' ';
        left -= 1;
        out.push(c);
    }
    out
}

/// `s` as one line of at most `max_chars` characters that [`is_plain_line`]
/// takes: line ends, tabs and runs of spaces become one space, other forbidden
/// characters U+FFFD, and surplus marks are dropped.
pub fn clean_line(s: &str, max_chars: usize) -> String {
    clean(s, max_chars, false)
}

/// Like [`clean_line`], keeping line ends and tabs.
pub fn clean_block(s: &str, max_chars: usize) -> String {
    clean(s, max_chars, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin file may hold nothing that a screen of KOVAL would drop.
    #[test]
    fn the_table_holds_all_that_the_common_list_has() {
        let missing: Vec<char> = ('\0'..=char::MAX).filter(|c| koval_lang::plain::invisible(*c) && !within(INVISIBLE, *c)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
