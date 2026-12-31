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
        std::fs::set_permissions(dir.join("keys"), std::fs::Permissions::from_mode(0o700)).unwrap();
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

    /// As deploy/setup.sh and the documentation call root's commands: with the
    /// database and nothing else of the server's settings.
    fn admin_bare(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_server"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("KOVAL_DB", self.0.join("db/koval.db"))
            .current_dir(self.0.join("tmp"))
            .arg("admin")
            .args(args)
            .output()
            .unwrap();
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
        // Two pipes, two threads: what it said on the other one before may come now.
        while let Ok(line) = lines.recv_timeout(Duration::from_millis(500)) {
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
    // Without a terminal only for whoever names exactly what is shown.
    let (good, said) = d.admin_bare(&["account", "unblock", &ada.to_string()]);
    assert!(!good && said.contains("ada-1") && said.contains("DANGER") && !d.active(ada), "{said}");
    let digest = said.split_whitespace().find(|w| w.starts_with("sha384:")).unwrap().to_string();
    let (good, said) = d.admin_bare(&["account", "unblock", &ada.to_string(), "--digest", &digest.replace(|c: char| c.is_ascii_digit(), "0")]);
    assert!(!good && !d.active(ada), "{said}");
    let (good, said) = d.admin_bare(&["account", "unblock", &ada.to_string(), "--digest", &digest]);
    assert!(good && d.active(ada), "{said}");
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
        let (good, said) = d.admin(&["account", "unblock", &id, "--digest", &digest], &[]);
        assert!(!good, "{id}: {said}");
    }
    assert!(!d.active(glass));
    // The command writes the lines itself while no server runs.
    let log = d.log_with("\"act.done\"");
    let line = log.lines().find(|l| l.contains("\"act.begun\"")).unwrap();
    assert!(line.contains("\"by\":\"root\"") && line.contains("rights.grant") && line.contains(&format!("\"target\":{ada}")), "{line}");
}

/// The port in "API listening on http://ADDRESS:PORT...".
fn port_in(said: &str) -> u16 {
    let line = said.lines().find(|l| l.contains("API listening")).unwrap();
    line.trim_end_matches('.').rsplit(':').next().unwrap().parse().unwrap()
}

/// An upgrade must not lock the only administrator out, whatever address the
/// installer has written. deploy/setup.sh writes nothing for 0.0.0.0 and
/// `http://LAN` for one address of the network. The command is told nothing but
/// the database; what the server knows, it knows from there.
#[test]
fn every_installation_starts_and_has_an_address_for_proofs() {
    for settings in [
        &[][..],
        &[("KOVAL_BIND", "0.0.0.0")],
        &[("KOVAL_BIND", "0.0.0.0"), ("KOVAL_PUBLIC_URL", "http://192.168.1.5:8080")],
        &[("KOVAL_PUBLIC_URL", "https://koval.example.org")],
    ] {
        let d = Dir::new();
        let (server, said) = Server::start(&d, settings);
        let https = settings.iter().any(|s| s.1.starts_with("https"));
        // The port the server really has (here the system chose it).
        let address = if https { "https://koval.example.org".to_string() } else { format!("http://127.0.0.1:{}", port_in(&said)) };
        let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
        assert!(good && said.lines().any(|l| l.ends_with(&address)), "{settings:?}, {address}: {said}");
        assert!(said.contains(ISSUER), "{said}");
        // From another computer only a tunnel leads to 127.0.0.1.
        assert_eq!(said.contains("ssh -L"), !https, "{settings:?}: {said}");
        drop(server);
        // One key, the server's: none beside the database, none where it was called.
        assert!(d.0.join("keys/factor.key").exists());
        for other in ["db/provenance-keys", "tmp/provenance-keys", "db/factor.key", "tmp/factor.key"] {
            assert!(!d.0.join(other).exists(), "{other}");
        }
    }
}

/// A key that is gone or another one is never replaced in silence: what was
/// made with it could not be checked any more.
#[test]
fn a_lost_key_is_said_and_not_replaced() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    let key = d.0.join("keys/factor.key");
    let bytes = std::fs::read(&key).unwrap();
    let put = |b: &[u8]| {
        std::fs::write(&key, b).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    for bad in [None, Some(vec![7u8; bytes.len()])] {
        match &bad {
            None => std::fs::remove_file(&key).unwrap(),
            Some(b) => put(b),
        }
        let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
        assert!(!good && said.contains("factor.key"), "{said}");
        // The server goes on: builds need no factor.
        let (server, said) = Server::start(&d, &[]);
        assert!(said.contains("factor.key"), "{said}");
        drop(server);
        assert_eq!(std::fs::read(&key).ok(), bad);
    }
    put(&bytes);
    assert!(d.admin_bare(&["factor", "code", "--person", "ada-1"]).0);

    // Gone for good, as docs/install.md says what to do then.
    std::fs::remove_file(&key).unwrap();
    d.db().execute("DELETE FROM server_facts WHERE name = 'key'", []).unwrap();
    drop(Server::start(&d, &[]));
    assert!(std::fs::read(&key).unwrap() != bytes);
    let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(good, "{said}");
}

/// A server that was killed while it wrote leaves a half-written change, which
/// the next one to open the database takes back. That may be root's command.
#[test]
fn a_server_killed_while_it_wrote_does_not_stop_root() {
    let (d, after) = (Dir::new(), Dir::new());
    drop(Server::start(&d, &[]));
    let c = d.db();
    // So little memory that a part of the change reaches the file before its end.
    c.execute_batch("PRAGMA cache_size = 1; BEGIN IMMEDIATE; CREATE TABLE half (x); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000) INSERT INTO half SELECT randomblob(1000) FROM n;")
        .unwrap();
    let journal = d.0.join("db/koval.db-journal");
    assert!(std::fs::metadata(&journal).unwrap().len() > 0, "nothing was half-written");
    for f in ["koval.db", "koval.db-journal"] {
        std::fs::copy(d.0.join("db").join(f), after.0.join("db").join(f)).unwrap();
    }
    let (good, said) = after.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(good, "{said}");
    code_in(&said);
    let half: i64 = after.db().query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'half'", [], |r| r.get(0)).unwrap();
    assert_eq!(half, 0, "the half change was taken back");
}

/// Before the new server ran once, the database does not know its settings.
#[test]
fn a_database_no_new_server_has_opened_is_said() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    d.db().execute_batch("DROP TABLE IF EXISTS server_facts;").unwrap();
    let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(!good && said.contains("start"), "{said}");
}

/// A key that somebody else could have put there, or can read, is not taken,
/// neither by the first start nor by root's command.
#[test]
fn a_key_that_is_not_the_servers_alone_is_not_taken() {
    let mode = |p: &std::path::Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    for how in ["readable by others", "a link", "in a folder others can write"] {
        let d = Dir::new();
        let (keys, key) = (d.0.join("keys"), d.0.join("keys/factor.key"));
        let planted = d.0.join("planted");
        std::fs::write(&planted, [7u8; 32]).unwrap();
        mode(&planted, 0o600);
        if how == "a link" {
            std::os::unix::fs::symlink(&planted, &key).unwrap();
        } else {
            std::fs::copy(&planted, &key).unwrap();
            mode(&key, if how == "readable by others" { 0o644 } else { 0o600 });
            mode(&keys, if how == "readable by others" { 0o700 } else { 0o770 });
        }
        let (server, said) = Server::start(&d, &[]);
        assert!(said.contains("factor.key"), "{how}: {said}");
        let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
        assert!(!good, "{how}: {said}");
        drop(server);
    }
}

/// The database belongs to the service, the command to root: what stands
/// there is checked before root reads it on a terminal.
#[test]
fn the_command_shows_nothing_strange_from_the_database() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    let set = |names: &str, value: &str| {
        let c = d.db();
        let before: Vec<(String, String)> =
            c.prepare("SELECT name, value FROM server_facts").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        c.execute(&format!("UPDATE server_facts SET value = ?1 WHERE name IN ({names})"), [value]).unwrap();
        before
    };
    for (names, value) in [
        ("'tunnel', 'listens'", "ssh -o ProxyCommand=id SERVER"),
        ("'address'", "http://evil.invalid"),
        ("'issuer'", "https://id.example/\u{1b}[31mred"),
        ("'issuer'", "https://id.example/\u{202e}der"),
        ("'key_file'", "/keys\nevil line"),
    ] {
        let before = set(names, value);
        let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
        assert!(!said.contains("ProxyCommand") && !said.contains("evil") && !said.contains('\u{1b}') && !said.contains('\u{202e}'), "{names}: {said}");
        assert!(!good, "{names}: {said}");
        for (name, value) in before {
            d.db().execute("UPDATE server_facts SET value = ?2 WHERE name = ?1", [name, value]).unwrap();
        }
    }
    assert!(d.admin_bare(&["factor", "code", "--person", "ada-1"]).0);
}

/// An address that cannot stand in proofs is said, not passed over.
#[test]
fn an_address_that_proofs_cannot_name_is_said() {
    let d = Dir::new();
    for (address, said_it) in [("https://Koval.Example:443", true), ("http://192.168.1.5:8080", true), ("https://koval.example", false), ("http://localhost:8080", false)] {
        let (server, said) = Server::start(&d, &[("KOVAL_PUBLIC_URL", address)]);
        assert_eq!(said.contains("second factor"), said_it, "{address}: {said}");
        drop(server);
    }
    // Any name of this computer needs a tunnel from another one.
    let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(good && said.contains("http://localhost:8080") && said.contains("ssh -L"), "{said}");
}

/// Two servers that are reached at the same loopback address are two.
#[test]
fn a_server_has_an_identity_of_its_own_and_keeps_it() {
    let (a, b) = (Dir::new(), Dir::new());
    let of = |d: &Dir| -> String { d.db().query_row("SELECT value FROM server_facts WHERE name = 'identity'", [], |r| r.get(0)).unwrap() };
    for d in [&a, &b] {
        drop(Server::start(d, &[]));
    }
    let first = of(&a);
    assert_ne!(first, of(&b));
    drop(Server::start(&a, &[("KOVAL_PUBLIC_URL", "https://koval.example")]));
    assert_eq!(of(&a), first);
    // Root reads it with the code, to compare it with what koval shows.
    let (good, said) = a.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(good && said.contains(&first), "{said}");
}

/// Whatever the service has written into its database, root's terminal shows
/// it as plain text: names, and errors that a trigger makes up.
#[test]
fn nothing_from_the_database_steers_roots_terminal() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    let id = d.person("ada\u{1b}[31m\u{202e}\nAccount 1 is fine", false);
    let (good, said) = d.admin_bare(&["account", "unblock", &id.to_string()]);
    assert!(!good && !said.contains(['\u{1b}', '\u{202e}']) && !said.lines().any(|l| l.starts_with("Account 1")), "{said:?}");
    d.db().execute_batch("CREATE TRIGGER t BEFORE INSERT ON factor_codes BEGIN SELECT RAISE(ABORT, 'x\u{1b}]0;title\u{7}'); END;").unwrap();
    let (good, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(!good && !said.contains(['\u{1b}', '\u{7}']), "{said:?}");
}

/// What happened before is read before the new code, not after it.
#[test]
fn a_warning_stands_before_the_code() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    d.admin_bare(&["factor", "code", "--person", "ada-1"]);
    d.db().execute("UPDATE factor_codes SET wrong = 7", []).unwrap();
    let (_, said) = d.admin_bare(&["factor", "code", "--person", "ada-1"]);
    assert!(said.find("ATTENTION").unwrap() < said.find(&code_in(&said)).unwrap(), "{said}");
}

/// Started as root, the command goes on as the service: what it writes belongs
/// to the service, and a link in the place of the database leads nowhere.
#[test]
#[ignore = "needs newuidmap and subordinate ids: a user namespace with more than one user"]
fn a_command_started_as_root_goes_on_as_the_service() {
    let d = Dir::new();
    drop(Server::start(&d, &[]));
    let root = d.0.display();
    // The service is user 5 there. A journal that stays shows who wrote.
    let script = format!(
        "set -e; chown -R 5:5 {root}/db {root}/keys; chmod 755 {root} {root}/db; \
         KOVAL_DB={root}/db/koval.db {exe} admin factor code --person ada-1; \
         KOVAL_DB={root}/db/koval.db {exe} admin break-glass; \
         stat -c 'owner %u:%g %n' {root}/db/koval.db {root}/db/break_glass_token; \
         ln -s {root}/db/koval.db {root}/link.db; \
         if KOVAL_DB={root}/link.db {exe} admin factor code --person ada-1; then echo TAKEN; fi; \
         chown -R 0:0 {root}",
        exe = env!("CARGO_BIN_EXE_server")
    );
    let out = Command::new("unshare").args(["--map-auto", "--map-root-user", "sh", "-c", &script]).current_dir("/").env("KOVAL_LANG", "en").output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    code_in(&said);
    assert!(out.status.success() && said.matches("owner 5:5 ").count() == 2 && !said.contains("TAKEN") && said.contains("is a link"), "{said}");
}
