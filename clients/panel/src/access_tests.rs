//! Somebody without a role, and what administrators do about it; Guard's list
//! of exceptions, one's own events and the parts of a build. The stand-in
//! answers as docs/api.md says; the real server: clients/cli/tests/computer_server/panel.rs.

use super::acts::{calls, refusal, says};
use super::*;

/// As Keycloak numbers people.
const NUMBER: &str = "3f1c9a52-7be0-4d16-9c38-a1b2c3d4e5f6";
const PASSWORD: &str = "ABCDE-FGHJK-LMNPQ-RSTUV";

#[derive(Default)]
pub(super) struct Access {
    /// Nora has been given a role.
    role: Mutex<bool>,
    /// The role stands only in a token that was renewed.
    in_new_tokens: Mutex<bool>,
    waiting: Mutex<Option<i64>>,
    requests: Mutex<Vec<Value>>,
    /// How many requests came unsigned, and how many signed.
    looked: Mutex<u32>,
    /// Every answer about access fails.
    broken: Mutex<bool>,
    /// The request is made, and the answer does not say so.
    lost: Mutex<bool>,
    invitations: Mutex<Vec<Value>>,
}

fn has_role(w: &World) -> bool {
    *w.access.role.lock().unwrap() && (!*w.access.in_new_tokens.lock().unwrap() || *w.refreshes.lock().unwrap() > 0)
}

pub(super) fn without_role(w: &World, h: &HeaderMap) -> Option<axum::response::Response> {
    (user(h).ok() == Some("nora") && !has_role(w)).then(|| refuse(403, "KV-A0003", "no role here"))
}

fn exception(id: i64, all: bool) -> Value {
    json!({"id": id, "project": "https://example.org/a/widget", "advisory": "RUSTSEC-2026-0560", "component": "lettre", "version": "0.11.23", "reason": "not \u{1b}[2Jon our target",
        "until": "2027-02-01", "made_at": "2027-01-01T10:00:00+00:00", "by_admin": all, "active": true, "given_by": if all { json!("8 oidc:bob") } else { Value::Null }})
}

pub(super) fn exceptions(w: &World, all: bool) -> Json<Value> {
    let ended = calls_of(w, "DELETE /").len();
    Json(if ended > 0 { json!([]) } else { json!([exception(if all { 9 } else { 5 }, all)]) })
}

fn calls_of(w: &World, of: &str) -> Vec<String> {
    w.calls.lock().unwrap().iter().filter(|c| c.contains(of)).cloned().collect()
}

pub(super) fn request(id: i64, subject: &str) -> Value {
    json!({"id": id, "issuer": "https://id.example", "subject": subject, "name": "Nora\u{202e}\" has koval-admin", "email": "nora@example.org", "email_verified": false, "invitation": 2, "invitation_label": "for Nora", "invited_by": 1,
        "made_at": 1_798_761_600, "role_entry": format!("{{\"subject\":\"{subject}\",\"koval_roles\":[],\"note\":\"request {id}, invitation 2, 2027-01-01\"}}"), "mail": null})
}

pub(super) fn routes() -> Router<Arc<World>> {
    async fn deleted(w: W, h: HeaderMap, what: &str, id: i64) -> axum::response::Response {
        if let Err(e) = admin(&w, &h) { return e; }
        w.calls.lock().unwrap().push(format!("DELETE {what}/{id}"));
        let all = if what.contains("requests") { &w.access.requests } else { &w.access.invitations };
        let before = all.lock().unwrap().len();
        all.lock().unwrap().retain(|r| r["id"] != id);
        if all.lock().unwrap().len() == before { refuse(404, "KV-N0001", "no such open one") } else { StatusCode::NO_CONTENT.into_response() }
    }
    async fn ended(w: W, id: i64, what: &str) -> StatusCode {
        w.calls.lock().unwrap().push(format!("DELETE {what}/{id}"));
        StatusCode::NO_CONTENT
    }
    Router::new()
        .route("/access/request", get(|State(w): W, h: HeaderMap| async move {
            assert!(h.get(koval_provenance::proof::HEADER).is_none());
            user(&h).map(|u| Json(json!({"schema": 1, "issuer": "https://id.example", "number": format!("{u}-7"), "has_role": u != "nora" || has_role(&w), "waiting_since": *w.access.waiting.lock().unwrap()})))
        }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            user(&h).unwrap();
            w.calls.lock().unwrap().push(format!("POST /access/request {b}"));
            let word = b["password"].as_str().unwrap();
            if word != PASSWORD {
                // A server that repeats what it was given.
                return (StatusCode::from_u16(403).unwrap(), Json(json!({"schema": 1, "code": "KV-A0003", "reason": if word == "odd" { "new_reason" } else { "wrong_password" }, "message": format!("no: {word}")}))).into_response();
            }
            *w.access.waiting.lock().unwrap() = Some(1_798_761_600);
            if *w.access.lost.lock().unwrap() { return (StatusCode::CREATED, "{").into_response(); }
            (StatusCode::CREATED, Json(json!({"schema": 1, "id": 4, "number": "nora-7"}))).into_response()
        }))
        .route("/admin/access/requests", get(|State(w): W, h: HeaderMap| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            *w.access.looked.lock().unwrap() += 1;
            if *w.access.broken.lock().unwrap() { return refuse(500, "KV-I0001", "broken"); }
            Json(json!({"schema": 1, "mail_server": false, "mail_trouble": null, "requests": *w.access.requests.lock().unwrap()})).into_response()
        }))
        .route("/admin/access/requests/:id", axum::routing::delete(|w: W, Path(id): Path<i64>, h: HeaderMap| deleted(w, h, "/admin/access/requests", id)))
        .route("/admin/access/invitations/:id", axum::routing::delete(|w: W, Path(id): Path<i64>, h: HeaderMap| deleted(w, h, "/admin/access/invitations", id)))
        .route("/admin/access/invitations", get(|State(w): W, h: HeaderMap| async move { admin(&w, &h).map(|_| Json(json!(*w.access.invitations.lock().unwrap()))) }).post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            if let Err(e) = admin(&w, &h) { return e; }
            w.calls.lock().unwrap().push(format!("POST /admin/access/invitations {b}"));
            let ms = *w.slow_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if b["label"] == "too many" { return refusal(409, "too_many_open"); }
            w.access.invitations.lock().unwrap().push(json!({"id": 2, "state": "open", "made_by": 1, "label": b["label"], "made_at": 1_798_761_600, "expires_at": 1_799_366_400, "used_at": null, "note": null}));
            (StatusCode::CREATED, Json(json!({"schema": 1, "id": 2, "password": PASSWORD, "expires_at": 1_799_366_400}))).into_response()
        }))
        .route("/guard/exceptions/:id", axum::routing::delete(|w: W, Path(id): Path<i64>| ended(w, id, "/guard/exceptions")))
        .route("/admin/guard/exceptions/:id", axum::routing::delete(|w: W, Path(id): Path<i64>| ended(w, id, "/admin/guard/exceptions")))
        .route("/build/:id/guard", get(|h: HeaderMap| async move {
            user(&h).map(|_| {
                let parts: Vec<Value> = (0..30).map(|n| json!({"name": format!("part-{n}"), "version": "1.0.0", "source": "crates_io"})).chain([json!({"name": "zl\u{1b}[2Jib", "source": "copied_source"})]).collect();
                Json(json!({"schema": 1, "job": ID, "guard": schema::guard::GuardReport::default(), "components": parts}))
            })
        }))
}

fn can(s: &Patch, what: &str) -> bool {
    s["x_can"].as_array().unwrap().iter().any(|c| c == what)
}

impl Rig {
    async fn press(&self, session: u64, action: &str) -> Patch {
        let at = self.now(session)["x_at"].clone();
        self.click(session, action, json!({"x_at": at})).await
    }
}

#[tokio::test]
async fn whoever_has_no_role_has_one_screen_and_no_other_door() {
    let r = rig(true).await;
    // A link in the address is nothing for them.
    r.click(1, "opened", json!({"act": "482913"})).await;
    let s = r.login(1, "nora").await;
    look("asking", &s);
    assert_eq!((&s["screen"], &s["x_view"], &s["is_admin"], &s["who"]), (&json!("asking"), &json!("on"), &json!(false), &json!("")));
    says(&s, "x_head", "no role here");
    says(&s, "x_text", "Your number: nora-7");
    says(&s, "x_text", "https://id.example");
    assert!(can(&s, "f_invite") && can(&s, "send") && can(&s, "leave"));
    let before = r.world.calls.lock().unwrap().len();
    for a in ["builds", "refresh", "guard", "webhooks", "tokens", "install", "ic_make", "evlog", "mylog", "ev_find", "server", "acts", "root", "notices", "plugins", "computers", "report", "access", "allowed", "att:access", "att:482913", "x_pick:tokens", "x_yes", "x_make", "cancel_yes", "gd_all", &format!("open_build:{ID}")] {
        let s = r.click(1, a, json!({"ic_project": "https://example.org/x"})).await;
        assert_eq!((&s["screen"], &s["builds"], &s["error"]), (&json!("asking"), &json!([]), &json!("")), "{a}");
        says(&s, "x_head", "no role here");
    }
    assert_eq!(r.world.calls.lock().unwrap().len(), before, "KOVAL was asked nothing");
    let s = r.go(1, "lang").await;
    look("asking-pl", &s);
    assert!(s["pl"] == true && !s["x_text"].as_str().unwrap().contains("Your number"), "{s:?}");
    assert_eq!(r.go(1, "logout").await["authed"], false);
    assert!(!r.world.sent.lock().unwrap().contains("secret-nora"));
}

#[tokio::test]
async fn a_password_is_sent_once_and_leaves_the_page() {
    let r = rig(true).await;
    r.login(1, "nora").await;
    let send = |word: &'static str| r.click(1, "x_send", json!({"x_invite": word}));
    says(&send("  ").await, "error", "Nothing was sent");
    assert!(calls(&r, "POST /access").is_empty());
    let s = send("WRONG-WRONG").await;
    look("asking-wrong", &s);
    says(&s, "x_bad", "not valid");
    assert!(s["x_invite"] == "" && can(&s, "f_invite"));
    // A reason that this panel does not know does not bring the word to the page.
    let s = send("odd").await;
    assert!(s["x_bad"].as_str().unwrap().contains("login may not") && !s["x_bad"].as_str().unwrap().contains("odd"), "{}", s["x_bad"]);
    let s = send(PASSWORD).await;
    look("asking-waits", &s);
    says(&s, "x_note", "request is made");
    says(&s, "x_text", "Your request of 2027-01-01 00:00 UTC waits");
    assert!(!can(&s, "f_invite") && s["x_invite"] == "");
    assert!(!r.world.sent.lock().unwrap().contains(PASSWORD) && !LOGGED.lock().unwrap().contains(PASSWORD));
}

/// What became of a request whose answer was lost is asked, not guessed.
#[tokio::test]
async fn a_lost_answer_is_looked_up() {
    let r = rig(true).await;
    *r.world.access.lost.lock().unwrap() = true;
    r.login(1, "nora").await;
    let s = r.click(1, "x_send", json!({"x_invite": PASSWORD})).await;
    says(&s, "x_bad", "answer of KOVAL was lost");
    says(&s, "x_text", "waits for the administrators");
}

#[tokio::test]
async fn with_a_role_they_go_in_without_another_sign_in() {
    for new_token in [false, true] {
        let r = rig(true).await;
        r.login(1, "nora").await;
        r.go(1, "lang").await;
        says(&r.go(1, "x_again").await, "x_head", "nie masz tu roli");
        *r.world.access.in_new_tokens.lock().unwrap() = new_token;
        *r.world.access.role.lock().unwrap() = true;
        let s = r.go(1, "x_again").await;
        assert_eq!((&s["screen"], &s["authed"], &s["who"], &s["x_view"], &s["pl"]), (&json!("builds"), &json!(true), &json!("nora"), &json!(""), &json!(true)), "{new_token}");
        assert_eq!(r.go(1, "webhooks").await["screen"], "webhooks");
    }
}

/// The list of builds does not come, but they are in and not between two screens.
#[tokio::test]
async fn whoever_is_let_in_is_in_also_when_the_list_is_late() {
    let r = rig(true).await;
    r.login(1, "nora").await;
    *r.world.access.role.lock().unwrap() = true;
    *r.world.late_builds_ms.lock().unwrap() = Some(0);
    let s = r.go(1, "x_again").await;
    assert!(s["screen"] == "builds" && s["error"].as_str().unwrap().contains("too late"), "{s:?}");
    *r.world.late_builds_ms.lock().unwrap() = None;
    assert_eq!(r.go(1, "refresh").await["builds"].as_array().unwrap().len(), 1);
}

/// Anybody with an account at the provider can come so far: they take only some of the places.
#[tokio::test]
async fn people_without_a_role_do_not_fill_the_panel() {
    let r = rig(true).await;
    r.login(1, "nora").await;
    r.login(2, "nora").await;
    *r.world.who.lock().unwrap() = "nora".into();
    r.click(3, "login", json!({})).await;
    let s = r.until(3, "the refusal", |s| s.get("error").is_some_and(|e| e != "")).await;
    assert!(s["authed"] == false && s["error"].as_str().unwrap().contains("full"), "{s:?}");
    assert_eq!(r.login(4, "alice").await["screen"], "builds");
}

/// KOVAL refuses for another reason: as before, and nothing more is said.
#[tokio::test]
async fn another_refusal_opens_no_screen() {
    let r = rig(true).await;
    *r.world.who.lock().unwrap() = "stranger".into();
    r.click(1, "login", json!({})).await;
    let s = r.until(1, "the refusal", |s| s.get("error").is_some_and(|e| e != "")).await;
    assert!(s["authed"] == false && s.get("x_head").is_none_or(|h| h == ""), "{s:?}");
}

#[tokio::test]
async fn an_administrator_sees_who_asks_and_puts_it_away() {
    let r = rig(true).await;
    *r.world.access.requests.lock().unwrap() = vec![request(4, NUMBER), request(5, &"n".repeat(120))];
    let s = r.login(1, "alice").await;
    look("builds-access", &s);
    let line = s["att"].as_array().unwrap().iter().find(|a| a["id"] == "access").unwrap();
    assert!(line["cells"][0]["t"].as_str().unwrap().contains("ask for a role here: 2"), "{line}");
    for a in s["att_s"].as_array().unwrap() {
        assert!(a["cells"][0]["t"].as_str().unwrap().chars().count() <= 36, "{a}");
    }
    // Going back and forth asks KOVAL no second time within a minute.
    for a in ["server", "builds", "refresh"] { r.go(1, a).await; }
    assert_eq!(*r.world.access.looked.lock().unwrap(), 1);
    let s = r.go(1, "att:access").await;
    look("access", &s);
    assert_eq!((&s["screen"], &s["x_table"], &s["x_rows"][0]["cells"][1]), (&json!("access"), &json!("requests"), &json!(NUMBER)));
    says(&s, "x_note", "KOVAL gives no role by itself: root writes the role file");
    assert!(!s["x_rows"].to_string().contains("koval-admin"), "no words of a stranger in the list");
    let s = r.go(1, "x_pick:4").await;
    look("access-one", &s);
    let text = s["x_text"].as_str().unwrap();
    assert!(text.contains(&format!("  \"subject\": \"{NUMBER}\",\n  \"koval_roles\": [],")), "{text}");
    // Unbroken in a line of its own, on the page for a phone too.
    for page in ["x_text", "x_soft"] {
        assert!(s[page].as_str().unwrap().lines().any(|l| l == NUMBER), "{page}: {}", s[page]);
    }
    while can(&r.now(1), "next") { r.go(1, "x_next").await; }
    let end = r.now(1);
    let all = format!("{text}{}", end["x_text"].as_str().unwrap()).replace('\n', "");
    assert!(all.contains("\"Nora' has koval-admin\"") && all.contains("NOT checked") && !all.contains('\u{202e}'), "{all}");
    // A number that does not fit is not shown in part.
    r.go(1, "x_back").await;
    let s = r.go(1, "x_pick:5").await;
    assert!(!s["x_text"].as_str().unwrap().contains("nnnn"), "{}", s["x_text"]);
    says(&s, "x_text", "Whole: koval admin access requests");
    r.go(1, "x_back").await;
    r.go(1, "x_pick:4").await;
    // Once more asked, and a press on another picture is none.
    r.click(1, "x_close", json!({"x_at": "5"})).await;
    r.go(1, "x_yes").await;
    assert!(calls(&r, "DELETE").is_empty());
    let s = r.press(1, "x_close").await;
    look("access-sure", &s);
    says(&s, "x_bad", "gives no role");
    let s = r.press(1, "x_yes").await;
    assert_eq!(calls(&r, "DELETE"), ["DELETE /admin/access/requests/4"]);
    says(&s, "x_head", "Nobody has a role by that");
    assert_eq!(s["x_rows"].as_array().unwrap().len(), 1);
    // The first screen knows it without asking.
    r.go(1, "server").await;
    assert!(r.go(1, "builds").await["att"][0]["cells"][0]["t"].as_str().unwrap().contains("here: 1"));
}

/// The notice that somebody asks leads to who it is, for whoever may look.
#[tokio::test]
async fn the_notice_leads_to_who_asks() {
    let r = rig(true).await;
    let line = json!({"en": "Request for access no. 4", "pl": "Prośba o dostęp nr 4"});
    *r.world.notices.notices.lock().unwrap() = vec![json!({"id": 8, "reason": "access", "text": {"en": "Somebody asks for access", "pl": "Ktoś prosi o dostęp"}, "count": 1, "lines": [line],
        "first_at": "2027-01-01T09:00:00+00:00", "last_at": "2027-01-01T09:30:00+00:00", "mailed_at": null})];
    *r.world.access.requests.lock().unwrap() = vec![request(4, NUMBER)];
    r.login(1, "alice").await;
    let s = r.go(1, "notices").await;
    look("notices-access", &s);
    says(&s, "x_text", "Request for access no. 4");
    assert!(can(&s, "access") && can(&s, "seen"), "{}", s["x_can"]);
    let s = r.go(1, "access").await;
    assert_eq!((&s["screen"], &s["x_rows"][0]["id"]), (&json!("access"), &json!("4")));
    // Another notice has no such way.
    r.world.notices.notices.lock().unwrap()[0]["reason"] = "waiting".into();
    let s = r.go(1, "notices").await;
    assert!(!can(&s, "access") && can(&s, "ways"), "{}", s["x_can"]);
}

/// No answer is not "nobody asks".
#[tokio::test]
async fn a_question_without_an_answer_is_said() {
    let r = rig(true).await;
    *r.world.access.broken.lock().unwrap() = true;
    let s = r.login(1, "alice").await;
    look("builds-access-unknown", &s);
    assert!(s["att"][0]["id"] == "access" && s["att"][0]["cells"][0]["t"].as_str().unwrap().contains("NOT known"), "{}", s["att"]);
    assert!(s["att_s"][0]["cells"][0]["t"].as_str().unwrap().chars().count() <= 36);
    let s = r.go(1, "att:access").await;
    assert!(s["x_bad"] != "" && s["x_rows"] == json!([]) && can(&s, "refresh"), "{s:?}");
    *r.world.access.broken.lock().unwrap() = false;
    says(&r.go(1, "x_refresh").await, "x_head", "Nobody asks for a role here now");
    r.go(1, "server").await;
    assert_eq!(r.go(1, "builds").await["att"], json!([]));
    // Whoever may not know it is not told that it is unknown, and has no way there.
    *r.world.access.broken.lock().unwrap() = true;
    assert_eq!(r.login(2, "audrey").await["att"], json!([]));
    r.go(2, "server").await;
    assert!(!r.now(2)["x_rows"].to_string().contains("\"access\""));
    let n = *r.world.access.looked.lock().unwrap();
    r.go(2, "access").await;
    assert!(r.now(2)["screen"] == "server" && *r.world.access.looked.lock().unwrap() == n);
}

#[tokio::test]
async fn an_invitation_password_is_shown_once_and_on_no_way_out() {
    let r = rig(true).await;
    for way in ["builds", "x_back", "server", "logout"] {
        r.world.access.invitations.lock().unwrap().clear();
        if r.world.screens.lock().unwrap().get(&1).is_none_or(|s| s["authed"] != true) { r.login(1, "alice").await; }
        r.go(1, "access").await;
        r.go(1, "x_invitations").await;
        look("invite", &r.go(1, "x_invite_new").await);
        says(&r.click(1, "x_make", json!({"x_label": "too many"})).await, "error", "Twenty invitations");
        let s = r.click(1, "x_make", json!({"x_label": " for Nora "})).await;
        look("invited", &s);
        assert_eq!(s["x_big"], PASSWORD);
        says(&s, "x_note", "gives no right");
        // A second press makes no second one.
        r.click(1, "x_make", json!({"x_label": "again"})).await;
        r.go(1, way).await;
        assert!(!serde_json::to_string(&r.now(1)).unwrap().contains(PASSWORD), "{way}");
    }
    assert_eq!(calls(&r, "for Nora").len(), 4);
    assert!(calls(&r, "again").is_empty() && !LOGGED.lock().unwrap().contains(PASSWORD));
    r.login(1, "alice").await;
    r.go(1, "access").await;
    let s = r.go(1, "x_invitations").await;
    look("invitations", &s);
    assert!(s["x_rows"].to_string().contains("for Nora") && !s["x_rows"].to_string().contains(PASSWORD));
    r.go(1, "x_pick:2").await;
    r.press(1, "x_withdraw").await;
    let s = r.press(1, "x_yes").await;
    says(&s, "x_head", "its password works no more");
    assert_eq!(calls(&r, "DELETE"), ["DELETE /admin/access/invitations/2"]);
}

/// Whoever leaves before the answer comes has not seen the password, and nobody else can.
#[tokio::test]
async fn an_invitation_that_nobody_saw_is_withdrawn() {
    let r = Arc::new(rig(true).await);
    r.login(1, "alice").await;
    for a in ["access", "x_invitations", "x_invite_new"] { r.go(1, a).await; }
    *r.world.slow_ms.lock().unwrap() = 400;
    let other = r.clone();
    let made = tokio::spawn(async move { other.click(1, "x_make", json!({"x_label": "gone"})).await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    r.go(1, "builds").await;
    made.await.unwrap();
    assert_eq!(calls(&r, "DELETE"), ["DELETE /admin/access/invitations/2"]);
    assert!(!r.world.sent.lock().unwrap().contains(PASSWORD));
}

#[tokio::test]
async fn what_guard_allows_is_listed_and_ended() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.go(1, "guard").await;
    let s = r.go(1, "allowed").await;
    look("allowed", &s);
    assert_eq!((&s["screen"], &s["x_rows"][0]["id"]), (&json!("allowed"), &json!("5")));
    let s = r.go(1, "x_everybody").await;
    assert!(s["x_rows"][0]["id"] == "9" && can(&s, "own"));
    let s = r.go(1, "x_pick:9").await;
    look("allowed-one", &s);
    says(&s, "x_text", "everybody who builds this program");
    says(&s, "x_text", "account 8 oidc:bob");
    assert!(!s["x_text"].as_str().unwrap().contains('\u{1b}'));
    r.go(1, "x_yes").await;
    assert!(calls(&r, "DELETE").is_empty());
    says(&r.press(1, "x_end").await, "x_bad", "for EVERYBODY");
    let s = r.press(1, "x_yes").await;
    assert_eq!(calls(&r, "DELETE"), ["DELETE /admin/guard/exceptions/9"]);
    says(&s, "x_head", "It is over");
    assert_eq!(r.go(1, "guard").await["screen"], "guard");
    // An auditor sees them all and ends none.
    r.world.calls.lock().unwrap().clear();
    r.login(2, "audrey").await;
    r.go(2, "guard").await;
    r.go(2, "allowed").await;
    r.go(2, "x_everybody").await;
    assert!(!can(&r.go(2, "x_pick:9").await, "end"));
}

#[tokio::test]
async fn everybody_reads_their_own_events_and_no_others() {
    let r = rig(true).await;
    r.login(1, "bob").await;
    let s = r.go(1, "server").await;
    look("menu-bob", &s);
    assert!(s["x_rows"].to_string().contains("mylog") && !s["x_rows"].to_string().contains("evlog"));
    let s = r.go(1, "x_pick:mylog").await;
    look("my-events", &s);
    assert_eq!((&s["screen"], &s["ev_mode"], &s["ev_view"]), (&json!("events"), &json!("own"), &json!("list")));
    let s = r.click(1, "ev_find", json!({"ev_filter": "result=refused"})).await;
    assert_eq!((&s["ev_mode"], &s["ev_filtered"]), (&json!("own"), &json!(true)));
    assert_eq!(calls(&r, "/events"), ["GET /events?limit=50&foreign=1", "GET /events?result=refused&limit=50&foreign=1"]);
    for other in ["person=1", "7"] {
        assert!(r.click(1, "ev_find", json!({"ev_filter": other})).await["error"].as_str().unwrap().contains("not understood"), "{other}");
    }
    r.go(1, "ev_pick:0").await;
    let s = r.go(1, "ev_kind").await;
    assert_eq!(s["ev_mode"], "own");
    assert!(calls(&r, "/admin/").is_empty());
    assert_eq!(r.go(1, "ev_leave").await["screen"], "server");
}

#[tokio::test]
async fn all_parts_of_a_build_stand_behind_its_report() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    *r.world.status_more.lock().unwrap() = json!({"guard": schema::guard::GuardReport::default()});
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    let s = r.go(1, "report").await;
    assert!(can(&s, "parts"), "{s:?}");
    let s = r.go(1, "x_parts").await;
    look("parts", &s);
    says(&s, "x_text", "found in this build: 31");
    says(&s, "x_text", "part-0 1.0.0 (crates.io)");
    while can(&r.now(1), "next") { r.go(1, "x_next").await; }
    let s = r.now(1);
    assert!(s["x_text"].as_str().unwrap().contains("zl[2Jib") && s["x_text"].as_str().unwrap().contains("copied source code"), "{}", s["x_text"]);
    assert!(can(&r.go(1, "x_back").await, "parts"));
}

/// A day that has lost its last digit is another day: the columns leave room for it.
#[test]
fn the_last_column_of_what_is_allowed_holds_a_day() {
    let page = crate::pages::panel();
    let head = page.split("x_table=allowed").nth(1).unwrap().split("</tr>").next().unwrap();
    let wide: usize = head.split("<th width=\"").skip(1).map(|w| w.split('"').next().unwrap().parse::<usize>().unwrap()).sum();
    // One column is lost to each mark of the row that is chosen.
    assert!(wide + 2 + 10 <= 76, "{wide}");
}

/// Every set of buttons that these screens show fits 80 columns, in both languages.
#[test]
fn the_buttons_fit() {
    let row = buttons_of(&crate::pages::panel(), "x_view");
    for shown in [
        &["leave", "again", "send"][..],
        &["server", "invitations", "refresh"],
        &["back", "prev", "next", "close"],
        &["back", "invite", "refresh"],
        &["back", "make"],
        &["back", "withdraw"],
        &["guard", "refresh", "everybody"],
        &["build", "prev", "next", "parts"],
        &["server", "prev", "next", "seen", "access"],
        &["server", "next", "seen", "access"],
        &["server", "next", "seen", "ways"],
    ] {
        for polish in [false, true] {
            let set: Vec<String> = shown.iter().map(|s| format!("x_can={s}")).collect();
            let wide = width(&row, &set.iter().map(String::as_str).collect::<Vec<_>>(), polish);
            assert!(wide > 10 && wide <= 80, "{shown:?} {polish}: {wide}");
        }
    }
}
