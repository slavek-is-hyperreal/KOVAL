//! Signing in: the real program on a prepared database, asked over TCP.
//! Its identity provider is a stand-in address where nothing listens, so
//! everything here also holds while Keycloak is down.

use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const ISSUER: &str = "http://127.0.0.1:1/realms/koval";
const JOB: &str = "00000000-0000-0000-0000-0000000000aa";
/// An administrator token as versions with API tokens stored it.
const OLD: &str = "signin-test-old-admin-token-0123456789";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = std::env::temp_dir().join(format!("koval_signin_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Dir(dir)
    }

    fn command(&self, port: u16) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", self.0.join("tmp"))
            .env("KOVAL_DB", self.0.join("db/koval.db"))
            .env("KOVAL_ARTIFACTS_DIR", self.0.join("artifacts"))
            .env("KOVAL_FC_JOBS_DIR", self.0.join("jobs"))
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", port.to_string());
        c
    }

    fn db(&self) -> Connection {
        let c = Connection::open(self.0.join("db/koval.db")).unwrap();
        c.busy_timeout(Duration::from_secs(30)).unwrap();
        c
    }

    /// An active row of a current-format API token, with its owner's waiting
    /// job and webhook.
    fn old_token_with_work(&self) -> i64 {
        let digest: String = Sha256::digest(OLD.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let c = self.db();
        c.execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active, is_admin, token_prefix)
             VALUES (?1, 'Default Admin Token', '2026-05-17T16:53:00+00:00', 1, 1, ?2)",
            params![format!("sha256${digest}"), format!("h{}", &digest[..16])],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        c.execute(
            "INSERT INTO jobs (id, token_id, project, git_ref, hardware_json, status, queued_at, job_type)
             VALUES ('00000000-0000-0000-0000-0000000000aa', ?1, 'https://example.com/r', 'main', ?2, 'done', '2026-05-17T16:53:00+00:00', 'standard')",
            params![id, serde_json::to_string(&schema::HardwareProfile::default()).unwrap()],
        )
        .unwrap();
        c.execute(
            "INSERT INTO webhooks (token_id, url, secret, created_at, is_active)
             VALUES (?1, 'https://example.com/hook', 'x', '2026-05-17T16:53:00+00:00', 1)",
            params![id],
        )
        .unwrap();
        id
    }

    /// `server admin break-glass --print`: the token.
    fn break_glass(&self) -> String {
        let out = self.command(0).args(["admin", "break-glass", "--print"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).lines().last().unwrap().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn start(dir: &Dir) -> Server {
        let mut child = dir.command(0).env("KOVAL_OIDC_ISSUER", ISSUER).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        let port = port_of(&mut child);
        Server { child, port }
    }
}

/// The port the server got (it was started with port 0), from its own words:
/// a port chosen here could be taken by another program before the server binds it.
fn port_of(child: &mut Child) -> u16 {
    let out = BufReader::new(child.stderr.take().unwrap());
    let (sender, port) = mpsc::channel();
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            if let Some((_, rest)) = line.split_once("listening on http://127.0.0.1:") {
                sender.send(rest.trim_end_matches('.').parse::<u16>().unwrap()).ok();
            }
        }
    });
    port.recv_timeout(Duration::from_secs(60)).expect("the server did not start")
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// `GET path`: status code and the whole answer.
fn get(port: u16, path: &str, token: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, out)
}

/// Runs the server until it ends by itself; a server that serves instead is
/// stopped after a minute and fails the test.
fn run_to_end(dir: &Dir, env: &[(&str, &str)]) -> Output {
    let mut child = dir.command(0).envs(env.iter().copied()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= end {
            child.kill().ok();
            panic!("the server started with {env:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn the_server_does_not_start_without_an_identity_provider() {
    let cases: [&[(&str, &str)]; 5] = [
        &[],
        &[("KOVAL_AUTH_MODE", "legacy")],
        &[("KOVAL_AUTH_MODE", "legacy"), ("KOVAL_OIDC_ISSUER", ISSUER)],
        &[("KOVAL_AUTH_MODE", "both"), ("KOVAL_OIDC_ISSUER", ISSUER)],
        &[("KOVAL_AUTH_MODE", "oidc")],
    ];
    for env in cases {
        let dir = Dir::new();
        let out = run_to_end(&dir, env);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{env:?}: {err}");
        assert!(err.contains("set KOVAL_OIDC_ISSUER") && err.contains("ustaw KOVAL_OIDC_ISSUER"), "{env:?}: {err}");
        assert!(!err.contains("panicked"), "{env:?}: {err}");
        // Nothing was touched: an older server can still be put back.
        assert!(!dir.0.join("db/koval.db").exists(), "{env:?}");
    }
}

#[test]
fn old_tokens_are_switched_off_at_start_and_their_work_stays_readable() {
    let dir = Dir::new();
    drop(Server::start(&dir)); // makes the database
    let id = dir.old_token_with_work();
    for start in 1..=2 {
        let server = Server::start(&dir);
        for path in ["/whoami".into(), "/jobs".into(), "/admin/jobs".into(), "/admin/tokens".into(), format!("/admin/build/{JOB}/status"), "/webhooks".into(), format!("/build/{JOB}/status"), format!("/build/{JOB}/log")] {
            let (code, answer) = get(server.port, &path, OLD);
            assert_eq!(code, 401, "{path} at start {start}: {answer}");
        }
        let c = dir.db();
        let row = |sql: &str| c.query_row(sql, [id], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(row("SELECT is_active FROM tokens WHERE id = ?1"), 0);
        assert_eq!(row("SELECT COUNT(*) FROM jobs WHERE token_id = ?1"), 1, "nothing is deleted");
        assert_eq!(row("SELECT COUNT(*) FROM webhooks WHERE token_id = ?1 AND is_active = 0"), 1);
    }
    let token = dir.break_glass();
    let server = Server::start(&dir);
    let (code, answer) = get(server.port, &format!("/admin/build/{JOB}/status"), &token);
    assert_eq!(code, 200, "{answer}");
    let (code, answer) = get(server.port, "/admin/jobs", &token);
    assert_eq!(code, 200, "{answer}");
    assert!(answer.contains(JOB), "{answer}");
}

#[test]
fn break_glass_works_while_keycloak_is_down() {
    let dir = Dir::new();
    let server = Server::start(&dir);
    let token = dir.break_glass();
    let (code, answer) = get(server.port, "/whoami", &token);
    assert_eq!(code, 200, "{answer}");
    assert!(answer.contains("\"is_admin\":true"), "{answer}");
    // It ends: an expired one is refused.
    dir.db().execute("UPDATE tokens SET expires_at = '2026-01-01T00:00:00+00:00' WHERE expires_at IS NOT NULL", []).unwrap();
    assert_eq!(get(server.port, "/whoami", &token).0, 401);
}

#[test]
fn repeated_failures_are_limited_but_break_glass_is_served() {
    let dir = Dir::new();
    let server = Server::start(&dir);
    let token = dir.break_glass();
    let limited = (0..40).find_map(|i| {
        let (code, answer) = get(server.port, "/whoami", &format!("wrong-{i}"));
        assert!(code == 401 || code == 429, "{answer}");
        (code == 429).then(|| answer.to_ascii_lowercase())
    });
    let answer = limited.expect("40 failed sign-ins from one address were never limited");
    assert!(answer.contains("retry-after:") && answer.contains("kv-r0001"), "{answer}");
    let (code, answer) = get(server.port, "/whoami", &token);
    assert_eq!(code, 200, "{answer}");
}

/// In an emergency a mistyped or missing KOVAL_DB must not look like success.
#[test]
fn break_glass_for_a_database_that_is_not_there_is_an_error() {
    let d = Dir::new();
    let out = d.command(0).args(["admin", "break-glass"]).env("KOVAL_DB", d.0.join("tmp/other.db")).output().unwrap();
    assert!(!out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(!d.0.join("tmp/other.db").exists());
}

/// `--check-config` answers as the start would, and touches nothing.
#[test]
fn the_settings_can_be_checked_without_a_start() {
    let d = Dir::new();
    let check = |env: &[(&str, &str)]| d.command(0).arg("--check-config").envs(env.iter().copied()).output().unwrap();
    let good = [("KOVAL_OIDC_ISSUER", ISSUER), ("KOVAL_TRUSTED_PROXY", "::ffff:127.0.0.1")];
    let out = check(&good);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let refused: [&[(&str, &str)]; 7] = [
        &[],
        &[("KOVAL_OIDC_ISSUER", "http://idp.example.org/realms/koval")],
        &[("KOVAL_OIDC_ISSUER", ISSUER), ("KOVAL_OIDC_ALGS", "ES256")],
        &[("KOVAL_OIDC_ISSUER", ISSUER), ("KOVAL_AUTH_MODE", "both")],
        &[("KOVAL_OIDC_ISSUER", ISSUER), ("KOVAL_TRUSTED_PROXY", "localhost")],
        &[("KOVAL_OIDC_ISSUER", ISSUER), ("KOVAL_BIND", "everywhere")],
        &[("KOVAL_OIDC_ISSUER", ISSUER), ("KOVAL_SMTP_HOST", "smtp.example.org")],
    ];
    for env in refused {
        let (checked, started) = (check(env), run_to_end(&d, env));
        for out in [&checked, &started] {
            let err = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(1), "{env:?}: {err}");
            assert!(!err.contains("panicked"), "{env:?}: {err}");
        }
        // The same words; in the server's messages each line has a time and a level.
        let [words, messages] = [&checked, &started].map(|o| String::from_utf8_lossy(&o.stderr).into_owned());
        let said: Vec<&str> = messages.lines().map(|l| l.split_once(" ERROR ").unwrap_or_else(|| panic!("{l}")).1).collect();
        assert_eq!(words.lines().collect::<Vec<_>>(), said, "{env:?}");
    }
    assert!(!d.0.join("db/koval.db").exists());
    let out = check(&[good[0], ("KOVAL_PUBLIC_URL", "koval.example.org")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stderr).contains("KOVAL_PUBLIC_URL"));
}
