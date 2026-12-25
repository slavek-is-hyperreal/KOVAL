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

#[test]
fn the_running_server_reads_the_file_again_when_told() {
    let d = Dir::new();
    d.write("koval-build", "");
    let (good, said) = d.check(true);
    assert!(!good && said.contains("nobody could administer") && said.contains("nikt nie mógłby"), "{said}");
    d.write("koval-admin", "");
    let (good, said) = d.check(true);
    assert!(good, "{said}");

    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut c = program(true);
    d.settings(&mut c, port);
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (sender, lines) = mpsc::channel::<String>();
    for out in [Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stderr.take().unwrap())] {
        let sender = sender.clone();
        std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(sender.send(l))));
    }
    drop(sender);
    let mut seen = Vec::new();
    let mut wait_for = |what: &str| loop {
        match lines.recv_timeout(Duration::from_secs(60)) {
            Ok(l) => {
                seen.push(l);
                if seen.last().unwrap().contains(what) {
                    return true;
                }
            }
            Err(_) => {
                eprintln!("no \"{what}\" in: {seen:#?}");
                return false;
            }
        }
    };
    let steps = (|| {
        if !wait_for("listening on") {
            return false;
        }
        d.write("koval-admin", r#", {"subject": "eve", "koval_roles": ["koval-build"]}"#);
        tell(&child, "-HUP");
        if !wait_for("person eve: new") {
            return false;
        }
        // A broken one, twice, then a good one: the server is still there.
        std::fs::write(d.roles(), "{").unwrap();
        tell(&child, "-HUP");
        if !wait_for("NOT taken") {
            return false;
        }
        d.write("koval-admin", "");
        tell(&child, "-HUP");
        wait_for("person eve: removed")
    })();
    let alive = child.try_wait().unwrap().is_none();
    child.kill().ok();
    child.wait().unwrap();
    assert!(steps && alive);
}
