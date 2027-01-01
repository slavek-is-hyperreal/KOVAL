//! `koval computer` from end to end: the code is made by root's command, the
//! server is the real program, and only the identity provider is a stand-in
//! that signs tokens with a key of its own.
#![cfg(target_os = "linux")]

#[path = "terminal/mod.rs"]
mod terminal;
/// The real panel at the real server.
#[path = "computer_server/panel.rs"]
mod panel;

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use ring::signature::{EcdsaKeyPair, KeyPair as _, ECDSA_P384_SHA384_FIXED_SIGNING};
use serde_json::{json, Value};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use terminal::{on_a_terminal, on_a_terminal_by, read_request, request, Dir};

const PASSWORD: &str = "correct horse battery";

/// The server's program lies beside `koval`: `cargo test --workspace` has
/// built both. Without the server's own tests nobody has built it yet.
fn server_program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let program = Path::new(env!("CARGO_BIN_EXE_koval")).with_file_name("server");
        if !program.exists() {
            let target = program.parent().and_then(Path::parent).unwrap();
            let built = Command::new(env!("CARGO")).args(["build", "--locked", "-p", "server", "--bin", "server", "--target-dir"]).arg(target).status().unwrap();
            assert!(built.success() && program.exists(), "build the server first: cargo build -p server");
        }
        program
    })
}

/// An identity provider with one key.
struct Provider {
    issuer: String,
    key: Arc<EcdsaKeyPair>,
    /// Who approves the next sign-in with a code (RFC 8628), at once.
    at_the_door: Arc<Mutex<String>>,
    /// People whose name begins with `new-` have no role, until they stand here.
    given: Arc<Mutex<Vec<String>>>,
}

/// An access token of this person, brought by the program `client`.
fn signed_token(key: &EcdsaKeyPair, issuer: &str, person: &str, client: &str, given: &Mutex<Vec<String>>) -> String {
    let known = !person.starts_with("new-") || given.lock().unwrap().iter().any(|p| p == person);
    let roles: &[&str] = if known { &["koval-admin"] } else { &[] };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let claims = json!({
        "iss": issuer, "aud": ["koval-api"], "sub": person, "azp": client, "typ": "Bearer", "iat": now, "exp": now + 300,
        "preferred_username": person, "resource_access": {"koval-api": {"roles": roles}},
    });
    let signed = format!("{}.{}", B64.encode(json!({"alg": "ES384", "kid": "k1"}).to_string()), B64.encode(claims.to_string()));
    let signature = key.sign(&ring::rand::SystemRandom::new(), signed.as_bytes()).unwrap();
    format!("{signed}.{}", B64.encode(signature))
}

/// `POST /token`: the panel's sign-in with a code, and its renewal. Each renewal
/// is good once. `koval` gets none: its sign-in is not renewed here.
fn token_answer(key: &EcdsaKeyPair, issuer: &str, body: &str, given: &Mutex<Vec<String>>) -> Option<Value> {
    let field = |name: &str| body.split('&').find_map(|kv| kv.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default().to_string();
    let person = [field("device_code"), field("refresh_token")].iter().find_map(|t| t.strip_prefix("of-").map(str::to_string))?;
    // Short, so that a test of a minute sees a renewal.
    Some(json!({"access_token": signed_token(key, issuer, &person, "koval-panel", given), "refresh_token": format!("of-{person}"), "expires_in": 60, "token_type": "Bearer"}))
}

impl Provider {
    fn start() -> Provider {
        let rng = ring::rand::SystemRandom::new();
        let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &rng).unwrap();
        let key = Arc::new(EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, made.as_ref(), &rng).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let issuer = format!("http://{}", l.local_addr().unwrap());
        let point = key.public_key().as_ref();
        let keys = json!({"keys": [{"kty": "EC", "use": "sig", "kid": "k1", "crv": "P-384", "alg": "ES384", "x": B64.encode(&point[1..49]), "y": B64.encode(&point[49..])}]});
        let about = json!({"issuer": issuer, "jwks_uri": format!("{issuer}/jwks"), "token_endpoint": format!("{issuer}/token"),
            "device_authorization_endpoint": format!("{issuer}/device"), "revocation_endpoint": format!("{issuer}/revoke")});
        let at_the_door = Arc::<Mutex<String>>::default();
        let given = Arc::<Mutex<Vec<String>>>::default();
        let (door, signs, named, has) = (at_the_door.clone(), key.clone(), issuer.clone(), given.clone());
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let Some((what, body)) = request(&mut c) else { continue };
                let (status, answer) = match what.as_str() {
                    "GET /jwks" => ("200 OK", keys.to_string()),
                    "POST /token" => match token_answer(&signs, &named, &body, &has) {
                        Some(t) => ("200 OK", t.to_string()),
                        None => ("400 Bad Request", r#"{"error":"invalid_grant"}"#.to_string()),
                    },
                    "POST /device" => ("200 OK", json!({"device_code": format!("of-{}", door.lock().unwrap()), "user_code": "ABCD", "verification_uri": format!("{named}/verify"), "expires_in": 600, "interval": 1}).to_string()),
                    _ => ("200 OK", about.to_string()),
                };
                let _ = write!(c, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
            }
        });
        Provider { issuer, key, at_the_door, given }
    }

    /// What a sign-in with `koval login` brings.
    fn token(&self, person: &str) -> String {
        signed_token(&self.key, &self.issuer, person, "koval-cli", &self.given)
    }
}

/// A server with its folders. Another start of it has the same ones.
struct Host {
    dir: Dir,
    provider: Provider,
}

struct Running {
    child: Child,
    port: u16,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

impl Host {
    fn new() -> Host {
        let dir = Dir::new();
        for sub in ["db", "tmp", "jobs", "artifacts", "keys", "phones"] {
            std::fs::create_dir_all(dir.0.join(sub)).unwrap();
        }
        for sub in ["keys", "phones"] {
            std::fs::set_permissions(dir.0.join(sub), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Host { dir, provider: Provider::start() }
    }

    fn start(&self, more: &[(&str, &str)]) -> Running {
        self.start_in(Command::new(server_program()), more)
    }

    /// The server in a user namespace in which the user of the test is root: so
    /// a command that this user types is root's for the server.
    fn start_for_root(&self, more: &[(&str, &str)]) -> Running {
        let mut c = Command::new("unshare");
        c.args(["--user", "--map-root-user"]).arg(server_program());
        self.start_in(c, more)
    }

    fn start_in(&self, mut c: Command, more: &[(&str, &str)]) -> Running {
        let at = |sub: &str| self.dir.0.join(sub);
        c.env_clear().env("PATH", "/usr/bin:/bin").env("TMPDIR", at("tmp")).env("KOVAL_DB", at("db/koval.db")).env("KOVAL_PROVENANCE_KEYS_DIR", at("keys")).env("KOVAL_PHONE_KEY_FILE", at("phones/phone.key"));
        c.env("KOVAL_ARTIFACTS_DIR", at("artifacts")).env("KOVAL_FC_JOBS_DIR", at("jobs")).env("KOVAL_OIDC_ISSUER", &self.provider.issuer);
        c.env("KOVAL_BIND", "127.0.0.1").env("KOVAL_PORT", "0").envs(more.iter().copied());
        let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (sender, lines) = mpsc::channel();
        for out in [Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stderr.take().unwrap())] {
            let sender = sender.clone();
            std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(sender.send(l))));
        }
        drop(sender);
        let mut running = Running { child, port: 0 };
        let mut said = String::new();
        while running.port == 0 {
            let line = lines.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("the server does not start: {said}"));
            if line.contains("API listening") {
                let digits: String = line.rsplit(':').next().unwrap().chars().take_while(char::is_ascii_digit).collect();
                running.port = digits.parse().unwrap_or_else(|_| panic!("no port in {line}"));
            }
            said += &line;
            said.push('\n');
        }
        running
    }

    /// `server admin ...` as root types it: the database, and nothing else of
    /// the server's settings.
    fn admin(&self, args: &[&str]) -> Command {
        let mut c = Command::new(server_program());
        c.env_clear().env("PATH", "/usr/bin:/bin").env("KOVAL_LANG", "en").env("KOVAL_DB", self.dir.0.join("db/koval.db"));
        c.current_dir(self.dir.0.join("tmp")).arg("admin").args(args);
        c
    }

    fn code(&self, person: &str) -> (String, String) {
        let out = self.admin(&["factor", "code", "--person", person]).output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        let code = said.split_whitespace().find(|w| w.len() == 9 && w.as_bytes()[4] == b'-' && w.bytes().all(|b| b == b'-' || b.is_ascii_uppercase() || b.is_ascii_digit()));
        (code.unwrap_or_else(|| panic!("no code: {said}")).to_string(), said)
    }

    /// Everything the server keeps, but for its key of codes.
    fn all_it_keeps(&self) -> Vec<u8> {
        fn add(dir: &Path, all: &mut Vec<u8>) {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                if f.file_type().unwrap().is_dir() {
                    add(&f.path(), all);
                } else {
                    all.extend(std::fs::read(f.path()).unwrap_or_default());
                }
            }
        }
        let mut all = Vec::new();
        add(&self.dir.0.join("db"), &mut all);
        all
    }

    fn log_has(&self, what: &str) -> bool {
        (0..300).any(|_| {
            let found = self.all_it_keeps().windows(what.len()).any(|w| w == what.as_bytes());
            if !found {
                std::thread::sleep(Duration::from_millis(100));
            }
            found
        })
    }

    /// `koval` of this person on a computer of theirs, which reaches the server
    /// at this port.
    fn koval(&self, home: &Dir, port: u16, person: &str, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
        c.env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &home.0).env("KOVAL_LANG", "en").env("KOVAL_TOKEN", self.provider.token(person));
        c.env("KOVAL_CONFIG", home.0.join("config.json")).env("KOVAL_SERVER", format!("http://127.0.0.1:{port}")).args(args);
        c
    }

    fn list(&self, home: &Dir, port: u16, person: &str) -> Value {
        let out = self.koval(home, port, person, &["computer", "list", "--json"]).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }
}

/// What the tunnel does with the answer that a computer was added.
const PASS: u8 = 0;
/// It is lost, once.
const LOSE: u8 = 1;
/// It is lost, and from then on nothing goes through.
const BREAK: u8 = 2;
const BROKEN: u8 = 3;

/// Another way to the server, as `ssh -L` makes one. Returns its near end.
fn tunnel(to: u16, how: Arc<AtomicU8>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            if how.load(Ordering::SeqCst) == BROKEN {
                continue;
            }
            // One request for each connection.
            let Some((head, body)) = read_request(&mut c) else { continue };
            let mut server = TcpStream::connect(("127.0.0.1", to)).unwrap();
            server.write_all(format!("{head}\r\nconnection: close\r\n\r\n").as_bytes()).unwrap();
            server.write_all(&body).unwrap();
            let mut answer = Vec::new();
            server.read_to_end(&mut answer).unwrap();
            if answer.starts_with(b"HTTP/1.1 201") && how.load(Ordering::SeqCst) != PASS {
                how.store(if how.load(Ordering::SeqCst) == BREAK { BROKEN } else { PASS }, Ordering::SeqCst);
                continue;
            }
            let _ = c.write_all(&answer);
        }
    });
    port
}

fn typed(code: &str) -> [(&'static str, &str); 3] {
    [("Password", PASSWORD), ("again", PASSWORD), ("administrator:", code)]
}

#[test]
fn from_roots_code_to_a_computer_in_the_list() {
    let (h, laptop, other) = (Host::new(), Dir::new(), Dir::new());
    let server = h.start(&[]);
    let (code, said) = h.code("ada");
    assert!(said.contains("koval computer add") && said.contains(&format!("http://127.0.0.1:{}", server.port)), "{said}");
    assert!(!said.contains("NOT USABLE"), "{said}");
    assert_eq!(h.list(&laptop, server.port, "ada")["count"], 0);
    // What root's command wants to know about the person.
    let out = h.koval(&laptop, server.port, "ada", &["computer", "list"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("one-time code: ada\n"), "{out:?}");

    // One typing error, then the code as people type it.
    let easy = code.to_lowercase().replace('-', " ");
    let steps = [("Password", PASSWORD), ("again", PASSWORD), ("administrator:", "WRON-GONE"), ("administrator:", easy.as_str())];
    let (exit, seen) = on_a_terminal(h.koval(&laptop, server.port, "ada", &["computer", "add", "--name", "laptop"]), &steps);
    assert_eq!(exit, Some(0), "{seen}");
    assert!(!seen.contains(PASSWORD), "{seen}");
    let v = h.list(&laptop, server.port, "ada");
    let f = &v["factors"][0];
    assert_eq!((&v["count"], &f["name"], &f["works"], &f["this_computer"]), (&json!(1), &json!("laptop"), &json!(true), &json!(true)), "{v}");
    assert!(koval_client::key::LockedKey::read(&laptop.keys()[0]).unwrap().unlock(PASSWORD).is_ok());

    // Nobody else sees it, and the code is used up.
    assert_eq!(h.list(&other, server.port, "eva")["count"], 0);
    let c = code.as_str();
    let wrong = [("Password", PASSWORD), ("again", PASSWORD), ("administrator:", c), ("administrator:", c), ("administrator:", c)];
    let (exit, seen) = on_a_terminal(h.koval(&other, server.port, "ada", &["computer", "add"]), &wrong);
    assert!(exit != Some(0) && other.keys().is_empty(), "{seen}");
    assert_eq!(h.list(&other, server.port, "ada")["count"], 1);

    // It is told, and neither code nor password is kept anywhere.
    assert!(h.log_has("\"factor.added\"") && h.log_has("\"factor.denied\""));
    let kept = h.all_it_keeps();
    for secret in [code.clone(), code.replace('-', ""), easy, PASSWORD.to_string()] {
        assert!(!kept.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret}");
    }
    // Another start of the server knows the computer.
    drop(server);
    let server = h.start(&[]);
    assert_eq!(h.list(&laptop, server.port, "ada")["factors"][0]["key"], f["key"]);
}

#[test]
fn through_a_tunnel_both_addresses_are_shown_and_a_later_change_is_told() {
    let (h, laptop) = (Host::new(), Dir::new());
    let server = h.start(&[]);
    let near = tunnel(server.port, Default::default());
    let (here, there) = (format!("http://127.0.0.1:{near}"), format!("http://127.0.0.1:{}", server.port));
    let (code, said) = h.code("ada");
    assert!(said.contains("ssh -L"), "{said}");
    let (exit, seen) = on_a_terminal(h.koval(&laptop, near, "ada", &["computer", "add"]), &[]);
    assert!(exit != Some(0) && seen.contains(&here) && seen.contains(&there) && seen.contains("--tunnel"), "{seen}");
    let (exit, seen) = on_a_terminal(h.koval(&laptop, near, "ada", &["computer", "add", "--tunnel"]), &typed(&code));
    assert!(exit == Some(0) && seen.contains(&here) && seen.contains(&there), "{seen}");
    let made_for = koval_client::key::LockedKey::read(&laptop.keys()[0]).unwrap().server().to_string();
    // The server's identity stands on both screens.
    let identity = made_for.strip_prefix(&format!("{there}#")).unwrap();
    assert!(seen.contains(identity) && said.contains(identity), "{seen}");
    assert_eq!(h.list(&laptop, near, "ada")["factors"][0]["works"], true);

    // The server has another address now: the key is of no use there.
    drop(server);
    let server = h.start(&[("KOVAL_PUBLIC_URL", "https://koval.example")]);
    let near_again = tunnel(server.port, Default::default());
    // The same place on this computer, so the same key file.
    std::fs::rename(&laptop.keys()[0], laptop.0.join(format!("keys/http___127.0.0.1_{near_again}.key"))).unwrap();
    let v = h.list(&laptop, near_again, "ada");
    assert_eq!((&v["factors"][0]["works"], &v["key_made_for"], &v["address"]), (&json!(false), &json!(made_for), &json!("https://koval.example")), "{v}");
    let out = h.koval(&laptop, near_again, "ada", &["computer", "list"]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("ATTENTION") && said.contains(&there) && said.contains("https://koval.example"), "{said}");
}

/// The code is not even asked for.
#[test]
fn a_server_of_another_address_gets_no_code() {
    let (h, laptop) = (Host::new(), Dir::new());
    let server = h.start(&[("KOVAL_PUBLIC_URL", "https://koval.example")]);
    let (_, said) = h.code("ada");
    assert!(said.contains("https://koval.example") && !said.contains("ssh -L"), "{said}");
    let (exit, seen) = on_a_terminal(h.koval(&laptop, server.port, "ada", &["computer", "add"]), &[]);
    assert!(exit != Some(0) && seen.contains("https://koval.example") && seen.contains(&format!("http://127.0.0.1:{}", server.port)), "{seen}");
    assert!(laptop.keys().is_empty());
    assert_eq!(h.list(&laptop, server.port, "ada")["count"], 0);
}

#[test]
fn an_answer_lost_on_the_way_is_found_out() {
    let (h, laptop, desktop) = (Host::new(), Dir::new(), Dir::new());
    let server = h.start(&[]);
    let near = tunnel(server.port, Arc::new(AtomicU8::new(LOSE)));
    let code = h.code("ada").0;
    let (exit, seen) = on_a_terminal(h.koval(&laptop, near, "ada", &["computer", "add", "--tunnel"]), &typed(&code));
    assert!(exit == Some(0) && laptop.keys().len() == 1, "the server says that it has the key: {seen}");
    assert_eq!(h.list(&laptop, near, "ada")["count"], 1);

    // Nor can it be asked: the key stays, and the person is told what to do.
    let near = tunnel(server.port, Arc::new(AtomicU8::new(BREAK)));
    let code = h.code("ada").0;
    let (exit, seen) = on_a_terminal(h.koval(&desktop, near, "ada", &["computer", "add", "--tunnel"]), &typed(&code));
    assert!(exit != Some(0) && desktop.keys().len() == 1 && seen.contains("koval computer list"), "{seen}");
    // Later it turns out that it was taken.
    std::fs::rename(&desktop.keys()[0], desktop.0.join(format!("keys/http___127.0.0.1_{}.key", server.port))).unwrap();
    let v = h.list(&desktop, server.port, "ada");
    assert_eq!((&v["count"], &v["factors"][1]["this_computer"]), (&json!(2), &json!(true)), "{v}");
}

/// Adds this home folder's computer.
fn added(h: &Host, home: &Dir, port: u16, person: &str) {
    let code = h.code(person).0;
    let (exit, seen) = on_a_terminal(h.koval(home, port, person, &["computer", "add"]), &typed(&code));
    assert_eq!(exit, Some(0), "{seen}");
}

fn said(mut c: Command) -> (Option<i32>, Value) {
    let out = c.output().unwrap();
    let both = [out.stdout, out.stderr].concat();
    (out.status.code(), serde_json::from_slice(&both).unwrap_or_else(|_| String::from_utf8_lossy(&both).into()))
}

#[test]
fn an_opened_part_signs_for_other_commands_until_it_is_locked() {
    let (h, laptop, other) = (Host::new(), Dir::new(), Dir::new());
    let server = h.start(&[]);
    let port = server.port;
    let run = |home: &Dir, args: &[&str]| said(h.koval(home, port, "ada", args));
    // Not before the computer is added, and never without a person.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["unlock"]), &[]);
    assert!(exit != Some(0) && seen.contains("koval computer add"), "{seen}");
    added(&h, &laptop, port, "ada");
    assert_eq!(run(&laptop, &["unlock", "--json"]).0, Some(2));
    // A wrong password opens nothing.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["unlock"]), &[("Password", "another long password")]);
    assert!(exit != Some(0) && !seen.contains("another long password"), "{seen}");
    assert_eq!(run(&laptop, &["lock", "--json"]).1["was_open"], false);

    // For reading: the server refuses contents of others to the signed request,
    // so it is the open part that signs here.
    assert_eq!(run(&laptop, &["log", "--all", "--json"]).0, Some(0));
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["unlock", "--read-only"]), &[("Password", PASSWORD)]);
    assert!(exit == Some(0) && !seen.contains(PASSWORD), "{seen}");
    assert_eq!(run(&laptop, &["token", "list", "--json"]).0, Some(0));
    let (exit, v) = run(&laptop, &["log", "--all", "--json"]);
    assert!(exit == Some(6) && v.to_string().contains("reading lists"), "{v}");
    // Another home folder has another part, that is none.
    assert_eq!(run(&other, &["log", "--all", "--json"]).0, Some(0));
    assert_eq!(run(&other, &["lock", "--json"]).1["was_open"], false);

    // Opened again, in its place.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["unlock"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    assert_eq!(run(&laptop, &["log", "--all", "--json"]).0, Some(0));
    assert!(h.log_has("\"part.opened\""));
    // The socket is for its owner alone.
    let folder = laptop.0.join("run");
    assert_eq!(folder.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing half-made stays");

    // The server forgets it with a restart, and that is said, not passed over.
    drop(server);
    let server = h.start(&[("KOVAL_PORT", &port.to_string())]);
    assert_eq!(server.port, port);
    let (exit, v) = run(&laptop, &["token", "list", "--json"]);
    assert!(exit == Some(6) && v.to_string().contains("koval unlock"), "{v}");
    assert_eq!(run(&laptop, &["lock", "--json"]).1["was_open"], true);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    assert_eq!(run(&laptop, &["token", "list", "--json"]).0, Some(0));
}

/// The six digits by RFC 6238, as a phone calculates them.
fn digits(base32: &str) -> String {
    digits_at(base32, step_now())
}

/// The number of the 30 seconds that a phone shows one code for.
fn step_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 30
}

fn digits_at(base32: &str, step: u64) -> String {
    let (mut bits, mut have, mut key) = (0u64, 0, Vec::new());
    for c in base32.bytes() {
        bits = bits << 5 | b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".iter().position(|a| *a == c).unwrap() as u64;
        have += 5;
        if have >= 8 {
            have -= 8;
            key.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    let tag = ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &key), &step.to_be_bytes());
    let t = tag.as_ref();
    let at = usize::from(t[19] & 15);
    format!("{:06}", (u32::from_be_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]) & 0x7fff_ffff) % 1_000_000)
}

/// The real `koval` and the real server: a phone from root's code to the list,
/// and away again. The digits come from the secret on the screen.
#[test]
fn a_phone_is_set_up_and_removed() {
    let (h, home) = (Host::new(), Dir::new());
    let server = h.start(&[]);
    let (code, _) = h.code("anna");
    // Not at a terminal: an error at once.
    assert_eq!(said(h.koval(&home, server.port, "anna", &["phone", "add", "--json"])).0, Some(2));
    // Three wrong ones: nothing is set up, and the code is used.
    let (exit, seen) = on_a_terminal(h.koval(&home, server.port, "anna", &["phone", "add"]), &[("administrator:", code.as_str()), ("shows now:", "000000"), ("shows now:", "000000"), ("shows now:", "000000")]);
    assert!(exit != Some(0) && seen.contains("otpauth://totp/") && seen.contains("nothing was set up"), "{seen}");
    assert_eq!(h.list(&home, server.port, "anna")["factors"].as_array().unwrap().len(), 0);
    // As a person does it: the digits come from the secret on the screen, typed
    // when they are asked for, after one mistake.
    let secret_in = |seen: &str| seen.rsplit("secret=").next().unwrap().split('&').next().unwrap().to_string();
    let add = |code: &str| {
        let mut steps: Vec<(&str, terminal::Answer)> = Vec::new();
        let (code, right) = (code.to_string(), |seen: &str| digits(&secret_in(seen)));
        let first = move |_: &str| code.clone();
        steps.extend([("administrator:", &first as terminal::Answer), ("shows now:", &|_| "12 34".into()), ("shows now:", &right)]);
        on_a_terminal_by(h.koval(&home, server.port, "anna", &["phone", "add"]), &steps)
    };
    let (exit, seen) = add(&h.code("anna").0);
    assert!(exit == Some(0) && seen.contains("That is not it"), "{seen}");
    let secret = secret_in(&seen);
    let list = h.list(&home, server.port, "anna");
    assert_eq!((&list["factors"][0]["kind"], &list["factors"][0]["works"], &list["factors"][0]["off"]), (&json!("phone"), &json!(true), &json!(false)));
    // To remove it takes an open part, here of a computer.
    let (exit, v) = said(h.koval(&home, server.port, "anna", &["phone", "remove", "--json"]));
    assert!(exit != Some(0) && v.to_string().contains("koval unlock"), "{v}");
    added(&h, &home, server.port, "anna");
    let (exit, seen) = on_a_terminal(h.koval(&home, server.port, "anna", &["unlock"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    assert_eq!(said(h.koval(&home, server.port, "anna", &["phone", "remove", "--json"])).0, Some(0));
    assert_eq!(h.list(&home, server.port, "anna")["factors"].as_array().unwrap().len(), 1);
    // A part that is open for reading only is not in the way of a new phone.
    let (exit, seen) = on_a_terminal(h.koval(&home, server.port, "anna", &["unlock", "--read-only"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    let (exit, seen) = add(&h.code("anna").0);
    assert_eq!(exit, Some(0), "{seen}");
    assert_eq!(h.list(&home, server.port, "anna")["factors"].as_array().unwrap().len(), 2);
    // The secret is nowhere the server keeps something.
    let all = h.all_it_keeps();
    let kept = secret.as_bytes();
    assert!(!all.windows(kept.len()).any(|w| w == kept));
}

#[test]
fn a_computer_is_removed_with_its_key() {
    let (h, laptop, desktop) = (Host::new(), Dir::new(), Dir::new());
    let server = h.start(&[]);
    let run = |home: &Dir, args: &[&str]| said(h.koval(home, server.port, "ada", args));
    added(&h, &laptop, server.port, "ada");
    added(&h, &desktop, server.port, "ada");
    let id = |home: &Dir| run(home, &["computer", "list", "--json"]).1["factors"].as_array().unwrap().iter().find(|f| f["this_computer"] == true).unwrap()["id"].to_string();
    let (first, second) = (id(&laptop), id(&desktop));
    // Not without the part, and what to do is said.
    let (exit, v) = run(&laptop, &["computer", "remove", &second, "--json"]);
    assert!(exit != Some(0) && v.to_string().contains("koval unlock"), "{v}");
    let (exit, seen) = on_a_terminal(h.koval(&laptop, server.port, "ada", &["unlock"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    // Another one of one's own: its file is not here.
    let (exit, v) = run(&laptop, &["computer", "remove", &second, "--json"]);
    assert_eq!((exit, &v["key_deleted"]), (Some(0), &json!(false)), "{v}");
    assert_eq!(desktop.keys().len(), 1);
    // This one is the last of the last administrator: it stays, with its key.
    let (exit, v) = run(&laptop, &["computer", "remove", &first, "--json"]);
    assert!(exit != Some(0) && laptop.keys().len() == 1, "{v}");
    // With another one the key goes too, and the part is closed.
    std::fs::remove_file(&desktop.keys()[0]).unwrap();
    added(&h, &desktop, server.port, "ada");
    let (exit, v) = run(&laptop, &["computer", "remove", &first, "--json"]);
    assert_eq!((exit, &v["key_deleted"]), (Some(0), &json!(true)), "{v}");
    assert!(laptop.keys().is_empty());
    assert_eq!(run(&laptop, &["lock", "--json"]).1["was_open"], false);
}

/// `koval admin notices` with the real server: shown, looked at, more of one
/// and less of another, also while a part is open that may only read.
#[test]
fn notices_are_read_and_set_at_a_terminal() {
    let (h, home) = (Host::new(), Dir::new());
    let server = h.start(&[]);
    added(&h, &home, server.port, "ada");
    let run = |args: &[&str]| said(h.koval(&home, server.port, "ada", args));
    let at = |args: &[&str]| on_a_terminal(h.koval(&home, server.port, "ada", args), &[]);
    let left = || run(&["admin", "notices", "--json"]).1;
    // The server's thread hands out every two seconds.
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while !left().to_string().contains("Added as YOUR second factor") {
        assert!(std::time::Instant::now() < end, "{}", left());
        std::thread::sleep(Duration::from_millis(200));
    }
    // Without the part open, or with one that may only read, it is shown and stays.
    for unlock in [None, Some("--read-only")] {
        if let Some(how) = unlock {
            assert_eq!(on_a_terminal(h.koval(&home, server.port, "ada", &["unlock", how]), &[("Password", PASSWORD)]).0, Some(0));
        }
        let (exit, seen) = at(&["admin", "notices"]);
        assert!(exit == Some(0) && seen.contains("Added as YOUR second factor: computer") && seen.contains("koval unlock, then koval admin notices"), "{unlock:?}: {seen}");
    }
    // More, or less of what is quiet from the start: at once.
    assert_eq!(run(&["admin", "notices", "set", "waiting", "daily", "--json"]).0, Some(0));
    // Less of what is told at once: only asked for.
    let (exit, v) = run(&["admin", "notices", "set", "acts", "daily", "--json"]);
    assert_eq!((exit, &v["type"]), (Some(13), &json!("act_asked")), "{v}");
    let way = |reason: &str| run(&["admin", "notices", "settings", "--json"]).1["choices"].as_array().unwrap().iter().find(|c| c["reason"] == reason).unwrap()["way"].clone();
    assert_eq!((way("waiting"), way("acts")), (json!("daily"), json!("now")));
    let number = v["number"].as_str().unwrap().to_string();
    let word = |seen: &str| seen.rsplit("Type ").next().unwrap().split(" to approve").next().unwrap().to_string();
    let (exit, seen) = on_a_terminal_by(h.koval(&home, server.port, "ada", &["approve", &number]), &[("Password", &|_| PASSWORD.into()), ("Enter alone", &word)]);
    assert!(exit == Some(0) && seen.contains("Until now: at once, by mail. From now on: in the daily summary."), "{seen}");
    assert_eq!(way("acts"), json!("daily"));
    // The act is named after every command until she has looked at it.
    let warned = || String::from_utf8_lossy(&h.koval(&home, server.port, "ada", &["job", "list"]).output().unwrap().stderr).contains("koval admin notices");
    assert!(warned());
    let (exit, seen) = on_a_terminal(h.koval(&home, server.port, "ada", &["unlock"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    let (_, seen) = at(&["admin", "notices"]);
    assert!(seen.contains("notice.lower") && seen.contains("approved in YOUR name") && !seen.contains("this is shown again"), "{seen}");
    assert!(!warned());
    assert_eq!(left()["acts"], json!([]));
}

/// The provider has ended the sign-in: nothing goes on being signed for it.
#[test]
fn a_sign_in_that_is_not_renewed_closes_the_part() {
    let (h, laptop) = (Host::new(), Dir::new());
    let server = h.start(&[]);
    added(&h, &laptop, server.port, "ada");
    let (exit, seen) = on_a_terminal(h.koval(&laptop, server.port, "ada", &["unlock"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    let session = laptop.0.join("session.json");
    std::fs::write(&session, json!({"issuer": h.provider.issuer, "client_id": "koval-cli", "access_token": "over", "access_expires_at": 1, "refresh_token": "gone"}).to_string()).unwrap();
    std::fs::set_permissions(&session, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut c = h.koval(&laptop, server.port, "ada", &["token", "list", "--json"]);
    c.env_remove("KOVAL_TOKEN").env("KOVAL_OIDC_SESSION", &session).env("KOVAL_OIDC_ISSUER", &h.provider.issuer);
    let (exit, v) = said(c);
    assert!(exit == Some(6) && v.to_string().contains("KV-A0011"), "{v}");
    assert_eq!(std::fs::read_dir(laptop.0.join("run")).unwrap().count(), 0);
    let (_, v) = said(h.koval(&laptop, server.port, "ada", &["lock", "--json"]));
    assert_eq!(v["was_open"], false);
}

impl Host {
    /// The account of somebody who has signed in once, and is blocked now.
    fn blocked(&self, port: u16, person: &str) -> String {
        assert_eq!(said(self.koval(&Dir::new(), port, person, &["job", "list", "--json"])).0, Some(0));
        let home = Dir::new();
        let v = said(self.koval(&home, port, "ada", &["token", "list", "--json"])).1;
        let id = v["tokens"].as_array().unwrap().iter().find(|t| t["name"].as_str().unwrap().ends_with(person)).unwrap()["id"].to_string();
        assert_eq!(said(self.koval(&home, port, "ada", &["token", "delete", &id, "--json"])).0, Some(0));
        id
    }
    fn works(&self, port: u16, person: &str) -> bool {
        said(self.koval(&Dir::new(), port, person, &["job", "list", "--json"])).0 == Some(0)
    }
}

fn number_of(v: &Value) -> String {
    v["number"].as_str().unwrap_or_else(|| panic!("{v}")).to_string()
}

#[test]
fn a_dangerous_act_from_asking_to_its_end() {
    let (h, laptop, script) = (Host::new(), Dir::new(), Dir::new());
    let server = h.start(&[]);
    let port = server.port;
    added(&h, &laptop, port, "ada");
    let eva = h.blocked(port, "eva");
    // A program without the key asks; that is no success, and does nothing.
    let (exit, v) = said(h.koval(&script, port, "ada", &["act", "ask", "rights.grant", &eva, "--json"]));
    assert_eq!(exit, Some(13), "{v}");
    let number = number_of(&v);
    assert!(!h.works(port, "eva"));
    // Nor can it approve, and never without a person.
    assert_eq!(said(h.koval(&laptop, port, "ada", &["approve", &number, "--json"])).0, Some(2));
    // Another person has no such act.
    let other = Dir::new();
    added(&h, &other, port, "bob");
    let (exit, seen) = on_a_terminal(h.koval(&other, port, "bob", &["approve", &number]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(7), "{seen}");
    // It is listed for its own person.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve"]), &[("Password", PASSWORD)]);
    assert!(exit == Some(0) && seen.contains(&number) && seen.contains("rights.grant"), "{seen}");
    // Enter alone does nothing. The word is in the prompt.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number]), &[("Password", PASSWORD), ("Enter alone", "")]);
    assert!(exit == Some(0) && seen.contains("can sign in and work again") && !h.works(port, "eva"), "{seen}");
    let word = seen.split("Type ").nth(1).unwrap().split(" to approve").next().unwrap().to_string();
    // Ended also when the test fails before.
    let mut waits = Running { child: h.koval(&script, port, "ada", &["act", "wait", &number, "--json"]).stdout(Stdio::piped()).spawn().unwrap(), port: 0 };
    // A wrong word first; it is said and costs nothing.
    let steps = [("Password", PASSWORD), ("Enter alone", "account 1 AAAA"), ("not the word", "")];
    let (_, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number]), &steps);
    assert!(!h.works(port, "eva"), "{seen}");
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number]), &[("Password", PASSWORD), ("Enter alone", &word)]);
    assert!(exit == Some(0) && seen.contains("it is done"), "{seen}");
    assert!(h.works(port, "eva"));
    let mut out = String::new();
    waits.child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((waits.child.wait().unwrap().code(), &v["status"]), (Some(0), &json!("approved")), "{v}");
    assert!(h.log_has("\"act.done\""));
}

#[test]
fn an_act_is_refused_or_disowned() {
    let (h, laptop, script) = (Host::new(), Dir::new(), Dir::new());
    let server = h.start(&[]);
    let port = server.port;
    added(&h, &laptop, port, "ada");
    let eva = h.blocked(port, "eva");
    let ask = || said(h.koval(&script, port, "ada", &["act", "ask", "rights.grant", &eva, "--json"]));
    let number = number_of(&ask().1);
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number, "--refuse"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    let (exit, v) = said(h.koval(&script, port, "ada", &["act", "wait", &number, "--json"]));
    assert_eq!((exit, &v["status"]), (Some(5), &json!("refused")), "{v}");
    let number = number_of(&ask().1);
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number, "--not-mine"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    let (exit, v) = ask();
    assert!(exit == Some(6) && v.to_string().contains("did not ask"), "stopped for a day: {v}");
    assert!(!h.works(port, "eva"));
    // With an open part the list needs no password, and one waits also for an
    // act that was asked for without it.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["unlock"]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(0), "{seen}");
    let v = said(h.koval(&laptop, port, "ada", &["approve", "--json"])).1;
    assert_eq!(v["count"], 0, "{v}");
    let (exit, v) = said(h.koval(&laptop, port, "ada", &["act", "wait", &number, "--json"]));
    assert_eq!((exit, &v["status"]), (Some(5), &json!("refused")), "{v}");
    // The part that `koval approve` opens for itself ends with it: a server
    // keeps four of a person, and more would close the one opened by hand.
    let (_, v) = said(h.koval(&laptop, port, "ada", &["act", "ask", "rights.grant", &eva, "--json"]));
    let number = number_of(&v);
    for _ in 0..4 {
        let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number]), &[("Password", PASSWORD), ("Enter alone", "")]);
        assert_eq!(exit, Some(0), "{seen}");
    }
    let (exit, v) = said(h.koval(&laptop, port, "ada", &["approve", "--json"]));
    assert_eq!((exit, &v["count"]), (Some(0), &json!(1)), "{v}");
}

/// Another server behind the same tunnel has the same loopback address, and is
/// another one all the same.
#[test]
fn a_tunnel_to_another_server_is_noticed() {
    let (one, two, laptop) = (Host::new(), Host::new(), Dir::new());
    let server = one.start(&[]);
    let port = server.port;
    let code = one.code("ada").0;
    let (exit, seen) = on_a_terminal(one.koval(&laptop, port, "ada", &["computer", "add"]), &typed(&code));
    assert_eq!(exit, Some(0), "{seen}");
    drop(server);
    let server = two.start(&[("KOVAL_PORT", &port.to_string())]);
    assert_eq!(server.port, port);
    let out = two.koval(&laptop, port, "ada", &["computer", "list"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("ATTENTION"), "{out:?}");
    // The key is not used there, and its password not asked for.
    for args in [&["unlock"][..], &["approve", "482913"]] {
        let (exit, seen) = on_a_terminal(two.koval(&laptop, port, "ada", args), &[]);
        assert!(exit != Some(0) && seen.contains("was made for") && !seen.contains("Password"), "{seen}");
    }
}

/// Before the password is sent, nobody else of this user can read the memory
/// of the process that will hold the key.
#[test]
fn the_helper_is_private_before_it_is_told_anything() {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    let mut child = c.arg("__helper").env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let start = json!({"file": "/nonexistent/x.key", "socket": "/nonexistent/x.sock", "issuer": "i", "subject": "s", "read_only": false});
    let mut to = child.stdin.take().unwrap();
    writeln!(to, "{start}").unwrap();
    let mut answers = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    answers.read_line(&mut line).unwrap();
    assert_eq!(line, "\"private\"\n");
    // The kernel gives such a process's files to root (proc(5), /proc/pid).
    // SAFETY: geteuid has no arguments and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        assert!(std::fs::read(format!("/proc/{}/environ", child.id())).is_err());
    }
    writeln!(to, "a password").unwrap();
    line.clear();
    answers.read_line(&mut line).unwrap();
    assert!(line.contains("\"no\""), "{line}");
    child.wait().unwrap();
}

/// The staying process behind `socket` signs `GET /acts` for this token.
fn signed_by(socket: &Path, token: &str) -> String {
    let digest = |b: &[u8]| koval_provenance::hex(&koval_provenance::digest::sha384(b));
    let mut s = std::os::unix::net::UnixStream::connect(socket).unwrap();
    writeln!(s, "{}", json!({"sign": {"method": "GET", "path": "/acts", "body": digest(b""), "token": digest(token.as_bytes())}})).unwrap();
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer).unwrap();
    let v: Value = serde_json::from_str(&answer).unwrap();
    v["proof"].as_str().unwrap_or_else(|| panic!("{v}")).to_string()
}

fn acts_with(port: u16, token: &str, proof: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET /acts HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {token}\r\n{}: {proof}\r\nconnection: close\r\n\r\n", koval_provenance::proof::HEADER).unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer
}

/// A new part ends the one it takes the place of, and the end of the sign-in
/// ends the parts at every server.
#[test]
fn no_part_outlives_its_reason() {
    let (one, two, laptop) = (Host::new(), Host::new(), Dir::new());
    let (first, second) = (one.start(&[]), two.start(&[]));
    let folder = laptop.0.join("run");
    let sockets = || std::fs::read_dir(&folder).map(|all| all.map(|f| f.unwrap().path()).collect::<Vec<_>>()).unwrap_or_default();
    let unlock = |h: &Host, port: u16, more: &[&str]| {
        let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &[&["unlock"], more].concat()), &[("Password", PASSWORD)]);
        assert_eq!(exit, Some(0), "{seen}");
    };
    added(&one, &laptop, first.port, "ada");
    unlock(&one, first.port, &[]);
    // Two requests that the first part has signed: one is sent while it is
    // open, one after another part has taken its place.
    let token = one.provider.token("ada");
    let (before, after) = (signed_by(&sockets()[0], &token), signed_by(&sockets()[0], &token));
    assert!(acts_with(first.port, &token, &before).starts_with("HTTP/1.1 200"));
    // Another name of the same socket: it answers as long as its process lives.
    let old = laptop.0.join("old.sock");
    std::fs::hard_link(&sockets()[0], &old).unwrap();
    unlock(&one, first.port, &["--read-only"]);
    let answer = acts_with(first.port, &token, &after);
    assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("\"part\""), "the server still has the first part: {answer}");
    // Once only: a process that waits would notice by this that it is replaced.
    std::thread::sleep(Duration::from_millis(500));
    assert!(std::os::unix::net::UnixStream::connect(&old).is_err(), "the first part still has its process");
    // With a part for reading an act is still asked for, as by any program.
    let asked = one.koval(&laptop, first.port, "ada", &["admin", "plugin", "policy", "--json"]).output().unwrap();
    assert!(String::from_utf8_lossy(&asked.stdout).contains("waiting"), "{asked:?}");

    added(&two, &laptop, second.port, "ada");
    unlock(&two, second.port, &[]);
    assert_eq!(sockets().len(), 2);
    let mut c = two.koval(&laptop, second.port, "ada", &["logout", "--json"]);
    c.env("KOVAL_OIDC_SESSION", laptop.0.join("session.json"));
    said(c);
    assert_eq!(sockets(), Vec::<PathBuf>::new());
}

// ------------------------------------------------- a plugin, to its build

const PROJECT: &str = "https://93.184.216.34/hello";

/// In place of the machine: gives back a finished program, and keeps the image
/// it was started with.
const MACHINE: &str = "#!/bin/sh\nd=\"$(dirname \"$0\")\"\ncp rootfs.squashfs \"$d/booted\"\ncat \"$d/out.tar\" > out.img\n";

/// The server's `git` with one difference: the address of the project leads to
/// a repository on this computer.
const GIT: &str = "#!/bin/sh\ncase \" $* \" in *\" fetch \"*)\n  export GIT_ALLOW_PROTOCOL=file\n  for a; do shift; [ \"$a\" != \"@URL@\" ] || a=\"file://@REPO@\"; set -- \"$@\" \"$a\"; done ;;\nesac\nexec /usr/bin/git \"$@\"\n";

fn works_here(program: &str, args: &[&str]) -> bool {
    Command::new(program).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn run_in(dir: &Path, program: &str, args: &[&str]) {
    let out = Command::new(program).args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A request without any signature, as any program can send it.
fn unsigned(h: &Host, port: u16, person: &str, path: &str, body: &Value) -> String {
    let (token, body) = (h.provider.token(person), body.to_string());
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "POST {path} HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer
}

/// A package of the plugin `c` with this image, made and signed as its author
/// does it. Returns the file and the publisher's file.
fn package(dir: &Path, image: &Path) -> (PathBuf, PathBuf) {
    let koval = env!("CARGO_BIN_EXE_koval");
    let examples: Value = serde_json::from_str(include_str!("../../../formats/plugin/tests/samples/examples.json")).unwrap();
    let mut m = examples["manifests"]["c"].clone();
    m.as_object_mut().unwrap().remove("signers");
    let source = dir.join("plugin");
    for f in m["files"].as_array_mut().unwrap() {
        let f = f.as_object_mut().unwrap();
        f.remove("bytes");
        f.remove("sha384");
        let to = source.join(f["path"].as_str().unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        match f["role"].as_str().unwrap() {
            "rootfs" => drop(std::fs::copy(image, &to).unwrap()),
            "texts" => std::fs::write(&to, "msgid \"\"\nmsgstr \"Language: pl\\n\"\n").unwrap(),
            _ => std::fs::write(&to, "# Text\n\nText.\n").unwrap(),
        }
    }
    std::fs::write(source.join("manifest.json"), m.to_string()).unwrap();
    std::fs::create_dir(dir.join("packed")).unwrap();
    run_in(dir, koval, &["plugin", "keygen", "--publisher", "koval-project", "--name", "A", "--keys", "author"]);
    run_in(dir, koval, &["plugin", "pack", "plugin", "--publisher", "author/publisher.json", "--output", "packed"]);
    run_in(dir, koval, &["plugin", "sign", "packed/c-0.1.0.kovalplugin-unsigned", "--keys", "author", "--output", "packed"]);
    (dir.join("packed/c-0.1.0.kovalplugin"), dir.join("author/publisher.json"))
}

impl Host {
    /// Asks as a program does; returns the number of the act.
    fn wish(&self, port: u16, person: &str, args: &[&str]) -> String {
        let (exit, v) = said(self.koval(&Dir::new(), port, person, &[&["admin", "plugin"], args, &["--json"]].concat()));
        assert_eq!((exit, &v["status"]), (Some(13), &json!("waiting")), "{args:?}: {v}");
        number_of(&v)
    }

    /// Reads the text and types its word, as the person does. Returns the text.
    fn approve(&self, home: &Dir, port: u16, person: &str, number: &str) -> String {
        let (exit, text) = on_a_terminal(self.koval(home, port, person, &["approve", number]), &[("Password", PASSWORD), ("Enter alone", "")]);
        assert_eq!(exit, Some(0), "{text}");
        let word = text.rsplit("Type ").next().unwrap().split(" to approve").next().unwrap().to_string();
        let (exit, seen) = on_a_terminal(self.koval(home, port, person, &["approve", number]), &[("Password", PASSWORD), ("Enter alone", &word)]);
        assert!(exit == Some(0) && seen.contains("it is done"), "{seen}");
        text
    }

    /// The state of the one plugin there is, and its digest.
    fn plugin(&self, port: u16) -> (String, String) {
        let v = said(self.koval(&Dir::new(), port, "bob", &["admin", "plugin", "list", "--json"])).1;
        let p = &v["plugins"][0];
        (p["state"].as_str().unwrap_or("none").into(), p["digest"].as_str().unwrap_or("").into())
    }

    /// Builds the project; returns the job, how the wait for it ended, and what
    /// was said.
    fn build(&self, port: u16, profile: &str) -> (String, Option<i32>, Value) {
        let (_, v) = said(self.koval(&Dir::new(), port, "eva", &["build", PROJECT, "--profile", profile, "--json"]));
        let job = v["job"].as_str().unwrap_or_else(|| panic!("{v}")).to_string();
        let (exit, v) = said(self.koval(&Dir::new(), port, "eva", &["job", "wait", &job, "--timeout", "250", "--json"]));
        (job, exit, v)
    }
}

/// Everything a build with the plugin `c` needs, and a server that has it.
struct Stage {
    server: Running,
    author: Dir,
    package: PathBuf,
    publisher: String,
    profile: String,
    image: PathBuf,
    /// A real machine and image, from the settings of the VM tests.
    real: bool,
    /// Whether packages can be made and imported here.
    sandbox: bool,
}

fn stage(h: &Host, for_root: bool) -> Stage {
    stage_with(h, for_root, false)
}

/// `own_image`: the server builds C in the image itself, and there is no
/// package of it.
fn stage_with(h: &Host, for_root: bool, own_image: bool) -> Stage {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let real = env("KOVAL_TEST_FC").is_some_and(|v| v.as_os_str() == "1");
    let sandbox = works_here("bwrap", &["--unshare-all", "--ro-bind", "/", "/", "true"]) && works_here("mksquashfs", &["-version"]);
    let author = Dir::new();
    let at = |name: &str| h.dir.0.join(name);

    // What a build needs: a project, `git`, and a machine.
    let repo = author.0.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("Makefile"), "all: hello\n").unwrap();
    std::fs::write(repo.join("hello.c"), "#include <stdio.h>\nint main(void) { puts(\"from a plugin\"); return 0; }\n").unwrap();
    run_in(&repo, "git", &["init", "-q", "-b", "main"]);
    run_in(&repo, "git", &["add", "."]);
    run_in(&repo, "git", &["-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "-m", "one"]);
    std::fs::create_dir(at("bin")).unwrap();
    executable(&at("bin/git"), &GIT.replace("@URL@", PROJECT).replace("@REPO@", repo.to_str().unwrap()));
    std::fs::write(at("no-image"), "The server's own image, which is none.").unwrap();
    let machine = if real { env("KOVAL_FC_BIN").expect("KOVAL_FC_BIN") } else { at("bin/machine") };
    let kernel = if real { env("KOVAL_FC_KERNEL").expect("KOVAL_FC_KERNEL") } else { at("no-image") };
    if !real {
        let guest = author.0.join("guest");
        std::fs::create_dir_all(guest.join("koval-out")).unwrap();
        run_in(&repo, "cc", &["-o", guest.join("koval-out/hello").to_str().unwrap(), "hello.c"]);
        // The plugin's own word that it is done.
        std::fs::write(guest.join("koval-out/.koval-answer.json"), r#"{"protocol": 0, "status": "done"}"#).unwrap();
        std::fs::write(guest.join("exit_code"), "0").unwrap();
        std::fs::write(guest.join("log"), "log\n").unwrap();
        run_in(&guest, "tar", &["--format=posix", "-cf", at("bin/out.tar").to_str().unwrap(), "koval-out", "exit_code", "log"]);
        executable(&machine, MACHINE);
    }
    let image = if real {
        env("KOVAL_FC_ROOTFS_C").expect("KOVAL_FC_ROOTFS_C")
    } else if sandbox {
        let tree = author.0.join("tree");
        std::fs::create_dir_all(tree.join("koval")).unwrap();
        executable(&tree.join("koval/plugin"), "#!/bin/sh\n");
        run_in(&author.0, "mksquashfs", &["tree", "image", "-noappend", "-no-progress", "-all-root"]);
        author.0.join("image")
    } else {
        at("no-image")
    };
    let (package, publisher) = if own_image { Default::default() } else { package(&author.0, &image) };
    let publisher = publisher.to_str().unwrap().to_string();
    let profile = author.0.join("profile.json");
    std::fs::write(&profile, serde_json::to_string(&schema::HardwareProfile::default()).unwrap()).unwrap();
    let profile = profile.to_str().unwrap().to_string();

    let text = |p: &Path| p.to_str().unwrap().to_string();
    let (path, none) = (format!("{}:/usr/bin:/bin", text(&at("bin"))), text(&at("no-image")));
    let for_c = if own_image { text(&image) } else { none.clone() };
    let (kernel, machine) = (text(&kernel), text(&machine));
    let settings: [(&str, &str); 8] = [
        ("PATH", &path),
        ("KOVAL_SANDBOX", "direct-dev"),
        ("KOVAL_FC_KERNEL", &kernel),
        ("KOVAL_FC_BIN", &machine),
        ("KOVAL_FC_ROOTFS", &none),
        ("KOVAL_FC_ROOTFS_C", &for_c),
        ("KOVAL_DISK_RESERVE_MIB", "0"),
        ("KOVAL_RATE_LIMIT", "1000"),
    ];
    let server = if for_root { h.start_for_root(&settings) } else { h.start(&settings) };
    Stage { server, author, package, publisher, profile, image, real, sandbox }
}

/// From a publisher nobody knows to a program built with their plugin, and to
/// its end, in the real server. An administrator without a computer does all
/// they did before, and approves nothing.
///
/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=... KOVAL_FC_ROOTFS_C=<C image>:
/// with that image and a real machine; else with stand-ins.
#[test]
fn a_plugin_from_its_publisher_to_a_build_and_its_block() {
    let (h, laptop) = (Host::new(), Dir::new());
    let Stage { server, author, package, publisher, profile, image, real, sandbox } = stage(&h, false);
    let (publisher, profile) = (publisher.as_str(), profile.as_str());
    let at = |name: &str| h.dir.0.join(name);
    let port = server.port;
    added(&h, &laptop, port, "ada");

    // Bob is an administrator too, without a computer: he can ask.
    let bobs = Dir::new();
    let number = h.wish(port, "bob", &["publisher", "add", publisher]);
    let (exit, seen) = on_a_terminal(h.koval(&bobs, port, "bob", &["approve", &number]), &[]);
    assert!(exit != Some(0) && seen.contains("koval computer add"), "{seen}");
    for (what, body) in [("show", json!({})), ("approve", json!({"snapshot": "sha384:00", "word": "x", "proof": {"computer": "x"}}))] {
        let answer = unsigned(&h, port, "bob", &format!("/acts/{number}/{what}"), &body);
        assert!(answer.starts_with("HTTP/1.1 403") && (answer.contains("\"place\"") || answer.contains("\"no_factor\"")), "{what}: {answer}");
    }
    // It is his: nobody else approves it.
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["approve", &number]), &[("Password", PASSWORD)]);
    assert_eq!(exit, Some(7), "{seen}");
    // What he did before he does still.
    let zoe = h.blocked(port, "zoe");
    assert_eq!(said(h.koval(&bobs, port, "bob", &["token", "restore", &zoe, "--json"])).0, Some(0));
    assert!(h.works(port, "zoe"));
    std::fs::copy(&package, at("db/plugin-store/import/c-0.1.0.kovalplugin")).unwrap();
    let import = || said(h.koval(&bobs, port, "bob", &["admin", "plugin", "import", "c-0.1.0.kovalplugin", "--json"]));
    let (exit, v) = import();
    assert!(exit != Some(0), "a publisher nobody knows: {v}");
    assert_eq!(h.plugin(port).0, "none");

    // Ada approves the publisher, and then the plugin.
    let text = h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["publisher", "add", publisher]));
    assert!(text.contains("koval-project"), "{text}");
    if !sandbox {
        return eprintln!("skipped from the import on: no bwrap or no mksquashfs");
    }
    let (exit, v) = import();
    assert_eq!((exit, &v["state"]), (Some(0), &json!("waiting")), "{v}");
    let digest = h.plugin(port).1;
    // What waits builds nothing: the server's own image is used, which is none.
    let (_, exit, v) = h.build(port, profile);
    if real {
        assert!(exit != Some(0), "{v}");
    } else {
        assert!(std::fs::read(at("bin/booted")).unwrap() == std::fs::read(at("no-image")).unwrap(), "{v}");
    }
    let text = h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["authorize", &digest]));
    assert!(text.contains(&digest) && text.contains("programs are built in its image"), "{text}");
    assert_eq!(h.plugin(port), ("enabled".to_string(), digest.clone()));

    // A build uses it.
    let (exit, v) = said(h.koval(&bobs, port, "eva", &["plan", PROJECT, "--profile", profile, "--json"]));
    assert!(exit == Some(0) && v["plugins"].to_string().contains(&digest), "{v}");
    let (job, exit, v) = h.build(port, profile);
    assert_eq!(exit, Some(0), "{v}");
    if !real {
        assert!(std::fs::read(at("bin/booted")).unwrap() == std::fs::read(&image).unwrap(), "another image was started");
    }
    let results = author.0.join("results");
    let download = |more: &[&str]| said(h.koval(&bobs, port, "eva", &[&["job", "download", &job, "--output", results.to_str().unwrap(), "--json"], more].concat()));
    let (exit, v) = download(&[]);
    assert_eq!(exit, Some(0), "{v}");
    run_in(&results, "sh", &["-c", "tar xzf *.tar.gz && ./hello | grep -qx 'from a plugin'"]);
    std::fs::remove_dir_all(&results).unwrap();

    // Switched off, which needs no approval; on again, which does.
    assert_eq!(said(h.koval(&bobs, port, "bob", &["admin", "plugin", "disable", &digest, "--json"])).0, Some(0));
    let (_, exit, v) = h.build(port, profile);
    assert!(exit != Some(0) && v.to_string().contains("KV-B0013"), "{v}");
    h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["authorize", &digest]));
    let (_, exit, v) = h.build(port, profile);
    assert_eq!(exit, Some(0), "{v}");

    // Blocked: neither new builds nor the results of before.
    let text = h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["block", &digest, "--reason", "its key was stolen"]));
    assert!(text.contains("its key was stolen"), "{text}");
    assert_eq!(h.plugin(port).0, "blocked");
    let (_, exit, v) = h.build(port, profile);
    assert!(exit != Some(0) && v.to_string().contains("KV-B0013"), "{v}");
    let (exit, v) = download(&[]);
    assert!(exit != Some(0) && v.to_string().contains("blocked_plugin"), "{v}");
    assert_eq!(download(&["--accept-blocked"]).0, Some(0));
    // Four acts were done, each with its line.
    assert!(h.log_has("\"act.done\""));
    let done = h.all_it_keeps().windows(10).filter(|w| *w == b"\"act.done\"").count();
    assert!(done >= 4, "{done}");
}

/// The real doctor in the real server: it is let in with a grant, reads a build
/// in a machine of its own, and its report is asked for with `koval`.
///
/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=... KOVAL_FC_ROOTFS_C=<C image>
/// KOVAL_TEST_DOCTOR_PACKAGE and KOVAL_TEST_DOCTOR_PUBLISHER (`plugins/doctor/build.sh`).
#[test]
fn the_report_of_the_doctor_is_asked_for() {
    let given = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let (Some("1"), Some(package), Some(publisher)) = (given("KOVAL_TEST_FC").as_deref(), given("KOVAL_TEST_DOCTOR_PACKAGE"), given("KOVAL_TEST_DOCTOR_PUBLISHER")) else {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 and KOVAL_TEST_DOCTOR_PACKAGE to run");
    };
    let (h, laptop) = (Host::new(), Dir::new());
    let Stage { server, author, profile, .. } = stage_with(&h, false, true);
    let port = server.port;
    let repo = author.0.join("repo");
    std::fs::write(repo.join("hello.c"), "#include <immintrin.h>\n#include <stdio.h>\n__attribute__((target(\"avx2\"), noinline)) void wide(int *a) { _mm256_storeu_si256((void *)a, _mm256_abs_epi32(_mm256_loadu_si256((void *)a))); }\n\
        int main(void) { int a[8] = {-1}; __builtin_cpu_init(); if (__builtin_cpu_supports(\"avx2\")) wide(a); printf(\"%d\\n\", a[0]); return 0; }\n").unwrap();
    run_in(&repo, "git", &["-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "-a", "-m", "two"]);
    added(&h, &laptop, port, "ada");
    h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["publisher", "add", &publisher]));
    std::fs::copy(&package, h.dir.0.join("db/plugin-store/import/doctor-0.1.0.kovalplugin")).unwrap();
    let (exit, v) = said(h.koval(&Dir::new(), port, "bob", &["admin", "plugin", "import", "doctor-0.1.0.kovalplugin", "--json"]));
    assert_eq!(exit, Some(0), "{v}");
    let digest = h.plugin(port).1;
    let call = |person: &str, args: &[&str]| said(h.koval(&Dir::new(), port, person, &[&["plugin", "call"], args, &["--json"]].concat()));

    // Let in without a grant: it reads the build, and nobody is told what it found.
    h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["authorize", &digest]));
    let (job, exit, v) = h.build(port, &profile);
    assert_eq!(exit, Some(0), "{v}");
    let (exit, v) = call("ada", &["doctor", "report", &job, "--all"]);
    assert_eq!(exit, Some(7), "not offered to anybody: {v}");
    let text = h.approve(&laptop, port, "ada", &h.wish(port, "ada", &["authorize", &digest, "--grant", "doctor.report.read=koval-read", "--grant", "doctor.tool.read=koval-build"]));
    assert!(text.contains("koval-read") && text.contains("doctor.report.read"), "{text}");

    // Eva built it.
    let (exit, v) = call("eva", &["doctor", "report", &job]);
    eprintln!("REPORT {v}");
    assert_eq!((exit, &v["type"], &v["plugin"]["digest"], &v["complete"]), (Some(0), &json!("plugin_answer"), &json!(digest), &json!(true)), "{v}");
    let file = &v["items"][0];
    assert_eq!((&file["file"], &file["verdict"]), (&json!("hello"), &json!("fits")), "{v}");
    assert!(file["outside"].as_u64().unwrap() > 0 && file["guarded"] == file["outside"], "{v}");
    let (exit, v) = call("eva", &["doctor", "findings", &job, "--filter", "needs=avx2"]);
    eprintln!("FINDINGS {v}");
    assert!(exit == Some(0) && v["items"][0]["function"] == "wide" && v["total"].as_u64().unwrap() > 0, "{v}");
    let (exit, v) = call("eva", &["doctor", "tools"]);
    assert!(exit == Some(0) && v["items"].to_string().contains("bash"), "{v}");
    for lang in ["en", "pl"] {
        for args in [&["plugin", "call"][..], &["plugin", "call", "doctor", "report", &job], &["plugin", "call", "doctor", "findings", &job, "--limit", "2"]] {
            let out = h.koval(&Dir::new(), port, "eva", args).env("KOVAL_LANG", lang).output().unwrap();
            assert!(out.status.success());
            eprintln!("SCREEN {lang} koval {}\n{}", args.join(" "), String::from_utf8_lossy(&out.stdout));
        }
    }
    // For Bob it is not there, unless he asks as an administrator.
    assert_eq!(call("bob", &["doctor", "report", &job]).0, Some(7));
    assert_eq!(call("bob", &["doctor", "report", &job, "--all"]).1["items"][0]["verdict"], "fits");
    assert!(h.log_has("\"action\":\"plugin.action\""));
    let kept = h.all_it_keeps();
    let token = h.provider.token("eva");
    assert!(!kept.windows(40).any(|w| w == &token.as_bytes()[..40]) || token.len() < 40, "a token is kept");

    // Switched off, it answers nothing.
    assert_eq!(said(h.koval(&Dir::new(), port, "bob", &["admin", "plugin", "disable", &digest, "--json"])).0, Some(0));
    assert_eq!(call("eva", &["doctor", "report", &job]).0, Some(7));
}

/// A command of root, without a terminal. Its exit code and all it said.
fn by_root(h: &Host, args: &[&str]) -> (Option<i32>, String) {
    let out = h.admin(args).output().unwrap();
    (out.status.code(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// Whether user namespaces are allowed here; the VPS of the tests has none.
fn may_be_root() -> bool {
    works_here("unshare", &["--user", "--map-root-user", "true"])
}

/// A fresh server, where nobody has signed in and nobody has a computer: root's
/// command alone lets the first publisher and plugin in, a build uses it, and
/// every administrator is told.
#[test]
fn a_fresh_server_gets_its_publisher_and_plugin_from_root_alone() {
    if !may_be_root() {
        return eprintln!("skipped: no user namespaces");
    }
    let (h, laptop) = (Host::new(), Dir::new());
    let Stage { server, author: _author, package, publisher, profile, image, real, sandbox } = stage(&h, true);
    let port = server.port;

    // Without a person at a terminal the frame is shown and nothing is done.
    let (exit, said_) = by_root(&h, &["publisher", "add", &publisher]);
    assert!(exit == Some(1) && said_.contains("DANGER") && said_.contains("koval-project") && said_.contains("nothing was done"), "{said_}");
    let (exit, said_) = by_root(&h, &["publisher", "add", &publisher, "--digest", &format!("sha384:{}", "0".repeat(96))]);
    assert!(exit == Some(1) && said_.contains("something else"), "{said_}");
    assert!(by_root(&h, &["plugin", "list"]).1.contains("no publisher"));
    // "y" is no yes, and Enter alone is a no.
    let (exit, seen) = on_a_terminal(h.admin(&["publisher", "add", &publisher]), &[("> ", "y"), ("> ", "")]);
    assert!(exit == Some(1) && seen.contains("This is not koval-project"), "{seen}");
    assert!(by_root(&h, &["plugin", "list"]).1.contains("no publisher"));
    // As root, with the name that sudo leaves.
    let mut polish = Command::new("unshare");
    polish.args(["--user", "--map-root-user"]).arg(server_program()).args(["admin", "publisher", "add", &publisher]);
    polish.env_clear().env("PATH", "/usr/bin:/bin").env("KOVAL_DB", h.dir.0.join("db/koval.db")).env("KOVAL_LANG", "pl").env("SUDO_USER", "slawek").env("TERM", "xterm");
    let (exit, seen) = on_a_terminal(polish, &[("> ", "koval-project")]);
    assert!(exit == Some(0) && seen.contains("NIEBEZPIECZNE") && seen.contains("\u{1b}[1;31m"), "{seen}");
    assert!(by_root(&h, &["plugin", "list"]).1.contains("Publisher: koval-project"));
    if !sandbox {
        return eprintln!("skipped from the import on: no bwrap or no mksquashfs");
    }

    let (exit, said_) = by_root(&h, &["plugin", "import", package.to_str().unwrap()]);
    assert!(exit == Some(0) && said_.contains("c 0.1.0") && said_.contains("waits for consent"), "{said_}");
    assert_eq!(std::fs::read_dir(h.dir.0.join("db/plugin-store/import")).unwrap().count(), 0, "the copy is gone");
    // What waits builds nothing.
    let (_, exit, v) = h.build(port, &profile);
    assert!(if real { exit != Some(0) } else { std::fs::read(h.dir.0.join("bin/booted")).unwrap() == std::fs::read(h.dir.0.join("no-image")).unwrap() }, "{v}");
    let (exit, seen) = on_a_terminal(h.admin(&["plugin", "authorize", "c"]), &[("> ", "c 0.1.0")]);
    assert!(exit == Some(0) && seen.contains("programs are built in its image") && seen.contains("server admin plugin disable c"), "{seen}");
    let (state, digest) = h.plugin(port);
    assert_eq!(state, "enabled");
    let (_, exit, v) = h.build(port, &profile);
    assert_eq!(exit, Some(0), "{v}");
    if !real {
        assert!(std::fs::read(h.dir.0.join("bin/booted")).unwrap() == std::fs::read(&image).unwrap(), "another image was started");
    }

    // Each administrator is told after every command, until that one has read it.
    let told = |person: &str| String::from_utf8_lossy(&h.koval(&laptop, port, person, &["admin", "plugin", "list"]).output().unwrap().stderr).contains("koval admin root");
    assert!(told("ada") && told("bob"));
    let (exit, seen) = on_a_terminal(h.koval(&laptop, port, "ada", &["admin", "root"]), &[]);
    assert!(exit == Some(0) && seen.contains("ROOT ON THE SERVER") && seen.contains("koval-project") && seen.contains(&digest), "{seen}");
    assert!(!told("ada") && told("bob"), "it counts for nobody else");

    // Switched off without a frame, on again by its digest, and blocked: root
    // does it all while the server runs.
    assert_eq!(by_root(&h, &["plugin", "disable", "c"]).0, Some(0));
    let (_, exit, v) = h.build(port, &profile);
    assert!(exit != Some(0) && v.to_string().contains("KV-B0013"), "{v}");
    let (exit, said_) = by_root(&h, &["plugin", "authorize", "c", "--digest", &digest]);
    assert!(exit == Some(1), "somebody decided about it before: its own digest is not enough: {said_}");
    let shown = said_.split_whitespace().rfind(|w| w.starts_with("sha384:")).unwrap().to_string();
    assert_eq!(by_root(&h, &["plugin", "authorize", "c", "--digest", &shown]).0, Some(0));
    assert_eq!(h.build(port, &profile).1, Some(0));
    let (exit, seen) = on_a_terminal(h.admin(&["plugin", "block", "c", "--reason", "its key was stolen"]), &[("> ", "c 0.1.0")]);
    assert!(exit == Some(0) && seen.contains("its key was stolen"), "{seen}");
    assert_eq!(h.plugin(port).0, "blocked");
    assert!(h.log_has("\"sudo\":\"slawek\""));

    // The same place while the server is stopped.
    drop(server);
    let (exit, said_) = by_root(&h, &["plugin", "list"]);
    assert!(exit == Some(0) && said_.contains("BLOCKED"), "{said_}");
    let (exit, seen) = on_a_terminal(h.admin(&["plugin", "authorize", "c"]), &[("> ", "c 0.1.0")]);
    // Without the frame, which breaks the lines.
    let flat = seen.replace(['║', '!', '\r'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(exit == Some(0) && flat.contains("its key was stolen"), "the block of before is told: {flat}");
    let (exit, said_) = by_root(&h, &["record"]);
    assert!(exit == Some(0) && said_.matches("plugin.authorize").count() >= 4 && said_.contains("slawek") && said_.contains("a claim"), "{said_}");
    let server = h.start_for_root(&[]);
    assert_eq!(h.plugin(server.port).0, "enabled");
}

/// Without a person: the list that came with a release, and only what it names.
#[test]
fn a_release_list_lets_in_what_it_names_and_goes_against_nobody() {
    if !may_be_root() {
        return eprintln!("skipped: no user namespaces");
    }
    let h = Host::new();
    let Stage { server, author, package, publisher, sandbox, .. } = stage(&h, true);
    let folder = author.0.join("release");
    std::fs::create_dir(&folder).unwrap();
    std::fs::copy(&publisher, folder.join("publisher.json")).unwrap();
    std::fs::copy(&package, folder.join("c-0.1.0.kovalplugin")).unwrap();
    let keys: Vec<Value> = serde_json::from_str::<Value>(&std::fs::read_to_string(&publisher).unwrap()).unwrap()["keys"].as_array().unwrap().iter().map(|k| k["keyid"].clone()).collect();
    let list = author.0.join("release.json");
    let write = |keys: &Value, plugins: Value| {
        std::fs::write(&list, json!({"schema": 1, "release": "0.1.0", "publishers": [{"id": "koval-project", "file": "publisher.json", "keys": keys}], "plugins": plugins}).to_string()).unwrap();
        std::fs::set_permissions(&list, std::fs::Permissions::from_mode(0o644)).unwrap();
    };
    let run = || by_root(&h, &["release", list.to_str().unwrap(), "--from", folder.to_str().unwrap()]);
    let keys = json!(keys);
    let known = || by_root(&h, &["plugin", "list"]).1;

    // Other keys than the list names; a list that others can write.
    write(&json!(["mldsa87:00", "slhdsa:00"]), json!([]));
    let (exit, said_) = run();
    assert!(exit == Some(1) && said_.contains("its keys are others") && known().contains("no publisher"), "{said_}");
    write(&keys, json!([]));
    std::fs::set_permissions(&list, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(run().0 == Some(1) && known().contains("no publisher"));
    // A link in the folder: root would open for others what only root can read.
    std::fs::set_permissions(&list, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::remove_file(folder.join("publisher.json")).unwrap();
    std::os::unix::fs::symlink(&publisher, folder.join("publisher.json")).unwrap();
    assert!(run().0 == Some(1) && known().contains("no publisher"));
    std::fs::remove_file(folder.join("publisher.json")).unwrap();
    std::fs::copy(&publisher, folder.join("publisher.json")).unwrap();
    if !sandbox {
        return eprintln!("skipped from the import on: no bwrap or no mksquashfs");
    }
    // The file in the folder is not the one of the list: nothing of it stays.
    let plugin = |digest: &str| json!([{"id": "c", "version": "0.1.0", "file": "c-0.1.0.kovalplugin", "digest": digest, "grants": {}}]);
    write(&keys, plugin(&format!("sha384:{}", "0".repeat(96))));
    let (exit, said_) = run();
    assert!(exit == Some(1) && said_.contains("its digest is another") && !known().contains("c 0.1.0"), "{said_}");
    // The right one.
    let (exit, said_) = by_root(&h, &["plugin", "import", package.to_str().unwrap()]);
    let digest = said_.split_whitespace().find(|w| w.starts_with("sha384:")).unwrap_or_else(|| panic!("{exit:?} {said_}")).to_string();
    assert_eq!(by_root(&h, &["plugin", "throw-away", "c"]).0, Some(0));
    write(&keys, plugin(&digest));
    let (exit, said_) = run();
    assert!(exit == Some(0) && said_.contains("known already") && said_.contains("c 0.1.0: authorized"), "{said_}");
    assert_eq!(h.plugin(server.port), ("enabled".to_string(), digest.clone()));
    // Again: nothing to do. After somebody switched it off: it stays off.
    let (exit, said_) = run();
    assert!(exit == Some(0) && said_.contains("in use already"), "{said_}");
    assert_eq!(by_root(&h, &["plugin", "disable", "c"]).0, Some(0));
    let (exit, said_) = run();
    assert!(exit == Some(0) && said_.contains("LEFT AS IT IS"), "{said_}");
    assert_eq!(h.plugin(server.port).0, "disabled");
    // It is told as what it was.
    let v = said(h.koval(&Dir::new(), server.port, "bob", &["admin", "root", "--json"])).1;
    let by: Vec<_> = v["acts"].as_array().unwrap().iter().map(|a| (a["act"].as_str().unwrap(), a["by"].as_str().unwrap(), a["release"].as_str())).collect();
    assert_eq!(by, [("plugin.authorize", "release list", Some("0.1.0")), ("plugin.authorize", "release list", Some("0.1.0")), ("plugin.stop", "root", None)], "{v}");
    assert!(h.log_has("\"release-list\""));
}

/// A person who is not root, at a server that runs: told what to type.
#[test]
fn a_running_server_takes_nothing_from_others() {
    let h = Host::new();
    let server = h.start(&[]);
    for args in [&["plugin", "list"][..], &["account", "unblock", "1"], &["record"]] {
        let (exit, said_) = by_root(&h, args);
        assert!(exit == Some(1) && said_.contains("only from root") && said_.contains("sudo"), "{said_}");
    }
    // The older commands go on as before, also as the service's user.
    assert!(h.code("ada").1.contains("koval computer add"));
    let (exit, said_) = by_root(&h, &["break-glass", "--ttl", "1m"]);
    assert!(exit == Some(0) && said_.contains("DANGER") && said_.contains("valid until"), "{said_}");
    // In a terminal too, as the wizard calls it: only root is asked there.
    let (exit, seen) = on_a_terminal(h.admin(&["break-glass", "--ttl", "1m"]), &[]);
    assert!(exit == Some(0) && seen.contains("DANGER"), "{seen}");
    if may_be_root() {
        let as_root = || {
            let mut c = Command::new("unshare");
            c.args(["--user", "--map-root-user"]).arg(server_program()).args(["admin", "break-glass", "--ttl", "1m"]);
            c.env_clear().env("PATH", "/usr/bin:/bin").env("KOVAL_LANG", "en").env("KOVAL_DB", h.dir.0.join("db/koval.db"));
            c
        };
        let (exit, seen) = on_a_terminal(as_root(), &[("> ", "y"), ("> ", "")]);
        assert!(exit == Some(1) && !seen.contains("valid until"), "{seen}");
        let (exit, seen) = on_a_terminal(as_root(), &[("> ", "break-glass")]);
        assert!(exit == Some(0) && seen.contains("valid until"), "{seen}");
    }
    let told = String::from_utf8_lossy(&h.koval(&Dir::new(), server.port, "ada", &["admin", "root"]).output().unwrap().stdout).to_string();
    assert!(told.contains("break-glass") && told.contains("one-time code"), "{told}");
}
