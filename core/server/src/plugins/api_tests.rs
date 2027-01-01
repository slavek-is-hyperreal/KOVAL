//! The interface of a plugin over the real router: tokens of a real (test)
//! provider, real packages with real consents, the real event log.

use super::*;
use crate::factors_tests::{net, net_with, Net};
use crate::parts_tests::{computer, open, signed};
use axum::body::Body;
use axum::http::{HeaderMap, Request};
use koval_provenance::proof::Level;
use tower::ServiceExt as _;

const TOOLS: &str = r#"[{"name": "make", "version": "4.4"}, {"name": "gcc", "version": "14.2"}]"#;

struct Api {
    n: Net,
    w: World,
}

struct Answer {
    status: u16,
    headers: HeaderMap,
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
    fn same(&self, other: &Answer) -> bool {
        (self.status, &self.headers, &self.text) == (other.status, &other.headers, &other.text)
    }
}

async fn api_with(limit: usize) -> Api {
    DATA.with(|d| *d.borrow_mut() = TOOLS.into());
    let mut n = if limit == 0 { net().await } else { net_with(limit).await };
    let dir = n.dir.join("store-of-plugins");
    std::fs::create_dir(&dir).unwrap();
    let w = world_of(dir, n.conn.clone());
    w.publisher("add_publisher", &pairs()[0].file("koval-project", 1, "active")).unwrap();
    n.app = n.app.clone().layer(axum::Extension(w.store.clone()));
    Api { n, w }
}

async fn api() -> Api {
    api_with(0).await
}

const READ: &[&str] = &["koval-read"];

impl Api {
    /// Imported and authorized with these grants.
    fn on(&self, name: &str, version: &str, grants: Value) -> String {
        self.on_with(name, version, grants, |_| {})
    }

    fn on_with(&self, name: &str, version: &str, grants: Value, change: impl FnOnce(&mut Value)) -> String {
        let (data, digest) = package_with(name, version, &pairs()[0], change);
        self.w.put(&format!("{name}-{version}.kovalplugin"), &data);
        self.w.import(&format!("{name}-{version}.kovalplugin")).unwrap();
        self.consent(&digest, grants);
        digest
    }

    fn consent(&self, digest: &str, grants: Value) {
        self.w.act(PLUGIN, digest, json!({"do": "plugin", "grants": grants})).unwrap();
    }

    async fn ask(&self, method: &str, path: &str, token: &str) -> Answer {
        let r = Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}")).body(Body::empty()).unwrap();
        let (parts, body) = self.n.app.clone().oneshot(r).await.unwrap().into_parts();
        let body = axum::body::to_bytes(body, 16 << 20).await.unwrap();
        Answer { status: parts.status.as_u16(), headers: parts.headers, text: String::from_utf8(body.to_vec()).unwrap() }
    }

    async fn get(&self, path: &str, token: &str) -> Answer {
        self.ask("GET", path, token).await
    }

    /// A finished build of this person that the plugin with `digest` read.
    async fn built(&self, sub: &str, digest: &str) -> String {
        let known = self.n.count(&format!("SELECT COUNT(*) FROM tokens WHERE subject = '{sub}'"));
        if known == 0 {
            assert_eq!(self.get("/whoami", &self.n.token(sub, &["koval-build"])).await.status, 200);
        }
        let id = uuid::Uuid::new_v4().to_string();
        let scan = json!({"file": "prog", "instructions": 9, "outside": 1, "undecodable_reached": 0,
            "violations": [{"address": "0x10", "instruction": "vpaddd ymm3, ymm2, ymm1", "needs": ["avx2"], "function": "f\u{1b}[2J"}]});
        let record = json!({"schema": 1, "swarog": {"scanned_by": {"id": "doctor", "version": "0.1.0", "digest": digest}, "scan": [scan],
            "guarded": [], "unproven": [{"file": "prog", "unguarded": {"avx2": 1}, "unknown": {}}], "unread": {"total": 0, "files": []}}});
        let row = self.n.row(sub) as i64;
        let conn = locked(&self.n.conn);
        conn.execute("INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at) VALUES (?1, ?2, 'https://x.example/p', 'r', '{}', 'done', '')", rusqlite::params![id, row]).unwrap();
        crate::db::set_job_build_metadata(&conn, &id, &record.to_string()).unwrap();
        id
    }

    #[allow(clippy::type_complexity)]
    fn calls(&self) -> Vec<(Option<u64>, Option<String>, Option<String>, Option<String>, Option<String>, Option<bool>)> {
        self.n.lines("access").into_iter().filter(|l| l.action.as_deref() == Some("plugin.action")).map(|l| (l.person, l.plugin, l.what, l.job, l.scope, l.allowed)).collect()
    }
}

fn report() -> Value {
    json!({"doctor.report.read": ["koval-read"]})
}

/// The row of the plan: somebody else's build is not found, and nothing of the
/// plugin is looked at; under /admin it is there for an administrator.
#[tokio::test]
async fn a_result_is_given_to_its_owner_and_to_an_administrator() {
    let a = api().await;
    let digest = a.on("doctor", "0.1.0", report());
    let (ola, eva, ada) = (a.n.token("ola", READ), a.n.token("eva", READ), a.n.token("ada", &["koval-admin"]));
    let job = a.built("ola", &digest).await;
    let (own, admin) = (format!("/plugins/doctor/api/report/{job}"), format!("/admin/plugins/doctor/api/report/{job}"));
    let got = a.get(&own, &ola).await;
    let v = got.json();
    assert_eq!(got.status, 200, "{}", got.text);
    assert_eq!((&v["type"], &v["plugin"], &v["route"], &v["job"]), (&json!("plugin_answer"), &json!({"id": "doctor", "version": "0.1.0", "digest": digest}), &json!("report"), &json!(job)));
    assert_eq!((&v["items"][0]["verdict"], &v["total"], &v["next"], &v["complete"]), (&json!("needs_action"), &json!(1), &Value::Null, &json!(true)));
    let found = a.get(&format!("{own}/findings?filter=needs:avx2"), &ola).await;
    assert_eq!((found.status, &found.json()["items"][0]["address"]), (200, &json!("0x10")), "{}", found.text);
    // Somebody else's, also for an administrator, and one that never was.
    let missing = a.get(&own.replace(&job, &uuid::Uuid::new_v4().to_string()), &eva).await;
    assert_eq!(missing.status, 404);
    for token in [&eva, &ada] {
        // A question that would be refused changes nothing, and neither does
        // a record that would be an error.
        for path in [own.clone(), format!("{own}?sort=nonsense")] {
            assert!(a.get(&path, token).await.same(&missing));
        }
    }
    assert!(a.get("/plugins/doctor/api/report/no-id", &eva).await.same(&missing));
    let run = a.ask("POST", &format!("/plugins/doctor/api/check/{job}"), &eva).await;
    assert_eq!(run.status, 403, "its own action comes first: {}", run.text);
    // Under /admin for whoever may read everybody's builds, and for nobody else.
    assert_eq!(a.get(&admin, &ada).await.json()["items"], v["items"]);
    assert_eq!((a.get(&admin, &ola).await.status, a.get(&admin, &eva).await.status), (403, 403));
    assert_eq!(a.get(&admin.replace(&job, "no-id"), &ada).await.status, 404);
}

#[tokio::test]
async fn without_a_grant_nobody_gets_in() {
    let a = api().await;
    let c = a.on("c", "0.1.0", json!({}));
    let (ola, ada) = (a.n.token("ola", READ), a.n.token("ada", &["koval-admin"]));
    let tools = "/plugins/c/api/tools";
    for token in [&ola, &ada] {
        let no = a.get(tools, token).await;
        assert!(no.status == 403 && no.text.contains("KV-A0003") && no.text.contains("c.tool.read"), "{}", no.text);
        assert_eq!(a.get("/plugins", token).await.json()["plugins"][0]["routes"], json!([]));
    }
    // Given to builders: whoever may less gets nothing, whoever may more does.
    a.consent(&c, json!({"c.tool.read": ["koval-build"]}));
    assert_eq!(a.get(tools, &ola).await.status, 403);
    let (bob, all) = (a.n.token("bob", &["koval-build"]), a.get(tools, &ada).await);
    assert_eq!((a.get(tools, &bob).await.status, all.status), (200, 200));
    assert_eq!(all.json()["items"][0]["name"], "make");
    assert_eq!(a.get("/whoami", &bob).await.json()["plugin_rights"], json!(["c.tool.read"]));
    let listed = a.get("/plugins", &bob).await.json()["plugins"][0]["routes"][0].clone();
    assert_eq!((&listed["id"], &listed["path"], &listed["own"], &listed["all"]), (&json!("tools"), &json!("/plugins/c/api/tools"), &json!(true), &json!(false)));
    // Taken back: with the next request, and the token is the same.
    a.consent(&c, json!({}));
    assert_eq!((a.get(tools, &bob).await.status, a.get(tools, &ada).await.status), (403, 403));
    // A grant of one plugin opens nothing of another.
    a.on("doctor", "0.1.0", report());
    assert_eq!(a.get(tools, &ada).await.status, 403);
}

#[tokio::test]
async fn only_the_version_in_use_answers() {
    let a = api().await;
    let ola = a.n.token("ola", READ);
    let grants = json!({"doctor.report.read": ["koval-read"]});
    let never = a.get("/plugins/nobody/api/report/x", &ola).await;
    assert_eq!(never.status, 404);
    let old = a.on("doctor", "0.1.0", grants.clone());
    let job = a.built("ola", &old).await;
    let path = format!("/plugins/doctor/api/report/{job}");
    assert_eq!(a.get(&path, &ola).await.status, 200);
    // Another version: what the old one said is not passed off as its own.
    let new = a.on("doctor", "0.1.1", grants.clone());
    let other = a.get(&path, &ola).await;
    assert!(other.status == 404 && other.text.contains("0.1.0"), "{}", other.text);
    a.w.act(REMOVE, &new, block()).unwrap();
    assert!(a.get(&path, &ola).await.same(&never), "blocked");
    a.consent(&old, grants.clone());
    assert_eq!(a.get(&path, &ola).await.status, 200, "the old one again");
    acts::disable(&locked(&a.n.conn), &old, ADMIN, NOW).unwrap();
    assert!(a.get(&path, &ola).await.same(&never), "off");
    assert_eq!(a.get("/whoami", &ola).await.json()["plugin_rights"], json!([]));
    a.w.act(REMOVE, &old, json!({"do": "remove"})).unwrap();
    assert!(a.get(&path, &ola).await.same(&never), "removed");
    // Waiting for consent, and with a key that was revoked since.
    a.w.import("doctor-0.1.0.kovalplugin").unwrap();
    assert!(a.get(&path, &ola).await.same(&never), "waiting");
    a.consent(&old, grants);
    assert_eq!(a.get(&path, &ola).await.status, 200);
    // A record that is not the signed one.
    let signed: Vec<u8> = locked(&a.n.conn).query_row("SELECT signatures FROM plugins WHERE digest = ?1", [&old], |r| r.get(0)).unwrap();
    let set = |what: &[u8]| locked(&a.n.conn).execute("UPDATE plugins SET signatures = ?1 WHERE digest = ?2", rusqlite::params![what, old]).unwrap();
    set(b"{}");
    assert!(a.get(&path, &ola).await.same(&never), "not signed");
    set(&signed);
    assert_eq!(a.get(&path, &ola).await.status, 200);
    a.w.publisher("replace_publisher", &pairs()[0].file("koval-project", 2, "revoked")).unwrap();
    assert!(a.get(&path, &ola).await.same(&never), "revoked");
}

#[tokio::test]
async fn a_changed_file_is_not_given_out() {
    let a = api().await;
    let c = a.on("c", "0.1.0", json!({"c.tool.read": ["koval-read"]}));
    let ola = a.n.token("ola", READ);
    assert_eq!(a.get("/plugins/c/api/tools", &ola).await.status, 200);
    let m = acts::readable(&locked(&a.n.conn), &c).unwrap().unwrap();
    let file = a.w.files(&c).join(m.files.iter().position(|f| f.path == "data/tools.json").unwrap().to_string());
    std::fs::write(file, TOOLS.replace("gcc", "gCC")).unwrap();
    let no = a.get("/plugins/c/api/tools", &ola).await;
    assert!(no.status == 404 && !no.text.contains("gCC"), "{}", no.text);
    assert_eq!((a.w.state(&c), a.w.row(&c).is_modified()), (Some(State::Disabled), true));
}

/// What a plugin says is data of a stranger.
#[tokio::test]
async fn an_answer_is_data_and_never_a_page() {
    let a = api().await;
    let hostile = json!({"</script><script>alert(1)</script>": "\u{1b}]0;x\u{7}\u{202e}", "schema": 9, "code": "KV-A0001", "plugin": "koval"});
    let grants = json!({"c.tool.read": ["koval-read"]});
    let ola = a.n.token("ola", READ);
    let says = |version: &str, data: Vec<u8>| {
        DATA.with(|d| *d.borrow_mut() = data);
        a.on("c", version, grants.clone());
    };
    says("0.1.0", hostile.to_string().into_bytes());
    let got = a.get("/plugins/c/api/tools", &ola).await;
    assert_eq!(got.status, 200, "{}", got.text);
    for (name, value) in [("content-type", "application/json"), ("x-content-type-options", "nosniff"), ("cache-control", "no-store")] {
        assert_eq!(got.headers[name], value);
    }
    assert!(got.headers["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    assert!(got.headers.get("set-cookie").is_none() && got.headers.get("location").is_none());
    for raw in ["\u{1b}", "\\u001b", "\u{7}", "\\u0007", "\u{202e}"] {
        assert!(!got.text.contains(raw), "{}", got.text);
    }
    // Its words stand in `value` and take the place of none of KOVAL's.
    let v = got.json();
    assert_eq!((&v["schema"], &v["plugin"]["id"], &v["value"]["schema"]), (&json!(1), &json!("c"), &json!(9)));
    assert!(v.get("code").is_none());
    // No JSON, too deep, too large: an error that names the plugin, and nothing of the data.
    let deep = [vec![b'['; 5000], vec![b']'; 5000]].concat();
    let large = format!("\"{}\"", "SECRET".repeat(300_000)).into_bytes();
    // Good JSON, and too much of it to be read at all.
    let huge = [vec![b'['], vec![b' '; 4 << 20], vec![b']']].concat();
    for (i, data) in [b"<html>SECRET".to_vec(), deep, large, huge].into_iter().enumerate() {
        says(&format!("0.2.{i}"), data);
        let no = a.get("/plugins/c/api/tools", &ola).await;
        assert_eq!((no.status, &no.json()["code"], &no.json()["plugin"]), (502, &json!("KV-X0001"), &json!("c")), "{i}: {}", no.text.chars().take(300).collect::<String>());
        assert!(!no.text.contains("SECRET") && no.text.len() < 500);
    }
}

/// A route of `run` is checked like the others, and then nothing is started.
#[tokio::test]
async fn a_question_to_the_plugin_itself_is_not_answered_yet() {
    let a = api().await;
    let digest = a.on("doctor", "0.1.0", json!({"doctor.check.run": ["koval-read"]}));
    let (ola, eva) = (a.n.token("ola", READ), a.n.token("eva", READ));
    let job = a.built("ola", &digest).await;
    let path = format!("/plugins/doctor/api/check/{job}");
    let no = a.ask("POST", &path, &ola).await;
    assert_eq!((no.status, &no.json()["code"]), (501, &json!("KV-X0002")), "{}", no.text);
    assert_eq!(a.ask("POST", &path, &eva).await.status, 404);
    assert_eq!(a.get("/plugins", &ola).await.json()["plugins"][0]["routes"], json!([]), "not offered");
}

/// The gate knows one right, the route another: both count, each in its scope.
#[tokio::test]
async fn a_route_about_programs_needs_the_right_to_programs() {
    let a = api().await;
    let digest = a.on_with("doctor", "0.1.0", report(), |m| m["api"]["routes"][0]["job_access"]["action"] = json!("artifact.read"));
    let cfg = a.n.idp.cfg();
    let file = json!({"schema": 1,
        "roles": {
            "auditor": {"allow": ["self.read", "plugin.read", "job.read:all", "artifact.read:own", "doctor.report.read"]},
            "viewer": {"allow": ["self.read", "plugin.read", "job.read:own", "doctor.report.read"]},
            "checker": {"allow": ["self.read", "plugin.read", "job.read:all", "artifact.read:all", "doctor.check.run"]}},
        "providers": [{"issuer": cfg.issuer, "audience": cfg.audience, "map": [
            {"provider_role": "koval-admin", "koval_roles": ["koval-admin"]}, {"provider_role": "koval-build", "koval_roles": ["koval-build"]},
            {"provider_role": "a", "koval_roles": ["auditor"]}, {"provider_role": "v", "koval_roles": ["viewer"]}, {"provider_role": "c", "koval_roles": ["checker"]}],
            "clients": {"koval-cli": {"ceiling": ["koval-admin"], "protected_place": true}}}]});
    let checks = crate::rolemap::Checks { env_issuer: None, allow_no_admin: false, plugins: &Default::default() };
    a.n.oidc.set_map(crate::rolemap::read(file.to_string().as_bytes()).unwrap().check(&checks).unwrap_or_else(|e| panic!("{e}")));
    let job = a.built("ola", &digest).await;
    let (audit, view, check) = (a.n.token("audit", &["a"]), a.n.token("view", &["v"]), a.n.token("check", &["c"]));
    let report = |admin: &str, what: &str| format!("{admin}/plugins/doctor/api/report/{job}{what}");
    // Everybody's builds, but only one's own programs.
    assert_eq!(a.get(&report("/admin", "/findings"), &audit).await.status, 200);
    let no = a.get(&report("/admin", ""), &audit).await;
    assert_eq!(no.status, 403, "{}", no.text);
    // No right to programs at all: 403 before anybody says whether it exists.
    assert_eq!((a.get(&report("", ""), &view).await.status, a.get(&report("", "/findings"), &view).await.status), (403, 404));
    // A role that root has made gets what no built-in role was given.
    assert_eq!(a.ask("POST", &format!("/admin/plugins/doctor/api/check/{job}"), &check).await.status, 501);
    assert_eq!(a.get(&report("/admin", ""), &check).await.status, 403);
}

#[tokio::test]
async fn the_log_names_who_called_what() {
    let a = api().await;
    let digest = a.on("doctor", "0.1.0", report());
    a.on("c", "0.1.0", json!({}));
    let (ola, eva, ada) = (a.n.token("ola", READ), a.n.token("eva", READ), a.n.token("ada", &["koval-admin"]));
    let job = a.built("ola", &digest).await;
    a.get(&format!("/plugins/doctor/api/report/{job}?filter=x"), &ola).await;
    a.get(&format!("/plugins/doctor/api/report/{job}"), &eva).await;
    a.get(&format!("/admin/plugins/doctor/api/report/{job}"), &ada).await;
    a.get("/plugins/c/api/tools", &eva).await;
    let line = |sub: &str, plugin: &str, route: &str, job: Option<&String>, scope: &str, allowed| (Some(a.n.row(sub)), Some(plugin.to_string()), Some(route.to_string()), job.cloned(), Some(scope.to_string()), Some(allowed));
    assert_eq!(a.calls(), [
        line("ola", "doctor", "report", Some(&job), "own", true),
        line("eva", "doctor", "report", Some(&job), "own", true),
        line("ada", "doctor", "report", Some(&job), "all", true),
        line("eva", "c", "tools", None, "own", false),
    ]);
    // One line for a call: the gate adds none of its own.
    let all = a.n.lines("access");
    assert!(all.iter().all(|l| l.action.as_deref() == Some("plugin.action")), "{all:?}");
    assert!(all.iter().all(|l| l.digest.is_some() && l.version.as_deref() == Some("0.1.0")));
    // Whose build it is sees that an administrator asked; who asked for a build
    // of somebody else sees no more than that they asked.
    let said = |v: &Value| -> Vec<String> {
        let all = v["events"].as_array().unwrap().iter().filter(|l| l["action"] == "plugin.action");
        all.flat_map(|l| {
            let t = koval_log::tell::tell(&serde_json::from_value(l.clone()).unwrap(), koval_log::tell::View::Own);
            ["en", "pl"].map(|lang| koval_lang::Lang::find(lang).unwrap()).map(|lang| format!("{}: {}", t.who.show(lang), t.what.show(lang)))
        })
        .collect()
    };
    let (olas, evas) = (said(&a.get(&format!("/build/{job}/events"), &ola).await.json()), said(&a.get("/events", &eva).await.json()));
    assert!(olas.contains(&"an administrator: request allowed: the address report of the plugin doctor 0.1.0".to_string()), "{olas:?}");
    assert!(evas.contains(&"you: request allowed: asking a plugin".to_string()) && !format!("{evas:?}").contains(&job), "{evas:?}");
    assert!(!format!("{olas:?}{evas:?}").contains("plugin.action"), "{olas:?} {evas:?}");
}

/// Reports of others' builds count for `reading` like their logs; one's own,
/// and the same again, do not.
#[tokio::test]
async fn reading_many_reports_of_others_is_told() {
    let a = api().await;
    let digest = a.on("doctor", "0.1.0", report());
    let ada = a.n.token("ada", &["koval-admin"]);
    a.get("/whoami", &ada).await;
    let told = || a.n.count("SELECT COUNT(*) FROM notice_inbox WHERE kind = 'reading'");
    let mut jobs = Vec::new();
    for i in 0..=crate::notices::MUCH {
        jobs.push((a.built("ola", &digest).await, a.built("ada", &digest).await));
        let (theirs, own) = &jobs[i];
        for job in [own, theirs, theirs] {
            assert_eq!(a.get(&format!("/admin/plugins/doctor/api/report/{job}"), &ada).await.status, 200);
        }
        // What was refused or not found is not read.
        a.get(&format!("/admin/plugins/doctor/api/report/{}", uuid::Uuid::new_v4()), &ada).await;
        assert_eq!(told(), i64::from(i == crate::notices::MUCH), "{i}");
    }
}

#[tokio::test]
async fn a_part_for_reading_gets_no_reports() {
    let a = api().await;
    let digest = a.on("doctor", "0.1.0", report());
    a.on("c", "0.1.0", json!({"c.tool.read": ["koval-read"]}));
    let anna = a.n.token("anna", &["koval-admin"]);
    let job = a.built("ola", &digest).await;
    let key = computer(&a.n, "anna").await;
    let report = format!("/admin/plugins/doctor/api/report/{job}");
    let part = open(&a.n, &key, "anna", Level::ReadOnly).await;
    let (status, no) = signed(&a.n, &part, "GET", &report, &anna, "").await;
    assert_eq!((status, &no["reason"]), (403, &json!("read_only")), "{no}");
    assert_eq!(a.calls().last().unwrap().5, Some(false));
    assert_eq!(signed(&a.n, &part, "GET", "/plugins/c/api/tools", &anna, "").await.0, 200);
    let part = open(&a.n, &key, "anna", Level::Full).await;
    assert_eq!(signed(&a.n, &part, "GET", &report, &anna, "").await.0, 200);
}

/// Somebody who asks a plugin too often can still build, and the other way round.
#[tokio::test]
async fn a_plugin_does_not_use_up_the_room_for_builds() {
    let a = api_with(5).await;
    a.on("c", "0.1.0", json!({"c.tool.read": ["koval-read"]}));
    let ola = a.n.token("ola", READ);
    let mut got = Vec::new();
    for _ in 0..7 {
        got.push(a.get("/plugins/c/api/tools", &ola).await.status);
    }
    assert_eq!(got, [200, 200, 200, 200, 200, 429, 429]);
    assert_eq!(a.get("/jobs", &ola).await.status, 200);
}

#[tokio::test]
async fn no_spelling_of_an_address_reaches_more() {
    let a = api().await;
    let digest = a.on("doctor", "0.1.0", report());
    let (eva, ada) = (a.n.token("eva", READ), a.n.token("ada", &["koval-admin"]));
    let job = a.built("ola", &digest).await;
    for path in [
        format!("/plugins/doctor/api/report%2F{job}"),
        format!("/plugins/doctor/api/%72eport/{job}"),
        format!("/plugins/doctor/api/report/%{:x}{}", job.as_bytes()[0], &job[1..]),
        format!("/plugins/%64octor/api/report/{job}"),
        format!("/plugins/doctor/api//report/{job}"),
        format!("/plugins/doctor/api/report/{job}/"),
        format!("/plugins/doctor/api/report//{job}"),
        format!("/plugins/doctor/api/../api/report/{job}"),
        format!("/plugins/Doctor/api/report/{job}"),
        format!("/plugins/{digest}/api/report/{job}"),
        format!("/plugins/doctor/api/report/{}", job.to_uppercase()),
        format!("/plugins/doctor/report/{job}"),
        format!("//admin/plugins/doctor/api/report/{job}"),
        format!("/admin//plugins/doctor/api/report/{job}"),
        format!("/admin/plugins/doctor/api/report%2f{job}"),
        "/plugins/doctor/api".to_string(),
        "/plugins/doctor/api/".to_string(),
    ] {
        for token in [&eva, &ada] {
            for method in ["GET", "HEAD", "POST", "DELETE"] {
                let got = a.ask(method, &path, token).await;
                // Under /admin the gate comes first for whoever may see no builds of others.
                let gate = got.status == 403 && path.starts_with("/admin/plugins/") && token == &eva;
                assert!(matches!(got.status, 404 | 405) || gate, "{method} {path}: {} {}", got.status, got.text);
            }
        }
    }
    // The address itself is there, for its owner and under /admin.
    let ola = a.n.token("ola", READ);
    assert_eq!(a.ask("HEAD", &format!("/plugins/doctor/api/report/{job}"), &ola).await.status, 200);
    assert_eq!(a.ask("HEAD", &format!("/admin/plugins/doctor/api/report/{job}"), &ada).await.status, 200);
    // HEAD says no more than GET, and a file is not there under /admin.
    assert_eq!(a.ask("HEAD", &format!("/plugins/doctor/api/report/{job}"), &eva).await.status, 404);
    a.on("c", "0.1.0", json!({"c.tool.read": ["koval-read"]}));
    assert_eq!(a.get("/admin/plugins/c/api/tools", &ada).await.status, 404);
    // The older addresses of the same place are what they were.
    assert_eq!(a.get(&format!("/admin/plugins/{digest}"), &ada).await.status, 200);
}

/// Two programs of one person, and a right that is given while both are signed in.
#[tokio::test]
async fn a_new_grant_reaches_an_older_sign_in() {
    let a = api().await;
    let c = a.on("c", "0.1.0", json!({}));
    let at = |iat: i64, azp: &str| {
        use crate::oidc_tests::with;
        let claims = with(&with(&a.n.idp.claims(READ), "sub", json!("ola")), "iat", json!(iat));
        a.n.key.mint(&with(&claims, "azp", json!(azp)))
    };
    let now = crate::clock::unix_now();
    let (older, newer) = (at(now - 60, "koval-cli"), at(now - 5, "koval-panel"));
    for token in [&older, &newer] {
        assert_eq!(a.get("/plugins/c/api/tools", token).await.status, 403);
    }
    a.consent(&c, json!({"c.tool.read": ["koval-read"]}));
    // Nobody can tell yet whether the newer sign-in brings the role too.
    let no = a.get("/plugins/c/api/tools", &older).await;
    assert!(no.status == 403 && no.text.contains("given only now"), "{}", no.text);
    assert_eq!(a.get("/plugins/c/api/tools", &newer).await.status, 200);
    assert_eq!(a.get("/plugins/c/api/tools", &older).await.status, 200);
}
