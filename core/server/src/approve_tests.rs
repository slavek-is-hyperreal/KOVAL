//! Dangerous acts, approved with the key of an added computer: the real
//! engine, the real factor, over HTTP.

use crate::factors_tests::{net, Net, ADDRESS};
use crate::parts_tests::{admin, computer, now, open, raw, signed};
use axum::body::Body;
use koval_provenance::proof::{Act, ActProof, FactorKey, Level, Person, RequestSigner};
use serde_json::{json, Value};

struct Anna {
    key: FactorKey,
    part: RequestSigner,
    token: String,
}

async fn anna(n: &Net, level: Level) -> Anna {
    let key = computer(n, "anna").await;
    let part = open(n, &key, "anna", level).await;
    Anna { key, part, token: admin(n, "anna") }
}

/// The account of eva, blocked.
async fn blocked(n: &Net) -> u64 {
    n.send("GET", "/whoami", &n.token("eva", &["koval-build"]), Value::Null).await;
    let id = n.row("eva");
    crate::db::revoke_token(&n.conn.lock().unwrap(), id as i64).unwrap();
    id
}

fn works(n: &Net, id: u64) -> bool {
    n.count(&format!("SELECT is_active FROM tokens WHERE id = {id}")) == 1
}

impl Anna {
    async fn post(&self, n: &Net, path: &str, body: Value) -> (u16, Value) {
        signed(n, &self.part, "POST", path, &self.token, &body.to_string()).await
    }

    async fn delete(&self, n: &Net, row: u64) -> (u16, Value) {
        signed(n, &self.part, "DELETE", &format!("/admin/tokens/{row}"), &self.token, "").await
    }

    async fn ask(&self, n: &Net, act: &str, object: u64) -> String {
        let (status, a) = self.post(n, "/acts", json!({"act": act, "object": object.to_string()})).await;
        assert_eq!(status, 202, "{a}");
        a["number"].as_str().unwrap().to_string()
    }

    async fn show(&self, n: &Net, number: &str) -> Value {
        let (status, shown) = self.post(n, &format!("/acts/{number}/show"), json!({})).await;
        assert_eq!(status, 200, "{shown}");
        shown
    }
}

fn digest(shown: &Value) -> [u8; 48] {
    let hex = shown["snapshot"].as_str().unwrap().strip_prefix("sha384:").unwrap();
    koval_provenance::unhex(hex).unwrap().try_into().unwrap()
}

fn text<'a>(shown: &'a Value, lang: &str) -> &'a str {
    shown["text"][lang].as_str().unwrap()
}

fn yes_to<'a>(number: &'a str, person: Person<'a>, shown: &'a Value) -> Act<'a> {
    Act::Approve { wish: number, person, snapshot: digest(shown), lang: "en", text: text(shown, "en") }
}

fn body(shown: &Value, proof: &str) -> Value {
    json!({"snapshot": shown["snapshot"], "word": shown["word"], "proof": {"computer": proof}})
}

#[tokio::test]
async fn an_act_is_approved_with_the_key_of_a_computer_once() {
    let n = net().await;
    let (a, eva) = (anna(&n, Level::Full).await, blocked(&n).await);
    let me = Person { issuer: &n.idp.issuer, subject: "anna" };
    let number = a.ask(&n, "rights.grant", eva).await;
    let shown = a.show(&n, &number).await;
    let act = yes_to(&number, me, &shown);
    let proof = a.key.sign_act(&act, ADDRESS, now()).unwrap();
    let path = format!("/acts/{number}/approve");
    // Not from a program that proves nothing, though the proof is right.
    assert_eq!(raw(&n, "POST", &path, &a.token, Body::from(body(&shown, &proof).to_string()), &[]).await.1["reason"], "place");
    assert!(!works(&n, eva));
    let (status, done) = a.post(&n, &path, body(&shown, &proof)).await;
    assert_eq!((status, &done["status"]), (200, &json!("approved")), "{done}");
    assert!(works(&n, eva));
    assert_eq!(a.post(&n, &path, body(&shown, &proof)).await.0, 403, "the proof is used up");
    // The signature stays as evidence, and the log says what was used.
    let kept: String = n.conn.lock().unwrap().query_row("SELECT proof FROM acts WHERE number = ?1", [&number], |r| r.get(0)).unwrap();
    assert!(ActProof::read(&kept).unwrap().signed_at(a.key.public_key(), &act, ADDRESS).is_ok());
    let lines = n.lines("act.done");
    assert_eq!((lines.len(), lines[0].person), (1, Some(n.row("anna"))));
}

/// What is signed is this act, with the text that was shown, by a computer of
/// this person, now.
#[tokio::test]
async fn nothing_else_approves() {
    let n = net().await;
    let (a, eva) = (anna(&n, Level::Full).await, blocked(&n).await);
    let mallory = computer(&n, "mallory").await;
    let me = Person { issuer: &n.idp.issuer, subject: "anna" };
    let number = a.ask(&n, "rights.grant", eva).await;
    let shown = a.show(&n, &number).await;
    let right = yes_to(&number, me, &shown);
    let of = |act: &Act| a.key.sign_act(act, ADDRESS, now()).unwrap();
    let Act::Approve { snapshot, lang, text: en, .. } = right else { unreachable!() };
    let session = a.part.sign(&koval_provenance::proof::Request { method: "POST", path: "/x", body: [0; 48], token: [0; 48], server: ADDRESS }, now()).unwrap();
    for (why, proof, reason) in [
        ("another text", of(&Act::Approve { wish: &number, person: me, snapshot, lang, text: "Nothing dangerous." }), "wrong_proof"),
        ("the text as one of the other language", of(&Act::Approve { wish: &number, person: me, snapshot, lang: "pl", text: en }), "wrong_proof"),
        ("another snapshot", of(&Act::Approve { wish: &number, person: me, snapshot: [1; 48], lang, text: en }), "wrong_proof"),
        ("another wish", of(&Act::Approve { wish: "000000", person: me, snapshot, lang, text: en }), "wrong_proof"),
        ("in the name of somebody else", of(&Act::Approve { wish: &number, person: Person { subject: "mallory", ..me }, snapshot, lang, text: en }), "wrong_proof"),
        ("showing", of(&Act::ShowText { wish: &number, person: me }), "wrong_proof"),
        ("refusing", of(&Act::Refuse { wish: &number, person: me }), "wrong_proof"),
        ("for another server", a.key.sign_act(&right, "https://other.example", now()).unwrap(), "wrong_proof"),
        ("a minute ago", a.key.sign_act(&right, ADDRESS, now() - 61).unwrap(), "clock"),
        ("somebody else's computer", mallory.sign_act(&right, ADDRESS, now()).unwrap(), "wrong_proof"),
        ("no computer at all", FactorKey::generate().unwrap().sign_act(&right, ADDRESS, now()).unwrap(), "wrong_proof"),
        ("a proof of a request", session, "wrong_proof"),
    ] {
        let (status, no) = a.post(&n, &format!("/acts/{number}/approve"), body(&shown, &proof)).await;
        assert_eq!((status, no["reason"].as_str()), (403, Some(reason)), "{why}: {no}");
        assert!(!works(&n, eva), "{why}");
    }
    // A phone code is not there yet, and says nothing about the text.
    let phone = json!({"snapshot": shown["snapshot"], "word": shown["word"], "proof": {"phone": "123456"}});
    assert_eq!(a.post(&n, &format!("/acts/{number}/approve"), phone).await.1["reason"], "needs_computer");
    // The open part alone never approves; the lasting key still does.
    assert_eq!(a.post(&n, &format!("/acts/{number}/approve"), body(&shown, &of(&right))).await.0, 200);
    assert!(works(&n, eva));
}

/// A proof that is sent counts, whatever else is open.
#[tokio::test]
async fn each_proof_is_for_what_it_says() {
    let n = net().await;
    let (a, eva) = (anna(&n, Level::Full).await, blocked(&n).await);
    let reading = open(&n, &a.key, "anna", Level::ReadOnly).await;
    let me = Person { issuer: &n.idp.issuer, subject: "anna" };
    let number = a.ask(&n, "rights.grant", eva).await;
    let wish = number.as_str();
    let (show, refuse, disown) = (Act::ShowText { wish, person: me }, Act::Refuse { wish, person: me }, Act::Disown { wish, person: me });
    for (path, right, wrong) in [("show", &show, &refuse), ("refuse", &refuse, &disown), ("disown", &disown, &refuse)] {
        let to = format!("/acts/{number}/{path}");
        assert_eq!(signed(&n, &reading, "POST", &to, &a.token, "{}").await.1["reason"], "read_only");
        for (act, ok) in [(wrong, false), (right, path != "disown")] {
            let proof = a.key.sign_act(act, ADDRESS, now()).unwrap();
            let (status, answer) = a.post(&n, &to, json!({"proof": {"computer": proof}})).await;
            if ok {
                assert_eq!(status, 200, "{path}: {answer}");
            } else if path != "disown" {
                assert_eq!(answer["reason"], "wrong_proof", "{path}: {answer}");
            }
        }
    }
    // It was refused; a second one is disowned.
    let number = a.ask(&n, "rights.grant", eva).await;
    let proof = a.key.sign_act(&Act::Disown { wish: &number, person: me }, ADDRESS, now()).unwrap();
    assert_eq!(a.post(&n, &format!("/acts/{number}/disown"), json!({"proof": {"computer": proof}})).await.0, 200);
    assert!(!works(&n, eva));
}

/// Only administrators with a computer that works count as those who remain.
#[tokio::test]
async fn the_last_administrator_with_a_computer_is_not_blocked() {
    let n = net().await;
    let a = anna(&n, Level::Full).await;
    let zoes = open(&n, &computer(&n, "zoe").await, "zoe", Level::Full).await;
    // Bob has the role and no computer.
    n.send("GET", "/whoami", &admin(&n, "bob"), Value::Null).await;
    let me = Person { issuer: &n.idp.issuer, subject: "anna" };
    let own = a.ask(&n, "admin.lock", n.row("bob")).await;
    assert_eq!(a.post(&n, &format!("/acts/{own}/show"), json!({})).await.1["reason"], "impossible", "no administrator with a factor");
    let number = a.ask(&n, "admin.lock", n.row("zoe")).await;
    let shown = a.show(&n, &number).await;
    assert!(text(&shown, "en").contains(&format!("remain: accounts {}.", n.row("anna"))), "{shown}");
    let proof = a.key.sign_act(&yes_to(&number, me, &shown), ADDRESS, now()).unwrap();
    assert_eq!(a.post(&n, &format!("/acts/{number}/approve"), body(&shown, &proof)).await.0, 200);
    assert!(!works(&n, n.row("zoe")));
    // Unblocked, the part of before is not open.
    let zoe = n.row("zoe") as i64;
    crate::db::restore_principal(&n.conn.lock().unwrap(), zoe, "test", "2026-12-30T10:00:00+00:00").unwrap();
    assert_eq!(signed(&n, &zoes, "GET", "/acts", &admin(&n, "zoe"), "").await.1["reason"], "part");
    crate::db::revoke_token(&n.conn.lock().unwrap(), zoe).unwrap();
    let last = a.ask(&n, "admin.lock", n.row("anna")).await;
    let (_, no) = a.post(&n, &format!("/acts/{last}/show"), json!({})).await;
    assert!(no["reason"] == "impossible" && no["message"].as_str().unwrap().contains("last administrator"), "{no}");
}

/// A computer that was removed approves nothing, also with a text it was shown.
#[tokio::test]
async fn a_removed_computer_approves_nothing() {
    let n = net().await;
    let (a, eva) = (anna(&n, Level::Full).await, blocked(&n).await);
    let me = Person { issuer: &n.idp.issuer, subject: "anna" };
    let number = a.ask(&n, "rights.grant", eva).await;
    let shown = a.show(&n, &number).await;
    let second = computer(&n, "anna").await;
    let part = open(&n, &second, "anna", Level::Full).await;
    n.conn.lock().unwrap().execute("UPDATE factors SET removed_at = 1 WHERE key_id = ?1", [a.key.id().to_string()]).unwrap();
    let proof = a.key.sign_act(&yes_to(&number, me, &shown), ADDRESS, now()).unwrap();
    let (status, no) = signed(&n, &part, "POST", &format!("/acts/{number}/approve"), &a.token, &body(&shown, &proof).to_string()).await;
    assert_eq!((status, no["reason"].as_str()), (403, Some("wrong_proof")), "{no}");
    assert!(!works(&n, eva));
}

/// What the factor itself keeps and answers, without a request around it.
#[tokio::test]
async fn a_proof_leaves_its_time() {
    use crate::acts::factor::{Confirm, Factors as _, NoProof, Proof, Purpose};
    let n = net().await;
    let key = computer(&n, "anna").await;
    n.send("GET", "/whoami", &admin(&n, "eva"), Value::Null).await;
    let (person, evas) = (n.row("anna") as i64, n.row("eva") as i64);
    let conn = n.conn.lock().unwrap();
    let service = |started: i64| crate::factors::Service::new(ADDRESS.into(), Err(koval_lang::Text::verbatim(""))).with_parts(crate::parts::Parts::started_at(started));
    let show = |time: i64| {
        let act = Act::ShowText { wish: "482913", person: Person { issuer: &n.idp.issuer, subject: "anna" } };
        Proof::Computer(key.sign_act(&act, ADDRESS, time).unwrap())
    };
    let what = |person| Confirm { person, issuer: &n.idp.issuer, subject: "anna", wish: "482913", purpose: Purpose::Show };
    let kept = |conn: &rusqlite::Connection| -> (i64, i64) {
        let until = conn.query_row("SELECT COALESCE(MAX(CAST(value AS INTEGER)), 0) FROM server_facts WHERE name = 'proofs_until'", [], |r| r.get(0)).unwrap();
        (until, conn.query_row("SELECT COALESCE(MAX(used_at), 0) FROM factors", [], |r| r.get(0)).unwrap())
    };
    conn.execute("DELETE FROM server_facts WHERE name = 'proofs_until'", []).unwrap();
    // Somebody without a computer; a server that has just started; a wrong clock.
    let running = service(now() - 1000);
    assert_eq!(running.confirm(&conn, &what(evas), &show(now())).unwrap(), Err(NoProof::NoFactor));
    assert!(matches!(service(now()).confirm(&conn, &what(person), &show(now())).unwrap(), Err(NoProof::Wait(1..=60))));
    assert!(matches!(running.confirm(&conn, &what(person), &show(now() - 100)).unwrap(), Err(NoProof::Clock { ahead: ..=-99 })));
    assert_eq!(kept(&conn).1, 0, "nothing was used");
    conn.execute("DELETE FROM server_facts WHERE name = 'proofs_until'", []).unwrap();
    // The next start knows until when proofs were taken, and the person when
    // the computer was last used.
    let running = service(now() - 1000);
    let begun = now();
    assert!(running.confirm(&conn, &what(person), &show(now())).unwrap().is_ok());
    let (until, used) = kept(&conn);
    assert!(until > begun && used >= begun, "{until} {used} {begun}");
}

/// Whoever reads Polish signs the Polish text, once like the English one.
#[tokio::test]
async fn the_text_is_signed_in_the_language_it_was_read_in() {
    let n = net().await;
    let (a, eva) = (anna(&n, Level::Full).await, blocked(&n).await);
    let number = a.ask(&n, "rights.grant", eva).await;
    let shown = a.show(&n, &number).await;
    let act = Act::Approve { wish: &number, person: Person { issuer: &n.idp.issuer, subject: "anna" }, snapshot: digest(&shown), lang: "pl", text: text(&shown, "pl") };
    let proof = a.key.sign_act(&act, ADDRESS, now()).unwrap();
    assert_eq!(a.post(&n, &format!("/acts/{number}/approve"), body(&shown, &proof)).await.0, 200);
    assert!(works(&n, eva));
    assert_eq!(a.post(&n, &format!("/acts/{number}/approve"), body(&shown, &proof)).await.0, 403, "the proof is used up");
}

/// `DELETE /admin/tokens/{id}` is no second way to what `admin.lock` does.
#[tokio::test]
async fn an_administrator_with_a_computer_is_blocked_only_by_the_act() {
    let n = net().await;
    let a = anna(&n, Level::Full).await;
    let evas = computer(&n, "eva").await;
    let (eva, row) = (admin(&n, "eva"), n.row("eva"));
    for answer in [
        a.delete(&n, row).await,
        raw(&n, "DELETE", &format!("/admin/tokens/{row}"), &a.token, Body::empty(), &[]).await,
        // Not by oneself either.
        raw(&n, "DELETE", &format!("/admin/tokens/{row}"), &eva, Body::empty(), &[]).await,
    ] {
        assert_eq!((answer.0, answer.1["reason"].as_str()), (409, Some("admin_lock")), "{}", answer.1);
        assert!(answer.1["message"].as_str().unwrap().contains(&format!("koval act ask admin.lock {row}")) && answer.1["text"]["pl"].is_string());
        assert!(works(&n, row));
    }
    assert_eq!((n.lines("act.denied").len(), n.lines("act.begun").len()), (3, 0));
    // The way that is named works.
    let me = Person { issuer: &n.idp.issuer, subject: "anna" };
    let number = a.ask(&n, "admin.lock", row).await;
    let shown = a.show(&n, &number).await;
    let proof = a.key.sign_act(&yes_to(&number, me, &shown), ADDRESS, now()).unwrap();
    assert_eq!(a.post(&n, &format!("/acts/{number}/approve"), body(&shown, &proof)).await.0, 200);
    assert!(!works(&n, row));
    drop(evas);
    // Anna is the last one now; root still blocks her.
    let row = n.row("anna");
    assert_eq!(a.delete(&n, row).await.1["reason"], "admin_lock");
    let (path, ..) = crate::admin::break_glass(&n.conn.lock().unwrap(), &n.dir, jiff::SignedDuration::from_secs(3600), crate::clock::now()).unwrap();
    let glass = std::fs::read_to_string(path).unwrap();
    let glass = glass.trim();
    assert_eq!(raw(&n, "DELETE", &format!("/admin/tokens/{row}"), glass, Body::empty(), &[]).await.0, 204);
    assert!(!works(&n, row));
}

/// Nor does an administrator who has not used their computer for a month.
#[tokio::test]
async fn who_was_away_does_not_remain() {
    let n = net().await;
    let a = anna(&n, Level::Full).await;
    computer(&n, "eva").await;
    let used = |days: i64| {
        let (at, eva) = (now() - days * 86_400, n.row("eva") as i64);
        n.conn.lock().unwrap().execute("UPDATE factors SET made_at = ?1 WHERE person = ?2", [at, eva]).unwrap();
    };
    let number = a.ask(&n, "admin.lock", n.row("anna")).await;
    used(31);
    let (status, no) = a.post(&n, &format!("/acts/{number}/show"), json!({})).await;
    assert_eq!((status, no["reason"].as_str()), (409, Some("impossible")), "{no}");
    used(29);
    a.show(&n, &number).await;
    // Whoever was away is still an administrator, not blocked in the ordinary way.
    used(31);
    assert_eq!(a.delete(&n, n.row("eva")).await.1["reason"], "admin_lock");
}

/// Nobody has a computer: a stolen account of an administrator is blocked in
/// the ordinary way, and one administrator remains.
#[tokio::test]
async fn without_computers_the_last_administrator_stays() {
    let n = net().await;
    let (anna, eva) = (admin(&n, "anna"), admin(&n, "eva"));
    for t in [&anna, &eva] {
        assert_eq!(raw(&n, "GET", "/whoami", t, Body::empty(), &[]).await.0, 200);
    }
    let (annas, evas) = (n.row("anna"), n.row("eva"));
    assert_eq!(raw(&n, "DELETE", &format!("/admin/tokens/{evas}"), &anna, Body::empty(), &[]).await.0, 204);
    assert!(!works(&n, evas));
    let (status, no) = raw(&n, "DELETE", &format!("/admin/tokens/{annas}"), &anna, Body::empty(), &[]).await;
    assert_eq!((status, no["reason"].as_str()), (409, Some("last")), "{no}");
    assert!(works(&n, annas));
    // Whoever is no administrator is blocked as before.
    let ola = n.token("ola", &["koval-build"]);
    raw(&n, "GET", "/whoami", &ola, Body::empty(), &[]).await;
    let olas = n.row("ola");
    assert_eq!(raw(&n, "DELETE", &format!("/admin/tokens/{olas}"), &anna, Body::empty(), &[]).await.0, 204);
    assert!(!works(&n, olas));
}
