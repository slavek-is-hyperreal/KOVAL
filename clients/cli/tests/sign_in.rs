//! Black-box tests of the stored login and of the webhook secret: several
//! `koval` at once, sign-out, and where a secret may come from.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A KOVAL server and an identity provider in one. The provider takes each
/// refresh token once.
struct World {
    base: String,
    /// `METHOD /path body` of every request.
    seen: Arc<Mutex<Vec<String>>>,
}

fn request(c: &mut std::net::TcpStream) -> Option<(String, String)> {
    let (mut buf, mut tmp) = (Vec::new(), [0u8; 4096]);
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_string();
            let length = head.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
            if buf.len() >= end + 4 + length {
                let first: Vec<&str> = head.split_whitespace().take(2).collect();
                return Some((first.join(" "), String::from_utf8_lossy(&buf[end + 4..]).to_string()));
            }
        }
        match c.read(&mut tmp) {
            Ok(n) if n > 0 => buf.extend_from_slice(&tmp[..n]),
            _ => return None,
        }
    }
}

impl World {
    fn start() -> World {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let current = Arc::new(Mutex::new(1));
        let (own, log) = (base.clone(), seen.clone());
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (mut c, own, log, current) = (c, own.clone(), log.clone(), current.clone());
                std::thread::spawn(move || {
                    let Some((what, body)) = request(&mut c) else { return };
                    log.lock().unwrap().push(format!("{what} {body}"));
                    let (status, answer) = match what.as_str() {
                        "GET /.well-known/openid-configuration" => (200, format!(r#"{{"issuer":"{own}","token_endpoint":"{own}/token","revocation_endpoint":"{own}/revoke"}}"#)),
                        "POST /token" => {
                            std::thread::sleep(Duration::from_millis(200));
                            let mut n = current.lock().unwrap();
                            if body.split('&').any(|f| f == format!("refresh_token=rt{n}")) {
                                *n += 1;
                                (200, format!(r#"{{"access_token":"at{n}","refresh_token":"rt{n}","expires_in":300}}"#))
                            } else {
                                (400, r#"{"error":"invalid_grant"}"#.to_string())
                            }
                        }
                        "POST /revoke" => (200, "{}".into()),
                        "GET /jobs" => (200, "[]".into()),
                        "POST /webhooks" => (201, r#"{"id":1}"#.into()),
                        _ => (404, "{}".into()),
                    };
                    let _ = write!(c, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                });
            }
        });
        World { base, seen }
    }

    fn hits(&self, what: &str) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|r| r.starts_with(what)).cloned().collect()
    }
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("koval-cli-signin-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A login of `issuer` whose access token has ended.
fn store_login(dir: &Path, issuer: &str) -> PathBuf {
    let p = dir.join("oidc-session.json");
    std::fs::write(&p, format!(r#"{{"issuer":"{issuer}","client_id":"koval-cli","refresh_token":"rt1"}}"#)).unwrap();
    p
}

fn koval(dir: &Path, server: &World, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    for k in ["KOVAL_TOKEN", "KOVAL_OIDC_CLIENT_ID", "KOVAL_OIDC_CLIENT_SECRET_FILE", "KOVAL_OIDC_CLI_CLIENT", "KOVAL_OIDC_SESSION", "KOVAL_OUTPUT"] {
        c.env_remove(k);
    }
    c.args(args).env("KOVAL_LANG", "en").env("KOVAL_CONFIG", dir.join("config.json")).env("KOVAL_SERVER", &server.base).env("KOVAL_OIDC_ISSUER", &server.base);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).to_string()
}

fn ok(o: &Output) {
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
}

#[test]
fn several_commands_at_once_keep_the_login() {
    let (w, d) = (World::start(), dir("together"));
    let session = store_login(&d, &w.base);
    let running: Vec<_> = (0..5).map(|_| koval(&d, &w, &["job", "list", "--json"]).spawn().unwrap()).collect();
    for c in running {
        ok(&c.wait_with_output().unwrap());
    }
    assert_eq!(w.hits("POST /token").len(), 1, "one refresh for all");
    assert!(std::fs::read_to_string(&session).unwrap().contains("\"rt2\""));
    let mut names: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["oidc-session.json", "oidc-session.json.lock"]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn sign_out_goes_to_the_provider_of_the_login() {
    let (old, new, d) = (World::start(), World::start(), dir("out"));
    let session = store_login(&d, &old.base);
    // the settings name another provider by now
    ok(&koval(&d, &new, &["logout", "--json"]).output().unwrap());
    assert!(!session.exists());
    assert_eq!(new.hits("POST"), Vec::<String>::new());
    let sent = old.hits("POST /revoke");
    assert!(sent.len() == 1 && sent[0].contains("token=rt1"), "{sent:?}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn sign_out_sends_nothing_over_plain_http() {
    let (w, d) = (World::start(), dir("out-http"));
    let session = store_login(&d, "http://idp.invalid/realms/k");
    let o = koval(&d, &w, &["logout", "--json"]).output().unwrap();
    assert_ne!(o.status.code(), Some(0));
    assert!(text(&o.stdout).contains("KV-A0014"), "{}", text(&o.stdout));
    assert!(!session.exists(), "the local login is removed all the same");
    assert_eq!(w.hits("POST"), Vec::<String>::new());
    std::fs::remove_dir_all(&d).unwrap();
}

const SECRET: &str = "0123456789abcdef0123456789abcdef";

fn webhook(d: &Path, w: &World, args: &[&str], stdin: Option<&str>) -> Output {
    let mut all = vec!["webhook", "create", "--url", "https://hook.example/x", "--json"];
    all.extend(args);
    let mut c = koval(d, w, &all);
    c.env("KOVAL_TOKEN", "t").stdin(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    // refused arguments end the command before it reads
    let _ = input.write_all(stdin.unwrap_or("").as_bytes());
    drop(input);
    child.wait_with_output().unwrap()
}

#[test]
fn a_webhook_secret_comes_from_a_file_or_standard_input() {
    let (w, d) = (World::start(), dir("hook"));
    let file = d.join("secret");
    std::fs::write(&file, format!("{SECRET}\n")).unwrap();
    let file = file.to_str().unwrap();
    for (args, stdin) in [(["--secret-file", file], None), (["--secret-file", "-"], Some(format!("{SECRET}\r\n")))] {
        let o = webhook(&d, &w, &args, stdin.as_deref());
        ok(&o);
        assert_eq!(text(&o.stderr), "");
        serde_json::from_slice::<serde_json::Value>(&o.stdout).expect("one document");
    }
    let sent = w.hits("POST /webhooks");
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|r| r.contains(&format!(r#""secret":"{SECRET}""#))), "{sent:?}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_older_way_to_give_a_webhook_secret_works_with_a_warning() {
    let (w, d) = (World::start(), dir("hook-old"));
    let o = webhook(&d, &w, &["--secret", SECRET], None);
    ok(&o);
    serde_json::from_slice::<serde_json::Value>(&o.stdout).expect("one document");
    let warning = text(&o.stderr);
    assert!(warning.contains("--secret-file") && !warning.contains(SECRET), "{warning}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_secret_that_cannot_be_used_is_refused_without_being_shown() {
    let (w, d) = (World::start(), dir("hook-bad"));
    let missing = d.join("none").to_str().unwrap().to_string();
    let long = "x".repeat(100_000);
    let cases: [(Vec<&str>, Option<&str>); 6] = [
        (vec![], None),
        (vec!["--secret", SECRET, "--secret-file", "-"], Some(SECRET)),
        (vec!["--secret-file", &missing], None),
        (vec!["--secret-file", "-"], Some("\n")),
        (vec!["--secret-file", "-"], Some("line-one\nline-two\n")),
        (vec!["--secret-file", "-"], Some(&long)),
    ];
    for (args, stdin) in cases {
        let o = webhook(&d, &w, &args, stdin);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        let all = text(&o.stdout) + &text(&o.stderr);
        assert!(!all.contains("line-one") && !all.contains(SECRET) && !all.contains("xxxx"), "{args:?}: {all}");
    }
    assert_eq!(w.hits("POST"), Vec::<String>::new());
    std::fs::remove_dir_all(&d).unwrap();
}
