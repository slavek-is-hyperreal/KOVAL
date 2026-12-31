//! The red frame of root's commands. Its words stand in `danger.json`, in both
//! languages, and `docs/emergency.md` is made from the same file
//! (`scripts/check-danger.py`). What the act does is the act's own text.

use koval_lang::plain::{invisible, is_seen_whole};
use koval_lang::Lang;
use serde::Deserialize;
use std::sync::OnceLock;

/// Room for text in a line, when the terminal is wide enough.
const WIDTH: usize = 76;
/// In a narrower one a line is hard to read, but whole.
const LEAST: usize = 24;
/// `!!! ║ ` and ` ║ !!!`.
const AROUND: usize = 12;

#[derive(Deserialize)]
pub struct Both {
    en: String,
    pl: String,
}

impl Both {
    pub fn show(&self, lang: Lang) -> &str {
        if Some(lang) == Lang::find("pl") { &self.pl } else { &self.en }
    }
}

#[derive(Deserialize)]
struct Past {
    act: Both,
    key: Both,
}

#[derive(Deserialize)]
pub struct Danger {
    title: Both,
    #[serde(rename = "final")]
    last: Both,
    past: Past,
    wrong: Both,
    not: Both,
    recorded: Both,
    undo: Both,
    #[serde(rename = "type")]
    typed: Both,
    boxes: Vec<Kind>,
}

/// The fixed words for one command.
#[derive(Deserialize)]
pub struct Kind {
    pub key: String,
    /// What root types, `{name}` where it is the object's.
    #[serde(rename = "type")]
    word: String,
    #[serde(rename = "final")]
    last: bool,
    past: String,
    head: Both,
    wrong: Both,
    undo: Both,
}

pub fn danger() -> &'static Danger {
    static ALL: OnceLock<Danger> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("danger.json")).expect("danger.json is read by a test"))
}

/// What a frame is about.
pub struct Subject<'a> {
    /// The key of its box.
    pub key: &'a str,
    /// The name with its version, as the act gives it.
    pub name: &'a str,
    /// The object in the command that undoes it.
    pub id: &'a str,
    /// The act's own text in the reader's language.
    pub text: &'a str,
}

impl Kind {
    pub fn of(key: &str) -> Option<&'static Kind> {
        danger().boxes.iter().find(|k| k.key == key)
    }

    pub fn word(&self, name: &str) -> String {
        self.word.replace("{name}", name)
    }
}

/// The frame, for a terminal of `columns`. `None`: something in it could not
/// be seen whole, so nobody can say yes to it.
pub fn frame(s: &Subject, lang: Lang, columns: usize, red: bool) -> Option<String> {
    let (all, kind) = (danger(), Kind::of(s.key)?);
    if !is_seen_whole(s.text) || !is_seen_whole(s.name) || !is_seen_whole(s.id) || [s.name, s.id].iter().any(|t| t.contains('\n')) {
        return None;
    }
    let width = columns.saturating_sub(AROUND).clamp(LEAST, WIDTH);
    let put = |t: &str| t.replace("{name}", s.name).replace("{id}", s.id);
    let title = |n: usize| format!("!!!{}", format!("  {}  !!!", all.title.show(lang)).repeat(n));
    let mut body = vec![Row::Middle(if title(3).chars().count() <= width { title(3) } else { title(1) }), Row::Empty];
    let mut say = |text: &str, mark: &'static str| {
        body.extend(wrap(text, width - mark.chars().count()).into_iter().enumerate().map(|(i, l)| Row::Text(if i == 0 { mark } else { &"    "[..mark.len()] }, l)));
    };
    say(kind.head.show(lang), "");
    if kind.last {
        say(all.last.show(lang), "!!! ");
    }
    for paragraph in s.text.split('\n').filter(|p| !p.trim().is_empty()) {
        say(paragraph, "- ");
    }
    say(if kind.past == "key" { all.past.key.show(lang) } else { all.past.act.show(lang) }, "!!! ");
    say(&format!("{} {}", all.wrong.show(lang), put(kind.wrong.show(lang))), "!!! ");
    say(all.not.show(lang), "!!! ");
    say(all.recorded.show(lang), "");
    say(&format!("{} {}", all.undo.show(lang), put(kind.undo.show(lang))), "");
    say(&all.typed.show(lang).replace("{word}", &kind.word(s.name)), "");

    let line = "═".repeat(width + 2);
    let mut out = vec![format!("!!! ╔{line}╗ !!!")];
    out.extend(body.iter().map(|r| r.show(width)));
    out.push(format!("!!! ╚{line}╝ !!!"));
    let out = out.join("\n");
    // The last look, at just what is printed.
    if !is_seen_whole(&out) {
        return None;
    }
    Some(if red { out.lines().map(|l| format!("\x1b[1;31m{l}\x1b[0m\n")).collect() } else { out + "\n" })
}

enum Row {
    Empty,
    Middle(String),
    Text(&'static str, String),
}

impl Row {
    fn show(&self, width: usize) -> String {
        let text = match self {
            Row::Empty => String::new(),
            Row::Middle(t) => format!("{}{t}", " ".repeat(width.saturating_sub(t.chars().count()) / 2)),
            Row::Text(mark, t) => format!("{mark}{t}"),
        };
        // How wide a letter of some scripts is, only the terminal knows: such a
        // line has no right border rather than a wrong one.
        if text.chars().all(|c| c < '\u{300}' || ('\u{370}'..='\u{482}').contains(&c) || ('\u{2010}'..='\u{2026}').contains(&c)) {
            format!("!!! ║ {text}{} ║ !!!", " ".repeat(width.saturating_sub(text.chars().count())))
        } else {
            format!("!!! ║ {text}")
        }
    }
}

/// Lines of at most `width` characters. Nothing is cut: a word that is longer
/// goes on in the next line. What stands between the two signs of
/// [`koval_lang::plain::contained`] is put between them again in each line.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = Line::default();
    let mut word: Vec<char> = Vec::new();
    for c in text.chars().chain([' ']) {
        if c != ' ' {
            word.push(c);
            continue;
        }
        let wide = word.iter().filter(|c| !is_sign(**c)).count();
        if line.wide > 0 && line.wide + 1 + wide > width {
            line.end(&mut lines);
        } else if line.wide > 0 {
            line.push(' ');
        }
        for c in word.drain(..) {
            // An accent stays with its letter.
            if line.wide >= width && !is_sign(c) && !is_mark(c) {
                line.end(&mut lines);
            }
            line.push(c);
        }
    }
    if line.wide > 0 {
        line.end(&mut lines);
    }
    lines
}

fn is_sign(c: char) -> bool {
    matches!(c, '\u{2068}' | '\u{2069}')
}

fn is_mark(c: char) -> bool {
    koval_lang::unicode::within(koval_lang::unicode::MARKS, c)
}

#[derive(Default)]
struct Line {
    text: String,
    wide: usize,
    /// Between the two signs.
    inside: bool,
}

impl Line {
    fn push(&mut self, c: char) {
        match c {
            '\u{2068}' => self.inside = true,
            '\u{2069}' => self.inside = false,
            _ => self.wide += 1,
        }
        self.text.push(c);
    }

    fn end(&mut self, lines: &mut Vec<String>) {
        let mut text = std::mem::take(&mut self.text);
        if self.inside {
            text.push('\u{2069}');
            self.text.push('\u{2068}');
        }
        lines.push(text);
        self.wide = 0;
    }
}

/// One line of a stranger on root's terminal.
pub fn plain(s: &str) -> String {
    let clean: String = s.chars().map(|c| if c != '\n' && invisible(c) { '\u{fffd}' } else { c }).collect();
    koval_lang::plain::contained(&clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn langs() -> [Lang; 2] {
        [Lang::ENGLISH, Lang::find("pl").unwrap()]
    }

    /// What stands in the frame, without the frame.
    fn inside(frame: &str) -> String {
        let mut all = String::new();
        for l in frame.lines().filter(|l| l.contains('║')) {
            let l = l.strip_prefix("!!! ║ ").unwrap();
            all += l.strip_suffix(" ║ !!!").unwrap_or(l).trim();
            all.push(' ');
        }
        all
    }

    #[test]
    fn every_box_has_all_its_parts_and_keeps_its_border() {
        let digest = format!("sha384:{}", "ab".repeat(48));
        let text = format!("KOVAL server x: dangerous act y.\n\nDigest: {digest}\n\nName: zażółć gęślą jaźń.");
        for kind in &danger().boxes {
            for lang in langs() {
                for columns in [20, 60, 80, 88, 200] {
                    let s = Subject { key: &kind.key, name: "doctor 0.1.0", id: "doctor", text: &text };
                    let f = frame(&s, lang, columns, false).unwrap();
                    let wide: Vec<usize> = f.lines().map(|l| l.chars().count()).collect();
                    assert!(wide.iter().all(|w| *w == wide[0]) && wide[0] <= columns.max(LEAST + AROUND) && wide[0] <= 88, "{f}");
                    assert!(f.lines().all(|l| l.starts_with("!!! ") && l.ends_with(" !!!")), "readable without colour");
                    // Nothing is cut, also not in the longest word.
                    let all = inside(&f).split_whitespace().collect::<String>();
                    let gone = |t: &str| t.split_whitespace().collect::<String>().replace("{name}", "doctor0.1.0").replace("{id}", "doctor");
                    for part in [&digest, kind.head.show(lang), kind.wrong.show(lang), kind.undo.show(lang), danger().not.show(lang), danger().recorded.show(lang), danger().title.show(lang)] {
                        assert!(all.replace('-', "").contains(&gone(part).replace('-', "")), "{part}\n{f}");
                    }
                    assert_eq!(all.contains(&gone(danger().last.show(lang))), kind.last, "{}", kind.key);
                    assert!(!all.contains('{') && all.contains(&gone(&kind.word("{name}"))), "{f}");
                    assert!(!f.contains('\x1b') && frame(&s, lang, columns, true).unwrap().contains("\x1b[1;31m"));
                }
            }
        }
    }

    #[test]
    fn a_text_that_is_not_seen_whole_has_no_frame() {
        let of = |name: &str, text: &str| frame(&Subject { key: "plugin.authorize", name, id: "x", text }, Lang::ENGLISH, 80, false);
        assert!(of("x 1", "Good.").is_some());
        for bad in ["a\u{200b}b", "\u{202e}abc", "\u{1b}[2J", "tab\tx", "\u{5d0} 12", "a\u{300}\u{300}\u{300}\u{300}\u{300}", "\u{2800}"] {
            assert!(of("x 1", bad).is_none(), "{bad:?}");
            assert!(of(bad, "Good.").is_none(), "{bad:?}");
        }
        assert!(of("x\n1", "Good.").is_none());
    }

    /// Written from the right, and longer than a line: each line keeps its own
    /// order, and nothing gets lost.
    #[test]
    fn a_name_written_from_the_right_wraps_whole() {
        let name = "\u{5d0}\u{5d1}\u{5d2} ".repeat(60);
        let text = format!("The plugin says of itself: \"{}\" and more.", koval_lang::plain::contained(name.trim()));
        for columns in [40, 80] {
            let f = frame(&Subject { key: "plugin.authorize", name: "x 1", id: "x", text: &text }, Lang::ENGLISH, columns, false).unwrap();
            assert!(is_seen_whole(&f));
            assert_eq!(f.matches('\u{5d0}').count(), 60);
            assert!(f.lines().filter(|l| l.contains('\u{5d0}')).all(|l| l.contains('\u{2068}') && l.contains('\u{2069}')));
            assert!(f.lines().all(|l| l.chars().filter(|c| !is_sign(*c)).count() <= columns), "{f}");
        }
    }
}
