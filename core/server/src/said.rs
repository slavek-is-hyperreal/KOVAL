//! A sentence of the server about a build, in English and in Polish.
//!
//! Programs, the archive (`koval-swarog.json`) and the signed statement have
//! the English alone, so a [`Said`] is stored, compared and searched as its
//! English. The Polish goes beside it: `build_metadata.texts` and `error_text`
//! of a job's status (docs/api.md), where `koval` and the panel look it up.
//!
//! What only came as a `String` has no Polish: words of the project, of a
//! plugin, of LLVM, of the operating system, and sentences that nobody has
//! translated. It is then shown as it is.

use crate::acts::act::Line;
use koval_lang::{Arg, IntoArg, Lang, Text};
use serde_json::Value;

/// `text!` as a [`Said`].
macro_rules! said {
    ($($t:tt)*) => { $crate::said::Said::from(koval_lang::text!($($t)*)) };
}
pub(crate) use said;

/// It has no `Display`: in a `format!` the Polish would be lost without a
/// word. Use [`said!`], [`Said::join`], or `&*` where only English is wanted.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Said {
    en: String,
    /// The same as `en` where there is none.
    pl: String,
}

fn polish() -> Lang {
    Lang::find("pl").unwrap_or(Lang::ENGLISH)
}

impl Said {
    pub fn join<'a>(parts: impl IntoIterator<Item = &'a Said>, between: &str) -> Said {
        let (en, pl): (Vec<&str>, Vec<&str>) = parts.into_iter().map(|s| (s.en.as_str(), s.pl.as_str())).unzip();
        Said { en: en.join(between), pl: pl.join(between) }
    }

    /// A sentence without names that was stored as its English, or stands in a
    /// constant marked with `known!`.
    pub fn stored(english: &str) -> Said {
        Said { en: english.to_string(), pl: crate::LANGUAGES.lookup(polish(), english).unwrap_or(english).to_string() }
    }

    /// The same change to both.
    pub fn map(&self, change: impl Fn(&str) -> String) -> Said {
        Said { en: change(&self.en), pl: change(&self.pl) }
    }

    /// Other words in place of some, `(from, to)` in English and in Polish.
    pub fn with(&self, en: (&str, &str), pl: (&str, &str)) -> Said {
        Said { en: self.en.replace(en.0, en.1), pl: self.pl.replace(pl.0, pl.1) }
    }

    /// Adds to the end.
    pub fn push(&mut self, more: impl Into<Said>) {
        let more = more.into();
        self.en += &more.en;
        self.pl += &more.pl;
    }

    /// Both languages; nothing when there is only the English.
    pub fn line(&self) -> Option<Line> {
        (self.en != self.pl).then(|| Line { en: self.en.clone(), pl: self.pl.clone() })
    }
}

impl std::ops::Add<&Said> for Said {
    type Output = Said;
    fn add(mut self, more: &Said) -> Said {
        self.en += &more.en;
        self.pl += &more.pl;
        self
    }
}

impl std::ops::Deref for Said {
    type Target = str;
    fn deref(&self) -> &str {
        &self.en
    }
}

impl std::fmt::Debug for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.en.fmt(f)
    }
}

impl serde::Serialize for Said {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.en)
    }
}

impl From<Text> for Said {
    fn from(t: Text) -> Said {
        Said { en: t.english(), pl: t.show(polish()) }
    }
}

impl From<Line> for Said {
    fn from(l: Line) -> Said {
        Said { en: l.en, pl: l.pl }
    }
}

impl From<crate::plugins::Said> for Said {
    fn from(s: crate::plugins::Said) -> Said {
        Said { en: s.en, pl: s.pl }
    }
}

impl From<Said> for Box<dyn std::error::Error> {
    fn from(s: Said) -> Self {
        s.en.into()
    }
}

impl From<String> for Said {
    fn from(s: String) -> Said {
        Said { pl: s.clone(), en: s }
    }
}

impl From<&str> for Said {
    fn from(s: &str) -> Said {
        s.to_string().into()
    }
}

impl From<Said> for String {
    fn from(s: Said) -> String {
        s.en
    }
}

impl IntoArg for Said {
    fn arg(&self) -> Arg {
        Arg::Text(Text::given(self.en.as_str(), vec![(polish(), self.pl.clone())]))
    }
}

impl IntoArg for &Said {
    fn arg(&self) -> Arg {
        (**self).arg()
    }
}

impl<T: AsRef<str> + ?Sized> PartialEq<T> for Said {
    fn eq(&self, other: &T) -> bool {
        self.en == other.as_ref()
    }
}

/// Bytes of `texts` in one document. Beyond it a sentence has its English only.
const TEXTS_MAX: usize = 128 << 10;

/// Puts the sentences that have a Polish into `texts` of a document of build
/// metadata, each once.
pub fn add_texts<'a>(doc: &mut Value, sentences: impl IntoIterator<Item = &'a Said>) {
    let mut lines = doc["texts"].as_array().cloned().unwrap_or_default();
    let size = |l: &Value| [&l["en"], &l["pl"]].iter().filter_map(|t| t.as_str()).map(str::len).sum::<usize>();
    let mut room = TEXTS_MAX.saturating_sub(lines.iter().map(size).sum());
    let mut there: std::collections::BTreeSet<String> = lines.iter().filter_map(|l| l["en"].as_str().map(String::from)).collect();
    for line in sentences.into_iter().filter_map(Said::line) {
        let need = line.en.len() + line.pl.len();
        if need <= room && there.insert(line.en.clone()) {
            room -= need;
            lines.push(serde_json::json!(line));
        }
    }
    if !lines.is_empty() {
        doc["texts"] = lines.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_english_is_what_programs_get_and_the_polish_survives_nesting() {
        let inner = said!("the result holds no x86 program or library");
        let s = said!("ISA scan failed: {why}", why = inner);
        assert!(s == "ISA scan failed: the result holds no x86 program or library" && s.starts_with("ISA scan"));
        assert_eq!(serde_json::json!([s]), serde_json::json!(["ISA scan failed: the result holds no x86 program or library"]));
        let line = s.line().unwrap();
        assert!(!line.pl.contains("failed") && !line.pl.contains("result"), "{}", line.pl);
        assert!(Said::from("words of LLVM").line().is_none());
        assert_eq!(Said::join([&s, &"x".into()], "\n").line().unwrap().pl, format!("{}\nx", line.pl));
    }

    #[test]
    fn a_document_has_each_sentence_once_and_not_without_end() {
        let mut doc = serde_json::json!({ "schema": 1 });
        add_texts(&mut doc, [&Said::from("only English")]);
        assert_eq!(doc, serde_json::json!({ "schema": 1 }));
        let (s, long) = (said!("the result holds no x86 program or library"), Said { en: "e".repeat(TEXTS_MAX), pl: "p".into() });
        add_texts(&mut doc, [&s, &long, &s]);
        add_texts(&mut doc, [&s]);
        assert_eq!(doc["texts"], serde_json::json!([s.line().unwrap()]));
    }
}
