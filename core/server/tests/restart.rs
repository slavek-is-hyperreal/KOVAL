//! What a restart of the server does with the jobs it left behind: the real
//! program, started on a prepared database.

use rusqlite::{params, Connection};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let d = std::env::temp_dir().join(format!("koval_restart_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts"] {
            std::fs::create_dir_all(d.join(sub)).unwrap();
        }
        Dir(d)
    }

    fn db(&self) -> Connection {
        let c = Connection::open(self.0.join("db/koval.db")).unwrap();
        c.busy_timeout(Duration::from_secs(10)).unwrap();
        c
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Server {
    child: Child,
    out: Arc<Mutex<String>>,
}

impl Server {
    /// Starts the server and waits until it serves or has ended.
    fn start(d: &Path) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", d.join("tmp"))
            .env("KOVAL_DB", d.join("db/koval.db"))
            .env("KOVAL_ARTIFACTS_DIR", d.join("artifacts"))
            .env("KOVAL_FC_JOBS_DIR", d.join("jobs"))
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", "0")
            .env("KOVAL_QUEUE_CAPACITY", "1")
            .env("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval")
            .env("KOVAL_WEBHOOK_ALLOW_HTTP", "1")
            .env("KOVAL_WEBHOOK_ALLOW_PRIVATE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let out = Arc::new(Mutex::new(String::new()));
        let pipes: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
        for mut pipe in pipes {
            let out = out.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = pipe.read(&mut buf) {
                    out.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            });
        }
        let mut s = Server { child, out };
        let serving = |s: &Server| s.out.lock().unwrap().contains("API listening");
        wait("the server to serve or end", || serving(&s) || s.child.try_wait().unwrap().is_some());
        s
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A receiver that answers 200 and keeps the bodies.
fn receiver() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = s.read(&mut buf) {
                data.extend_from_slice(&buf[..n]);
                if data.ends_with(b"}") {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&data).to_string();
            kept.lock().unwrap().push(text.split("\r\n\r\n").nth(1).unwrap_or("").to_string());
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok();
        }
    });
    (url, seen)
}

fn job(c: &Connection, owner: i64, status: &str, second: u32) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let hardware = serde_json::to_string(&schema::HardwareProfile::default()).unwrap();
    // A URL the server refuses: a build that starts ends at once, without a network.
    c.execute(
        "INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at, job_type)
         VALUES (?1, ?2, 'ftp://example.invalid/p', 'main', ?3, ?4, ?5, 'standard')",
        params![id, owner, hardware, status, format!("2026-01-01T00:00:{second:02}Z")],
    )
    .unwrap();
    // What the server records last about a request (ignored by a server without the column).
    c.execute("UPDATE jobs SET request_json = '{}' WHERE id = ?1", params![id]).ok();
    id
}

fn row(c: &Connection, id: &str) -> (String, String) {
    c.query_row("SELECT status, COALESCE(error_msg, '') FROM jobs WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

#[test]
fn a_restart_closes_interrupted_jobs_and_runs_the_waiting_ones() {
    let d = Dir::new();
    drop(Server::start(&d.0));
    let (url, hooks) = receiver();

    let c = d.db();
    // A principal of the identity provider: it survives the restart.
    c.execute("INSERT INTO tokens (token_hash, name, created_at, is_active, subject) VALUES ('oidc$owner', 'oidc:owner', '2026-01-01T00:00:00Z', 1, 'owner')", []).unwrap();
    let owner = c.last_insert_rowid();
    c.execute("INSERT INTO tokens (token_hash, name, created_at, is_active) VALUES ('gone', 'gone', '2026-01-01T00:00:00Z', 0)", []).unwrap();
    let gone = c.last_insert_rowid();
    for t in [owner, gone] {
        c.execute(
            "INSERT INTO webhooks (token_id, url, secret, created_at, is_active) VALUES (?1, ?2, 'secret-secret-secret-secret-secret', '2026-01-01T00:00:00Z', 1)",
            params![t, url],
        )
        .unwrap();
    }
    let running = job(&c, owner, "building", 1);
    // More waiting jobs than the queue holds (capacity 1).
    let waiting: Vec<String> = (2..6).map(|s| job(&c, owner, "queued", s)).collect();
    let of_gone = [job(&c, gone, "queued", 6), job(&c, gone, "building", 7)];
    let old = job(&c, owner, "queued", 8);
    c.execute("UPDATE jobs SET request_json = NULL WHERE id = ?1", params![old]).ok();
    let cancelled = job(&c, owner, "cancelled", 9);

    // Work directories of the crashed server, and what only looks like them.
    let foreign = uuid::Uuid::new_v4().to_string();
    let left = [
        d.0.join("tmp").join(format!("koval_build_{running}")),
        d.0.join("tmp").join(format!("koval_meta_{running}")),
        d.0.join("jobs").join(&running),
        d.0.join("jobs").join(format!("{running}.work")),
        // The second (SWARog) build of the same job: UUID version 8.
        d.0.join("jobs").join(format!("{}8{}.work", &running[..14], &running[15..])),
    ];
    let kept = [
        d.0.join("tmp").join(format!("koval_build_{foreign}")),
        d.0.join("tmp").join("notes"),
        d.0.join("jobs").join(&foreign),
        d.0.join("outside"),
    ];
    for p in left.iter().chain(&kept) {
        std::fs::create_dir_all(p.join("sub")).unwrap();
    }
    std::os::unix::fs::symlink(d.0.join("outside"), left[0].join("link")).unwrap();
    let linked = d.0.join("tmp").join(format!("koval_meta_{cancelled}"));
    std::os::unix::fs::symlink(d.0.join("outside"), &linked).unwrap();

    let server = Server::start(&d.0);
    let finished = |id: &str| !matches!(row(&c, id).0.as_str(), "queued" | "building");
    wait("every job to end", || [&running, &old, &of_gone[0], &of_gone[1]].into_iter().chain(&waiting).all(|id| finished(id)));

    let (status, why) = row(&c, &running);
    assert_eq!(status, "failed");
    assert!(why.starts_with("KV-I0001: ") && why.contains("start the job again"), "{why}");
    for id in &waiting {
        // It ran: this is what the build itself says about the URL.
        let (status, why) = row(&c, id);
        assert_eq!(status, "failed", "{why}");
        assert!(!why.starts_with("KV-I0001") && why.to_lowercase().contains("url"), "{why}");
    }
    let (status, why) = row(&c, &old);
    assert_eq!(status, "failed");
    assert!(why.starts_with("KV-I0001: ") && why.contains("start the job again"), "{why}");
    for id in &of_gone {
        let (status, why) = row(&c, id);
        assert_eq!(status, "failed");
        assert!(why.contains("not active") || why.starts_with("KV-I0001: "), "{why}");
    }
    assert_eq!(row(&c, &cancelled).0, "cancelled");
    for p in &left {
        assert!(!p.exists(), "{} is still there", p.display());
    }
    for p in &kept {
        assert!(p.join("sub").is_dir(), "{} was touched", p.display());
    }
    assert!(linked.symlink_metadata().is_ok());

    // A second server on the same database is refused and changes nothing.
    let theirs = job(&c, owner, "building", 10);
    let mut second = Server::start(&d.0);
    wait("the second server to end", || second.child.try_wait().unwrap().is_some());
    assert!(!second.child.wait().unwrap().success());
    assert!(second.out.lock().unwrap().contains("another KOVAL server"), "{}", second.out.lock().unwrap());
    assert_eq!(row(&c, &theirs).0, "building");
    drop(server);

    // The next start closes it; the webhooks of the earlier ones are not sent again.
    let _server = Server::start(&d.0);
    wait("the job of the killed server to end", || finished(&theirs));
    let mut expected: Vec<&String> = [&running, &old, &theirs].into_iter().chain(&waiting).collect();
    wait("the webhooks", || hooks.lock().unwrap().len() >= expected.len());
    std::thread::sleep(Duration::from_millis(500));
    let mut got: Vec<String> = hooks
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str::<serde_json::Value>(b).unwrap()["job_id"].as_str().unwrap().to_string())
        .collect();
    got.sort();
    expected.sort();
    assert_eq!(got.iter().collect::<Vec<_>>(), expected);
}

/// Wishes for dangerous acts: the running server ends those whose time is
/// over, and a start ends all that waited.
#[test]
fn a_restart_and_the_time_end_the_acts_that_wait() {
    let d = Dir::new();
    let server = Server::start(&d.0);
    let c = d.db();
    c.execute("INSERT INTO tokens (token_hash, name, created_at, is_active, subject) VALUES ('oidc$o', 'oidc:o', '2026-01-01T00:00:00Z', 1, 'o')", []).unwrap();
    let wish = |number: &str, until_ms: i64| {
        c.execute(
            "INSERT INTO acts (number, person, client, place, address, act, object, values_json, status, asked_at, asked_ms, until_ms)
             VALUES (?1, (SELECT id FROM tokens WHERE subject = 'o'), 'gui', 0, '', 'rights.grant', '1', '{}', 'waiting',
                     CAST(strftime('%s','now') AS INTEGER), 0, ?2)",
            params![number, until_ms],
        )
        .unwrap();
    };
    let status = |number: &str| -> String { c.query_row("SELECT status FROM acts WHERE number = ?1", [number], |r| r.get(0)).unwrap() };
    wish("000001", 0);
    wish("000002", i64::MAX);
    wait("the overdue wish to end", || status("000001") == "expired");
    assert_eq!(status("000002"), "waiting");
    drop(server);
    assert_eq!(status("000002"), "waiting");
    let _server = Server::start(&d.0);
    assert_eq!(status("000002"), "expired");
}
