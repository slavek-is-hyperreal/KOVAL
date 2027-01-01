//! Guard in the real worker and behind the real routes.

use super::*;
use crate::plan_tests::{job, remote, request, seed_cache, send, vm_sandbox, vm_server, Dir, Server};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::{json, Value};
use tower::util::ServiceExt as _;

const MANIFEST_TOML: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const VULNERABLE: (&str, &str) = ("fips204", "0.5.1");
const FIXED: (&str, &str) = ("fips204", "0.5.2");

fn lock(crates: &[(&str, &str)]) -> String {
    let source = "registry+https://github.com/rust-lang/crates.io-index";
    let one = |(n, v): &(&str, &str)| format!("[[package]]\nname = \"{n}\"\nversion = \"{v}\"\nsource = \"{source}\"\n\n");
    format!("version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\n{}", crates.iter().map(one).collect::<String>())
}

/// A project with these crates and this `koval.toml`.
fn project(root: &Path, crates: &[(&str, &str)], toml: &str) -> String {
    remote(root, &[("Cargo.toml", MANIFEST_TOML), ("Cargo.lock", &lock(crates)), ("src/main.rs", "fn main() {}\n"), ("koval.toml", toml)]).0
}

/// A copy of the data with these entries of the test data, `days` old.
fn copy(root: &Path, entries: &[&str], days: i64) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata/db/crates.io");
    let dir = root.join(format!("data-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("crates.io")).unwrap();
    for e in entries {
        std::fs::copy(from.join(format!("{e}.json")), dir.join("crates.io").join(format!("{e}.json"))).unwrap();
    }
    let at = crate::clock::stored(crate::clock::now() - crate::clock::secs(86_400 * days));
    let manifest = json!({ "schema": 1, "fetched_at": format!("{}Z", &at[..19]), "ecosystems": { "crates.io": { "files": entries.len() } } });
    std::fs::write(dir.join(MANIFEST), manifest.to_string()).unwrap();
    dir
}

/// Points `<root>/current` at a copy, as the updater does.
fn publish(root: &Path, copy: &Path) -> PathBuf {
    let (new, current) = (root.join("current.new"), root.join("current"));
    std::os::unix::fs::symlink(copy, &new).unwrap();
    std::fs::rename(&new, &current).unwrap();
    current
}

const KNOWN: &[&str] = &["RUSTSEC-2026-0707", "RUSTSEC-2099-0001"];
const NOT_YET: &[&str] = &["RUSTSEC-2099-0001"];

fn settings(floor: Policy, dir: PathBuf) -> Settings {
    Settings { floor, max_age_days: 3, dir }
}

struct Case {
    dir: Dir,
    server: Server,
    guard: Arc<Guard>,
}

fn case(floor: Policy, entries: &[&str]) -> Case {
    let dir = Dir::new();
    let server = vm_server(&dir.0);
    std::fs::create_dir_all(&server.state.artifacts_dir).unwrap();
    let current = publish(&dir.0, &copy(&dir.0, entries, 0));
    let guard = test_guards::set(&server.state.conn, settings(floor, current));
    Case { dir, server, guard }
}

impl Case {
    /// Runs a job through the worker. There is no VM here, so one that Guard
    /// lets through fails later.
    fn run(&self, url: &str, options: Value) -> (String, String) {
        let mut j = job(url);
        j.options = serde_json::from_value(options).unwrap();
        self.run_job(j)
    }

    fn run_job(&self, j: Job) -> (String, String) {
        let id = j.id.clone();
        let conn = &self.server.state.conn;
        crate::db::insert_job(&conn.lock().unwrap(), &id, self.server.token, &j.project, &j.git_ref, &j.hardware, &crate::clock::now_stored(), &j.job_type, None).unwrap();
        let sandbox = vm_sandbox(&self.dir.0);
        let (job, artifacts, conn_) = (Job { token_id: self.server.token, ..j }, self.server.state.artifacts_dir.clone(), conn.clone());
        // A thread of its own, as in the server: the worker waits for commands.
        std::thread::spawn(move || crate::worker::process_job_with(&conn_, job, &artifacts, move || Ok(sandbox)).map_err(|e| e.to_string())).join().unwrap().unwrap();
        let s = crate::db::get_job_status(&conn.lock().unwrap(), &id).unwrap().unwrap();
        (id, s.error_msg.unwrap_or_default())
    }

    /// The same, and then as if its build had succeeded.
    fn built(&self, url: &str) -> String {
        let (id, _) = self.run(url, json!({}));
        self.server.state.conn.lock().unwrap().execute("UPDATE jobs SET status = 'done', error_msg = NULL, finished_at = ?2 WHERE id = ?1", rusqlite::params![id, crate::clock::now_stored()]).unwrap();
        id
    }

    async fn call(&self, method: &str, path: &str, who: &str, body: Value) -> (StatusCode, Value) {
        let r = Request::builder().method(method).uri(path).header(header::AUTHORIZATION, format!("Bearer {who}")).body(Body::from(body.to_string())).unwrap();
        let r = self.server.app.clone().oneshot(r).await.unwrap();
        let status = r.status();
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 22).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Alice is given every right of an administrator, as a break-glass token has.
    fn alice_may_allow(&self) {
        self.server.state.conn.lock().unwrap().execute("UPDATE tokens SET kind = 'break_glass' WHERE id = ?1", [self.server.token]).unwrap();
    }

    fn tick(&self) -> Vec<alerts::Message> {
        alerts::tick(&self.guard, &self.server.state.conn).unwrap()
    }

    fn alerts(&self) -> Vec<(String, Option<String>)> {
        alerts::list(&self.server.state.conn.lock().unwrap(), Some(self.server.token), false, 100).unwrap().into_iter().map(|a| (a.finding.id, a.closed_why)).collect()
    }
}

fn in_days(n: i64) -> String {
    crate::clock::add_days(crate::clock::today(), n).to_string()
}

fn allow(url: &str, until: String) -> Value {
    json!({ "project": url, "advisory": "RUSTSEC-2026-0707", "component": "fips204", "version": "0.5.1", "reason": "not on our target", "until": until })
}

#[test]
fn a_vulnerable_project_is_refused_and_the_repaired_one_is_not() {
    let c = case(Policy::Deny, KNOWN);
    let (id, error) = c.run(&project(&c.dir.0, &[VULNERABLE], ""), json!({}));
    assert!(error.starts_with("KV-G0001: refused by KOVAL Guard (policy deny): fips204 0.5.1 (RUSTSEC-2026-0707): update it to 0.5.2"), "{error}");
    let conn = c.server.state.conn.lock().unwrap();
    let (report, now) = store::reports(&conn, &id).unwrap().unwrap();
    assert!(report.refused && now.is_none());
    assert_eq!(store::components(&conn, &store::list_of(&conn, &id).unwrap().unwrap()).unwrap().len(), 3);
    drop(conn);
    let (_, error) = c.run(&project(&c.dir.0, &[FIXED], ""), json!({}));
    assert!(!error.contains("KV-G"), "{error}");
}

#[test]
fn the_project_can_only_make_the_policy_stricter() {
    let warn = case(Policy::Warn, KNOWN);
    let of = |c: &Case, toml: &str, options: Value| c.run(&project(&c.dir.0, &[VULNERABLE], toml), options).1;
    assert!(!of(&warn, "", json!({})).contains("KV-G"));
    assert!(of(&warn, "[guard]\npolicy = \"deny\"\n", json!({})).starts_with("KV-G0001"));
    assert!(of(&warn, "", json!({ "guard": { "policy": "deny" } })).starts_with("KV-G0001"));
    let deny = case(Policy::Deny, KNOWN);
    for (toml, options) in [("[guard]\npolicy = \"off\"\n", json!({})), ("", json!({ "guard": { "policy": "off" } }))] {
        assert!(of(&deny, toml, options).starts_with("KV-G0001"), "{toml}");
    }
    // The one that is judged accepts nothing for itself.
    let e = of(&warn, "[guard]\nallow = [\"RUSTSEC-2026-0707\"]\n", json!({}));
    assert!(e.contains("never by a file"), "{e}");
    for bad in ["guard = 1\n", "[guard]\npolicy = 3\n", "[guard]\npolicy = \"none\"\n", "[guard]\nPolicy = \"deny\"\n"] {
        assert!(of(&warn, bad, json!({})).contains("koval.toml"), "{bad}");
    }
}

#[test]
fn a_malicious_package_is_refused_under_warn() {
    let c = case(Policy::Warn, &["MAL-2099-0004"]);
    let (_, error) = c.run(&project(&c.dir.0, &[("evilcrate", "0.1.0")], ""), json!({}));
    assert!(error.starts_with("KV-G0001") && error.contains("MALICIOUS"), "{error}");
}

#[test]
fn old_missing_and_damaged_data_are_said_and_refuse_under_deny() {
    let c = case(Policy::Warn, KNOWN);
    let url = project(&c.dir.0, &[FIXED], "");
    let verdict = |c: &Case, id: &str| store::reports(&c.server.state.conn.lock().unwrap(), id).unwrap().unwrap().0;
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 5));
    c.guard.refresh();
    let (id, _) = c.run(&url, json!({}));
    assert!(verdict(&c, &id).database.stale);
    let deny = json!({ "guard": { "policy": "deny" } });
    let (_, error) = c.run(&url, deny.clone());
    assert!(error.starts_with("KV-G0002") && error.contains("at most 3 days"), "{error}");
    let damaged = copy(&c.dir.0, KNOWN, 0);
    std::fs::remove_file(damaged.join("crates.io/RUSTSEC-2099-0001.json")).unwrap();
    publish(&c.dir.0, &damaged);
    c.guard.refresh();
    let (id, error) = c.run(&url, deny.clone());
    assert_eq!(verdict(&c, &id).database.state, "damaged");
    // No folder of the server in what a user reads.
    assert!(error.starts_with("KV-G0002") && !error.contains("data-"), "{error}");
    std::fs::remove_file(c.dir.0.join("current")).unwrap();
    c.guard.refresh();
    let (id, _) = c.run(&url, json!({}));
    let r = verdict(&c, &id);
    assert_eq!((r.verdict.as_str(), r.database.state.as_str()), ("not_checked", "missing"));
    assert!(c.run(&url, deny).1.starts_with("KV-G0002"));
}

/// The cache answers with yesterday's program, never with yesterday's verdict.
#[tokio::test]
async fn a_cached_result_is_judged_again() {
    let c = case(Policy::Warn, NOT_YET);
    let url = project(&c.dir.0, &[VULNERABLE], "");
    let key = |plan: &Value| plan["cache"]["key"].as_str().unwrap().to_string();
    let (status, plan) = send(&c.server, Some("alice"), request(&url).to_string()).await;
    assert_eq!((status, plan["guard"]["verdict"].as_str()), (StatusCode::OK, Some("none_known")), "{plan}");
    // The policy is no part of the key.
    for policy in ["off", "warn", "deny"] {
        let mut r = request(&url);
        r["guard"] = json!({ "policy": policy });
        assert_eq!(key(&send(&c.server, Some("alice"), r.to_string()).await.1), key(&plan), "{policy}");
    }
    seed_cache(&c.server.state.conn.lock().unwrap(), &c.dir.0, &key(&plan));
    let cc = &c;
    let status_of = |id: String| async move { cc.call("GET", &format!("/build/{id}/status"), "alice", json!({})).await.1 };
    let first = status_of(c.run(&url, json!({})).0).await;
    assert_eq!((first["status"].as_str(), first["guard"]["verdict"].as_str()), (Some("done"), Some("none_known")), "{first}");
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    c.guard.refresh();
    let second = status_of(c.run(&url, json!({})).0).await;
    assert_eq!((second["status"].as_str(), second["guard"]["verdict"].as_str()), (Some("done"), Some("found")), "{second}");
    let refused = status_of(c.run(&url, json!({ "guard": { "policy": "deny" } })).0).await;
    assert_eq!((refused["status"].as_str(), refused["guard"]["refused"].as_bool()), (Some("failed"), Some(true)), "{refused}");
}

#[tokio::test]
async fn a_plan_says_that_the_build_would_be_refused() {
    let c = case(Policy::Deny, KNOWN);
    let url = project(&c.dir.0, &[VULNERABLE], "");
    let (status, plan) = send(&c.server, Some("alice"), request(&url).to_string()).await;
    assert_eq!((status, plan["guard"]["code"].as_str()), (StatusCode::OK, Some("KV-G0001")), "{plan}");
    let n: i64 = c.server.state.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM guard_jobs", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "a plan stores nothing");
    let mut r = request(&url);
    r["guard"] = json!({ "policy": "none" });
    assert_eq!(send(&c.server, Some("alice"), r.to_string()).await.0, StatusCode::BAD_REQUEST);
    r["guard"] = json!({ "unknown": 1 });
    assert_eq!(send(&c.server, Some("alice"), r.to_string()).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn who_may_allow_what_and_for_how_long() {
    let c = case(Policy::Warn, KNOWN);
    let url = project(&c.dir.0, &[VULNERABLE], "[guard]\npolicy = \"deny\"\n");
    let (status, no) = c.call("POST", "/guard/exceptions", "alice", allow(&url, in_days(30))).await;
    assert_eq!((status, no["code"].as_str()), (StatusCode::FORBIDDEN, Some("KV-G0003")), "{no}");
    c.alice_may_allow();
    for (field, value) in [("reason", json!("short")), ("reason", json!("two\nlines of text")), ("until", json!(in_days(91))), ("until", json!(in_days(-1))), ("until", json!("soon")), ("advisory", json!("MAL-2099-0004")), ("advisory", json!("../x")), ("component", json!("")), ("project", json!("file:///etc"))] {
        let mut a = allow(&url, in_days(30));
        a[field] = value.clone();
        assert_eq!(c.call("POST", "/guard/exceptions", "alice", a).await.0, StatusCode::BAD_REQUEST, "{field} {value}");
    }
    let (status, made) = c.call("POST", "/guard/exceptions", "alice", allow(&url, in_days(30))).await;
    assert_eq!((status, made["by_admin"].as_bool()), (StatusCode::CREATED, Some(false)), "{made}");
    let (id, error) = c.run(&url, json!({}));
    assert!(!error.contains("KV-G"), "{error}");
    let report = c.call("GET", &format!("/build/{id}/guard"), "alice", json!({})).await.1;
    assert_eq!((report["guard"]["verdict"].as_str(), report["guard"]["findings"][0]["allowed"]["reason"].as_str()), (Some("allowed"), Some("not on our target")), "{report}");
    // Another binary of the project is another program.
    let mut j = job(&url);
    j.binary = Some("app".into());
    assert!(c.run_job(j).1.starts_with("KV-G0001"));
    // Somebody else sees and ends nothing of it.
    assert_eq!(c.call("GET", "/guard/exceptions", "bob", json!({})).await.1, json!([]));
    let path = format!("/guard/exceptions/{}", made["id"]);
    assert_eq!(c.call("DELETE", &path, "bob", json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(c.call("GET", &format!("/build/{id}/guard"), "bob", json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(c.call("DELETE", &path, "alice", json!({})).await.0, StatusCode::NO_CONTENT);
    assert!(c.run(&url, json!({})).1.starts_with("KV-G0001"));
}

#[tokio::test]
async fn under_the_administrators_deny_a_user_allows_nothing() {
    let c = case(Policy::Deny, KNOWN);
    let url = project(&c.dir.0, &[VULNERABLE], "");
    assert_eq!(c.call("POST", "/guard/exceptions", "alice", allow(&url, in_days(1))).await.0, StatusCode::FORBIDDEN);
    assert_eq!(c.call("POST", "/admin/guard/exceptions", "alice", allow(&url, in_days(1))).await.0, StatusCode::FORBIDDEN);
    let mut r = request(&url);
    let mut a = allow(&url, in_days(1));
    a.as_object_mut().unwrap().remove("project");
    r["guard"] = json!({ "allow": [a] });
    assert_eq!(send(&c.server, Some("alice"), r.to_string()).await.0, StatusCode::FORBIDDEN);
    // One from before the policy was `deny` does not count any more.
    let e = |by_admin| Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin };
    let program = store::program(&url, None, None);
    exceptions::add(&c.server.state.conn.lock().unwrap(), c.server.token, &program, &e(false)).unwrap();
    assert!(c.run(&url, json!({})).1.starts_with("KV-G0001"));
    exceptions::add(&c.server.state.conn.lock().unwrap(), 2, &program, &e(true)).unwrap();
    assert!(!c.run(&url, json!({})).1.contains("KV-G"));
}

#[test]
fn what_was_built_is_compared_with_every_new_copy() {
    let c = case(Policy::Warn, NOT_YET);
    let conn = &c.server.state.conn;
    crate::db::insert_webhook(&conn.lock().unwrap(), c.server.token, "https://hook.invalid/x", &"s".repeat(32), "t").unwrap();
    let old = project(&c.dir.0, &[VULNERABLE], "");
    let id = c.built(&old);
    assert!(c.tick().is_empty() && c.alerts().is_empty());
    // The advisory is published; nobody restarts anything.
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    let sent = c.tick();
    assert_eq!(sent.len(), 1);
    let e: schema::guard::GuardAlertEvent = serde_json::from_value(sent[0].body.clone()).unwrap();
    assert_eq!((e.event.as_str(), e.count, e.alerts[0].finding.id.as_str(), e.alerts[0].builds[0].job.as_str()), ("guard.alert", 1, "RUSTSEC-2026-0707", id.as_str()));
    assert!(e.alerts[0].id.starts_with("GA-") && e.alerts[0].id.len() == 11);
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
    // The build keeps the verdict of its time, and has today's beside it.
    let (then, now) = store::reports(&conn.lock().unwrap(), &id).unwrap().unwrap();
    assert_eq!((then.verdict.as_str(), now.unwrap().0.verdict.as_str()), ("none_known", "found"));
    let mut list = crate::db::get_recent_jobs(&conn.lock().unwrap(), c.server.token, 5).unwrap();
    store::fill(&conn.lock().unwrap(), &mut list);
    assert_eq!(list[0].guard.as_ref().unwrap().verdict, "found");
    // Told once.
    assert!(c.tick().is_empty());
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    assert!(c.tick().is_empty());
    // Without data nothing is over.
    std::fs::remove_file(c.dir.0.join("current")).unwrap();
    assert!(c.tick().is_empty());
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
    // The advisory is taken back.
    publish(&c.dir.0, &copy(&c.dir.0, NOT_YET, 0));
    c.tick();
    assert_eq!(c.alerts()[0].1.as_deref(), Some("advisory_changed"));
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    assert_eq!(c.tick().len(), 1, "open again, told again");
}

#[test]
fn an_alert_ends_with_a_repaired_build_or_an_exception() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    let url = project(&c.dir.0, &[VULNERABLE], "");
    c.built(&url);
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
    let program = store::program(&url, None, None);
    let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin: false };
    let id = exceptions::add(&conn.lock().unwrap(), c.server.token, &program, &e).unwrap();
    c.tick();
    assert_eq!(c.alerts()[0].1.as_deref(), Some("allowed"));
    // Its last day is over: the alert opens by itself.
    conn.lock().unwrap().execute("UPDATE guard_exceptions SET until = '2026-01-01' WHERE id = ?1", [id]).unwrap();
    c.tick();
    assert_eq!(c.alerts()[0].1, None);
    // The same program, repaired: another commit of the same address.
    let repaired = project(&c.dir.0, &[FIXED], "");
    let done = c.built(&repaired);
    let conn_ = conn.lock().unwrap();
    conn_.execute("UPDATE guard_jobs SET project = ?2 WHERE job_id = ?1", rusqlite::params![done, program.project]).unwrap();
    drop(conn_);
    c.tick();
    assert_eq!(c.alerts()[0].1.as_deref(), Some("rebuilt"));
}

/// `koval build` measures the machine each time: free memory and speeds differ.
#[test]
fn the_same_machine_measured_twice_is_one_machine() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    let program = store::program(&project(&c.dir.0, &[VULNERABLE], ""), None, None);
    c.built(&program.project);
    c.tick();
    assert_eq!(c.alerts()[0].1, None);
    let id = c.built(&project(&c.dir.0, &[FIXED], ""));
    let mut hardware = job("x").hardware;
    hardware.memory.available_bytes += 12_345;
    conn.lock().unwrap().execute("UPDATE jobs SET hardware_json = ?2 WHERE id = ?1", rusqlite::params![id, serde_json::to_string(&hardware).unwrap()]).unwrap();
    conn.lock().unwrap().execute("UPDATE guard_jobs SET project = ?2 WHERE job_id = ?1", rusqlite::params![id, program.project]).unwrap();
    c.tick();
    assert_eq!(c.alerts()[0].1.as_deref(), Some("rebuilt"));
}

#[test]
fn off_is_off_also_later() {
    let c = case(Policy::Off, KNOWN);
    let id = c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    assert!(c.tick().is_empty() && c.alerts().is_empty());
    let (then, now) = store::reports(&c.server.state.conn.lock().unwrap(), &id).unwrap().unwrap();
    assert_eq!((then.verdict.as_str(), now), ("not_checked", None));
}

/// It was built: what is learned later is no refusal of it.
#[test]
fn a_package_called_malicious_later_does_not_unmake_the_build() {
    let c = case(Policy::Warn, NOT_YET);
    let id = c.built(&project(&c.dir.0, &[("evilcrate", "0.1.0")], ""));
    publish(&c.dir.0, &copy(&c.dir.0, &["MAL-2099-0004"], 0));
    c.tick();
    assert_eq!(c.alerts(), [("MAL-2099-0004".to_string(), None)]);
    let now = store::reports(&c.server.state.conn.lock().unwrap(), &id).unwrap().unwrap().1.unwrap().0;
    assert_eq!((now.verdict.as_str(), now.refused, now.code), ("found", false, None));
}

/// An exception for everybody lasts as long as the account behind it: then the
/// others are refused again and hear of the advisory again.
#[test]
fn an_exception_ends_with_the_account_that_gave_it() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    let url = project(&c.dir.0, &[VULNERABLE], "");
    c.built(&url);
    let program = store::program(&url, None, None);
    let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin: true };
    let bob = 2;
    let holds = || exceptions::for_program(&conn.lock().unwrap(), c.server.token, &program).unwrap().len();
    let why = || exceptions::list(&conn.lock().unwrap(), None).unwrap().into_iter().map(|e| (e.active, e.ended_why, e.given_by)).collect::<Vec<_>>();
    // A break-glass token ends by itself.
    exceptions::add(&conn.lock().unwrap(), bob, &program, &e).unwrap();
    c.tick();
    assert_eq!((holds(), c.alerts()), (1, vec![]));
    let end = |at: &str| conn.lock().unwrap().execute("UPDATE tokens SET expires_at = ?1 WHERE id = 2", [at]).unwrap();
    end("2026-01-01T00:00:00+00:00");
    assert_eq!((holds(), why()), (0, vec![(false, Some("token_over".into()), Some("2 Bob".into()))]));
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
    // Over is over, also when the end of the token moves (only a clock does that);
    // a new one holds.
    end("9999-01-01T00:00:00+00:00");
    c.tick();
    assert_eq!((holds(), c.alerts()[0].1.as_deref()), (0, None));
    let id = exceptions::add(&conn.lock().unwrap(), bob, &program, &e).unwrap();
    c.tick();
    assert_eq!(c.alerts()[0].1.as_deref(), Some("allowed"));
    // The account is blocked.
    crate::db::revoke_in(&conn.lock().unwrap(), bob).unwrap();
    assert_eq!((holds(), why()[0].1.as_deref()), (0, Some(exceptions::ACCOUNT_BLOCKED)));
    c.tick();
    assert_eq!(c.alerts()[0].1, None);
    // And stays over when it is given back.
    conn.lock().unwrap().execute("UPDATE tokens SET is_active = 1", []).unwrap();
    assert_eq!(holds(), 0);
    assert!(!exceptions::end(&conn.lock().unwrap(), id, bob, false).unwrap());
}

/// Not compared is not "over": an alert ends only when somebody looked.
#[test]
fn an_alert_stays_open_while_its_part_is_not_compared() {
    let c = case(Policy::Warn, KNOWN);
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let open = [("RUSTSEC-2026-0707".to_string(), None)];
    assert_eq!(c.alerts(), open);
    // A copy without the crates of Rust.
    let other = copy(&c.dir.0, &[], 0);
    std::fs::remove_dir(other.join("crates.io")).unwrap();
    std::fs::create_dir(other.join("GIT")).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata/db/GIT/OSV-2099-7.json"), other.join("GIT/OSV-2099-7.json")).unwrap();
    let manifest = |eco: &str, n: usize| json!({ "schema": 1, "fetched_at": format!("{}Z", &crate::clock::now_stored()[..19]), "ecosystems": { eco: { "files": n } } }).to_string();
    std::fs::write(other.join(MANIFEST), manifest("GIT", 1)).unwrap();
    publish(&c.dir.0, &other);
    c.tick();
    assert_eq!(c.alerts(), open, "the source is missing");
    // The advisory is there and cannot be read.
    let broken = copy(&c.dir.0, &["RUSTSEC-2099-0001", "RUSTSEC-2099-0002", "RUSTSEC-2099-0003", "RUSTSEC-2026-0707"], 0);
    let text = r#"{"id":"RUSTSEC-2026-0707","modified":"2026-12-25T00:00:00Z","aliases":3,"affected":[{"package":{"ecosystem":"crates.io","name":"fips204"},"versions":["0.5.1"]}]}"#;
    std::fs::write(broken.join("crates.io/RUSTSEC-2026-0707.json"), text).unwrap();
    publish(&c.dir.0, &broken);
    assert!(c.tick().is_empty());
    assert_eq!(c.guard.database().as_ref().as_ref().unwrap().unreadable, 1);
    assert_eq!(c.alerts(), open, "its entry cannot be read");
    // Nothing is opened or told a second time.
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    assert!(c.tick().is_empty());
    // A list that cannot be read says nothing either.
    c.server.state.conn.lock().unwrap().execute("UPDATE guard_lists SET components = 'x'", []).unwrap();
    publish(&c.dir.0, &copy(&c.dir.0, NOT_YET, 0));
    c.tick();
    assert_eq!(c.alerts(), open, "its list cannot be read");
}

/// Everybody who may read builds sees how the last update ended: without the
/// folders of the server. The whole text is in the updater's own journal.
#[tokio::test]
async fn a_failed_update_is_told_without_the_folders_of_the_server() {
    let c = case(Policy::Warn, KNOWN);
    let root = c.dir.0.display().to_string();
    let outcome = |code: &str, text: String| json!({ "schema": 1, "tried_at": "2026-12-25T10:00:00Z", "ok": false, "problems": { "crates.io": { "code": code, "text": text } } }).to_string();
    for (code, text, told) in [
        ("disk", format!("{root}/copies/x: No space left on device"), "disk"),
        ("damaged", format!("the new copy cannot be used: {root}/copies/x.part/crates.io: 3 files, the manifest says 4"), "damaged"),
        ("later", format!("{root}: something new"), "later"),
        ("network", "crates.io: crates.io/modified_id.csv: HTTP 503".to_string(), "HTTP 503"),
        ("shrunk", "crates.io: the source lists 3 entries, here are 3366: not taken".to_string(), "3366"),
    ] {
        std::fs::write(c.dir.0.join(update::RESULT), outcome(code, text)).unwrap();
        let (status, answer) = c.call("GET", "/guard/status", "alice", json!({})).await;
        let problems = answer["last_update"]["problems"].to_string();
        assert_eq!((status, answer["last_update"]["ok"].as_bool()), (StatusCode::OK, Some(false)), "{answer}");
        assert!(problems.contains(told) && problems.contains("crates.io") && !problems.contains(&root) && !problems.contains("copies"), "{code}: {problems}");
    }
}

/// `[[fetch]]` brings code into the program: a git source is compared by its
/// commit, an archive is listed as not identified.
#[test]
fn fetched_sources_are_parts_of_the_program() {
    let one = |name: &str, url: &str, digest: String| schema::plan::FetchedSource { name: name.into(), url: url.into(), digest, subdir: None };
    let fetched = [one("foo", "https://github.com/example/libfoo.git", format!("gitCommit:{}", "1".repeat(40))), one("tar", "https://example.org/x.tar.gz", format!("sha256:{}", "a".repeat(64)))];
    let d = Dir::new();
    std::fs::write(d.0.join("Makefile"), "all:\n").unwrap();
    let (backend, _) = crate::backend::select(&d.0, None, None).unwrap();
    let inv = inventory(&job("https://example.org/a"), &Parts { root: &d.0, backend, submodules: &[], fetched: &fetched, commit: "c" });
    let guard = Guard::open(settings(Policy::Deny, Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata/db")));
    let r = guard.check(&inv, Policy::Deny, &[], crate::clock::utc_seconds("2026-12-24T04:00:00").unwrap());
    assert_eq!((r.findings[0].component.as_str(), r.findings[0].id.as_str()), ("[[fetch]] foo", "OSV-2099-7"), "{r:?}");
    assert!(r.not_compared.iter().any(|n| n.component == "[[fetch]] tar" && n.why == "copied_source"), "{:?}", r.not_compared);
}

/// A recipe may be a stranger's: it makes Guard stricter, never softer, and
/// never takes the place of the project's own table.
#[tokio::test]
async fn a_recipe_can_only_make_the_policy_stricter() {
    let c = case(Policy::Warn, KNOWN);
    let plan = |url: String, recipe: &str| {
        let mut r = request(&url);
        r["recipe"] = json!(recipe);
        let s = &c.server;
        async move { send(s, Some("alice"), r.to_string()).await }
    };
    let strict = project(&c.dir.0, &[VULNERABLE], "[guard]\npolicy = \"deny\"\n");
    let open = project(&c.dir.0, &[VULNERABLE], "");
    for soft in ["[guard]\npolicy = \"warn\"\n", "[guard]\n", "[defaults]\nhardware = false\n"] {
        let (status, p) = plan(strict.clone(), soft).await;
        assert_eq!((status, p["guard"]["code"].as_str()), (StatusCode::OK, Some("KV-G0001")), "{soft}: {p}");
        assert!(!p["warnings"].to_string().contains("replaces the project's [guard]"), "{p}");
    }
    let (_, p) = plan(open.clone(), "[guard]\npolicy = \"deny\"\n").await;
    assert_eq!((p["guard"]["policy"].as_str(), p["guard"]["refused"].as_bool()), (Some("deny"), Some(true)), "{p}");
    let (_, error) = c.run(&open, json!({ "recipe": "[guard]\npolicy = \"deny\"\n" }));
    assert!(error.starts_with("KV-G0001"), "{error}");
    for bad in ["[guard]\nallow = [\"RUSTSEC-2026-0707\"]\n", "[guard]\npolicy = \"none\"\n"] {
        let (status, p) = plan(open.clone(), bad).await;
        assert!(status == StatusCode::BAD_REQUEST && p["message"].as_str().unwrap().contains("recipe"), "{bad}: {status} {p}");
    }
}

/// A request over the limit is refused as a request, and leaves no job that
/// waits for ever.
#[tokio::test]
async fn a_build_request_over_the_limit_of_exceptions_leaves_nothing() {
    let c = case(Policy::Warn, KNOWN);
    c.alice_may_allow();
    let url = "https://93.184.216.34/app";
    let program = store::program(url, None, None);
    for i in 0..exceptions::MAX_ACTIVE {
        let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: format!("c{i}"), version: "1.0.0".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin: false };
        exceptions::add(&c.server.state.conn.lock().unwrap(), c.server.token, &program, &e).unwrap();
    }
    let mut a = allow(url, in_days(1));
    a.as_object_mut().unwrap().remove("project");
    let mut r = request(url);
    r["guard"] = json!({ "allow": [a] });
    let (status, body) = c.call("POST", "/build", "alice", r).await;
    let jobs: i64 = c.server.state.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0)).unwrap();
    assert_eq!((status, jobs), (StatusCode::BAD_REQUEST, 0), "{body}");
}

/// The event log says who accepted an advisory.
#[test]
fn the_log_names_who_allowed() {
    let c = case(Policy::Warn, KNOWN);
    let conn = c.server.state.conn.lock().unwrap();
    conn.execute_batch("CREATE TABLE IF NOT EXISTS log_notes (seq INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, job TEXT, person INTEGER, num INTEGER, what TEXT, digest TEXT);").unwrap();
    let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin: false };
    let id = exceptions::add(&conn, 1, &store::program("https://example.org/a", None, None), &e).unwrap();
    exceptions::end(&conn, id, 2, true).unwrap();
    let notes: Vec<(String, Option<i64>)> = conn.prepare("SELECT kind, person FROM log_notes ORDER BY seq").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(notes, [("guard.allowed".to_string(), Some(1)), ("guard.allow_ended".to_string(), Some(2))]);
    drop(conn);
    // A verdict and an alert are about somebody's program: they read it in
    // their own log.
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let conn = c.server.state.conn.lock().unwrap();
    let whose = |kind: &str| conn.query_row("SELECT person FROM log_notes WHERE kind = ?1", [kind], |r| r.get::<_, Option<i64>>(0)).unwrap();
    assert_eq!((whose("guard.verdict"), whose("guard.alert")), (Some(c.server.token), Some(c.server.token)));
}

/// Names in a lock file are chosen by strangers.
#[test]
fn a_hostile_lock_file_neither_breaks_nor_floods() {
    let c = case(Policy::Deny, KNOWN);
    let many: Vec<(String, String)> = (0..3000).map(|i| (format!("x{i}{}", "y".repeat(200)), "not a version".to_string())).collect();
    let mut crates: Vec<(&str, &str)> = many.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    crates.push(VULNERABLE);
    let (id, error) = c.run(&project(&c.dir.0, &crates, ""), json!({}));
    assert!(error.starts_with("KV-G0001"), "{error}");
    let (r, _) = store::reports(&c.server.state.conn.lock().unwrap(), &id).unwrap().unwrap();
    assert_eq!((r.not_compared_count, r.not_compared.len()), (3000, MAX_PARTS));
    let (_, error) = c.run(&project(&c.dir.0, &[("a\\u001b[2J", "1.0.0")], ""), json!({}));
    assert!(error.starts_with("KV-G0002") && !error.contains('\u{1b}'), "{error}");
}

#[test]
fn the_repair_named_is_the_one_that_ends_all_findings() {
    let testdata = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata/lettre");
    let guard = Guard::open(settings(Policy::Deny, testdata));
    let krate = Component { tests_only: false, name: "lettre".into(), version: Some("0.11.23".into()), source: Source::CratesIo };
    let r = guard.check(&Inventory { components: vec![krate], failed: vec![] }, Policy::Deny, &[], crate::clock::utc_seconds("2026-12-25T00:00:00").unwrap());
    assert_eq!(r.findings_count, 11);
    assert!(r.findings.iter().all(|f| f.update_to.as_deref() == Some("0.11.26")), "{:?}", r.findings);
    assert!(refusal(&r).unwrap().contains("and 6 more): update it to 0.11.26 or newer"));
}

/// The advisory still says something: of a version below the one that is used.
fn rewritten(root: &Path) -> PathBuf {
    let dir = copy(root, KNOWN, 0);
    let file = dir.join("crates.io/RUSTSEC-2026-0707.json");
    let text = std::fs::read_to_string(&file).unwrap().replace("\"0.5.2\"", "\"0.0.1\"");
    assert!(text.contains("0.0.1"));
    std::fs::write(&file, text).unwrap();
    dir
}

/// A source that takes a finding back does so before the administrator's eyes,
/// also when the program was only ever refused; others learn no parts.
#[tokio::test]
async fn a_finding_that_the_data_take_back_is_told() {
    let c = case(Policy::Deny, KNOWN);
    c.server.state.conn.lock().unwrap().execute_batch("CREATE TABLE IF NOT EXISTS log_notes (seq INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, job TEXT, person INTEGER, num INTEGER, what TEXT, digest TEXT);").unwrap();
    let url = project(&c.dir.0, &[VULNERABLE], "");
    assert!(c.run(&url, json!({})).1.starts_with("KV-G0001"));
    c.tick();
    let told = || {
        let conn = c.server.state.conn.lock().unwrap();
        let notes: i64 = conn.query_row("SELECT COUNT(*) FROM log_notes WHERE kind = 'guard.taken_back' AND person IS NULL AND what = 'RUSTSEC-2026-0707'", [], |r| r.get(0)).unwrap();
        (notes, known::taken_back(&conn).unwrap().len())
    };
    assert_eq!(told(), (0, 0));
    publish(&c.dir.0, &rewritten(&c.dir.0));
    c.tick();
    assert_eq!(told(), (1, 1));
    let caller = crate::rights::Caller { id: c.server.token, name: String::new(), kind: crate::rights::Kind::BreakGlass, rights: crate::rights::Rights::of_bundle(crate::rolemap::Bundle::Admin), others: false, until: None, pass: None, client: Default::default() };
    let s = crate::routes::guard::status_handler(axum::extract::State(c.server.state.clone()), axum::extract::Extension(caller)).await;
    let s: Value = serde_json::from_slice(&axum::body::to_bytes(s.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!((s["taken_back"][0]["component"].as_str(), s["taken_back"][0]["id"].as_str()), (Some("fips204"), Some("RUSTSEC-2026-0707")), "{s}");
    let (status, s) = c.call("GET", "/guard/status", "alice", Value::Null).await;
    assert_eq!((status, s.get("taken_back")), (StatusCode::OK, None));
    // Told once; and no longer shown when the advisory is itself again.
    publish(&c.dir.0, &rewritten(&c.dir.0));
    c.tick();
    assert_eq!(told(), (1, 1));
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    c.tick();
    assert_eq!(told(), (1, 0));
}

/// A new build that still has the part is no repair, whatever the data say.
#[test]
fn why_an_alert_is_over_follows_the_part() {
    let c = case(Policy::Warn, KNOWN);
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let url: String = c.server.state.conn.lock().unwrap().query_row("SELECT project FROM jobs", [], |r| r.get(0)).unwrap();
    publish(&c.dir.0, &rewritten(&c.dir.0));
    c.built(&url);
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), Some("advisory_changed".to_string()))]);
}

/// A copy without the source of a part says nothing about it, and so takes
/// nothing back.
#[test]
fn without_its_source_nothing_is_taken_back() {
    let c = case(Policy::Deny, KNOWN);
    c.run(&project(&c.dir.0, &[VULNERABLE], ""), json!({}));
    let other = copy(&c.dir.0, NOT_YET, 0);
    std::fs::rename(other.join("crates.io"), other.join("GIT")).unwrap();
    let text = std::fs::read_to_string(other.join(MANIFEST)).unwrap().replace("crates.io", "GIT");
    std::fs::write(other.join(MANIFEST), text).unwrap();
    publish(&c.dir.0, &other);
    c.tick();
    assert!(known::taken_back(&c.server.state.conn.lock().unwrap()).unwrap().is_empty());
    publish(&c.dir.0, &copy(&c.dir.0, NOT_YET, 0));
    c.tick();
    assert_eq!(known::taken_back(&c.server.state.conn.lock().unwrap()).unwrap().len(), 1);
}

/// Under `deny` what could not be decided about a crate refuses, and says why.
#[test]
fn what_cannot_be_read_refuses_under_deny() {
    let c = case(Policy::Deny, KNOWN);
    let (_, error) = c.run(&project(&c.dir.0, &[("somecrate", "1.x")], ""), json!({}));
    assert!(error.starts_with("KV-G0002") && error.contains("a version that cannot be read: somecrate 1.x"), "{error}");
    let odd = copy(&c.dir.0, KNOWN, 0);
    let file = odd.join("crates.io/RUSTSEC-2026-0707.json");
    let text = std::fs::read_to_string(&file).unwrap().replace(r#"{"introduced":"0.0.0-0"},"#, "");
    assert!(!text.contains("introduced"));
    std::fs::write(&file, text).unwrap();
    publish(&c.dir.0, &odd);
    c.guard.refresh();
    let (_, error) = c.run(&project(&c.dir.0, &[VULNERABLE], ""), json!({}));
    assert!(error.starts_with("KV-G0002") && error.contains("cannot be (completely) read"), "{error}");
    // Another crate is not touched by it, and `warn` only says it.
    let (_, error) = c.run(&project(&c.dir.0, &[("itoa", "1.0.11")], ""), json!({}));
    assert!(!error.contains("KV-G"), "{error}");
}

/// A vulnerable crate that only the tests use is told and does not refuse; a
/// malicious one refuses there too, and so does a crate that is also built.
#[test]
fn what_only_tests_use_warns_under_deny() {
    let c = case(Policy::Deny, &["RUSTSEC-2026-0707", "MAL-2099-0004"]);
    let run = |krate: (&str, &str), tables: &str| {
        let lock = lock(&[krate]).replacen("version = \"0.1.0\"\n", &format!("version = \"0.1.0\"\ndependencies = [\n \"{}\",\n]\n", krate.0), 1);
        let url = remote(&c.dir.0, &[("Cargo.toml", &format!("{MANIFEST_TOML}{tables}")), ("Cargo.lock", &lock), ("src/main.rs", "fn main() {}\n")]).0;
        let (id, error) = c.run(&url, json!({}));
        (store::reports(&c.server.state.conn.lock().unwrap(), &id).unwrap().unwrap().0, error)
    };
    let (report, error) = run(VULNERABLE, "[dev-dependencies]\nfips204 = \"0.5\"\n");
    assert!(!error.contains("KV-G"), "{error}");
    assert_eq!((report.verdict.as_str(), report.findings[0].tests_only, report.findings[0].refuses), ("found", true, false));
    let (_, error) = run(VULNERABLE, "[dev-dependencies]\nfips204 = \"0.5\"\n[build-dependencies]\nfips204 = \"0.5\"\n");
    assert!(error.starts_with("KV-G0001"), "{error}");
    // Neither does one whose version cannot be read, unless it may be malicious.
    let (report, error) = run(("fips204", "0.x"), "[dev-dependencies]\nfips204 = \"0.5\"\n");
    assert!(!error.contains("KV-G") && report.not_compared_count > 0, "{error}");
    let (_, error) = run(("fips204", "0.x"), "[dependencies]\nfips204 = \"0.5\"\n");
    assert!(error.starts_with("KV-G0002"), "{error}");
    let (_, error) = run(("evilcrate", "0.x"), "[dev-dependencies]\nevilcrate = \"0.1\"\n");
    assert!(error.starts_with("KV-G0002"), "{error}");
    let (report, error) = run(("evilcrate", "0.1.0"), "[dev-dependencies]\nevilcrate = \"0.1\"\n");
    assert!(error.starts_with("KV-G0001") && report.findings[0].tests_only, "{error}");
}

/// A build or an exception of one person is no work on the builds of others, and
/// the time that everybody may read does not move with it.
#[test]
fn a_change_of_one_program_compares_only_that_one() {
    let c = case(Policy::Warn, NOT_YET);
    let (mine, other) = (project(&c.dir.0, &[VULNERABLE], ""), project(&c.dir.0, &[FIXED], ""));
    let id = c.built(&mine);
    c.tick();
    let at = c.guard.compared_at();
    assert!(at.is_some());
    // A mark that a comparison of this program would replace.
    let conn = &c.server.state.conn;
    conn.lock().unwrap().execute("UPDATE guard_jobs SET now_report = NULL, report = REPLACE(report, '\"none_known\"', '\"found\"') WHERE job_id = ?1", [&id]).unwrap();
    let touched = || -> bool { conn.lock().unwrap().query_row("SELECT now_report IS NOT NULL FROM guard_jobs WHERE job_id = ?1", [&id], |r| r.get(0)).unwrap() };
    c.built(&other);
    c.tick();
    let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin: false };
    let mine = store::program(&mine, None, None);
    // Of another person for the same program: it does not hold here either.
    exceptions::add(&conn.lock().unwrap(), 2, &mine, &e).unwrap();
    c.tick();
    assert!(!touched());
    assert_eq!(c.guard.compared_at(), at);
    exceptions::add(&conn.lock().unwrap(), c.server.token, &mine, &e).unwrap();
    c.tick();
    assert!(touched());
    assert_eq!(c.guard.compared_at(), at);
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    c.tick();
    assert_ne!(c.guard.compared_at(), at);
}

/// What the source takes back goes to the webhooks of administrators, once, and
/// to nobody else.
#[test]
fn administrators_get_a_message_when_a_finding_is_taken_back() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    for (who, url) in [(c.server.token, "https://hook.invalid/alice"), (2, "https://hook.invalid/bob")] {
        crate::db::insert_webhook(&conn.lock().unwrap(), who, url, &"s".repeat(32), "t").unwrap();
    }
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let admin = |yes: bool| conn.lock().unwrap().execute("UPDATE tokens SET kind = ?1 WHERE id = 2", [if yes { "break_glass" } else { "test" }]).unwrap();
    admin(true);
    publish(&c.dir.0, &rewritten(&c.dir.0));
    let sent = c.tick();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].hooks.len(), sent[0].hooks[0].0.as_str()), (1, "https://hook.invalid/bob"));
    let b = &sent[0].body;
    assert_eq!((b["event"].as_str(), b["count"].as_u64(), b["findings"][0]["id"].as_str()), (Some("guard.taken_back"), Some(1), Some("RUSTSEC-2026-0707")), "{b}");
    assert!(c.tick().is_empty());
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    c.tick();
    // Nobody is one: nothing is sent, and it is still shown.
    admin(false);
    publish(&c.dir.0, &rewritten(&c.dir.0));
    assert!(c.tick().is_empty());
    assert_eq!(known::taken_back(&conn.lock().unwrap()).unwrap().len(), 1);
}

/// Old lists go, but never that of the newest build: an alert hangs on it.
#[test]
fn old_lists_are_removed_and_the_newest_builds_stay() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    let url = project(&c.dir.0, &[VULNERABLE], "");
    let (first, failed, newest) = (c.built(&url), c.run(&url, json!({})).0, c.built(&url));
    let other = c.built(&project(&c.dir.0, &[FIXED], ""));
    c.tick();
    let count = |sql: &str| -> i64 { conn.lock().unwrap().query_row(sql, [], |r| r.get(0)).unwrap() };
    let at = |job: &str, days: i64| conn.lock().unwrap().execute("UPDATE jobs SET finished_at = ?2 WHERE id = ?1", [job, &crate::clock::stored(crate::clock::now() - crate::clock::secs(86_400 * days))]).unwrap();
    for (job, days) in [(&first, 400), (&failed, 399), (&newest, 398), (&other, 500)] {
        at(job, days);
    }
    assert_eq!(alerts::clean_up(conn, crate::clock::now()).unwrap(), 2);
    let left = |job: &str| store::reports(&conn.lock().unwrap(), job).unwrap().is_some();
    assert_eq!([&first, &failed, &newest, &other].map(|j| left(j)), [false, false, true, true]);
    assert_eq!(count("SELECT COUNT(*) FROM guard_lists"), 2);
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)], "the alert stays open");
    // A young one stays though it was replaced; a list that nobody has goes.
    let young = c.built(&url);
    c.built(&url);
    at(&young, 10);
    assert_eq!(alerts::clean_up(conn, crate::clock::now()).unwrap(), 1, "only the one from before");
    assert!(left(&young) && !left(&newest));
    conn.lock().unwrap().execute("UPDATE guard_alerts SET closed_at = '2020-01-01T00:00:00+00:00'", []).unwrap();
    alerts::clean_up(conn, crate::clock::now()).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM guard_alerts"), 0);
}

/// `KOVAL_GUARD_MANY=5000`: how long a comparison of so many builds takes, and
/// for how long at a time the database is held.
#[test]
#[ignore = "a measurement"]
fn many_builds() {
    let Some(n) = std::env::var("KOVAL_GUARD_MANY").ok().and_then(|n| n.parse::<usize>().ok()) else { return };
    let c = case(Policy::Warn, NOT_YET);
    let conn = c.server.state.conn.clone();
    let first = c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    let programs = 200;
    {
        let conn = conn.lock().unwrap();
        // 400 parts each, one list for ten builds.
        let list: Vec<Component> = (0..400).map(|i| Component { tests_only: false, name: format!("crate-{i}"), version: Some("1.0.0".into()), source: Source::CratesIo }).collect();
        let columns = |t: &str| -> Vec<String> { conn.prepare(&format!("SELECT name FROM pragma_table_info('{t}')")).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap() };
        let (jobs, guard) = (columns("jobs"), columns("guard_jobs"));
        let copy = |table: &str, all: &[String], change: &[(&str, String)], key: &str| {
            let values: Vec<String> = all.iter().map(|c| change.iter().find(|x| x.0 == c).map_or_else(|| c.clone(), |x| format!("'{}'", x.1))).collect();
            conn.execute(&format!("INSERT INTO {table} ({}) SELECT {} FROM {table} WHERE {key} = '{first}'", all.join(","), values.join(",")), []).unwrap();
        };
        conn.execute_batch("BEGIN").unwrap();
        for i in 0..n {
            let mut parts = list.clone();
            parts[0] = Component { tests_only: false, name: "fips204".into(), version: Some("0.5.1".into()), source: Source::CratesIo };
            parts[1].version = Some(format!("1.0.{}", i / 10));
            let text = serde_json::to_string(&parts).unwrap();
            conn.execute("INSERT OR IGNORE INTO guard_lists (digest, components) VALUES (?1, ?2)", rusqlite::params![format!("list-{}", i / 10), text]).unwrap();
            copy("jobs", &jobs, &[("id", format!("job-{i}"))], "id");
            copy("guard_jobs", &guard, &[("job_id", format!("job-{i}")), ("seq", format!("{}", i + 10)), ("project", format!("https://example.org/p{}", i % programs)), ("list", format!("list-{}", i / 10))], "job_id");
        }
        conn.execute_batch("COMMIT").unwrap();
    }
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let waiting = std::thread::spawn({
        let (conn, done) = (conn.clone(), done.clone());
        move || {
            let mut longest = std::time::Duration::ZERO;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                let start = std::time::Instant::now();
                drop(conn.lock().unwrap());
                longest = longest.max(start.elapsed());
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            longest
        }
    });
    let timed = |what: &str| {
        let start = std::time::Instant::now();
        c.tick();
        println!("MANY {n} builds, {what}: {:?}", start.elapsed());
    };
    timed("the first comparison");
    timed("nothing new");
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    timed("new data");
    c.built(&project(&c.dir.0, &[FIXED], ""));
    timed("one more build of another program");
    conn.lock().unwrap().execute("UPDATE jobs SET finished_at = '2020-01-01T00:00:00+00:00' WHERE id LIKE 'job-%'", []).unwrap();
    let start = std::time::Instant::now();
    println!("MANY removed {} old ones: {:?}", alerts::clean_up(&conn, crate::clock::now()).unwrap(), start.elapsed());
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    println!("MANY the longest wait for the database: {:?}", waiting.join().unwrap());
}

/// Entries of our own about crates of our own.
fn made_up(root: &Path, entries: &[(&str, Value)]) -> PathBuf {
    let dir = copy(root, &[], 0);
    for (id, affected) in entries {
        std::fs::write(dir.join(format!("crates.io/{id}.json")), json!({ "id": id, "affected": affected }).to_string()).unwrap();
    }
    let text = std::fs::read_to_string(dir.join(MANIFEST)).unwrap().replace("\"files\":0", &format!("\"files\":{}", entries.len()));
    std::fs::write(dir.join(MANIFEST), text).unwrap();
    dir
}

fn of_crate(name: &str, events: Value) -> Value {
    json!([{ "package": { "ecosystem": "crates.io", "name": name }, "ranges": [{ "type": "SEMVER", "events": events }] }])
}

fn krate(name: &str, version: &str) -> Component {
    Component { tests_only: false, name: name.into(), version: Some(version.into()), source: Source::CratesIo }
}

/// One crate in very many versions and spellings: every finding is counted, an
/// alert is one for each advisory, and only so many versions are remembered.
#[test]
fn one_crate_in_many_versions_is_one_problem_for_each_advisory() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata/lettre");
    let c = case(Policy::Warn, NOT_YET);
    let guard = Guard::open(settings(Policy::Warn, dir));
    let mut components: Vec<Component> = (0..20_000).map(|i| krate(if i % 2 == 0 { "lettre" } else { "Lettre" }, &format!("0.11.23+{i}"))).collect();
    components.push(krate("lettre", "0.11.24"));
    let whole = guard.check_whole(&Inventory { components, failed: vec![] }, Policy::Warn, &[], crate::clock::utc_seconds("2026-12-25T00:00:00").unwrap());
    assert_eq!((whole.report.findings_count, whole.report.findings.len()), (20_000 * 11 + 5, MAX_FINDINGS));
    assert_eq!(whole.problems.iter().count(), 11);
    let rows: usize = whole.remember.iter().map(|k| k.findings.len()).sum();
    assert_eq!(rows, 11 * problems::MAX_VERSIONS);
    // What one account can bring by builds that did not end well has an end.
    let conn = c.server.state.conn.lock().unwrap();
    let count = || -> usize { conn.query_row("SELECT COUNT(*) FROM guard_known", [], |r| r.get(0)).unwrap() };
    let many: Vec<problems::Known> = (0..40).flat_map(|n| whole.remember.iter().map(move |k| problems::Known { part: Component { name: format!("lettre{n}"), ..k.part.clone() }, findings: k.findings.clone() })).collect();
    known::keep(&conn, &many, Some(1)).unwrap();
    assert_eq!(count(), 5000);
    known::keep(&conn, &whole.remember, Some(2)).unwrap();
    assert_eq!(count(), 5000 + rows, "another account has room of its own");
    known::keep(&conn, &many, None).unwrap();
    assert_eq!(count(), 41 * rows, "a finished build brings all of its own");
}

/// What no build has had for half a year is forgotten; what the newest build has is
/// seen again with all new data, and without new data nothing is forgotten.
#[test]
fn what_no_build_has_any_more_is_forgotten() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let count = || -> i64 { conn.lock().unwrap().query_row("SELECT COUNT(*) FROM guard_known", [], |r| r.get(0)).unwrap() };
    let ago = |days: i64| crate::clock::stored(crate::clock::now() - crate::clock::secs(86_400 * days));
    conn.lock().unwrap().execute("INSERT INTO guard_known (part, advisory, finding, seen_at) SELECT 'x', advisory, finding, ?1 FROM guard_known", [ago(400)]).unwrap();
    conn.lock().unwrap().execute("UPDATE guard_known SET seen_at = ?1 WHERE part <> 'x'", [ago(399)]).unwrap();
    alerts::forget_old(&c.guard, conn).unwrap();
    assert_eq!(count(), 2, "nothing was looked at since");
    let data = copy(&c.dir.0, &["RUSTSEC-2026-0707", "RUSTSEC-2099-0001", "RUSTSEC-2099-0002"], 0);
    publish(&c.dir.0, &data);
    c.tick();
    alerts::forget_old(&c.guard, conn).unwrap();
    assert_eq!(count(), 1);
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
}

/// A clock that was far ahead for a while takes nothing with it: not while the
/// data look old by it, and not by the times that it left behind.
#[test]
fn a_clock_that_was_ahead_forgets_nothing() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let count = || -> i64 { conn.lock().unwrap().query_row("SELECT COUNT(*) FROM guard_known", [], |r| r.get(0)).unwrap() };
    let row = |part: &str, days: i64| {
        let at = crate::clock::stored(crate::clock::now() + crate::clock::secs(86_400 * days));
        conn.lock().unwrap().execute("INSERT INTO guard_known (part, advisory, finding, seen_at) SELECT ?1, advisory, finding, ?2 FROM guard_known LIMIT 1", [part, &at]).unwrap()
    };
    row("ahead", 400);
    alerts::forget_old(&c.guard, conn).unwrap();
    assert_eq!(count(), 2, "one that is seen today and one from the future");
    // By such a clock the data are old, and by old data nothing is forgotten.
    row("old", -400);
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 9));
    c.guard.refresh();
    alerts::forget_old(&c.guard, conn).unwrap();
    assert_eq!(count(), 3);
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    c.guard.refresh();
    alerts::forget_old(&c.guard, conn).unwrap();
    assert_eq!(count(), 2);
}

/// The clock stands days before the date of the data: nothing is over, nothing
/// was taken back, and the comparison is made when the clock is right again.
#[test]
fn data_from_the_future_end_nothing() {
    let c = case(Policy::Warn, KNOWN);
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let open = [("RUSTSEC-2026-0707".to_string(), None)];
    assert_eq!(c.alerts(), open);
    let at = c.guard.compared_at();
    publish(&c.dir.0, &copy(&c.dir.0, NOT_YET, -3));
    assert!(c.tick().is_empty());
    assert_eq!((c.alerts().as_slice(), c.guard.compared_at()), (&open[..], at));
    let conn = &c.server.state.conn;
    assert!(known::taken_back(&conn.lock().unwrap()).unwrap().is_empty());
    let now: Option<String> = conn.lock().unwrap().query_row("SELECT now_report FROM guard_jobs", [], |r| r.get(0)).unwrap();
    assert!(now.is_none_or(|n| !n.contains("not_checked")));
    publish(&c.dir.0, &copy(&c.dir.0, NOT_YET, 0));
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), Some("advisory_changed".to_string()))]);
}

/// An entry that is cut off names nothing, so it may be the one about any crate.
#[test]
fn a_cut_off_entry_ends_no_alert_about_a_part_that_is_there() {
    let c = case(Policy::Warn, KNOWN);
    let url = project(&c.dir.0, &[VULNERABLE], "");
    c.built(&url);
    c.tick();
    let open = [("RUSTSEC-2026-0707".to_string(), None)];
    let cut_off = || {
        let broken = copy(&c.dir.0, &["RUSTSEC-2099-0001", "RUSTSEC-2099-0002", "RUSTSEC-2099-0003", "RUSTSEC-2026-0707"], 0);
        std::fs::write(broken.join("crates.io/RUSTSEC-2026-0707.json"), r#"{"id":"RUSTSEC-2026-0707","affec"#).unwrap();
        broken
    };
    publish(&c.dir.0, &cut_off());
    c.tick();
    assert_eq!(c.alerts(), open);
    let conn = &c.server.state.conn;
    assert!(known::taken_back(&conn.lock().unwrap()).unwrap().is_empty());
    let now = |job: &str| store::reports(&conn.lock().unwrap(), job).unwrap().unwrap();
    let first: String = conn.lock().unwrap().query_row("SELECT id FROM jobs", [], |r| r.get(0)).unwrap();
    assert!(now(&first).1.is_none(), "the verdict stays: {:?}", now(&first).1);
    // A build without the crate ends it all the same: that needs no advisory.
    let conn_ = conn.lock().unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let columns: Vec<String> = conn_.prepare("SELECT name FROM pragma_table_info('jobs') WHERE name <> 'id'").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    let columns = columns.join(",");
    conn_.execute(&format!("INSERT INTO jobs (id, {columns}) SELECT ?1, {columns} FROM jobs"), [&id]).unwrap();
    let whole = c.guard.check_whole(&Inventory { components: vec![krate("itoa", "1.0.11")], failed: vec![] }, Policy::Warn, &[], crate::clock::unix_now());
    let ready = store::Ready::new(&whole.report, &[krate("itoa", "1.0.11")]).unwrap();
    store::put(&conn_, &id, &store::program(&url, None, None), &ready, &whole.remember).unwrap();
    drop(conn_);
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), Some("rebuilt".to_string()))]);
}

/// A build of a program with these parts, judged and finished.
fn finished_with(c: &Case, url: &str, components: &[Component]) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let conn = c.server.state.conn.lock().unwrap();
    let j = job(url);
    crate::db::insert_job(&conn, &id, c.server.token, url, &j.git_ref, &j.hardware, &crate::clock::now_stored(), &j.job_type, None).unwrap();
    conn.execute("UPDATE jobs SET status = 'done', finished_at = ?2 WHERE id = ?1", rusqlite::params![id, crate::clock::now_stored()]).unwrap();
    let whole = c.guard.check_whole(&Inventory { components: components.to_vec(), failed: vec![] }, Policy::Warn, &[], crate::clock::unix_now());
    store::put(&conn, &id, &store::program(url, None, None), &store::Ready::new(&whole.report, components).unwrap(), &whole.remember).unwrap();
    id
}

/// A fork from git in the place of a crate ends what was known about the crate;
/// what was known about a commit stays while the data about its repository are away.
#[test]
fn a_fork_ends_the_alert_about_the_crate_and_lost_data_do_not() {
    let c = case(Policy::Warn, KNOWN);
    let url = "https://example.org/forked";
    let project = |n: char| Component { tests_only: false, name: url.into(), version: None, source: Source::Project { repository: url.into(), commit: n.to_string().repeat(40) } };
    let git = |repository: &str, n: char| Component { source: Source::Git { repository: repository.into(), commit: n.to_string().repeat(40) }, ..krate("fips204", "0.5.1") };
    finished_with(&c, url, &[project('a'), krate("fips204", "0.5.1")]);
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
    finished_with(&c, url, &[project('b'), git("https://github.com/me/fork", '7')]);
    c.tick();
    assert!(c.alerts()[0].1.is_some(), "{:?}", c.alerts());

    // An advisory about the commit itself, and then a copy without its source.
    let repo = "https://github.com/example/libfoo";
    let with_git = made_up(&c.dir.0, &[("T-1", of_crate("other", json!([{ "introduced": "0" }])))]);
    std::fs::create_dir(with_git.join("GIT")).unwrap();
    let entry = json!({ "id": "OSV-1", "affected": [{ "ranges": [{ "type": "GIT", "repo": repo, "events": [{ "introduced": "1".repeat(40) }] }] }] });
    std::fs::write(with_git.join("GIT/OSV-1.json"), entry.to_string()).unwrap();
    let text = std::fs::read_to_string(with_git.join(MANIFEST)).unwrap().replace("\"crates.io\":{\"files\":1}", "\"crates.io\":{\"files\":1},\"GIT\":{\"files\":1}");
    assert!(text.contains("GIT"));
    std::fs::write(with_git.join(MANIFEST), text).unwrap();
    publish(&c.dir.0, &with_git);
    c.guard.refresh();
    let other = "https://example.org/pinned";
    let id = finished_with(&c, other, &[git(repo, '1')]);
    c.tick();
    let of_commit = || c.alerts().into_iter().find(|a| a.0 == "OSV-1");
    assert_eq!(of_commit(), Some(("OSV-1".to_string(), None)));
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    c.tick();
    assert_eq!(of_commit(), Some(("OSV-1".to_string(), None)));
    let conn = c.server.state.conn.lock().unwrap();
    assert!(known::taken_back(&conn).unwrap().iter().all(|t| t.id != "OSV-1"));
    let (then, now) = store::reports(&conn, &id).unwrap().unwrap();
    assert!(now.map_or(then, |n| n.0).findings.iter().any(|f| f.id == "OSV-1"), "the verdict stays");
}

/// A database of the version before, with a build, an alert, a finding that is
/// remembered and an exception: opened twice, all of it is still there.
#[test]
fn a_database_of_the_version_before_is_taken_over() {
    let dir = Dir::new();
    let path = dir.0.join("old.db");
    std::fs::create_dir_all(&dir.0).unwrap();
    let conn = crate::db::init_db(&path).unwrap();
    let who = crate::auth::store_token(&conn, "t", "T", "2026-12-01T00:00:00+00:00", true).unwrap();
    // The tables as they were.
    conn.execute_batch(
        "DROP INDEX idx_guard_known_by; DROP INDEX idx_guard_known_advisory; DROP TABLE guard_count;
         ALTER TABLE guard_jobs DROP COLUMN seq; ALTER TABLE guard_known DROP COLUMN brought_by; ALTER TABLE guard_known DROP COLUMN seen_at; ALTER TABLE guard_exceptions DROP COLUMN over;
         INSERT INTO guard_lists VALUES ('l', '[]');",
    ).unwrap();
    let j = job("https://example.org/p");
    for (id, at) in [("c", "2026-12-01T00:00:00+00:00"), ("a", "2026-12-03T00:00:00+00:00"), ("b", "2026-12-02T00:00:00+00:00")] {
        crate::db::insert_job(&conn, id, who, &j.project, &j.git_ref, &j.hardware, at, &j.job_type, None).unwrap();
        conn.execute("UPDATE jobs SET status = 'done', finished_at = ?2 WHERE id = ?1", [id, at]).unwrap();
        conn.execute("INSERT INTO guard_jobs (job_id, project, list, report, judged_at) VALUES (?1, 'https://example.org/p', 'l', '{}', ?2)", [id, at]).unwrap();
    }
    conn.execute_batch(&format!(
        "INSERT INTO guard_known (part, advisory, finding) VALUES ('{{}}', 'X-1', '{{}}');
         INSERT INTO guard_alerts (owner, id, project, component, finding, builds, opened_at) VALUES ({who}, 'GA-1', 'https://example.org/p', 'x', '{{}}', '[]', 't');
         INSERT INTO guard_exceptions (owner, project, advisory, component, version, reason, until, made_at, by_admin) VALUES ({who}, 'https://example.org/p', 'X-1', 'x', '1', 'r', '{}', 't', 0);", in_days(5))).unwrap();
    drop(conn);
    for _ in 0..2 {
        let conn = crate::db::init_db(&path).unwrap();
        let order: String = conn.query_row("SELECT group_concat(job_id || seq, ' ') FROM (SELECT * FROM guard_jobs ORDER BY seq)", [], |r| r.get(0)).unwrap();
        let next: i64 = conn.query_row("SELECT n FROM guard_count", [], |r| r.get(0)).unwrap();
        assert_eq!((order.as_str(), next), ("c1 b2 a3", 3));
        assert_eq!(alerts::open_count(&conn, who).unwrap(), 1);
        assert!(exceptions::list(&conn, Some(who)).unwrap()[0].active);
        let kept: (i64, i64) = conn.query_row("SELECT COUNT(*), COUNT(brought_by) FROM guard_known", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(kept, (1, 0));
    }
}

/// Which build is the newest follows the order of the builds and not the clock,
/// and one that comes while another goes is seen.
#[test]
fn the_newest_build_is_the_last_one_whatever_the_clock_says() {
    let c = case(Policy::Warn, KNOWN);
    let conn = &c.server.state.conn;
    let build = |krate, id: &str| {
        let mut j = job(&project(&c.dir.0, &[krate], ""));
        j.id = id.into();
        c.run_job(j);
    };
    let set = |sql: &str| conn.lock().unwrap().execute(sql, []).unwrap();
    let (older, newer, third) = ("ffffffff-0000-4000-8000-000000000000", "00000000-0000-4000-8000-000000000000", "00000000-0000-4000-8000-000000000001");
    build(FIXED, older);
    build(VULNERABLE, newer);
    set("UPDATE guard_jobs SET project = 'https://example.org/p'");
    // The clock went back between the two.
    set("UPDATE jobs SET status = 'done', error_msg = NULL, finished_at = CASE WHEN id LIKE 'f%' THEN '2026-12-30T12:00:00+00:00' ELSE '2026-12-29T12:00:00+00:00' END");
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
    // One goes, one comes: the same number of builds, and the same newest end.
    build(FIXED, third);
    set(&format!("DELETE FROM guard_jobs WHERE job_id = '{older}'"));
    set("UPDATE guard_jobs SET project = 'https://example.org/p'");
    set(&format!("UPDATE jobs SET status = 'done', error_msg = NULL, finished_at = '2026-12-29T12:00:00+00:00' WHERE id = '{third}'"));
    set(&format!("UPDATE jobs SET finished_at = '2026-12-30T12:00:00+00:00' WHERE id = '{newer}'"));
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), Some("rebuilt".to_string()))]);
}

/// An error of the database is no answer about a build: it is asked again.
#[test]
fn a_list_that_the_database_did_not_give_is_asked_for_again() {
    let c = case(Policy::Warn, NOT_YET);
    c.built(&project(&c.dir.0, &[VULNERABLE], ""));
    c.tick();
    let conn = &c.server.state.conn;
    publish(&c.dir.0, &copy(&c.dir.0, KNOWN, 0));
    conn.lock().unwrap().execute_batch("ALTER TABLE guard_lists RENAME COLUMN components TO away").unwrap();
    c.tick();
    assert!(c.alerts().is_empty());
    conn.lock().unwrap().execute_batch("ALTER TABLE guard_lists RENAME COLUMN away TO components").unwrap();
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), None)]);
}

/// A last day that is over stays over when the clock goes back.
#[test]
fn an_exception_that_is_over_does_not_come_back_with_the_clock() {
    let c = case(Policy::Warn, KNOWN);
    let url = project(&c.dir.0, &[VULNERABLE], "");
    c.built(&url);
    let conn = &c.server.state.conn;
    let e = Exception { advisory: "RUSTSEC-2026-0707".into(), component: "fips204".into(), version: "0.5.1".into(), reason: "not on our target".into(), until: crate::clock::today(), by_admin: false };
    exceptions::add(&conn.lock().unwrap(), c.server.token, &store::program(&url, None, None), &e).unwrap();
    c.tick();
    assert!(c.alerts().is_empty());
    let until = |day: String| conn.lock().unwrap().execute("UPDATE guard_exceptions SET until = ?1", [day]).unwrap();
    until(in_days(-1));
    c.tick();
    let open = [("RUSTSEC-2026-0707".to_string(), None)];
    assert_eq!(c.alerts(), open);
    // The same as a clock that stands a day or more earlier.
    until(in_days(1));
    c.tick();
    assert_eq!(c.alerts(), open);
    assert!(!exceptions::list(&conn.lock().unwrap(), None).unwrap()[0].active);
    // One given with a token whose time is over: the token's end moves the same way.
    let e = Exception { until: crate::clock::add_days(crate::clock::today(), 30), by_admin: true, ..e };
    exceptions::add(&conn.lock().unwrap(), 2, &store::program(&url, None, None), &e).unwrap();
    let expires = |days: i64| conn.lock().unwrap().execute("UPDATE tokens SET expires_at = ?1 WHERE id = 2", [crate::clock::stored(crate::clock::now() + crate::clock::secs(86_400 * days))]).unwrap();
    expires(1);
    c.tick();
    assert_eq!(c.alerts(), [("RUSTSEC-2026-0707".to_string(), Some("allowed".to_string()))]);
    expires(-1);
    c.tick();
    assert_eq!(c.alerts(), open);
    expires(1);
    c.tick();
    assert_eq!(c.alerts(), open);
}

/// A version is named as the way out only when the data say nothing bad of it.
#[test]
fn the_repair_named_is_not_vulnerable_itself() {
    let root = Dir::new();
    let i = |v: &str| json!({ "introduced": v });
    let f = |v: &str| json!({ "fixed": v });
    let dir = made_up(&root.0, &[
        ("T-1", of_crate("half", json!([i("0"), f("1.0.1")]))),
        ("T-2", of_crate("half", json!([i("0")]))),
        ("T-3", of_crate("branches", json!([i("0"), f("0.3.24"), i("0.4.0"), f("0.4.2")]))),
        ("T-4", of_crate("branches", json!([i("0"), f("0.4.0")]))),
        ("T-5", of_crate("later", json!([i("0"), f("1.1.0")]))),
        ("T-6", of_crate("later", json!([i("1.1.0"), f("1.2.0")]))),
        ("T-7", of_crate("later", json!([i("0"), f("1.2.0")]))),
    ]);
    let guard = Guard::open(settings(Policy::Deny, publish(&root.0, &dir)));
    let of = |name: &str, v: &str| guard.check(&Inventory { components: vec![krate(name, v)], failed: vec![] }, Policy::Deny, &[], crate::clock::unix_now());
    let half = of("half", "1.0.0");
    assert!(half.findings.iter().all(|f| f.update_to.is_none()), "{:?}", half.findings);
    let said = refusal(&half).unwrap();
    assert!(!said.contains("update it") && said.contains("no version is known that repairs all of it; repaired alone: T-1 in 1.0.1"), "{said:?}");
    assert!(refusal(&of("branches", "0.3.0")).unwrap().contains("update it to 0.4.2 or newer"));
    assert!(refusal(&of("later", "1.0.0")).unwrap().contains("update it to 1.2.0 or newer"));
}

/// `KOVAL_GUARD_COPY=<copy>`: the longest lock file that is taken, all of it the
/// crate about which the most is known, through a verdict, the database and a
/// comparison of finished builds.
#[test]
#[ignore = "a measurement; needs a downloaded copy"]
fn the_worst_lock_file() {
    let Some(copy) = std::env::var_os("KOVAL_GUARD_COPY") else { return };
    let c = case(Policy::Warn, NOT_YET);
    let guard = test_guards::set(&c.server.state.conn, settings(Policy::Warn, copy.into()));
    let db = guard.database();
    let db = db.as_ref().as_ref().unwrap();
    let mut names: std::collections::BTreeMap<&str, usize> = Default::default();
    db.all().iter().flat_map(|a| &a.affected).filter(|f| f.ecosystem == "crates.io").for_each(|f| *names.entry(&f.name).or_default() += 1);
    let name = names.iter().max_by_key(|n| n.1).unwrap().0.to_string();
    let memory = || std::fs::read_to_string("/proc/self/status").unwrap().lines().filter(|l| l.starts_with("VmHWM")).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<String>();
    let spelled = |i: usize| name.char_indices().map(|(at, ch)| if i >> at & 1 == 1 { ch.to_ascii_uppercase() } else { ch }).collect::<String>();
    type Make<'a> = &'a dyn Fn(usize) -> Component;
    // Every crate that an entry names, at places where the answer changes.
    let mut spots: std::collections::BTreeMap<&str, std::collections::BTreeSet<String>> = Default::default();
    for f in db.all().iter().flat_map(|a| &a.affected).filter(|f| f.ecosystem == "crates.io") {
        let at = spots.entry(&f.name).or_default();
        at.extend(["0.0.1".to_string(), "0.1.0".to_string(), "1.0.0".to_string()]);
        for e in f.ranges.iter().flat_map(|r| &r.events) {
            if let crate::advisories::database::Event::Introduced(v) | crate::advisories::database::Event::LastAffected(v) = e {
                at.extend((v != "0").then(|| v.clone()));
            }
        }
    }
    let spots: Vec<(&str, Vec<String>)> = spots.into_iter().map(|(n, v)| (n, v.into_iter().collect())).collect();
    let spread = |i: usize| {
        let ((name, versions), turn) = (&spots[i % spots.len()], i / spots.len());
        krate(name, &versions.get(turn).cloned().unwrap_or_else(|| format!("{}+{turn}", versions[turn % versions.len()])))
    };
    let kinds: [(&str, Make); 5] = [
        ("all named crates", &spread),
        ("one version", &|i| krate(&name, &format!("1.0.0+{i}"))),
        ("many versions", &|i| krate(&name, &format!("{}.0.{}", i % 50, i / 50))),
        ("many spellings", &|i| krate(&spelled(i), &format!("{}.0.{}-a", i % 50, i / 50))),
        ("from git", &|i| Component { source: Source::Git { repository: "https://github.com/bytecodealliance/wasmtime".into(), commit: format!("{i:040x}") }, ..krate(&name, &format!("{}.0.{}", i % 50, i / 50)) }),
    ];
    println!("WORST before: {}", memory());
    // The largest file that is read, with as many dependencies as fit, from text to list.
    let text = |n: usize, deps: usize| {
        let mut t = String::from("[[package]]\nname=\"app\"\nversion=\"0.1.0\"\ndependencies=[\"a0\"]\n");
        for i in 0..n {
            let on: Vec<String> = (1..=deps).map(|d| format!("\"a{:x}\"", (i * 31 + d * 977) % n)).collect();
            t += &format!("[[package]]\nname=\"a{i:x}\"\nversion=\"1.0.0\"\nsource=\"sparse+https://index.crates.io/\"\ndependencies=[{}]\n", on.join(","));
        }
        t
    };
    for deps in [0, 10, 300] {
        let (mut low, mut high) = (1, 20_000);
        while low + 1 < high {
            let mid = (low + high) / 2;
            if text(mid, deps).len() < 1 << 20 { low = mid } else { high = mid }
        }
        let root = c.dir.0.join(format!("lock-{deps}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dev-dependencies]\na0 = \"1\"\n").unwrap();
        let start = std::time::Instant::now();
        let mut inv = Inventory::default();
        inv.add_cargo_lock(Ok(Some(text(low, deps))), &root);
        println!("WORST lock file of 1 MiB, {low} packages with {deps} dependencies each: read in {:?}, {} parts, {} only for tests, {:?}", start.elapsed(), inv.components.len(), inv.components.iter().filter(|c| c.tests_only).count(), inv.failed);
    }
    for (what, make) in kinds {
        let components: Vec<Component> = (0..20_000).map(make).collect();
        let start = std::time::Instant::now();
        let whole = guard.check_whole(&Inventory { components: components.clone(), failed: vec![] }, Policy::Warn, &[], db.fetched_unix);
        let checked = start.elapsed();
        let ready = store::Ready::new(&whole.report, &components).unwrap();
        let rows: usize = whole.remember.iter().map(|k| k.findings.len()).sum();
        let id = c.built(&project(&c.dir.0, &[FIXED], ""));
        let start = std::time::Instant::now();
        let conn = c.server.state.conn.lock().unwrap();
        store::put(&conn, &id, &store::program(&format!("https://example.org/{}", what.replace(' ', "-")), None, None), &ready, &whole.remember).unwrap();
        drop(conn);
        println!("WORST {name}, {what}: {} findings, {} problems, {rows} remembered; checked in {checked:?}, database held {:?}, {}", whole.report.findings_count, whole.problems.iter().count(), start.elapsed(), memory());
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let longest = scope.spawn(|| {
                let mut longest = std::time::Duration::ZERO;
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    let start = std::time::Instant::now();
                    drop(c.server.state.conn.lock().unwrap());
                    longest = longest.max(start.elapsed());
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                longest
            });
            let start = std::time::Instant::now();
            alerts::tick(&guard, &c.server.state.conn).unwrap();
            let took = start.elapsed();
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            println!("WORST {what}: finished builds compared in {took:?}, longest wait for the database {:?}, {} alerts, {}", longest.join().unwrap(), c.alerts().len(), memory());
        });
    }
}
