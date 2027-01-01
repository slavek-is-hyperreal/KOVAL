//! KOVAL Guard in the real program: the server is started once, reads the
//! copy of the advisories, judges a project, and takes a new copy by itself.
//! `git` is a stand-in that checks out one project with a vulnerable crate.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PROJECT: &str = "https://93.184.216.34/app";
const STAND_IN: &str = r#"#!/bin/sh
case "$*" in
  --version) echo "git version 2.43.0" ;;
  *" checkout "*)
    printf '[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\n' > Cargo.toml
    printf '[[rules]]\nenv = { "KOVAL_FC_\\u001b[2J" = "x" }\n' > koval.toml
    printf 'version = 4\n\n[[package]]\nname = "app"\nversion = "0.1.0"\n\n[[package]]\nname = "fips204"\nversion = "0.5.1"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n' > Cargo.lock
    mkdir -p src; echo 'fn main() {}' > src/main.rs ;;
  *" rev-parse "*) echo 0123456789012345678901234567890123456789 ;;
  *%ct*) echo 1766000000 ;;
esac
"#;

struct Server {
    child: Child,
    dir: PathBuf,
    port: u16,
    admin: String,
}

/// Puts a copy with these test entries where the updater would.
fn publish(dir: &Path, name: &str, entries: &[&str]) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/advisories/testdata/db/crates.io");
    let copy = dir.join("advisories/copies").join(name);
    std::fs::create_dir_all(copy.join("crates.io")).unwrap();
    for e in entries {
        std::fs::copy(from.join(format!("{e}.json")), copy.join("crates.io").join(format!("{e}.json"))).unwrap();
    }
    let now = Command::new("date").args(["-u", "+%Y-%m-%dT%H:%M:%SZ"]).output().unwrap().stdout;
    let now = String::from_utf8(now).unwrap().trim().to_string();
    let manifest = json!({ "schema": 1, "fetched_at": now, "ecosystems": { "crates.io": { "files": entries.len(), "revision": name } } });
    std::fs::write(copy.join("koval-advisories.json"), manifest.to_string()).unwrap();
    symlink(Path::new("copies").join(name), dir.join("advisories/new")).unwrap();
    std::fs::rename(dir.join("advisories/new"), dir.join("advisories/current")).unwrap();
}

impl Server {
    fn start() -> Server {
        let dir = std::env::temp_dir().join(format!("koval_guard_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts", "bin", "advisories/copies"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join("bin/git"), STAND_IN).unwrap();
        std::fs::set_permissions(dir.join("bin/git"), std::fs::Permissions::from_mode(0o755)).unwrap();
        publish(&dir, "first", &["RUSTSEC-2099-0001"]);
        let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", dir.join("bin").display()))
            .env("TMPDIR", dir.join("tmp"))
            .env("KOVAL_DB", dir.join("db/koval.db"))
            .env("KOVAL_ARTIFACTS_DIR", dir.join("artifacts"))
            .env("KOVAL_ADVISORIES_DIR", dir.join("advisories/current"))
            .env("KOVAL_SANDBOX", "host-unsafe-dev")
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", "0")
            .env("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval")
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(dir.join("server.err")).unwrap())
            .spawn()
            .unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        let port = loop {
            let said = std::fs::read_to_string(dir.join("server.err")).unwrap();
            let line = said.split_inclusive('\n').filter(|l| l.ends_with('\n')).find_map(|l| l.trim_end().split_once("listening on http://127.0.0.1:"));
            if let Some((_, rest)) = line {
                break rest.trim_end_matches('.').parse::<u16>().unwrap();
            }
            assert!(Instant::now() < end && child.try_wait().unwrap().is_none(), "the server did not start: {said}");
            std::thread::sleep(Duration::from_millis(50));
        };
        let glass = Command::new(env!("CARGO_BIN_EXE_server")).env_clear().env("KOVAL_DB", dir.join("db/koval.db")).args(["admin", "break-glass", "--print"]).output().unwrap();
        let admin = String::from_utf8_lossy(&glass.stdout).lines().last().expect("a token").to_string();
        Server { child, dir, port, admin }
    }

    fn request(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let (admin, body) = (&self.admin, body.to_string());
        write!(s, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {admin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (code, out.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b).ok()).unwrap_or(Value::Null))
    }

    fn until(&self, what: &str, path: &str, done: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(90);
        loop {
            let (_, v) = self.request("GET", path, Value::Null);
            if done(&v) {
                return v;
            }
            assert!(Instant::now() < end, "never seen: {what}; {v}; {}", std::fs::read_to_string(self.dir.join("server.err")).unwrap_or_default());
            std::thread::sleep(Duration::from_secs(4));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn job(policy: &str) -> Value {
    json!({ "project": PROJECT, "git_ref": "main", "guard": { "policy": policy },
        "hardware": { "cpu": { "flags": ["avx2"], "cache_topology": "L1:32KB", "core_count": 4 },
            "memory": { "total_bytes": 8589934592u64, "available_bytes": 4294967296u64, "bandwidth_mbs": 12000.0 },
            "storage": { "io_uring": false, "o_direct": true, "read_speed_mbs": 450.0, "write_speed_mbs": 400.0 }, "gpu": { "devices": [] } } })
}

#[test]
fn a_new_advisory_reaches_the_running_server_and_what_was_built() {
    let s = Server::start();
    let (code, status) = s.request("GET", "/guard/status", Value::Null);
    assert_eq!((code, status["database"]["state"].as_str(), status["policy"].as_str()), (200, Some("ok"), Some("warn")), "{status}");
    let (code, plan) = s.request("POST", "/plan", job("deny"));
    assert_eq!((code, plan["guard"]["verdict"].as_str()), (200, Some("none_known")), "{plan}");
    // One finished build: its parts are from the real worker, its end is not
    // (no compiler runs here).
    let (_, made) = s.request("POST", "/build", job("warn"));
    let id = made["id"].as_str().expect("a job").to_string();
    s.until("the end of the job", &format!("/build/{id}/status"), |v| v["status"] == "failed" || v["status"] == "done");
    // What the worker says about it names the job, and a stranger's word in it is clean.
    let said = std::fs::read_to_string(s.dir.join("server.err")).unwrap();
    assert!(said.contains(&format!(" WARN job {id}: environment variable 'KOVAL_FC_\u{fffd}[2J' from koval.toml is blocked.\n")), "{said:?}");
    let db = rusqlite::Connection::open(s.dir.join("db/koval.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute("UPDATE jobs SET status = 'done', error_msg = NULL WHERE id = ?1", [&id]).unwrap();

    publish(&s.dir, "second", &["RUSTSEC-2099-0001", "RUSTSEC-2026-0707"]);
    let alerts = s.until("an alert, without a restart", "/guard/alerts", |v| v.as_array().is_some_and(|a| !a.is_empty()));
    assert_eq!((alerts[0]["finding"]["id"].as_str(), alerts[0]["builds"][0]["job"].as_str()), (Some("RUSTSEC-2026-0707"), Some(id.as_str())), "{alerts}");
    let (_, status) = s.request("GET", "/guard/status", Value::Null);
    assert_eq!((status["database"]["entries"]["crates.io"].as_u64(), status["open_alerts"].as_u64()), (Some(2), Some(1)), "{status}");

    let (_, plan) = s.request("POST", "/plan", job("deny"));
    assert_eq!(plan["guard"]["code"], "KV-G0001", "{plan}");
    let (_, made) = s.request("POST", "/build", job("deny"));
    let path = format!("/build/{}/status", made["id"].as_str().expect("a job"));
    let refused = s.until("the refusal", &path, |v| v["status"] == "failed");
    assert!(refused["error_msg"].as_str().unwrap().starts_with("KV-G0001: ") && refused["error_msg"].as_str().unwrap().contains("0.5.2"), "{refused}");
    assert_eq!(refused["guard"]["findings"][0]["id"], "RUSTSEC-2026-0707");
}

#[test]
fn a_wrong_policy_ends_the_start() {
    let o = Command::new(env!("CARGO_BIN_EXE_server")).env_clear().env("KOVAL_GUARD_POLICY", "strict").env("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval").env("KOVAL_DB", "/nonexistent/koval.db").output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("off, warn or deny"), "{o:?}");
}
