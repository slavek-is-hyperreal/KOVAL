//! What an administrator has not looked at, and how they are told: against the
//! stand-in, which answers as docs/notices.md says.

use super::acts::{calls, refusal, says, ACT};
use super::*;

#[derive(Default)]
pub(super) struct Notices {
    pub acts: Mutex<Vec<Value>>,
    pub notices: Mutex<Vec<Value>>,
    /// Set by now; the others are as at first.
    ways: Mutex<HashMap<String, String>>,
    mail: Mutex<Option<Option<&'static str>>>,
}

const REASONS: [(&str, &str, &str, &str); 4] = [("acts", "now", "A dangerous act was done", "Wykonano niebezpieczną czynność"), ("access", "invited", "Somebody asks for access", "Ktoś prosi o dostęp"), ("refused", "daily", "Many refused sign-ins", "Wiele odrzuconych logowań"), ("waiting", "panel", "A plugin waits for consent", "Wtyczka czeka na zgodę")];

fn rank(way: &str) -> usize {
    ["never", "panel", "daily", "invited", "now"].iter().position(|w| *w == way).unwrap()
}

pub(super) fn act(id: i64, act: &str, name: &str, mine: bool, text: &str) -> Value {
    json!({"id": id, "act": act, "name": name, "by": if mine { 1 } else { 7 }, "mine": mine, "at": "2026-12-31T10:07:30+00:00", "factor": "phone", "text": {"en": text, "pl": format!("PL {text}")}})
}

fn notice(id: i64, count: i64, lines: &[&str]) -> Value {
    json!({"id": id, "reason": "factors", "text": {"en": "A second factor changed", "pl": "Zmienił się drugi składnik"}, "count": count, "lines": lines.iter().map(|l| json!({"en": l, "pl": format!("PL {l}")})).collect::<Vec<_>>(),
        "first_at": "2026-12-31T09:00:00+00:00", "last_at": "2026-12-31T09:30:00+00:00", "mailed_at": null})
}

pub(super) fn unseen(w: &World, who: &str) -> (&'static str, String) {
    let n = w.notices.acts.lock().unwrap().len();
    if who == "alice" && n > 0 { ("koval-acts-unseen", n.to_string()) } else { ("koval-nothing-new", String::new()) }
}

pub(super) fn routes() -> Router<Arc<World>> {
    Router::new()
        .route("/notices", get(|State(w): W, h: HeaderMap| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            w.calls.lock().unwrap().push("GET /notices".into());
            if *w.fail_change.lock().unwrap() { return refuse(500, "KV-I0001", "broken"); }
            let acts = w.notices.acts.lock().unwrap().clone();
            Json(json!({"schema": 1, "unseen_acts": acts.len(), "acts": acts, "notices": *w.notices.notices.lock().unwrap()})).into_response()
        }))
        .route("/notices/seen", post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            w.calls.lock().unwrap().push(format!("POST /notices/seen {b}"));
            // Whoever has a second factor proves it; the panel's own key is no proof.
            if *w.acts.computer.lock().unwrap() && !approve::part_open(&w, &h) { return refusal(403, "part"); }
            w.notices.acts.lock().unwrap().retain(|a| !b["acts"].as_array().unwrap().contains(&a["id"]));
            w.notices.notices.lock().unwrap().retain(|n| !b["notices"].as_array().unwrap().contains(&json!({"id": n["id"], "count": n["count"]})));
            Json(json!({"schema": 1, "unseen_acts": w.notices.acts.lock().unwrap().len()})).into_response()
        }))
        .route("/notices/choices", get(|State(w): W, h: HeaderMap| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            let ways = w.notices.ways.lock().unwrap().clone();
            let all: Vec<Value> = REASONS.iter().map(|r| json!({"reason": r.0, "text": {"en": r.2, "pl": r.3}, "way": ways.get(r.0).map_or(r.1, String::as_str), "way_text": {"en": "x", "pl": "x"}, "first": r.1, "at_once": rank(r.1) >= 3})).collect();
            let mail = *w.notices.mail.lock().unwrap();
            Json(json!({"schema": 1, "mail_server": mail.is_some(), "address": mail.flatten(), "choices": all})).into_response()
        }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            w.calls.lock().unwrap().push(format!("POST /notices/choices {b}"));
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            let (reason, way) = (b["reason"].as_str().unwrap(), b["way"].as_str().unwrap());
            let first = REASONS.iter().find(|r| r.0 == reason).unwrap().1;
            let now = w.notices.ways.lock().unwrap().get(reason).cloned().unwrap_or(first.into());
            if rank(first) >= 3 && rank(way) < rank(&now) {
                return (StatusCode::CONFLICT, Json(json!({"schema": 1, "code": "KV-U0004", "reason": "notice_lower", "message": "m", "text": {"en": "e", "pl": "p"},
                    "ask": {"act": "notice.lower", "object": reason, "values": {"way": way}}, "koval": "k"}))).into_response();
            }
            w.notices.ways.lock().unwrap().insert(reason.into(), way.into());
            Json(json!({"schema": 1, "reason": reason, "way": way})).into_response()
        }))
}

fn can(s: &Patch, what: &str) -> bool {
    s["x_can"].as_array().unwrap().iter().any(|c| c == what)
}

impl Rig {
    /// Presses as the page does: with what stands on it.
    async fn seen(&self, session: u64) -> Patch {
        let at = self.now(session)["x_at"].clone();
        self.click(session, "x_seen", json!({"x_at": at})).await
    }
}

#[tokio::test]
async fn only_what_stood_on_the_page_to_its_end_is_put_away() {
    let r = rig(true).await;
    let long = (0..30).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    *r.world.notices.acts.lock().unwrap() = vec![act(3, "plugin.remove", "doctor 0.1.0", false, "short"), act(4, "notice.lower", "notice acts", true, &long)];
    *r.world.notices.notices.lock().unwrap() = vec![notice(8, 5, &["Added", "Removed"])];
    let s = r.login(1, "alice").await;
    assert_eq!(s["att"][0]["id"], "notices");
    assert!(s["att"][0]["cells"][0]["t"].as_str().unwrap().contains("DANGEROUS ACTS were done that you have not looked at (2)"), "{}", s["att"]);
    let s = r.go(1, "att:notices").await;
    look("notices", &s);
    assert_eq!((&s["screen"], &s["x_view"]), (&json!("notices"), &json!("on")));
    says(&s, "x_bad", "Dangerous acts among it: 2");
    says(&s, "x_text", "block or remove a plugin or a publisher: doctor 0.1.0");
    says(&s, "x_text", "Approved by account 7 with: phone code");
    says(&s, "x_note", "1 of 3");
    // A press on a picture of before belongs to nothing.
    r.click(1, "x_seen", json!({"x_at": "0 0"})).await;
    assert!(calls(&r, "seen").is_empty());
    let s = r.seen(1).await;
    assert_eq!(calls(&r, "seen"), [r#"POST /notices/seen {"acts":[3],"notices":[]}"#]);
    says(&s, "x_text", "tell an administrator less, or later: notice acts");
    says(&s, "x_text", "Approved in YOUR name");
    assert!(!can(&s, "seen"), "not to its end");
    // It grows between the look and the press: KOVAL keeps it, by its number.
    while can(&r.now(1), "next") { r.go(1, "x_next").await; }
    look("notices-end", &r.now(1));
    says(&r.now(1), "x_text", "- and 3 more");
    *r.world.notices.notices.lock().unwrap() = vec![notice(8, 6, &["Added", "Removed"])];
    let s = r.seen(1).await;
    assert_eq!(calls(&r, "seen")[1], r#"POST /notices/seen {"acts":[4],"notices":[{"count":5,"id":8}]}"#);
    says(&s, "x_text", "A second factor changed: 6");
    let s = r.seen(1).await;
    says(&s, "x_head", "nothing that you have not looked at");
    look("notices-none", &s);
    assert_eq!(r.go(1, "builds").await["att"], json!([]));
    // Nobody else is told, and nobody asks KOVAL by itself.
    let s = r.login(2, "bob").await;
    assert_eq!(s["att"], json!([]));
    r.go(2, "server").await;
    assert!(!r.now(2)["x_rows"].to_string().contains("\"notices\"") && calls(&r, "GET /notices").len() == 4);
}

/// The trial with a real server: what was done is not called an error because
/// KOVAL takes no more questions in this minute, and what is not known is said.
#[tokio::test]
async fn what_is_put_away_is_said_also_when_kovals_next_answer_is_missing() {
    let r = rig(true).await;
    let long = (0..30).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    *r.world.notices.acts.lock().unwrap() = vec![act(3, "admin.lock", "account 9", false, "text"), act(4, "admin.lock", "account 8", false, &long)];
    r.login(1, "alice").await;
    r.go(1, "notices").await;
    *r.world.fail_change.lock().unwrap() = true;
    let s = r.seen(1).await;
    look("notices-unsure", &s);
    says(&s, "x_bad", "What you had read is put away. KOVAL did NOT answer what else there is; unread dangerous acts: 1.");
    assert!(s["x_head"] == "What you have not looked at" || s["x_head"] == "", "{}", s["x_head"]);
    assert!(can(&s, "refresh") && !can(&s, "seen"));
    *r.world.fail_change.lock().unwrap() = false;
    says(&r.go(1, "x_refresh").await, "x_text", "account 8");
}

#[tokio::test]
async fn hidden_signs_are_said_and_that_one_stays() {
    let r = rig(true).await;
    *r.world.notices.acts.lock().unwrap() = vec![act(3, "admin.lock", "account 9", false, "Remove\u{200b} it."), act(4, "admin.lock", "account 8\u{202e}", false, "Whole.")];
    r.login(1, "alice").await;
    let s = r.go(1, "notices").await;
    says(&s, "x_text", "koval admin notices");
    assert!(!s["x_text"].as_str().unwrap().contains("it.") && !s["x_text"].as_str().unwrap().contains('\u{202e}'));
    r.seen(1).await;
    assert_eq!(calls(&r, "seen"), [r#"POST /notices/seen {"acts":[4],"notices":[]}"#]);
}

/// Whoever has a second factor opens the part here; until then nothing is put
/// away, and the refusal takes nothing from the panel.
#[tokio::test]
async fn with_a_second_factor_the_part_is_opened_on_the_same_screen() {
    let r = super::approve::keyed().await;
    *r.world.acts.computer.lock().unwrap() = true;
    *r.world.notices.acts.lock().unwrap() = vec![act(3, "admin.lock", "account 9", false, "Whole.")];
    r.go(1, "notices").await;
    let s = r.seen(1).await;
    look("notices-part", &s);
    says(&s, "x_note", "NOT put away");
    says(&s, "x_note", "koval unlock, then koval admin notices");
    assert!(can(&s, "open") && can(&s, "f_code") && !can(&s, "seen") && r.world.notices.acts.lock().unwrap().len() == 1);
    let s = r.click(1, "x_open", json!({"x_code": "444444"})).await;
    says(&s, "x_text", "Whole.");
    assert!(can(&s, "seen") && !can(&s, "open"));
    says(&r.seen(1).await, "x_head", "nothing that you have not looked at");
    // The panel still has its place at KOVAL.
    r.go(1, "att:482913").await;
    let s = r.until(1, "the act", |s| s["x_can"].to_string().contains("read")).await;
    assert_eq!(s["x_at"], ACT);
    // Without a key of the panel there is only the other way.
    let r = rig(true).await;
    *r.world.acts.computer.lock().unwrap() = true;
    *r.world.notices.acts.lock().unwrap() = vec![act(3, "admin.lock", "account 9", false, "Whole.")];
    r.login(1, "alice").await;
    r.go(1, "notices").await;
    let s = r.seen(1).await;
    assert!(!can(&s, "open"));
    says(&s, "x_note", "On your computer: koval unlock");
}

#[tokio::test]
async fn more_counts_at_once_and_less_is_only_asked_for() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.go(1, "notices").await;
    let s = r.go(1, "x_ways").await;
    look("notice-ways", &s);
    says(&s, "x_note", "NO MAIL");
    assert_eq!((&s["x_table"], s["x_rows"].as_array().unwrap().len()), (&json!("choices"), 4));
    r.go(1, "x_pick:waiting").await;
    // A row of another reason, and a way that this one does not have.
    r.go(1, "x_set:acts=never").await;
    r.go(1, "x_set:waiting=invited").await;
    r.go(1, "x_set:waiting=panel").await;
    assert!(calls(&r, "POST /notices/choices").is_empty());
    let s = r.go(1, "x_set:waiting=daily").await;
    says(&s, "x_head", "Changed: A plugin waits for consent: daily");
    let s = r.go(1, "x_pick:access").await;
    look("notice-way", &s);
    assert_eq!(s["x_rows"].as_array().unwrap().len(), 5);
    r.go(1, "x_back").await;
    r.go(1, "x_pick:acts").await;
    r.go(1, "x_set:acts=never").await;
    let s = r.now(1);
    assert_eq!(calls(&r, "POST /acts"), [r#"POST /acts {"act":"notice.lower","object":"acts","values":{"way":"never"}}"#]);
    assert_eq!(s["screen"], "acts");
    says(&s, "x_head", "NOTHING HAS HAPPENED YET");
    says(&s, "x_text", "A dangerous act was done: never");
    r.go(1, "notices").await;
    let s = r.go(1, "x_ways").await;
    assert_eq!(s["x_rows"][0]["cells"][0]["t"], "at once");
    // Left before KOVAL said that it takes an act: nothing is asked for, and that is said.
    r.go(1, "x_pick:acts").await;
    *r.world.slow_ms.lock().unwrap() = 400;
    let (s, _) = tokio::join!(r.go(1, "x_set:acts=daily"), async { tokio::time::sleep(Duration::from_millis(100)).await; r.go(1, "builds").await });
    says(&s, "error", "NOT changed");
    assert_eq!(calls(&r, "POST /acts").len(), 1);
    *r.world.slow_ms.lock().unwrap() = 0;
    for (mail, words) in [(Some(None), "NO ADDRESS"), (Some(Some("ada@example.org")), "ada@example.org")] {
        *r.world.notices.mail.lock().unwrap() = mail;
        r.go(1, "notices").await;
        says(&r.go(1, "x_ways").await, "x_note", words);
    }
}

#[tokio::test]
async fn trouble_and_the_other_language() {
    let r = rig(true).await;
    *r.world.notices.acts.lock().unwrap() = vec![act(3, "admin.lock", "account 9", true, "text")];
    *r.world.notices.notices.lock().unwrap() = vec![notice(8, 1, &["Added"])];
    r.login(1, "alice").await;
    *r.world.fail_change.lock().unwrap() = true;
    let s = r.go(1, "notices").await;
    says(&s, "x_bad", "KOVAL says");
    *r.world.fail_change.lock().unwrap() = false;
    r.go(1, "x_refresh").await;
    let s = r.go(1, "lang").await;
    look("pl-notices", &s);
    says(&s, "x_text", "PL text");
    says(&s, "x_text", "- PL Added");
    says(&s, "x_text", "zablokować administratora");
    let s = r.go(1, "x_ways").await;
    look("pl-notice-ways", &s);
    says(&r.now(1), "x_note", "NIE WYSYŁA POCZTY");
    look("pl-notice-way", &r.go(1, "x_pick:acts").await);
    let s = r.go(1, "builds").await;
    for row in s["att_s"].as_array().unwrap() {
        assert!(row["cells"][0]["t"].as_str().unwrap().chars().count() <= 36, "{row}");
    }
}

/// What the trial with a real server showed: right after its start KOVAL takes
/// no signed request, and says for how long.
#[tokio::test]
async fn a_server_that_has_just_started_is_not_called_too_many_requests() {
    let r = super::approve::keyed().await;
    let wait = || (429, json!({"schema": 1, "code": "KV-R0001", "reason": "wait", "wait": 7, "message": "Not now; send a new proof after so many seconds."}));
    *r.world.acts.refuse.lock().unwrap() = Some(wait());
    says(&r.asks(1).await, "error", "takes this in 7 seconds");
    r.go(1, "att:482913").await;
    r.until(1, "the act", |s| s["x_can"].to_string().contains("read")).await;
    let s = r.click(1, "x_read", json!({"x_at": ACT, "x_code": "111111"})).await;
    r.world.keyed.refuse_next(wait());
    says(&r.click(1, "x_refuse", json!({"x_at": s["x_at"], "x_code": "222222"})).await, "error", "no code was used");
}

/// The same trial: with a phone code, and no computer, one can approve here.
#[tokio::test]
async fn a_phone_alone_is_no_empty_hand() {
    let r = super::approve::keyed().await;
    r.asks(1).await;
    let s = r.until(1, "that there is nothing", |s| s["x_bad"].as_str().unwrap().contains("no computer")).await;
    says(&s, "x_bad", "no phone");
    *r.world.acts.phone.lock().unwrap() = true;
    r.go(1, "acts").await;
    r.go(1, "att:482913").await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(r.now(1)["x_bad"], "");
}

/// And: root's acts are put away with a part that a phone code opened.
#[tokio::test]
async fn roots_acts_are_put_away_with_a_phone_code_too() {
    let r = super::approve::keyed().await;
    *r.world.acts.phone.lock().unwrap() = true;
    *r.world.acts.root.lock().unwrap() = vec![super::acts::root_act(3, "admin.lock", "account 9", None, "text")];
    let s = r.go(1, "root").await;
    let s = r.click(1, "x_seen", json!({"x_at": s["x_at"]})).await;
    look("root-part", &s);
    assert!(can(&s, "open"), "{}", s["x_note"]);
    let s = r.click(1, "x_open", json!({"x_code": "444444"})).await;
    let s = r.click(1, "x_seen", json!({"x_at": s["x_at"]})).await;
    says(&s, "x_head", "nothing here that you have not seen");
    // KOVAL has closed the part a moment ago: that is seen, and it can be opened again.
    *r.world.acts.root.lock().unwrap() = vec![super::acts::root_act(4, "admin.lock", "account 9", None, "text")];
    let s = r.go(1, "root").await;
    r.world.keyed.parts_end();
    let s = r.click(1, "x_seen", json!({"x_at": s["x_at"]})).await;
    says(&s, "x_note", "NOT put away");
    assert!(can(&s, "open"));
}
