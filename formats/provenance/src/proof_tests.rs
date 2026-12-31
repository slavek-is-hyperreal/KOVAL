use super::*;

const SERVER: &str = "https://koval.example";
const NOW: i64 = 1_766_620_800;

fn key(n: u8) -> FactorKey {
    FactorKey::from_seed(&[n; SEED_LEN])
}

fn request() -> Request<'static> {
    Request { method: "POST", path: "/admin/x?a=1&b=2", body: sha384(b"{}"), token: sha384(b"token"), server: SERVER }
}

const ANNA: Person = Person { issuer: "https://id.example/realms/koval", subject: "1c9d" };

fn approve() -> Act<'static> {
    Act::Approve { wish: "482913", person: ANNA, snapshot: sha384(b"snapshot"), lang: "en", text: "Authorize doctor 0.1.0" }
}

fn confirm(k: &FactorKey, text: &str, act: &Act, now: i64) -> Result<KeyId, Refusal> {
    ActProof::read(text)?.verify(k.public_key(), act, SERVER, now, &memory())
}

/// A memory of a server that has run for long.
struct Old(Memory);
impl OneTime for Old {
    fn take(&self, key: &KeyId, nonce: &[u8; 24], time: i64, now: i64) -> Result<(), Refusal> {
        self.0.take_at(Duration::from_secs(9999), key, nonce, time, now)
    }
}
fn memory() -> Old {
    Old(Memory::new(NOW - 9999))
}

fn check(k: &FactorKey, text: &str, r: &Request, now: i64) -> Result<KeyId, Refusal> {
    RequestProof::read(text)?.verify(k.public_key(), Level::Full, r, now, &memory())
}

#[test]
fn a_request_proof_holds_once_for_its_request() {
    let (k, used) = (key(1), memory());
    for level in [Level::Full, Level::ReadOnly] {
        let text = k.sign_request(&request(), level, NOW).unwrap();
        assert!((6200..=6350).contains(&text.len()), "{}", text.len());
        assert!(text.bytes().all(|b| b.is_ascii_graphic()));
        let p = RequestProof::read(&text).unwrap();
        assert_eq!(p.key_id(), k.id());
        assert_eq!(p.verify(k.public_key(), level, &request(), NOW, &used), Ok(k.id()));
        assert_eq!(p.verify(k.public_key(), level, &request(), NOW, &used), Err(Refusal::Used));
    }
    // The same request again needs a new proof, and gets one.
    let (a, b) = (k.sign_request(&request(), Level::Full, NOW).unwrap(), k.sign_request(&request(), Level::Full, NOW).unwrap());
    assert_ne!(a, b);
}

#[test]
fn a_proof_for_another_request_is_refused() {
    let k = key(1);
    let text = k.sign_request(&request(), Level::Full, NOW).unwrap();
    assert!(check(&k, &text, &request(), NOW).is_ok());
    let r = request();
    for other in [
        Request { method: "PUT", ..r },
        Request { path: "/admin/x?a=1&b=3", ..r },
        Request { path: "/admin/x", ..r },
        Request { path: "/admin/x?b=2&a=1", ..r },
        Request { path: "/admin/x?a=1&b=2&", ..r },
        Request { path: "/admin/%78?a=1&b=2", ..r },
        Request { body: sha384(b""), ..r },
        Request { token: sha384(b"other"), ..r },
        Request { body: r.token, token: r.body, ..r },
        Request { server: "https://koval.example:8443", ..r },
        Request { server: "https://other.example", ..r },
    ] {
        assert_eq!(check(&k, &text, &other, NOW), Err(Refusal::Signature), "{other:?}");
    }
    assert_eq!(check(&key(2), &text, &request(), NOW), Err(Refusal::OtherKey));
}

/// What is left in a helper is another key than the lasting one, of one level.
#[test]
fn an_opened_part_has_its_own_key() {
    let k = key(1);
    for level in [Level::Full, Level::ReadOnly] {
        let (helper, proof) = key(1).open_part(ANNA, level, SERVER, NOW).unwrap();
        assert_ne!(helper.id(), k.id());
        assert_eq!((helper.id(), helper.level()), (KeyId::of(helper.public_key()), level));
        let text = helper.sign(&request(), NOW).unwrap();
        let p = RequestProof::read(&text).unwrap();
        assert_eq!(p.verify(helper.public_key(), level, &request(), NOW, &memory()), Ok(helper.id()));
        assert_eq!(check(&k, &text, &request(), NOW), Err(Refusal::OtherKey));

        // The lasting key says for whom, for which key and which level.
        let open = |person, level, session| confirm(&k, &proof, &Act::OpenPart { person, level, session }, NOW);
        assert_eq!(open(ANNA, level, helper.id()), Ok(k.id()));
        let other = if level == Level::Full { Level::ReadOnly } else { Level::Full };
        assert_eq!(open(ANNA, other, helper.id()), Err(Refusal::Signature));
        assert_eq!(open(ANNA, level, key(3).id()), Err(Refusal::Signature));
        assert_eq!(open(Person { subject: "other", ..ANNA }, level, helper.id()), Err(Refusal::Signature));
    }
    let id = || key(1).open_part(ANNA, Level::Full, SERVER, NOW).unwrap().0.id();
    assert_ne!(id(), id());
}

/// Whoever steals the key of a part can write any level. The level the part
/// was opened with counts.
#[test]
fn a_stolen_key_of_a_part_cannot_change_its_level() {
    for (opened, claimed) in [(Level::ReadOnly, Level::Full), (Level::Full, Level::ReadOnly)] {
        let (helper, _) = key(1).open_part(ANNA, opened, SERVER, NOW).unwrap();
        let verify = |level| {
            let text = helper.signing.request(&request(), level, NOW).unwrap();
            RequestProof::read(&text).unwrap().verify(helper.public_key(), opened, &request(), NOW, &memory())
        };
        assert_eq!(verify(claimed), Err(Refusal::OtherLevel));
        assert_eq!(verify(opened), Ok(helper.id()));
        // Another level written over a real proof does not hold either.
        let text = helper.sign(&request(), NOW).unwrap().replace(&format!(".{}.", opened.id()), &format!(".{}.", claimed.id()));
        assert_eq!(RequestProof::read(&text).unwrap().verify(helper.public_key(), claimed, &request(), NOW, &memory()), Err(Refusal::Signature));
    }
}

/// Fields cannot flow into each other: a border that moves changes the bytes.
#[test]
fn moved_borders_give_other_bytes() {
    let k = key(1).id();
    let m = |method, path| Request { method, path, ..request() }.message(&k, Level::Full, NOW, &[0; NONCE_LEN]);
    assert_ne!(m("GET", "/ab"), m("GETT", "/ab"));
    assert_ne!(fields(&[b"ab", b"c"]), fields(&[b"a", b"bc"]));
    assert_ne!(fields(&[b"ab", b""]), fields(&[b"", b"ab"]));
    assert_eq!(fields(&[b"ab", b""]), b"\0\0\0\x02ab\0\0\0\0");
}

#[test]
fn nothing_is_signed_or_accepted_for_a_request_that_is_no_request() {
    let (k, r) = (key(1), request());
    let good = k.sign_request(&r, Level::Full, NOW).unwrap();
    let long = format!("https://{}", "x".repeat(MAX_SERVER - 7));
    let long_path = format!("/{}", "a".repeat(MAX_PATH));
    assert!(k.sign_request(&Request { path: &long_path[1..].replacen('a', "/", 1), ..r }, Level::Full, NOW).is_ok());
    for bad in [
        Request { method: "", ..r },
        Request { method: "post", ..r },
        Request { method: "GET /", ..r },
        Request { path: "", ..r },
        Request { path: "admin", ..r },
        Request { path: "/a b", ..r },
        Request { path: "/a#b", ..r },
        Request { path: "/a\r\nb", ..r },
        Request { path: "/ł", ..r },
        Request { server: "", ..r },
        Request { server: "https://koval.example ", ..r },
        Request { server: &long, ..r },
        Request { path: &long_path, ..r },
    ] {
        assert!(k.sign_request(&bad, Level::Full, NOW).is_err(), "{bad:?}");
        assert_eq!(check(&k, &good, &bad, NOW), Err(Refusal::Malformed), "{bad:?}");
    }
    assert!(k.sign_request(&r, Level::Full, -1).is_err());
    assert!(k.sign_act(&approve(), "", NOW).is_err());
}

/// Every single changed character is refused, by the reader or by the check.
#[test]
fn every_changed_character_is_refused() {
    let k = key(1);
    let texts = [k.sign_request(&request(), Level::Full, NOW).unwrap(), k.sign_act(&approve(), SERVER, NOW).unwrap()];
    let holds = |t: &str| check(&k, t, &request(), NOW).is_ok() || confirm(&k, t, &approve(), NOW).is_ok();
    for text in texts {
        assert!(holds(&text));
        for i in 0..text.len() {
            let mut b = text.clone().into_bytes();
            // Another character that is allowed at most places.
            b[i] = match b[i] {
                b'A' => b'B',
                b'.' => b'A',
                b'0'..=b'8' => b[i] + 1,
                _ => b'A',
            };
            assert!(!holds(std::str::from_utf8(&b).unwrap()), "character {i}");
        }
        // Cut anywhere, or with something behind it.
        for i in 0..text.len() {
            assert!(!holds(&text[..i]), "cut at {i}");
        }
        for tail in ["=", ".", "A", " ", "\n", ".A"] {
            assert!(!holds(&format!("{text}{tail}")), "{tail:?}");
            assert!(!holds(&format!("{tail}{text}")), "{tail:?}");
        }
    }
}

#[test]
fn there_is_one_spelling() {
    let k = key(1);
    let text = k.sign_request(&request(), Level::Full, NOW).unwrap();
    assert_eq!(RequestProof::read(&text).unwrap().text(), text);
    let f: Vec<&str> = text.split('.').collect();
    let with = |i: usize, v: &str| {
        let mut f = f.clone();
        f[i] = v;
        f.join(".")
    };
    let bad = |t: String| assert_eq!(RequestProof::read(&t).err(), Some(Refusal::Malformed), "{t}");
    for t in ["+1766620800", "01766620800", "-1", "-0", "", " 1766620800", "1766620800 ", "1e9", "9223372036854775807", "99999999999999999999", "1000000000000", "١"] {
        bad(with(3, t));
    }
    for l in ["Full", "FULL", "", "readonly", "act"] {
        bad(with(2, l));
    }
    // 4627 bytes leave four unused bits in the last digit; they must be zero.
    let last = f[5].chars().last().unwrap();
    assert!("AQgw".contains(last), "{last}");
    let next = char::from(last as u8 + 1);
    bad(with(5, &format!("{}{next}", &f[5][..f[5].len() - 1])));
    bad(with(5, &format!("{}==", f[5])));
    bad(with(1, &format!("+{}", &f[1][1..])));
    bad(with(0, "koval2-request"));
    bad(with(0, "Koval1-request"));
}

#[test]
fn hostile_sizes_are_refused_unread() {
    for n in [0, 1, 6169, 6171, MAX_TEXT, MAX_TEXT + 1, 1 << 24] {
        for t in ["A".repeat(n), ".".repeat(n), format!("koval1-request.{}", ".".repeat(n)), format!("koval1-act.{}", "A".repeat(n))] {
            assert_eq!(RequestProof::read(&t).err(), Some(Refusal::Malformed));
            assert_eq!(ActProof::read(&t).err(), Some(Refusal::Malformed));
        }
    }
}

/// The contexts: a signature of one kind, put into the text of the other kind
/// over the very bytes of the other kind, does not hold.
#[test]
fn the_kinds_never_mix() {
    let k = key(1);
    let request_text = k.sign_request(&request(), Level::Full, NOW).unwrap();
    let act_text = k.sign_act(&approve(), SERVER, NOW).unwrap();
    assert_eq!(ActProof::read(&request_text).err(), Some(Refusal::Malformed));
    assert_eq!(RequestProof::read(&act_text).err(), Some(Refusal::Malformed));

    let act_nonce = [8; NONCE_LEN];
    let bytes = approve().message(&k.id(), NOW, &act_nonce, SERVER);
    let verify = |context: &[u8]| {
        let sig = k.signing.raw(&bytes, context).unwrap();
        ActProof { key: k.id(), time: NOW, nonce: act_nonce, sig }.verify(k.public_key(), &approve(), SERVER, NOW, &memory())
    };
    assert!(verify(ACT_CONTEXT).is_ok());
    for other in [REQUEST_CONTEXT, crate::keys::CONTEXT, b""] {
        assert_eq!(verify(other), Err(Refusal::Signature));
    }
    let nonce = [7; NONCE_LEN];
    let bytes = request().message(&k.id(), Level::Full, NOW, &nonce);
    let verify = |context: &[u8]| {
        let sig = k.signing.raw(&bytes, context).unwrap();
        RequestProof { key: k.id(), level: Level::Full, time: NOW, nonce, sig }.verify(k.public_key(), Level::Full, &request(), NOW, &memory())
    };
    assert!(verify(REQUEST_CONTEXT).is_ok());
    for other in [ACT_CONTEXT, crate::keys::CONTEXT, b""] {
        assert_eq!(verify(other), Err(Refusal::Signature));
    }
    // And no proof is a signature of a build statement.
    let sig = k.signing.raw(b"statement", ACT_CONTEXT).unwrap();
    assert!(!crate::keys::verify(Algorithm::MlDsa87, k.public_key(), b"statement", &sig[..]));
}

#[test]
fn an_act_proof_is_for_one_act_and_server() {
    let k = key(1);
    let proof = k.sign_act(&approve(), SERVER, NOW).unwrap();
    let p = ActProof::read(&proof).unwrap();
    assert_eq!(p.key_id(), k.id());
    assert_eq!(confirm(&k, &proof, &approve(), NOW), Ok(k.id()));
    let Act::Approve { wish, person, snapshot, lang, text } = approve() else { unreachable!() };
    for (what, other) in [
        ("wish", Act::Approve { wish: "482914", person, snapshot, lang, text }),
        ("issuer", Act::Approve { wish, person: Person { issuer: "https://other.example", ..person }, snapshot, lang, text }),
        ("subject", Act::Approve { wish, person: Person { subject: "1c9e", ..person }, snapshot, lang, text }),
        ("snapshot", Act::Approve { wish, person, snapshot: sha384(b"other"), lang, text }),
        ("text", Act::Approve { wish, person, snapshot, lang, text: "Authorize doctor 0.1.1" }),
        ("language", Act::Approve { wish, person, snapshot, lang: "pl", text }),
        ("language and text changed round", Act::Approve { wish, person, snapshot, lang: text, text: lang }),
        ("show", Act::ShowText { wish, person }),
        ("open", Act::OpenPart { person, level: Level::Full, session: k.id() }),
    ] {
        assert_eq!(confirm(&k, &proof, &other, NOW), Err(Refusal::Signature), "{what}");
        assert_eq!(p.signed_at(k.public_key(), &other, SERVER), Err(Refusal::Signature), "{what}");
    }
    let used = memory();
    assert_eq!(p.verify(k.public_key(), &approve(), "https://other.example", NOW, &used), Err(Refusal::Signature));
    assert_eq!(p.verify(key(2).public_key(), &approve(), SERVER, NOW, &used), Err(Refusal::OtherKey));
    // What opened the text never approves.
    let show = k.sign_act(&Act::ShowText { wish, person }, SERVER, NOW).unwrap();
    assert_eq!(confirm(&k, &show, &Act::ShowText { wish, person }, NOW), Ok(k.id()));
    assert_eq!(confirm(&k, &show, &approve(), NOW), Err(Refusal::Signature));
    // Too late to be accepted, still evidence.
    let late = NOW + 1_000_000;
    assert_eq!(p.verify(k.public_key(), &approve(), SERVER, late, &used), Err(Refusal::Clock { ahead: -1_000_000 }));
    assert_eq!(p.signed_at(k.public_key(), &approve(), SERVER), Ok(NOW));
}

/// Kinds with the very same fields: the kind alone keeps them apart.
#[test]
fn the_kind_of_an_act_is_signed() {
    let k = key(1).id();
    let show = Act::ShowText { wish: "1", person: ANNA }.message(&k, NOW, &[0; NONCE_LEN], SERVER);
    let detail = sha384(&fields(&[b"1", ANNA.issuer.as_bytes(), ANNA.subject.as_bytes()]));
    let with = |kind: &[u8]| fields(&[&k.0, kind, &detail, &NOW.to_be_bytes(), &[0; NONCE_LEN], SERVER.as_bytes()]);
    assert_eq!(show, with(b"show"));
    let open = Act::OpenPart { person: ANNA, level: Level::Full, session: k }.message(&k, NOW, &[0; NONCE_LEN], SERVER);
    let approve = approve().message(&k, NOW, &[0; NONCE_LEN], SERVER);
    let has = |m: &[u8], kind: &[u8]| m[52..].starts_with(&fields(&[kind]));
    assert!(has(&open, b"open") && has(&approve, b"approve") && has(&show, b"show"));
}

#[test]
fn an_act_proof_works_once() {
    let (k, used) = (key(1), memory());
    let p = ActProof::read(&k.sign_act(&approve(), SERVER, NOW).unwrap()).unwrap();
    // A refused try uses nothing up.
    assert!(p.verify(k.public_key(), &Act::ShowText { wish: "482913", person: ANNA }, SERVER, NOW, &used).is_err());
    assert_eq!(p.verify(k.public_key(), &approve(), SERVER, NOW, &used), Ok(k.id()));
    assert_eq!(p.verify(k.public_key(), &approve(), SERVER, NOW + 5, &used), Err(Refusal::Used));
}

#[test]
fn no_proof_of_an_act_that_is_no_act() {
    let k = key(1);
    let proof = k.sign_act(&approve(), SERVER, NOW).unwrap();
    let Act::Approve { wish, person, snapshot, lang, text } = approve() else { unreachable!() };
    let long = "x".repeat(MAX_SHOWN + 1);
    for bad in [
        Act::Approve { wish: "", person, snapshot, lang, text },
        Act::Approve { wish, person, snapshot, lang: "", text },
        Act::Approve { wish, person, snapshot, lang, text: "" },
        Act::Approve { wish, person, snapshot, lang, text: &long },
        Act::ShowText { wish, person: Person { subject: "", ..person } },
        Act::OpenPart { person: Person { issuer: "", ..person }, level: Level::Full, session: k.id() },
    ] {
        assert!(k.sign_act(&bad, SERVER, NOW).is_err());
        assert_eq!(confirm(&k, &proof, &bad, NOW), Err(Refusal::Malformed));
    }
}

#[test]
fn a_server_has_one_spelling() {
    for good in ["https://koval.example", "https://koval.example:8443", "https://xn--gsk-loa.example", "http://localhost:3000", "http://127.0.0.1:3000", "http://[::1]:3000", "https://[2001:db8::1]", "https://10.0.0.5", "https://koval:80"] {
        assert!(server_is_sound(good), "{good}");
    }
    for bad in [
        "", "https://", "http://koval.example", "http://10.0.0.5", "http://localhost.example", "https://koval.example/", "https://koval.example/koval",
        "https://koval.example?x=1", "https://koval.example#a", "https://KOVAL.example", "HTTPS://koval.example", "https://koval.example:443", "http://localhost:80",
        "https://koval.example:", "https://koval.example:0", "https://koval.example:08443", "https://koval.example:+8443", "https://koval.example:65536", "https://a:1:2",
        "https://me@koval.example", "https://koval.example.", "https://.koval.example", "https://koval..example", "https://gęś.example", "https://koval.example ", "koval.example",
        "https://[2001:DB8::1]", "https://[2001:db8:0::1]", "https://[::1", "https://::1", "https://[koval]", "https://[::1]x",
    ] {
        assert!(!server_is_sound(bad), "{bad}");
    }
}

#[test]
fn the_clock_at_its_edges() {
    let k = key(1);
    let r = k.sign_request(&request(), Level::Full, NOW).unwrap();
    let a = k.sign_act(&approve(), SERVER, NOW).unwrap();
    for (server_clock, fine) in [(NOW, true), (NOW + 60, true), (NOW + 61, false), (NOW - 10, true), (NOW - 11, false), (0, false), (i64::MAX, false), (i64::MIN, false)] {
        assert_eq!(check(&k, &r, &request(), server_clock).is_ok(), fine, "{server_clock}");
        assert_eq!(confirm(&k, &a, &approve(), server_clock).is_ok(), fine, "{server_clock}");
    }
    assert_eq!(check(&k, &r, &request(), NOW + 61), Err(Refusal::Clock { ahead: -61 }));
}

const LONG: Duration = Duration::from_secs(9999);

#[test]
fn a_value_is_remembered_as_long_as_its_proof_is_fresh() {
    let id = KeyId([1; 48]);
    let m = memory().0;
    // Dated ahead: it stays fresh for 70 seconds after it arrived.
    let time = NOW + MAX_AHEAD_S;
    let take = |time, now| m.take_at(LONG, &id, &[1; NONCE_LEN], time, now);
    assert_eq!(take(time, NOW), Ok(()));
    for now in [NOW, NOW + 60, NOW + 70, NOW + 71, NOW + 5000] {
        assert_eq!(take(time, now), Err(Refusal::Used), "{now}");
    }
    assert!(m.inner.lock().unwrap().values.is_empty() && m.inner.lock().unwrap().of_key.is_empty());
    // The clock is set back: what was forgotten is still refused.
    assert_eq!(take(time, NOW), Err(Refusal::Used));
    // Whether another value of the same second was used is not known any more.
    assert_eq!(m.take_at(LONG, &id, &[2; NONCE_LEN], time, NOW), Err(Refusal::Used));
    // Nothing from five seconds earlier was ever used, so that is safe.
    assert_eq!(m.take_at(LONG, &id, &[2; NONCE_LEN], time - 5, NOW), Ok(()));
    assert_eq!(take(time + 1, NOW + 1), Ok(()));
}

/// A value is not forgotten early: that would refuse other proofs of its second.
#[test]
fn proofs_of_one_second_do_not_hinder_each_other() {
    let id = KeyId([1; 48]);
    let m = memory().0;
    for (n, later) in [(1, 0), (2, 30), (3, 60)] {
        assert_eq!(m.take_at(LONG, &id, &[n; NONCE_LEN], NOW, NOW + later), Ok(()), "{later}");
    }
    assert_eq!(m.take_at(LONG, &id, &[1; NONCE_LEN], NOW, NOW + 60), Err(Refusal::Used));
}

/// Whatever was used and forgotten stays refused after any number of jumps, and
/// the list of spans stays short.
#[test]
fn forgotten_times_stay_refused() {
    let id = KeyId([1; 48]);
    let m = memory().0;
    let times: Vec<i64> = (0..60).map(|i| NOW + (i * 7 % 60) * 1000).collect();
    for t in &times {
        assert_eq!(m.take_at(LONG, &id, &[1; NONCE_LEN], *t, *t), Ok(()), "{t}");
        assert_eq!(m.take_at(LONG, &id, &[1; NONCE_LEN], *t, *t + 61), Err(Refusal::Used));
        assert!(m.inner.lock().unwrap().forgotten.len() <= MAX_SPANS);
    }
    for t in &times {
        assert_eq!(m.take_at(LONG, &id, &[1; NONCE_LEN], *t, *t), Err(Refusal::Used), "{t}");
    }
    let mut seen = Seen::default();
    for t in [100, 300, 200, 160, 240] {
        seen.forget(t);
    }
    assert_eq!(seen.forgotten, [(100, 300)]);
    let far: Vec<i64> = (0..500).map(|i| (i * 7 % 500) * 1000).collect();
    for t in &far {
        seen.forget(*t);
        assert!(seen.forgotten.len() <= MAX_SPANS);
    }
    assert!(far.iter().all(|t| seen.was_forgotten(*t)));
}

/// The server's clock jumps a year ahead and is put right: nobody is locked out.
#[test]
fn a_clock_that_was_ahead_locks_nobody_out() {
    let id = KeyId([1; 48]);
    let m = memory().0;
    m.take_at(LONG, &id, &[1; NONCE_LEN], NOW, NOW).unwrap();
    // Proofs from a computer with the same wrong clock; the first is forgotten.
    let ahead = NOW + 31_536_000;
    m.take_at(LONG, &id, &[2; NONCE_LEN], ahead, ahead).unwrap();
    m.take_at(LONG, &id, &[3; NONCE_LEN], ahead + 100, ahead + 100).unwrap();
    assert_eq!(m.take_at(LONG, &id, &[3; NONCE_LEN], NOW + 1, NOW + 1), Ok(()));
    let started_wrong = Memory::new(NOW + 31_536_000);
    assert_eq!(started_wrong.take_at(LONG, &id, &[1; NONCE_LEN], NOW, NOW), Ok(()));
}

#[test]
fn a_restart_opens_no_gap() {
    let id = KeyId([1; 48]);
    let m = Memory::new(NOW);
    let s = Duration::from_secs;
    // Anything the process before could have accepted.
    let edge = NOW + MAX_AHEAD_S;
    assert_eq!(m.take_at(s(0), &id, &[1; NONCE_LEN], NOW, NOW), Err(Refusal::JustStarted { wait: 11 }));
    assert_eq!(m.take_at(s(0), &id, &[1; NONCE_LEN], edge, NOW), Err(Refusal::JustStarted { wait: 1 }));
    // The last second in which such a proof is fresh. The check took a while, or
    // the server's clock runs slower than the other one.
    assert!(within_time(edge, NOW + 70).is_ok());
    for running in [70_000, 71_001, 75_000, 299_999] {
        let r = m.take_at(Duration::from_millis(running), &id, &[1; NONCE_LEN], edge, NOW + 70);
        assert_eq!(r, Err(Refusal::JustStarted { wait: 1 }), "{running}");
    }
    // A server that started with a wrong clock: nobody waits longer than the guard.
    for (start, wait) in [(NOW + 1_000_000, 300), (i64::MAX, 300)] {
        let m = Memory::new(start);
        assert_eq!(m.take_at(s(1), &id, &[1; NONCE_LEN], NOW, NOW), Err(Refusal::JustStarted { wait }));
        assert_eq!(m.take_at(s(300), &id, &[1; NONCE_LEN], NOW, NOW), Ok(()));
    }
    // A computer whose clock is right waits eleven seconds.
    assert_eq!(m.take_at(s(11), &id, &[1; NONCE_LEN], NOW + 11, NOW + 11), Ok(()));
    // The real clock of the process is used.
    assert!(matches!(m.take(&id, &[2; NONCE_LEN], NOW, NOW), Err(Refusal::JustStarted { .. })));
}

#[test]
fn a_full_memory_refuses_and_forgets_nothing() {
    let (a, b) = (KeyId([1; 48]), KeyId([2; 48]));
    let m = Memory::with_room(NOW - 9999, 5, 3);
    let n = |i: u8| [i; NONCE_LEN];
    for i in 0..3 {
        m.take_at(LONG, &a, &n(i), NOW, NOW).unwrap();
    }
    assert_eq!(m.take_at(LONG, &a, &n(9), NOW, NOW), Err(Refusal::Busy));
    m.take_at(LONG, &b, &n(0), NOW, NOW).unwrap();
    m.take_at(LONG, &b, &n(1), NOW, NOW).unwrap();
    assert_eq!(m.take_at(LONG, &b, &n(2), NOW, NOW), Err(Refusal::Busy));
    assert_eq!(m.take_at(LONG, &a, &n(0), NOW, NOW), Err(Refusal::Used));
    assert_eq!(m.take_at(LONG, &a, &n(9), NOW + 61, NOW + 61), Ok(()));
}

#[test]
fn of_many_at_once_one_gets_through() {
    let k = key(1);
    let p = RequestProof::read(&k.sign_request(&request(), Level::Full, NOW).unwrap()).unwrap();
    let used = memory();
    let start = std::sync::Barrier::new(8);
    let accepted: usize = std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    usize::from(p.verify(k.public_key(), Level::Full, &request(), NOW, &used).is_ok())
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert_eq!(accepted, 1);
}

/// A refused proof uses nothing up: a changed copy cannot spoil the real one.
#[test]
fn only_a_right_proof_uses_its_value() {
    let (k, used) = (key(1), memory());
    let p = RequestProof::read(&k.sign_request(&request(), Level::Full, NOW).unwrap()).unwrap();
    assert!(p.verify(k.public_key(), Level::Full, &Request { method: "GET", ..request() }, NOW, &used).is_err());
    assert!(p.verify(k.public_key(), Level::Full, &request(), NOW + 100, &used).is_err());
    assert!(p.verify(k.public_key(), Level::Full, &request(), NOW, &used).is_ok());
}

/// Proofs made by OpenSSL, bytes put together by a separate program.
#[test]
fn proofs_of_another_implementation_hold() {
    let v: serde_json::Value = serde_json::from_str(include_str!("../tests/vectors/proof.json")).unwrap();
    let s = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    let k = FactorKey::from_seed(&crate::unhex(&s(&v["seed"])).unwrap().try_into().unwrap());
    assert_eq!(crate::b64().encode(k.public_key()), s(&v["public_key"]));
    assert_eq!(k.id().to_string(), crate::keys::key_id(Algorithm::MlDsa87, k.public_key()));
    let r = &v["request"];
    let (method, path, server) = (s(&r["method"]), s(&r["path"]), s(&r["server"]));
    let request = Request { method: &method, path: &path, body: sha384(s(&r["body"]).as_bytes()), token: sha384(s(&r["token"]).as_bytes()), server: &server };
    let now = r["time"].as_i64().unwrap();
    let p = RequestProof::read(&s(&r["proof"])).unwrap();
    assert_eq!(p.verify(k.public_key(), Level::ReadOnly, &request, now, &memory()), Ok(k.id()));
    let a = &v["acts"];
    let person = Person { issuer: &s(&a["issuer"]), subject: &s(&a["subject"]) };
    let session = KeyId(crate::unhex(&s(&a["session"])).unwrap().try_into().unwrap());
    let (wish, lang, text) = (s(&a["wish"]), s(&a["lang"]), s(&a["text"]));
    for (name, act) in [
        ("approve", Act::Approve { wish: &wish, person, snapshot: sha384(s(&a["snapshot"]).as_bytes()), lang: &lang, text: &text }),
        ("show", Act::ShowText { wish: &wish, person }),
        ("open", Act::OpenPart { person, level: Level::ReadOnly, session }),
    ] {
        let p = ActProof::read(&s(&a[name])).unwrap();
        assert_eq!(p.verify(k.public_key(), &act, &server, now, &memory()), Ok(k.id()), "{name}");
    }
}

/// The proof of a new key: for this person, this name and this server, and it
/// stands for nothing else.
#[test]
fn a_new_key_proves_itself() {
    let key = FactorKey::generate().unwrap();
    let person = Person { issuer: "https://id.example", subject: "ada" };
    let (server, now) = ("https://koval.example", 1_800_000_000);
    let enrol = Act::Enrol { person, name: "laptop" };
    let proof = ActProof::read(&key.sign_act(&enrol, server, now).unwrap()).unwrap();
    assert_eq!(proof.signed_at(key.public_key(), &enrol, server), Ok(now));
    for (act, server) in [
        (Act::Enrol { person, name: "desktop" }, server),
        (Act::Enrol { person: Person { subject: "eva", ..person }, name: "laptop" }, server),
        (enrol, "https://other.example"),
        (Act::ShowText { wish: "laptop", person }, server),
    ] {
        assert_eq!(proof.signed_at(key.public_key(), &act, server), Err(Refusal::Signature));
    }
    assert!(key.sign_act(&Act::Enrol { person, name: "" }, server, now).is_err());
}

#[test]
fn a_server_is_named_by_address_and_identity() {
    let name = server_name("http://127.0.0.1:8090", "K7QM-2XRP-9ABT-WX4D");
    assert!(server_name_is_sound(&name) && server_name_is_sound("https://k.example"));
    assert_eq!(server_parts(&name), ("http://127.0.0.1:8090", Some("K7QM-2XRP-9ABT-WX4D")));
    for bad in ["", "K7QM", "k7qm-2xrp-9abt-wx4d", "K7QM-2XRP-9ABT-WX40", "K7QM-2XRP-9ABT-WX4D ", "K7QM-2XRP-9ABT-WX4D#", "K7QM02XRP-9ABT-WX4D"] {
        assert!(!server_name_is_sound(&server_name("https://k.example", bad)), "{bad}");
    }
    // An address is never a name with an identity: settings are checked by it.
    assert!(!server_is_sound(&name));
    // The same address and another identity is another server.
    let key = FactorKey::generate().unwrap();
    let act = Act::Enrol { person: Person { issuer: "i", subject: "s" }, name: "laptop" };
    let read = ActProof::read(&key.sign_act(&act, &name, 1000).unwrap()).unwrap();
    assert!(read.signed_at(key.public_key(), &act, &name).is_ok());
    let other = server_name("http://127.0.0.1:8090", "K7QM-2XRP-9ABT-WX4E");
    assert_eq!(read.signed_at(key.public_key(), &act, &other), Err(Refusal::Signature));
}
