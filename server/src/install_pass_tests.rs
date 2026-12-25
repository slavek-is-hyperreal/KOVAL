//! Pairing codes and install passes (`docs/api.md`): the real routes over
//! TCP, a stand-in identity provider, a stand-in build worker and the real
//! `install.sh`. The attacks are those of the design review of task 2b.

use crate::db;
use crate::oidc_tests::{with, Idp, TestKey};
use crate::queue::JobQueue;
use crate::routes::install::script_tests::{archive, good, program, shells, Machine, Shell};
use crate::routes::AppState;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PROJECT: &str = "https://example.com/acme/tool";
const HARDWARE: &str = r#"{"cpu": {"flags": ["sse2", "lm"], "cache_topology": "", "core_count": 1},
    "memory": {"total_bytes": 1, "available_bytes": 1, "bandwidth_mbs": 1.0},
    "storage": {"io_uring": false, "o_direct": false, "read_speed_mbs": 1.0, "write_speed_mbs": 1.0},
    "gpu": {"devices": []}}"#;

struct Rig {
    state: AppState,
    url: String,
    idp: Idp,
    key: TestKey,
    /// The stand-in worker finishes a job only while this is set.
    working: Arc<AtomicBool>,
    built: Arc<Mutex<Vec<String>>>,
}

struct Answer {
    status: u16,
    body: String,
    headers: reqwest::header::HeaderMap,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

async fn rig() -> Rig {
    let key = TestKey::new("k1", true);
    let idp = Idp::start(&[&key]).await;
    let (queue, mut jobs) = JobQueue::new(50);
    let artifacts = std::env::temp_dir().join(format!("koval_pass_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&artifacts).unwrap();
    let state = AppState {
        conn: Arc::new(Mutex::new(db::init_db(":memory:").unwrap())),
        queue: Arc::new(queue),
        artifacts_dir: artifacts.clone(),
        // The script's `sleep` does nothing here, so it asks very often.
        rate_limit_limit: 100_000,
        auth: crate::auth::AuthSettings { oidc: Arc::new(crate::oidc::OidcVerifier::new(idp.cfg())), signin: Default::default() },
        streams: Default::default(),
        plans: Default::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = crate::router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
    let working = Arc::new(AtomicBool::new(true));
    let built = Arc::new(Mutex::new(Vec::new()));
    let (on, log, conn) = (working.clone(), built.clone(), state.conn.clone());
    tokio::spawn(async move {
        while let Some(job) = jobs.recv().await {
            while !on.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let bytes = archive(&good());
            let file = artifacts.join(format!("{}.tar.gz", job.id));
            std::fs::write(&file, &bytes).unwrap();
            let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            let conn = conn.lock().unwrap();
            db::insert_artifact(&conn, &job.id, &file.to_string_lossy(), bytes.len() as u64, &sha).unwrap();
            db::update_job_status(&conn, &job.id, "done", None, Some(&crate::clock::now_stored()), None).unwrap();
            log.lock().unwrap().push(job.id);
        }
    });
    Rig { state, url, idp, key, working, built }
}

impl Rig {
    /// An access token of a person (`koval-cli`), with these roles.
    fn person(&self, sub: &str, roles: &[&str]) -> String {
        self.key.mint(&with(&with(&self.idp.claims(roles), "sub", json!(sub)), "preferred_username", json!(sub)))
    }

    fn builder(&self) -> String {
        self.person("alice", &["koval-build"])
    }

    async fn call(&self, method: &str, path: &str, bearer: Option<&str>, body: Option<String>) -> Answer {
        let mut r = reqwest::Client::new().request(method.parse().unwrap(), format!("{}{path}", self.url));
        if let Some(t) = bearer {
            r = r.header("authorization", format!("Bearer {t}"));
        }
        if let Some(b) = body {
            r = r.header("content-type", "application/json").body(b);
        }
        let r = r.send().await.unwrap();
        let (status, headers) = (r.status().as_u16(), r.headers().clone());
        Answer { status, headers, body: r.text().await.unwrap() }
    }

    async fn make(&self, bearer: &str, project: &str, git_ref: &str) -> Answer {
        self.call("POST", "/install-codes", Some(bearer), Some(json!({"project": project, "ref": git_ref}).to_string())).await
    }

    async fn code(&self, bearer: &str) -> String {
        let a = self.make(bearer, PROJECT, "main").await;
        assert_eq!(a.status, 201, "{}", a.body);
        a.json()["code"].as_str().unwrap().to_string()
    }

    async fn exchange(&self, code: &str, project: &str, git_ref: &str) -> Answer {
        self.call("POST", "/install-pass", None, Some(json!({"code": code, "project": project, "ref": git_ref}).to_string())).await
    }

    async fn pass(&self, bearer: &str) -> String {
        let code = self.code(bearer).await;
        let a = self.exchange(&code, PROJECT, "main").await;
        assert_eq!(a.status, 200, "{}", a.body);
        a.json()["pass"].as_str().unwrap().to_string()
    }

    async fn build(&self, pass: &str, body: &str) -> Answer {
        self.call("POST", "/forge/install?project=https://example.com/acme/tool&ref=main", Some(pass), Some(body.to_string())).await
    }

    async fn done(&self, job: &str) {
        for _ in 0..200 {
            if self.built.lock().unwrap().iter().any(|j| j == job) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("job {job} was never built");
    }

    fn sql(&self, sql: &str) {
        self.state.conn.lock().unwrap().execute(sql, []).unwrap();
    }

    fn count(&self, sql: &str) -> i64 {
        self.state.conn.lock().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

// ---- making a code ----

#[tokio::test(flavor = "multi_thread")]
async fn a_code_is_made_by_a_person_who_may_build_and_by_nobody_else() {
    let r = rig().await;
    let a = r.make(&r.builder(), PROJECT, "main").await;
    assert_eq!(a.status, 201, "{}", a.body);
    assert_eq!(a.headers["cache-control"], "no-store");
    let v = a.json();
    let code = v["code"].as_str().unwrap();
    let (left, right) = code.split_once('-').unwrap();
    assert!([left, right].iter().all(|h| h.len() == 4 && h.bytes().all(|b| b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(&b))), "{code}");
    assert_eq!(v["expires_in"], 600);
    let command = v["command"].as_str().unwrap();
    assert_eq!(command, format!("curl -fsS '{}/install/https%3A%2F%2Fexample.com%2Facme%2Ftool?ref=main' | sh", r.url));
    assert!(!command.contains(code));
    // nobody else
    let reader = r.person("rita", &["koval-read"]);
    assert_eq!(r.make(&reader, PROJECT, "main").await.status, 403);
    let claims = with(&r.idp.claims(&["koval-build"]), "azp", json!("ci-bot"));
    let service = r.key.mint(&claims);
    assert_eq!(r.make(&service, PROJECT, "main").await.status, 403);
    let glass = "break-glass-secret";
    crate::auth::store_token(&r.state.conn.lock().unwrap(), glass, "break-glass", &crate::clock::now_stored(), true).unwrap();
    assert_eq!(r.make(glass, PROJECT, "main").await.status, 403);
    let pass = r.pass(&r.builder()).await;
    assert_eq!(r.make(&pass, PROJECT, "main").await.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_names_are_refused_when_the_code_is_made() {
    let r = rig().await;
    for (project, git_ref) in [
        ("https://example.com/x';rm -rf ~;'", "main"),
        ("https://example.com/\u{1b}[31mred", "main"),
        ("https://example.com/\u{202e}evil", "main"),
        ("https://example.com/a b", "main"),
        ("file:///etc", "main"),
        (PROJECT, "main; rm"),
        (PROJECT, "-x"),
        (PROJECT, "a\"b"),
    ] {
        let a = r.make(&r.builder(), project, git_ref).await;
        assert_eq!(a.status, 400, "{project:?} {git_ref:?}: {}", a.body);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_code_replaces_the_old_one_and_a_person_has_five_at_most() {
    let r = rig().await;
    let old = r.code(&r.builder()).await;
    let new = r.code(&r.builder()).await;
    assert_eq!(r.exchange(&old, PROJECT, "main").await.status, 403);
    assert_eq!(r.exchange(&new, PROJECT, "main").await.status, 200);
    for n in 0..5 {
        assert_eq!(r.make(&r.builder(), &format!("{PROJECT}{n}"), "main").await.status, 201, "{n}");
    }
    let a = r.make(&r.builder(), &format!("{PROJECT}-more"), "main").await;
    assert_eq!(a.status, 429, "{}", a.body);
    // another person is not counted with them
    assert_eq!(r.make(&r.person("bob", &["koval-build"]), PROJECT, "main").await.status, 201);
}

// ---- the exchange ----

#[tokio::test(flavor = "multi_thread")]
async fn wrong_used_old_and_foreign_codes_get_one_answer() {
    let r = rig().await;
    let used = r.code(&r.builder()).await;
    let ok = r.exchange(&used.to_lowercase().replace('-', " "), PROJECT, "main").await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!((ok.json()["maker"].clone(), ok.headers["cache-control"].to_str().unwrap()), (json!("alice"), "no-store"));
    let old = r.make(&r.builder(), &format!("{PROJECT}-old"), "main").await.json()["code"].as_str().unwrap().to_string();
    r.sql("UPDATE install_grants SET code_expires = code_expires - 601 WHERE used_at IS NULL");
    let other = r.make(&r.builder(), &format!("{PROJECT}-other"), "main").await.json()["code"].as_str().unwrap().to_string();
    let mut answers = Vec::new();
    for (code, project, git_ref) in [
        ("AAAA-AAAA".to_string(), PROJECT.to_string(), "main"),
        (used.clone(), PROJECT.to_string(), "main"),
        (old, format!("{PROJECT}-old"), "main"),
        (other.clone(), PROJECT.to_string(), "main"),
    ] {
        let a = r.exchange(&code, &project, git_ref).await;
        answers.push((a.status, a.body));
    }
    assert!(answers.iter().all(|a| a.0 == 403 && a.1 == answers[0].1), "{answers:?}");
    // each field of its own: ref, letter case, ".git", an escaped slash
    for (project, git_ref) in [(format!("{PROJECT}-other"), "Main"), (format!("{PROJECT}-other.git"), "main"), (format!("{PROJECT}-Other"), "main"), (format!("{PROJECT}-other").replace("acme/", "acme%2F"), "main")] {
        let refused = crate::passes::exchange(&r.state.conn.lock().unwrap(), &other, &project, git_ref, "test", crate::clock::unix_now());
        assert!(matches!(refused, Err((crate::passes::Refused::Code, _))), "{project} {git_ref}");
    }
    // the maker is told why
    // (the reason is written after the answer)
    tokio::time::sleep(Duration::from_millis(200)).await;
    let list = r.call("GET", "/install-codes", Some(&r.builder()), None).await.json();
    let notes: Vec<&str> = list.as_array().unwrap().iter().filter_map(|g| g["note"].as_str()).collect();
    assert!(notes.iter().any(|n| n.contains("used")), "{list}");
    assert!(notes.iter().any(|n| n.contains("another project")), "{list}");
}

#[tokio::test(flavor = "multi_thread")]
async fn of_fifty_exchanges_at_once_exactly_one_gets_a_pass() {
    let r = Arc::new(rig().await);
    let code = r.code(&r.builder()).await;
    let mut many = tokio::task::JoinSet::new();
    for _ in 0..50 {
        let (r, code) = (r.clone(), code.clone());
        many.spawn(async move { r.exchange(&code, PROJECT, "main").await.status });
    }
    let answers = many.join_all().await;
    assert_eq!(answers.iter().filter(|s| **s == 200).count(), 1, "{answers:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn five_wrong_codes_a_minute_per_address_and_no_limit_for_the_server() {
    let r = rig().await;
    let code = r.code(&r.builder()).await;
    for i in 0..5 {
        assert_eq!(r.exchange("AAAA-AAAA", PROJECT, "main").await.status, 403, "{i}");
    }
    let a = r.exchange("AAAA-AAAA", PROJECT, "main").await;
    assert_eq!(a.status, 429);
    assert!(a.headers.contains_key("retry-after"));
    // refused before the code is looked at, also a right one, from this address
    assert_eq!(r.exchange(&code, PROJECT, "main").await.status, 429);
    assert_eq!(r.count("SELECT COUNT(*) FROM install_grants"), 1, "wrong codes leave no rows");
    // Another address is not touched, however many others were wrong.
    let throttle = &r.state.auth.signin.codes;
    let now = std::time::Instant::now();
    for n in 0..10_000u32 {
        let from = std::net::IpAddr::from(std::net::Ipv4Addr::from(0x0b00_0000 + n));
        throttle.wrong(from, now);
    }
    assert!(throttle.allowed("192.0.2.9".parse().unwrap(), now));
    // IPv6 counts by its /64.
    for n in 0..5 {
        throttle.wrong(format!("2001:db8:1:2::{n}").parse().unwrap(), now);
    }
    assert!(!throttle.allowed("2001:db8:1:2:ffff::1".parse().unwrap(), now));
    assert!(throttle.allowed("2001:db8:1:3::1".parse().unwrap(), now));
    assert!(throttle.allowed("2001:db8:1:2::1".parse().unwrap(), now + Duration::from_secs(61)));
}

#[tokio::test(flavor = "multi_thread")]
async fn neither_code_nor_pass_is_in_the_database() {
    let r = rig().await;
    let code = r.code(&r.builder()).await;
    let pass = r.exchange(&code, PROJECT, "main").await.json()["pass"].as_str().unwrap().to_string();
    assert!(pass.starts_with("kip_") && pass.len() >= 68, "{pass}");
    let dump: String = {
        let conn = r.state.conn.lock().unwrap();
        let mut q = conn.prepare("SELECT * FROM install_grants").unwrap();
        let n = q.column_count();
        let rows = q.query_map([], |row| Ok((0..n).map(|i| format!("{:?};", row.get_ref(i).unwrap())).collect::<String>())).unwrap();
        rows.map(|x| x.unwrap()).collect()
    };
    let bare = code.replace('-', "");
    for secret in [&code, &bare, &pass, &pass[4..].to_string()] {
        assert!(!dump.contains(secret.as_str()), "{secret} in {dump}");
    }
}

// ---- what a pass reaches ----

#[tokio::test(flavor = "multi_thread")]
async fn a_pass_makes_one_build_and_reads_only_that_job() {
    let r = rig().await;
    let alice = r.builder();
    let pass = r.pass(&alice).await;
    // checked before the body is read
    assert_eq!(r.build("kip_0000", "not json").await.status, 403);
    assert_eq!(r.call("POST", "/forge/install?project=x&ref=main", Some("wrong"), Some("not json".into())).await.status, 401);
    assert_eq!(r.build(&pass, "not json").await.status, 422);
    // project and ref come from the pass, whatever the request says
    let a = r.call("POST", "/forge/install?project=https://example.com/evil&ref=other&binary=x", Some(&pass), Some(HARDWARE.into())).await;
    assert_eq!(a.status, 200, "{}", a.body);
    let job = a.json()["job_id"].as_str().unwrap().to_string();
    assert_eq!(r.count(&format!("SELECT COUNT(*) FROM jobs WHERE id = '{job}' AND project = '{PROJECT}' AND git_ref = 'main'")), 1);
    // the same request again is the same job; another one is refused
    assert_eq!(r.build(&pass, HARDWARE).await.json()["job_id"], job.as_str());
    assert_eq!(r.build(&pass, &HARDWARE.replace("sse2", "avx2")).await.status, 409);
    assert_eq!(r.count("SELECT COUNT(*) FROM jobs"), 1);
    // the job is the person's
    assert_eq!(r.call("GET", &format!("/build/{job}/status"), Some(&alice), None).await.status, 200);
    r.done(&job).await;
    for path in ["status", "binary"] {
        assert_eq!(r.call("GET", &format!("/build/{job}/{path}"), Some(&pass), None).await.status, 200, "{path}");
    }
    // no bundle without signing keys, but the pass may ask
    assert_eq!(r.call("GET", &format!("/build/{job}/provenance"), Some(&pass), None).await.status, 404);
}

/// A table of every route: a new one that takes a pass fails here.
#[tokio::test(flavor = "multi_thread")]
async fn every_other_route_refuses_a_pass_also_an_administrators() {
    let r = rig().await;
    let boss = r.person("boss", &["koval-admin"]);
    let pass = r.pass(&boss).await;
    // somebody else's job
    let foreign = r.build(&r.pass(&r.builder()).await, HARDWARE).await.json()["job_id"].as_str().unwrap().to_string();
    let j = "00000000-0000-0000-0000-000000000001";
    for (method, path) in [
        ("POST", "/build".to_string()),
        ("POST", "/plan".to_string()),
        ("GET", format!("/build/{j}/log")),
        ("GET", format!("/build/{j}/log/stream")),
        ("POST", format!("/build/{j}/cancel")),
        ("POST", "/webhooks".to_string()),
        ("GET", "/webhooks".to_string()),
        ("DELETE", "/webhooks/1".to_string()),
        ("GET", "/tokens".to_string()),
        ("DELETE", "/tokens/1".to_string()),
        ("POST", "/tokens/1/restore".to_string()),
        ("GET", "/jobs?all=true".to_string()),
        ("GET", "/whoami".to_string()),
        ("POST", "/install-codes".to_string()),
        ("GET", "/install-codes".to_string()),
        ("DELETE", "/install-codes/1".to_string()),
        ("GET", format!("/pgo/profiles/{j}/merged.profdata")),
    ] {
        let a = r.call(method, &path, Some(&pass), Some("{}".into())).await;
        assert!(a.status == 401 || a.status == 403, "{method} {path}: {} {}", a.status, a.body);
    }
    for path in ["status", "binary", "provenance"] {
        let a = r.call("GET", &format!("/build/{foreign}/{path}"), Some(&pass), None).await;
        assert_eq!(a.status, 404, "{path}: {}", a.body);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pass_ends_with_time_with_the_download_with_a_block_and_when_withdrawn() {
    let r = rig().await;
    let alice = r.builder();
    let status = |job: &str| format!("/build/{job}/status");

    // Time. The pass does not depend on the access token: only on its own end.
    let pass = r.pass(&alice).await;
    r.working.store(false, Ordering::SeqCst);
    let job = r.build(&pass, HARDWARE).await.json()["job_id"].as_str().unwrap().to_string();
    r.sql("UPDATE install_grants SET pass_expires = pass_expires - 3000");
    assert_eq!(r.call("GET", &status(&job), Some(&pass), None).await.status, 200, "50 minutes later");
    r.sql("UPDATE install_grants SET pass_expires = pass_expires - 601");
    assert_eq!(r.call("GET", &status(&job), Some(&pass), None).await.status, 403);
    assert_eq!(r.count("SELECT COUNT(*) FROM jobs WHERE status = 'cancelled'"), 0, "the build goes on");
    r.working.store(true, Ordering::SeqCst);
    r.done(&job).await;

    // After the download: a few minutes, for the signature.
    let pass = r.pass(&alice).await;
    let job = r.build(&pass, HARDWARE).await.json()["job_id"].as_str().unwrap().to_string();
    r.done(&job).await;
    assert_eq!(r.call("GET", &format!("/build/{job}/binary"), Some(&pass), None).await.status, 200);
    assert_eq!(r.count("SELECT COUNT(*) FROM install_grants WHERE pass_expires > CAST(strftime('%s','now') AS INTEGER) + 901 AND job_id IS NOT NULL AND pass_hash IS NOT NULL AND ended_at IS NULL AND job_id = (SELECT id FROM jobs ORDER BY rowid DESC LIMIT 1)"), 0);

    // Withdrawn: the pass ends and its waiting job with it.
    r.working.store(false, Ordering::SeqCst);
    let pass = r.pass(&alice).await;
    let _busy = r.build(&pass, HARDWARE).await;
    let pass = r.pass(&alice).await;
    let job = r.build(&pass, HARDWARE).await.json()["job_id"].as_str().unwrap().to_string();
    let list = r.call("GET", "/install-codes", Some(&alice), None).await.json();
    let id = list.as_array().unwrap().iter().find(|g| g["job_id"] == job.as_str()).unwrap()["id"].as_i64().unwrap();
    let bob = r.person("bob", &["koval-build"]);
    assert_eq!(r.call("DELETE", &format!("/install-codes/{id}"), Some(&bob), None).await.status, 404);
    assert_eq!(r.call("DELETE", &format!("/install-codes/{id}"), Some(&alice), None).await.status, 204);
    assert_eq!(r.call("GET", &status(&job), Some(&pass), None).await.status, 403);
    assert_eq!(r.count(&format!("SELECT COUNT(*) FROM jobs WHERE id = '{job}' AND status = 'cancelled'")), 1);

    // Blocked: a code not yet used and a pass in use both stop.
    let pass = r.pass(&alice).await;
    let job = r.build(&pass, HARDWARE).await.json()["job_id"].as_str().unwrap().to_string();
    let code = r.make(&alice, &format!("{PROJECT}-2"), "main").await.json()["code"].as_str().unwrap().to_string();
    {
        let conn = r.state.conn.lock().unwrap();
        let id = db::principal_id_for_test(&conn, "alice");
        db::revoke_token(&conn, id).unwrap();
    }
    assert_eq!(r.exchange(&code, &format!("{PROJECT}-2"), "main").await.status, 403);
    assert_eq!(r.call("GET", &status(&job), Some(&pass), None).await.status, 403);
    r.working.store(true, Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_seen_taken_away_ends_what_the_person_made() {
    let r = rig().await;
    let pass = r.pass(&r.builder()).await;
    let code = r.make(&r.builder(), &format!("{PROJECT}-2"), "main").await.json()["code"].as_str().unwrap().to_string();
    // Alice signs in again, without the build role.
    assert_eq!(r.call("GET", "/whoami", Some(&r.person("alice", &["koval-read"])), None).await.status, 200);
    assert_eq!(r.build(&pass, HARDWARE).await.status, 403);
    assert_eq!(r.exchange(&code, &format!("{PROJECT}-2"), "main").await.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_gets_ten_passes_an_hour() {
    let r = rig().await;
    for n in 0..10 {
        r.pass(&r.builder()).await;
        assert_eq!(r.count("SELECT COUNT(*) FROM install_grants WHERE used_at IS NOT NULL"), n + 1);
    }
    let code = r.code(&r.builder()).await;
    let a = r.exchange(&code, PROJECT, "main").await;
    assert_eq!(a.status, 429, "{}", a.body);
}

/// Killed between the exchange and the build: a new code is made, and the
/// pass that never built anything is ended with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_pass_is_replaced_by_a_new_code() {
    let r = rig().await;
    let lost = r.pass(&r.builder()).await;
    let pass = r.pass(&r.builder()).await;
    assert_eq!(r.build(&lost, HARDWARE).await.status, 403);
    assert_eq!(r.build(&pass, HARDWARE).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_in_the_address_is_refused_without_being_repeated() {
    let r = rig().await;
    let a = r.call("GET", "/install/proj?ref=main&token=s3cretvalue", None, None).await;
    assert_eq!(a.status, 400, "{}", a.body);
    assert!(!a.body.contains("s3cretvalue"), "{}", a.body);
}

// ---- the whole way, with the real install.sh ----

/// `curl ... | sh` on a machine of `shell`, without a terminal.
async fn install(r: &Rig, m: Machine, env: Vec<(String, String)>) -> (Machine, bool, String) {
    let script = r.call("GET", "/install/https%3A%2F%2Fexample.com%2Facme%2Ftool?ref=main", None, None).await;
    assert_eq!(script.status, 200, "{}", script.body);
    let text = script.body;
    tokio::task::spawn_blocking(move || {
        let path = m.root.join("install.sh");
        std::fs::write(&path, text).unwrap();
        let mut command = std::process::Command::new(program("setsid").expect("the test needs setsid"));
        command.arg("-w");
        match m.shell {
            Shell::Busybox => command.arg(program("busybox").unwrap()).arg("sh"),
            _ => command.arg(program("dash").unwrap()),
        };
        let out = command
            .stdin(std::fs::File::open(&path).unwrap())
            .env_clear()
            .env("PATH", m.root.join("bin"))
            .env("HOME", m.root.join("home"))
            .env("TMPDIR", m.root.join("tmp"))
            .env("KOVAL_LANG", "en")
            .envs(env)
            .current_dir(&m.root)
            .output()
            .unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        (m, out.status.success(), said)
    })
    .await
    .unwrap()
}

/// A machine whose curl writes down its arguments, and whatever in the
/// temporary folder holds a pass or the code while it runs.
fn watched(shell: Shell) -> Machine {
    let m = Machine::new(shell);
    let real = program("curl").expect("the test needs curl");
    let grep = program("grep").unwrap();
    m.tool("curl");
    std::fs::remove_file(m.root.join("bin/curl")).unwrap();
    m.script(
        "curl",
        &format!(
            "printf '%s\\n' \"$*\" >> '{root}/argv'\n'{grep}' -rls -e kip_ \"$TMPDIR\" >> '{root}/leak'\nexec '{real}' \"$@\"",
            root = m.root.display(),
            grep = grep.display(),
            real = real.display()
        ),
    );
    m
}

fn read(m: &Machine, name: &str) -> String {
    std::fs::read_to_string(m.root.join(name)).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_installer_installs_with_a_code_and_shows_neither_secret() {
    let r = rig().await;
    for shell in shells().into_iter().filter(|s| *s == Shell::Dash || *s == Shell::Busybox) {
        let code = r.code(&r.builder()).await;
        let (m, ok, said) = install(&r, watched(shell), vec![("KOVAL_INSTALL_CODE".into(), code.to_lowercase())]).await;
        assert!(ok && m.installed("bin/prog"), "{shell:?}: {said}");
        // where the code goes, who made it, and the warning
        for text in [r.url.as_str(), PROJECT, "alice", "that you started yourself"] {
            assert!(said.contains(text), "{shell:?}: {text:?} not said:\n{said}");
        }
        let argv = read(&m, "argv");
        assert!(!argv.is_empty());
        for secret in ["kip_", &code, &code.replace('-', ""), &code.to_lowercase()] {
            assert!(!argv.contains(secret), "{shell:?}: {secret} on a command line:\n{argv}");
            assert!(!said.contains(secret), "{shell:?}: {secret} printed:\n{said}");
        }
        assert_eq!(read(&m, "leak"), "", "{shell:?}: the pass was in a file");
        // the code is spent
        let (m, ok, said) = install(&r, Machine::new(shell), vec![("KOVAL_INSTALL_CODE".into(), code)]).await;
        assert!(!ok && !m.installed("bin/prog") && said.contains("koval install-code"), "{shell:?}: {said}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_or_a_code_the_installer_stops_at_once() {
    let r = rig().await;
    let (m, ok, said) = install(&r, Machine::new(Shell::Dash), vec![]).await;
    assert!(!ok && !m.installed("bin/prog"), "{said}");
    assert!(said.contains("KOVAL_INSTALL_CODE") && said.contains("koval install-code https://example.com/acme/tool --ref main"), "{said}");
    assert_eq!(r.count("SELECT COUNT(*) FROM jobs"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_installer_reads_the_code_from_the_terminal() {
    let r = rig().await;
    let code = r.code(&r.builder()).await;
    let script = r.call("GET", "/install/https%3A%2F%2Fexample.com%2Facme%2Ftool?ref=main", None, None).await.body;
    let m = Machine::new(Shell::Dash);
    m.tool("curl");
    let said = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        std::fs::write(m.root.join("install.sh"), script).unwrap();
        // util-linux `script` gives the shell a terminal of its own.
        let run = format!("{} {root}/install.sh < {root}/install.sh", program("dash").unwrap().display(), root = m.root.display());
        let mut child = std::process::Command::new(program("script").expect("the test needs script(1)"))
            .args(["-q", "-e", "-c", &run, "/dev/null"])
            .env_clear()
            .env("PATH", m.root.join("bin"))
            .env("SHELL", "/bin/sh")
            .env("HOME", m.root.join("home"))
            .env("TMPDIR", m.root.join("tmp"))
            .env("KOVAL_LANG", "en")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        // a wrong code, the right one, Enter to go on, Enter for no sudo
        input.write_all(format!("AAAA-AAAA\n{code}\n\n\n").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success() && m.installed("bin/prog"), "{said}");
        said
    })
    .await
    .unwrap();
    assert!(said.contains("not valid"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_token_in_the_environment_still_works() {
    let r = rig().await;
    for shell in shells() {
        let (m, ok, said) = install(&r, Machine::new(shell), vec![("KOVAL_TOKEN".into(), r.builder())]).await;
        assert!(ok && m.installed("bin/prog"), "{shell:?}: {said}");
    }
}

/// With `wget` only: the code goes in a file, the pass in a header. What can
/// be seen in `ps` with BusyBox is said.
#[tokio::test(flavor = "multi_thread")]
async fn the_installer_installs_with_a_code_and_busybox_wget() {
    let r = rig().await;
    for shell in shells().into_iter().filter(|s| *s == Shell::DashBusyboxTools) {
        let code = r.code(&r.builder()).await;
        let (m, ok, said) = install(&r, Machine::new(shell), vec![("KOVAL_INSTALL_CODE".into(), code)]).await;
        assert!(ok && m.installed("bin/prog"), "{said}");
        assert!(said.contains("other users of this computer"), "{said}");
    }
}
