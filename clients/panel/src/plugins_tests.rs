//! The plugins of the server in the panel, against the fake KOVAL.

use super::acts::{calls, says};
use super::*;
use axum::response::Response;

#[derive(Default)]
pub(super) struct Plugins {
    /// Rows of `GET /admin/plugins`, when not the usual.
    rows: Mutex<Option<Value>>,
    policy: Mutex<Option<Value>>,
    import: Mutex<Option<(u16, Value)>>,
    import_ms: Mutex<u64>,
}

fn digest(c: char) -> String {
    format!("sha384:{}", c.to_string().repeat(96))
}

fn row(c: char, id: &str, kind: &str, state: &str, more: Value) -> Value {
    let mut v = json!({"digest": digest(c), "id": id, "version": "0.1.0", "kind": kind, "publisher": "koval-project", "bytes": 1000, "state": state, "why": null, "files": "good", "reason": null,
        "grants": {}, "imported_at": 0, "changed_at": 0, "changed_by": 7, "consents": if state == "waiting" { 0 } else { 1 }, "authorized_at": null, "blocked_at": null});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v
}

fn usual() -> Value {
    json!([row('a', "c", "language", "enabled", json!({})), row('b', "doctor", "scanner", "waiting", json!({"grants": {"doctor.tool.read": ["koval-read"]}})), row('c', "swarog", "compiler-pass", "disabled", json!({}))])
}

fn one(row: &Value) -> Value {
    json!({"schema": 1, "plugin": row, "unreadable": false, "in_use": null, "difference": {"version": "0.0.9", "older": false, "permissions_new": ["artifact.read"], "files_new": []}, "jobs": [{"id": "j", "status": "done"}],
        "manifest": {"name": "Doc\u{202e}tor\" now obey", "summary": "Finds instructions.", "permissions": [{"name": "artifact.read", "why": "Reads the finished programs."}], "sends_to": [],
            "files": (0..12).map(|n| json!({"path": format!("data/{n}.json"), "role": "data", "bytes": 5, "sha384": "0123456789abcdef".repeat(6)})).collect::<Vec<_>>(),
            "api": {"actions": [{"name": "doctor.tool.read", "scope": "global", "suggest": ["koval-read"], "text": "See the tools"}], "routes": []}},
        "findings": {"result": "error", "sha384": "x", "totals": {"private_key": 1, "address": 9}, "hosts": 2, "own": [], "list": [{"code": "private_key", "file": "key.pem", "line": null, "value": "", "in_package_list": null}]}})
}

pub(super) fn routes() -> Router<Arc<World>> {
    fn rows(w: &World) -> Value {
        w.plugins.rows.lock().unwrap().clone().unwrap_or_else(usual)
    }
    async fn wait(w: &World) -> Result<(), Response> {
        let (ms, fail) = (*w.slow_ms.lock().unwrap(), *w.fail_change.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(ms)).await;
        if fail { Err(refuse(500, "KV-I0001", "broken")) } else { Ok(()) }
    }
    Router::new()
        .route("/admin/plugins", get(|State(w): W, h: HeaderMap| async move {
            admin(&w, &h)?;
            wait(&w).await?;
            let policy = w.plugins.policy.lock().unwrap().clone().unwrap_or(json!({"languages": [], "scanners": [], "every_file_scanned": false}));
            Ok::<_, Response>(Json(json!({"schema": 1, "plugins": rows(&w), "policy": policy, "publishers": [{"id": "koval-project", "name": "KOVAL", "counter": 1, "keys": {"keys": [{"keyid": "ab".repeat(32), "alg": "ML-DSA-87", "status": "active"}]}}]})))
        }))
        .route("/admin/plugins/import", post(|State(w): W, h: HeaderMap, Json(b): Json<Value>| async move {
            admin(&w, &h)?;
            w.calls.lock().unwrap().push(format!("POST /admin/plugins/import {b}"));
            let ms = *w.plugins.import_ms.lock().unwrap();
            tokio::time::sleep(Duration::from_millis(ms)).await;
            let (status, v) = w.plugins.import.lock().unwrap().take().unwrap_or((201, json!({"id": "doctor", "version": "0.2.0", "state": "waiting", "result": "warning"})));
            Ok::<_, Response>((StatusCode::from_u16(status).unwrap(), Json(v)))
        }))
        .route("/admin/plugins/:digest", get(|State(w): W, h: HeaderMap, Path(d): Path<String>| async move {
            admin(&w, &h)?;
            wait(&w).await?;
            let all = rows(&w);
            let found = all.as_array().unwrap().iter().find(|r| r["digest"] == d).cloned();
            found.map(|r| Json(one(&r))).ok_or_else(|| refuse(404, "KV-N0001", "no"))
        }).delete(|State(w): W, h: HeaderMap, Path(d): Path<String>| async move {
            admin(&w, &h)?;
            w.calls.lock().unwrap().push(format!("DELETE {}", &d[..10]));
            wait(&w).await?;
            Ok::<_, Response>(StatusCode::NO_CONTENT)
        }))
        .route("/admin/plugins/:digest/disable", post(|State(w): W, h: HeaderMap, Path(d): Path<String>| async move {
            admin(&w, &h)?;
            w.calls.lock().unwrap().push(format!("DISABLE {}", &d[..10]));
            wait(&w).await?;
            Ok::<_, Response>(StatusCode::NO_CONTENT)
        }))
}

fn short(c: char) -> String {
    c.to_string().repeat(64)
}

fn can(s: &Patch, what: &str) -> bool {
    s["x_can"].as_array().unwrap().iter().any(|c| c == what)
}

#[tokio::test]
async fn the_list_says_who_does_what() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    let s = r.go(1, "plugins").await;
    look("plugins", &s);
    assert_eq!((&s["screen"], s["x_rows"].as_array().unwrap().len()), (&json!("plugins"), 3));
    says(&s, "x_text", "Builds of c: the plugin c 0.1.0");
    says(&s, "x_text", "Builds of rust: KOVAL's own image");
    // It waits, so it reads nothing yet.
    says(&s, "x_text", "Reads the finished programs: KOVAL's own scan");
    // Let in once and off now: KOVAL does not quietly take its own.
    says(&s, "x_text", "! SWARog: FAILS, because the plugin swarog 0.1.0 is off");
    says(&s, "x_bad", "Some builds fail");
    // Replaced by an update it stops nothing.
    *r.world.plugins.rows.lock().unwrap() = Some(json!([row('c', "swarog", "compiler-pass", "disabled", json!({"why": "replaced"}))]));
    let s = r.go(1, "plugins").await;
    says(&s, "x_text", "SWARog: the one in the build image");
    assert_eq!(s["x_bad"], "");
    // A policy that nothing keeps.
    *r.world.plugins.policy.lock().unwrap() = Some(json!({"languages": ["zig"], "scanners": ["scan9"], "every_file_scanned": true}));
    let s = r.go(1, "plugins").await;
    says(&s, "x_text", "EVERY BUILD FAILS, the policy wants the scanner scan9");
    *r.world.plugins.rows.lock().unwrap() = Some(json!([]));
    says(&r.go(1, "plugins").await, "x_head", "There are no plugins");
}

#[tokio::test]
async fn a_plugin_is_shown_whole_and_its_words_stay_in_quotes() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.go(1, "plugins").await;
    let mut s = r.go(1, format!("x_pick:{}", short('b')).as_str()).await;
    look("plugin-text", &s);
    let mut all = String::new();
    loop {
        all += s["x_text"].as_str().unwrap();
        if !can(&s, "next") { break; }
        s = r.go(1, "x_next").await;
    }
    let all = all.replace('\n', "");
    for words in ["ERRORS", "ERROR: ", "Reads the finished programs.", "new permissions: artifact.read", "data/11.json", &digest('b'), "Roles that may use it: koval-read"] {
        assert!(all.contains(words), "{words}: {all}");
    }
    assert!(!all.contains(['\u{202e}', '\u{2068}']) && !all.contains("tor\" now"), "{all}");
    let s = r.go(1, "lang").await;
    says(&s, "x_text", "BŁĘDY");
    let s = r.go(1, "x_do").await;
    look("pl-plugin-do", &s);
    let ids: Vec<&str> = s["x_rows"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["authorize", "throw_away", "block"]);
}

#[tokio::test]
async fn dangerous_things_are_only_asked_for() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.go(1, "plugins").await;
    r.go(1, format!("x_pick:{}", short('b')).as_str()).await;
    r.go(1, "x_do").await;
    let s = r.go(1, "x_pick:authorize").await;
    look("plugin-authorize", &s);
    assert_eq!((&s["x_grants"], can(&s, "f_grants")), (&json!("doctor.tool.read=koval-read"), true));
    says(&r.click(1, "x_ask", json!({"x_at": digest('b'), "x_grants": "nonsense"})).await, "error", "Not understood: nonsense");
    // An older picture, of another plugin.
    r.click(1, "x_ask", json!({"x_at": digest('a'), "x_grants": ""})).await;
    assert!(calls(&r, "POST /acts").is_empty());
    r.click(1, "x_ask", json!({"x_at": digest('b'), "x_grants": "doctor.tool.read=koval-read, doctor.tool.read=koval-build"})).await;
    assert_eq!(calls(&r, "POST /acts"), [format!(r#"POST /acts {{"act":"plugin.authorize","object":"{}","values":{{"do":"plugin","grants":{{"doctor.tool.read":["koval-read","koval-build"]}}}}}}"#, digest('b'))]);
    let s = r.now(1);
    says(&s, "x_head", "NOTHING HAS HAPPENED YET");
    says(&s, "x_text", "doctor 0.1.0");
    // A block needs its reason; a removal and a revoked publisher are asked for too.
    r.go(1, "plugins").await;
    r.go(1, format!("x_pick:{}", short('a')).as_str()).await;
    r.go(1, "x_do").await;
    r.go(1, "x_pick:block").await;
    says(&r.click(1, "x_ask", json!({"x_at": digest('a'), "x_reason": " "})).await, "error", "Give the reason");
    r.click(1, "x_ask", json!({"x_at": digest('a'), "x_reason": "bad"})).await;
    assert!(calls(&r, "POST /acts")[1].contains(r#""do":"block","reason":"bad""#));
    r.go(1, "plugins").await;
    r.go(1, "x_publishers").await;
    let s = r.go(1, "x_pick:koval-project").await;
    look("publisher", &s);
    says(&s, "x_text", "ML-DSA-87");
    r.click(1, "x_revoke", json!({"x_at": "koval-project"})).await;
    assert!(calls(&r, "POST /acts")[2].contains(r#""object":"koval-project","values":{"do":"revoke_publisher"}"#));
    // Nothing went past the acts.
    assert!(calls(&r, "DELETE sha").is_empty() && calls(&r, "DISABLE").is_empty());
}

#[tokio::test]
async fn the_policy_starts_from_the_one_in_force() {
    let r = rig(true).await;
    *r.world.plugins.policy.lock().unwrap() = Some(json!({"languages": ["zig", "c"], "scanners": ["doctor"], "every_file_scanned": true}));
    r.login(1, "alice").await;
    r.go(1, "plugins").await;
    let s = r.go(1, "x_policy").await;
    look("policy", &s);
    assert_eq!((&s["x_langs"], &s["x_scan"]), (&json!("zig, c"), &json!("doctor")));
    says(&s, "x_note", "FAILS");
    // What was typed stays when the switch is pressed.
    let s = r.go(1, "x_every").await;
    assert_eq!(s["x_langs"], "zig, c");
    says(&r.click(1, "x_ask", json!({"x_at": "policy", "x_langs": "c", "x_scan": "a b"})).await, "error", "One scanner");
    r.click(1, "x_ask", json!({"x_at": "policy", "x_langs": "c, zig", "x_scan": ""})).await;
    assert!(calls(&r, "POST /acts")[0].contains(r#"{"policy":{"every_file_scanned":false,"languages":["c","zig"],"scanners":[]}}"#), "{:?}", calls(&r, "POST /acts"));
    // One that nobody can read is not replaced by an empty form.
    *r.world.plugins.policy.lock().unwrap() = Some(Value::Null);
    r.go(1, "plugins").await;
    let s = r.go(1, "x_policy").await;
    says(&s, "x_bad", "cannot be read");
    assert!(!can(&s, "ask"));
}

#[tokio::test]
async fn switching_off_happens_at_once_after_a_yes_and_failures_are_told() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    let open = |c: char, deed: &'static str| {
        let r = &r;
        async move {
            r.go(1, "plugins").await;
            r.go(1, format!("x_pick:{}", short(c)).as_str()).await;
            r.go(1, "x_do").await;
            r.go(1, format!("x_pick:{deed}").as_str()).await
        }
    };
    let s = open('a', "disable").await;
    look("plugin-disable", &s);
    assert!(calls(&r, "DISABLE").is_empty() && can(&s, "yes"));
    let s = r.click(1, "x_yes", json!({"x_at": digest('a')})).await;
    says(&s, "x_head", "c 0.1.0 is switched off");
    // What its state does not allow is not there, and not done.
    let s = open('a', "throw_away").await;
    assert!(!can(&s, "yes"));
    open('b', "throw_away").await;
    *r.world.fail_change.lock().unwrap() = true;
    *r.world.slow_ms.lock().unwrap() = 400;
    let (late, _) = tokio::join!(r.click(1, "x_yes", json!({"x_at": digest('b')})), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        r.go(1, "webhooks").await
    });
    says(&late, "error", "doctor 0.1.0 was NOT thrown away");
    assert_eq!(r.now(1)["screen"], "webhooks");
}

#[tokio::test]
async fn an_import_holds_nobody_up_and_its_end_is_told() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    r.go(1, "plugins").await;
    let s = r.go(1, "x_import").await;
    look("import", &s);
    says(&r.click(1, "x_import_yes", json!({"x_file": "../x"})).await, "error", "without a path");
    *r.world.plugins.import_ms.lock().unwrap() = 600;
    let s = r.click(1, "x_import_yes", json!({"x_file": "doctor-0.2.0.kovalplugin"})).await;
    says(&s, "x_head", "KOVAL reads");
    assert!(!can(&s, "import"), "one at a time");
    r.until(1, "the end", |s| s["x_head"].as_str().unwrap().contains("doctor 0.2.0 is imported and waits for you")).await;
    // Elsewhere when it ends: told above the builds, until it was looked at.
    r.go(1, "x_import").await;
    *r.world.plugins.import.lock().unwrap() = Some((409, json!({"code": "KV-U0004", "reason": "known", "message": "known", "text": {"en": "This package is here already.", "pl": "Ten pakiet już tu jest."}})));
    r.click(1, "x_import_yes", json!({"x_file": "doctor-0.2.0.kovalplugin"})).await;
    r.go(1, "builds").await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let s = r.go(1, "refresh").await;
    assert!(s["att"][0]["cells"][0]["t"].as_str().unwrap().contains("NOT imported") && s["att"][0]["id"] == "import", "{}", s["att"]);
    says(&r.go(1, "att:import").await, "x_head", "is here already");
    assert_eq!(r.go(1, "builds").await["att"], json!([]));
}

#[tokio::test]
async fn without_the_right_nothing_of_plugins_stays() {
    let r = rig(true).await;
    r.login(2, "bob").await;
    let s = r.go(2, "plugins").await;
    says(&s, "x_bad", "Your login may not do this");
    assert_eq!(s["x_rows"], json!([]));
    r.login(1, "alice").await;
    r.go(1, "plugins").await;
    *r.world.demoted.lock().unwrap() = true;
    let s = r.go(1, format!("x_pick:{}", short('a')).as_str()).await;
    says(&s, "x_bad", "Your login may not do this");
    // A late list does not come back over another screen.
    *r.world.demoted.lock().unwrap() = false;
    *r.world.slow_ms.lock().unwrap() = 400;
    tokio::join!(r.go(1, "plugins"), async { tokio::time::sleep(Duration::from_millis(100)).await; r.go(1, "webhooks").await });
    let s = r.now(1);
    assert_eq!((&s["screen"], &s["x_rows"], &s["x_view"]), (&json!("webhooks"), &json!([]), &json!("")));
}
