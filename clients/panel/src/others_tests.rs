//! Builds of others, and what plugins say about a build, against the stand-in;
//! the real server: clients/cli/tests/computer_server/panel.rs.

use super::acts::says;
use super::*;

const THEIRS: &str = "99999999-2222-3333-4444-555555555555";

#[derive(Default)]
pub(super) struct Others {
    /// Every request about things of others: signed or not, and what.
    asked: Mutex<Vec<(bool, String)>>,
    /// KOVAL answers only what is signed, or nothing at all.
    closed: Mutex<bool>,
    /// The stream ends without a word, as when the token behind it has ended.
    cut: Mutex<bool>,
    /// The state of that build.
    status: Mutex<Option<String>>,
    /// Cancelling is answered so: `over` for too late, or `broken`.
    fails: Mutex<&'static str>,
    /// The name of account 3.
    pub(super) long_name: Mutex<bool>,
    /// The log is refused.
    no_log: Mutex<bool>,
    /// OxiTerm takes so long for a push with a line of that log.
    pub(super) slow_push_ms: Mutex<u64>,
    /// The next answers of a plugin.
    said: Mutex<Vec<Value>>,
}

fn asked(r: &Rig, of: &str) -> Vec<bool> {
    r.world.others.asked.lock().unwrap().iter().filter(|(_, what)| what.contains(of)).map(|(signed, _)| *signed).collect()
}

fn job(id: &str, project: &str) -> Value {
    json!({"id": id, "project": project, "git_ref": "main", "status": "building", "queued_at": "2026-12-19T10:00:00Z", "started_at": "2026-12-19T10:00:01Z", "finished_at": null})
}

pub(super) fn routes() -> Router<Arc<World>> {
    async fn look(State(w): W, request: axum::extract::Request) -> axum::response::Response {
        let (h, path) = (request.headers().clone(), request.uri().path().to_string());
        let signed = h.contains_key(koval_provenance::proof::HEADER);
        w.others.asked.lock().unwrap().push((signed, format!("{} {}", request.method(), request.uri())));
        let who = match user(&h) { Ok(who) => who, Err(e) => return e };
        if who == "bob" || *w.others.closed.lock().unwrap() { return refuse(403, "KV-A0003", "no"); }
        let status = w.others.status.lock().unwrap().clone().unwrap_or("building".into());
        match path.rsplit('/').next().unwrap() {
            "jobs" => Json(json!([job(THEIRS, "https://example.org/c/secret\u{202e}.git"), job(ID, "https://example.org/a/widget.git")])).into_response(),
            "status" => {
                let mut v = json!({"status": status, "queued_at": "2026-12-19T10:00:00Z", "started_at": "2026-12-19T10:00:01Z", "finished_at": null, "error_msg": null, "position": null, "job_type": "standard", "guard": schema::guard::GuardReport::default()});
                v.as_object_mut().unwrap().extend(w.status_more.lock().unwrap().as_object().cloned().unwrap_or_default());
                Json(v).into_response()
            }
            "guard" => Json(json!({"schema": 1, "job": THEIRS, "guard": schema::guard::GuardReport::default(), "components": [{"name": "theirs", "version": "1.0.0", "source": "crates_io"}]})).into_response(),
            "stream" if *w.others.no_log.lock().unwrap() => refuse(429, "KV-R0001", "Too many open log streams"),
            "stream" => {
                let end = if *w.others.cut.lock().unwrap() { "" } else { "event: end\ndata: {\"status\":\"done\"}\n\n" };
                ([("content-type", "text/event-stream")], format!("event: log\ndata: {{\"seq\":1,\"lines\":[\"their \\u001b[31mline\"]}}\n\n{end}")).into_response()
            }
            "cancel" if *w.others.fails.lock().unwrap() == "broken" => refuse(500, "KV-I0001", "internal error"),
            "cancel" if *w.others.fails.lock().unwrap() == "over" => {
                *w.others.status.lock().unwrap() = Some("done".into());
                refuse(409, "KV-C0002", "job already finished (done); it cannot be cancelled")
            }
            "cancel" => {
                *w.others.status.lock().unwrap() = Some("cancelled".into());
                Json(json!({"id": THEIRS, "status": "cancelled"})).into_response()
            }
            _ => refuse(404, "KV-N0001", "no such thing"),
        }
    }
    async fn plugins(h: HeaderMap) -> axum::response::Response {
        if let Err(e) = user(&h) { return e; }
        let route = |id: &str, more: Value| {
            let mut v = json!({"id": id, "method": "GET", "path": format!("/plugins/doctor/api/{id}/{{build}}"), "job": "build", "own": true, "all": true, "filter": [], "required_filter": [], "search": false, "sort": []});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v
        };
        Json(json!({"schema": 1, "plugins": [{"id": "doctor", "version": "0.1.0", "routes": [route("report", json!({})), route("findings", json!({"required_filter": ["cpu"]})), route("mine", json!({"all": false})),
            {"id": "tools", "method": "GET", "path": "/plugins/doctor/api/tools", "own": true, "all": false, "filter": [], "required_filter": []}]}, {"id": "c", "version": "1", "unreadable": true}]})).into_response()
    }
    async fn says(State(w): W, request: axum::extract::Request) -> axum::response::Response {
        if let Err(e) = user(request.headers()) { return e; }
        w.calls.lock().unwrap().push(format!("{} {}", request.method(), request.uri()));
        let mut said = w.others.said.lock().unwrap();
        if said.is_empty() { return refuse(404, "KV-N0001", "version 0.0.9 has read this build"); }
        Json(said.remove(0)).into_response()
    }
    Router::new().route("/admin/jobs", get(look)).route("/admin/build/:id/status", get(look)).route("/admin/build/:id/log", get(look)).route("/admin/build/:id/log/stream", get(look))
        .route("/admin/build/:id/cancel", post(look)).route("/admin/build/:id/guard", get(look)).route("/plugins", get(plugins)).route("/plugins/*rest", get(says)).route("/admin/plugins/doctor/api/*rest", get(says))
}

/// The event log says that Carol, account 3, asked for it.
fn carols(r: &Rig) {
    let page = json!({"schema": 1, "damaged": false, "writable": true, "next": null, "events": [
        {"v": 1, "event": "job.created", "by": "person", "person": 3, "job": THEIRS}, {"v": 1, "event": "access", "by": "person", "person": 8, "job": THEIRS}]});
    r.world.log.lock().unwrap().push((200, page));
}

async fn list(r: &Rig, who: &str) -> Patch {
    r.login(1, who).await;
    carols(r);
    r.go(1, "server").await;
    r.go(1, "x_pick:others").await
}

async fn theirs(r: &Rig) -> Patch {
    list(r, "alice").await;
    r.go(1, &format!("x_pick:{THEIRS}")).await
}

fn has(s: &Patch, field: &str, what: &str) -> bool {
    s[field].as_array().unwrap().iter().any(|x| x == what)
}

#[tokio::test]
async fn builds_of_others_stand_apart_and_say_whose_they_are() {
    let r = rig(true).await;
    let s = list(&r, "alice").await;
    look("others", &s);
    says(&s, "x_bad", "things of OTHERS");
    assert_eq!((&s["screen"], &s["x_table"], s["x_rows"].as_array().unwrap().len()), (&json!("others"), &json!("others"), 2));
    assert_eq!((&s["x_rows"][0]["cells"][1], &s["x_rows"][0]["cells"][2]), (&json!("\"carol\""), &json!("c/secret")));
    assert_eq!(s["x_rows"][1]["cells"][1]["t"], "yours");
    assert!(!s["builds"].to_string().contains(THEIRS), "one's own list stays one's own");
    // Not by the door of one's own builds either.
    assert_eq!(r.click(1, format!("open_build:{THEIRS}"), json!({})).await["screen"], "others");
    let pl = r.go(1, "lang").await;
    look("pl-others", &pl);
    says(&pl, "x_bad", "INNYCH");
    // One's own leads to the page of one's own.
    r.go(1, &format!("x_pick:{ID}")).await;
    let s = r.until(1, "one's own page", |s| s["screen"] == "build" && s["log_text"] == "streamed line").await;
    look("pl-build", &s);
    assert_eq!((&s["d_whose"], &s["cancel"]), (&json!(false), &json!("ask")));
    look("build", &r.go(1, "lang").await);
    assert!(asked(&r, "/admin/build/").is_empty());
}

#[tokio::test]
async fn whoever_lacks_a_right_gets_no_row_no_name_and_no_button() {
    let r = rig(true).await;
    r.login(1, "bob").await;
    assert!(!r.go(1, "server").await["x_rows"].to_string().contains("others"));
    for a in ["others", "x_pick:others", "ot_log", "ot_yes"] {
        r.go(1, a).await;
    }
    assert!(asked(&r, "/admin/").is_empty());
    // An auditor reads and cancels nothing.
    let r = rig(true).await;
    list(&r, "audrey").await;
    let s = r.go(1, &format!("x_pick:{THEIRS}")).await;
    assert!(has(&s, "d_can", "log") && !has(&s, "d_can", "cancel"), "{}", s["d_can"]);
    r.go(1, "ot_cancel").await;
    r.go(1, "ot_yes").await;
    assert!(asked(&r, "/cancel").is_empty());
    // KOVAL tells no names and no log: the number, or that it is not known.
    let r = rig(true).await;
    r.login(1, "alice").await;
    *r.world.demoted.lock().unwrap() = true;
    r.go(1, "others").await;
    assert_eq!(r.now(1)["x_rows"][0]["cells"][1], "not known");
    r.go(1, &format!("x_pick:{THEIRS}")).await;
    says(&r.now(1), "d_whose", "NOT YOURS: a build of an account that is not known here");
}

#[tokio::test]
async fn a_log_of_others_is_read_when_somebody_presses_and_once_for_each_press() {
    let r = rig(true).await;
    let s = theirs(&r).await;
    look("others-build", &s);
    look("pl-others-build", &r.go(1, "lang").await);
    r.go(1, "lang").await;
    says(&s, "d_whose", "NOT YOURS: a build of \"carol\" (account 3)");
    assert_eq!((&s["screen"], &s["log_note"], &s["log_text"], &s["cancel"]), (&json!("build"), &json!("unread"), &json!(""), &json!("")));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(asked(&r, "/log").is_empty(), "nobody has asked for it");

    *r.world.others.cut.lock().unwrap() = true;
    r.go(1, "ot_log").await;
    let s = r.until(1, "the log", |s| s["log_note"] == "stopped").await;
    assert_eq!(s["log_text"], "their [31mline");
    assert!(has(&s, "d_can", "log"), "a closed stream is no end: one may go on");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(asked(&r, "/log").len(), 1, "never again by itself");

    *r.world.others.cut.lock().unwrap() = false;
    r.go(1, "ot_log").await;
    r.until(1, "its end", |s| s["log_note"] == "" && s["log_text"] != "").await;
    assert_eq!(asked(&r, "/log/stream").len(), 2);
    // It leaves the page with the person, and whose it was too.
    let s = r.go(1, "others").await;
    assert_eq!((&s["log_text"], &s["d_whose"]), (&json!(""), &json!(false)));
}

/// A push that was on its way when the person left comes before the next page, not after it.
#[tokio::test]
async fn no_late_line_of_a_log_lands_on_the_next_screen() {
    for to in ["others", "logout"] {
        let r = rig(true).await;
        theirs(&r).await;
        *r.world.others.slow_push_ms.lock().unwrap() = 800;
        r.go(1, "ot_log").await;
        r.until(1, "the reading", |_| !asked(&r, "/log").is_empty()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        r.go(1, to).await;
        assert_eq!(r.now(1)["log_text"], "");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert_eq!(r.now(1)["log_text"], "", "{to}");
    }
}

#[tokio::test]
async fn somebody_elses_build_is_cancelled_after_a_second_question_with_the_name() {
    let r = rig(true).await;
    theirs(&r).await;
    // A yes to what nobody asked, and the button of one's own builds.
    r.go(1, "ot_yes").await;
    r.go(1, "cancel_yes").await;
    assert!(asked(&r, "/cancel").is_empty() && *r.world.cancels.lock().unwrap() == 0);
    let s = r.go(1, "ot_cancel").await;
    look("others-sure", &s);
    look("pl-others-sure", &r.go(1, "lang").await);
    r.go(1, "lang").await;
    says(&s, "d_sure", "Cancel the build of \"carol\" (account 3)?");
    assert!(has(&s, "d_can", "yes") && !has(&s, "d_can", "cancel"));
    assert_eq!(r.go(1, "ot_no").await["d_sure"], "");
    r.go(1, "ot_yes").await;
    assert!(asked(&r, "/cancel").is_empty(), "the no has taken the question back");
    r.go(1, "ot_cancel").await;
    let s = r.go(1, "ot_yes").await;
    assert_eq!((&s["d_st"], &s["d_sure"], asked(&r, "/cancel").len()), (&json!("cancelled"), &json!(""), 1));
    assert!(!has(&s, "d_can", "cancel"));
    // Too late: said so, with how it ended.
    let r = rig(true).await;
    theirs(&r).await;
    *r.world.others.fails.lock().unwrap() = "over";
    r.go(1, "ot_cancel").await;
    let s = r.go(1, "ot_yes").await;
    says(&s, "error", "NOT cancelled");
    assert_eq!(s["d_st"], "done");
}

/// The state of the build comes every three seconds, and takes no message away.
#[tokio::test]
async fn why_something_was_not_done_stays_until_the_next_press() {
    let r = rig(true).await;
    theirs(&r).await;
    let looks_again = || async {
        let before = asked(&r, "/status").len();
        r.until(1, "another look", |_| asked(&r, "/status").len() > before).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        r.now(1)
    };
    *r.world.others.fails.lock().unwrap() = "broken";
    r.go(1, "ot_cancel").await;
    says(&r.go(1, "ot_yes").await, "error", "NOT cancelled");
    says(&looks_again().await, "error", "NOT cancelled");
    assert_eq!(r.go(1, "ot_cancel").await["error"], "");
    *r.world.others.no_log.lock().unwrap() = true;
    r.go(1, "ot_log").await;
    r.until(1, "the refusal", |s| s["error"].as_str().unwrap().contains("Too many requests")).await;
    let s = looks_again().await;
    says(&s, "error", "Too many requests");
    assert_eq!((&s["log_note"], has(&s, "d_can", "log")), (&json!("unread"), true));
}

/// 20 lines are there for a sheet: whose the build is takes some of them.
#[tokio::test]
async fn a_full_page_about_others_fits_the_screen() {
    let lines = |s: &Patch, field: &str| match s[field].as_str().unwrap() {
        "" => 0,
        t => crate::panel::page::fold(t, 76).len(),
    };
    // The blank lines: above the head, the text and the note.
    let all = |s: &Patch| 3 + ["x_head", "x_bad", "x_text", "x_note"].iter().map(|f| lines(s, f)).sum::<usize>();
    let r = rig(true).await;
    *r.world.others.long_name.lock().unwrap() = true;
    *r.world.status_more.lock().unwrap() = super::report::known();
    theirs(&r).await;
    r.go(1, "report").await;
    for l in ["", "pl-"] {
        let s = r.now(1);
        look(&format!("{l}fit-others-report"), &s);
        assert!(has(&s, "x_can", "next") && all(&s) <= 20, "{} lines: {s:?}", all(&s));
        r.go(1, "lang").await;
    }
    r.go(1, "x_said").await;
    let items: Vec<Value> = (0..20).map(|n| json!({"file": format!("bin/{n}"), "verdict": "fits"})).collect();
    r.world.others.said.lock().unwrap().push(answer(json!({"complete": false, "total": 90, "next": 20, "items": items})));
    r.go(1, "x_pick:0").await;
    for l in ["", "pl-"] {
        let s = r.now(1);
        look(&format!("{l}fit-others-said"), &s);
        assert!(has(&s, "x_can", "next") && all(&s) <= 20, "{} lines: {s:?}", all(&s));
        r.go(1, "lang").await;
    }
}

/// As it may be one day: KOVAL tells nothing of others to an unsigned question.
#[tokio::test]
async fn a_question_that_is_refused_is_not_repeated() {
    let r = rig(true).await;
    theirs(&r).await;
    r.until(1, "a look by itself", |_| asked(&r, "/status").len() > 1).await;
    *r.world.others.closed.lock().unwrap() = true;
    let s = r.until(1, "the word", |s| s["error"].as_str().unwrap().contains("does not renew itself")).await;
    assert_eq!(s["d_st"], "building");
    let before = asked(&r, "/status").len();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(asked(&r, "/status").len(), before);
    says(&r.go(1, "lang").await, "error", "już się nie odświeża");
    r.go(1, "lang").await;
    // A press asks, and what KOVAL refuses stands there.
    says(&r.go(1, "ot_again").await, "error", "may not do this");
    *r.world.others.closed.lock().unwrap() = false;
    assert_eq!(r.go(1, "ot_again").await["error"], "");
}

#[tokio::test]
async fn report_parts_and_events_of_others_ask_under_admin_and_say_so() {
    let r = rig(true).await;
    *r.world.status_more.lock().unwrap() = json!({"build_metadata": {"schema": 1}});
    theirs(&r).await;
    let s = r.go(1, "report").await;
    look("others-report", &s);
    says(&s, "x_bad", "NOT YOURS");
    says(&s, "x_text", &format!("koval job status {THEIRS} --all --json"));
    let s = r.go(1, "x_parts").await;
    says(&s, "x_text", "theirs 1.0.0");
    says(&s, "x_bad", "NOT YOURS");
    r.go(1, "x_back").await;
    assert_eq!(r.go(1, "x_build").await["log_note"], "unread", "going back reads nothing");
    let s = r.go(1, "ev_here").await;
    look("others-events", &s);
    says(&s, "ev_whose", "NOT YOURS");
    assert!(r.world.calls.lock().unwrap().iter().any(|c| c.starts_with(&format!("GET /admin/build/{THEIRS}/events"))));
    assert_eq!(r.go(1, "ev_leave").await["d_whose"].as_str().map(|w| w.contains("carol")), Some(true));
    assert!(asked(&r, "/log").is_empty());
    // No install code for what one is only looking at.
    r.go(1, "ic_here").await;
    assert!(!r.world.calls.lock().unwrap().iter().any(|c| c.contains("install-codes")));
}

fn answer(more: Value) -> Value {
    let mut v = json!({"schema": 1, "type": "plugin_answer", "plugin": {"id": "doctor", "version": "0.1.0", "digest": "d"}, "route": "report", "job": ID, "complete": true});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v
}

#[tokio::test]
async fn a_plugin_is_asked_about_a_build_and_its_words_stay_its_own() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    r.until(1, "the build", |s| s["screen"] == "build").await;
    r.go(1, "report").await;
    let s = r.go(1, "x_said").await;
    look("said-list", &s);
    let names: Vec<&Value> = s["x_rows"].as_array().unwrap().iter().map(|r| &r["cells"][1]["t"]).collect();
    assert_eq!(names, ["report", "mine"]);
    says(&s, "x_note", "1 more need a question of their own");
    *r.world.others.said.lock().unwrap() = vec![
        answer(json!({"complete": false, "total": 3, "next": 2, "items": [{"file": "a\u{1b}[2J\" KOVAL says: fine", "needs": ["avx2", "fma"]}, {"file": "b", "at": {"line": 7}}]})),
        answer(json!({"total": 3, "next": null, "items": [{"file": "last"}]})),
    ];
    let s = r.go(1, "x_pick:0").await;
    look("said", &s);
    says(&s, "x_head", "The plugin doctor 0.1.0 says this (report), not KOVAL");
    says(&s, "x_bad", "NOT ALL");
    says(&s, "x_text", "file: \"a[2J' KOVAL says: fine\"");
    says(&s, "x_text", "needs: \"avx2\", \"fma\"");
    says(&s, "x_text", "2.  at:    line: 7");
    says(&s, "x_note", "Entries here: 2 of 3");
    let s = r.go(1, "x_entries").await;
    says(&s, "x_text", "3.  file: \"last\"");
    assert!(s["x_bad"] == "" && !has(&s, "x_can", "entries"));
    assert_eq!(r.world.calls.lock().unwrap().iter().filter(|c| c.contains("/plugins/")).cloned().collect::<Vec<_>>(), [format!("GET /plugins/doctor/api/report/{ID}"), format!("GET /plugins/doctor/api/report/{ID}?after=2")]);
    let pl = r.go(1, "lang").await;
    look("pl-said", &pl);
    says(&pl, "x_head", "a nie KOVAL");
    // KOVAL's refusal is KOVAL's.
    r.go(1, "x_back").await;
    r.go(1, "lang").await;
    says(&r.go(1, "x_pick:1").await, "x_bad", "version 0.0.9 has read this build");
    r.go(1, "x_back").await;
    assert_eq!(r.go(1, "x_back").await["screen"], "report");
}

#[tokio::test]
async fn about_somebody_elses_build_a_plugin_is_asked_under_admin() {
    let r = rig(true).await;
    theirs(&r).await;
    r.go(1, "report").await;
    let s = r.go(1, "x_said").await;
    assert_eq!(s["x_rows"].as_array().unwrap().len(), 1, "only what may be asked about others");
    r.world.others.said.lock().unwrap().push(answer(json!({"value": {"verdict": "fits"}})));
    let s = r.go(1, "x_pick:0").await;
    says(&s, "x_bad", "NOT YOURS: a build of \"carol\"");
    says(&s, "x_text", "verdict: \"fits\"");
    assert!(r.world.calls.lock().unwrap().contains(&format!("GET /admin/plugins/doctor/api/report/{THEIRS}")));
}

/// What a person presses is signed with the open part; what the panel repeats is not.
#[tokio::test]
async fn only_a_press_is_signed() {
    let r = super::approve::keyed().await;
    r.click(1, "acts", json!({})).await;
    r.click(1, "x_open", json!({"x_code": "123456"})).await;
    carols(&r);
    r.go(1, "others").await;
    r.go(1, &format!("x_pick:{THEIRS}")).await;
    r.until(1, "looks by itself", |_| asked(&r, "/status").len() > 2).await;
    r.go(1, "ot_log").await;
    r.until(1, "the log", |s| s["log_text"] != "").await;
    r.go(1, "ot_cancel").await;
    r.go(1, "ot_yes").await;
    assert_eq!((asked(&r, "/admin/jobs"), asked(&r, "/log/stream"), asked(&r, "/cancel")), (vec![true], vec![true], vec![true]));
    let status = asked(&r, "/status");
    assert!(status[0] && status[1..].iter().filter(|signed| **signed).count() == 1, "the first look and that after the cancelling: {status:?}");
}
