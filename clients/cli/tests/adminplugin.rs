//! `koval admin plugin` and `job download --accept-blocked` as a program,
//! against a server of one thread that notes what it was asked.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

fn koval(args: &[&str], server: &str, lang: &str) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    for gone in ["KOVAL_OIDC_ISSUER", "KOVAL_OIDC_CLIENT_ID", "KOVAL_OIDC_CLIENT_SECRET_FILE", "KOVAL_OUTPUT", "NO_COLOR"] {
        c.env_remove(gone);
    }
    c.args(args).env("KOVAL_LANG", lang).env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json").env("KOVAL_SERVER", server).env("KOVAL_TOKEN", "t");
    c.output().expect("run koval")
}

/// (method and path, body) of every request.
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers with the first entry whose beginning fits the request line.
fn server(answers: Vec<(&'static str, &'static str, Value)>) -> (String, Asked) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let asked = Asked::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let (mut first, mut length) = (String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            let line = first.split(" HTTP").next().unwrap().to_string();
            log.lock().unwrap().push((line.clone(), serde_json::from_slice(&body).unwrap_or(Value::Null)));
            let (status, answer) = answers.iter().find(|a| line.starts_with(a.0)).map_or(("404 Not Found", json!({})), |a| (a.1, a.2.clone()));
            let answer = if status.starts_with("204") { String::new() } else { answer.to_string() };
            let _ = write!(r.get_mut(), "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
        }
    });
    (format!("http://{addr}"), asked)
}

/// Asked for is not done: exit 13.
fn asked_only(o: &Output) -> String {
    assert_eq!(o.status.code(), Some(13), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn out(o: &Output) -> String {
    assert_eq!(o.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout.clone()).unwrap()
}

const JOB: &str = "11111111-2222-4333-8444-555555555555";

fn digest() -> String {
    format!("sha384:{}", "ab".repeat(48))
}

fn row() -> Value {
    json!({"digest": digest(), "id": "doctor", "version": "0.1.0", "kind": "scanner", "publisher": "acme", "state": "waiting", "reason": null})
}

fn one() -> Value {
    json!({
        "schema": 1, "plugin": row(), "unreadable": false, "in_use": null, "jobs": [],
        "manifest": {"name": "Doctor", "summary": "Reads\u{1b}[2J programs", "permissions": [{"name": "artifact.read", "why": "It \"reads\" them."}],
            "files": [{"path": "rootfs.squashfs", "role": "rootfs", "bytes": 431, "sha384": "cd"}]},
        "difference": {"version": "0.0.9", "actions_wider": ["doctor.report.read"], "files_changed": ["rootfs.squashfs"]},
        "findings": {"result": "error", "sha384": "00", "hosts": 2, "totals": {"private_key": 3, "dlopen": 7, "address": 9},
            "list": [{"code": "private_key", "file": "image/a\nb", "line": null, "value": "", "in_package_list": null}, {"code": "dlopen", "file": "x", "line": null, "value": "", "in_package_list": null}]},
    })
}

#[test]
fn the_list_and_one_plugin_in_both_languages() {
    let list = json!({"schema": 1, "plugins": [row()], "publishers": [{"id": "acme", "name": "Acme"}], "policy": {"languages": [], "scanners": ["doctor"], "every_file_scanned": false}});
    let (s, _) = server(vec![("GET /admin/plugins/sha384", "200 OK", one()), ("GET /admin/plugins", "200 OK", list)]);
    let said = out(&koval(&["admin", "plugin", "list"], &s, "en"));
    for word in ["doctor", "waits for consent", &digest(), "Publisher: acme, who calls themselves \"Acme\"", "required scanners: doctor"] {
        assert!(said.contains(word), "no {word:?} in {said}");
    }
    assert!(out(&koval(&["admin", "plugin", "list"], &s, "pl")).contains("czeka na zgodę"));
    let v: Value = serde_json::from_str(&out(&koval(&["admin", "plugin", "list", "--json"], &s, "pl"))).unwrap();
    assert_eq!((&v["type"], &v["plugins"][0]["state"]), (&json!("admin_plugins"), &json!("waiting")));

    let said = out(&koval(&["admin", "plugin", "show", &digest()], &s, "en"));
    for word in ["ERRORS", "ERROR a private key is inside", "... and 2 more of the kind private_key", "load code (dlopen): 7", "servers not in sends_to: 2", "now for things of all people: doctor.report.read", "Asks for: artifact.read", "  rootfs.squashfs (rootfs) 431 cd"] {
        assert!(said.contains(word), "no {word:?} in {said}");
    }
    assert!(!said.contains('\u{1b}') && !said.contains("a\nb"), "{said:?}");
    assert!(out(&koval(&["admin", "plugin", "show", &digest()], &s, "pl")).contains("BŁĄD"));
    let v: Value = serde_json::from_str(&out(&koval(&["admin", "plugin", "show", &digest(), "--json"], &s, "en"))).unwrap();
    assert_eq!((&v["type"], &v["findings"]["totals"]["dlopen"]), (&json!("admin_plugin"), &json!(7)));
}

#[test]
fn what_is_done_at_once() {
    let imported = json!({"schema": 1, "digest": digest(), "id": "doctor", "version": "0.1.0", "state": "waiting", "result": "incomplete"});
    let (s, asked) = server(vec![("POST /admin/plugins/import", "201 Created", imported), ("DELETE /admin/plugins/", "204 No Content", json!({})), ("POST /admin/plugins/sha384", "204 No Content", json!({}))]);
    let said = out(&koval(&["admin", "plugin", "import", "doctor-0.1.0.kovalplugin"], &s, "en"));
    assert!(said.contains("NOT ALL COULD BE JUDGED") && said.contains(&digest()), "{said}");
    out(&koval(&["admin", "plugin", "throw-away", &digest()], &s, "en"));
    out(&koval(&["admin", "plugin", "disable", &digest()], &s, "en"));
    let lines: Vec<_> = asked.lock().unwrap().iter().map(|a| a.0.clone()).collect();
    assert_eq!(lines, ["POST /admin/plugins/import".to_string(), format!("DELETE /admin/plugins/{}", digest()), format!("POST /admin/plugins/{}/disable", digest())]);
    assert_eq!(asked.lock().unwrap()[0].1, json!({"file": "doctor-0.1.0.kovalplugin"}));
    // Anything but a digest asks the server nothing.
    assert_eq!(koval(&["admin", "plugin", "disable", "sha384:../../tokens/1"], &s, "en").status.code(), Some(2));
    assert_eq!(asked.lock().unwrap().len(), 3);
}

/// Every dangerous thing is only asked for, and the answer says so.
#[test]
fn what_is_dangerous_is_a_wish() {
    let answer = json!({"schema": 1, "act": "x", "number": "482913", "status": "waiting", "message": "Nothing has happened yet.", "text": {"en": "English", "pl": "Po polsku"}, "link": "https://panel.example/?act=482913", "koval": "koval approve 482913", "until": "2026-12-27T12:10:00+00:00", "interval": 2});
    let (s, asked) = server(vec![("POST /acts", "202 Accepted", answer)]);
    let d = digest();
    let cases: Vec<(Vec<&str>, &str, &str, Value)> = vec![
        (vec!["authorize", &d, "--grant", "doctor.report.read=koval-read"], "plugin.authorize", &d, json!({"do": "plugin", "grants": {"doctor.report.read": ["koval-read"]}})),
        (vec!["authorize", &d], "plugin.authorize", &d, json!({"do": "plugin", "grants": {}})),
        (vec!["block", &d, "--reason", "stolen key"], "plugin.remove", &d, json!({"do": "block", "reason": "stolen key"})),
        (vec!["remove", &d], "plugin.remove", &d, json!({"do": "remove"})),
        (vec!["policy", "--scanner", "doctor", "--every-file-scanned"], "policy.write", "policy", json!({"policy": {"languages": [], "scanners": ["doctor"], "every_file_scanned": true}})),
        (vec!["publisher", "revoke", "acme"], "plugin.remove", "acme", json!({"do": "revoke_publisher"})),
    ];
    for (args, act, object, values) in cases {
        let args: Vec<&str> = ["admin", "plugin"].into_iter().chain(args).collect();
        let said = asked_only(&koval(&args, &s, "en"));
        assert!(said.starts_with("NOTHING HAS HAPPENED YET") && said.contains("koval approve 482913") && said.contains("https://panel.example/"), "{said}");
        assert_eq!(asked.lock().unwrap().last().unwrap(), &("POST /acts".to_string(), json!({"act": act, "object": object, "values": values})));
    }
    assert!(asked_only(&koval(&["admin", "plugin", "remove", &d], &s, "pl")).contains("Po polsku"));
    let v: Value = serde_json::from_str(&asked_only(&koval(&["admin", "plugin", "remove", &d, "--json"], &s, "en"))).unwrap();
    assert_eq!((&v["type"], &v["status"], &v["number"]), (&json!("act_asked"), &json!("waiting"), &json!("482913")));

    // A publisher's file is read here first: its own id is the object.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("adminplugin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let keys = dir.join("keys");
    out(&koval(&["plugin", "keygen", "--publisher", "acme", "--name", "Acme", "--keys", keys.to_str().unwrap()], "", "en"));
    let file = keys.join("publisher.json");
    asked_only(&koval(&["admin", "plugin", "publisher", "add", file.to_str().unwrap()], &s, "en"));
    let (_, body) = asked.lock().unwrap().last().unwrap().clone();
    assert_eq!((&body["object"], &body["values"]["do"], body["values"]["file"].as_str()), (&json!("acme"), &json!("add_publisher"), Some(&*std::fs::read_to_string(&file).unwrap())));
    let before = asked.lock().unwrap().len();
    std::fs::write(dir.join("no.json"), "{}").unwrap();
    assert_eq!(koval(&["admin", "plugin", "publisher", "add", dir.join("no.json").to_str().unwrap()], &s, "en").status.code(), Some(2));
    assert_eq!(asked.lock().unwrap().len(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_result_of_a_blocked_plugin_needs_the_word() {
    let refused = json!({"schema": 1, "code": "KV-U0004", "message": "blocked", "reason": "blocked_plugin", "text": {"en": "blocked", "pl": "zablokowana wtyczka"}, "plugins": [{"id": "c", "version": "0.1.0"}]});
    let status = json!({"job": "j-1", "status": "done", "queued_at": "t"});
    let (s, asked) = server(vec![
        ("GET /build/j-1/binary?accept_blocked=true", "200 OK", json!("the program")),
        ("GET /build/j-1/binary", "409 Conflict", refused),
        ("GET /build/j-1/status", "200 OK", status),
    ]);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("blocked-{}", std::process::id()));
    let args = ["job", "download", "j-1", "--output", dir.to_str().unwrap()];
    let o = koval(&args, &s, "pl");
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success() && said.contains("zablokowana wtyczka") && said.contains("koval job download j-1 --accept-blocked"), "{said}");
    let o = koval(&[&args[..], &["--json"]].concat(), &s, "en");
    let all = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert!(all.contains("\"blocked_plugin\"") && all.contains("\"0.1.0\""), "{all}");
    assert!(!dir.join("j-1.tar.gz").exists());
    out(&koval(&[&args[..], &["--accept-blocked"]].concat(), &s, "en"));
    assert_eq!(std::fs::read_to_string(dir.join("j-1.tar.gz")).unwrap(), "\"the program\"");
    assert_eq!(asked.lock().unwrap().iter().filter(|a| a.0.ends_with("?accept_blocked=true")).count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A script learns from the exit code how the wish ended.
#[test]
fn how_a_wish_ended_is_the_exit_code() {
    for (status, exit) in [("approved", 0), ("refused", 5), ("expired", 12), ("failed", 1), ("waiting", 13)] {
        let answer = json!({"schema": 1, "act": "policy.write", "number": "482913", "status": status, "message": "x"});
        let (s, _) = server(vec![("GET /acts/482913", "200 OK", answer)]);
        let o = koval(&["act", "wait", "482913", "--timeout", "0", "--json"], &s, "en");
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!((o.status.code(), &v["type"], &v["status"]), (Some(exit), &json!("act_ended"), &json!(status)));
    }
}

/// What root did past the administrators is told after every command, to a
/// person; and a program that reads it has not shown it to anybody.
#[test]
fn acts_of_root_are_told_until_a_person_has_read_them() {
    let act = |id: i64, more: Value| {
        let mut a = json!({"id": id, "at": "2026-12-31T10:00:00+00:00", "act": "plugin.authorize", "name": format!("c 0.1.{id}"), "by": "root", "release": null, "sudo_claims": null,
            "text": {"en": "Authorize the plugin c.\n\nSecond\u{1b}[2J.", "pl": "Dopuść wtyczkę c."}});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        a
    };
    let acts = json!({"schema": 1, "unseen": 4, "acts": [act(1, json!({"sudo_claims": "sla\u{202e}wek"})), act(2, json!({"by": "release list", "release": "0.1.0"})), act(3, json!({"by": "release list", "release": "0.1.0"})), act(4, json!({}))]});
    let list = json!({"schema": 1, "plugins": [], "publishers": [], "policy": {"languages": [], "scanners": [], "every_file_scanned": false}});
    let (s, asked) = server(vec![("GET /admin/root-acts", "200 OK\r\nkoval-root-acts: 4", acts), ("GET /admin/plugins", "200 OK\r\nkoval-root-acts: 4", list)]);
    for (lang, words) in [("en", ["ATTENTION", "root has acted", "(4)"]), ("pl", ["UWAGA", "root", "(4)"])] {
        let o = koval(&["admin", "plugin", "list"], &s, lang);
        let told = String::from_utf8_lossy(&o.stderr).to_string();
        assert!(words.iter().all(|w| told.contains(w)) && told.contains("koval admin root"), "{told}");
    }
    let o = koval(&["admin", "plugin", "list", "--json"], &s, "en");
    assert!(o.stderr.is_empty(), "{:?}", o.stderr);
    // Also after a command that ends with an error.
    let (t, _) = server(vec![("GET /admin/plugins", "404 Not Found\r\nkoval-root-acts: 4", json!({})), ("GET /jobs", "200 OK\r\nkoval-root-acts: 4", json!([]))]);
    let o = koval(&["admin", "plugin", "show", &digest()], &t, "en");
    assert!(o.status.code() != Some(0) && String::from_utf8_lossy(&o.stderr).contains("koval admin root"), "{o:?}");
    let o = koval(&["job", "list"], &t, "en");
    assert!(String::from_utf8_lossy(&o.stderr).contains("koval admin root"), "{o:?}");
    let said = out(&koval(&["admin", "root"], &s, "en"));
    assert!(said.contains("ROOT ON THE SERVER") && said.contains("a claim") && said.contains("    Authorize the plugin c.") && !said.contains(['\u{1b}', '\u{202e}']), "{said}");
    // What came with one release is one line.
    assert!(said.lines().any(|l| l.contains("release 0.1.0") && l.contains("c 0.1.2, c 0.1.3")), "{said}");
    let v: Value = serde_json::from_str(&out(&koval(&["admin", "root", "--json"], &s, "en"))).unwrap();
    assert_eq!((&v["type"], &v["count"], &v["acts"][1]["by"]), (&json!("root_acts"), &json!(4), &json!("release list")));
    out(&koval(&["admin", "root", "--all"], &s, "en"));
    assert!(asked.lock().unwrap().iter().all(|a| a.0.starts_with("GET")), "no terminal, so nobody has seen anything");
}

/// Notices: shown whole and harmless, named after other commands, and less of
/// some is asked for as an act.
#[test]
fn notices_are_shown_and_less_of_them_is_asked_for() {
    let text = json!({"en": "Authorize the plugin c.\n\nSecond\u{1b}[2J.", "pl": "Dopuść wtyczkę c."});
    let list = json!({"schema": 1, "unseen_acts": 1, "acts": [{"id": 7, "act": "plugin.authorize", "name": "c 0.1.0", "by": 3, "mine": true, "at": "2026-12-31T10:00:00+00:00", "factor": "phone", "text": text}],
        "notices": [{"id": 9, "reason": "waiting", "text": {"en": "A plugin waits", "pl": "Wtyczka czeka"}, "count": 40, "lines": [{"en": "Plugin x\u{202e}", "pl": "Wtyczka x"}], "first_at": "", "last_at": "2026-12-31T10:00:00+00:00", "mailed_at": null}]});
    let choices = json!({"schema": 1, "mail_server": true, "address": null, "choices": [{"reason": "acts", "text": {"en": "A dangerous act was done", "pl": "Niebezpieczna czynność"}, "way": "daily", "way_text": {}, "first": "now", "at_once": true}]});
    let lower = json!({"schema": 1, "code": "KV-U0004", "reason": "notice_lower", "message": "no", "text": {"en": "no", "pl": "nie"}, "ask": {"act": "notice.lower", "object": "acts", "values": {"way": "daily"}}});
    let asked = json!({"schema": 1, "act": "notice.lower", "number": "482913", "status": "waiting", "message": "", "text": {"en": "It must be approved.", "pl": "Trzeba zatwierdzić."}, "link": null, "koval": "koval approve 482913", "until": "", "interval": 2});
    let (s, sent) = server(vec![
        ("GET /notices/choices", "200 OK", choices),
        ("GET /notices", "200 OK\r\nkoval-acts-unseen: 1", list),
        ("POST /notices/choices", "409 Conflict", lower),
        ("POST /acts", "202 Accepted", asked),
        ("GET /jobs", "200 OK\r\nkoval-acts-unseen: 1", json!([])),
    ]);
    let said = out(&koval(&["admin", "notices"], &s, "en"));
    assert!(said.contains("c 0.1.0, approved in YOUR name") && said.contains("and 39 more") && !said.contains(['\u{1b}', '\u{202e}']), "{said}");
    assert!(out(&koval(&["admin", "notices"], &s, "pl")).contains("Wtyczka czeka"));
    assert!(String::from_utf8_lossy(&koval(&["job", "list"], &s, "en").stderr).contains("koval admin notices"));
    let said = out(&koval(&["admin", "notices", "settings"], &s, "en"));
    assert!(said.contains("at first: now") && said.contains("common mailbox"), "{said}");
    let o = koval(&["admin", "notices", "set", "acts", "daily", "--json"], &s, "en");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((o.status.code(), &v["type"], &v["number"]), (Some(13), &json!("act_asked"), &json!("482913")));
    // No terminal, so nobody has looked at anything.
    assert!(sent.lock().unwrap().iter().all(|a| !a.0.contains("/seen")));
}

/// Polls of a status do not carry the number: they must not wipe it out.
#[test]
fn an_answer_that_says_nothing_of_root_changes_nothing() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let job = "00000000-0000-0000-0000-000000000001";
    let (s, _) = server(vec![("GET /jobs", "200 OK\r\nkoval-root-acts: 4", json!([])), ("GET /build", "200 OK", json!({}))]);
    let count = Arc::new(AtomicU64::new(0));
    let api = koval_client::ApiClient::new(Some(s), &koval_client::StaticToken(Some("t".into()))).unwrap().counting(count.clone());
    api.list_jobs().unwrap();
    let _ = api.job_status(job);
    assert_eq!(count.load(Ordering::Relaxed), 4);
}

fn in_use() -> Value {
    json!({"schema": 1, "plugins": [
        {"id": "doctor", "version": "0.1.0", "digest": digest(), "kind": "scanner", "publisher": "acme", "name": "D", "summary": "S", "license": "MIT", "routes": [
            {"id": "report", "method": "GET", "path": "/plugins/doctor/api/report/{job}", "own": true, "all": true, "job": "job", "filter": [], "required_filter": [], "search": false, "sort": []},
            {"id": "evil", "method": "GET", "path": "/plugins/../admin/tokens", "own": true, "all": false, "filter": [], "required_filter": [], "search": false, "sort": []}]},
        {"id": "swarog", "version": "0.1.0", "digest": digest(), "kind": "compiler-pass", "publisher": "acme", "name": "S", "summary": "S", "license": "MIT", "routes": [
            {"id": "instructions", "method": "GET", "path": "/plugins/swarog/api/instructions", "own": true, "all": false, "filter": ["cpu", "llvm"], "required_filter": ["cpu"], "search": true, "sort": ["id"]}]}]})
}

/// What may be called comes from the server; nothing here knows a plugin.
#[test]
fn a_plugin_is_asked_by_the_name_of_its_address() {
    let answer = json!({"schema": 1, "type": "plugin_answer", "plugin": {"id": "doctor", "version": "0.1.0", "digest": digest()}, "route": "report", "job": JOB, "complete": true,
        "items": [{"file": "prog\u{1b}[2J", "verdict": "fits"}], "total": 3, "next": 1});
    let (s, asked) = server(vec![("GET /plugins/doctor", "200 OK", answer.clone()), ("GET /plugins/swarog", "200 OK", answer.clone()), ("GET /admin/plugins/doctor", "200 OK", answer), ("GET /plugins", "200 OK", in_use())]);
    let list = out(&koval(&["plugin", "call"], &s, "en"));
    assert!(list.contains("koval plugin call doctor report JOB") && list.contains("needs --filter for: cpu"), "{list}");
    let said = out(&koval(&["plugin", "call", "doctor", "report", JOB], &s, "en"));
    assert!(said.contains("The plugin doctor 0.1.0 says:") && said.contains("fits") && said.contains("--after 1") && !said.contains('\u{1b}'), "{said}");
    assert!(out(&koval(&["plugin", "call", "doctor", "report", JOB], &s, "pl")).contains("doctor 0.1.0"));
    let json: Value = serde_json::from_str(&out(&koval(&["--json", "plugin", "call", "doctor", "report", JOB, "--all"], &s, "pl"))).unwrap();
    assert_eq!((&json["schema"], &json["type"], &json["items"][0]["verdict"], &json["next"]), (&json!(1), &json!("plugin_answer"), &json!("fits"), &json!(1)));
    out(&koval(&["plugin", "call", "swarog", "instructions", "--filter", "cpu=x86-64", "--filter", "llvm=19", "--search", "a b", "--sort", "-id", "--limit", "5", "--after", "10"], &s, "en"));
    let lines: Vec<String> = asked.lock().unwrap().iter().map(|a| a.0.clone()).filter(|l| !l.ends_with(" /plugins")).collect();
    assert_eq!(lines, [
        format!("GET /plugins/doctor/api/report/{JOB}"),
        format!("GET /plugins/doctor/api/report/{JOB}"),
        format!("GET /admin/plugins/doctor/api/report/{JOB}"),
        "GET /plugins/swarog/api/instructions?filter=cpu%3Ax86-64&filter=llvm%3A19&search=a+b&sort=-id&limit=5&after=10".to_string(),
    ]);
}

#[test]
fn a_wrong_call_asks_the_server_for_nothing_else() {
    let (s, asked) = server(vec![("GET /plugins", "200 OK", in_use())]);
    for (args, code) in [
        (&["doctor", "report"][..], 2),
        (&["doctor", "report", "../../tokens"], 2),
        (&["swarog", "instructions", JOB], 2),
        (&["swarog", "instructions", "--filter", "cpu"], 2),
        (&["doctor", "evil"], 10),
        (&["doctor", "nothing"], 7),
        (&["nobody"], 7),
        (&["nobody", "report"], 7),
        (&["--search", "x"], 2),
    ] {
        let o = koval(&[&["plugin", "call"], args].concat(), &s, "en");
        assert_eq!(o.status.code(), Some(code), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
    assert!(asked.lock().unwrap().iter().all(|a| a.0 == "GET /plugins"), "{asked:?}");
}

/// What the plugin is to blame for does not get better by asking again.
#[test]
fn an_error_of_the_plugin_is_no_fault_to_wait_for() {
    for (status, code) in [("502 Bad Gateway", "KV-X0001"), ("501 Not Implemented", "KV-X0002")] {
        let (s, _) = server(vec![("GET /plugins/swarog", status, json!({"schema": 1, "code": code, "message": "no", "plugin": "swarog"})), ("GET /plugins", "200 OK", in_use())]);
        let o = koval(&["--json", "plugin", "call", "swarog", "instructions", "--filter", "cpu=x"], &s, "en");
        let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|_| serde_json::from_slice(&o.stderr).unwrap());
        assert_eq!((o.status.code(), &v["code"], &v["retryable"]), (Some(2), &json!(code), &json!(false)), "{v}");
    }
}
