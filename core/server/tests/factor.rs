//! KOVAL's own second factor, as root sets it up on the server: the real
//! program on a real database. Its identity provider is a stand-in address
//! where nothing listens.

use rusqlite::{params, Connection};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const ISSUER: &str = "http://127.0.0.1:1/realms/koval";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = std::env::temp_dir().join(format!("koval_factor_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts", "keys"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Dir(dir)
    }

    fn command(&self, more: &[(&str, &str)]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", self.0.join("tmp"))
            .env("KOVAL_DB", self.0.join("db/koval.db"))
            .env("KOVAL_PROVENANCE_KEYS_DIR", self.0.join("keys"))
            .env("KOVAL_ARTIFACTS_DIR", self.0.join("artifacts"))
            .env("KOVAL_FC_JOBS_DIR", self.0.join("jobs"))
            .env("KOVAL_OIDC_ISSUER", ISSUER)
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", "0");
        c.envs(more.iter().copied());
        c
    }

    /// `server admin ...`: whether it succeeded, and all it said.
    fn admin(&self, args: &[&str], more: &[(&str, &str)]) -> (bool, String) {
        let out = self.command(more).arg("admin").args(args).output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    fn db(&self) -> Connection {
        let c = Connection::open(self.0.join("db/koval.db")).unwrap();
        c.busy_timeout(Duration::from_secs(30)).unwrap();
        c
    }

    /// The account of a person who has signed in.
    fn person(&self, subject: &str, active: bool) -> i64 {
        let c = self.db();
        c.execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active, issuer, subject, kind) VALUES (?1, ?2, '2026-12-25T10:00:00+00:00', ?3, ?4, ?5, 'person')",
            params![format!("oidc${subject}"), format!("oidc:{subject}"), active, ISSUER, subject],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    fn active(&self, id: i64) -> bool {
        self.db().query_row("SELECT is_active FROM tokens WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    /// Everything in the event log, once it holds `what`.
    fn log_with(&self, what: &str) -> String {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let mut all = String::new();
            for f in std::fs::read_dir(self.0.join("db/log")).into_iter().flatten().flatten() {
                all += &std::fs::read_to_string(f.path()).unwrap_or_default();
            }
            if all.contains(what) {
                return all;
            }
            assert!(Instant::now() < end, "no {what} in the event log: {all}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Server(Child);

impl Server {
    /// Starts the server; it must serve. Returns what it said until then.
    fn start(d: &Dir, more: &[(&str, &str)]) -> (Server, String) {
        let mut child = d.command(more).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (sender, lines) = mpsc::channel();
        for out in [Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stderr.take().unwrap())] {
            let sender = sender.clone();
            std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(sender.send(l))));
        }
        drop(sender);
        let server = Server(child);
        let mut said = String::new();
        while !said.contains("API listening") {
            let line = lines.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("it does not serve: {said}"));
            said += &line;
            said.push('\n');
        }
        (server, said)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// The code in what the command said: `XXXX-XXXX`.
#[track_caller]
fn code_in(said: &str) -> String {
    let is_code = |w: &&str| w.len() == 9 && w.as_bytes()[4] == b'-' && w.bytes().enumerate().all(|(i, b)| i == 4 || b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(&b));
    let all: Vec<&str> = said.split_whitespace().filter(is_code).collect();
    assert_eq!(all.len(), 1, "one code: {said}");
    all[0].to_string()
}

/// The way of the first administrator: they need no account yet, and no other
/// administrator.
#[test]
fn root_makes_a_code_for_one_person() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    let (good, said) = d.admin(&["factor", "code", "--person", "ada-1"], &[]);
    assert!(good, "{said}");
    let first = code_in(&said);
    assert!(said.contains("ada-1") && said.contains("koval computer add") && said.contains("10 min"), "{said}");
    // In the language of who reads it.
    let (good, polish) = d.admin(&["factor", "code", "--person", "ada-1"], &[("KOVAL_LANG", "pl")]);
    assert!(good && polish.contains("koval computer add") && !polish.contains("one-time"), "{polish}");
    let second = code_in(&polish);
    assert_ne!(first, second);

    // One open code for a person, bound to them and their provider; the code
    // itself stands nowhere.
    let c = d.db();
    let open: Vec<(String, String)> = c
        .prepare("SELECT issuer, subject FROM factor_codes WHERE used_at IS NULL AND ended_at IS NULL")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(open, [(ISSUER.to_string(), "ada-1".to_string())]);
    drop(c);
    for file in std::fs::read_dir(d.0.join("db")).unwrap().flatten().filter(|f| f.path().is_file()) {
        let bytes = std::fs::read(file.path()).unwrap();
        for code in [&first, &second] {
            for form in [code.to_string(), code.replace('-', "")] {
                assert!(!bytes.windows(form.len()).any(|w| w == form.as_bytes()), "the code stands in {:?}", file.path());
            }
        }
    }
    // The key that guards it lies apart from the database, for the owner alone.
    let key = d.0.join("keys/factor.key");
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);

    // Another process made it, so the running server writes the line.
    let _server = Server::start(&d, &[]);
    let log = d.log_with("\"factor.code\"");
    assert!(log.lines().any(|l| l.contains("\"factor.code\"") && l.contains("\"by\":\"root\"")), "{log}");
    assert!(!log.contains(&first) && !log.contains(&second));
}

#[test]
fn a_code_is_refused_without_a_person_or_a_database() {
    let d = Dir::new();
    let (good, said) = d.admin(&["factor", "code", "--person", "ada-1"], &[]);
    assert!(!good && !d.0.join("db/koval.db").exists(), "a new database helps nobody: {said}");
    drop(Server::start(&d, &[]));
    for args in [&["factor"][..], &["factor", "code"], &["factor", "code", "--person"], &["factor", "code", "--person", ""], &["factor", "code", "--person", "a\nb"]] {
        let (good, said) = d.admin(args, &[]);
        assert!(!good, "{args:?}: {said}");
    }
}

/// Once unblocking is a dangerous act, a blocked only administrator has no
/// other way back.
#[test]
fn root_unblocks_an_account() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    let (ada, eva) = (d.person("ada-1", false), d.person("eva-2", true));
    d.db()
        .execute("INSERT INTO webhooks (token_id, url, secret, created_at, is_active) VALUES (?1, 'https://example.com/h', 'x', 't', 0)", [ada])
        .unwrap();
    let (good, said) = d.admin(&["account", "unblock", &ada.to_string()], &[]);
    assert!(good && said.contains("ada-1"), "{said}");
    assert!(d.active(ada));
    let hooks: i64 = d.db().query_row("SELECT COUNT(*) FROM webhooks WHERE is_active = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(hooks, 0, "what the block ended stays ended");
    // Nothing to do, nobody there, and a secret that was revoked stays so.
    d.db()
        .execute(
            "INSERT INTO tokens (token_hash, name, created_at, is_active, expires_at, kind) VALUES ('g', 'break-glass', 't', 0, '9999-01-01T00:00:00+00:00', 'break_glass')",
            [],
        )
        .unwrap();
    let glass: i64 = d.db().query_row("SELECT id FROM tokens WHERE token_hash = 'g'", [], |r| r.get(0)).unwrap();
    for id in [eva.to_string(), "999".into(), glass.to_string(), "x".into(), String::new()] {
        let (good, said) = d.admin(&["account", "unblock", &id], &[]);
        assert!(!good, "{id}: {said}");
    }
    assert!(!d.active(glass));
    let _server = Server::start(&d, &[]);
    let log = d.log_with("\"account.unblocked\"");
    let line = log.lines().find(|l| l.contains("\"account.unblocked\"")).unwrap();
    assert!(line.contains("\"by\":\"root\"") && line.contains(&format!("\"target\":{ada}")), "{line}");
}

/// An upgrade must not lock the only administrator out, whatever address the
/// installer has written. deploy/setup.sh writes nothing for 0.0.0.0 and
/// `http://LAN` for one address of the network.
#[test]
fn every_installation_starts_and_has_an_address_for_proofs() {
    for (settings, address) in [
        (&[][..], "http://127.0.0.1:8080"),
        (&[("KOVAL_BIND", "0.0.0.0")], "http://127.0.0.1:8080"),
        (&[("KOVAL_BIND", "0.0.0.0"), ("KOVAL_PUBLIC_URL", "http://192.168.1.5:8080")], "http://127.0.0.1:8080"),
        (&[("KOVAL_PUBLIC_URL", "https://koval.example.org")], "https://koval.example.org"),
    ] {
        let d = Dir::new();
        drop(Server::start(&d, settings));
        let more: Vec<_> = settings.iter().chain(&[("KOVAL_PORT", "8080")]).copied().collect();
        let (good, said) = d.admin(&["factor", "code", "--person", "ada-1"], &more);
        assert!(good && said.contains(address), "{settings:?}: {said}");
        // From another computer only a tunnel leads to 127.0.0.1.
        assert_eq!(said.contains("ssh -L"), address.starts_with("http://127"), "{settings:?}: {said}");
    }
}
