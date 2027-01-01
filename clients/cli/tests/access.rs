//! `koval access`, `koval admin access` and `koval guard parts` as a program,
//! against a server of one thread that notes what it was asked. The whole way
//! at the real server: computer_server/panel.rs.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

const PASSWORD: &str = "ABCDE-FGHJK-LMNPQ-RSTUV";

fn koval(args: &[&str], server: &str, lang: &str, typed: &str) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    for gone in ["KOVAL_OIDC_ISSUER", "KOVAL_OIDC_CLIENT_ID", "KOVAL_OIDC_CLIENT_SECRET_FILE", "KOVAL_OUTPUT", "NO_COLOR"] {
        c.env_remove(gone);
    }
    c.args(args).env("KOVAL_LANG", lang).env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json").env("KOVAL_SERVER", server).env("KOVAL_TOKEN", "t");
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
    child.wait_with_output().unwrap()
}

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

fn out(o: &Output) -> String {
    assert_eq!(o.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn document(o: &Output) -> Value {
    serde_json::from_slice(if o.stdout.is_empty() { &o.stderr } else { &o.stdout }).unwrap()
}

fn mine(waiting: Value) -> Value {
    json!({"schema": 1, "issuer": "https://id.example", "number": "0a1b-7", "has_role": false, "waiting_since": waiting})
}

#[test]
fn a_person_without_a_role_sees_their_number_and_asks() {
    let (s, asked) = server(vec![("GET /access/request", "200 OK", mine(Value::Null)), ("POST /access/request", "201 Created", json!({"schema": 1, "id": 4, "number": "0a1b-7"}))]);
    let said = out(&koval(&["access"], &s, "en", ""));
    assert!(said.contains("Your number: 0a1b-7") && said.contains("https://id.example") && said.contains("koval access request"), "{said}");
    let said = out(&koval(&["access"], &s, "pl", ""));
    assert!(said.contains("0a1b-7") && !said.contains("Your number"), "{said}");
    let o = koval(&["access", "request", "--password-file", "-", "--json"], &s, "en", &format!("{PASSWORD}\n"));
    assert_eq!(document(&o), json!({"schema": 1, "type": "access_requested", "id": 4, "number": "0a1b-7"}));
    assert!(asked.lock().unwrap().contains(&("POST /access/request".into(), json!({"password": PASSWORD}))));
    // The answer to the request has the number: it is not asked for once more.
    assert!(asked.lock().unwrap().last().unwrap().0.starts_with("POST "));
    // A program is not asked at a terminal, and nothing empty is sent: wrong ones are counted.
    let before = asked.lock().unwrap().len();
    assert_eq!(koval(&["access", "request", "--json"], &s, "en", "").status.code(), Some(2));
    assert_eq!(koval(&["access", "request", "--password-file", "-"], &s, "en", "  \n").status.code(), Some(2));
    assert_eq!(asked.lock().unwrap().len(), before);
}

/// Each refusal has its own sentence, and none repeats the password.
#[test]
fn a_refusal_says_what_to_do() {
    for (status, reason, english) in [
        ("403 Forbidden", "wrong_password", "not valid"),
        ("429 Too Many Requests", "too_many_wrong", "Try again tomorrow"),
        ("429 Too Many Requests", "address", "Wait a minute"),
        ("409 Conflict", "waiting", "not used"),
        ("409 Conflict", "has_role", "have a role here already"),
        ("403 Forbidden", "unusual_number", "unusual form"),
    ] {
        let (s, _) = server(vec![("POST /access/request", status, json!({"schema": 1, "code": "KV-A0003", "reason": reason, "message": format!("{PASSWORD}: no")}))]);
        let ask = |lang: &str, more: &[&str]| koval(&[&["access", "request", "--password-file", "-"], more].concat(), &s, lang, PASSWORD);
        let (en, pl, v) = (ask("en", &[]), ask("pl", &[]), ask("en", &["--json"]));
        let said = |o: &Output| String::from_utf8_lossy(&[o.stdout.clone(), o.stderr.clone()].concat()).to_string();
        assert!(en.status.code() != Some(0) && said(&en).contains(english), "{reason}: {}", said(&en));
        assert!(!said(&pl).contains(english), "{reason}: {}", said(&pl));
        assert_eq!(document(&v)["details"]["reason"], reason);
        for o in [&en, &pl, &v] {
            assert!(!said(o).contains(PASSWORD), "{}", said(o));
        }
    }
}

fn request() -> Value {
    json!({"id": 4, "issuer": "https://id.example", "subject": "0a1b-7", "name": "Eve\u{1b}[2J\" role: admin", "email": "eve@example.org", "email_verified": false, "invitation": 2, "invitation_label": "for Eve",
        "invited_by": 1, "made_at": 1_798_761_600, "role_entry": "{\"subject\":\"0a1b-7\",\"koval_roles\":[],\"note\":\"request 4, invitation 2, 2027-01-01\"}", "mail": null})
}

#[test]
fn administrators_see_requests_with_the_line_for_the_role_file() {
    let list = |mail: bool| json!({"schema": 1, "mail_server": mail, "mail_trouble": null, "requests": [request()]});
    let (s, asked) = server(vec![("GET /admin/access/requests", "200 OK", list(false)), ("DELETE /admin/access/requests/4", "204 No Content", Value::Null)]);
    let said = out(&koval(&["admin", "access", "requests"], &s, "en", ""));
    assert!(said.contains(r#"{"subject":"0a1b-7","koval_roles":[],"note":"request 4, invitation 2, 2027-01-01"}"#), "{said}");
    assert!(said.contains("KOVAL gives no role by itself. Root writes") && said.contains("no mail server") && said.contains("NOT checked") && said.contains("2027-01-01 00:00 UTC"), "{said}");
    assert!(!said.contains('\u{1b}') && !said.contains("[2J\" role"), "{said}");
    assert!(out(&koval(&["admin", "access", "requests"], &s, "pl", "")).contains("\"koval_roles\":[]"));
    // Words of a stranger only for whoever asks for them.
    let (bare, all) = (document(&koval(&["admin", "access", "requests", "--json"], &s, "en", "")), document(&koval(&["admin", "access", "requests", "--json", "--foreign"], &s, "en", "")));
    assert!(bare["requests"][0].get("name").is_none() && bare["requests"][0].get("email").is_none() && bare["requests"][0]["subject"] == "0a1b-7", "{bare}");
    assert_eq!(all["requests"][0]["email"], "eve@example.org");
    assert!(out(&koval(&["admin", "access", "close", "4"], &s, "en", "")).contains("gave no role"));
    assert!(asked.lock().unwrap().iter().any(|a| a.0 == "DELETE /admin/access/requests/4"));
    let o = koval(&["admin", "access", "close", "9", "--json"], &s, "en", "");
    assert!(o.status.code() == Some(7) && document(&o)["message"].as_str().unwrap().contains("no open request with the number 9"), "{}", document(&o));
    // With a mail server nobody is told that there is none.
    let (s, _) = server(vec![("GET /admin/access/requests", "200 OK", list(true))]);
    assert!(!out(&koval(&["admin", "access", "requests"], &s, "en", "")).contains("no mail server"));
}

#[test]
fn an_invitation_is_made_listed_and_withdrawn() {
    let all = json!([{"id": 2, "state": "open", "made_by": 1, "label": "for Eve", "made_at": 1_798_761_600, "expires_at": 1_799_366_400, "used_at": null, "note": null},
        {"id": 1, "state": "used", "made_by": 1, "label": "", "made_at": 0, "expires_at": 0, "used_at": 60, "note": "reused"}]);
    let (s, asked) = server(vec![
        ("POST /admin/access/invitations", "201 Created", json!({"schema": 1, "id": 2, "password": PASSWORD, "expires_at": 1_799_366_400})),
        ("GET /admin/access/invitations", "200 OK", all),
        ("DELETE /admin/access/invitations/2", "204 No Content", Value::Null),
    ]);
    let said = out(&koval(&["admin", "access", "invite", "--label", "for Eve"], &s, "en", ""));
    assert!(said.contains(PASSWORD) && said.contains("shown only now") && said.contains("2027-01-08 00:00 UTC"), "{said}");
    assert!(asked.lock().unwrap().contains(&("POST /admin/access/invitations".into(), json!({"label": "for Eve"}))));
    let said = out(&koval(&["admin", "access", "invitations"], &s, "en", ""));
    assert!(said.contains("for Eve") && said.contains("others may know it") && !said.contains(PASSWORD), "{said}");
    assert_eq!(document(&koval(&["admin", "access", "invitations", "--json"], &s, "en", ""))["count"], 2);
    assert!(out(&koval(&["admin", "access", "withdraw", "2"], &s, "pl", "")).contains('2'));
    assert_eq!(koval(&["admin", "access", "withdraw", "1"], &s, "en", "").status.code(), Some(7));
}

#[test]
fn all_parts_of_a_verdict_are_listed() {
    let guard = serde_json::to_value(schema::guard::GuardReport { verdict: "none_known".into(), policy: "warn".into(), compared: 2, ..Default::default() }).unwrap();
    let parts = json!({"schema": 1, "job": "j-1", "guard": guard, "components": [
        {"name": "serde", "version": "1.0.0", "source": "crates_io"}, {"name": "zl\u{1b}[2Jib", "source": "copied_source"}, {"name": "h2", "version": "1", "source": "git", "repository": "https://example.org/h2", "commit": "ab", "tests_only": true}]});
    let (s, asked) = server(vec![("GET /build/j-1/guard", "200 OK", parts.clone()), ("GET /admin/build/j-1/guard", "200 OK", parts)]);
    let said = out(&koval(&["guard", "parts", "j-1"], &s, "en", ""));
    assert!(said.contains("crates.io") && said.contains("copied source code") && said.contains("git: https://example.org/h2") && said.contains("only for tests") && !said.contains('\u{1b}'), "{said}");
    let v = document(&koval(&["guard", "parts", "j-1", "--all", "--json"], &s, "en", ""));
    assert_eq!((&v["type"], &v["components"][2]["repository"]), (&json!("guard_parts"), &json!("https://example.org/h2")));
    assert!(asked.lock().unwrap().iter().any(|a| a.0 == "GET /admin/build/j-1/guard"));
}
