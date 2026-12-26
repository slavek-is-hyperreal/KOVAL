//! Characters that do not show themselves, and words for a shell line. One
//! place for every part that shows or prints a stranger's text: the server,
//! `koval`, the panel and the plugin tools all depend on this crate.

/// What cannot be seen but changes how a line looks, compares or is read:
/// marks of direction, line separators, zero-width and what Unicode calls
/// default ignorable, and the blank sign of Braille. Without the control characters, which [`invisible`] adds.
pub fn hides(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// [`hides`], or a control character (C0, DEL, C1), newline and tab included.
pub fn invisible(c: char) -> bool {
    c.is_control() || hides(c)
}

/// Longest text that becomes a word of a line to be copied.
const WORD_MAX: usize = 2048;

/// `s` as one word of a POSIX shell line (bash and zsh too), quoted when it
/// needs it. `None` for an empty or very long text, and for one with an
/// [`invisible`] character: no line to be copied should hold it.
pub fn shell_word(s: &str) -> Option<String> {
    if s.is_empty() || s.len() > WORD_MAX || s.chars().any(invisible) {
        return None;
    }
    // zsh reads a word that starts with `=` as the path of a program.
    let bare = !s.starts_with('=') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./:=,+@".contains(&b));
    Some(if bare { s.to_string() } else { format!("'{}'", s.replace('\'', "'\\''")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_hides_is_known_and_letters_are_not() {
        for c in "\u{ad}\u{61c}\u{180e}\u{200b}\u{200f}\u{2028}\u{202e}\u{2060}\u{2069}\u{206f}\u{feff}\u{e0041}".chars() {
            assert!(hides(c) && invisible(c), "{:x}", u32::from(c));
        }
        for c in ['\n', '\t', '\u{1b}', '\u{7f}', '\u{9b}'] {
            assert!(!hides(c) && invisible(c));
        }
        assert!(!"aż ñ✓汉ע".chars().any(invisible));
        assert!(hides('\u{2800}'), "the blank sign of Braille");
    }

    /// A second list would soon know less than this one. A file that needs to
    /// know what hides asks [`hides`] or [`invisible`].
    #[test]
    fn no_other_file_has_a_list_of_its_own() {
        // The table of the plugin format is made from the Unicode data and
        // holds more (its test compares the two).
        const KNOWN: [&str; 3] = ["formats/lang/src/plain.rs", "formats/plugin/src/unicode.rs", "core/server/src/passes.rs"];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut dirs: Vec<_> = ["core", "formats", "clients"].iter().map(|d| root.join(d)).collect();
        let (mut read, mut found) = (0, Vec::new());
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
                let name = path.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    dirs.push(path);
                } else if name.ends_with(".rs") && !name.contains("tests") {
                    read += 1;
                    // The direction override as a character of a pattern, or as a number.
                    let text = std::fs::read_to_string(&path).unwrap().to_ascii_lowercase();
                    let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
                    if ["'\\u{202e}'", "0x202e"].iter().any(|s| text.contains(s)) && !KNOWN.contains(&name.as_str()) {
                        found.push(name);
                    }
                }
            }
        }
        assert!(read > 100, "only {read} files were read");
        assert!(found.is_empty(), "use koval_lang::plain in {found:?}");
    }

    #[test]
    fn a_shell_reads_each_word_as_it_was() {
        for (s, word) in [("https://a.b/c", "https://a.b/c"), ("-DX=OFF", "-DX=OFF"), ("=sh", "'=sh'"), ("~/x", "'~/x'"), ("a b", "'a b'"), ("$(id)", "'$(id)'"), ("a'b", "'a'\\''b'")] {
            assert_eq!(shell_word(s).as_deref(), Some(word));
            let o = std::process::Command::new("sh").arg("-c").arg(format!("printf %s {word}")).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&o.stdout), s);
        }
        for bad in ["", "a\nb", "a\u{61c}b", "a\u{9b}b", &"x".repeat(WORD_MAX + 1)] {
            assert_eq!(shell_word(bad), None, "{bad:.20?}");
        }
    }
}
