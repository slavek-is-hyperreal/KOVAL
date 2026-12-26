//! Setting up the key of a computer, over HTTP with tokens of a real (test)
//! provider and real keys.

use crate::oidc_tests::{with, Idp, TestKey};
use crate::queue::JobQueue;
use crate::routes::AppState;
use axum::body::Body;
use axum::http::Request;
use base64::Engine as _;
use koval_provenance::proof::{Act, FactorKey, Person};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tower::ServiceExt as _;

fn me() -> u32 {
    // SAFETY: geteuid has no arguments and cannot fail.
    unsafe { libc::geteuid() }
}

pub(crate) const ADDRESS: &str = "https://koval.example";

pub(crate) struct Net {
    pub idp: Idp,
    pub key: TestKey,
    pub app: axum::Router,
    pub conn: Arc<Mutex<Connection>>,
    pub log: crate::logbook::Logbook,
    pub dir: std::path::PathBuf,
    /// Added to the time since the computer started, in milliseconds.
    pub later: Arc<std::sync::atomic::AtomicI64>,
    _jobs: tokio::sync::mpsc::Receiver<crate::queue::Job>,
}

impl Drop for Net {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

pub(crate) async fn net() -> Net {
    net_started(1000).await
}

/// `started`: how many seconds ago the server was started.
pub(crate) async fn net_started(started: i64) -> Net {
    net_with(started, 1000).await
}

pub(crate) async fn net_with(started: i64, limit: usize) -> Net {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let dir = std::env::temp_dir().join(format!("koval_factors_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let conn = crate::db::init_db(dir.join("koval.db")).unwrap();
    let mut c = crate::logbook::Settings::from_lookup(&|_| None).unwrap().config();
    (c.dir, c.reserve, c.free_floor) = (dir.join("log"), 4096, 0);
    let log = crate::logbook::Logbook::open(c, &conn).unwrap();
    let get = |k: &str| (k == "KOVAL_PUBLIC_URL").then(|| ADDRESS.to_string());
    let (facts, factor_key) = crate::factors::start(&conn, &dir, &idp.issuer, "sub", 8080, &get).unwrap();
    // Started long ago: a fresh start has its own test.
    let later: Arc<std::sync::atomic::AtomicI64> = Default::default();
    let more = later.clone();
    let factors = crate::factors::Service::started_at(facts.address, factor_key, crate::clock::unix_now() - started)
        .with_clock(Arc::new(move || crate::acts::since_boot() + more.load(std::sync::atomic::Ordering::SeqCst)));
    let factors = Arc::new(factors);
    let engine = crate::acts::Engine::with_factors(ADDRESS, factors.clone());
    let conn = Arc::new(Mutex::new(conn));
    let (queue, _jobs) = JobQueue::new(4);
    let state = AppState {
        conn: conn.clone(),
        queue: Arc::new(queue),
        artifacts_dir: dir.clone(),
        rate_limit_limit: limit,
        auth: crate::auth::AuthSettings {
            oidc: Arc::new(crate::oidc::OidcVerifier::new(idp.cfg())),
            signin: Arc::new(crate::signin::SignIn::default().logged(log.clone()).with_acts(Arc::new(engine)).with_factors(factors)),
        },
        streams: Default::default(),
        plans: Default::default(),
    };
    Net { idp, key, app: crate::router(state), conn, log, dir, later, _jobs }
}

impl Net {
    pub fn token(&self, sub: &str, roles: &[&str]) -> String {
        self.key.mint(&with(&with(&self.idp.claims(roles), "sub", json!(sub)), "preferred_username", json!(sub)))
    }

    pub async fn send(&self, method: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
        self.send_from(1, method, path, token, body).await
    }

    /// `from`: the last number of the sender's address.
    pub async fn send_from(&self, from: u8, method: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
        let r = Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}")).header("content-type", "application/json");
        let mut r = r.body(Body::from(body.to_string())).unwrap();
        r.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([192, 0, 2, from], 1))));
        let answer = self.app.clone().oneshot(r).await.unwrap();
        let status = answer.status().as_u16();
        let body = axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// Root's code for this person.
    pub fn code(&self, sub: &str) -> String {
        let said = crate::factors::code_by_root(&self.conn.lock().unwrap(), sub, me()).unwrap();
        said[1].english().trim().to_string()
    }

    pub fn body(&self, sub: &str, key: &FactorKey, code: &str, address: &str, time: i64) -> Value {
        let person = Person { issuer: &self.idp.issuer, subject: sub };
        let proof = key.sign_act(&Act::Enrol { person, name: "laptop" }, address, time).unwrap();
        json!({"code": code, "name": "laptop", "key": base64::engine::general_purpose::STANDARD.encode(key.public_key()), "proof": proof})
    }

    pub async fn add(&self, sub: &str, key: &FactorKey, code: &str) -> (u16, Value) {
        let body = self.body(sub, key, code, ADDRESS, crate::clock::unix_now());
        self.send("POST", "/factors/computers", &self.token(sub, &["koval-admin"]), body).await
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.conn.lock().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

#[tokio::test]
async fn a_computer_is_added_with_a_code_once() {
    let n = net().await;
    let (code, key) = (n.code("anna"), FactorKey::generate().unwrap());
    let anna = n.token("anna", &["koval-admin"]);
    let (status, before) = n.send("GET", "/factors", &anna, Value::Null).await;
    assert_eq!((status, &before["address"], &before["factors"]), (200, &json!(ADDRESS), &json!([])));
    // What a new key signs beside the address.
    assert_eq!(before["person"], json!({"issuer": n.idp.issuer, "subject": "anna"}));
    // As people type it.
    let (status, added) = n.add("anna", &key, &code.to_lowercase().replace('-', " ")).await;
    assert_eq!(status, 201, "{added}");
    let (_, list) = n.send("GET", "/factors", &anna, Value::Null).await;
    let f = &list["factors"][0];
    assert_eq!((&f["id"], &f["kind"], &f["name"], &f["works"]), (&added["id"], &json!("computer"), &json!("laptop"), &json!(true)));
    assert_eq!(f["key"], json!(key.id().to_string()));
    // Used up.
    let (status, no) = n.add("anna", &FactorKey::generate().unwrap(), &code).await;
    assert_eq!((status, no["reason"].as_str()), (403, Some("code")));
    assert_eq!(n.count("SELECT COUNT(*) FROM factors"), 1);
    assert_eq!(n.count("SELECT COUNT(*) FROM log_notes WHERE kind = 'factor.added'"), 1);
}

/// One answer for a wrong code, one that is over, of somebody else, and none.
#[tokio::test]
async fn a_code_is_good_for_one_person() {
    let n = net().await;
    let key = FactorKey::generate().unwrap();
    let none = n.add("anna", &key, "ABCD-EFGH").await;
    assert_eq!((none.0, none.1["reason"].as_str()), (403, Some("code")));
    let annas = n.code("anna");
    n.code("eva");
    assert_eq!(n.add("eva", &key, &annas).await, none, "somebody else's");
    let evas_row = n.count("SELECT typed_by FROM factor_codes WHERE subject = 'anna'");
    assert_eq!(evas_row, crate::db::principal_id_for_test(&n.conn.lock().unwrap(), "eva"), "whoever made it can see who tried");
    // It is still good for whom it was made.
    n.conn.lock().unwrap().execute("UPDATE factor_codes SET until = 0 WHERE subject = 'anna'", []).unwrap();
    assert_eq!(n.add("anna", &key, &annas).await, none, "its time is over");
    // However many wrong ones somebody types in her name.
    let annas = n.code("anna");
    for _ in 0..12 {
        assert_eq!(n.add("anna", &key, "ABCD-EFGH").await, none);
    }
    assert_eq!(n.add("anna", &key, &annas).await.0, 201);
}

/// A computer with a wrong clock, or one that means another server, is told
/// so, and the code stays good.
#[tokio::test]
async fn a_bad_proof_does_not_use_the_code_up() {
    let n = net().await;
    let (key, other) = (FactorKey::generate().unwrap(), FactorKey::generate().unwrap());
    let (code, now) = (n.code("anna"), crate::clock::unix_now());
    let anna = n.token("anna", &["koval-admin"]);
    let mut foreign_key = n.body("anna", &key, &code, ADDRESS, now);
    foreign_key["key"] = n.body("anna", &other, &code, ADDRESS, now)["key"].clone();
    let mut other_name = n.body("anna", &key, &code, ADDRESS, now);
    other_name["name"] = json!("another name");
    for (body, reason) in [
        (n.body("anna", &key, &code, ADDRESS, now - 600), "clock"),
        (n.body("anna", &key, &code, "https://other.example", now), "proof"),
        (n.body("eva", &key, &code, ADDRESS, now), "proof"),
        (foreign_key, "proof"),
        (other_name, "proof"),
    ] {
        let (status, no) = n.send("POST", "/factors/computers", &anna, body).await;
        assert_eq!((status, no["reason"].as_str()), (403, Some(reason)), "{no}");
    }
    assert_eq!(n.add("anna", &key, &code).await.0, 201);
}

#[tokio::test]
async fn who_may_not_add_a_computer() {
    let n = net().await;
    let key = FactorKey::generate().unwrap();
    // A service has no person behind it; the code would be for its number.
    let bot = n.key.mint(&with(&with(&n.idp.claims(&["koval-admin"]), "sub", json!("bot")), "azp", json!("ci-bot")));
    let code = n.code("bot");
    let body = n.body("bot", &key, &code, ADDRESS, crate::clock::unix_now());
    assert_eq!(n.send("POST", "/factors/computers", &bot, body).await.0, 403);
    // The same key twice, also for another person.
    assert_eq!(n.add("anna", &key, &n.code("anna")).await.0, 201);
    let (status, no) = n.add("eva", &key, &n.code("eva")).await;
    assert_eq!((status, no["reason"].as_str()), (409, Some("known_key")));
    assert_eq!(n.count("SELECT COUNT(*) FROM factors"), 1);
    assert_eq!(n.count("SELECT COUNT(*) FROM factor_codes WHERE subject = 'eva' AND used_at IS NULL AND ended_at IS NULL"), 1, "her code is still good");
}

impl Net {
    pub fn lines(&self, event: &str) -> Vec<koval_log::record::Record> {
        self.log.drain(&self.conn);
        let mut all = Vec::new();
        for path in koval_log::read::files(&self.dir.join("log")).unwrap() {
            for line in koval_log::read::Lines::open(&path).unwrap() {
                let text = String::from_utf8(line.unwrap().bytes).unwrap();
                koval_log::schema::strict(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
                all.push(serde_json::from_str::<koval_log::record::Record>(&text).unwrap());
            }
        }
        all.retain(|r| r.event == event);
        all
    }

    pub fn row(&self, sub: &str) -> u64 {
        crate::db::principal_id_for_test(&self.conn.lock().unwrap(), sub) as u64
    }
}

/// Of two requests with one code at the same moment exactly one enrols.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_at_once_with_one_code() {
    let n = net().await;
    // One fewer than a person may have, so that the second one is refused for its code.
    for round in 1..crate::factors::COMPUTERS {
        let code = n.code("anna");
        let (a, b) = (FactorKey::generate().unwrap(), FactorKey::generate().unwrap());
        let (x, y) = tokio::join!(n.add("anna", &a, &code), n.add("anna", &b, &code));
        let mut both = [x.0, y.0];
        both.sort();
        assert_eq!(both, [201, 403], "round {round}");
        assert_eq!(n.count("SELECT COUNT(*) FROM factors"), round);
    }
}

/// Somebody with a code and a stolen sign-in does not enrol in silence.
#[tokio::test]
async fn a_factor_is_told_and_the_first_one_above_all() {
    let n = net().await;
    for want in ["first", "further"] {
        assert_eq!(n.add("anna", &FactorKey::generate().unwrap(), &n.code("anna")).await.0, 201);
        let all = n.lines("factor.added");
        let l = all.last().unwrap();
        assert_eq!((l.class.as_str(), l.what.as_deref(), l.person), ("lasting", Some(want), Some(n.row("anna"))));
        assert!(l.grant.is_some());
    }
}

/// Five wrong tries can be somebody who is signed in as the person: root is
/// told, in the log and with the next code.
#[tokio::test]
async fn wrong_tries_are_told_to_root() {
    let n = net().await;
    let key = FactorKey::generate().unwrap();
    let said = |sub: &str| {
        let all = crate::factors::code_by_root(&n.conn.lock().unwrap(), sub, me()).unwrap();
        let pl = koval_lang::Lang::find("pl").unwrap();
        (all.iter().map(|t| t.english()).collect::<Vec<_>>().join("\n"), all.iter().map(|t| t.show(pl)).collect::<Vec<_>>().join("\n"))
    };
    assert!(!said("anna").0.contains("ATTENTION"));
    for _ in 0..4 {
        n.add("anna", &key, "ABCD-EFGH").await;
    }
    assert!(n.lines("factor.code_tried").is_empty());
    n.add("anna", &key, "ABCD-EFGH").await;
    let tried = n.lines("factor.code_tried");
    assert_eq!((tried.len(), tried[0].class.as_str(), tried[0].person), (1, "lasting", Some(n.row("anna"))));
    let (en, pl) = said("anna");
    assert!(en.contains("ATTENTION") && en.contains("5 wrong"), "{en}");
    assert!(pl.contains("UWAGA") && !pl.contains("ATTENTION"), "{pl}");
    // Said once, for the code it happened to.
    assert!(!said("anna").0.contains("ATTENTION"));

    // Somebody else had the code.
    let annas = n.code("anna");
    n.add("eva", &key, &annas).await;
    let foreign = n.lines("factor.code_foreign");
    assert_eq!((foreign.len(), foreign[0].class.as_str(), foreign[0].person), (1, "lasting", Some(n.row("eva"))));
    let en = said("anna").0;
    assert!(en.contains("ATTENTION") && en.contains(&format!("account {}", n.row("eva"))), "{en}");
    // Refusals are refusals of a factor, not of reading one's own things.
    assert!(n.lines("factor.denied").len() >= 6);
    assert!(n.lines("access").iter().all(|l| l.allowed == Some(true)));
}

/// Right after a start the server cannot know which proofs it took before.
#[tokio::test]
async fn right_after_a_start_a_new_proof_is_asked_for() {
    let n = net_started(0).await;
    let (code, key) = (n.code("anna"), FactorKey::generate().unwrap());
    let (status, no) = n.add("anna", &key, &code).await;
    assert_eq!((status, no["reason"].as_str()), (429, Some("wait")), "{no}");
    let wait = no["wait"].as_i64().unwrap();
    assert!((1..=15).contains(&wait), "{no}");
    let body = n.body("anna", &key, &code, ADDRESS, crate::clock::unix_now() + 11);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(n.send("POST", "/factors/computers", &n.token("anna", &[]), body.clone()).await.0, 403, "no role, no factor");
    assert_eq!(n.send("POST", "/factors/computers", &n.token("anna", &["koval-admin"]), body).await.0, 201);
}

/// While the event log cannot be written nobody gets a factor.
#[tokio::test]
async fn no_line_no_factor() {
    let n = net().await;
    let code = n.code("anna");
    n.log.stop(&n.conn);
    let (status, no) = n.add("anna", &FactorKey::generate().unwrap(), &code).await;
    assert_eq!((status, no["code"].as_str()), (503, Some("KV-L0001")), "{no}");
    assert_eq!(n.count("SELECT COUNT(*) FROM factors"), 0);
    assert_eq!(n.count("SELECT COUNT(*) FROM factor_codes WHERE used_at IS NULL"), 1);
}

#[tokio::test]
async fn a_name_is_one_plain_line() {
    let n = net().await;
    let anna = n.token("anna", &["koval-admin"]);
    let key = FactorKey::generate().unwrap();
    let code = n.code("anna");
    for name in ["", " ", "a\nb", "a\u{202e}b", &"x".repeat(65)] {
        let mut body = n.body("anna", &key, &code, ADDRESS, crate::clock::unix_now());
        body["name"] = json!(name);
        assert_eq!(n.send("POST", "/factors/computers", &anna, body).await.0, 422, "{name:?}");
    }
    assert_eq!(n.add("anna", &key, &code).await.0, 201);
}

/// Whoever has stolen the sign-in and sends all it may, does not keep the
/// person from adding their computer.
#[tokio::test]
async fn a_flood_in_the_name_of_a_person_does_not_stop_them() {
    let n = net_with(1000, 6).await;
    let (code, key, thief) = (n.code("anna"), FactorKey::generate().unwrap(), FactorKey::generate().unwrap());
    let anna = n.token("anna", &["koval-admin"]);
    let mut last = 0;
    for _ in 0..20 {
        n.send_from(66, "GET", "/whoami", &anna, Value::Null).await;
        let body = n.body("anna", &thief, "ABCD-EFGH", ADDRESS, crate::clock::unix_now());
        last = n.send_from(66, "POST", "/factors/computers", &anna, body).await.0;
    }
    assert_eq!(last, 429, "the thief has a limit");
    assert_eq!(n.send_from(7, "GET", "/factors", &anna, Value::Null).await.0, 200);
    let body = n.body("anna", &key, &code, ADDRESS, crate::clock::unix_now());
    assert_eq!(n.send_from(7, "POST", "/factors/computers", &anna, body).await.0, 201);
}

/// A program that people also sign in through cannot take a code they type.
#[tokio::test]
async fn only_koval_adds_a_computer() {
    let n = net().await;
    let (code, key) = (n.code("anna"), FactorKey::generate().unwrap());
    let claims = with(&n.idp.claims(&["koval-admin"]), "sub", json!("anna"));
    let panel = n.key.mint(&with(&claims, "azp", json!("koval-panel")));
    let body = n.body("anna", &key, &code, ADDRESS, crate::clock::unix_now());
    let (status, no) = n.send("POST", "/factors/computers", &panel, body).await;
    assert_eq!((status, no["reason"].as_str()), (403, Some("program")), "{no}");
    assert_eq!(n.add("anna", &key, &code).await.0, 201, "the code is still good");
}

#[tokio::test]
async fn a_person_has_ten_computers_at_most() {
    let n = net().await;
    for _ in 0..crate::factors::COMPUTERS {
        assert_eq!(n.add("anna", &FactorKey::generate().unwrap(), &n.code("anna")).await.0, 201);
    }
    let code = n.code("anna");
    let (status, no) = n.add("anna", &FactorKey::generate().unwrap(), &code).await;
    assert_eq!((status, no["reason"].as_str()), (409, Some("too_many")));
    n.conn.lock().unwrap().execute("UPDATE factors SET removed_at = 1 WHERE id = 1", []).unwrap();
    assert_eq!(n.add("anna", &FactorKey::generate().unwrap(), &code).await.0, 201, "neither did that use the code up");
}
