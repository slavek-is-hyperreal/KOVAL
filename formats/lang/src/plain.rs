//! Characters that do not show themselves, and words for a shell line. One
//! place for every part that shows or prints a stranger's text: the server,
//! `koval`, the panel and the plugin tools all depend on this crate.

/// What cannot be seen but changes how a line looks, compares or is read:
/// marks of direction, line separators, zero-width, the empty Braille pattern
/// and what Unicode calls default ignorable. Without the control characters, which [`invisible`] adds.
pub fn hides(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// [`hides`], or a control character (C0, DEL, C1), newline and tab included.
pub fn invisible(c: char) -> bool {
    c.is_control() || hides(c)
}

/// Accents on one letter that are writing; a pile of them reaches into other
/// lines.
const MARKS: usize = 2;

/// Of the scripts beyond Latin, Greek, Cyrillic, Hebrew and Arabic, where
/// vowels and tones are marks too.
const MORE_MARKS: usize = 4;

/// How many marks, this one the last, a letter may carry.
fn most_marks(c: char) -> usize {
    if is_mark(c) { MARKS } else { MORE_MARKS }
}

fn marks_with(c: char, before: usize) -> usize {
    if crate::unicode::within(crate::unicode::MARKS, c) { before + 1 } else { 0 }
}

/// `s` with few combining marks on a letter (two, in some scripts four), and, when something in it
/// is written from the right, between a first strong isolate and its end
/// (Unicode Standard Annex 9, 2.6): it keeps its order inside and turns nothing
/// round outside. The last step before a text is shown: [`hides`] knows these
/// two signs, so cleaning afterwards takes them away.
pub fn contained(s: &str) -> String {
    let (mut out, mut marks, mut turns) = (String::with_capacity(s.len()), 0, false);
    for c in s.chars() {
        marks = marks_with(c, marks);
        if marks <= most_marks(c) {
            out.push(c);
        }
        turns |= is_right_to_left(c);
    }
    if turns { format!("\u{2068}{out}\u{2069}") } else { out }
}

/// Whether a person who sees `s` on a screen has seen all of it, in its order:
/// for a text that is signed. Lines may end; what is written from the right
/// stands within one line between the two signs of [`contained`]; nothing
/// hides, and no letter carries a pile of marks.
pub fn is_seen_whole(s: &str) -> bool {
    s.split('\n').all(|line| {
        let (mut inside, mut marks) = (false, 0);
        for c in line.chars() {
            marks = marks_with(c, marks);
            match c {
                '\u{2068}' if !inside => inside = true,
                '\u{2069}' if inside => inside = false,
                c if invisible(c) || marks > most_marks(c) || (is_right_to_left(c) && !inside) => return false,
                _ => {}
            }
        }
        !inside
    })
}

/// Combining marks of the general blocks, and those of Hebrew and Arabic.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5bd}' | '\u{5bf}' | '\u{5c1}'..='\u{5c2}' | '\u{5c4}'..='\u{5c5}' | '\u{610}'..='\u{61a}'
        | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{6d6}'..='\u{6dc}' | '\u{6df}'..='\u{6e4}' | '\u{6e7}'..='\u{6e8}' | '\u{6ea}'..='\u{6ed}' | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// The blocks of scripts that are written from the right.
fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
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
        for c in "\u{ad}\u{61c}\u{180e}\u{200b}\u{200f}\u{2028}\u{202e}\u{2060}\u{2069}\u{206f}\u{2800}\u{feff}\u{e0041}".chars() {
            assert!(hides(c) && invisible(c), "{:x}", u32::from(c));
        }
        for c in ['\n', '\t', '\u{1b}', '\u{7f}', '\u{9b}'] {
            assert!(!hides(c) && invisible(c));
        }
        assert!(!"aż ñ✓汉ע".chars().any(invisible));
    }

    /// A second list would soon know less than this one. A file that needs to
    /// know what hides asks [`hides`] or [`invisible`].
    #[test]
    fn no_other_file_has_a_list_of_its_own() {
        // The table for the plugin format is made from the Unicode data and
        // holds more (its test compares the two).
        const KNOWN: [&str; 2] = ["formats/lang/src/plain.rs", "formats/lang/src/unicode.rs"];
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

    #[test]
    fn a_text_stays_in_its_place() {
        assert_eq!(contained("zażółć ñ"), "zażółć ñ");
        assert_eq!(contained("a\u{300}\u{301}\u{302}\u{303}b\u{300}"), "a\u{300}\u{301}b\u{300}");
        assert_eq!(contained("x\u{5d0}"), "\u{2068}x\u{5d0}\u{2069}");
        // Real words, and a pile of the same marks.
        for word in ["ที่นี่", "हिन्दी", "བརྒྱུད"] {
            assert_eq!(contained(word), word);
        }
        assert_eq!(contained(&format!("\u{e01}{}", "\u{e47}".repeat(20))), format!("\u{e01}{}", "\u{e47}".repeat(4)));
        assert_eq!(contained(&format!("\u{628}{}", "\u{64b}".repeat(9))), "\u{2068}\u{628}\u{64b}\u{64b}\u{2069}");
    }

    #[test]
    fn what_is_signed_is_seen_whole() {
        for good in ["", "Block account 17: \"ola\".\nZażółć gęślą jaźń ✓", "a \u{2068}\u{5d0}\u{5d1} 12\u{2069} b\n\u{2068}\u{5d0}\u{2069}"] {
            assert!(is_seen_whole(good), "{good:?}");
        }
        for bad in [
            "a\u{200b}b", "a\tb", "a\r\nb", "\u{1b}[2J", "\u{202e}abc", "\u{5d0} 12", "\u{2068}\u{5d0}", "\u{5d0}\u{2069}", "\u{2068}\u{5d0}\n\u{2069}", "\u{2068}\u{2068}\u{5d0}\u{2069}\u{2069}",
            "\u{2067}a\u{2069}", "a\u{300}\u{300}\u{300}",
        ] {
            assert!(!is_seen_whole(bad), "{bad:?}");
        }
        // What the server makes of a stranger's words is seen whole.
        assert!(is_seen_whole(&contained(&format!("\u{5d0} 1{}", "\u{5b0}".repeat(9)))));
    }
}
