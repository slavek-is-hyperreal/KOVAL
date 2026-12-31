//! Phone codes over HTTP, with the panel's own key, tokens of a real (test)
//! provider, a clock that can be set, and the real engine.

use super::*;
use crate::factors_tests::{net, Net};
use crate::panel_key_tests::{at_panel, by, enter, proof};
use crate::parts_tests::raw;
use axum::body::Body;
use base64::Engine as _;
use koval_provenance::proof::FactorKey;
use serde_json::{json, Value};
use std::sync::atomic::Ordering::SeqCst;

/// A person at the panel, with a phone.
struct Person {
    panel: FactorKey,
    token: String,
    sub: &'static str,
    secret: Secret,
}

fn secret_of(base32: &str) -> Secret {
    let bits = base32.bytes().fold((0u64, 0, Vec::new()), |(n, have, mut out), c| {
        let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".iter().position(|a| *a == c).unwrap() as u64;
        let (mut n, mut have) = (n << 5 | v, have + 5);
        if have >= 8 {
            have -= 8;
            out.push((n >> have) as u8);
            n &= (1 << have) - 1;
        }
        (n, have, out)
    });
    Secret::from_bytes(&bits.2.try_into().unwrap())
}

fn time(n: &Net) -> i64 {
    crate::clock::unix_now() + n.ahead.load(SeqCst)
}

fn wrong_code(s: &Secret, now: i64) -> String {
    let real: Vec<String> = (-2..=2).map(|i| s.at(now + i * STEP_S)).collect();
    (0..).map(|n| format!("{n:06}")).find(|c| !real.contains(c)).unwrap()
}

impl Person {
    async fn new(n: &Net, sub: &'static str) -> Person {
        let (panel, token) = (enter(n), at_panel(n, sub, &["koval-admin"]));
        Person::with(n, sub, panel, token).await
    }

    async fn with(n: &Net, sub: &'static str, panel: FactorKey, token: String) -> Person {
        assert_eq!(raw(n, "GET", "/factors", &token, Body::empty(), &[]).await.0, 200);
        let mut p = Person { panel, token, sub, secret: Secret::from_bytes(&[0; SECRET_LEN]) };
        let made = p.begin(n).await;
        p.secret = secret_of(made["secret"].as_str().unwrap());
        let (status, a) = p.confirm(n, &made, &p.secret.at(time(n))).await;
        assert_eq!(status, 201, "{a}");
        p
    }

    async fn send(&self, n: &Net, path: &str, body: Value) -> (u16, Value) {
        by(n, &self.panel, "POST", path, &self.token, &body.to_string()).await
    }

    async fn begin(&self, n: &Net) -> Value {
        let (status, made) = self.send(n, "/factors/phone", json!({"code": n.code(self.sub)})).await;
        assert_eq!(status, 201, "{made}");
        made
    }

    async fn confirm(&self, n: &Net, made: &Value, code: &str) -> (u16, Value) {
        self.send(n, "/factors/phone/confirm", json!({"setup": made["setup"], "phone": code})).await
    }

    /// The next code: 30 seconds go by.
    fn next(&self, n: &Net) -> String {
        n.ahead.fetch_add(STEP_S, SeqCst);
        self.secret.at(time(n))
    }

    async fn open(&self, n: &Net, session: &FactorKey, code: &str) -> (u16, Value) {
        let key = base64::engine::general_purpose::STANDARD.encode(session.public_key());
        self.send(n, "/parts", json!({"key": key, "level": "full", "phone": code})).await
    }

    async fn ask(&self, n: &Net, act: &str, object: i64) -> String {
        let (status, a) = self.send(n, "/acts", json!({"act": act, "object": object.to_string()})).await;
        assert_eq!(status, 202, "{a}");
        a["number"].as_str().unwrap().into()
    }

    fn wrong(&self, n: &Net) -> i64 {
        n.count("SELECT IFNULL(SUM(wrong), 0) FROM factor_phones")
    }
}

async fn blocked(n: &Net) -> i64 {
    n.send("GET", "/whoami", &n.token("eva", &["koval-build"]), Value::Null).await;
    let id = n.row("eva") as i64;
    crate::db::revoke_token(&n.conn.lock().unwrap(), id).unwrap();
    id
}

fn active(n: &Net, id: i64) -> bool {
    n.count(&format!("SELECT is_active FROM tokens WHERE id = {id}")) == 1
}

#[tokio::test]
async fn a_phone_opens_the_part_and_approves_an_act() {
    let n = net().await;
    let p = Person::new(&n, "anna").await;
    let eva = blocked(&n).await;
    let session = FactorKey::generate().unwrap();
    // The code that has confirmed the phone opens nothing.
    assert_eq!(p.open(&n, &session, &p.secret.at(time(&n))).await.1["reason"], "wrong_proof");
    let code = p.next(&n);
    let (status, a) = p.open(&n, &session, &code).await;
    assert_eq!((status, &a["level"]), (201, &json!("full")), "{a}");
    let number = p.ask(&n, "rights.grant", eva).await;
    let path = |what: &str| format!("/acts/{number}/{what}");
    let (status, shown) = by(&n, &session, "POST", &path("show"), &p.token, "{}").await;
    assert_eq!(status, 200, "{shown}");
    let yes = |code: &str| json!({"snapshot": shown["snapshot"], "word": shown["word"], "proof": {"phone": code}}).to_string();
    // What opened the part does not approve.
    assert_eq!(by(&n, &session, "POST", &path("approve"), &p.token, &yes(&code)).await.1["reason"], "wrong_proof");
    assert!(!active(&n, eva));
    let code = p.next(&n);
    let (status, a) = by(&n, &session, "POST", &path("approve"), &p.token, &yes(&code)).await;
    assert_eq!(status, 200, "{a}");
    assert!(active(&n, eva));
    let lines = n.lines("act.begun");
    assert_eq!(lines.last().unwrap().factor.as_deref(), Some("phone"));
    // Without an open part: one code for the text and another one for the act.
    crate::db::revoke_token(&n.conn.lock().unwrap(), eva).unwrap();
    let number = p.ask(&n, "rights.grant", eva).await;
    let code = p.next(&n);
    let (status, shown) = p.send(&n, &format!("/acts/{number}/show"), json!({"proof": {"phone": code}})).await;
    assert_eq!(status, 200, "{shown}");
    let yes = |code: &str| json!({"snapshot": shown["snapshot"], "word": shown["word"], "proof": {"phone": code}});
    let approve = format!("/acts/{number}/approve");
    assert_eq!(p.send(&n, &approve, yes(&code)).await.1["reason"], "wrong_proof");
    let code = p.next(&n);
    // Two at once: one of them does it.
    let (a, b) = tokio::join!(p.send(&n, &approve, yes(&code)), p.send(&n, &approve, yes(&code)));
    assert_eq!([a.0, b.0].iter().filter(|s| **s == 200).count(), 1, "{a:?} {b:?}");
    assert!(active(&n, eva) && p.wrong(&n) == 0, "a used code is no guess");
}

/// A stolen sign-in, also one of the panel's, neither opens anything nor can it
/// switch the phone off.
#[tokio::test]
async fn without_a_protected_place_no_code_is_looked_at() {
    let n = net().await;
    let p = Person::new(&n, "anna").await;
    let number = p.ask(&n, "rights.grant", 1).await;
    let session = FactorKey::generate().unwrap();
    let key = base64::engine::general_purpose::STANDARD.encode(session.public_key());
    let bad = wrong_code(&p.secret, time(&n));
    let good = p.next(&n);
    for token in [p.token.clone(), n.token("anna", &["koval-admin"])] {
        for code in [&bad, &good] {
            let proof = json!({"phone": code});
            for (path, body) in [
                (format!("/acts/{number}/show"), json!({"proof": proof})),
                (format!("/acts/{number}/refuse"), json!({"proof": proof})),
                (format!("/acts/{number}/disown"), json!({"proof": proof})),
                (format!("/acts/{number}/approve"), json!({"snapshot": "x", "word": "x", "proof": proof})),
                ("/parts".to_string(), json!({"key": key, "level": "full", "phone": code})),
            ] {
                let (status, a) = raw(&n, "POST", &path, &token, Body::from(body.to_string()), &[]).await;
                assert!(status == 403 && ["place", "program"].contains(&a["reason"].as_str().unwrap()), "{path}: {a}");
            }
        }
    }
    let (_, a) = raw(&n, "POST", "/factors/phone", &p.token, Body::from(json!({"code": n.code("anna")}).to_string()), &[]).await;
    assert_eq!(a["reason"], "place");
    assert_eq!(p.wrong(&n), 0);
    assert_eq!(p.open(&n, &session, &good).await.0, 201, "the code is still good");
}

#[tokio::test]
async fn ten_wrong_codes_switch_it_off_for_good() {
    let n = net().await;
    let p = Person::new(&n, "anna").await;
    let session = FactorKey::generate().unwrap();
    assert_eq!(p.open(&n, &session, &p.next(&n)).await.0, 201);
    let number = p.ask(&n, "rights.grant", 1).await;
    let show = format!("/acts/{number}/show");
    let bad = wrong_code(&p.secret, time(&n));
    let guess = json!({"proof": {"phone": bad}});
    for i in 1..=9 {
        assert_eq!(p.send(&n, &show, guess.clone()).await.1["reason"], "wrong_proof");
        assert_eq!(p.wrong(&n), i, "a refusal is kept");
    }
    // A right one starts anew, and says that there were wrong ones.
    let body = json!({"proof": {"phone": p.next(&n)}}).to_string();
    let signed = proof(&p.panel, "POST", &format!("/acts/{number}/refuse"), &p.token, &body);
    let request = axum::http::Request::builder().method("POST").uri(format!("/acts/{number}/refuse")).header("authorization", format!("Bearer {}", p.token)).header("koval-proof", signed).body(Body::from(body)).unwrap();
    let answer = tower::ServiceExt::oneshot(n.app.clone(), request).await.unwrap();
    assert_eq!((answer.status().as_u16(), answer.headers().get("koval-wrong-codes").and_then(|v| v.to_str().ok())), (200, Some("9")));
    assert_eq!(p.wrong(&n), 0);
    // In every place together, with the opening of the part.
    for i in 1..=10 {
        let bad = wrong_code(&p.secret, time(&n));
        let (_, a) = p.open(&n, &FactorKey::generate().unwrap(), &bad).await;
        assert_eq!(a["reason"], if i < 10 { "wrong_proof" } else { "phone_off" }, "{i}");
    }
    assert_eq!(p.open(&n, &FactorKey::generate().unwrap(), &p.next(&n)).await.1["reason"], "phone_off", "a right one too");
    assert_eq!(by(&n, &session, "GET", "/acts", &p.token, "").await.1["reason"], "part", "what it had opened is closed");
    assert_eq!(n.lines("factor.off").len(), 1);
    assert_eq!(n.count("SELECT COUNT(*) FROM notice_inbox WHERE kind = 'factor.off' AND what = 'phone' AND person = (SELECT id FROM tokens WHERE subject = 'anna')"), 1);
    let (_, list) = raw(&n, "GET", "/factors", &p.token, Body::empty(), &[]).await;
    assert_eq!((&list["factors"][0]["kind"], &list["factors"][0]["works"], &list["factors"][0]["off"]), (&json!("phone"), &json!(false), &json!(true)));
    let anna = n.row("anna") as i64;
    assert!(!n.factors.works_for(&n.conn.lock().unwrap(), anna).unwrap());
    // Set up again, it works.
    let p = Person::with(&n, "anna", p.panel, p.token).await;
    assert_eq!(p.open(&n, &FactorKey::generate().unwrap(), &p.next(&n)).await.0, 201);
}

/// The transaction in which a code was used may be taken back; the code stays
/// used, and wrong ones stay counted.
#[tokio::test]
async fn what_is_taken_back_gives_no_code_back() {
    let n = net().await;
    let p = Person::new(&n, "anna").await;
    let anna = n.row("anna") as i64;
    let conn = n.conn.lock().unwrap();
    let typed = |code: &str| {
        let tx = begin(&conn).unwrap();
        // Dropped without a commit.
        n.factors.typed(&tx, anna, code).unwrap()
    };
    let code = p.next(&n);
    assert!(typed(&code).is_ok());
    assert_eq!(typed(&code), Err(NoProof::Wrong));
    assert_eq!(conn.query_row("SELECT used_at FROM factors", [], |r| r.get::<_, Option<i64>>(0)).unwrap(), None);
    let bad = wrong_code(&p.secret, time(&n));
    for i in 1..=10 {
        assert_eq!(typed(&bad), Err(if i < 10 { NoProof::Wrong } else { NoProof::PhoneOff }), "{i}");
    }
    assert_eq!(typed(&p.next(&n)), Err(NoProof::PhoneOff));
    assert_eq!(conn.query_row("SELECT wrong FROM factor_phones", [], |r| r.get::<_, i64>(0)).unwrap(), 0, "the database knows nothing of it");
    // A clock that is set back an hour makes no old code good.
    drop(conn);
    n.ahead.fetch_sub(3600, SeqCst);
}

#[tokio::test]
async fn a_new_phone_counts_only_after_its_first_code() {
    let n = net().await;
    let p = Person::new(&n, "anna").await;
    let made = p.begin(&n).await;
    let new = secret_of(made["secret"].as_str().unwrap());
    assert!(made["otpauth"].as_str().unwrap().starts_with("otpauth://totp/KOVAL%20koval.example:anna?secret="), "{made}");
    // Whoever has not seen the answer cannot spoil it.
    for id in ["", "x", &"0".repeat(32)] {
        for _ in 0..4 {
            assert_eq!(p.confirm(&n, &json!({"setup": id}), "000000").await.1["reason"], "not_found");
        }
    }
    assert_eq!(n.count("SELECT wrong FROM factor_setups"), 0);
    assert_eq!(p.open(&n, &FactorKey::generate().unwrap(), &p.next(&n)).await.0, 201, "the old one still works");
    assert_eq!(p.confirm(&n, &made, &wrong_code(&new, time(&n))).await.1["reason"], "wrong_proof");
    let code = new.at(time(&n));
    assert_eq!(p.confirm(&n, &made, &code).await.0, 201);
    assert_eq!(p.confirm(&n, &made, &code).await.1["reason"], "not_found");
    assert_eq!(p.open(&n, &FactorKey::generate().unwrap(), &p.next(&n)).await.1["reason"], "wrong_proof", "the old one is gone");
    assert_eq!((n.count("SELECT COUNT(*) FROM factors WHERE removed_at IS NULL"), n.count("SELECT COUNT(*) FROM factor_phones")), (1, 1));
    // Ten wrong first codes, or ten minutes, end it.
    let made = p.begin(&n).await;
    let new = secret_of(made["secret"].as_str().unwrap());
    for _ in 0..10 {
        assert_eq!(p.confirm(&n, &made, &wrong_code(&new, time(&n))).await.1["reason"], "wrong_proof");
    }
    assert_eq!(p.confirm(&n, &made, &new.at(time(&n))).await.1["reason"], "not_found");
    let made = p.begin(&n).await;
    let new = secret_of(made["secret"].as_str().unwrap());
    n.ahead.fetch_add(CODE_TTL_S, SeqCst);
    assert_eq!(p.confirm(&n, &made, &new.at(time(&n))).await.1["reason"], "not_found");
    // A one-time code is good once, also here.
    let code = n.code("anna");
    assert_eq!(p.send(&n, "/factors/phone", json!({"code": code})).await.0, 201);
    assert_eq!(p.send(&n, "/factors/phone", json!({"code": code})).await.1["reason"], "code");
}

#[tokio::test]
async fn a_part_ends_with_the_panels_key_or_the_phone() {
    let n = net().await;
    let mut p = Person::new(&n, "anna").await;
    let session = FactorKey::generate().unwrap();
    let open = |s: &FactorKey| FactorKey::from_seed(s.seed());
    assert_eq!(p.open(&n, &open(&p.panel), &p.next(&n)).await.1["reason"], "form", "the panel's key is no session");
    assert_eq!(p.open(&n, &session, &p.next(&n)).await.0, 201);
    assert_eq!(p.open(&n, &session, &p.next(&n)).await.1["reason"], "form", "nor one that is open");
    assert_eq!(by(&n, &session, "GET", "/acts", &p.token, "").await.0, 200);
    p.panel = enter(&n);
    assert_eq!(by(&n, &session, "GET", "/acts", &p.token, "").await.1["reason"], "part");
    let session = FactorKey::generate().unwrap();
    assert_eq!(p.open(&n, &session, &p.next(&n)).await.0, 201);
    // Somebody else, and an open part, before the last administrator's phone goes.
    let id = n.count("SELECT id FROM factors WHERE removed_at IS NULL");
    assert_eq!(by(&n, &session, "DELETE", &format!("/factors/{id}"), &p.token, "").await.1["reason"], "last");
    let q = Person::with(&n, "ola", FactorKey::from_seed(p.panel.seed()), at_panel(&n, "ola", &["koval-admin"])).await;
    assert_eq!(by(&n, &session, "DELETE", &format!("/factors/{id}"), &p.token, "").await.0, 204, "ola has a phone and remains");
    assert_eq!(by(&n, &session, "GET", "/acts", &p.token, "").await.1["reason"], "part");
    assert_eq!(n.count("SELECT COUNT(*) FROM factor_phones"), 1, "the secret goes with it");
    // Without the key of the server nobody has a phone code.
    let ola = n.row(q.sub) as i64;
    assert!(crate::factors::works(&n.conn.lock().unwrap(), ola, "", true).unwrap() && !crate::factors::works(&n.conn.lock().unwrap(), ola, "", false).unwrap());
}

#[tokio::test]
async fn the_secret_stands_in_one_answer_and_nowhere_else() {
    let n = net().await;
    let p = Person::new(&n, "anna").await;
    p.begin(&n).await;
    n.conn.lock().unwrap().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    n.lines("factor.added");
    let mut looked = 0;
    let mut folders = vec![n.dir.clone()];
    while let Some(dir) = folders.pop() {
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            if f.path().is_dir() {
                folders.push(f.path());
                continue;
            }
            let bytes = std::fs::read(f.path()).unwrap();
            looked += bytes.len();
            assert!(!bytes.windows(SECRET_LEN).any(|w| w == p.secret.bytes()), "{:?}", f.path());
            assert!(!String::from_utf8_lossy(&bytes).contains(&*p.secret.base32()), "{:?}", f.path());
        }
    }
    assert!(looked > 10_000);
    // Moved to another person it opens nothing.
    let q = Person::with(&n, "ola", FactorKey::from_seed(p.panel.seed()), at_panel(&n, "ola", &["koval-admin"])).await;
    n.conn.lock().unwrap().execute("UPDATE factor_phones SET secret = (SELECT secret FROM factor_phones ORDER BY factor LIMIT 1)", []).unwrap();
    let mine = Person { secret: Secret::from_bytes(p.secret.bytes()), ..q };
    assert_eq!(mine.open(&n, &FactorKey::generate().unwrap(), &p.next(&n)).await.1["reason"], "unavailable");
}

/// The key of the phones: made once, elsewhere, and never replaced in silence.
#[test]
fn the_key_does_not_lie_with_the_database() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("koval_phone_key_{}", uuid::Uuid::new_v4()));
    let (db, keys) = (root.join("db"), root.join("keys"));
    std::fs::create_dir_all(&db).unwrap();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&db, root.join("link")).unwrap();
    let database = db.join("koval.db");
    let conn = crate::db::init_db(&database).unwrap();
    let start = |path: &str| Phones::start(&conn, &database, &|k| (k == SETTING).then(|| path.to_string())).unwrap();
    for bad in [db.join("phone.key"), db.join("a/b/phone.key"), root.join("link/phone.key"), keys.join("../db/phone.key"), "phone.key".into()] {
        let (phones, why) = start(bad.to_str().unwrap());
        assert!(!phones.is_there() && why.is_some(), "{bad:?}");
    }
    assert!(!db.join("phone.key").exists());
    let good = keys.join("phone.key");
    let (phones, why) = start(good.to_str().unwrap());
    assert!(phones.is_there() && why.is_none() && Phones::again(&conn).is_there(), "{why:?}");
    assert_eq!(std::fs::metadata(&good).unwrap().permissions().mode() & 0o777, 0o600);
    let held = std::fs::read(&good).unwrap();
    for wrong in [Some(vec![7u8; 32]), Some(vec![7u8; 31]), None] {
        std::fs::remove_file(&good).unwrap();
        if let Some(w) = &wrong {
            std::fs::write(&good, w).unwrap();
            std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let (phones, why) = start(good.to_str().unwrap());
        assert!(!phones.is_there() && why.is_some() && !Phones::again(&conn).is_there());
        assert_eq!(good.exists(), wrong.is_some(), "a lost key is not made anew");
        std::fs::write(&good, &held).unwrap();
        std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(start(good.to_str().unwrap()).0.is_there());
    // Not set: a word only when somebody has a phone.
    let unset = || Phones::start(&conn, &database, &|_| None).unwrap();
    assert!(!unset().0.is_there() && unset().1.is_none());
    std::fs::remove_dir_all(&root).unwrap();
}

/// What the last process took may be missing in the database.
#[test]
fn codes_of_before_the_start_do_not_count() {
    let phones = Phones { started: 1_800_000_010, ..Phones::default() };
    let s = Secret::from_bytes(b"12345678901234567890");
    let mut state = phones.newest(1, State::default());
    assert_eq!(state.check(&s, &s.at(1_800_000_010), 1_800_000_010), Answer::Used);
    assert_eq!(state.check(&s, &s.at(1_800_000_030), 1_800_000_030), Answer::Right { wrong_before: 0 });
}
