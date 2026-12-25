//! The role file with the real program: whose it must be, that SIGHUP reads it
//! again, and that a refused one leaves the server as it was. The provider is
//! an address where nothing listens.
//!
//! The file must belong to root. The server runs in a user namespace in which
//! the user of the test is root (`unshare`), as the fetch tests need one too;
//! where namespaces are not allowed, `the_running_server_*` fails and does not
//! pass over it.

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const ISSUER: &str = "http://127.0.0.1:1/realms/koval";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = std::env::temp_dir().join(format!("koval_roles_run_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Dir(dir)
    }
    fn roles(&self) -> PathBuf {
        self.0.join("roles.json")
    }
    fn write(&self, admin: &str, more: &str) {
        let text = format!(
            r#"{{"schema": 1, "providers": [{{"issuer": "{ISSUER}", "audience": "koval-api",
                "people": [{{"subject": "ada", "koval_roles": ["{admin}"]}}{more}],
                "clients": {{"koval-cli": {{"ceiling": ["koval-admin"], "protected_place": true}}}}}}]}}"#
        );
        std::fs::write(self.roles(), text).unwrap();
        std::fs::set_permissions(self.roles(), std::fs::Permissions::from_mode(0o640)).unwrap();
    }
    fn settings(&self, c: &mut Command, port: u16) {
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", self.0.join("tmp"))
            .env("KOVAL_DB", self.0.join("db/koval.db"))
            .env("KOVAL_ARTIFACTS_DIR", self.0.join("artifacts"))
            .env("KOVAL_FC_JOBS_DIR", self.0.join("jobs"))
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", port.to_string())
            .env("KOVAL_ROLE_MAP", self.roles());
    }
    /// `--check-config` with the settings of the start.
    fn check(&self, as_root: bool) -> (bool, String) {
        let mut c = program(as_root);
        self.settings(&mut c, 0);
        let out = c.arg("--check-config").output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn program(as_root: bool) -> Command {
    if !as_root {
        return Command::new(env!("CARGO_BIN_EXE_server"));
    }
    // It becomes the server, so the process keeps its number.
    let mut c = Command::new("unshare");
    c.args(["--user", "--map-root-user", env!("CARGO_BIN_EXE_server")]);
    c
}

/// Only for a child that was not waited for yet, so that the number is still its own.
fn tell(child: &std::process::Child, signal: &str) {
    assert!(Command::new("kill").args([signal, &child.id().to_string()]).status().unwrap().success());
}

#[test]
fn a_file_that_is_not_roots_stops_the_start() {
    let d = Dir::new();
    d.write("koval-admin", "");
    if Command::new("id").arg("-u").output().unwrap().stdout == b"0\n" {
        std::fs::set_permissions(d.roles(), std::fs::Permissions::from_mode(0o662)).unwrap();
    }
    let (good, said) = d.check(false);
    assert!(!good && said.contains("role file") && said.contains("plik") && said.contains("root"), "{said}");
    std::fs::remove_file(d.roles()).unwrap();
    let (good, said) = d.check(false);
    assert!(!good && said.contains("no such file"), "{said}");
    assert!(!d.0.join("db/koval.db").exists(), "nothing was touched");
}

/// The server (with a role file: under `unshare`) and everything it says.
struct Running {
    child: std::process::Child,
    lines: mpsc::Receiver<String>,
}

impl Running {
    fn start(d: &Dir) -> Running {
        Running::start_with(d, true)
    }

    fn start_with(d: &Dir, role_file: bool) -> Running {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut c = program(role_file);
        d.settings(&mut c, port);
        if !role_file {
            c.env_remove("KOVAL_ROLE_MAP").env("KOVAL_OIDC_ISSUER", ISSUER);
        }
        let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (sender, lines) = mpsc::channel();
        for out in [Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stderr.take().unwrap())] {
            let sender = sender.clone();
            std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(sender.send(l))));
        }
        let r = Running { child, lines };
        r.says("listening on");
        r
    }

    /// Waits for a line with this in it.
    #[track_caller]
    fn says(&self, what: &str) {
        let mut seen = Vec::new();
        while seen.last().is_none_or(|l: &String| !l.contains(what)) {
            match self.lines.recv_timeout(Duration::from_secs(60)) {
                Ok(l) => seen.push(l),
                Err(_) => panic!("no \"{what}\" in: {seen:#?}"),
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

#[test]
fn the_running_server_reads_the_file_again_when_told() {
    let d = Dir::new();
    d.write("koval-build", "");
    let (good, said) = d.check(true);
    assert!(!good && said.contains("nobody could administer") && said.contains("nikt nie mógłby"), "{said}");
    d.write("koval-admin", "");
    let (good, said) = d.check(true);
    assert!(good, "{said}");

    let mut server = Running::start(&d);
    d.write("koval-admin", r#", {"subject": "eve", "koval_roles": ["koval-build"]}"#);
    tell(&server.child, "-HUP");
    server.says("person eve: new");
    // A broken one, then a good one: the server is still there.
    std::fs::write(d.roles(), "{").unwrap();
    tell(&server.child, "-HUP");
    server.says("NOT taken");
    d.write("koval-admin", "");
    tell(&server.child, "-HUP");
    server.says("person eve: removed");
    assert!(server.child.try_wait().unwrap().is_none());
}

/// The signal would end a program that does not take it, and systemd would not
/// start the server again.
#[test]
fn a_server_without_a_role_file_survives_the_signal() {
    let d = Dir::new();
    let mut server = Running::start_with(&d, false);
    tell(&server.child, "-HUP");
    server.says("started without one");
    assert!(server.child.try_wait().unwrap().is_none());
}

/// An account of a version that knew no issuers is a `sub`: it is bound to the
/// issuer of the file, but not where the file takes the number from elsewhere.
#[test]
fn the_running_server_binds_accounts_of_before_only_by_sub() {
    let d = Dir::new();
    d.write("koval-admin", "");
    drop(Running::start(&d)); // makes the database
    let db = rusqlite::Connection::open(d.0.join("db/koval.db")).unwrap();
    db.busy_timeout(Duration::from_secs(30)).unwrap();
    db.execute("INSERT INTO tokens (token_hash, name, created_at, is_active, subject, kind) VALUES ('oidc$old', 'oidc:ada', 't', 1, 'ada', 'person')", []).unwrap();
    let issuer = || db.query_row("SELECT issuer FROM tokens WHERE subject = 'ada'", [], |r| r.get::<_, Option<String>>(0)).unwrap();
    let by_sub = std::fs::read_to_string(d.roles()).unwrap();
    std::fs::write(d.roles(), by_sub.replace("\"people\"", "\"subject_at\": [\"uid\"], \"subject_never_reused\": true, \"people\"")).unwrap();
    drop(Running::start(&d));
    assert_eq!(issuer(), None);
    std::fs::write(d.roles(), by_sub).unwrap();
    drop(Running::start(&d));
    assert_eq!(issuer().as_deref(), Some(ISSUER));
}

/// Also without a role file: whoever belongs to another issuer than the one of
/// this start cannot sign in, and what they had open ends.
#[test]
fn a_start_with_another_issuer_ends_what_the_people_of_before_had_open() {
    let d = Dir::new();
    drop(Running::start_with(&d, false)); // makes the database
    let db = rusqlite::Connection::open(d.0.join("db/koval.db")).unwrap();
    db.busy_timeout(Duration::from_secs(30)).unwrap();
    for (id, issuer) in [(101, ISSUER), (102, "https://before.example.org")] {
        db.execute("INSERT INTO tokens (id, token_hash, name, created_at, is_active, issuer, subject, kind) VALUES (?1, 'h' || ?1, 'oidc:x', 't', 1, ?2, 's', 'person')", rusqlite::params![id, issuer]).unwrap();
        db.execute("INSERT INTO access_invitations (made_by, label, created_at, expires_at, code_hash) VALUES (?1, '', 1, 9999999999, 'c' || ?1)", [id]).unwrap();
        db.execute("INSERT INTO install_grants (token_id, project, git_ref, created_at, made_from, code_expires, used_at, pass_expires) VALUES (?1, 'p', 'r', 1, 'x', 1, 1, 9999999999)", [id]).unwrap();
    }
    drop(Running::start_with(&d, false));
    let open = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    for table in ["access_invitations WHERE made_by", "install_grants WHERE token_id"] {
        assert_eq!(open(&format!("SELECT COUNT(*) FROM {table} = 102 AND ended_at IS NULL")), 0, "{table}");
        assert_eq!(open(&format!("SELECT COUNT(*) FROM {table} = 101 AND ended_at IS NULL")), 1, "{table}");
    }
}
