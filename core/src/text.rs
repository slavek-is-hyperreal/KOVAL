//! Text that comes from a build or from another user, made plain before it
//! is shown on a terminal. Front ends call this for their human output;
//! machine-readable output carries the data as it is.

/// `s` without control characters other than newline and tab: each of the
/// others becomes U+FFFD. A carriage return before a newline is dropped.
pub fn plain(s: &str) -> String {
    s.replace("\r\n", "\n").chars().map(|c| if c.is_control() && c != '\n' && c != '\t' { '\u{fffd}' } else { c }).collect()
}

/// Like [`plain`], for a value that must stay on one line (a table cell, a
/// labelled field): newline and tab are replaced too.
pub fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newline_and_tab_survive() {
        assert_eq!(plain("a\n\tb\r\nc"), "a\n\tb\nc");
        // ESC, BEL, a lone CR, DEL and the one-byte CSI of C1
        assert_eq!(plain("\u{1b}\u{7}\r\u{7f}\u{9b}"), "\u{fffd}".repeat(5));
        assert_eq!(one_line("a\nb\tc"), "a\u{fffd}b\u{fffd}c");
        assert_eq!(plain("zażółć ✓"), "zażółć ✓");
    }
}
