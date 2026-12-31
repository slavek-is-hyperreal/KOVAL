//! Reading over the real routes, from a folder that the real log writes.

use super::*;
use crate::event_log::Config;
use crate::logbook::{Logbook, Settings};
use axum::body::Body;
use axum::http::{header, Request};
use axum::Router;
use koval_log::event::{Action, By, Entry, Event, Scope as LogScope};
use rusqlite::Connection;
use std::path::PathBuf;
use tower::util::ServiceExt as _;

const ADMIN: &str = "koval_00112233445566aa_adminsecretadminsecretadmin00";
const ALICE: &str = "koval_99887766554433bb_usersecretusersecretuser00000";
const BOB: &str = "koval_1122334455667788_usersecretusersecretuser11111";
const PROJECT: &str = "https://github.com/example/lib";
const MISSING: &str = "00000000-0000-0000-0000-000000000000";

struct World {
    app: Router,
    conn: Arc<Mutex<Connection>>,
    signin: Arc<crate::signin::SignIn>,
    log: Logbook,
    dir: PathBuf,
    alice: i64,
    bob: i64,
    admin: i64,
    _jobs: tokio::sync::mpsc::Receiver<crate::queue::Job>,
}

fn config(dir: &std::path::Path) -> Config {
    let mut c = Settings::from_lookup(&|_| None).unwrap().config();
    c.dir = dir.to_path_buf();
    (c.reserve, c.free_floor) = (4096, 0);
    c
}

fn world(log: impl FnOnce(&std::path::Path, &Connection) -> Logbook) -> World {
    let conn = crate::db::init_db(":memory:").unwrap();
    let at = crate::clock::now_stored();
    let admin = crate::auth::store_token(&conn, ADMIN, "Root", &at, true).unwrap();
    let alice = crate::auth::store_token(&conn, ALICE, "Alice", &at, false).unwrap();
    let bob = crate::auth::store_token(&conn, BOB, "Bob", &at, false).unwrap();
    let dir = std::env::temp_dir().join(format!("koval-events-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = log(&dir, &conn);
    let conn = Arc::new(Mutex::new(conn));
    let (queue, jobs) = crate::queue::JobQueue::new(50);
    let signin = Arc::new(crate::signin::SignIn::default().logged(log.clone()));
    let state = AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: dir.join("artifacts"),
        rate_limit_limit: 10_000,
        auth: crate::auth::AuthSettings { signin: signin.clone(), ..Default::default() },
        streams: Default::default(),
        plans: Default::default(),
    };
    World { app: crate::router(state), conn, signin, log, dir, alice, bob, admin, _jobs: jobs }
}

fn logged() -> World {
    world(|dir, conn| Logbook::open(config(dir), conn).unwrap())
}

impl World {
    async fn ask(&self, method: &str, uri: &str, bearer: &str, body: String) -> (u16, axum::http::HeaderMap, String) {
        let request = Request::builder().method(method).uri(uri).header(header::CONTENT_TYPE, "application/json").header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        let response = self.app.clone().oneshot(request.body(Body::from(body)).unwrap()).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 1 << 22).await.unwrap();
        (parts.status.as_u16(), parts.headers, String::from_utf8_lossy(&body).into_owned())
    }

    async fn build(&self, bearer: &str) -> String {
        let hardware = serde_json::to_value(schema::HardwareProfile::default()).unwrap();
        let (status, _, body) = self.ask("POST", "/build", bearer, json!({"project": PROJECT, "git_ref": "v1", "hardware": hardware}).to_string()).await;
        assert_eq!(status, 202, "{body}");
        self.log.drain(&self.conn);
        serde_json::from_str::<Value>(&body).unwrap()["id"].as_str().unwrap().to_string()
    }

    async fn get(&self, uri: &str, bearer: &str) -> Value {
        let (status, _, body) = self.ask("GET", uri, bearer, String::new()).await;
        assert_eq!(status, 200, "{uri}: {body}");
        serde_json::from_str(&body).unwrap()
    }

    async fn status(&self, uri: &str, bearer: &str) -> u16 {
        self.ask("GET", uri, bearer, String::new()).await.0
    }

    /// Every page.
    async fn all(&self, uri: &str, bearer: &str) -> Vec<Value> {
        let (mut out, mut cursor) = (Vec::new(), String::new());
        for _ in 0..500 {
            let v = self.get(&format!("{uri}{cursor}"), bearer).await;
            out.extend(v["events"].as_array().unwrap().clone());
            match v["next"].as_str() {
                Some(next) => cursor = format!("{}cursor={next}", if uri.contains('?') { "&" } else { "?" }),
                None => return out,
            }
        }
        panic!("the pages do not end");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn names(events: &[Value]) -> Vec<&str> {
    events.iter().map(|e| e["event"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn an_owner_reads_what_happened_to_their_build_in_order() {
    let w = logged();
    let job = w.build(ALICE).await;
    // Somebody else tries this very job, and an administrator looks and ends it.
    for uri in [format!("/build/{job}/log"), format!("/build/{job}/binary"), format!("/build/{job}/events")] {
        assert_eq!(w.status(&uri, BOB).await, 404);
    }
    assert_eq!(w.ask("POST", &format!("/build/{job}/cancel"), BOB, String::new()).await.0, 404);
    assert_eq!(w.status(&format!("/admin/build/{job}/log"), BOB).await, 403);
    w.log.record(&Entry { by: By::Person(w.admin as u64), job: Uid::parse(&job), ..Entry::default() }, Event::Download { bytes: Some(1), sha384: None });
    assert_eq!(w.ask("POST", &format!("/admin/build/{job}/cancel"), ADMIN, String::new()).await.0, 200);
    w.log.drain(&w.conn);

    let v = w.get(&format!("/build/{job}/events"), ALICE).await;
    let events = v["events"].as_array().unwrap();
    assert_eq!(names(events), ["job.created", "access", "job.cancelled", "access"], "{v:#}");
    assert_eq!((&v["next"], &v["writable"]), (&Value::Null, &json!(true)));
    // The administrator, without who; then the owner's own look.
    assert_eq!((&events[1]["scope"], events[1].get("person"), &events[1]["action"]), (&json!("all"), None, &json!("job.cancel")));
    assert_eq!((&events[3]["person"], &events[3]["action"]), (&json!(w.alice), &json!("job.read")));
    let text = v.to_string();
    assert!(!text.contains(&format!("\"person\":{}", w.bob)) && !text.contains(&format!("\"person\":{}", w.admin)), "{text}");
    // Numbers that count everybody's lines, and words of strangers.
    for hidden in ["\"seq\"", "\"prev\"", "\"address\"", PROJECT] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
    assert_eq!(events[0]["foreign_left_out"], 2);
    let v = w.get(&format!("/build/{job}/events?foreign=1"), ALICE).await;
    assert_eq!(v["events"][0]["foreign"], json!({"project": PROJECT, "ref": "v1"}));

    // The administrator sees who it was.
    let all = w.all(&format!("/admin/build/{job}/events?limit=2"), ADMIN).await;
    let by: Vec<_> = all.iter().filter(|e| e["event"] == "access" && e["person"] == w.bob).collect();
    assert_eq!(by.len(), 4, "{all:#?}");
    assert!(all[0]["seq"].is_number() && all[0]["prev"].is_string());
}

#[tokio::test]
async fn a_foreign_build_and_a_missing_one_are_one_answer() {
    let w = logged();
    let job = w.build(ALICE).await;
    for more in ["", "?limit=1", "?foreign=1", "?event=job.created", "?event=nothing", "?person=1", "?cursor=x", "?since=2020-01-01", "?limit=0"] {
        let foreign = w.ask("GET", &format!("/build/{job}/events{more}"), BOB, String::new()).await;
        let missing = w.ask("GET", &format!("/build/{MISSING}/events{more}"), BOB, String::new()).await;
        assert_eq!((foreign.0, &foreign.2), (404, &missing.2), "{more}");
        assert_eq!(foreign.1, missing.1);
    }
    // Asked for as a filter of one's own lines: nothing of the other person.
    for id in [job.as_str(), MISSING] {
        let v = w.get(&format!("/events?job={id}&foreign=1"), BOB).await;
        assert!(v["events"].as_array().unwrap().iter().all(|e| e["person"] == w.bob && e["event"] == "access"), "{v:#}");
        assert_eq!(v["events"].as_array().unwrap().len(), 9);
    }
}

#[tokio::test]
async fn no_filter_and_no_cursor_leads_to_lines_of_others() {
    let w = logged();
    let job = w.build(ALICE).await;
    for _ in 0..5 {
        w.build(BOB).await;
        w.get("/admin/events?limit=1", ADMIN).await;
    }
    // An act of the administrator on Bob: his number is the target there.
    w.ask("DELETE", &format!("/admin/tokens/{}", w.bob), ADMIN, String::new()).await;
    // An act on Alice herself: what was done to her is no line of hers.
    let begun = w.log.begun(w.admin, koval_log::event::Act::RightsGrant, w.alice).unwrap();
    assert!(w.log.finish(&crate::acts::by(w.admin), begun, true));
    assert_eq!(w.all(&format!("/admin/events?person={}&event=act.begun", w.alice), ADMIN).await.len(), 1);
    for more in ["", "event=job.created", "event=act.begun", "event=address", "event=sign.in", "result=ok", "since=2020-01-01", "until=2099-01-01", "limit=1", "limit=2&foreign=1"] {
        for e in w.all(&format!("/events?{more}"), ALICE).await {
            assert_eq!(e["person"], w.alice, "{more}: {e:#}");
            assert!(e.get("seq").is_none() && e["class"] != "address");
        }
    }
    let mine = w.all("/events?event=job.created", ALICE).await;
    assert_eq!((mine.len(), &mine[0]["job"]), (1, &json!(job)));
    // The administrator's own act names whom, for the administrator.
    let acts = w.all("/events?event=act.begun", ADMIN).await;
    assert_eq!(acts.len(), 2);
    assert!(acts.iter().all(|a| a.get("target").is_none()), "only one's own things here: {acts:#?}");
    let acts = w.all(&format!("/admin/events?event=act.begun&person={}", w.admin), ADMIN).await;
    assert_eq!((acts.len(), &acts[0]["target"], &acts[1]["target"]), (2, &json!(w.alice), &json!(w.bob)));

    // A cursor belongs to one person, one address and one question.
    let cursor = w.get("/admin/events?limit=1", ADMIN).await["next"].as_str().unwrap().to_string();
    let mine = w.get("/events?limit=1", ALICE).await["next"].as_str().unwrap().to_string();
    assert_eq!(cursor.len(), mine.len(), "its length says nothing");
    for (uri, who) in [
        (format!("/events?limit=1&cursor={cursor}"), ALICE),
        (format!("/events?limit=1&cursor={mine}"), ADMIN),
        (format!("/events?limit=1&event=job.created&cursor={mine}"), ALICE),
        (format!("/events?limit=1&foreign=1&cursor={mine}"), ALICE),
        (format!("/build/{job}/events?limit=1&cursor={mine}"), ALICE),
        (format!("/events?cursor={}{}", if mine.starts_with('A') { "B" } else { "A" }, &mine[1..]), ALICE),
        ("/events?cursor=".to_string(), ALICE),
        ("/events?cursor=%00".to_string(), ALICE),
    ] {
        let (status, _, body) = w.ask("GET", &uri, who, String::new()).await;
        assert_eq!(status, 400, "{uri}: {body}");
    }
    assert_eq!(w.status(&format!("/events?limit=1&cursor={mine}"), ALICE).await, 200);
}

#[tokio::test]
async fn reading_lines_of_others_is_written_down() {
    let w = logged();
    let job = w.build(ALICE).await;
    let v = w.get("/admin/events", ADMIN).await;
    // The line of this very reading was there before it. Lines of one
    // millisecond stand in the order of their classes.
    let newest = v["events"].as_array().unwrap().iter().find(|e| e["event"] == "access").unwrap();
    assert_eq!((&newest["event"], &newest["action"], &newest["scope"], &newest["person"]), (&json!("access"), &json!("audit.read"), &json!("all"), &json!(w.admin)));
    w.get(&format!("/admin/build/{job}/events"), ADMIN).await;
    let v = w.all(&format!("/admin/events?job={job}&event=access"), ADMIN).await;
    assert_eq!((&v[0]["action"], &v[0]["job"]), (&json!("audit.read"), &json!(job)));
    // The owner is told that an administrator looked.
    let seen = w.all(&format!("/build/{job}/events?event=access"), ALICE).await;
    assert!(seen.iter().any(|e| e["action"] == "audit.read" && e.get("person").is_none()), "{seen:#?}");
    // Refused, and that is written too.
    assert_eq!(w.status("/admin/events", ALICE).await, 403);
    let v = w.all(&format!("/admin/events?person={}&result=refused", w.alice), ADMIN).await;
    assert_eq!((v.len(), &v[0]["action"]), (1, &json!("audit.read")));
}

#[tokio::test]
async fn a_question_that_is_not_understood_is_not_answered() {
    let w = logged();
    for bad in [
        "jbo=1", "job=1", "job=../x", "person=me", "person=-1", "event=job.craeted", "event=", "result=bad", "since=yesterday", "since=2h", "until=2026-13-01", "limit=0", "limit=501", "limit=x",
        "foreign=yes", "limit=1&limit=2", "plugin=%1b%5b2J", "since=2020-01-01'--",
    ] {
        let (status, _, body) = w.ask("GET", &format!("/admin/events?{bad}"), ADMIN, String::new()).await;
        assert_eq!(status, 400, "{bad}: {body}");
        assert!(!body.contains("[2J"), "{body}");
    }
    assert_eq!(w.status("/events?person=1", ALICE).await, 400);
    let job = w.build(ALICE).await;
    assert_eq!(w.status(&format!("/build/{job}/events?job={job}"), ALICE).await, 400);
    for good in ["since=2020-01-01T00:00:00%2B02:00", "until=2099-01-01&since=0000-01-01", "person=18446744073709551615", "plugin=doctor", "limit=500"] {
        assert_eq!(w.status(&format!("/admin/events?{good}"), ADMIN).await, 200, "{good}");
    }
}

#[tokio::test]
async fn it_is_read_also_when_it_cannot_be_written_or_is_damaged() {
    // A folder that was written by an earlier run and cannot be opened now.
    let w = world(|dir, conn| {
        let log = Logbook::open(config(dir), conn).unwrap();
        log.stop(&Mutex::new(crate::db::init_db(":memory:").unwrap()));
        drop(log);
        let newest = koval_log::read::files(dir).unwrap().pop().unwrap();
        use std::io::Write as _;
        std::fs::OpenOptions::new().append(true).open(newest).unwrap().write_all(b"not a line\n").unwrap();
        Logbook::open(config(dir), conn).unwrap()
    });
    assert!(!w.log.may_give());
    let v = w.get("/admin/events", ADMIN).await;
    assert_eq!((&v["writable"], &v["damaged"]), (&json!(false), &json!(true)));
    assert!(names(v["events"].as_array().unwrap()).contains(&"server.start"), "{v:#}");
    // The folder is gone.
    std::fs::remove_dir_all(&w.dir).unwrap();
    let (status, _, body) = w.ask("GET", "/admin/events", ADMIN, String::new()).await;
    assert!(status == 500 && !body.contains("koval-events-"), "{body}");
    // A server without a log at all.
    let w = world(|_, _| Logbook::default());
    assert_eq!(w.get("/events", ALICE).await["events"], json!([]));
}

#[tokio::test]
async fn pages_go_on_while_the_log_is_written() {
    let w = logged();
    let mut jobs = Vec::new();
    for _ in 0..12 {
        jobs.push(w.build(ALICE).await);
    }
    // Each page writes a line itself.
    let seen = w.all("/events?limit=1&event=job.created", ALICE).await;
    let ids: Vec<_> = seen.iter().map(|e| e["job"].as_str().unwrap()).collect();
    assert_eq!(ids, jobs.iter().rev().map(String::as_str).collect::<Vec<_>>(), "newest first, none twice, none left out");
    for _ in 0..30 {
        w.log.access(w.alice, Action::JobRead.word(), LogScope::Own, true, Some(&jobs[0]));
    }
    let story = w.all(&format!("/build/{}/events?limit=1", jobs[0]), ALICE).await;
    assert_eq!(story.len(), 32, "31 with the first question, and not the questions after it");
}

#[tokio::test]
async fn wishes_are_not_told_to_the_other_programs_of_a_person() {
    use koval_log::event::{Act, Why};
    let w = logged();
    let by = Entry { by: By::Person(w.alice as u64), ..Entry::default() };
    let act = Act::RightsGrant;
    for event in [Event::ActAsked { act }, Event::ActDenied { act: Some(act), why: Why::NoFactor }, Event::ActRefused { act }, Event::ActDisowned { act, count: 1 }] {
        let name = event.name();
        w.log.record(&by, event);
        assert!(w.all("/events", ALICE).await.iter().all(|e| e["event"] != name));
        assert!(w.all(&format!("/events?event={name}"), ALICE).await.is_empty(), "{name}");
        assert_eq!(w.all(&format!("/admin/events?event={name}"), ADMIN).await.len(), 1);
    }
}

/// A pass of Alice's, bound to `job`, and its number.
fn pass_for(w: &World, job: &str) -> (String, i64) {
    let (conn, now) = (w.conn.lock().unwrap(), crate::clock::unix_now());
    let made = crate::passes::make(&conn, w.alice, PROJECT, "main", "192.0.2.9", now).unwrap();
    let pass = crate::passes::exchange(&conn, &made.code, PROJECT, "main", "192.0.2.9", now).map_err(|e| e.0).unwrap().pass;
    crate::passes::bind(&conn, made.id, Some(job), Some("h")).unwrap();
    (pass, made.id)
}

#[tokio::test]
async fn a_line_that_an_install_pass_made_says_so() {
    let w = logged();
    let (mine, other) = (w.build(ALICE).await, w.build(ALICE).await);
    let (pass, number) = pass_for(&w, &mine);
    for id in [other.as_str(), MISSING] {
        assert_eq!(w.status(&format!("/build/{id}/binary"), &pass).await, 404);
    }
    // An address that names no build at all.
    assert_eq!(w.status("/build/%ff/binary", &pass).await, 400);
    // Another build than its own: nothing in that story, and nothing that Alice did.
    let story = w.all(&format!("/build/{other}/events"), ALICE).await;
    assert_eq!(names(&story), ["job.created", "access"], "{story:#?}");
    assert_eq!(story[1]["action"], "job.read", "her own look");
    let hers = w.all("/events?event=access", ALICE).await;
    assert!(hers.iter().all(|e| e["action"] != "artifact.read"), "{hers:#?}");
    // It is written: refused, by the number of the pass, without the build.
    let refused = w.all("/admin/events?event=access&result=refused", ADMIN).await;
    assert_eq!(refused.len(), 3);
    for e in &refused {
        assert_eq!((&e["action"], &e["grant"], e.get("job"), e.get("person")), (&json!("artifact.read"), &json!(number), None, None), "{e:#}");
    }
    // Its own build, with a result: both lines have the number.
    let file = w.dir.join("result.tar.gz");
    std::fs::write(&file, "result").unwrap();
    crate::db::insert_artifact(&w.conn.lock().unwrap(), &mine, file.to_str().unwrap(), 6, "00").unwrap();
    assert_eq!(w.status(&format!("/build/{mine}/binary"), &pass).await, 200);
    let story = w.all(&format!("/build/{mine}/events"), ALICE).await;
    let by_pass: Vec<_> = story.iter().filter(|e| e["grant"] == number).map(|e| e["event"].as_str().unwrap()).collect();
    assert_eq!(by_pass, ["access", "download"], "{story:#?}");
    assert_eq!(w.status(&format!("/build/{mine}/binary"), ALICE).await, 200);
    let story = w.all(&format!("/build/{mine}/events?event=download"), ALICE).await;
    assert_eq!((story.len(), story[1].get("grant")), (2, None), "she herself");
}

#[tokio::test]
async fn a_pass_that_meets_a_blocked_plugin_is_named_too() {
    let w = logged();
    let job = w.build(ALICE).await;
    let (pass, number) = pass_for(&w, &job);
    let file = w.dir.join("result.tar.gz");
    std::fs::write(&file, "result").unwrap();
    {
        let conn = w.conn.lock().unwrap();
        crate::db::insert_artifact(&conn, &job, file.to_str().unwrap(), 6, "00").unwrap();
        conn.execute(
            "INSERT INTO plugins (digest, id, version, kind, publisher, manifest, signatures, bytes, state, imported_at, changed_at, blocked_at, reason)
             VALUES ('d', 'doctor', '0.1.0', 'scanner', 'p', x'', x'', 1, 'blocked', 0, 0, 1, 'stolen key')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, 'd')", [&job]).unwrap();
    }
    assert_eq!(w.status(&format!("/build/{job}/binary"), &pass).await, 409);
    assert_eq!(w.status(&format!("/build/{job}/binary?accept_blocked=true"), &pass).await, 200);
    let about: Vec<_> = w.all(&format!("/build/{job}/events?event=access"), ALICE).await.into_iter().filter(|e| e["what"] == "accept-blocked").collect();
    assert_eq!(about.len(), 2, "{about:#?}");
    assert!(about.iter().all(|e| e["grant"] == number), "{about:#?}");
    assert_eq!((&about[0]["allowed"], about[0].get("person")), (&json!(false), None), "not her refusal");
    assert_eq!((&about[1]["allowed"], &about[1]["person"]), (&json!(true), &json!(w.alice)));
    assert!(w.all("/events?result=refused", ALICE).await.is_empty());
    // She herself, without a pass.
    assert_eq!(w.status(&format!("/build/{job}/binary"), ALICE).await, 409);
    let hers = w.all("/events?result=refused", ALICE).await;
    assert_eq!((hers.len(), hers[0].get("grant")), (1, None));
}

#[tokio::test]
async fn an_owner_is_told_of_every_look_for_their_build() {
    let w = logged();
    let job = w.build(ALICE).await;
    for uri in [format!("/admin/events?job={job}"), format!("/admin/events?foreign=1&job={}", job.replacen('-', "%2d", 1))] {
        w.get(&uri, ADMIN).await;
    }
    let looks = w.all(&format!("/build/{job}/events?event=access"), ALICE).await;
    let looks: Vec<_> = looks.iter().filter(|e| e["action"] == "audit.read").collect();
    assert_eq!(looks.len(), 2, "{looks:#?}");
    assert!(looks.iter().all(|e| e["scope"] == "all" && e.get("person").is_none()));
    // Asking for it in one's own log is no look at the build.
    w.get(&format!("/events?job={job}"), BOB).await;
    assert!(w.all(&format!("/admin/events?person={}", w.bob), ADMIN).await.iter().all(|e| e.get("job").is_none()));
}

#[tokio::test]
async fn ones_own_log_names_no_things_of_others() {
    use koval_log::event::{Act, Foreign, ForeignKey};
    let w = logged();
    let (hers, his) = (w.build(ALICE).await, w.build(BOB).await);
    // Alice was an administrator when these were written.
    let words = Foreign::default().add(&koval_log::mask::Masker::new(), ForeignKey::Account, "Bob Example");
    for job in [&his, &hers] {
        let by = Entry { by: By::Person(w.alice as u64), job: Uid::parse(job), foreign: words.clone(), ..Entry::default() };
        w.log.record(&by, Event::Access { action: Action::ArtifactRead, scope: LogScope::All, allowed: true, role: None, what: None });
        w.log.record(&by, Event::Download { bytes: Some(5), sha384: None });
    }
    let begun = w.log.begun(w.alice, Act::AccountBlock, w.bob).unwrap();
    assert!(w.log.finish(&crate::acts::by(w.alice), begun, true));
    let all = w.all("/events?foreign=1&limit=3", ALICE).await;
    let text = json!(all).to_string();
    assert!(!text.contains(&his) && !text.contains("target"), "{all:#?}");
    // That she did it stays, and her own builds stay named.
    for (event, with_job, without) in [("download", 1, 1), ("act.begun", 0, 1), ("act.done", 0, 1)] {
        let (named, bare): (Vec<_>, Vec<_>) = all.iter().filter(|e| e["event"] == event).partition(|e| e.get("job").is_some());
        assert_eq!((named.len(), bare.len()), (with_job, without), "{event}: {all:#?}");
        assert!(bare.iter().all(|e| e.get("foreign").is_none()), "{event}: {bare:#?}");
    }
    let made = all.iter().find(|e| e["event"] == "job.created").unwrap();
    assert_eq!((&made["job"], &made["foreign"]["project"]), (&json!(hers), &json!(PROJECT)));
    // A build that is gone reads like one of somebody else.
    w.log.record(&Entry { by: By::Person(w.alice as u64), job: Uid::parse(MISSING), ..Entry::default() }, Event::Download { bytes: Some(5), sha384: None });
    let gone = w.get("/events?limit=1&event=download", ALICE).await;
    assert!(gone["events"][0].get("job").is_none(), "{gone:#}");
}

#[tokio::test]
async fn every_answer_about_the_log_is_kept_by_nobody() {
    let w = logged();
    let job = w.build(ALICE).await;
    let paths = ["/events".into(), "/events?limit=0".into(), format!("/build/{job}/events"), format!("/build/{MISSING}/events"), "/build/x/events".into()];
    for (uri, who) in paths.iter().map(|p: &String| (p.clone(), ALICE)).chain(["/admin/events".into(), format!("/admin/build/{job}/events")].map(|p: String| (p, ADMIN))) {
        let (status, headers, _) = w.ask("GET", &uri, who, String::new()).await;
        assert_eq!(headers.get("cache-control").map(|v| v.to_str().unwrap()), Some("no-store"), "{uri}: {status}");
    }
}

#[tokio::test]
async fn damage_in_the_files_is_told_to_those_who_can_mend_it() {
    let w = logged();
    let job = w.build(ALICE).await;
    let file = koval_log::read::files(&w.dir).unwrap().into_iter().find(|p| p.to_str().unwrap().contains("ordinary")).unwrap();
    use std::io::Write as _;
    std::fs::OpenOptions::new().append(true).open(file).unwrap().write_all(b"not a line\n").unwrap();
    assert_eq!(w.get("/admin/events", ADMIN).await["damaged"], true);
    for uri in ["/events".to_string(), format!("/build/{job}/events")] {
        assert!(w.get(&uri, ALICE).await.get("damaged").is_none(), "{uri}");
    }
}

#[tokio::test]
async fn a_second_page_of_one_person_waits_for_the_first() {
    let w = logged();
    let who = |room, person| Who { room, person, client: String::new(), proven: false };
    let _held = w.signin.events.slot(who(Room::People, w.admin)).await.unwrap();
    let (status, headers, _) = w.ask("GET", "/events", ADMIN, String::new()).await;
    assert_eq!((status, headers["retry-after"].to_str().unwrap(), headers["cache-control"].to_str().unwrap()), (429, "2", "no-store"));
    assert_eq!(w.status("/admin/events", ADMIN).await, 200, "the log of everybody is another room");
    assert_eq!(w.status("/events", ALICE).await, 200);
}

/// The fields people see are fields of the log.
#[test]
fn own_fields_are_fields() {
    assert!(BARE_FIELDS.iter().all(|f| OWN_FIELDS.contains(f)));
    for f in OWN_FIELDS.iter().filter(|f| **f != "foreign_left_out") {
        assert!(koval_log::record::FIELDS.iter().any(|x| x.0 == *f), "{f}");
    }
}
