//! `koval log` as a program, against a server of one thread.

use serde_json::{json, Value};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

fn koval(args: &[&str], server: &str, lang: &str) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    for gone in ["KOVAL_OIDC_ISSUER", "KOVAL_OIDC_CLIENT_ID", "KOVAL_OIDC_CLIENT_SECRET_FILE", "KOVAL_OUTPUT", "NO_COLOR", "KOVAL_TOKEN", "KOVAL_SERVER"] {
        c.env_remove(gone);
    }
    c.args(args).env("KOVAL_LANG", lang).env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json");
    if !server.is_empty() {
        c.env("KOVAL_SERVER", server).env("KOVAL_TOKEN", "t");
    }
    c.output().expect("run koval")
}

type Asked = Arc<Mutex<Vec<String>>>;

/// Status line with headers, and body, one after another; the last repeats.
fn server(script: Vec<(&'static str, String)>) -> (String, Asked) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let asked = Asked::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for (n, mut s) in l.incoming().flatten().enumerate() {
            let mut buf = [0u8; 8192];
            let len = s.read(&mut buf).unwrap_or(0);
            log.lock().unwrap().push(String::from_utf8_lossy(&buf[..len]).split(" HTTP").next().unwrap_or("").to_string());
            let (head, body) = &script[n.min(script.len() - 1)];
            let _ = write!(s, "HTTP/1.1 {head}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (format!("http://{addr}"), asked)
}

fn event(name: &str, minute: u32, more: Value) -> Value {
    let mut v = json!({"v": 1, "class": "ordinary", "id": "0", "time": format!("2026-12-25T10:{minute:02}:30.123Z"), "severity": "info", "event": name, "by": "person", "person": 7, "text": "x"});
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    v
}

fn page(events: &[Value], next: Option<&str>) -> (&'static str, String) {
    ("200 OK", json!({"schema": 1, "events": events, "next": next, "damaged": false, "writable": true}).to_string())
}

fn text(o: &Output) -> String {
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout.clone()).unwrap()
}

#[test]
fn a_build_tells_its_story_in_both_languages() {
    let project = "https://example.org/\u{1b}]0;x\u{7}\u{202e}p\" ok, ref \"x";
    let events = [
        event("job.created", 1, json!({"job": "j-1", "foreign": {"project": project, "ref": "main"}})),
        event("access", 2, json!({"action": "job.read", "scope": "own", "allowed": true})),
        event("access", 3, json!({"action": "job.read", "scope": "own", "allowed": true})),
        event("job.ended", 4, json!({"job": "j-1", "result": "failed", "ms": 61_000})),
    ];
    // In two pages, with a wait between them.
    let script = vec![page(&events[..1], Some("c1")), ("429 Too Many Requests\r\nretry-after: 1", String::new()), page(&events[1..], None)];
    let (srv, asked) = server(script.clone());
    let en = text(&koval(&["log", "--job", "j-1"], &srv, "en"));
    assert_eq!(*asked.lock().unwrap(), ["GET /build/j-1/events?limit=500&foreign=1", "GET /build/j-1/events?limit=500&foreign=1&cursor=c1", "GET /build/j-1/events?limit=500&foreign=1&cursor=c1"]);
    let lines: Vec<&str> = en.lines().collect();
    assert_eq!(lines.len(), 4, "{en}");
    assert!(lines[1].starts_with("2026-12-25 10:01:30  yours  build queued") && lines[1].contains("project: \"https://example.org/") && lines[1].contains("p\\\" ok, ref \\\"x\""), "{en}");
    assert!(lines[2].contains("you") && lines[2].ends_with("request allowed: reading a build and its log (2 times)"), "{en}");
    assert!(lines[3].ends_with("build failed after 1 min 1 s"), "{en}");
    assert!(!en.chars().any(|c| c.is_control() && c != '\n' || c == '\u{202e}'), "{en:?}");
    let (srv, _) = server(script);
    let pl = text(&koval(&["log", "--job", "j-1"], &srv, "pl"));
    assert!(pl.contains("Twoje  budowanie w kolejce") && pl.contains("budowanie nieudane, czas 1 min 1 s"), "{pl}");
}

#[test]
fn json_leaves_the_words_of_strangers_out_and_filters_are_sent() {
    let (srv, asked) = server(vec![page(&[event("job.created", 2, json!({"foreign_left_out": 2})), event("sign.in", 1, json!({}))], Some("more"))]);
    let o = koval(&["log", "--all", "--person", "7", "--event", "job.created", "--result", "ok", "--plugin", "doctor", "--since", "2026-12-25", "--until", "2026-12-25T11:00:00+01:00", "--limit", "2", "--json"], &srv, "pl");
    let v: Value = serde_json::from_str(&text(&o)).unwrap();
    assert_eq!((&v["type"], &v["count"], &v["more"], &v["damaged"], &v["log_writable"]), (&json!("events"), &json!(2), &json!(true), &json!(false), &json!(true)));
    assert_eq!(v["events"][0]["event"], "sign.in", "oldest first");
    assert_eq!(asked.lock().unwrap()[0], "GET /admin/events?person=7&plugin=doctor&event=job.created&result=ok&since=2026-12-25&until=2026-12-25T10%3A00%3A00.000Z&limit=2");
    text(&koval(&["log", "--foreign", "--json", "--limit", "2"], &srv, "en"));
    assert_eq!(asked.lock().unwrap()[1], "GET /events?limit=2&foreign=1");
    // For people there are more lines to be had.
    assert!(text(&koval(&["log", "--limit", "2"], &srv, "en")).contains("older lines"));
}

#[test]
fn a_question_that_makes_no_sense_is_not_sent() {
    let (srv, asked) = server(vec![page(&[], None)]);
    for bad in [&["log", "--since", "yesterday"][..], &["log", "--person", "7"], &["log", "--job", "../admin/events"], &["log", "--result", "bad"], &["log", "--limit", "0"], &["log", "check"]] {
        assert_eq!(koval(bad, &srv, "en").status.code(), Some(2), "{bad:?}");
    }
    assert!(asked.lock().unwrap().is_empty());
    assert!(text(&koval(&["log"], &srv, "en")).contains("No line of the event log fits"));
}

#[test]
fn troubles_of_the_log_are_said() {
    let body = json!({"schema": 1, "events": [], "next": null, "damaged": true, "writable": false}).to_string();
    let (srv, _) = server(vec![("200 OK", body)]);
    let said = text(&koval(&["log"], &srv, "en"));
    assert!(said.contains("damaged") && said.contains("cannot write its event log"), "{said}");
    let (srv, _) = server(vec![("403 Forbidden", r#"{"schema":1,"code":"KV-A0003","message":"no"}"#.into())]);
    assert_eq!(koval(&["log", "--all"], &srv, "en").status.code(), Some(6));
    let (srv, _) = server(vec![("404 Not Found", r#"{"schema":1,"code":"KV-N0001","message":"Not found"}"#.into())]);
    let o = koval(&["log"], &srv, "en");
    assert!(o.status.code() == Some(7) && String::from_utf8_lossy(&o.stderr).contains("older than this program"));
    // The same page for ever is no way to keep koval busy.
    let (srv, asked) = server(vec![page(&[], Some("same"))]);
    assert_eq!(koval(&["log"], &srv, "en").status.code(), Some(10));
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn what_is_done_and_not_written_is_said() {
    let (srv, _) = server(vec![("204 No Content\r\nkoval-log: not-written", String::new())]);
    let o = koval(&["token", "delete", "3"], &srv, "en");
    text(&o);
    assert!(String::from_utf8_lossy(&o.stderr).contains("could not write it into its event log"));
    let v: Value = serde_json::from_str(&text(&koval(&["token", "delete", "3", "--json"], &srv, "en"))).unwrap();
    assert_eq!((&v["type"], &v["event_log"]), (&json!("token_deleted"), &json!("not-written")));
    let (srv, _) = server(vec![("204 No Content", String::new())]);
    let o = koval(&["token", "delete", "3", "--json"], &srv, "en");
    assert!(!text(&o).contains("event_log") && o.stderr.is_empty());
}

#[test]
fn a_copy_is_checked_without_a_server() {
    use koval_client::koval_log::{digest, first_prev};
    let dir = std::env::temp_dir().join(format!("koval-log-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_str().unwrap();
    let empty = koval(&["log", "check", folder], "", "en");
    assert_eq!(empty.status.code(), Some(20), "nothing was checked, and that is not fine");
    let first = json!({"v": 1, "class": "ordinary", "seq": 1, "event": "server.start", "prev": first_prev()}).to_string();
    let second = json!({"v": 1, "class": "ordinary", "seq": 2, "event": "server.stop", "prev": digest(first.as_bytes())}).to_string();
    let file = dir.join("copy.jsonl");
    std::fs::write(&file, format!("{first}\n{second}\n")).unwrap();
    let head = format!("ordinary:2:{}", digest(second.as_bytes()));
    let o = koval(&["log", "check", folder, "--head", &head, "--json"], "", "en");
    let v: Value = serde_json::from_str(&text(&o)).unwrap();
    let ordinary = v["classes"].as_array().unwrap().iter().find(|c| c["class"] == "ordinary").unwrap();
    assert_eq!((&v["type"], &v["result"], &ordinary["lines"], &ordinary["head"], &ordinary["confirmed"]), (&json!("events_check"), &json!("whole"), &json!(2), &json!(head), &json!(2)));
    assert!(text(&koval(&["log", "check", folder], "", "pl")).contains("są cał"));
    // The end was cut off, which only the known head shows.
    std::fs::write(&file, format!("{first}\n")).unwrap();
    assert_eq!(koval(&["log", "check", folder], "", "en").status.code(), Some(0));
    let o = koval(&["log", "check", folder, "--head", &head], "", "en");
    assert!(o.status.code() == Some(20) && String::from_utf8_lossy(&o.stdout).contains("NOT whole"));
    assert_eq!(koval(&["log", "check", folder, "--head", "ordinary"], "", "en").status.code(), Some(2));
    assert_eq!(koval(&["log", "check", "/nonexistent-koval-test"], "", "en").status.code(), Some(2));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What the program really prints, not only what the sentence says.
#[test]
fn words_written_from_the_right_turn_nothing_round() {
    let events = [event("job.created", 1, json!({"job": "j-1", "foreign": {"project": "\u{5d0}\u{5d1} 7"}})), event("access", 2, json!({"action": "artifact.read", "scope": "own", "allowed": true, "grant": 12}))];
    let (srv, _) = server(vec![page(&events, None)]);
    let en = text(&koval(&["log"], &srv, "en"));
    let line = en.lines().find(|l| l.contains("build queued")).unwrap();
    assert!(line.contains("\"\u{2068}\u{5d0}\u{5d1} 7\u{2069}\""), "{line:?}");
    // After them nothing of KOVAL's own.
    assert!(line.trim_end().ends_with('"') && line.contains("job j-1"), "{line:?}");
    assert!(en.lines().any(|l| l.contains("install pass 12")), "{en}");
}
