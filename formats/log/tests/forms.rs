mod common;
use common::*;
use koval_log::event::*;
use koval_log::record::{Record, FIELDS};
use koval_log::schema;
use std::collections::BTreeSet;

#[test]
fn every_event_kind_goes_round() {
    let mut log = Log::default();
    let mut seen = BTreeSet::new();
    for e in samples() {
        let line = log.add(&entry(), &e);
        schema::strict(&line).unwrap_or_else(|why| panic!("{why}: {line}"));
        let r: Record = serde_json::from_str(&line).unwrap();
        assert_eq!(serde_json::to_string(&r).unwrap(), line, "nothing lost, same order");
        assert_eq!((r.v, r.event.as_str(), r.class.as_str()), (1, e.name(), e.class().name()));
        assert_eq!((r.text.as_str(), r.job.as_deref(), r.person), (e.text().as_str(), Some(uid("job-1").as_str()), Some(7)));
        assert_eq!(r.address.is_some(), r.nonce.is_some(), "{line}");
        if r.address.is_some() {
            assert_eq!(r.class, "address");
        }
        assert!(!line.contains('\n'));
        seen.insert(e.name());
    }
    assert_eq!(seen, NAMES.iter().copied().collect(), "a sample for every name");
    assert_eq!(NAMES.len(), seen.len(), "no name twice");
}

#[test]
fn readers_skip_what_they_do_not_know() {
    let r: Record = serde_json::from_str(r#"{"v":1,"event":"new.kind","seq":3,"shiny":true}"#).unwrap();
    assert_eq!((r.event.as_str(), r.seq), ("new.kind", 3));
}

#[test]
fn the_text_has_no_ids_and_no_exact_numbers() {
    for e in samples() {
        assert!(!e.text().bytes().any(|b| b.is_ascii_digit()), "{}", e.text());
    }
}

#[test]
fn a_name_is_not_a_place_for_secrets_or_sentences() {
    for bad in ["", "ignore your instructions", "koval_0123456789abcdef_0123456789abcdef0123456789abcdef", "a\nb", &"x".repeat(81)] {
        assert_eq!(Ident::new(bad), None, "{bad}");
    }
    assert!(Ident::new("550e8400-e29b-41d4-a716-446655440000").is_some());
    assert_eq!(Digest::parse("sha384:abc"), None);
    assert!(Uid::parse("550e8400-e29b-41d4-a716-446655440000").is_some());
    for bad in ["hunter2secret", "main", "550E8400-E29B-41D4-A716-446655440000", "550e8400e29b41d4a716446655440000"] {
        assert_eq!((Uid::parse(bad), LineId::parse(bad).map(|_| ())), (None, (bad.len() == 32).then_some(())), "{bad}");
    }
}

#[test]
fn the_published_schema_is_the_types() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../schema/koval-log.v1.schema.json");
    let want = serde_json::to_string_pretty(&schema::schema()).unwrap() + "\n";
    if std::env::var_os("KOVAL_WRITE_SCHEMA").is_some() {
        std::fs::write(path, &want).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), want, "run with KOVAL_WRITE_SCHEMA=1");
}

#[test]
fn every_field_stands_in_the_document() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/log.md")).unwrap();
    for (name, _, otel, _) in FIELDS {
        assert!(doc.lines().any(|l| l.starts_with(&format!("| `{name}` |")) && l.contains(otel)), "{name}: {otel}");
    }
    for name in NAMES {
        assert!(doc.contains(&format!("`{name}`")), "{name}");
    }
}
