//! `koval job wait`, `build --wait` and `job log --follow` while the server
//! is not there for a while.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
enum Step {
    /// Status line and body.
    Reply(&'static str, String),
    /// Read the request and close the connection without an answer.
    Drop,
    /// Claim more bytes than are sent.
    Cut,
    /// Keep the connection open and never answer.
    Silent,
    /// Answer, then refuse connections for this long (a restart).
    Restart(&'static str, String),
}
use Step::{Cut, Drop, Reply, Restart, Silent};

type Requests = Arc<Mutex<Vec<String>>>;

/// Every route ("GET /path") answers its steps in turn; the last one repeats.
fn serve(listener: TcpListener, routes: Vec<(&'static str, Vec<Step>)>) -> Requests {
    let seen: Requests = Arc::default();
    let log = seen.clone();
    let addr: SocketAddr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut listener = listener;
        let mut used: HashMap<String, usize> = HashMap::new();
        loop {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let route = head.split(" HTTP/").next().unwrap_or("").to_string();
            log.lock().unwrap().push(head.clone());
            let n = used.entry(route.clone()).or_insert(0);
            let steps = routes.iter().find(|(k, _)| *k == route).map(|(_, s)| s.clone());
            let step = steps.and_then(|s| s.get(*n).or(s.last()).cloned()).unwrap_or_else(|| Reply("404 Not Found", "{}".into()));
            *n += 1;
            let mut send = |status: &str, body: &str, extra: usize| {
                let kind = if body.starts_with("event:") { "text/event-stream" } else { "application/json" };
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len() + extra);
            };
            match step {
                Reply(status, body) => send(status, &body, 0),
                Drop => {}
                Silent => {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(120));
                        std::mem::drop((stream, reader));
                    });
                }
                Cut => send("200 OK", "{\"status\":", 100),
                Restart(status, body) => {
                    send(status, &body, 0);
                    std::mem::drop((stream, reader, listener));
                    std::thread::sleep(Duration::from_secs(3));
                    listener = TcpListener::bind(addr).unwrap();
                }
            }
        }
    });
    seen
}

fn server(routes: Vec<(&'static str, Vec<Step>)>) -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    (url, serve(listener, routes))
}

const STATUS: &str = "GET /build/j1/status";
const STREAM: &str = "GET /build/j1/log/stream";

fn status(s: &str, error: Option<&str>) -> Step {
    Reply("200 OK", serde_json::json!({"status": s, "queued_at": "t0", "error_msg": error, "position": null, "job_type": "standard"}).to_string())
}

fn http(status: &'static str) -> Step {
    Reply(status, "upstream is not there".into())
}

fn command(server: &str, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    c.args(args);
    for k in ["KOVAL_OIDC_ISSUER", "KOVAL_OIDC_CLIENT_ID", "KOVAL_OIDC_CLIENT_SECRET_FILE", "KOVAL_OUTPUT", "NO_COLOR"] {
        c.env_remove(k);
    }
    c.env("KOVAL_LANG", "en").env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json").env("KOVAL_SERVER", server).env("KOVAL_TOKEN", "t");
    c
}

fn koval(server: &str, args: &[&str]) -> Output {
    command(server, args).output().expect("run koval")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn docs(o: &Output) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(&o.stdout).lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not NDJSON: {e}: {l}"))).collect()
}

/// "type" or "connection:state" of every line.
fn kinds(o: &Output) -> Vec<String> {
    docs(o)
        .iter()
        .map(|d| match d["type"].as_str().unwrap() {
            "connection" => format!("connection:{}", d["state"].as_str().unwrap()),
            t => t.to_string(),
        })
        .collect()
}

fn count(seen: &Requests, route: &str) -> usize {
    seen.lock().unwrap().iter().filter(|r| r.split(" HTTP/").next() == Some(route)).count()
}

const WAIT: [&str; 6] = ["job", "wait", "j1", "--json", "--interval", "1"];

#[test]
fn one_failed_status_request_does_not_end_the_wait() {
    for fault in [http("502 Bad Gateway"), http("503 Service Unavailable"), http("504 Gateway Timeout"), http("500 Internal Server Error"), Drop, Cut] {
        let (srv, _) = server(vec![(STATUS, vec![status("building", None), fault, status("done", None)])]);
        let o = koval(&srv, &WAIT);
        assert_eq!(o.status.code(), Some(0), "{}", text(&o));
        assert_eq!(kinds(&o), ["status", "connection:lost", "connection:restored", "status", "result"]);
        let lost = &docs(&o)[1];
        assert_eq!((lost["schema"].as_i64(), lost["job"].as_str()), (Some(1), Some("j1")));
        assert!(lost["code"].as_str().unwrap().starts_with("KV-I"), "{lost}");
    }
}

#[test]
fn people_are_told_once_that_the_connection_is_lost_and_once_that_it_is_back() {
    let (srv, _) = server(vec![(STATUS, vec![status("building", None), Drop, Drop, Drop, status("done", None)])]);
    let o = koval(&srv, &["job", "wait", "j1", "--interval", "1"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(err.matches("connection to the server is lost").count(), 1, "{err}");
    assert_eq!(err.matches("connection to the server is back").count(), 1, "{err}");
}

#[test]
fn a_long_outage_ends_at_the_time_limit_with_growing_pauses() {
    let (srv, seen) = server(vec![(STATUS, vec![http("503 Service Unavailable")])]);
    let o = koval(&srv, &["job", "wait", "j1", "--json", "--timeout", "5", "--interval", "1"]);
    assert_eq!(o.status.code(), Some(12), "{}", text(&o));
    assert_eq!(kinds(&o), ["connection:lost", "error"]);
    let error = docs(&o).pop().unwrap();
    assert_eq!(error["code"], "KV-I0004");
    assert!(error["hint"].as_str().unwrap().contains("koval job wait j1"), "{error}");
    // Pauses of 1, 2 and the rest of the time: not one request a second.
    let n = count(&seen, STATUS);
    assert!((3..=5).contains(&n), "{n}");
}

#[test]
fn a_restart_that_loses_the_job_is_reported_as_the_servers_fault() {
    const LOST: &str = "KV-I0001: the KOVAL server stopped while this build was running.";
    let building = serde_json::json!({"status": "building", "error_msg": null, "position": null, "queued_at": "t0", "job_type": "standard"}).to_string();
    let (srv, _) = server(vec![(STATUS, vec![Restart("200 OK", building), status("failed", Some(LOST))])]);
    let o = koval(&srv, &WAIT);
    assert_eq!(o.status.code(), Some(10), "{}", text(&o));
    assert_eq!(kinds(&o), ["status", "connection:lost", "connection:restored", "status", "error"]);
    assert_eq!(docs(&o).pop().unwrap()["code"], "KV-I0001");

    let first = "event: log\nid: 1\ndata: {\"seq\":1,\"first\":1,\"lines\":[\"a\"]}\n\n";
    let end = "event: end\ndata: {\"status\":\"failed\"}\n\n";
    let (srv, _) = server(vec![
        (STREAM, vec![Restart("200 OK", first.into()), Reply("200 OK", end.into())]),
        (STATUS, vec![status("failed", Some(LOST))]),
    ]);
    let o = koval(&srv, &["job", "log", "j1", "--follow", "--json"]);
    assert_eq!(o.status.code(), Some(10), "{}", text(&o));
    assert_eq!(kinds(&o), ["log", "connection:lost", "connection:restored", "error"]);
    assert_eq!(docs(&o).pop().unwrap()["code"], "KV-I0001");
}

#[test]
fn one_lost_request_for_the_reason_does_not_blame_the_project() {
    const LOST: &str = "KV-I0001: the KOVAL server stopped while this build was running.";
    let end = "event: end\ndata: {\"status\":\"failed\"}\n\n";
    let (srv, _) = server(vec![(STREAM, vec![Reply("200 OK", end.into())]), (STATUS, vec![Drop, status("failed", Some(LOST))])]);
    let o = koval(&srv, &["job", "log", "j1", "--follow", "--json"]);
    assert_eq!(o.status.code(), Some(10), "{}", text(&o));
}

#[test]
fn a_log_stream_that_never_answers_is_asked_again() {
    let end = "event: end\ndata: {\"status\":\"done\"}\n\n";
    let (srv, _) = server(vec![(STREAM, vec![Silent, Reply("200 OK", end.into())]), (STATUS, vec![status("building", None)])]);
    let mut child = command(&srv, &["job", "log", "j1", "--follow", "--json"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let started = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            panic!("still waiting for the silent stream");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
}

#[test]
fn the_reason_is_told_in_the_readers_language_and_json_stays_english() {
    let routes = || vec![(STATUS, vec![Drop, status("done", None)])];
    let (srv, _) = server(routes());
    let o = command(&srv, &["job", "wait", "j1", "--interval", "1"]).env("KOVAL_LANG", "pl").output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("Utracono połączenie z serwerem (") && !err.contains("network request failed"), "{err}");
    let (srv, _) = server(routes());
    let o = command(&srv, &WAIT).env("KOVAL_LANG", "pl").output().unwrap();
    let lost = &docs(&o)[0];
    assert!(lost["message"].as_str().unwrap().starts_with("network request failed"), "{lost}");
}

#[test]
fn a_log_that_is_followed_gets_a_new_token() {
    let first = "event: log\nid: 1\ndata: {\"seq\":1,\"first\":1,\"lines\":[\"a\"]}\n\n";
    let end = "event: end\ndata: {\"status\":\"done\"}\n\n";
    let (srv, _) = server(vec![
        (STREAM, vec![Reply("200 OK", first.into()), http("401 Unauthorized"), Reply("200 OK", end.into())]),
        (STATUS, vec![http("401 Unauthorized")]),
    ]);
    let o = koval(&srv, &["job", "log", "j1", "--follow", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(kinds(&o), ["log", "log_end"]);
}

#[test]
fn errors_that_do_not_heal_end_at_once() {
    for (reply, exit, code) in [
        (http("401 Unauthorized"), 6, "KV-A0002"),
        (http("403 Forbidden"), 6, "KV-A0003"),
        (http("404 Not Found"), 7, "KV-N0001"),
        (Reply("200 OK", "<html>maintenance</html>".into()), 10, "KV-I0003"),
    ] {
        for args in [&WAIT[..], &["job", "log", "j1", "--follow", "--json"]] {
            // A stream that answers 200 with anything else is the server there.
            if code == "KV-I0003" && args[1] == "log" {
                continue;
            }
            let (srv, seen) = server(vec![(STATUS, vec![reply.clone()]), (STREAM, vec![reply.clone()])]);
            let o = koval(&srv, args);
            assert_eq!(o.status.code(), Some(exit), "{code} {args:?} {}", text(&o));
            assert_eq!(kinds(&o), ["error"], "{code} {args:?}");
            assert_eq!(docs(&o)[0]["code"], code);
            assert_eq!(seen.lock().unwrap().len(), 1, "{code} {args:?}");
        }
    }
}

#[test]
fn a_broken_log_route_does_not_hold_up_a_server_that_answers() {
    let (srv, seen) = server(vec![
        ("POST /build", vec![Reply("202 Accepted", r#"{"id":"j1"}"#.into())]),
        (STREAM, vec![http("502 Bad Gateway")]),
        (STATUS, vec![status("done", None)]),
    ]);
    let profile = std::env::temp_dir().join(format!("koval-wait-test-{}.json", std::process::id()));
    std::fs::write(&profile, serde_json::to_string(&schema::HardwareProfile::default()).unwrap()).unwrap();
    let started = std::time::Instant::now();
    let o = koval(&srv, &["build", "https://example.invalid/p", "--profile", profile.to_str().unwrap(), "--wait", "--json"]);
    std::fs::remove_file(&profile).unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(docs(&o).pop().unwrap()["type"], "result");
    assert!(started.elapsed() < Duration::from_secs(90) && count(&seen, STREAM) <= 6);
}

/// The identity provider and the server in one mock, with a service account.
fn with_service_account(name: &str, tokens: Vec<Step>, statuses: Vec<Step>) -> (Output, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let discovery = Reply("200 OK", format!(r#"{{"issuer":"{url}","token_endpoint":"{url}/token"}}"#));
    let seen = serve(listener, vec![("GET /.well-known/openid-configuration", vec![discovery]), ("POST /token", tokens), (STATUS, statuses)]);
    let secret = std::env::temp_dir().join(format!("koval-wait-test-{}-{name}", std::process::id()));
    std::fs::write(&secret, "s").unwrap();
    let o = command(&url, &WAIT)
        .env_remove("KOVAL_TOKEN")
        .env("KOVAL_OIDC_ISSUER", &url)
        .env("KOVAL_OIDC_CLIENT_ID", "ci")
        .env("KOVAL_OIDC_CLIENT_SECRET_FILE", &secret)
        .output()
        .unwrap();
    std::fs::remove_file(&secret).unwrap();
    (o, seen)
}

fn token(t: &str) -> Step {
    Reply("200 OK", format!(r#"{{"access_token":"{t}","expires_in":1}}"#))
}

#[test]
fn a_token_is_renewed_again_after_an_outage_longer_than_its_life() {
    let expired = || http("401 Unauthorized");
    let (o, _) = with_service_account(
        "again",
        vec![token("t")],
        vec![status("building", None), expired(), http("503 Service Unavailable"), expired(), status("done", None)],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(docs(&o).pop().unwrap()["type"], "result");
}

#[test]
fn an_identity_provider_that_fails_during_a_renewal_is_asked_again() {
    // The first token is for the start, the second for the wait.
    let (o, _) = with_service_account(
        "idp",
        vec![token("a"), token("b"), http("503 Service Unavailable"), Drop, token("c")],
        vec![status("building", None), http("401 Unauthorized"), status("done", None)],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(kinds(&o), ["status", "connection:lost", "connection:restored", "status", "result"]);
}
