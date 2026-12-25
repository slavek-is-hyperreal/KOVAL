//! The strict reading of a translation file. KOVAL shows it with
//! `koval_lang::read_po`, which passes over what it does not know; a package
//! holds only what has one meaning, to that reader and to gettext alike:
//! comments, blank lines, `msgid`, `msgstr` and their continuation lines, with
//! the escapes `\n \t \" \\`, and each text once.

use crate::text;
use std::collections::HashSet;

/// The longest English text of a manifest.
const MAX_ENGLISH: usize = 500;
/// The header entry (`msgid ""`).
const MAX_HEADER: usize = 1000;

/// A quoted string, the whole rest of the line.
fn quoted(s: &str) -> Option<String> {
    let mut chars = s.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        out.push(match c {
            '"' => return None,
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                c @ ('"' | '\\') => c,
                _ => return None,
            },
            c => c,
        });
    }
    Some(out)
}

/// One entry: the English text and its translation.
fn entry(id: &str, translation: &str) -> bool {
    if id.is_empty() {
        return translation.len() <= MAX_HEADER && text::is_block(translation);
    }
    let english = id.chars().count();
    // An empty translation means: not translated.
    let long = translation.chars().count();
    // A translation of one line stays one line.
    let form = if id.contains('\n') {
        text::is_block(translation) && text::few_marks(translation)
    } else {
        text::is_plain_line(translation)
    };
    english <= MAX_ENGLISH && long <= 3 * english + 40 && text::is_block(id) && (translation.is_empty() || (form && !translation.trim().is_empty()))
}

enum At {
    /// Between entries.
    Start,
    Id(String),
    Translation(String, String),
}

/// `None`: the file is refused.
pub(crate) fn check(po: &str) -> Option<()> {
    let mut seen = HashSet::new();
    let mut at = At::Start;
    let mut end = |at: At| match at {
        At::Start => Some(()),
        At::Id(_) => None,
        At::Translation(id, translation) => (entry(&id, &translation) && seen.insert(id)).then_some(()),
    };
    for line in po.split('\n') {
        if line.is_empty() || line.starts_with('#') {
            // Nothing stands between a text and its translation.
            end(std::mem::replace(&mut at, At::Start))?;
        } else if let Some(s) = line.strip_prefix("msgid ") {
            end(std::mem::replace(&mut at, At::Id(quoted(s)?)))?;
        } else if let Some(s) = line.strip_prefix("msgstr ") {
            let At::Id(id) = std::mem::replace(&mut at, At::Start) else { return None };
            at = At::Translation(id, quoted(s)?);
        } else {
            let more = quoted(line)?;
            match &mut at {
                At::Start => return None,
                At::Id(s) | At::Translation(_, s) => s.push_str(&more),
            }
        }
    }
    end(at)
}
