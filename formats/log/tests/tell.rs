//! What a person reads.

mod common;
use common::*;
use koval_lang::Lang;
use koval_log::event::*;
use koval_log::record::Record;
use koval_log::tell::{clean, counted, quoted, story, tell, View};

const POLISH: &str = "pl";

#[test]
fn translations_fit_their_texts() {
    assert_eq!(koval_log::LANGUAGES.faults(), Vec::<String>::new());
}

#[test]
fn every_event_is_a_sentence_in_both_languages() {
    let pl = Lang::find(POLISH).unwrap();
    let mut log = Log::default();
    let mut own_words = Vec::new();
    for event in samples() {
        let r: Record = serde_json::from_str(&log.add(&Entry { plugin: entry().plugin.filter(|_| event.name().starts_with("plugin.") || event.name() == "access"), ..entry() }, &event)).unwrap();
        for view in [View::Own, View::Everybody] {
            let t = tell(&r, view);
            let (en, polish) = (counted(&t).show(Lang::ENGLISH), counted(&t).show(pl));
            assert!(!en.is_empty() && !en.contains('?') && t.time.len() == 19, "{}: {en}", r.event);
            if en == r.text {
                own_words.push(r.event.clone());
            } else {
                assert_ne!(en, polish, "{}", r.event);
            }
        }
        if view_names_nobody(&r) {
            assert!(!tell(&r, View::Own).who.show(Lang::ENGLISH).contains('7'), "{}", r.event);
        }
    }
    own_words.sort();
    own_words.dedup();
    // What a plugin does while it runs is told in the server's own words until it is written.
    assert!(own_words.iter().all(|e| ["start", "end", "permission.used", "file.in", "file.out", "answer", "refused", "send.asked", "send.done", "send.refused", "limit.hit", "says", "says.dropped"].contains(&e.as_str())), "{own_words:?}");
}

fn view_names_nobody(r: &Record) -> bool {
    r.person.is_some()
}

#[test]
fn a_hostile_line_stays_one_plain_line() {
    let bad = "\u{1b}[2J\u{9b}31m\r\n\u{202e}evil\u{200b}\u{7}";
    let line = serde_json::json!({
        "event": bad, "time": bad, "text": bad, "plugin": bad, "job": bad, "key": bad, "what": bad, "act": bad, "action": bad, "why": bad, "file": bad, "address": bad, "of": bad, "version": bad,
        "severity": bad, "foreign": {bad: format!("{bad}\" ok, project \"x\\")},
    });
    let mut all = Vec::new();
    for event in NAMES.iter().copied().chain([bad]) {
        let mut line = line.clone();
        line["event"] = event.into();
        let r: Record = serde_json::from_value(line).unwrap();
        let t = tell(&r, View::Everybody);
        for l in [Lang::ENGLISH, Lang::find(POLISH).unwrap()] {
            all.extend([counted(&t).show(l), t.who.show(l)]);
        }
        all.extend([t.time, t.severity, t.job.unwrap()]);
        for (k, v) in t.foreign {
            assert!(v.starts_with('"') && v.ends_with('"') && v.contains("\\\" ok") && v.ends_with("\\\\\""), "{v}");
            all.extend([k, v]);
        }
    }
    for s in all {
        assert!(s.chars().all(|c| !c.is_control() && !"\u{202e}\u{200b}".contains(c)) && s.len() < 2500, "{s:?}");
    }
    assert_eq!(clean("a\u{61c}\u{34f}b\u{3164}c\u{fe0f}", 9), "abc");
    assert_eq!((clean("abcdef", 4).as_str(), quoted("a\"b").as_str()), ("abc~", "\"a\\\"b\""));
}

#[test]
fn a_failed_build_stands_out() {
    let mut log = Log::default();
    let mut told = |result| tell(&serde_json::from_str(&log.add(&entry(), &Event::JobEnded { result, ms: 1, bytes: None })).unwrap(), View::Own).severity;
    assert_eq!((told(Outcome::Failed).as_str(), told(Outcome::Ok).as_str()), ("warn", "info"));
}

#[test]
fn the_same_question_again_is_told_once() {
    let access = |by: u64, allowed: bool| {
        let e = Entry { by: By::Person(by), ..Entry::default() };
        (e, Event::Access { action: Action::JobRead, scope: Scope::Own, allowed, role: None, what: None })
    };
    let mut log = Log::default();
    let mut lines = Vec::new();
    for (e, event) in [access(7, true), access(7, true), access(7, true), access(8, true), access(8, false), (entry(), Event::JobStarted {}), (entry(), Event::JobStarted {}), access(7, true)] {
        lines.push(serde_json::from_str::<Record>(&log.add(&e, &event)).unwrap());
    }
    let told = story(&lines, View::Everybody);
    assert_eq!(told.iter().map(|t| t.times).collect::<Vec<_>>(), [3, 1, 1, 1, 1, 1]);
    assert_eq!(counted(&told[0]).show(Lang::ENGLISH), "request allowed: reading a build and its log (3 times)");
    assert_eq!(told[0].time, tell(&lines[2], View::Everybody).time);
}

#[test]
fn a_plugin_is_named_with_its_version() {
    let mut log = Log::default();
    let r: Record = serde_json::from_str(&log.add(&entry(), &Event::PluginBlock {})).unwrap();
    let (id, version) = (r.plugin.clone().unwrap(), r.version.clone().unwrap());
    assert_eq!(tell(&r, View::Everybody).what.show(Lang::ENGLISH), format!("plugin {id} {version} BLOCKED"));
    let policy = Event::Changed { kind: Subject::Policy, what: Ident::new("plugins").unwrap() };
    let r: Record = serde_json::from_str(&log.add(&Entry { plugin: None, ..entry() }, &policy)).unwrap();
    assert!(tell(&r, View::Everybody).what.show(Lang::ENGLISH).contains("policy"));
}

#[test]
fn words_of_others_stay_between_their_marks() {
    // Two accents are writing; a pile of them would cover other lines.
    assert_eq!(quoted("a\u{300}\u{301}\u{302}\u{303}b"), "\"a\u{300}\u{301}b\"");
    // Letters written from the right turn round nothing that stands beside them.
    assert_eq!(quoted("\u{5d0}\u{5d1} x"), "\"\u{2068}\u{5d0}\u{5d1} x\u{2069}\"");
    assert_eq!(quoted("za\u{17c}\u{f3}\u{142}\u{107}"), "\"za\u{17c}\u{f3}\u{142}\u{107}\"");
}
