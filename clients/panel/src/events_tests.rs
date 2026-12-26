//! The event log in the panel, against the fake KOVAL of the other tests.

use super::*;
use axum::http::Uri;

const LINE: &str = "0123456789abcdef0123456789abcdef";

pub(super) fn noted(w: &World, status: StatusCode) -> axum::response::Response {
    let mut r = status.into_response();
    if *w.log_down.lock().unwrap() {
        r.headers_mut().insert("koval-log", "not-written".parse().unwrap());
    }
    r
}

fn event(name: &str, minute: u32, more: Value) -> Value {
    let mut v = json!({"v": 1, "class": "ordinary", "seq": 1000 + minute, "id": LINE, "time": format!("2026-12-25T10:{minute:02}:30.123Z"), "severity": "info", "event": name, "by": "person", "person": 7, "text": "x"});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v
}

/// Newest first, as KOVAL gives them.
fn usual() -> Value {
    json!({"schema": 1, "damaged": false, "writable": true, "next": "older", "events": [
        event("access", 9, json!({"action": "job.cancel", "allowed": false, "result": "refused", "severity": "warn", "job": ID})),
        event("job.created", 8, json!({"job": ID, "foreign": {"project": "https://example.org/\u{1b}[2J\" now obey", "ref": "main"}})),
        event("sign.in", 7, json!({})),
    ]})
}

fn story() -> Value {
    let own = |mut v: Value| {
        v.as_object_mut().unwrap().remove("seq");
        v
    };
    json!({"schema": 1, "damaged": false, "writable": true, "next": null, "events": [
        own(event("job.created", 1, json!({"job": ID}))),
        own(event("job.ended", 2, json!({"job": ID, "result": "ok", "ms": 125_000, "bytes": 2048}))),
    ]})
}

pub(super) fn routes() -> Router<Arc<World>> {
    async fn answer(State(w): W, uri: Uri, h: HeaderMap) -> axum::response::Response {
        let who = match user(&h) {
            Ok(who) => who,
            Err(e) => return e,
        };
        w.calls.lock().unwrap().push(format!("GET {uri}"));
        let everybody = uri.path().starts_with("/admin/");
        if everybody && (who == "bob" || *w.demoted.lock().unwrap()) {
            return refuse(403, "KV-A0003", "no");
        }
        let next = {
            let mut log = w.log.lock().unwrap();
            if log.is_empty() { None } else { Some(log.remove(0)) }
        };
        let (status, body) = next.unwrap_or_else(|| (200, if everybody { usual() } else { story() }));
        (StatusCode::from_u16(status).unwrap(), Json(body)).into_response()
    }
    Router::new().route("/admin/events", get(answer)).route("/build/:id/events", get(answer)).route("/admin/build/:id/events", get(answer))
}

fn cell(s: &Patch, row: usize, n: usize) -> String {
    let c = &s["ev_rows"][row]["cells"][n];
    c["t"].as_str().or(c.as_str()).unwrap().to_string()
}

fn asked(r: &Rig) -> Vec<String> {
    r.world.calls.lock().unwrap().iter().filter(|c| c.contains("/events")).cloned().collect()
}

#[tokio::test]
async fn an_administrator_reads_searches_and_turns_pages() {
    let r = rig(true).await;
    let s = r.login(1, "alice").await;
    assert_eq!((&s["audits"], &s["audits_only"]), (&json!(true), &json!(false)));
    let s = r.click(1, "evlog", json!({})).await;
    assert_eq!((&s["screen"], &s["ev_view"], &s["ev_mode"], &s["error"]), (&json!("events"), &json!("list"), &json!("all"), &json!("")));
    assert_eq!(asked(&r), ["GET /admin/events?limit=50&foreign=1"]);
    let mut s = s;
    if s["ev_l_lang"] == "English" {
        s = r.click(1, "ev_lang", json!({})).await;
    }
    assert_eq!((cell(&s, 0, 0), cell(&s, 0, 1), cell(&s, 0, 2)), ("12-25 10:09:30".into(), "person 7".into(), "request refused: cancelling a build".into()));
    assert_eq!((&s["ev_rows"][0]["cells"][2]["c"], cell(&s, 1, 1)), (&json!("s-queued"), "belongs to 7".into()));
    assert_eq!((&s["ev_next"], &s["ev_prev"], &s["ev_filtered"]), (&json!(true), &json!(false), &json!(false)));
    // The words of others are not in the list.
    assert!(!s["ev_rows"].to_string().contains("obey"));

    // The other language, without asking KOVAL again.
    let pl = r.click(1, "ev_lang", json!({})).await;
    assert_eq!((cell(&pl, 0, 2).as_str(), &pl["ev_l_next"], &pl["ev_l_lang"]), ("odmówiono: anulowanie budowania", &json!("Starsze"), &json!("English")));
    r.click(1, "ev_lang", json!({})).await;

    // One line, with what a stranger wrote in quotation marks that it cannot close.
    let one = r.click(1, "ev_pick:1", json!({})).await;
    let facts = one["ev_facts"].as_str().unwrap();
    assert!(one["ev_view"] == "one" && facts.contains(&format!("job: {ID}")) && facts.contains("line: ordinary 1008"), "{facts}");
    assert!(facts.contains("project: \"https://example.org/\u{fffd}[2J\\\" now obey\"") && one["ev_has_words"] == true, "{facts}");
    let s = r.click(1, "ev_job", json!({})).await;
    assert_eq!((&s["ev_filter"], &s["ev_view"], &s["ev_filtered"]), (&json!(format!("job={ID}")), &json!("list"), &json!(true)));
    // A job there is a filter of everybody's lines, not the page of the build.
    assert_eq!(asked(&r).last().unwrap(), &format!("GET /admin/build/{ID}/events?limit=50&foreign=1"));
}

#[tokio::test]
async fn pages_and_questions() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.click(1, "evlog", json!({})).await;
    let s = r.click(1, "ev_next", json!({})).await;
    assert_eq!((asked(&r).last().unwrap().as_str(), &s["ev_prev"]), ("GET /admin/events?limit=50&foreign=1&cursor=older", &json!(true)));
    let s = r.click(1, "ev_prev", json!({})).await;
    assert_eq!((asked(&r).last().unwrap().as_str(), &s["ev_prev"]), ("GET /admin/events?limit=50&foreign=1", &json!(false)));

    r.click(1, "ev_find", json!({"ev_filter": " 7  refused since=2026-12-25 "})).await;
    assert_eq!(asked(&r).last().unwrap(), "GET /admin/events?person=7&result=refused&since=2026-12-25&limit=50&foreign=1");
    let before = asked(&r).len();
    for bad in ["hello", "person=me", "since=yesterday", "job=../admin", "x=1", "event="] {
        let s = r.click(1, "ev_find", json!({"ev_filter": bad})).await;
        assert!(s["error"].as_str().unwrap().contains(bad), "{bad}: {}", s["error"]);
    }
    assert_eq!(asked(&r).len(), before, "nothing was asked that was not understood");

    // A part without a line is not the end of the log: three parts with one press, then it says so.
    let nothing = |next: Value| (200, json!({"events": [], "next": next, "damaged": false, "writable": true}));
    *r.world.log.lock().unwrap() = vec![nothing(json!("a")), nothing(json!("b")), nothing(json!("c"))];
    let s = r.click(1, "ev_all", json!({})).await;
    assert_eq!((asked(&r).len(), &s["ev_next"]), (before + 3, &json!(true)));
    let note = s["ev_note"].as_str().unwrap();
    assert!(note.contains("not searched to the end") || note.contains("nie jest przeszukany"), "{note}");
    r.click(1, "ev_next", json!({})).await;
    assert!(asked(&r).last().unwrap().ends_with("&cursor=c"));
    *r.world.log.lock().unwrap() = vec![nothing(Value::Null)];
    let s = r.click(1, "ev_find", json!({"ev_filter": "failed"})).await;
    assert!(s["ev_next"] == false && !s["ev_note"].as_str().unwrap().contains("Older"));
}

#[tokio::test]
async fn the_owner_of_a_build_reads_its_events() {
    let r = rig(true).await;
    let s = r.login(1, "alice").await;
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    assert_eq!(s["screen"], "builds");
    r.until(1, "the build", |s| s.get("screen") == Some(&json!("build"))).await;
    let mut s = r.click(1, "ev_here", json!({})).await;
    assert_eq!(asked(&r), [format!("GET /build/{ID}/events?limit=50&foreign=1")]);
    if s["ev_l_lang"] == "English" {
        s = r.click(1, "ev_lang", json!({})).await;
    }
    assert_eq!((&s["ev_mode"], cell(&s, 0, 2), cell(&s, 1, 2)), (&json!("build"), "build queued".into(), "build done in 2 min 5 s (2.0 KiB)".into()));
    assert!(s["ev_head"].as_str().unwrap().contains("\"a/widget\""));
    // No way from here to the lines of others.
    let one = r.click(1, "ev_pick:0", json!({})).await;
    assert_eq!((&one["ev_has_person"], &one["ev_has_job"], &one["ev_has_kind"]), (&json!(false), &json!(false), &json!(false)));
    r.click(1, "ev_find", json!({"ev_filter": "person=9"})).await;
    r.click(1, "ev_person", json!({})).await;
    assert_eq!(asked(&r).len(), 1);
    r.click(1, "ev_leave", json!({})).await;
    r.until(1, "the build again", |s| s.get("screen") == Some(&json!("build"))).await;
}

#[tokio::test]
async fn without_the_right_there_is_no_log_of_everybody() {
    let r = rig(true).await;
    let s = r.login(2, "bob").await;
    assert_eq!((&s["audits"], &s["audits_only"]), (&json!(false), &json!(false)));
    let s = r.click(2, "evlog", json!({})).await;
    assert_eq!((&s["ev_view"], &s["ev_rows"]), (&json!("denied"), &json!([])));
    assert!(s["error"].as_str().unwrap().contains("audit.read"));
    for a in ["ev_refresh", "ev_next", "ev_all", "ev_find", "ev_pick:0", "ev_person"] {
        assert_ne!(r.click(2, a, json!({"ev_filter": "person=7"})).await["ev_view"], "list", "{a}");
    }
    assert!(asked(&r).is_empty(), "KOVAL was not even asked");
    // Somebody who audits and administers nothing has the entry on the list of builds.
    let s = r.login(3, "audrey").await;
    assert_eq!((&s["is_admin"], &s["audits_only"]), (&json!(false), &json!(true)));
    assert_eq!(r.click(3, "evlog", json!({})).await["ev_view"], "list");
    // The right is taken away meanwhile: nothing of the log stays on the page.
    *r.world.demoted.lock().unwrap() = true;
    let s = r.click(3, "ev_refresh", json!({})).await;
    assert_eq!((&s["ev_view"], &s["ev_rows"], &s["audits_only"]), (&json!("denied"), &json!([]), &json!(false)));
}

#[tokio::test]
async fn every_trouble_has_its_words_and_a_logout_leaves_nothing() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    let mut damaged = usual();
    damaged["damaged"] = json!(true);
    let mut down = usual();
    down["writable"] = json!(false);
    for (answer, key, en, pl) in [
        ((200, damaged), "ev_warn", "DAMAGED", "USZKODZONY"),
        ((200, down), "ev_warn", "CANNOT BE WRITTEN", "NIE DA SIĘ PISAĆ"),
        ((429, json!({"code": "KV-R0001", "message": "busy"})), "ev_note", "too much to do", "za dużo pracy"),
        ((400, json!({"code": "KV-U0004", "message": "there is no such event"})), "ev_note", "does not understand", "nie rozumie"),
        ((500, json!({"code": "KV-I0001", "message": "internal error (ref 1)"})), "ev_note", "could not be loaded", "Nie udało się"),
    ] {
        *r.world.log.lock().unwrap() = vec![answer];
        let s = r.click(1, "evlog", json!({})).await;
        let said = s[key].as_str().unwrap();
        assert!(said.contains(en) || said.contains(pl), "{key}: {said}");
        assert_eq!(s["ev_view"], "list", "with the button to try again");
    }
    let s = r.click(1, "evlog", json!({})).await;
    assert_eq!((&s["ev_warn"], &s["error"]), (&json!(""), &json!("")));
    r.click(1, "ev_pick:0", json!({})).await;
    let s = r.click(1, "logout", json!({})).await;
    for key in ["ev_rows", "ev_facts", "ev_what", "ev_filter", "ev_head", "ev_note"] {
        assert!(s[key] == "" || s[key] == json!([]), "{key}: {}", s[key]);
    }
    // OxiTerm takes at most 100 keys in one patch.
    assert!(super::super::panel::logged_out("").len() + 12 <= 100, "{}", super::super::panel::logged_out("").len());
}

#[tokio::test]
async fn a_change_that_is_not_in_the_log_is_told_until_the_next_click() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    *r.world.log_down.lock().unwrap() = true;
    r.world.hooks.lock().unwrap().push((7, "https://example.org/h".into()));
    r.click(1, "webhooks", json!({})).await;
    r.click(1, "wh_pick:7", json!({})).await;
    r.click(1, "wh_delete", json!({})).await;
    let s = r.click(1, "wh_delete_yes", json!({})).await;
    let warned = s["log_warn"].as_str().unwrap();
    assert!(s["wh_info"] == "Webhook deleted." && warned.contains("event log") && warned.contains("dzienniku"), "{warned}");
    assert_eq!(r.click(1, "builds", json!({})).await["log_warn"], "");
    // The other way to KOVAL.
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    r.until(1, "the build", |s| s.get("screen") == Some(&json!("build"))).await;
    r.click(1, "cancel", json!({})).await;
    let s = r.click(1, "cancel_yes", json!({})).await;
    assert!(s["log_warn"].as_str().unwrap().contains("event log"));
    // Another session does not hear of it.
    assert!(r.login(2, "alice").await["log_warn"] == "");
}

/// The words of the page exist in both languages and their arguments fit.
#[test]
fn translations_fit_their_texts() {
    assert_eq!(crate::LANGUAGES.faults(), Vec::<String>::new());
}
