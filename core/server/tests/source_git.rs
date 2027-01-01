//! What the server says about sources, with a stand-in `git` on its PATH:
//! the version it needs, and an address that answers with a redirect.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SHA: &str = "0123456789012345678901234567890123456789";
/// Public addresses written as numbers: no name is resolved, and the
/// stand-in opens no connection.
const WITH_SUBMODULE: &str = "https://93.184.216.34/parent";
const MOVED: &str = "https://93.184.216.34/moved";

/// `fetch` from an address with `moved` in it answers as real git does for a
/// redirect it must not follow (see `source::tests`); the project with a
/// submodule is checked out with one `.gitmodules` entry.
const STAND_IN: &str = r#"#!/bin/sh
echo "$@" >> "@LOG@"
case "$*" in
  --version) echo "git version @VERSION@" ;;
  *" fetch "*/moved*)
    echo "fatal: unable to access 'https://elsewhere.invalid/secret/': The requested URL returned error: 301" >&2
    exit 128 ;;
  *" checkout "*) printf '[submodule "m"]\n' > .gitmodules; echo 'submodules' > .parent ;;
  *" rev-parse "*) echo @SHA@ ;;
  *" ls-tree "*) printf '160000 commit @SHA@\tm\0' ;;
  *" config "*) printf 'submodule.m.path\nm\0submodule.m.url\nhttps://93.184.216.34/moved\0' ;;
esac
"#;

struct Server {
    child: Child,
    dir: PathBuf,
    port: u16,
    /// A break-glass token: no identity provider runs here.
    admin: String,
}

impl Server {
    fn start(version: &str) -> Server {
        let dir = std::env::temp_dir().join(format!("koval_source_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts", "bin"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let git = dir.join("bin/git");
        let log = dir.join("git.log");
        let script = STAND_IN.replace("@LOG@", log.to_str().unwrap()).replace("@VERSION@", version).replace("@SHA@", SHA);
        std::fs::write(&git, script).unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", dir.join("bin").display()))
            .env("TMPDIR", dir.join("tmp"))
            .env("KOVAL_DB", dir.join("db/koval.db"))
            .env("KOVAL_ARTIFACTS_DIR", dir.join("artifacts"))
            .env("KOVAL_FC_JOBS_DIR", dir.join("jobs"))
            .env("KOVAL_BIND", "127.0.0.1")
            .env("KOVAL_PORT", "0")
            .env("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval")
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(dir.join("server.err")).unwrap())
            .spawn()
            .unwrap();
        let port = port_of(&mut child, &dir.join("server.err"));
        let mut s = Server { child, dir, port, admin: String::new() };
        let glass = Command::new(env!("CARGO_BIN_EXE_server"))
            .env_clear()
            .env("KOVAL_DB", s.dir.join("db/koval.db"))
            .args(["admin", "break-glass", "--print"])
            .output()
            .unwrap();
        assert!(glass.status.success(), "{}", String::from_utf8_lossy(&glass.stderr));
        s.admin = String::from_utf8_lossy(&glass.stdout).lines().last().unwrap().to_string();
        s
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn request(&self, method: &str, path: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let admin = &self.admin;
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {admin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (code, out.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default())
    }

    fn plan(&self, project: &str) -> (u16, String) {
        self.request("POST", "/plan", &job(project))
    }

    /// The status text of a build once it has ended.
    fn build(&self, project: &str) -> String {
        let (code, answer) = self.request("POST", "/build", &job(project));
        assert_eq!(code, 202, "{answer}");
        let id = answer.split('"').nth(3).unwrap().to_string();
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let (_, status) = self.request("GET", &format!("/build/{id}/status"), "");
            if status.contains("\"failed\"") || status.contains("\"done\"") {
                return status;
            }
            assert!(Instant::now() < end, "{status}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The port the server got (it was started with port 0), from its own words:
/// a port chosen here could be taken by another program before the server binds it.
fn port_of(child: &mut Child, messages: &Path) -> u16 {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let said = std::fs::read_to_string(messages).unwrap();
        let line = said.split_inclusive('\n').filter(|l| l.ends_with('\n')).find_map(|l| l.trim_end().split_once("listening on http://127.0.0.1:"));
        if let Some((_, rest)) = line {
            return rest.trim_end_matches('.').parse().unwrap();
        }
        assert!(Instant::now() < end && child.try_wait().unwrap().is_none(), "the server did not start: {said}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn job(project: &str) -> String {
    let submodules = if project == WITH_SUBMODULE { r#""submodules":true,"# } else { "" };
    format!(
        r#"{{"project":"{project}","git_ref":"main",{submodules}"hardware":{{"cpu":{{"flags":["avx2"],"cache_topology":"L1:32KB","core_count":4}},
        "memory":{{"total_bytes":8589934592,"available_bytes":4294967296,"bandwidth_mbs":12000.0}},
        "storage":{{"io_uring":false,"o_direct":true,"read_speed_mbs":450.0,"write_speed_mbs":400.0}},"gpu":{{"devices":[]}}}}}}"#
    )
}

#[test]
fn a_git_that_is_too_old_or_unknown_is_not_used_to_fetch_by_name() {
    for version in ["2.36.6", "unknown"] {
        let server = Server::start(version);
        let start = server.read("server.err");
        assert!(start.contains("git 2.37 or newer"), "{version}: no warning at start: {start}");
        // A name that does not exist: with this git it is not even looked up.
        let (code, answer) = server.plan("https://by-name.invalid/r");
        assert_eq!(code, 500, "{version}: {answer}");
        assert!(answer.contains("KV-I0001"), "{answer}");
        let status = server.build("https://by-name.invalid/r");
        assert!(status.contains("git 2.37 or newer"), "{version}: {status}");
        let log = server.read("git.log");
        assert!(log.lines().all(|l| l == "--version"), "{version}: git was used: {log}");
    }
}

#[test]
fn a_redirect_is_explained_for_a_project_and_for_a_submodule() {
    let server = Server::start("2.43.0");
    assert!(!server.read("server.err").contains("git 2.37"));
    for (project, code_of_cause) in [(MOVED, "KV-B0001"), (WITH_SUBMODULE, "KV-B0005")] {
        let (code, answer) = server.plan(project);
        assert_eq!(code, 422, "{project}: {answer}");
        assert!(answer.contains(code_of_cause) && answer.contains("redirect") && answer.contains("final address"), "{answer}");
        assert!(!answer.contains("elsewhere") && !answer.contains("secret"), "git's text passed on: {answer}");
        let status = server.build(project);
        assert!(status.contains("redirect") && !status.contains("elsewhere"), "{status}");
    }
    // One try each (plan and build), for the submodule too.
    let log = server.read("git.log");
    assert_eq!(log.lines().filter(|l| l.contains(" fetch ") && l.contains("/moved")).count(), 4, "{log}");
}
