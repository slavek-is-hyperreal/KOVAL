//! Texts for people in English and Polish.
//!
//! Both texts stand next to each other at the place that uses them ([`text!`],
//! [`say!`]), so that a change of one is seen beside the other. Machine
//! output (`--json`, error codes, field names) is English only and never
//! depends on the language. The front end chooses once, with [`set`]; until
//! then, and in every library test, the language is English.

use std::sync::atomic::{AtomicBool, Ordering};

static POLISH: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    English,
    Polish,
}

impl Lang {
    /// The POSIX rule: the first of LC_ALL, LC_MESSAGES and LANG that is set and not empty decides.
    pub fn from_locale(lc_all: Option<&str>, lc_messages: Option<&str>, lang: Option<&str>) -> Lang {
        let name = [lc_all, lc_messages, lang].into_iter().flatten().find(|v| !v.is_empty()).unwrap_or("");
        let language = name.split(['_', '.', '@', '-']).next().unwrap_or("");
        if language.eq_ignore_ascii_case("pl") {
            Lang::Polish
        } else {
            Lang::English
        }
    }

    pub fn from_env() -> Lang {
        let get = |k: &str| std::env::var(k).ok();
        Lang::from_locale(get("LC_ALL").as_deref(), get("LC_MESSAGES").as_deref(), get("LANG").as_deref())
    }
}

pub fn set(lang: Lang) {
    POLISH.store(lang == Lang::Polish, Ordering::Relaxed);
}

pub fn polish() -> bool {
    POLISH.load(Ordering::Relaxed)
}

/// A message in both languages; without a Polish text the English one is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub en: String,
    pub pl: Option<String>,
}

impl Text {
    pub fn both(en: impl Into<String>, pl: impl Into<String>) -> Text {
        Text { en: en.into(), pl: Some(pl.into()) }
    }
}

impl From<String> for Text {
    fn from(en: String) -> Text {
        Text { en, pl: None }
    }
}

impl From<&str> for Text {
    fn from(en: &str) -> Text {
        en.to_string().into()
    }
}

/// `text!("English {x}", "Polish {x}")`: a [`Text`]; the arguments serve both.
#[macro_export]
macro_rules! text {
    ($en:literal, $pl:literal $(, $arg:expr)* $(,)?) => {
        $crate::lang::Text::both(format!($en $(, $arg)*), format!($pl $(, $arg)*))
    };
}

/// `say!("English {x}", "Polish {x}")`: the `String` in the chosen language.
#[macro_export]
macro_rules! say {
    ($en:literal, $pl:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::polish() { format!($pl $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

/// Chooses between two fixed texts.
pub fn pick(en: &'static str, pl: &'static str) -> &'static str {
    if polish() {
        pl
    } else {
        en
    }
}

/// The Polish text of the usual I/O errors; others keep the system's text.
pub fn io_pl(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => "nie ma takiego pliku ani katalogu".to_string(),
        PermissionDenied => "brak uprawnień".to_string(),
        AlreadyExists => "taki plik już istnieje".to_string(),
        StorageFull => "brak miejsca na dysku".to_string(),
        _ => e.to_string(),
    }
}

/// "1 plik", "2 pliki", "5 plików".
pub fn plural_pl<'a>(n: u64, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    match (n, n % 10, n % 100) {
        (1, _, _) => one,
        (_, 2..=4, h) if !(12..=14).contains(&h) => few,
        _ => many,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_locale_variable_that_is_set_decides() {
        let l = Lang::from_locale;
        assert_eq!(l(None, None, Some("pl_PL.UTF-8")), Lang::Polish);
        assert_eq!(l(Some(""), None, Some("pl")), Lang::Polish);
        assert_eq!(l(Some("C"), None, Some("pl_PL.UTF-8")), Lang::English);
        assert_eq!(l(None, Some("pl_PL"), Some("en_US.UTF-8")), Lang::Polish);
        assert_eq!(l(None, None, None), Lang::English);
        // Plattdüütsch-like and made-up names are not Polish.
        assert_eq!(l(None, None, Some("plx_XX")), Lang::English);
    }

    #[test]
    fn a_text_carries_both_languages() {
        let n = 3;
        let t = text!("{n} files in {}", "{n} pliki w {}", "/x");
        assert_eq!((t.en.as_str(), t.pl.as_deref()), ("3 files in /x", Some("3 pliki w /x")));
        assert_eq!(say!("yes", "tak"), "yes");
    }

    #[test]
    fn polish_plurals() {
        let p = |n| plural_pl(n, "plik", "pliki", "plików");
        for (n, want) in [(0, "plików"), (1, "plik"), (2, "pliki"), (5, "plików"), (12, "plików"), (21, "plików"), (22, "pliki"), (113, "plików")] {
            assert_eq!(p(n), want, "{n}");
        }
    }
}
