//! Reading and approving in the panel with a key of its own and a phone code:
//! docs/api.md, "The panel's own key", against a stand-in. It sees that a request
//! is signed, not whether the signature is right: that is the server's to test.

use super::acts::{calls, refusal, says, ACT};
use super::*;
use crate::panel::approve::{PanelKey, SessionKey};
use axum::response::Response;
use koval_client::client::Signer;
use koval_client::KovalError;
use koval_provenance::proof::{FactorKey, Level, Request, HEADER};

const WORD: &str = "account 17 7K2M";

struct Key(Arc<FactorKey>);
struct By(Arc<FactorKey>, String);

impl Signer for By {
    fn sign(&self, method: &str, path: &str, body: [u8; 48], token: [u8; 48]) -> Result<Option<String>, KovalError> {
        Ok(Some(self.0.sign_request(&Request { method, path, body, token, server: &self.1 }, Level::Full, crate::panel::now()).unwrap()))
    }
}

impl PanelKey for Key {
    fn signer(&self, server: &str) -> Arc<dyn Signer> {
        Arc::new(By(self.0.clone(), server.into()))
    }
    fn session(&self) -> Result<Arc<dyn SessionKey>, KovalError> {
        Ok(Arc::new(Key(Arc::new(FactorKey::generate().unwrap()))))
    }
}

impl SessionKey for Key {
    fn public_key(&self) -> Vec<u8> {
        self.0.public_key().to_vec()
    }
    fn signer(&self, server: &str) -> Arc<dyn Signer> {
        Arc::new(By(self.0.clone(), server.into()))
    }
}

/// What the stand-in for the server holds.
#[derive(Default)]
pub(super) struct Keyed {
    text: Mutex<Option<(String, String)>>,
    /// The next answers to approve, refuse and disown, when not the usual.
    next: Mutex<Vec<(u16, Value)>>,
    /// Codes that were taken; each works once.
    used: Mutex<Vec<String>>,
    /// A part is open for one of these keys.
    parts: Mutex<Vec<String>>,
    /// Parts that KOVAL has closed: what is signed with their keys is refused.
    ended: Mutex<Vec<String>>,
    over: Mutex<bool>,
    /// KOVAL knows no key of this panel, and no part.
    no_key: Mutex<bool>,
    wrong: Mutex<u64>,
    /// Address and key id of every signed request.
    signed: Mutex<Vec<(String, String)>>,
}

/// In front of the stand-in: notes who signs what.
pub(super) async fn note(State(w): W, request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if let Some(proof) = request.headers().get(HEADER).and_then(|v| v.to_str().ok()) {
        let id = koval_provenance::proof::RequestProof::read(proof).unwrap().key_id().to_string();
        w.keyed.signed.lock().unwrap().push((format!("{} {}", request.method(), request.uri().path()), id));
    }
    next.run(request).await
}

pub(super) fn unknown(w: &World, h: &HeaderMap) -> bool {
    *w.keyed.no_key.lock().unwrap() || signed_by(&w.keyed.ended, h)
}

/// Only a signed request has a place; the token of the person is in the signature.
fn place(w: &World, h: &HeaderMap) -> Result<(), Response> {
    if h.get(HEADER).is_some() && unknown(w, h) { return Err(refusal(403, "part")); }
    if h.get(HEADER).is_some() { Ok(()) } else { w.calls.lock().unwrap().push("WITHOUT PLACE".into()); Err(refusal(403, "place")) }
}

/// Signed with the key of a part that is open, and not only with the panel's.
pub(super) fn part_open(w: &World, h: &HeaderMap) -> bool {
    signed_by(&w.keyed.parts, h)
}

fn signed_by(keys: &Mutex<Vec<String>>, h: &HeaderMap) -> bool {
    use base64::Engine as _;
    let id = h.get(HEADER).and_then(|v| v.to_str().ok()).map(|p| koval_provenance::proof::RequestProof::read(p).unwrap().key_id().to_string());
    let of = |key: &String| koval_provenance::proof::KeyId::of(&base64::engine::general_purpose::STANDARD.decode(key).unwrap()).to_string();
    id.is_some_and(|id| keys.lock().unwrap().iter().any(|k| of(k) == id))
}

pub(super) async fn list(State(w): W, h: HeaderMap) -> Response {
    w.calls.lock().unwrap().push("GET /acts".into());
    if let Err(e) = place(&w, &h) { return e; }
    let all = if *w.keyed.over.lock().unwrap() { json!([]) } else { json!([{"number": ACT, "act": "rights.grant", "client": "ci-bot\u{202e}", "proven": false, "address": "203.0.113.9", "asked_at": "2026-12-31T10:00:00+00:00"}]) };
    Json(json!({"schema": 1, "acts": all})).into_response()
}

fn shown(w: &World) -> Value {
    let (en, pl) = w.keyed.text.lock().unwrap().clone().unwrap_or(("Unblock account 17.\nIt can build again.".into(), "Odblokuj konto 17.\nZnowu może budować.".into()));
    json!({"schema": 1, "number": ACT, "snapshot": format!("sha384:{:x}", en.len()), "word": WORD, "text": {"en": en, "pl": pl}, "address": "203.0.113.9", "until": "2026-12-31T10:05:00+00:00"})
}

/// The code of the body, used up; or the part is open.
fn proof(w: &World, b: &Value, may_be_part: bool) -> Result<(), Response> {
    match b["proof"]["phone"].as_str() {
        None if may_be_part && !w.keyed.parts.lock().unwrap().is_empty() => Ok(()),
        None => Err(refusal(403, "no_factor")),
        Some("000000") => Err(refusal(403, "wrong_proof")),
        Some(c) if w.keyed.used.lock().unwrap().contains(&c.to_string()) => Err(refusal(403, "wrong_proof")),
        Some(c) => { w.keyed.used.lock().unwrap().push(c.into()); Ok(()) }
    }
}

fn answered(w: &World, v: Value) -> Response {
    let mut r = Json(v).into_response();
    let n = std::mem::take(&mut *w.keyed.wrong.lock().unwrap());
    if n > 0 { r.headers_mut().insert("koval-wrong-codes", n.into()); }
    r
}

pub(super) fn routes() -> Router<Arc<World>> {
    async fn end(w: &World, h: &HeaderMap, n: &str, what: &str, b: &Value) -> Response {
        w.calls.lock().unwrap().push(format!("POST /acts/{n}/{what} {}", b["word"].as_str().unwrap_or("-")));
        let ms = *w.slow_ms.lock().unwrap();
        tokio::time::sleep(Duration::from_millis(ms)).await;
        if let Err(e) = place(w, h).and_then(|()| proof(w, b, what != "approve")) { return e; }
        if let Some((status, v)) = { let mut n = w.keyed.next.lock().unwrap(); if n.is_empty() { None } else { Some(n.remove(0)) } } {
            return (StatusCode::from_u16(status).unwrap(), Json(v)).into_response();
        }
        if what == "approve" && b["snapshot"] != shown(w)["snapshot"] {
            let mut v = shown(w);
            v["reason"] = json!("changed");
            return (StatusCode::CONFLICT, Json(v)).into_response();
        }
        *w.keyed.over.lock().unwrap() = true;
        answered(w, json!({"schema": 1, "number": n, "status": "approved", "ended": 2, "stopped": true}))
    }
    Router::new()
        .route("/acts/:number/show", post(|State(w): W, Path(n): Path<String>, h: HeaderMap, Json(b): Json<Value>| async move {
            w.calls.lock().unwrap().push(format!("POST /acts/{n}/show"));
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if let Err(e) = place(&w, &h).and_then(|()| proof(&w, &b, true)) { return e; }
            answered(&w, shown(&w))
        }))
        .route("/acts/:number/approve", post(|State(w): W, Path(n): Path<String>, h: HeaderMap, Json(b): Json<Value>| async move { end(&w, &h, &n, "approve", &b).await }))
        .route("/acts/:number/refuse", post(|State(w): W, Path(n): Path<String>, h: HeaderMap, Json(b): Json<Value>| async move { end(&w, &h, &n, "refuse", &b).await }))
        .route("/acts/:number/disown", post(|State(w): W, Path(n): Path<String>, h: HeaderMap, Json(b): Json<Value>| async move { end(&w, &h, &n, "disown", &b).await }))
        .route("/parts", post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            w.calls.lock().unwrap().push("POST /parts".into());
            if let Err(e) = place(&w, &h).and_then(|()| proof(&w, &json!({"proof": {"phone": b["phone"]}}), false)) { return e; }
            w.keyed.parts.lock().unwrap().push(b["key"].as_str().unwrap().into());
            (StatusCode::CREATED, answered(&w, json!({"schema": 1, "level": "full", "until": "2026-12-31T18:00:00+00:00", "idle": 900}))).into_response()
        }))
}

pub(super) async fn keyed() -> Rig {
    let r = rig_of(true, |_| Config::new("koval-panel", None, "").unwrap(), Some(Arc::new(Key(Arc::new(FactorKey::generate().unwrap()))))).await;
    r.login(1, "alice").await;
    r
}

impl Keyed {
    pub(super) fn refuse_next(&self, answer: (u16, Value)) {
        self.next.lock().unwrap().push(answer);
    }

    /// KOVAL closes every part, and knows the panel's own key still.
    pub(super) fn parts_end(&self) {
        let ended = std::mem::take(&mut *self.parts.lock().unwrap());
        self.ended.lock().unwrap().extend(ended);
    }
}

impl Rig {
    /// Opens the act that waits and its text.
    async fn reads(&self, code: &str) -> Patch {
        self.go(1, "att:482913").await;
        self.until(1, "the act", |s| s["x_can"].to_string().contains("read")).await;
        self.click(1, "x_read", json!({"x_at": ACT, "x_code": code})).await
    }

    fn sends(&self, what: &str) -> usize {
        calls(self, what).len()
    }
}

fn at(s: &Patch) -> Value {
    s["x_at"].clone()
}

#[tokio::test]
async fn an_act_of_another_program_is_read_and_approved_with_two_codes() {
    let r = keyed().await;
    let s = r.until(1, "the wish", |s| !s["att"].as_array().unwrap().is_empty()).await;
    assert_eq!((&s["att"][0]["id"], &s["att_note"]), (&json!(ACT), &json!("")));
    r.go(1, "att:482913").await;
    let s = r.now(1);
    says(&s, "x_text", "calls itself ci-bot (NOT PROVEN), from 203.0.113.9");
    assert_eq!(s["x_big"], "koval approve 482913", "the better way stands first");
    let s = r.reads("314159").await;
    says(&s, "x_text", "Unblock account 17.");
    look("act-text", &s);
    says(&s, "x_note", "NEW code");
    assert_eq!((&s["x_big"], &s["x_code"]), (&json!(WORD), &json!("")));
    // The wrong word is not sent, and costs no code.
    let no = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": "account 17 7K2N", "x_code": "271828"})).await;
    says(&no, "error", "not the word");
    assert_eq!(r.sends("/approve"), 0);
    // The code that opened the text does not approve.
    let no = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": "314159"})).await;
    says(&no, "error", "used already");
    assert_eq!((&no["x_code"], &no["x_word"]), (&json!(""), &json!("")));
    let done = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": " Account 17  7k2m", "x_code": "271828"})).await;
    says(&done, "x_head", "it is done");
    // No code ever went to the page or into the log.
    let sent = r.world.sent.lock().unwrap().clone();
    for code in ["314159", "271828"] {
        assert!(!sent.contains(code) && !LOGGED.lock().unwrap().contains(code), "{code}");
    }
}

/// A press belongs to the text that the page showed.
#[tokio::test]
async fn a_changed_text_and_an_old_press_do_nothing() {
    let r = keyed().await;
    let s = r.reads("111111").await;
    *r.world.keyed.text.lock().unwrap() = Some((format!("Unblock account 17. It has MORE rights now.\n{}", "line\n".repeat(30)), "PL".into()));
    let now = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": "222222"})).await;
    look("act-changed", &now);
    says(&now, "error", "NOTHING WAS DONE");
    says(&now, "x_text", "MORE rights");
    assert!(!now["x_can"].to_string().contains("approve"), "the new text is not read to its end");
    for old in [json!({"x_at": at(&s), "x_word": WORD, "x_code": "333333"}), json!({"x_at": at(&now), "x_word": WORD, "x_code": "333333"})] {
        r.click(1, "x_approve", old).await;
    }
    assert_eq!(r.sends("/approve"), 1);
}

#[tokio::test]
async fn a_text_with_hidden_signs_is_not_shown_and_not_approved() {
    for bad in ["Remove\u{200b} it.", "\u{1b}[2JAuthorize", "\u{5d0} 12", "\u{202e}abc", "", "Block \"\u{2068}\u{5d0} 12\u{2069}\"."] {
        let r = keyed().await;
        *r.world.keyed.text.lock().unwrap() = Some((bad.into(), "PL".into()));
        let s = r.reads("111111").await;
        look("act-hidden", &s);
        says(&s, "x_bad", "shows nothing of it");
        assert!(!s["x_can"].to_string().contains("approve") && !s["x_text"].as_str().unwrap().contains("it."), "{bad:?}");
        r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": "222222"})).await;
        assert_eq!(r.sends("/approve"), 0);
    }
}

#[tokio::test]
async fn each_refusal_has_its_own_words_in_both_languages() {
    let r = keyed().await;
    let mut n = 200_000;
    for (status, reason, en, pl) in [
        (403, "place", "panel's key", "klucza tego panelu"), (403, "needs_computer", "only the key of a computer", "tylko klucz komputera"), (403, "no_factor", "no phone code", "nie masz kodu"),
        (403, "phone_off", "ten wrong ones", "dziesięciu"), (403, "clock", "clock", "Zegar"), (429, "wait", "half a minute", "pół minuty"), (422, "word", "does not fit", "nie pasuje"),
        (409, "impossible", "cannot do it now: E", "teraz tego zrobić: P"), (500, "failed", "Nothing was changed", "Nic się nie zmieniło"), (503, "", "event log", "dzienniku"),
    ] {
        for (polish, words) in [(false, en), (true, pl)] {
            if r.now(1)["pl"] != polish { r.go(1, "lang").await; }
            n += 2;
            let s = r.reads(&n.to_string()).await;
            let code = if status == 503 { "KV-L0001" } else { "KV-U0004" };
            r.world.keyed.next.lock().unwrap().push((status, json!({"code": code, "reason": reason, "message": "m", "text": {"en": "E", "pl": "P"}})));
            let s = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": (n + 1).to_string()})).await;
            says(&s, "error", words);
        }
    }
}

#[tokio::test]
async fn too_late_and_a_lost_answer_are_not_the_same() {
    let r = keyed().await;
    let s = r.reads("111111").await;
    r.world.keyed.next.lock().unwrap().push((409, json!({"reason": "over", "status": "expired", "message": "m"})));
    let s = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": "222222"})).await;
    says(&s, "x_head", "too late");
    let r = keyed().await;
    let s = r.reads("111111").await;
    // Cut off on the way: no JSON.
    r.world.keyed.next.lock().unwrap().push((200, json!("half")));
    let s = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": "222222"})).await;
    assert!(!s["error"].as_str().unwrap().contains("Nothing"), "{}", s["error"]);
}

#[tokio::test]
async fn saying_no_takes_a_code_too_and_not_mine_ends_the_program() {
    let r = keyed().await;
    *r.world.keyed.text.lock().unwrap() = Some(("line\n".repeat(30) + "end", "PL".into()));
    let s = r.reads("111111").await;
    let s = r.click(1, "x_not_mine", json!({"x_at": at(&s), "x_code": ""})).await;
    says(&s, "error", "takes a new code");
    assert!(s["x_can"].to_string().contains("f_code") && r.sends("/disown") == 0);
    r.click(1, "x_not_mine", json!({"x_at": at(&s), "x_code": "222222"})).await;
    says(&r.now(1), "x_head", "refused");
    r.go(1, "acts").await;
    says(&r.now(1), "x_head", "cannot ask you again for a day");
}

/// With the part open the text needs no code, the approval always does; wrong
/// codes of somebody else are told.
#[tokio::test]
async fn the_open_part_reads_and_approves_nothing() {
    let r = keyed().await;
    r.go(1, "acts").await;
    says(&r.click(1, "x_open", json!({"x_code": "12"})).await, "error", "six digits");
    says(&r.click(1, "x_open", json!({"x_code": "000000"})).await, "error", "wrong");
    *r.world.keyed.wrong.lock().unwrap() = 4;
    let s = r.click(1, "x_open", json!({"x_code": "444444"})).await;
    says(&s, "x_note", "is open");
    says(&s, "x_bad", "4 wrong codes were typed");
    assert!(!s["x_can"].to_string().contains("open"));
    let s = r.reads("").await;
    says(&s, "x_text", "Unblock account 17.");
    let no = r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": ""})).await;
    says(&no, "error", "six digits");
    assert_eq!(r.sends("/approve"), 0);
    r.click(1, "x_refuse", json!({"x_at": at(&s), "x_code": ""})).await;
    assert_eq!(r.sends("/refuse"), 1);
}

/// The person has gone elsewhere: the text does not follow, a refusal is said.
#[tokio::test]
async fn late_answers_about_an_act_find_their_place() {
    let r = keyed().await;
    r.go(1, "att:482913").await;
    *r.world.slow_ms.lock().unwrap() = 500;
    tokio::join!(r.click(1, "x_read", json!({"x_at": ACT, "x_code": "111111"})), async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        r.go(1, "webhooks").await
    });
    let s = r.now(1);
    assert_eq!((&s["screen"], &s["x_text"], &s["x_view"]), (&json!("webhooks"), &json!(""), &json!("")));
    *r.world.slow_ms.lock().unwrap() = 0;
    let s = r.reads("222222").await;
    *r.world.slow_ms.lock().unwrap() = 500;
    r.world.keyed.next.lock().unwrap().push((422, json!({"reason": "word", "message": "m"})));
    let (late, _) = tokio::join!(r.click(1, "x_approve", json!({"x_at": at(&s), "x_word": WORD, "x_code": "333333"})), async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        r.go(1, "webhooks").await
    });
    says(&late, "error", "482913: The word does not fit");
    assert_eq!(r.now(1)["screen"], "webhooks");
}

/// A server that does not know the panel's key refuses whatever is signed with
/// it. The panel goes on as one without a key, and nothing else breaks.
#[tokio::test]
async fn a_key_that_nobody_entered_takes_nothing_away() {
    let r = rig_of(true, |_| Config::new("koval-panel", None, "").unwrap(), Some(Arc::new(Key(Arc::new(FactorKey::generate().unwrap()))))).await;
    *r.world.keyed.no_key.lock().unwrap() = true;
    let s = r.login(1, "alice").await;
    says(&s, "att_note", "koval approve");
    let asked = r.sends("GET /acts");
    assert_eq!(r.sends("WITHOUT PLACE"), 0);
    r.go(1, "acts").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(r.sends("GET /acts"), asked, "it is not asked again and again");
    r.go(1, "tokens").await;
    assert_eq!(r.now(1)["tokens"].as_array().unwrap().len(), 3);
}

/// KOVAL closes a part by itself: the next request goes without it.
#[tokio::test]
async fn a_part_that_ended_is_forgotten() {
    let r = keyed().await;
    r.go(1, "acts").await;
    r.click(1, "x_open", json!({"x_code": "444444"})).await;
    *r.world.keyed.no_key.lock().unwrap() = true;
    r.go(1, "tokens").await;
    assert_eq!(r.now(1)["tokens"].as_array().unwrap().len(), 3);
    r.go(1, "computers").await;
    assert!(!r.now(1)["x_can"].to_string().contains("lock"));
}

/// KOVAL closes the administrator's part after 15 minutes without use, and each
/// request signed with its key is a use. So only what a person does is signed
/// with it, never a question that the panel asks by itself.
#[tokio::test]
async fn the_panel_does_not_keep_the_part_open_by_itself() {
    let r = keyed().await;
    r.world.acts.wishes.lock().unwrap().push(("111222".into(), "koval-panel".into(), "alice".into(), "waiting".into()));
    r.go(1, "acts").await;
    r.click(1, "x_open", json!({"x_code": "444444"})).await;
    let own = r.world.keyed.signed.lock().unwrap().iter().find(|x| x.0 == "POST /parts").unwrap().1.clone();
    // With a signed act of the panel's own that waits, on both screens that ask by themselves.
    r.asks(1).await;
    r.world.keyed.signed.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    r.go(1, "builds").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let polls = r.world.keyed.signed.lock().unwrap().clone();
    assert!(polls.iter().any(|p| p.0 == "GET /acts") && polls.iter().any(|p| p.0.starts_with("GET /acts/")), "{polls:?}");
    assert!(polls.iter().all(|p| p.1 == own), "{polls:?}");
    // What the person does is signed with the part.
    r.go(1, "tokens").await;
    assert!(r.world.keyed.signed.lock().unwrap().iter().any(|p| p.0 == "GET /admin/tokens" && p.1 != own));
}

/// The trial with a real server showed it: KOVAL takes twenty requests a minute,
/// and with the part open each press sent two.
#[tokio::test]
async fn the_open_part_does_not_double_every_request() {
    let r = keyed().await;
    r.go(1, "acts").await;
    r.click(1, "x_open", json!({"x_code": "444444"})).await;
    r.go(1, "tokens").await;
    r.world.keyed.signed.lock().unwrap().clear();
    for a in ["tokens", "computers", "root", "tokens"] { r.go(1, a).await; }
    let signed: Vec<String> = r.world.keyed.signed.lock().unwrap().iter().map(|x| x.0.clone()).collect();
    assert_eq!(signed, ["GET /admin/tokens", "GET /admin/root-acts", "GET /admin/tokens"]);
    // It ended a moment after KOVAL had taken its key: asked again without it.
    r.world.keyed.parts.lock().unwrap().clear();
    *r.world.keyed.no_key.lock().unwrap() = true;
    r.go(1, "tokens").await;
    assert_eq!(r.now(1)["tokens"].as_array().unwrap().len(), 3);
}

/// Without an open part a request of an administrator carries no key: the
/// panel's own opens nothing there.
#[tokio::test]
async fn the_panels_own_key_signs_nothing_of_administrators() {
    let r = keyed().await;
    r.go(1, "tokens").await;
    r.go(1, "tk_pick:2").await;
    r.go(1, "tk_revoke").await;
    r.go(1, "tk_revoke_yes").await;
    assert_eq!(calls(&r, "DELETE /admin/tokens").len(), 1);
    assert!(!r.world.keyed.signed.lock().unwrap().iter().any(|p| p.0.contains("/admin/")));
}
