//! `koval computer`: adding this computer as a second factor, on a terminal
//! of its own (a pseudo-terminal), against a stand-in server that checks the
//! signature.
#![cfg(target_os = "linux")]

use base64::Engine as _;
use koval_provenance::proof::{Act, ActProof, Person};
use std::io::{Read, Write};
use std::os::fd::{FromRawFd as _, OwnedFd};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PASSWORD: &str = "correct horse battery";
const CODE: &str = "ABCD-EFGH";
const ME: Person = Person { issuer: "https://id.example", subject: "ada" };

/// What the stand-in answers to the next requests to add a computer.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Check,
    /// As right after a start of the server.
    Wait,
    /// It takes the key, and the answer is lost.
    Lost,
    /// The answer is lost and the key was not taken.
    Gone,
}

struct World {
    base: String,
    /// What the server says its address is.
    address: Arc<Mutex<String>>,
    next: Arc<Mutex<Vec<Next>>>,
    bodies: Arc<Mutex<Vec<String>>>,
    keys: Arc<Mutex<Vec<String>>>,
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
        let w = World {
            address: Arc::new(Mutex::new(base.clone())),
            base,
            next: Default::default(),
            bodies: Default::default(),
            keys: Default::default(),
        };
        let (address, next, bodies, keys) = (w.address.clone(), w.next.clone(), w.bodies.clone(), w.keys.clone());
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let Some((what, body)) = request(&mut c) else { continue };
                let address = address.lock().unwrap().clone();
                let (status, answer) = match what.as_str() {
                    "GET /factors" => {
                        let all: Vec<_> = keys.lock().unwrap().iter().enumerate().map(|(i, k)| serde_json::json!({"id": i + 1, "kind": "computer", "name": "laptop", "key": k, "made_at": "2026-12-26T01:00:00+00:00", "used_at": null, "works": true})).collect();
                        (200, serde_json::json!({"schema": 1, "address": address, "person": {"issuer": ME.issuer, "subject": ME.subject}, "factors": all}))
                    }
                    "POST /factors/computers" => {
                        bodies.lock().unwrap().push(body.clone());
                        let now = {
                            let mut n = next.lock().unwrap();
                            if n.is_empty() { Next::Check } else { n.remove(0) }
                        };
                        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
                        let key = base64::engine::general_purpose::STANDARD.decode(v["key"].as_str().unwrap()).unwrap();
                        let proof = ActProof::read(v["proof"].as_str().unwrap()).unwrap();
                        let act = Act::Enrol { person: ME, name: v["name"].as_str().unwrap() };
                        let good = proof.signed_at(&key, &act, &address).is_ok();
                        let right = v["code"].as_str().unwrap().replace(['-', ' '], "").eq_ignore_ascii_case(&CODE.replace('-', ""));
                        let refused = |status, reason: &str| (status, serde_json::json!({"schema": 1, "code": "KV-A0003", "reason": reason, "message": "no", "wait": 1}));
                        match now {
                            Next::Wait => refused(429, "wait"),
                            Next::Gone => continue,
                            _ if !good => refused(403, "proof"),
                            _ if !right => refused(403, "code"),
                            _ => {
                                keys.lock().unwrap().push(proof.key_id().to_string());
                                if now == Next::Lost {
                                    continue;
                                }
                                (201, serde_json::json!({"schema": 1, "id": 1}))
                            }
                        }
                    }
                    _ => (404, serde_json::json!({})),
                };
                let answer = answer.to_string();
                let _ = write!(c, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
            }
        });
        w
    }
}

struct Dir(PathBuf);
impl Dir {
    fn new() -> Dir {
        let d = std::env::temp_dir().join(format!("koval-cli-computer-{}-{:?}", std::process::id(), Instant::now()).replace([' ', '{', '}', ':', ','], ""));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    /// The key files, with nothing else beside them.
    fn keys(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.0.join("keys")).map(|all| all.map(|f| f.unwrap().path()).collect()).unwrap_or_default()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn koval(d: &Path, w: &World, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    c.env_clear().env("PATH", "/usr/bin:/bin").env("HOME", d).env("KOVAL_LANG", "en").env("KOVAL_TOKEN", "a-token");
    c.env("KOVAL_CONFIG", d.join("config.json")).env("KOVAL_SERVER", &w.base).args(args);
    c
}

/// Runs `koval` with a terminal of its own. Each step waits for a text and
/// then types. Returns the exit code and all that stood on the terminal.
fn on_a_terminal(mut c: Command, steps: &[(&str, &str)]) -> (Option<i32>, String) {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: both are places for one descriptor; the rest may be null.
    assert_eq!(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }, 0);
    // SAFETY: openpty has just given them to us alone.
    let (master, slave) = unsafe { (std::fs::File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    c.stdin(slave.try_clone().unwrap()).stdout(slave.try_clone().unwrap()).stderr(slave.try_clone().unwrap());
    // SAFETY: only calls that are allowed between fork and exec.
    unsafe {
        c.pre_exec(|| if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = c.spawn().unwrap();
    drop((c, slave));
    let seen = Arc::new(Mutex::new(String::new()));
    let (mut from, into) = (master.try_clone().unwrap(), seen.clone());
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            into.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    });
    let (mut to, mut at) = (master, 0);
    let end = Instant::now() + Duration::from_secs(60);
    for (wait_for, typed) in steps {
        loop {
            let now = seen.lock().unwrap().clone();
            if let Some(i) = now[at..].find(wait_for) {
                at += i + wait_for.len();
                break;
            }
            assert!(child.try_wait().unwrap().is_none() && Instant::now() < end, "no {wait_for:?} in {now}");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The prompt stands before the terminal is read.
        std::thread::sleep(Duration::from_millis(100));
        to.write_all(typed.as_bytes()).unwrap();
        to.write_all(b"\r").unwrap();
    }
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(Instant::now() < end, "it does not end: {}", seen.lock().unwrap());
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(to);
    let _ = reader.join();
    let all = seen.lock().unwrap().clone();
    (status.code(), all)
}

const ADD: &[(&str, &str)] = &[("Password", PASSWORD), ("again", PASSWORD), ("administrator:", "abcd efgh")];

#[test]
fn this_computer_is_added() {
    let (w, d) = (World::start(), Dir::new());
    // Right after a start of the server it waits and signs anew.
    w.next.lock().unwrap().push(Next::Wait);
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add", "--name", "laptop"]), ADD);
    assert_eq!(code, Some(0), "{seen}");
    assert!(!seen.contains(PASSWORD), "{seen}");
    // The person sees which server, and whose password is not wanted.
    assert!(seen.contains(&w.base) && seen.contains("never asks for"), "{seen}");
    let files = d.keys();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0].metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(files[0].parent().unwrap().metadata().unwrap().permissions().mode() & 0o777, 0o700);
    let locked = koval_client::key::LockedKey::read(&files[0]).unwrap();
    assert_eq!((locked.server(), locked.id().to_string()), (w.base.as_str(), w.keys.lock().unwrap()[0].clone()));
    assert!(locked.unlock(PASSWORD).is_ok());
    let bodies = w.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    assert_ne!(bodies[0], bodies[1], "a new proof each time");
    assert!(!bodies.concat().contains(PASSWORD));

    let out = koval(&d.0, &w, &["computer", "list", "--json"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((&v["type"], &v["factors"][0]["this_computer"], &v["address"]), (&"factors".into(), &true.into(), &w.base.clone().into()), "{v}");
    // A second key for the same server is not made over the first one.
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), &[]);
    assert!(code != Some(0) && seen.contains("already has a key"), "{seen}");
}

/// An agent or a script gets an error at once, never a question.
#[test]
fn nothing_is_asked_without_a_person() {
    let (w, d) = (World::start(), Dir::new());
    for args in [&["computer", "add", "--json"][..], &["computer", "add", "--no-input"], &["computer", "add"]] {
        let mut c = koval(&d.0, &w, args);
        // SAFETY: allowed between fork and exec. No terminal at all.
        unsafe {
            c.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
        }
        let begun = Instant::now();
        let out = c.stdin(Stdio::piped()).output().unwrap();
        assert!(begun.elapsed() < Duration::from_secs(5));
        assert_eq!(out.status.code(), Some(2), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    assert!(d.keys().is_empty() && w.bodies.lock().unwrap().is_empty());
}

/// A server that names another address is not believed: a proof for that
/// address would be good there.
#[test]
fn another_address_is_shown_and_refused() {
    let (w, d) = (World::start(), Dir::new());
    *w.address.lock().unwrap() = "https://other.example".into();
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), &[]);
    assert!(code != Some(0) && seen.contains(&w.base) && seen.contains("https://other.example") && seen.contains("--tunnel"), "{seen}");
    assert!(d.keys().is_empty());
    // Meant, and both are shown.
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add", "--tunnel"]), ADD);
    assert!(code == Some(0) && seen.contains(&w.base) && seen.contains("https://other.example"), "{seen}");
    let locked = koval_client::key::LockedKey::read(&d.keys()[0]).unwrap();
    assert_eq!(locked.server(), "https://other.example");
    // From then on a difference is never silent, tunnel or not.
    *w.address.lock().unwrap() = "https://third.example".into();
    let out = koval(&d.0, &w, &["computer", "list"]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("ATTENTION") && said.contains("https://other.example") && said.contains("https://third.example"), "{said}");
}

#[test]
fn a_refusal_leaves_no_key_behind() {
    let (w, d) = (World::start(), Dir::new());
    let wrong = [("Password", PASSWORD), ("again", PASSWORD), ("administrator:", "WRON-GONE"), ("administrator:", "WRON-GTWO"), ("administrator:", "WRON-GTRE")];
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), &wrong);
    assert!(code != Some(0) && d.keys().is_empty(), "{seen}");
    assert_eq!(w.bodies.lock().unwrap().len(), 3, "three tries, and two of the five are left");
    // A typing error costs no new password.
    let once = [("Password", PASSWORD), ("again", PASSWORD), ("administrator:", "WRON-GONE"), ("administrator:", CODE)];
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), &once);
    assert!(code == Some(0) && d.keys().len() == 1, "{seen}");
}

#[test]
fn a_password_that_will_not_do_is_said_before_anything_is_sent() {
    let (w, d) = (World::start(), Dir::new());
    for (steps, says) in [(&[("Password", "too short"), ("again", "too short")][..], "too short"), (&[("Password", PASSWORD), ("again", "correct horse batterx")], "differ")] {
        let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), steps);
        assert!(code != Some(0) && seen.contains(says), "{seen}");
    }
    assert!(d.keys().is_empty() && w.bodies.lock().unwrap().is_empty());
}

/// When the answer is lost, the server is asked; when that does not help, the
/// key stays and the person is told how to find out.
#[test]
fn a_lost_answer_does_not_lose_the_key() {
    let (w, d) = (World::start(), Dir::new());
    w.next.lock().unwrap().push(Next::Lost);
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), ADD);
    assert!(code == Some(0) && d.keys().len() == 1, "it was taken: {seen}");

    let (w, d) = (World::start(), Dir::new());
    w.next.lock().unwrap().push(Next::Gone);
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), ADD);
    assert!(code != Some(0) && d.keys().len() == 1 && seen.contains("koval computer list"), "{seen}");
}

/// Ctrl+C at a password ends the command and gives the terminal back.
#[test]
fn an_interrupted_password_leaves_the_terminal_as_it_was() {
    let (w, d) = (World::start(), Dir::new());
    let script = format!("{} computer add; stty -a", env!("CARGO_BIN_EXE_koval"));
    let mut c = koval(&d.0, &w, &[]);
    let envs: Vec<_> = c.get_envs().map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned()))).collect();
    c = Command::new("sh");
    c.env_clear().args(["-c", &format!("trap : INT; {script}")]);
    c.envs(envs.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))));
    let (_, seen) = on_a_terminal(c, &[("Password", "\u{3}")]);
    let tail = &seen[seen.rfind("Password").unwrap()..];
    assert!(tail.contains(" echo ") && tail.contains(" icanon ") && !tail.contains("-echo ") && !tail.contains("-icanon"), "{seen}");
    assert!(d.keys().is_empty());
    // At the code the key is there already, and goes again.
    let (code, seen) = on_a_terminal(koval(&d.0, &w, &["computer", "add"]), &[("Password", PASSWORD), ("again", PASSWORD), ("administrator:", "ABC\u{3}")]);
    assert!(code.is_none() && d.keys().is_empty(), "{code:?} {seen}");
}
