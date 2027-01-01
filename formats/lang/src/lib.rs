//! Texts for people, in any language there is a file for.
//!
//! Every part of Koval, and every plugin, brings its own translations: a
//! crate declares them once in its root,
//!
//! ```ignore
//! koval_lang::languages!("pl");
//! ```
//!
//! and keeps them in its own directory, `lang/pl.po` (the gettext format, so
//! Poedit and Weblate open it). A new language of a part is a new file there
//! and one more code in that line. Without the declaration a crate that uses
//! [`text!`], [`tr!`] or [`word!`] does not compile. Two parts may translate the
//! same English word differently, and a part may know a language that another
//! one lacks: a text without a translation is shown in English.
//!
//! The English text stands in the code and is its own key. `scripts/lang.py`
//! collects the texts of every part into its files; the CI fails when one is
//! not up to date or a Polish text is missing.
//!
//! Machine output (`--json`, error codes, field names) is English only and
//! never depends on the language.
//!
//! - [`text!`]: a [`Text`], shown later in the reader's language (errors);
//! - [`tr!`]: a `String` in the language of this process ([`set`]);
//! - [`word!`]: a fixed text without arguments, as `&'static str`.
//!
//! Arguments have names, because languages order them differently:
//! `tr!("{count} files in {dir}", count = n, dir)`.

pub mod plain;
pub mod unicode;

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// Declares the languages of a crate, in its root: `languages!("pl", "de")`.
#[macro_export]
macro_rules! languages {
    ($($code:literal),* $(,)?) => {
        /// The translations of this crate.
        pub static LANGUAGES: $crate::Languages =
            $crate::Languages::new(&[$(($code, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/lang/", $code, ".po")))),*]);
    };
}

/// `text!("{count} files in {dir}", count = n, dir)`.
// `crate` is meant: the translations of the crate that uses the macro.
#[allow(clippy::crate_in_macro_def)]
#[macro_export]
macro_rules! text {
    ($en:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {{
        // Never called: format! compares the names in the text with the arguments.
        let _ = |$($name: &str),*| format!($en $(, $name = $name)*);
        // `crate` is the crate that uses the macro: its own translations.
        $crate::Text::new(&crate::LANGUAGES, $en, vec![$((stringify!($name), $crate::IntoArg::arg($crate::text!(@ $name $(= $value)?)))),*])
    }};
    (@ $name:ident) => { &$name };
    (@ $name:ident = $value:expr) => { &$value };
}

/// Like [`text!`], as a `String` in the language of this process.
#[macro_export]
macro_rules! tr {
    ($($t:tt)*) => { $crate::text!($($t)*).show($crate::current()) };
}

/// A fixed text in the language of this process.
// `crate` is meant: the translations of the crate that uses the macro.
#[allow(clippy::crate_in_macro_def)]
#[macro_export]
macro_rules! word {
    ($en:literal) => {
        crate::LANGUAGES.lookup($crate::current(), $en).unwrap_or($en)
    };
}

/// Marks a fixed text that is stored in English (in a document) and translated
/// only when it is shown, with [`Languages::lookup`]. Gives the text itself.
#[macro_export]
macro_rules! known {
    ($en:literal) => {
        $en
    };
}

/// A language code of two or three letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lang(u32);

/// The language of this process; until [`set`], and in library tests, English.
static CURRENT: AtomicU32 = AtomicU32::new(Lang::ENGLISH.0);

impl Lang {
    pub const ENGLISH: Lang = Lang(u32::from_be_bytes([0, 0, b'e', b'n']));

    /// By code (`pl`) or locale name (`pl_PL.UTF-8`, `pl-PL`, `C`).
    pub fn find(name: &str) -> Option<Lang> {
        let code = name.split(['_', '.', '@', '-']).next().unwrap_or("").to_ascii_lowercase();
        match code.as_bytes() {
            b"c" | b"posix" => Some(Lang::ENGLISH),
            b if (2..=3).contains(&b.len()) && b.iter().all(u8::is_ascii_lowercase) => Some(Lang(b.iter().fold(0, |n, c| n << 8 | u32::from(*c)))),
            _ => None,
        }
    }

    /// KOVAL_LANG, else the POSIX rule: the first of LC_ALL, LC_MESSAGES and
    /// LANG that is set and not empty decides.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Lang {
        ["KOVAL_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| get(k))
            .find(|v| !v.is_empty())
            .and_then(|v| Lang::find(&v))
            .unwrap_or(Lang::ENGLISH)
    }

    pub fn from_env() -> Lang {
        Lang::from_lookup(&|k| std::env::var(k).ok())
    }

    pub fn code(self) -> String {
        self.0.to_be_bytes().iter().filter(|b| **b != 0).map(|b| char::from(*b)).collect()
    }
}

/// The translations of one part, read on first use.
pub struct Languages {
    files: &'static [(&'static str, &'static str)],
    read: OnceLock<HashMap<Lang, HashMap<String, &'static str>>>,
}

impl Languages {
    pub const fn new(files: &'static [(&'static str, &'static str)]) -> Languages {
        Languages { files, read: OnceLock::new() }
    }

    /// Code and content of every file.
    pub fn files(&self) -> &'static [(&'static str, &'static str)] {
        self.files
    }

    /// The translation of an English text, if there is one.
    pub fn lookup(&self, lang: Lang, english: &str) -> Option<&'static str> {
        if lang == Lang::ENGLISH {
            return None;
        }
        let all = self.read.get_or_init(|| {
            let keep = |(id, text): (String, String)| (id, &*Box::leak(text.into_boxed_str()));
            self.files.iter().filter_map(|(code, po)| Some((Lang::find(code)?, read_po(po).into_iter().map(keep).collect()))).collect()
        });
        all.get(&lang)?.get(english).copied()
    }

    /// For the test of a part: what is wrong with its files. Every
    /// translation uses exactly the arguments of its text.
    pub fn faults(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (code, po) in self.files {
            let mut seen = std::collections::HashSet::new();
            for (id, text) in read_po(po) {
                if names(&id) != names(&text) || id.ends_with('\n') != text.ends_with('\n') {
                    out.push(format!("{code}: other arguments or line end: {id}"));
                }
                if !seen.insert(id.clone()) {
                    out.push(format!("{code}: twice: {id}"));
                }
            }
        }
        out
    }
}

pub fn set(lang: Lang) {
    CURRENT.store(lang.0, Ordering::Relaxed);
}

pub fn current() -> Lang {
    Lang(CURRENT.load(Ordering::Relaxed))
}

/// An argument of a [`Text`]: a value, or a text that is translated with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Plain(String),
    Text(Text),
}

pub trait IntoArg {
    fn arg(&self) -> Arg;
}

impl<T: Display + ?Sized> IntoArg for T {
    fn arg(&self) -> Arg {
        Arg::Plain(self.to_string())
    }
}

impl IntoArg for Text {
    fn arg(&self) -> Arg {
        Arg::Text(self.clone())
    }
}

/// A message that can be shown in every language of the part it comes from.
#[derive(Clone)]
pub struct Text {
    /// None: text from outside (a server's answer), shown as it is, or in
    /// the translation that came with it.
    from: Option<&'static Languages>,
    english: String,
    args: Vec<(&'static str, Arg)>,
    given: Vec<(Lang, String)>,
}

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        (self.from.is_some(), &self.english, &self.args) == (other.from.is_some(), &other.english, &other.args)
    }
}

impl Eq for Text {}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Text({:?})", self.english())
    }
}

impl Text {
    /// Used by [`text!`], which also checks the names at compile time.
    pub fn new(from: &'static Languages, english: &str, args: Vec<(&'static str, Arg)>) -> Text {
        Text { from: Some(from), english: english.to_string(), args, given: Vec::new() }
    }

    pub fn verbatim(text: impl Into<String>) -> Text {
        Text::given(text, Vec::new())
    }

    /// A text from outside that came with its translations.
    pub fn given(english: impl Into<String>, translations: Vec<(Lang, String)>) -> Text {
        Text { from: None, english: english.into(), args: Vec::new(), given: translations }
    }

    pub fn show(&self, lang: Lang) -> String {
        let Some(from) = self.from else {
            return self.given.iter().find(|(l, _)| *l == lang).map_or(&self.english, |(_, t)| t).clone();
        };
        let args: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(name, a)| {
                let value = match a {
                    Arg::Plain(s) => s.clone(),
                    Arg::Text(t) => t.show(lang),
                };
                (*name, value)
            })
            .collect();
        fill(from.lookup(lang, &self.english).unwrap_or(&self.english), &args)
    }

    /// Replaces a secret by `***` in the text and its arguments.
    pub fn remove(&mut self, secret: &str) {
        if self.from.is_none() {
            self.english = self.english.replace(secret, "***");
            self.given.iter_mut().for_each(|(_, t)| *t = t.replace(secret, "***"));
        }
        for (_, a) in &mut self.args {
            match a {
                Arg::Plain(s) => *s = s.replace(secret, "***"),
                Arg::Text(t) => t.remove(secret),
            }
        }
    }

    pub fn english(&self) -> String {
        self.show(Lang::ENGLISH)
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        Text::verbatim(s)
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        Text::verbatim(s)
    }
}

/// Puts the arguments into `{name}`; `{{` and `}}` are braces. A name without
/// an argument stays as written: a bad translation must not end the program.
fn fill(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let (brace, tail) = (&rest[i..i + 1], &rest[i + 1..]);
        if let Some(after) = tail.strip_prefix(brace) {
            out.push_str(brace);
            rest = after;
            continue;
        }
        let arg = tail.split_once('}').and_then(|(name, after)| args.iter().find(|(n, _)| *n == name).map(|(_, v)| (v, after)));
        match arg {
            Some((value, after)) if brace == "{" => {
                out.push_str(value);
                rest = after;
            }
            _ => {
                out.push_str(brace);
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

languages!("pl");

/// The usual I/O errors as translatable texts; others keep the system's text.
pub fn io(e: &std::io::Error) -> Text {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => text!("no such file or directory"),
        PermissionDenied => text!("permission denied"),
        AlreadyExists => text!("the file already exists"),
        StorageFull => text!("no space left on the disk"),
        _ => Text::verbatim(e.to_string()),
    }
}

/// The entries of a .po file that have a translation and are not "fuzzy".
pub fn read_po(po: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let (mut id, mut text, mut in_text, mut fuzzy) = (String::new(), String::new(), false, false);
    let mut end = |id: &mut String, text: &mut String, fuzzy: &mut bool| {
        let (i, t) = (std::mem::take(id), std::mem::take(text));
        if !i.is_empty() && !t.is_empty() && !*fuzzy {
            out.push((i, t));
        }
        *fuzzy = false;
    };
    for line in po.lines().map(str::trim) {
        if let Some(flags) = line.strip_prefix("#,") {
            if in_text {
                end(&mut id, &mut text, &mut fuzzy);
                in_text = false;
            }
            fuzzy = flags.contains("fuzzy");
        } else if let Some(s) = line.strip_prefix("msgid ") {
            if in_text {
                end(&mut id, &mut text, &mut fuzzy);
            }
            in_text = false;
            id = unquote(s);
        } else if let Some(s) = line.strip_prefix("msgstr ") {
            in_text = true;
            text = unquote(s);
        } else if line.starts_with('"') {
            if in_text { &mut text } else { &mut id }.push_str(&unquote(line));
        }
    }
    end(&mut id, &mut text, &mut fuzzy);
    out
}

fn unquote(s: &str) -> String {
    let s = s.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or("");
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            },
            (c, _) => out.push(c),
        }
    }
    out
}

/// The `{names}` of a text, sorted.
pub fn names(text: &str) -> Vec<String> {
    let plain = text.replace("{{", "").replace("}}", "");
    let mut v: Vec<String> = plain.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n.to_string()).collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(vars: &[(&str, &str)]) -> String {
        let get = |k: &str| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        Lang::from_lookup(&get).code()
    }

    #[test]
    fn the_first_variable_that_is_set_decides() {
        assert_eq!(from(&[("LANG", "pl_PL.UTF-8")]), "pl");
        assert_eq!(from(&[("LC_ALL", ""), ("LANG", "pl")]), "pl");
        assert_eq!(from(&[("LC_ALL", "C.UTF-8"), ("LANG", "pl_PL.UTF-8")]), "en");
        assert_eq!(from(&[("LC_MESSAGES", "pl_PL"), ("LANG", "en_US.UTF-8")]), "pl");
        assert_eq!(from(&[("KOVAL_LANG", "en"), ("LC_ALL", "pl_PL")]), "en");
        assert_eq!(from(&[("LANG", "de_DE")]), "de");
        assert_eq!(from(&[("LANG", "nonsense")]), "en");
        assert_eq!(from(&[]), "en");
    }

    #[test]
    fn arguments_have_names_and_may_change_places() {
        let args = [("a", "1".to_string()), ("b", "{a}".to_string())];
        assert_eq!(fill("{b} then {a}", &args), "{a} then 1");
        assert_eq!(fill("{{a}} {a}} {none} {", &args), "{a} 1} {none} {");
        let (n, dir) = (3, "/x");
        assert_eq!(text!("{count} files in {dir}", count = n, dir).english(), "3 files in /x");
        assert_eq!(text!("outer: {why}", why = text!("inner {n}", n)).english(), "outer: inner 3");
    }

    #[test]
    fn a_text_from_outside_keeps_the_translations_it_came_with() {
        let polish = Lang::find("pl").unwrap();
        let mut t = Text::given("no key abc", vec![(polish, "nie ma klucza abc".to_string())]);
        assert_eq!((t.english().as_str(), t.show(polish).as_str()), ("no key abc", "nie ma klucza abc"));
        assert_eq!(t.show(Lang::find("de").unwrap()), "no key abc");
        assert_eq!(text!("outer: {why}", why = t.clone()).show(polish), "outer: nie ma klucza abc");
        t.remove("abc");
        assert_eq!(t.show(polish), "nie ma klucza ***");
        assert_eq!(Text::verbatim("x").show(polish), "x");
    }

    #[test]
    fn a_text_inside_a_text_is_translated_too() {
        let e = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let t = text!("cannot fetch {url}: {e}", url = "u", e = io(&e));
        assert_eq!(t.english(), "cannot fetch u: permission denied");
        // The outer text belongs to no file of this crate, the inner one does.
        assert_eq!(t.show(Lang::find("pl").unwrap()), "cannot fetch u: brak uprawnień");
    }

    #[test]
    fn po_files_are_read_as_gettext_writes_them() {
        let po = "msgid \"\"\nmsgstr \"Language: xx\\n\"\n\n#: a.rs\nmsgid \"one \\\"q\\\"\"\nmsgstr \"\"\n\"jeden\\n\"\n\"dwa\"\n\n#, fuzzy\nmsgid \"old\"\nmsgstr \"x\"\n\nmsgid \"empty\"\nmsgstr \"\"\n\nmsgid \"last\"\nmsgstr \"ost\"\n";
        assert_eq!(read_po(po), [("one \"q\"".into(), "jeden\ndwa".into()), ("last".to_string(), "ost".to_string())]);
    }

    #[test]
    fn faulty_translations_are_found() {
        static BAD: Languages = Languages::new(&[("pl", "msgid \"a {x}\"\nmsgstr \"b {y}\"\n\nmsgid \"c\"\nmsgstr \"d\"\n\nmsgid \"c\"\nmsgstr \"e\"\n")]);
        assert_eq!(BAD.faults().len(), 2);
        assert_eq!(LANGUAGES.faults(), Vec::<String>::new());
    }
}
