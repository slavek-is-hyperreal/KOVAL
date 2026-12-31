//! Dangerous acts, links and root's acts in the panel, against the fake KOVAL.

use super::*;
use axum::response::Response;

pub(super) const ACT: &str = "482913";

#[derive(Default)]
pub(super) struct Acts {
    /// Number, program, person, how it stands.
    pub wishes: Mutex<Vec<(String, String, String, String)>>,
    /// The next answer to `POST /acts`, when not the usual.
    pub refuse: Mutex<Option<(u16, Value)>>,
    /// What root did and alice has not seen.
    pub root: Mutex<Vec<Value>>,
    /// Alice has added a computer that works.
    pub computer: Mutex<bool>,
    /// Alice has a phone code that works.
    pub phone: Mutex<bool>,
    pub slow_status_ms: Mutex<u64>,
}

pub(super) fn told_of_root(w: &World, who: &str) -> [(&'static str, String); 1] {
    let n = w.acts.root.lock().unwrap().len();
    [if who == "alice" && n > 0 { ("koval-root-acts", n.to_string()) } else { ("koval-nothing", String::new()) }]
}

pub(super) fn root_act(id: i64, act: &str, name: &str, release: Option<&str>, text: &str) -> Value {
    json!({"id": id, "at": "2026-12-31T10:07:30+00:00", "act": act, "name": name, "by": if release.is_some() { "release list" } else { "root" }, "release": release,
        "sudo_claims": if release.is_some() { None } else { Some("slawek") }, "text": {"en": text, "pl": format!("PL {text}")}})
}

pub(super) fn refusal(status: u16, reason: &str) -> Response {
    (StatusCode::from_u16(status).unwrap(), Json(json!({"schema": 1, "code": "KV-A0003", "reason": reason, "message": reason}))).into_response()
}

pub(super) fn routes() -> Router<Arc<World>> {
    Router::new()
        .route("/acts", post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            let who = match user(&h) { Ok(u) => u, Err(e) => return e };
            w.calls.lock().unwrap().push(format!("POST /acts {b}"));
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if let Some((status, v)) = w.acts.refuse.lock().unwrap().take() {
                return (StatusCode::from_u16(status).unwrap(), Json(v)).into_response();
            }
            if who == "bob" { return refuse(403, "KV-A0003", "no"); }
            let number = format!("{}", 482_913 + w.acts.wishes.lock().unwrap().len());
            w.acts.wishes.lock().unwrap().push((number.clone(), "koval-panel".into(), who.into(), "waiting".into()));
            (StatusCode::ACCEPTED, Json(json!({"schema": 1, "act": b["act"], "number": number, "status": "waiting", "message": "m", "text": {"en": "e", "pl": "p"},
                "link": null, "koval": format!("koval approve {number}"), "until": "2026-12-31T10:17:30+00:00", "interval": 2}))).into_response()
        }).get(approve::list))
        .route("/acts/:number", get(|State(w): W, Path(n): Path<String>, h: HeaderMap| async move {
            let who = match user(&h) { Ok(u) => u, Err(e) => return e };
            w.calls.lock().unwrap().push(format!("GET /acts/{n}"));
            let slow = *w.acts.slow_status_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(slow)).await;
            let all = w.acts.wishes.lock().unwrap();
            match all.iter().find(|x| x.0 == n && x.1 == "koval-panel" && x.2 == who) {
                Some(x) if x.3 == "fast" => refusal(429, "too_fast"),
                Some(x) if x.3 == "silent" => refuse(500, "KV-I0001", "no"),
                Some(x) => Json(json!({"schema": 1, "act": "admin.lock", "number": n, "status": x.3, "message": "m"})).into_response(),
                None => refusal(404, "not_found"),
            }
        }))
        .merge(approve::routes())
        .route("/factors", get(|State(w): W, h: HeaderMap| async move {
            user(&h).map(|u| {
                let one = json!({"id": 3, "kind": "computer", "name": "laptop", "key": "ab12cd34", "made_at": "2026-12-20T10:00:00+00:00", "used_at": "2026-12-31T09:00:00+00:00", "works": true});
                let all = [(*w.acts.computer.lock().unwrap(), one), (*w.acts.phone.lock().unwrap(), json!({"id": 4, "kind": "phone", "name": "phone", "key": null, "made_at": "2026-12-20T10:00:00+00:00", "used_at": null, "works": true}))].into_iter().filter(|f| f.0).map(|f| f.1).collect::<Vec<_>>();
                Json(json!({"schema": 1, "address": "https://koval.example", "identity": "K7QM-2XRP-9ABT-WX4D", "phone_codes": true, "person": {"issuer": "https://id.example", "subject": format!("{u}-7")},
                    "factors": all}))
            })
        }))
        .route("/admin/root-acts", get(|State(w): W, h: HeaderMap, uri: axum::http::Uri| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            w.calls.lock().unwrap().push(format!("GET {uri}"));
            let (ms, fail) = (*w.slow_ms.lock().unwrap(), *w.fail_change.lock().unwrap());
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if fail { return refuse(500, "KV-I0001", "broken"); }
            let all = w.acts.root.lock().unwrap().clone();
            Json(json!({"schema": 1, "unseen": all.len(), "acts": all})).into_response()
        }))
        .route("/admin/root-acts/seen", post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            w.calls.lock().unwrap().push(format!("POST /admin/root-acts/seen {b}"));
            if (*w.acts.computer.lock().unwrap() || *w.acts.phone.lock().unwrap()) && !approve::part_open(&w, &h) { return refusal(403, "part"); }
            let mut all = w.acts.root.lock().unwrap();
            all.retain(|a| !b["ids"].as_array().unwrap().contains(&a["id"]));
            Json(json!({"schema": 1, "unseen": all.len()})).into_response()
        }))
}

pub(super) fn calls(r: &Rig, of: &str) -> Vec<String> {
    r.world.calls.lock().unwrap().iter().filter(|c| c.contains(of)).cloned().collect()
}

pub(super) fn says(s: &Patch, key: &str, words: &str) {
    let said = s[key].as_str().unwrap_or_else(|| panic!("{key}: {:?}", s[key]));
    // Lines are broken where the page ends.
    assert!(said.replace("\n", "").contains(words), "{key}: {said}");
}

impl Rig {
    /// Blocks an administrator through the account list, which needs an act.
    pub(super) async fn asks(&self, session: u64) -> Patch {
        *self.world.needs_act.lock().unwrap() = true;
        for a in ["tokens", "tk_pick:2", "tk_revoke", "tk_revoke_yes"] {
            self.go(session, a).await;
        }
        self.go(session, "tk_ask").await
    }

    fn set(&self, stands: &str) {
        self.world.acts.wishes.lock().unwrap().iter_mut().for_each(|w| w.3 = stands.into());
    }

    pub(super) fn now(&self, session: u64) -> Patch {
        self.world.screens.lock().unwrap()[&session].clone()
    }
}

#[tokio::test]
async fn an_act_is_asked_for_and_its_end_is_seen() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.asks(1).await;
    let s = r.until(1, "the act", |s| s.get("x_bad").is_some_and(|b| b.as_str().unwrap().contains("no computer"))).await;
    assert_eq!((&s["screen"], &s["x_at"], &s["x_big"]), (&json!("acts"), &json!(ACT), &json!("koval approve 482913")));
    says(&s, "x_head", "NOTHING HAS HAPPENED YET");
    says(&s, "x_text", "block an administrator (admin.lock)");
    says(&s, "x_text", "oidc:ci-server");
    assert_eq!(s["x_can"], json!(["acts", "computers_here"]));
    assert_eq!(calls(&r, "POST /acts"), [r#"POST /acts {"act":"admin.lock","object":"2","values":{}}"#]);
    // It waits at the top of the first screen, and both are there to see how it ends.
    let s = r.go(1, "builds").await;
    assert_eq!(s["att"][0]["id"], ACT);
    assert!(s["att"][0]["cells"][0]["t"].as_str().unwrap().contains("WAITS for your approval"));
    r.go(1, "att:482913").await;
    r.set("fast");
    tokio::time::sleep(Duration::from_millis(700)).await;
    says(&r.now(1), "x_head", "NOTHING HAS HAPPENED YET");
    r.set("silent");
    r.until(1, "the silence", |s| s["x_bad"].as_str().unwrap().contains("is not known")).await;
    r.set("approved");
    let s = r.until(1, "the end", |s| s["x_head"].as_str().unwrap().contains("it is done")).await;
    assert_eq!((&s["x_big"], &s["x_bad"]), (&json!(""), &json!("")));
    // The panel asked for nothing that only a program with a key may know.
    assert!(calls(&r, "GET /acts").iter().all(|c| c != "GET /acts"));
}

#[tokio::test]
async fn every_end_has_its_words_in_both_languages() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    for (n, (stands, en, pl)) in [("refused", "refused", "odmowa"), ("expired", "too late", "za późno"), ("failed", "FAILED", "NIE UDAŁO SIĘ"), ("approved", "it is done", "zrobiona")].into_iter().enumerate() {
        r.set("refused");
        r.asks(1).await;
        r.world.acts.wishes.lock().unwrap()[n].3 = stands.into();
        let s = r.until(1, stands, |s| s["x_head"].as_str().unwrap().contains(en)).await;
        assert_eq!(s["x_big"], "");
        let s = r.go(1, "lang").await;
        assert_eq!(s["pl"], true);
        says(&s, "x_head", pl);
        assert_eq!(r.go(1, "lang").await["pl"], false);
    }
}

#[tokio::test]
async fn why_nothing_was_asked_for_is_said() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    for (status, reason, words) in [(403, "stopped", "cannot ask you for a day"), (429, "too_many_waiting", "Three acts"), (429, "too_many_today", "twenty acts"), (403, "", "Your roles"), (500, "", "KOVAL says")] {
        *r.world.acts.refuse.lock().unwrap() = Some((status, json!({"code": "KV-I0001", "reason": reason, "message": "m"})));
        let s = r.asks(1).await;
        says(&s, "error", "Nothing was asked for");
        says(&s, "error", words);
        assert_ne!(s["screen"], "acts");
    }
    // Left meanwhile: the answer does not move the screen, and what was refused is still said.
    *r.world.acts.refuse.lock().unwrap() = Some((403, json!({"reason": "stopped"})));
    for a in ["tokens", "tk_pick:2", "tk_revoke", "tk_revoke_yes"] { r.go(1, a).await; }
    *r.world.slow_ms.lock().unwrap() = 400;
    let (s, _) = tokio::join!(r.go(1, "tk_ask"), async { tokio::time::sleep(Duration::from_millis(100)).await; r.go(1, "builds").await });
    says(&s, "error", "block an administrator: Nothing was asked for");
    assert_eq!(r.now(1)["screen"], "builds");
}

#[tokio::test]
async fn a_link_starts_nothing_and_says_what_it_can() {
    let r = rig(true).await;
    // Before the sign-in: kept, and nothing is asked.
    for (session, n) in [(1, "482913"), (2, "4829131"), (3, "48291a"), (4, "../../")] {
        r.click(session, "opened", json!({"act": n})).await;
    }
    assert!(calls(&r, "acts").is_empty());
    let s = r.login(1, "alice").await;
    assert_eq!((&s["screen"], &s["x_at"]), (&json!("acts"), &json!(ACT)));
    says(&s, "x_head", "cannot show it");
    says(&s, "x_text", "signed in as alice");
    says(&s, "x_note", "do nothing");
    assert_eq!(calls(&r, "acts"), ["GET /acts/482913"], "one look and nothing else");
    // It is no wish of this person, so it does not stand on the first screen, and a second sign-in does not bring it back.
    assert_eq!(r.go(1, "builds").await["att"], json!([]));
    r.go(1, "logout").await;
    assert_eq!(r.login(1, "alice").await["screen"], "builds");
    for session in [2, 3, 4] {
        assert_eq!(r.login(session, "alice").await["screen"], "builds");
    }
    // One of this panel, asked for in another tab.
    r.world.acts.wishes.lock().unwrap().push(("111222".into(), "koval-panel".into(), "alice".into(), "waiting".into()));
    r.click(5, "opened", json!({"act": "111222"})).await;
    let s = r.login(5, "alice").await;
    says(&s, "x_head", "NOTHING HAS HAPPENED YET");
    // Of alice, opened by bob: the same words as for a number that never was.
    r.click(6, "opened", json!({"act": "111222"})).await;
    let s = r.login(6, "bob").await;
    says(&s, "x_head", "cannot show it");
    says(&s, "x_text", "signed in as bob");
}

#[tokio::test]
async fn two_tabs_with_two_acts_do_not_mix() {
    let r = rig(true).await;
    for (session, n) in [(1, "111111"), (2, "222222")] {
        r.world.acts.wishes.lock().unwrap().push((n.into(), "koval-panel".into(), "alice".into(), "waiting".into()));
        r.click(session, "opened", json!({"act": n})).await;
        r.login(session, "alice").await;
    }
    r.world.acts.wishes.lock().unwrap()[0].3 = "approved".into();
    let s = r.until(1, "the end of the first", |s| s["x_head"].as_str().unwrap().contains("it is done")).await;
    assert_eq!(s["x_at"], "111111");
    tokio::time::sleep(Duration::from_millis(700)).await;
    says(&r.now(2), "x_head", "222222: NOTHING HAS HAPPENED YET");
    // The number of the other tab is no row of this one.
    let s = r.go(2, "att:111111").await;
    assert_eq!(s["x_at"], "222222");
}

#[tokio::test]
async fn what_root_did_is_told_until_it_is_read() {
    let r = rig(true).await;
    let long = (0..40).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    *r.world.acts.root.lock().unwrap() = vec![
        root_act(1, "plugin.authorize", "c 0.1.0", Some("0.1.0"), "t"),
        root_act(2, "plugin.authorize", "rust 0.1.0", Some("0.1.0"), "t"),
        root_act(3, "admin.lock", "account 9\u{202e}\u{1b}[2J", None, &long),
    ];
    let s = r.login(1, "alice").await;
    assert_eq!(s["att"][0]["id"], "root");
    assert!(s["att"][0]["cells"][0]["t"].as_str().unwrap().contains("(3)"), "{}", s["att"]);
    // Nobody else is told, and has the screen.
    assert_eq!(r.login(2, "bob").await["att"], json!([]));

    let s = r.go(1, "att:root").await;
    // One release is one entry.
    says(&s, "x_text", "c 0.1.0, rust 0.1.0");
    says(&s, "x_note", "1 of 2");
    // A press on an older picture does nothing.
    r.click(1, "x_seen", json!({"x_at": "3"})).await;
    assert!(calls(&r, "seen").is_empty());
    let s = r.click(1, "x_seen", json!({"x_at": "1"})).await;
    assert_eq!(calls(&r, "seen"), [r#"POST /admin/root-acts/seen {"ids":[1,2]}"#]);
    says(&s, "x_bad", "ROOT ON THE SERVER: admin.lock");
    assert!(!s["x_bad"].as_str().unwrap().contains(['\u{202e}', '\u{1b}']));
    says(&s, "x_text", "a claim");
    // Not to its end: not to be put away.
    assert!(!s["x_can"].to_string().contains("seen"));
    r.click(1, "x_seen", json!({"x_at": "3"})).await;
    assert_eq!(calls(&r, "seen").len(), 1);
    let mut s = s;
    while s["x_can"].to_string().contains("next") {
        s = r.go(1, "x_next").await;
    }
    says(&s, "x_text", "line 39");
    // With a computer only that puts it away, and the panel says so.
    *r.world.acts.computer.lock().unwrap() = true;
    let s = r.click(1, "x_seen", json!({"x_at": "3"})).await;
    says(&s, "x_note", "koval unlock, then koval admin root");
    assert!(!s["x_can"].to_string().contains("seen"));
    assert_eq!(r.go(1, "builds").await["att"][0]["id"], "root", "it is told again");
    *r.world.acts.computer.lock().unwrap() = false;
    let mut s = r.go(1, "root").await;
    while s["x_can"].to_string().contains("next") {
        s = r.go(1, "x_next").await;
    }
    let s = r.click(1, "x_seen", json!({"x_at": "3"})).await;
    says(&s, "x_head", "nothing here that you have not seen");
    assert_eq!(r.go(1, "builds").await["att"], json!([]));
}

#[tokio::test]
async fn late_and_broken_answers_about_root_stay_where_they_belong() {
    let r = rig(true).await;
    *r.world.acts.root.lock().unwrap() = vec![root_act(3, "admin.lock", "account 9", None, "text")];
    r.login(1, "alice").await;
    *r.world.fail_change.lock().unwrap() = true;
    let s = r.go(1, "root").await;
    says(&s, "x_bad", "KOVAL says");
    assert!(s["x_can"].to_string().contains("refresh"));
    *r.world.fail_change.lock().unwrap() = false;
    *r.world.slow_ms.lock().unwrap() = 400;
    tokio::join!(r.go(1, "root"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        r.go(1, "webhooks").await
    });
    let s = r.now(1);
    assert_eq!((&s["screen"], &s["x_view"], &s["x_text"]), (&json!("webhooks"), &json!(""), &json!("")));
    // Another language while it loads: the answer still finds its screen.
    tokio::join!(r.go(1, "root"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        r.go(1, "lang").await
    });
    let s = r.now(1);
    assert_eq!((&s["screen"], &s["pl"]), (&json!("root"), &json!(true)));
    says(&s, "x_text", "PL text");
    let s = r.go(1, "logout").await;
    for key in ["x_text", "x_bad", "x_head", "x_at", "x_view"] {
        assert_eq!(s[key], "", "{key}");
    }
}

/// The lines above the builds are one row each, in both languages.
#[tokio::test]
async fn every_row_of_buttons_fits() {
    let row = buttons_of(&crate::pages::panel(), "x_view");
    for can in [vec!["server", "prev", "next", "before", "after"], vec!["server", "prev", "before", "after", "seen"], vec!["server", "history"], vec!["server", "next", "seen", "ways"], vec!["server", "prev", "next", "seen"], vec!["server", "refresh", "open"], vec!["notices", "refresh"], vec!["acts", "computers_here"], vec!["server", "phone", "lock"], vec!["computers", "confirm"], vec!["computers", "remove"], vec!["home"], vec!["server", "prev", "next", "publishers", "policy"], vec!["server", "publishers", "policy", "import"], vec!["plugins", "prev", "next", "do"], vec!["publishers", "prev", "next", "revoke"], vec!["plugins", "every", "ask"], vec!["plugins", "import_yes"], vec!["do", "yes"], vec!["back"], vec!["acts", "prev", "refuse", "not_mine", "approve"], vec!["acts", "next", "refuse", "not_mine"], vec!["acts", "read"], vec!["server", "open"]] {
        let shown: Vec<String> = can.iter().map(|c| format!("x_can={c}")).collect();
        let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
        for polish in [false, true] {
            let w = width(&row, &shown, polish);
            assert!((6..=80).contains(&w), "{can:?} {polish}: {w}");
        }
    }
}

/// KOVAL tells the end of an act for an hour. After that nobody here may say
/// that nothing has happened: it may have been approved.
#[tokio::test]
async fn an_end_that_is_not_told_any_more_is_not_called_too_late() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.asks(1).await;
    r.world.acts.wishes.lock().unwrap().clear();
    let s = r.until(1, "that it is gone", |s| s["x_head"].as_str().unwrap().contains("not known here")).await;
    says(&s, "x_text", "It may have been approved AND DONE");
    assert!(!s["x_text"].as_str().unwrap().contains("Nothing has happened"));
}

#[tokio::test]
async fn a_link_without_an_answer_is_not_called_foreign() {
    let r = rig(true).await;
    r.world.acts.wishes.lock().unwrap().push((ACT.into(), "koval-panel".into(), "alice".into(), "silent".into()));
    r.click(1, "opened", json!({"act": ACT})).await;
    let s = r.login(1, "alice").await;
    says(&s, "x_bad", "does not answer now");
    assert_eq!(s["x_text"], "");
    r.set("waiting");
    r.until(1, "the act", |s| s["x_head"].as_str().unwrap().contains("NOTHING HAS HAPPENED YET")).await;
}

/// What waits stands above what has ended, and what has ended goes when it was looked at.
#[tokio::test]
async fn an_older_waiting_act_is_not_hidden_by_ended_ones() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    for _ in 0..4 {
        r.asks(1).await;
        r.go(1, "tokens").await;
    }
    for n in 1..4 {
        r.world.acts.wishes.lock().unwrap()[n].3 = "refused".into();
    }
    let ids = |s: &Patch| s["att"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    r.go(1, "acts").await;
    r.until(1, "the ends", |s| s["x_rows"].to_string().matches("refused").count() == 3).await;
    let s = r.go(1, "builds").await;
    assert_eq!(ids(&s), ["482913", "482916", "482915", "acts"]);
    r.go(1, "att:482916").await;
    assert_eq!(ids(&r.go(1, "builds").await), ["482913", "482915", "482914"]);
}

/// A look at an act that arrives after the person has left draws nothing there.
#[tokio::test]
async fn a_late_look_does_not_lie_down_on_another_screen() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.asks(1).await;
    *r.world.acts.slow_status_ms.lock().unwrap() = 500;
    tokio::time::sleep(Duration::from_millis(400)).await;
    r.set("approved");
    let from = r.world.sent.lock().unwrap().len();
    r.go(1, "webhooks").await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let s = r.now(1);
    assert_eq!((&s["screen"], &s["x_view"]), (&json!("webhooks"), &json!("")));
    assert!(!r.world.sent.lock().unwrap()[from..].contains("\"x_view\":\"on\""));
}

/// Every look of these screens fits 80 x 24, in both languages. The sheet has 19
/// rows; a head, a warning, a table and a note take their own.
#[tokio::test]
async fn every_look_fits_the_screen() {
    fn rows(s: &Patch) -> usize {
        let of = |k: &str| s.get(k).and_then(|v| v.as_str()).filter(|t| !t.is_empty()).map(|t| crate::panel::page::fold(t, 76).len());
        let table = match s["x_table"].as_str() {
            Some("menu" | "ways") => 2 + s["x_rows"].as_array().unwrap().len(),
            Some("") | None => 0,
            Some("choices") => 13,
            Some(_) => 10,
        };
        let one = |k| of(k).unwrap_or(0);
        let apart = |k| of(k).map_or(0, |n| n + 1);
        one("x_head") + one("x_bad") + one("error") + table + apart("x_text") + apart("x_big") + apart("x_note")
    }
    let r = rig(true).await;
    let long = (0..40).map(|n| format!("Line {n} of what root was shown, with a digest: sha384:{}", "0123456789abcdef".repeat(6))).collect::<Vec<_>>().join("\n");
    *r.world.acts.root.lock().unwrap() = vec![root_act(1, "plugin.authorize", "c 0.1.0", Some("0.1.0"), "t"), root_act(2, "plugin.authorize", "rust 0.1.0", Some("0.1.0"), "t"), root_act(3, "admin.lock", "account 9 \"oidc:carol\"", None, &long)];
    r.click(1, "opened", json!({"act": "111222"})).await;
    let mut looks: Vec<(String, Patch)> = Vec::new();
    looks.push(("card-foreign".into(), r.login(1, "alice").await));
    r.asks(1).await;
    looks.push(("card-waits".into(), r.until(1, "the act", |s| s["x_bad"].as_str().unwrap().contains("no computer") || s["x_bad"].as_str().unwrap().contains("żadnego dodanego")).await));
    looks.push(("builds-attention".into(), r.go(1, "builds").await));
    r.go(1, "server").await;
    looks.push(("menu".into(), r.now(1)));
    r.go(1, "acts").await;
    looks.push(("acts".into(), r.now(1)));
    looks.push(("root-release".into(), r.go(1, "root").await));
    looks.push(("root-text".into(), r.go(1, "x_after").await));
    looks.push(("root-text-2".into(), r.go(1, "x_next").await));
    // Everything that an administrator has not looked at.
    *r.world.notices.acts.lock().unwrap() = vec![super::notices::act(1, "plugin.authorize", "c 0.1.0", false, &long), super::notices::act(2, "notice.lower", "notice acts", true, "text")];
    looks.push(("fit-notices".into(), r.go(1, "notices").await));
    looks.push(("fit-notices-2".into(), r.go(1, "x_next").await));
    looks.push(("fit-notice-ways".into(), r.go(1, "x_ways").await));
    looks.push(("fit-notice-way".into(), r.go(1, "x_pick:access").await));
    r.world.acts.root.lock().unwrap().clear();
    looks.push(("root-nothing".into(), r.go(1, "root").await));
    *r.world.fail_change.lock().unwrap() = true;
    looks.push(("root-error".into(), r.go(1, "root").await));
    *r.world.fail_change.lock().unwrap() = false;
    // The same in Polish.
    r.go(1, "lang").await;
    *r.world.acts.root.lock().unwrap() = vec![root_act(1, "plugin.authorize", "c 0.1.0", Some("0.1.0"), "t"), root_act(3, "admin.lock", "konto 9 \"oidc:carol\"", None, &long)];
    looks.push(("pl-root-release".into(), r.go(1, "root").await));
    looks.push(("pl-root-text".into(), r.go(1, "x_after").await));
    looks.push(("pl-fit-notices".into(), r.go(1, "notices").await));
    looks.push(("pl-fit-notice-ways".into(), r.go(1, "x_ways").await));
    looks.push(("pl-fit-notice-way".into(), r.go(1, "x_pick:access").await));
    looks.push(("pl-builds-attention".into(), r.go(1, "builds").await));
    r.go(1, "server").await;
    looks.push(("pl-menu".into(), r.now(1)));
    r.go(1, "acts").await;
    looks.push(("pl-acts".into(), r.now(1)));
    r.go(1, "att:482913").await;
    looks.push(("pl-card-waits".into(), r.until(1, "the act", |s| s["x_bad"].as_str().unwrap().contains("no computer") || s["x_bad"].as_str().unwrap().contains("żadnego dodanego")).await));
    r.go(1, "att:111222").await;
    looks.push(("pl-card-foreign".into(), r.now(1)));
    r.world.acts.wishes.lock().unwrap().clear();
    r.go(1, "att:482913").await;
    looks.push(("pl-card-gone".into(), r.until(1, "the end", |s| s["x_head"].as_str().unwrap().contains("nieznany")).await));
    for (name, s) in &looks {
        for row in s["att_s"].as_array().unwrap() {
            let words = row["cells"][0]["t"].as_str().unwrap();
            assert!(words.chars().count() <= 36, "{name}: cut on a phone: {words}");
        }
        look(name, s);
        // Its second column is 60 wide, and a cell is cut without a sign.
        if s["x_table"] == "ways" || s["x_table"] == "choices" {
            for row in s["x_rows"].as_array().unwrap() {
                let words = row["cells"][1]["t"].as_str().or(row["cells"][1].as_str()).unwrap();
                assert!(words.chars().count() <= 60, "{name}: cut: {words}");
            }
        }
        if s["screen"] != "builds" {
            assert!(rows(s) <= 19, "{name}: {} rows", rows(s));
        }
    }
}
