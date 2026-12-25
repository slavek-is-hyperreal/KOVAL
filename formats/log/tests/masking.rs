use base64::engine::general_purpose::{STANDARD, URL_SAFE};
use base64::Engine as _;
use koval_log::event::*;
use koval_log::mask::{Masker, MASK, MAX_FOREIGN};

const SECRET: &str = "s3cr3t-Value/with+odd=chars!";
const TOKEN: &str = "koval_0123456789abcdef_fedcba9876543210fedcba9876543210";

fn known() -> Masker {
    let mut m = Masker::new();
    m.learn(SECRET);
    m
}

/// Neither the secret nor a long piece of it, also after taking apart what
/// the input was made of.
#[track_caller]
fn gone(out: &str, secret: &str) {
    let squeezed: String = out.chars().filter(|c| !c.is_whitespace() && *c != '\u{200b}').collect();
    assert!(!squeezed.contains(&secret[..10]) && !squeezed.contains(&secret[secret.len() - 10..]), "{out}");
    assert!(out.contains(MASK), "{out}");
}

#[test]
fn known_secrets_in_every_form() {
    let m = known();
    gone(&m.text(&format!("x {SECRET} y")), SECRET);
    // base64, both alphabets, all three alignments, inside a longer text
    for lead in ["", "a", "ab", "user:"] {
        for engine in [&STANDARD, &URL_SAFE] {
            let enc = engine.encode(format!("{lead}{SECRET} tail"));
            let out = m.text(&format!("see {enc} here"));
            assert!(out.contains(MASK), "{lead}: {out}");
            // what is left decodes to nothing of the secret
            let inner = &engine.encode(SECRET)[4..20];
            assert!(!out.contains(inner), "{out}");
        }
    }
    // percent form, full and partial, either case
    let full: String = SECRET.bytes().map(|b| format!("%{b:02X}")).collect();
    for form in [full.clone(), full.to_lowercase(), SECRET.replace('/', "%2F").replace('+', "%2b")] {
        let out = m.text(&format!("u?q={form}&z=1"));
        assert!(out.contains(MASK) && !out.contains("%63%72") && !out.contains("odd"), "{out}");
    }
    // hex
    assert!(m.text(&koval_log::hex(SECRET.as_bytes())).contains(MASK));
    // split over lines, indented, with invisible characters
    for apart in ["\n", "\r\n    ", "\u{200b}", " "] {
        let split = format!("{}{apart}{}{apart}{}", &SECRET[..5], &SECRET[5..19], &SECRET[19..]);
        gone(&m.text(&format!("before {split} after")), SECRET);
    }
    // ordinary text stays
    assert_eq!(m.text("the webhook answered 500\nsecond line"), "the webhook answered 500\nsecond line");
}

#[test]
fn shapes_without_knowing_the_secret() {
    let m = Masker::new();
    let jwt = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJlLXZhbHVl";
    let key = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n-----END PRIVATE KEY-----";
    for (text, hidden) in [
        (format!("token is {TOKEN}."), "fedcba98"),
        (format!("token is {}\n{}", &TOKEN[..20], &TOKEN[20..]), "fedcba98"),
        ("pass kip_00aa11bb22cc33dd".into(), "00aa11bb"),
        (format!("got {jwt} back"), "c2lnbmF0"),
        (format!("my key:\n{key}\nbye"), "MIIEvQ"),
        ("-----BEGIN RSA PRIVATE KEY-----\nMIIBOgIBAAJBAK".into(), "MIIBOg"),
        ("-----BEGIN-----BEGIN PRIVATE KEY-----\nMIIBVQIBADAN".into(), "MIIBVQ"),
        ("Authorization: Bearer abc.def".into(), "abc.def"),
        ("authorization=Basic dXNlcjpwdw==".into(), "dXNlcjpw"),
        ("sent Bearer Zm9vYmFyYmF6MTIz".into(), "Zm9vYmFy"),
        ("https://joe:hunter22@example.org/x".into(), "hunter22"),
        ("GET /x?token=abcd1234&page=2".into(), "abcd1234"),
        (r#"{"password": "correct-horse"}"#.into(), "correct-horse"),
        ("code=WXYZ2345".into(), "WXYZ2345"),
        ("it is BU5DU-69TP4-WZ5J5-9UJQM now".into(), "69TP4"),
    ] {
        let out = m.text(&text);
        assert!(out.contains(MASK) && !out.contains(hidden), "{text:?} -> {out:?}");
        assert_eq!(m.text(&out), out, "a second pass changes nothing");
    }
    // only in strangers' words: codes and long random strings
    let random = "q7Rk2mVn9xLp4tYw8sBd1fGh6jZc3aQe5uNo0iMk";
    let hex = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b";
    for s in ["type ABCD-2345 now", random, hex, &format!("/hooks/T0000/{random}")] {
        assert!(m.foreign(s).contains(MASK), "{s}");
    }
    assert_eq!(m.text(hex), hex, "a digest of ours stays");
    for plain in ["/api/v1/projects/12345678/messages", "scanner returned findings, normal size", "koval_log is a crate"] {
        assert_eq!(m.foreign(plain), plain);
    }
}

#[test]
fn strangers_words_are_one_clean_short_line() {
    let m = known();
    let forged = "ok\"}\n{\"v\":1,\"class\":\"lasting\",\"seq\":1,\"event\":\"act.done\"}\u{1b}[31m\u{202e}";
    let out = m.foreign(forged);
    assert!(!out.contains('\n') && !out.contains('\u{1b}') && !out.contains('\u{202e}'));
    assert_eq!(m.foreign(&"é".repeat(2000)).chars().count(), MAX_FOREIGN);
    // masked before cut: a secret across the 500th character
    let across = format!("{}{SECRET}", "a ".repeat(245));
    assert!(!m.foreign(&across).contains("s3cr3t"));
    // a whole output is masked as one, then cut into lines
    let out = format!("start\n{}\n{}\nend\n\nlast", &SECRET[..14], &SECRET[14..]);
    let (lines, more) = m.foreign_lines(&out, 3);
    assert_eq!((lines.len(), more), (3, 0));
    assert!(!lines.concat().contains("s3cr3t") && !lines.concat().contains("odd"), "{lines:?}");
    let (lines, more) = m.foreign_lines(&"x\n".repeat(1000), 200);
    assert_eq!((lines.len(), more), (200, 800));
    let (says, _) = Foreign::says(&m, "one\ntwo", 200);
    assert_eq!(says.len(), 2);
}

#[test]
fn the_edge_of_the_input_bound_leaks_no_half() {
    let m = known();
    let big = format!("{}{SECRET} and more", "a\n".repeat((1 << 19) - 5));
    assert!(!m.text(&big).contains("s3cr3t"));
}

#[test]
fn the_last_guard_over_free_names_spares_the_form() {
    let mut m = known();
    m.learn("job-9999-secret");
    // a weak secret that is also a word of the form
    m.learn("ordinary");
    let at = Place { seq: 1, id: "a", millis: 0, prev: "p", nonce: "n" };
    let event = Event::Changed { kind: Subject::Setting, what: Ident::new("job-9999-secret").unwrap() };
    let line = encode(&m, &Entry::default(), &event, &at);
    assert!(!line.contains("9999") && line.contains(MASK), "{line}");
    let line = encode(&m, &Entry::default(), &Event::JobCreated {}, &at);
    assert!(line.contains(r#""class":"ordinary""#), "{line}");
}

/// Eight times the text takes about eight times as long, not sixty-four.
#[test]
fn a_hostile_text_takes_time_by_its_length() {
    let m = known();
    let took = |piece: &str, bytes: usize| {
        let text = piece.repeat(bytes / piece.len());
        let start = std::time::Instant::now();
        m.text(&text);
        m.foreign(&text);
        start.elapsed()
    };
    for piece in ["eyJ", "koval_", "kip_", "key=", "authorization:", "-----BEGIN", "://a:", "s3cr3t-Valu", "%41"] {
        let (small, large) = (took(piece, 1 << 13), took(piece, 1 << 16));
        assert!(large < small * 24 + std::time::Duration::from_millis(300), "{piece}: {small:?} -> {large:?}");
    }
}

#[test]
fn credentials_as_a_person_may_type_them() {
    let m = known();
    for (text, hidden) in [
        ("bu5du-69tp4-wz5j5-9ujqm", "69tp4"),
        ("BU5DU69TP4WZ5J59UJQM", "69TP4"),
        ("BU5DU 69TP4 WZ5J5 9UJQM", "69TP4"),
        ("type abcd-2345 now", "2345"),
        ("type ABCD 2345 now", "2345"),
    ] {
        let out = m.foreign(text);
        assert!(out.contains(MASK) && !out.contains(hidden), "{text:?} -> {out:?}");
    }
    for (text, hidden) in [
        (r#"{"password": "alpha beta"}"#, "beta"),
        ("password = hunter22", "hunter22"),
        ("{'password': 'hunter22'}", "hunter22"),
        ("sent Bearer  Zm9vYmFyYmF6MTIz", "Zm9vYmFy"),
        ("Bearer\tZm9vYmFyYmF6MTIz", "Zm9vYmFy"),
    ] {
        let out = m.text(text);
        assert!(out.contains(MASK) && !out.contains(hidden), "{text:?} -> {out:?}");
    }
    let mixed: String = koval_log::hex(SECRET.as_bytes()).chars().enumerate().map(|(i, c)| if i % 2 == 0 { c.to_ascii_uppercase() } else { c }).collect();
    assert!(m.text(&mixed).contains(MASK), "{mixed}");
    // ordinary names stay, and the core's own ids
    for plain in ["test-data", "wave tests here", "rusty-cargo-tests-bench"] {
        assert_eq!(m.foreign(plain), plain);
    }
    assert_eq!(m.text("sha384:0123456789abcdef0123456789abcdef"), "sha384:0123456789abcdef0123456789abcdef");
    assert!(Ident::new("sha384:0123456789abcdef2345abcd23456789").is_some());
}
