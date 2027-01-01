//! The administrator's part and requests signed with its key, over HTTP with
//! tokens of a real (test) provider and real keys.

use crate::factors_tests::{net, net_started, net_with, Net, ADDRESS};
use crate::oidc_tests::with;
use axum::body::Body;
use axum::http::Request;
use base64::Engine as _;
use koval_provenance::proof::{FactorKey, Level, Person, Request as Said, RequestSigner, HEADER};
use serde_json::{json, Value};
use tower::ServiceExt as _;

const MINUTE: i64 = 60_000;

pub(crate) fn now() -> i64 {
    crate::clock::unix_now()
}

fn digest(b: &[u8]) -> [u8; 48] {
    koval_provenance::digest::sha384(b)
}

/// One more key object of the same key: opening a part uses one up.
fn same(key: &FactorKey) -> FactorKey {
    FactorKey::from_seed(key.seed())
}

pub(crate) fn admin(n: &Net, sub: &str) -> String {
    n.token(sub, &["koval-admin"])
}

/// What koval signs for one request.
fn said<'a>(method: &'a str, path: &'a str, token: &str, body: &str) -> Said<'a> {
    Said { method, path, body: digest(body.as_bytes()), token: digest(token.as_bytes()), server: ADDRESS }
}

pub(crate) async fn raw(n: &Net, method: &str, path: &str, token: &str, body: Body, proofs: &[&str]) -> (u16, Value) {
    let mut r = Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}")).header("content-type", "application/json");
    for p in proofs {
        r = r.header(HEADER, *p);
    }
    let mut r = r.body(body).unwrap();
    r.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([192, 0, 2, 1], 1))));
    let answer = n.app.clone().oneshot(r).await.unwrap();
    let status = answer.status().as_u16();
    let body = axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

pub(crate) async fn signed(n: &Net, by: &RequestSigner, method: &str, path: &str, token: &str, body: &str) -> (u16, Value) {
    let proof = by.sign(&said(method, path, token, body), now()).unwrap();
    raw(n, method, path, token, Body::from(body.to_string()), &[&proof]).await
}

/// A person with an added computer.
pub(crate) async fn computer(n: &Net, sub: &str) -> FactorKey {
    let key = FactorKey::generate().unwrap();
    assert_eq!(n.add(sub, &key, &n.code(sub)).await.0, 201);
    key
}

fn opening(n: &Net, key: &FactorKey, sub: &str, level: Level, time: i64) -> (RequestSigner, Value) {
    let (part, proof) = same(key).open_part(Person { issuer: &n.idp.issuer, subject: sub }, level, ADDRESS, time).unwrap();
    let word = if level == Level::Full { "full" } else { "read" };
    let body = json!({"key": base64::engine::general_purpose::STANDARD.encode(part.public_key()), "level": word, "proof": proof});
    (part, body)
}

pub(crate) async fn open(n: &Net, key: &FactorKey, sub: &str, level: Level) -> RequestSigner {
    let (part, body) = opening(n, key, sub, level, now());
    let (status, answer) = n.send("POST", "/parts", &admin(n, sub), body).await;
    assert_eq!(status, 201, "{answer}");
    assert!(answer["until"].is_string() && answer["idle"] == 900, "{answer}");
    part
}

#[tokio::test]
async fn a_signed_request_is_from_a_proven_place() {
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let anna = admin(&n, "anna");
    // The list of all wishes is only for a proven koval.
    assert_eq!(raw(&n, "GET", "/acts", &anna, Body::empty(), &[]).await.0, 403);
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.0, 200);
    assert_eq!(signed(&n, &part, "GET", "/whoami", &anna, "").await.1["part"]["level"], "full");
    assert_eq!(raw(&n, "GET", "/whoami", &anna, Body::empty(), &[]).await.1["part"], Value::Null);
    // The body is signed, and arrives.
    let wish = json!({"act": "rights.grant", "object": "1"}).to_string();
    let (status, answer) = signed(&n, &part, "POST", "/acts", &anna, &wish).await;
    assert_eq!(status, 202, "{answer}");
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.1["acts"][0]["proven"], true);
    // Nothing is asked of whoever signs nothing.
    assert_eq!(raw(&n, "GET", "/admin/jobs", &anna, Body::empty(), &[]).await.0, 200);
    // It is told that a part was opened.
    let lines = n.lines("part.opened");
    assert_eq!((lines.len(), lines[0].what.as_deref(), lines[0].person), (1, Some("full"), Some(n.row("anna"))));
}

/// Whatever is not exactly the signed request is refused; it never counts as
/// one without a proof.
#[tokio::test]
async fn a_proof_is_for_one_request() {
    let n = net().await;
    let key = computer(&n, "anna").await;
    let part = open(&n, &key, "anna", Level::Full).await;
    let anna = admin(&n, "anna");
    let other = n.key.mint(&with(&with(&n.idp.claims(&["koval-admin"]), "sub", json!("anna")), "jti", json!("another")));
    let of = |s: Said, time: i64| part.sign(&s, time).unwrap();
    let good = said("GET", "/acts?x=1", &anna, "");
    let stranger = opening(&n, &FactorKey::generate().unwrap(), "anna", Level::Full, now()).0;
    for (why, proof, reason) in [
        ("another method", of(said("POST", "/acts?x=1", &anna, ""), now()), "proof"),
        ("another path", of(said("GET", "/whoami?x=1", &anna, ""), now()), "proof"),
        ("another query", of(said("GET", "/acts?x=2", &anna, ""), now()), "proof"),
        ("another body", of(said("GET", "/acts?x=1", &anna, "x"), now()), "proof"),
        ("another token", of(said("GET", "/acts?x=1", &other, ""), now()), "proof"),
        ("another server", of(Said { server: "https://other.example", ..good }, now()), "proof"),
        ("61 seconds old", of(good, now() - 61), "clock"),
        ("from the future", of(good, now() + 15), "clock"),
        ("a key nobody opened a part for", stranger.sign(&good, now()).unwrap(), "part"),
        ("the lasting key itself", key.sign_request(&good, Level::Full, now()).unwrap(), "part"),
        ("no proof at all", "koval1-request.x".into(), "proof"),
        ("nothing", String::new(), "proof"),
    ] {
        let (status, no) = raw(&n, "GET", "/acts?x=1", &anna, Body::empty(), &[&proof]).await;
        assert_eq!((status, no["reason"].as_str()), (403, Some(reason)), "{why}: {no}");
        // Also where the token alone would do.
        assert_eq!(raw(&n, "GET", "/whoami", &anna, Body::empty(), &[&proof]).await.0, 403, "{why}");
    }
    let (one, two) = (of(good, now()), of(good, now()));
    assert_eq!(raw(&n, "GET", "/acts?x=1", &anna, Body::empty(), &[&one, &two]).await.0, 403, "two of them");
    assert_eq!(raw(&n, "GET", "/acts?x=1", &anna, Body::empty(), &[&one]).await.0, 200);
    assert_eq!(raw(&n, "GET", "/acts?x=1", &anna, Body::empty(), &[&one]).await.0, 403, "once");
    // A bad token stays a bad token.
    assert_eq!(raw(&n, "GET", "/acts?x=1", "not-a-token", Body::empty(), &[&two]).await.0, 401);
    assert!(n.lines("factor.denied").len() >= 10);
}

/// The part belongs to one person in one program.
#[tokio::test]
async fn a_part_is_of_one_person_through_koval() {
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let eva = admin(&n, "eva");
    // An account the server knows.
    n.send("GET", "/whoami", &eva, Value::Null).await;
    assert_eq!(signed(&n, &part, "GET", "/acts", &eva, "").await.1["reason"], "part");
    let claims = with(&n.idp.claims(&["koval-admin"]), "sub", json!("anna"));
    let panel = n.key.mint(&with(&claims, "azp", json!("koval-panel")));
    assert_eq!(signed(&n, &part, "GET", "/acts", &panel, "").await.0, 403);
}

#[tokio::test]
async fn who_may_not_open_a_part() {
    let n = net().await;
    let key = computer(&n, "anna").await;
    let anna = admin(&n, "anna");
    let post = |token: String, body: Value| {
        let n = &n;
        async move { n.send("POST", "/parts", &token, body).await }
    };
    // Not added; of somebody else; signed for another level, key or person.
    let strange = opening(&n, &FactorKey::generate().unwrap(), "anna", Level::Full, now()).1;
    assert_eq!(post(anna.clone(), strange).await.0, 403);
    assert_eq!(post(admin(&n, "eva"), opening(&n, &key, "eva", Level::Full, now()).1).await.0, 403);
    let mut higher = opening(&n, &key, "anna", Level::ReadOnly, now()).1;
    higher["level"] = json!("full");
    assert_eq!(post(anna.clone(), higher).await.1["reason"], "proof");
    let mut swapped = opening(&n, &key, "anna", Level::Full, now()).1;
    swapped["key"] = opening(&n, &key, "anna", Level::Full, now()).1["key"].clone();
    assert_eq!(post(anna.clone(), swapped).await.1["reason"], "proof");
    assert_eq!(post(anna.clone(), opening(&n, &key, "eva", Level::Full, now()).1).await.1["reason"], "proof");
    assert_eq!(post(anna.clone(), opening(&n, &key, "anna", Level::Full, now() - 61).1).await.1["reason"], "clock");
    // Through another program.
    let claims = with(&n.idp.claims(&["koval-admin"]), "sub", json!("anna"));
    let panel = n.key.mint(&with(&claims, "azp", json!("koval-panel")));
    let (part, body) = opening(&n, &key, "anna", Level::Full, now());
    assert_eq!(post(panel, body.clone()).await.1["reason"], "program");
    // Once.
    assert_eq!(post(anna.clone(), body.clone()).await.0, 201);
    assert_eq!(post(anna.clone(), body).await.0, 403);
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.0, 200);
    // While the event log cannot be written nobody gets one.
    n.log.stop(&n.conn);
    assert_eq!(post(anna, opening(&n, &key, "anna", Level::Full, now()).1).await.0, 503);
}

#[tokio::test]
async fn a_read_only_part_reads_lists_and_states() {
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::ReadOnly).await;
    let anna = admin(&n, "anna");
    for path in ["/admin/jobs", "/admin/tokens", "/jobs", "/factors"] {
        assert_eq!(signed(&n, &part, "GET", path, &anna, "").await.0, 200, "{path}");
    }
    let row = n.row("anna");
    for (method, path) in [("GET", "/events".to_string()), ("GET", "/admin/events".into()), ("GET", "/admin/build/x/log".into()), ("GET", "/admin/build/x/binary".into()), ("DELETE", format!("/admin/tokens/{row}"))] {
        let (status, no) = signed(&n, &part, method, &path, &anna, "").await;
        assert_eq!((status, no["reason"].as_str()), (403, Some("read_only")), "{path}: {no}");
    }
    // It asks for nothing in the name of a proven `koval`.
    let wish = json!({"act": "rights.grant", "object": "1"}).to_string();
    assert_eq!(signed(&n, &part, "POST", "/acts", &anna, &wish).await.1["reason"], "read_only");
    assert_eq!(n.count("SELECT COUNT(*) FROM acts"), 0);
    // Whoever writes the other level into the proof does not get it.
    let proof = part.sign(&said("GET", "/admin/events", &anna, ""), now()).unwrap().replacen(".read.", ".full.", 1);
    assert_eq!(raw(&n, "GET", "/admin/events", &anna, Body::empty(), &[&proof]).await.1["reason"], "proof");
}

#[tokio::test]
async fn a_part_ends() {
    use std::sync::atomic::Ordering::SeqCst;
    let n = net().await;
    let key = computer(&n, "anna").await;
    let anna = admin(&n, "anna");
    // Fifteen minutes without use; each use counts anew.
    let part = open(&n, &key, "anna", Level::Full).await;
    for _ in 0..3 {
        n.later.fetch_add(14 * MINUTE, SeqCst);
        assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.0, 200);
    }
    // A refused request is no use.
    n.later.fetch_add(14 * MINUTE, SeqCst);
    let wrong = part.sign(&said("GET", "/jobs", &anna, ""), now()).unwrap();
    assert_eq!(raw(&n, "GET", "/acts", &anna, Body::empty(), &[&wrong]).await.0, 403);
    n.later.fetch_add(2 * MINUTE, SeqCst);
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.1["reason"], "part");
    // Eight hours, however busy.
    let part = open(&n, &key, "anna", Level::Full).await;
    for _ in 0..47 {
        n.later.fetch_add(10 * MINUTE, SeqCst);
        assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.0, 200);
    }
    n.later.fetch_add(10 * MINUTE, SeqCst);
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.1["reason"], "part");
    // Closed by itself, and only this one.
    let (one, two) = (open(&n, &key, "anna", Level::Full).await, open(&n, &key, "anna", Level::ReadOnly).await);
    assert_eq!(raw(&n, "DELETE", "/parts", &anna, Body::empty(), &[]).await.0, 403, "a stolen sign-in closes nothing");
    assert_eq!(signed(&n, &one, "DELETE", "/parts", &anna, "").await.0, 204);
    assert_eq!(signed(&n, &one, "GET", "/acts", &anna, "").await.0, 403);
    assert_eq!(signed(&n, &two, "GET", "/acts", &anna, "").await.0, 200);
    // With the computer it was opened with.
    n.conn.lock().unwrap().execute("UPDATE factors SET removed_at = 1", []).unwrap();
    assert_eq!(signed(&n, &two, "GET", "/acts", &anna, "").await.1["reason"], "part");
    assert_eq!(n.send("POST", "/parts", &anna, opening(&n, &key, "anna", Level::Full, now()).1).await.0, 403);
}

/// Four at a time; the one that was used longest ago makes room.
#[tokio::test]
async fn parts_of_one_person_are_few() {
    let n = net().await;
    let key = computer(&n, "anna").await;
    let anna = admin(&n, "anna");
    let mut all = Vec::new();
    for _ in 0..4 {
        all.push(open(&n, &key, "anna", Level::Full).await);
        n.later.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
    }
    assert_eq!(signed(&n, &all[0], "GET", "/acts", &anna, "").await.0, 200);
    n.later.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
    all.push(open(&n, &key, "anna", Level::Full).await);
    let mut open = Vec::new();
    for p in &all {
        open.push(signed(&n, p, "GET", "/acts", &anna, "").await.0 == 200);
    }
    assert_eq!(open, [true, false, true, true, true]);
}

/// Somebody with the sign-in alone, who sends what looks like proofs, uses up
/// the room of the unproven, not that of the person's computer.
#[tokio::test]
async fn broken_proofs_do_not_use_up_the_proven_room() {
    let n = net_with(6).await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let anna = admin(&n, "anna");
    let mut last = 0;
    for _ in 0..12 {
        last = raw(&n, "GET", "/whoami", &anna, Body::empty(), &["koval1-request.x"]).await.0;
    }
    assert_eq!(last, 429);
    for _ in 0..6 {
        assert_eq!(signed(&n, &part, "GET", "/whoami", &anna, "").await.0, 200);
    }
    assert_eq!(signed(&n, &part, "GET", "/whoami", &anna, "").await.0, 429, "it has a limit too");
}

/// Whoever has no open part cannot make the server read a large body, and
/// nobody more than the route takes.
#[tokio::test]
async fn the_body_is_read_late_and_only_so_far() {
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let anna = admin(&n, "anna");
    let read = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let body = |read: &std::sync::Arc<std::sync::atomic::AtomicBool>| {
        let read = read.clone();
        Body::from_stream(futures_util::stream::once(async move {
            read.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok::<_, std::io::Error>("{}")
        }))
    };
    let old = part.sign(&said("POST", "/build", &anna, "{}"), now() - 61).unwrap();
    let stranger = opening(&n, &FactorKey::generate().unwrap(), "anna", Level::Full, now()).0.sign(&said("POST", "/build", &anna, "{}"), now()).unwrap();
    for proof in ["koval1-request.x", &old, &stranger] {
        assert_eq!(raw(&n, "POST", "/build", &anna, body(&read), &[proof]).await.0, 403);
        assert!(!read.load(std::sync::atomic::Ordering::SeqCst));
    }
    // Of an endless body no more is read than the route takes.
    let pieces = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = pieces.clone();
    let endless = Body::from_stream(futures_util::stream::iter(std::iter::repeat_with(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok::<_, std::io::Error>(vec![b'x'; 1024])
    }).take(10_000)));
    let proof = part.sign(&said("POST", "/webhooks", &anna, ""), now()).unwrap();
    assert_eq!(raw(&n, "POST", "/webhooks", &anna, endless, &[&proof]).await.0, 413);
    assert!(pieces.load(std::sync::atomic::Ordering::SeqCst) <= 10);
    let long = format!("{{\"url\": \"{}\"}}", "x".repeat(9000));
    assert_eq!(signed(&n, &part, "POST", "/webhooks", &anna, &long).await.0, 413);
}

/// Right after a start the server cannot know which proofs it took before.
#[tokio::test]
async fn right_after_a_start_a_part_is_waited_for() {
    let n = net_started(0).await;
    let key = FactorKey::generate().unwrap();
    let anna = admin(&n, "anna");
    assert_eq!(n.add("anna", &key, &n.code("anna")).await.0, 201);
    let (status, no) = n.send("POST", "/parts", &anna, opening(&n, &key, "anna", Level::Full, now()).1).await;
    assert_eq!((status, no["reason"].as_str()), (429, Some("wait")), "{no}");
    assert!((1..=15).contains(&no["wait"].as_i64().unwrap()));
}

/// One's own computers go with an open full part, never with a sign-in alone.
#[tokio::test]
async fn a_computer_is_removed_by_its_person_with_an_open_part() {
    let n = net().await;
    let (key, second) = (computer(&n, "anna").await, computer(&n, "anna").await);
    let evas = computer(&n, "eva").await;
    let (anna, eva) = (admin(&n, "anna"), admin(&n, "eva"));
    let list = |v: &Value| v["factors"].as_array().unwrap().iter().map(|f| f["id"].as_i64().unwrap()).collect::<Vec<_>>();
    let ids = list(&n.send("GET", "/factors", &anna, Value::Null).await.1);
    let evas_id = list(&n.send("GET", "/factors", &eva, Value::Null).await.1)[0];
    assert_eq!(raw(&n, "DELETE", &format!("/factors/{}", ids[0]), &anna, Body::empty(), &[]).await.1["reason"], "part");
    let reading = open(&n, &key, "anna", Level::ReadOnly).await;
    assert_eq!(signed(&n, &reading, "DELETE", &format!("/factors/{}", ids[0]), &anna, "").await.1["reason"], "read_only");
    let (first, other) = (open(&n, &key, "anna", Level::Full).await, open(&n, &second, "anna", Level::Full).await);
    // Not somebody else's, nor one that is not there: one answer.
    let missing = signed(&n, &first, "DELETE", "/factors/999", &anna, "").await;
    assert_eq!(missing.0, 404);
    assert_eq!(signed(&n, &first, "DELETE", &format!("/factors/{evas_id}"), &anna, "").await, missing);
    assert_eq!(signed(&n, &first, "DELETE", &format!("/factors/{}", ids[1]), &anna, "").await.0, 204);
    assert_eq!(list(&n.send("GET", "/factors", &anna, Value::Null).await.1), [ids[0]]);
    // What was opened with it is closed, and it opens nothing any more.
    assert_eq!(signed(&n, &other, "GET", "/acts", &anna, "").await.1["reason"], "part");
    assert_eq!(n.send("POST", "/parts", &anna, opening(&n, &second, "anna", Level::Full, now()).1).await.0, 403);
    assert_eq!(signed(&n, &first, "DELETE", &format!("/factors/{}", ids[1]), &anna, "").await, missing, "once");
    assert_eq!(n.count("SELECT COUNT(*) FROM factors WHERE removed_at IS NOT NULL AND public_key IS NOT NULL"), 1, "the key stays as evidence");
    let lines = n.lines("factor.removed");
    assert_eq!((lines.len(), lines[0].class.as_str(), lines[0].person), (1, "lasting", Some(n.row("anna"))));
    // Eva remains, so anna may remove her last one; then eva is the last administrator.
    assert_eq!(signed(&n, &first, "DELETE", &format!("/factors/{}", ids[0]), &anna, "").await.0, 204);
    let part = open(&n, &evas, "eva", Level::Full).await;
    let (status, no) = signed(&n, &part, "DELETE", &format!("/factors/{evas_id}"), &eva, "").await;
    assert_eq!((status, no["reason"].as_str()), (409, Some("last")), "{no}");
    assert_eq!(list(&n.send("GET", "/factors", &eva, Value::Null).await.1), [evas_id]);
    // One more of her own, and the first may go.
    computer(&n, "eva").await;
    assert_eq!(signed(&n, &part, "DELETE", &format!("/factors/{evas_id}"), &eva, "").await.0, 204);
}

/// An administrator who has not used their computer for 30 days may be gone:
/// they do not count as the one who remains, and lose nothing.
#[tokio::test]
async fn who_was_not_here_for_a_month_does_not_remain() {
    let n = net().await;
    let (annas, evas) = (computer(&n, "anna").await, computer(&n, "eva").await);
    let anna = admin(&n, "anna");
    let part = open(&n, &annas, "anna", Level::Full).await;
    let id = n.count(&format!("SELECT id FROM factors WHERE person = {}", n.row("anna")));
    let long_ago = |days: i64| {
        let (at, eva) = (now() - days * 86_400, n.row("eva") as i64);
        n.conn.lock().unwrap().execute("UPDATE factors SET made_at = ?1, used_at = ?1 WHERE person = ?2", [at, eva]).unwrap();
    };
    long_ago(31);
    let remove = async || signed(&n, &part, "DELETE", &format!("/factors/{id}"), &anna, "").await;
    let (status, no) = remove().await;
    assert_eq!((status, no["reason"].as_str()), (409, Some("last")), "{no}");
    // Eva's computer still works, and with its use she is there again.
    open(&n, &evas, "eva", Level::Full).await;
    assert_eq!(remove().await.0, 204);
    // Never used, but added lately.
    long_ago(29);
    let eva = n.row("eva") as i64;
    assert!(crate::factors::in_use(&n.conn.lock().unwrap(), eva, ADDRESS, false).unwrap());
}

/// Whoever may add a computer may remove it: a lost one, also without being an
/// administrator.
#[tokio::test]
async fn everybody_removes_their_own_computer() {
    let n = net().await;
    let (ola, key) = (n.token("ola", &["koval-build"]), FactorKey::generate().unwrap());
    let body = n.body("ola", &key, &n.code("ola"), ADDRESS, now());
    assert_eq!(n.send("POST", "/factors/computers", &ola, body).await.0, 201);
    let (part, body) = opening(&n, &key, "ola", Level::Full, now());
    assert_eq!(n.send("POST", "/parts", &ola, body).await.0, 201);
    let id = n.count("SELECT id FROM factors");
    assert_eq!(n.send("DELETE", &format!("/factors/{id}"), &ola, Value::Null).await.0, 403, "not with the sign-in alone");
    assert_eq!(signed(&n, &part, "DELETE", &format!("/factors/{id}"), &ola, "").await.0, 204);
    assert_eq!(n.count("SELECT COUNT(*) FROM factors WHERE removed_at IS NULL"), 0);
}

/// What was noted in a change that was taken back is noted again.
#[tokio::test]
async fn a_time_that_was_not_kept_is_written_again() {
    let n = net().await;
    let (parts, conn) = (crate::parts::Parts::started_at(now() - 1000), n.conn.lock().unwrap());
    let kept = || conn.query_row("SELECT CAST(value AS INTEGER) FROM server_facts WHERE name = 'proofs_until'", [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let at = now();
    let tx = conn.unchecked_transaction().unwrap();
    parts.note_time(&tx, at).unwrap();
    tx.rollback().unwrap();
    assert!(kept() < at);
    parts.note_time(&conn, at + 1).unwrap();
    assert!(kept() > at);
}

/// A start forgets which proofs were taken, but not until when: also with a
/// clock that was set back in between none is taken twice.
#[tokio::test]
async fn a_start_does_not_take_what_the_last_one_took() {
    let n = net().await;
    let key = computer(&n, "anna").await;
    open(&n, &key, "anna", Level::Full).await;
    let conn = n.conn.lock().unwrap();
    let until: i64 = conn.query_row("SELECT CAST(value AS INTEGER) FROM server_facts WHERE name = 'proofs_until'", [], |r| r.get(0)).unwrap();
    assert!((now()..=now() + 20).contains(&until), "{until}");
    // Much later by the clock of the last start.
    conn.execute("UPDATE server_facts SET value = ?1 WHERE name = 'proofs_until'", [(now() + 500).to_string()]).unwrap();
    let after = crate::parts::Parts::after(&conn).unwrap();
    use koval_provenance::proof::OneTime as _;
    assert!(after.proofs_of(1).take(&key.id(), &[1; 24], now() + 505, now() + 500).is_err());
    assert!(after.proofs_of(1).take(&key.id(), &[1; 24], now() + 511, now() + 505).is_ok());
}

/// One rule for every row there is: a part for reading reads lists and states,
/// and closes itself.
#[tokio::test]
async fn a_part_for_reading_changes_nothing_anywhere() {
    use axum::routing::MethodFilter;
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::ReadOnly).await;
    let anna = admin(&n, "anna");
    let (mut refused, mut read) = (0, 0);
    for row in crate::routes::table::ROUTES.iter().filter(|r| matches!(r.access, crate::routes::table::Access::Needs(_)) && r.path != "/parts") {
        let method = [(MethodFilter::GET, "GET"), (MethodFilter::POST, "POST"), (MethodFilter::DELETE, "DELETE")].into_iter().find(|m| m.0 == row.method).unwrap().1;
        let path = row.path.split('/').map(|p| if p.starts_with(':') { "1" } else { p }).collect::<Vec<_>>().join("/");
        let (_, answer) = signed(&n, &part, method, &path, &anna, "").await;
        // Addresses of plugins: looked at one by one in `plugins/api_tests.rs`.
        let may = method == "GET" && !row.contents || row.plugin;
        assert_eq!(answer["reason"] != "read_only", may, "{method} {path}: {answer}");
        *(if may { &mut read } else { &mut refused }) += 1;
    }
    assert!(refused > 20 && read > 15, "{refused} {read}");
    assert_eq!(signed(&n, &part, "POST", "/parts", &anna, "").await.1["reason"], "read_only");
    assert_eq!(signed(&n, &part, "DELETE", "/parts", &anna, "").await.0, 204);
}

/// Openings are counted for each address and for all together.
#[tokio::test]
async fn openings_have_a_limit() {
    let n = net_with(6).await;
    let key = computer(&n, "anna").await;
    let anna = admin(&n, "anna");
    let mut body = opening(&n, &key, "anna", Level::Full, now()).1;
    // The key is known, and the proof is of another one.
    let foreign = FactorKey::generate().unwrap().open_part(Person { issuer: &n.idp.issuer, subject: "anna" }, Level::Full, ADDRESS, now()).unwrap().1;
    body["proof"] = json!(foreign);
    let mut answers = std::collections::BTreeMap::new();
    for _ in 0..40 {
        *answers.entry(n.send("POST", "/parts", &anna, body.clone()).await.0).or_insert(0) += 1;
    }
    assert_eq!(answers, [(403, 6), (429, 34)].into());
    assert_eq!(n.lines("factor.denied").len(), 7, "one for all that were too many");
    let part = open(&n, &key, "anna", Level::Full).await;
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.0, 200);
    // Another program takes nothing from it.
    let claims = with(&n.idp.claims(&["koval-admin"]), "sub", json!("anna"));
    let panel = n.key.mint(&with(&claims, "azp", json!("koval-panel")));
    for _ in 0..1100 {
        n.send("POST", "/parts", &panel, json!({})).await;
    }
    open(&n, &key, "anna", Level::Full).await;
    for _ in 0..1100 {
        n.send("POST", "/parts", &anna, json!({})).await;
    }
    let good = opening(&n, &key, "anna", Level::Full, now()).1;
    assert_eq!(n.send("POST", "/parts", &anna, good).await.1["reason"], "crowded", "nothing more is looked at");
    // One more for each minute that began meanwhile.
    assert!((14..=17).contains(&n.lines("factor.denied").len()));
}

/// Each opening is a line that is kept for ever.
#[tokio::test]
async fn right_openings_have_a_limit_too() {
    let n = net().await;
    let key = computer(&n, "anna").await;
    let evas = computer(&n, "eva").await;
    for _ in 0..20 {
        open(&n, &key, "anna", Level::Full).await;
    }
    let good = |time| opening(&n, &key, "anna", Level::Full, time).1;
    assert_eq!(n.send("POST", "/parts", &admin(&n, "anna"), good(now())).await.0, 429);
    open(&n, &evas, "eva", Level::Full).await;
    n.later.fetch_add(MINUTE, std::sync::atomic::Ordering::SeqCst);
    open(&n, &key, "anna", Level::Full).await;
    assert_eq!(n.lines("part.opened").len(), 22);
}

/// Each person has a memory of their own, and a signed request is counted on
/// every route.
#[tokio::test]
async fn nobody_fills_the_memory_of_others() {
    use koval_provenance::proof::OneTime as _;
    let n = net_with(6).await;
    let (key, evas) = (computer(&n, "anna").await, computer(&n, "eva").await);
    let part = open(&n, &key, "anna", Level::Full).await;
    let mut last = 0;
    for _ in 0..7 {
        last = signed(&n, &part, "GET", "/factors", &admin(&n, "anna"), "").await.0;
    }
    assert_eq!(last, 429, "signed, it is counted");
    let service = crate::parts::Parts::started_at(now() - 1000);
    let take = |person: i64, i: u32| {
        let mut nonce = [0; 24];
        nonce[..4].copy_from_slice(&i.to_be_bytes());
        // Of many parts, one after the other.
        service.proofs_of(person).take(&koval_provenance::proof::KeyId::of(&(i / 1000).to_be_bytes()), &nonce, now(), now())
    };
    assert!((0..100_000).any(|i| take(1, i).is_err()), "it has an end");
    assert!((0..1000).all(|i| take(2, i).is_ok()));
    open(&n, &evas, "eva", Level::Full).await;
}

/// A request that is sent again takes nothing from the person's `koval`.
#[tokio::test]
async fn a_repeated_request_does_not_use_up_the_proven_room() {
    let n = net_with(3).await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let anna = admin(&n, "anna");
    let proof = part.sign(&said("GET", "/acts", &anna, ""), now()).unwrap();
    assert_eq!(raw(&n, "GET", "/acts", &anna, Body::empty(), &[&proof]).await.0, 200);
    for _ in 0..3 {
        assert_eq!(raw(&n, "GET", "/acts", &anna, Body::empty(), &[&proof]).await.0, 403);
    }
    assert_eq!(raw(&n, "GET", "/acts", &anna, Body::empty(), &[&proof]).await.0, 429, "it is counted all the same");
    for _ in 0..2 {
        assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.0, 200);
    }
}

/// Also by a server that remembers nothing of the last one.
#[tokio::test]
async fn an_opening_is_good_once_for_ever() {
    let n = net().await;
    let key = computer(&n, "anna").await;
    let (part, body) = opening(&n, &key, "anna", Level::Full, now());
    let (person, conn) = (n.row("anna") as i64, &n.conn);
    let open = |parts: &crate::parts::Parts| parts.open(conn, crate::parts::Sender { person, client: "koval-cli" }, part.public_key(), Level::Full, body["proof"].as_str().unwrap(), ADDRESS, &n.log);
    assert!(open(&crate::parts::Parts::started_at(now() - 1000)).is_ok());
    assert!(matches!(open(&crate::parts::Parts::started_at(now() - 1000)), Err(crate::factors::No::Proof)));
    assert_eq!(n.lines("part.opened").len(), 1);
}

/// Unblocked again, the person opens a new one.
#[tokio::test]
async fn blocking_closes_the_part() {
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let evas = open(&n, &computer(&n, "eva").await, "eva", Level::Full).await;
    let (anna, eva, row) = (admin(&n, "anna"), admin(&n, "eva"), n.row("anna"));
    // Not an administrator any more: such an account is blocked without an act.
    n.conn.lock().unwrap().execute("UPDATE act_people SET admin = 0 WHERE person = ?1", [row as i64]).unwrap();
    assert_eq!(signed(&n, &evas, "DELETE", &format!("/admin/tokens/{row}"), &eva, "").await.0, 204);
    assert_eq!(signed(&n, &evas, "POST", &format!("/admin/tokens/{row}/restore"), &eva, "").await.0, 204);
    assert_eq!(signed(&n, &part, "GET", "/acts", &anna, "").await.1["reason"], "part");
    assert_eq!(raw(&n, "GET", "/whoami", &anna, Body::empty(), &[]).await.0, 200);
    assert_eq!(signed(&n, &evas, "GET", "/acts", &eva, "").await.0, 200);
}

/// The same for a request: that it was signed is noted before it is answered,
/// not only that a part was opened.
#[tokio::test]
async fn the_time_of_a_signed_request_is_kept_too() {
    let n = net().await;
    let part = open(&n, &computer(&n, "anna").await, "anna", Level::Full).await;
    let anna = admin(&n, "anna");
    let (parts, conn) = (&n.factors.parts, n.conn.lock().unwrap());
    // Longer after the opening than its note reaches ahead.
    let later = now() + 60;
    let request = said("GET", "/acts", &anna, "");
    let proof = part.sign(&request, later).unwrap();
    let person = crate::db::principal_id_for_test(&conn, "anna");
    let right = parts.begin(&proof, crate::parts::Sender { person, client: "koval-cli" }, None, later).and_then(|b| b.finish(&request, later));
    assert!(parts.take(&conn, &right.ok().unwrap(), ADDRESS, later).is_ok());
    let until: i64 = conn.query_row("SELECT CAST(value AS INTEGER) FROM server_facts WHERE name = 'proofs_until'", [], |r| r.get(0)).unwrap();
    assert!(until >= later, "{until} {later}");
}
