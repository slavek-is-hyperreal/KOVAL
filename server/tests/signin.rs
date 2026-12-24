//! Signing in with API tokens: the real program on a prepared database,
//! asked over TCP.

use rusqlite::{params, Connection};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const ADMIN: &str = "signin-test-admin-token-0123456789";

struct Server {
    child: Child,
    dir: PathBuf,
    port: u16,
}

impl Server {
    fn start() -> Server {
        let dir = std::env::temp_dir().join(format!("koval_signin_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = Command::new(env!("CARGO_BIN_EXE_server"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", dir.join("tmp"))
            .env("KOVAL_DB", dir.join("db/koval.db"))
            .env("KOVAL_ARTIFACTS_DIR", dir.join("artifacts"))
            .env("KOVAL_FC_JOBS_DIR", dir.join("jobs"))
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", port.to_string())
            .env("KOVAL_ADMIN_TOKEN", ADMIN)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let s = Server { child, dir, port };
        let end = Instant::now() + Duration::from_secs(60);
        while TcpStream::connect(("127.0.0.1", s.port)).is_err() {
            assert!(Instant::now() < end, "the server did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        s
    }

    fn db(&self) -> Connection {
        let c = Connection::open(self.dir.join("db/koval.db")).unwrap();
        c.busy_timeout(Duration::from_secs(30)).unwrap();
        c
    }

    /// A row as versions before the lookup key wrote it.
    fn old_row(&self, token: &str, cost: u32) -> i64 {
        let c = self.db();
        c.execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES (?1, 'old', '2026-05-17T16:53:00+00:00', 1)",
            params![bcrypt::hash(token, cost).unwrap()],
        )
        .unwrap();
        c.last_insert_rowid()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

/// `GET /whoami`: status line code and the whole answer.
fn whoami(port: u16, token: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(300))).unwrap();
    write!(s, "GET /whoami HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, out.to_ascii_lowercase())
}

#[test]
fn repeated_failures_are_limited_but_a_valid_token_is_served() {
    let server = Server::start();
    let mut limited = None;
    for i in 0..40 {
        let (code, answer) = whoami(server.port, &format!("wrong-{i}"));
        if code == 429 {
            limited = Some(answer);
            break;
        }
        assert_eq!(code, 401, "{answer}");
    }
    let answer = limited.expect("40 failed sign-ins from one address were never limited");
    assert!(answer.contains("retry-after:"), "{answer}");
    assert!(answer.contains("kv-r0001"), "{answer}");
    let (code, answer) = whoami(server.port, ADMIN);
    assert_eq!(code, 200, "{answer}");
}

#[test]
fn a_valid_token_is_answered_promptly_among_others() {
    let server = Server::start();
    for _ in 0..4 {
        server.old_row(&uuid::Uuid::new_v4().to_string(), 10);
    }
    let port = server.port;
    let others: Vec<_> = (0..24)
        .map(|_| std::thread::spawn(move || whoami(port, &uuid::Uuid::new_v4().to_string()).0))
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    let start = Instant::now();
    let (code, answer) = whoami(port, ADMIN);
    let took = start.elapsed();
    assert_eq!(code, 200, "{answer}");
    for t in others {
        let code = t.join().unwrap();
        assert!(code == 401 || code == 429, "{code}");
    }
    assert!(took < Duration::from_secs(3), "the valid token waited {took:?}");
}

#[test]
fn an_old_token_works_and_is_upgraded_on_first_use() {
    let server = Server::start();
    let token = uuid::Uuid::new_v4().to_string();
    let id = server.old_row(&token, 4);
    for _ in 0..2 {
        let (code, answer) = whoami(server.port, &token);
        assert_eq!(code, 200, "{answer}");
    }
    let (prefix, hash): (Option<String>, String) = server
        .db()
        .query_row("SELECT token_prefix, token_hash FROM tokens WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert!(prefix.is_some());
    assert!(hash.starts_with("sha256$"), "{hash}");
}
