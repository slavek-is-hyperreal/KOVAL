//! What an administrator reads in `journalctl -u koval`: the real program and
//! every line it writes.

use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TOKEN: &str = "koval_0123456789abcdef0123456789abcdef";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = std::env::temp_dir().join(format!("koval_messages_{}", uuid::Uuid::new_v4()));
        for sub in ["db", "tmp", "jobs", "artifacts"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Dir(dir)
    }

    /// Its stderr is a file, and, with `journal`, said to be the journal.
    fn start(&self, journal: bool, env: &[(&str, &str)]) -> Server {
        let file = std::fs::File::create(self.0.join("err")).unwrap();
        let meta = file.metadata().unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.env_clear()
            .envs([("PATH", "/usr/bin:/bin"), ("KOVAL_BIND", "127.0.0.1"), ("KOVAL_PORT", "0"), ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval")])
            .envs([("TMPDIR", "tmp"), ("KOVAL_DB", "db/koval.db"), ("KOVAL_ARTIFACTS_DIR", "artifacts"), ("KOVAL_FC_JOBS_DIR", "jobs")].map(|(k, v)| (k, self.0.join(v))))
            .env("JOURNAL_STREAM", if journal { format!("{}:{}", meta.dev(), meta.ino()) } else { "1:2".into() })
            .envs(env.iter().copied());
        Server { child: c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(file).spawn().unwrap(), err: self.0.join("err") }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Server {
    child: Child,
    err: PathBuf,
}

impl Server {
    /// What it wrote until `done`, or until it ended; and its exit code then.
    fn until(mut self, done: &dyn Fn(&str) -> bool) -> (String, Option<i32>) {
        let end = Instant::now() + Duration::from_secs(60);
        let read = |s: &Server| std::fs::read_to_string(&s.err).unwrap();
        let mut code = None;
        while !done(&read(&self)) && code.is_none() {
            assert!(Instant::now() < end, "{}", read(&self));
            std::thread::sleep(Duration::from_millis(50));
            code = self.child.try_wait().unwrap();
        }
        self.child.kill().ok();
        self.child.wait().unwrap();
        let mut out = String::new();
        self.child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        assert_eq!(out, "", "every message goes to stderr");
        (read(&self), code.and_then(|c| c.code()))
    }
}

fn serves(said: &str) -> bool {
    said.contains("API listening on http://127.0.0.1:")
}

fn is_time(word: &str) -> bool {
    word.len() == "2027-01-01T00:00:00.000Z".len() && word.ends_with('Z') && word.as_bytes()[10] == b'T'
}

#[test]
fn in_the_journal_a_line_has_its_weight_and_no_time() {
    let d = Dir::new();
    let (said, _) = d.start(true, &[]).until(&serves);
    for l in said.lines() {
        assert!(["<3>ERROR ", "<4>WARN ", "<6>INFO "].iter().any(|p| l.starts_with(p)), "{l:?} in {said}");
        assert!(!l.split(' ').take(3).any(is_time) && !l.contains('\u{1b}'), "{l:?}");
    }
    let port = said.lines().last().unwrap().split_once("listening on http://127.0.0.1:").unwrap().1;
    assert!(port.trim_end_matches('.').parse::<u16>().is_ok(), "{said}");
    // In both languages, each on its line.
    assert!(said.contains("<4>WARN no signing keys") && said.contains("<4>WARN brak kluczy podpisu"), "{said}");
}

#[test]
fn elsewhere_a_line_begins_with_its_time() {
    let d = Dir::new();
    let (said, _) = d.start(false, &[]).until(&serves);
    for l in said.lines() {
        let words: Vec<&str> = l.splitn(3, ' ').collect();
        assert!(is_time(words[0]) && ["ERROR", "WARN", "INFO"].contains(&words[1]), "{l:?}");
    }
}

#[test]
fn a_program_reads_json_and_the_level_leaves_out_the_rest() {
    let d = Dir::new();
    let (said, _) = d.start(false, &[("KOVAL_MESSAGES_FORMAT", "json")]).until(&serves);
    let all: Vec<serde_json::Value> = said.lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"))).collect();
    assert!(all.iter().all(|v| is_time(v["time"].as_str().unwrap()) && v["message"].is_string()), "{said}");
    let keys = all.iter().find(|v| v["message"].as_str().unwrap().starts_with("no signing keys")).unwrap();
    assert!(keys["level"] == "warn" && keys["pl"].as_str().unwrap().starts_with("brak kluczy"), "{said}");

    let socket = || std::fs::read_dir(d.0.join("db")).unwrap().flatten().any(|e| std::os::unix::fs::FileTypeExt::is_socket(&e.file_type().unwrap()));
    for e in std::fs::read_dir(d.0.join("db")).unwrap().flatten() {
        if std::os::unix::fs::FileTypeExt::is_socket(&e.file_type().unwrap()) {
            std::fs::remove_file(e.path()).unwrap();
        }
    }
    let (said, code) = d.start(true, &[("KOVAL_MESSAGES_LEVEL", "warn")]).until(&|_| socket());
    assert!(code.is_none() && said.contains("<4>WARN no signing keys") && !said.contains("INFO"), "{said}");
}

/// The values come from the settings here; the same place cleans them all.
#[test]
fn a_secret_and_what_acts_on_a_terminal_do_not_get_out() {
    let d = Dir::new();
    std::fs::write(d.0.join("password"), "hunter2-hunter2\n").unwrap();
    let evil = format!("a\u{1b}[31m{TOKEN}\u{202e}hunter2-hunter2\u{7}");
    let (said, code) = d.start(true, &[("KOVAL_BIND", &evil), ("KOVAL_SMTP_PASSWORD_FILE", d.0.join("password").to_str().unwrap())]).until(&|_| false);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.starts_with("<3>ERROR koval-server: KOVAL_BIND is not an IP address: a") && said.contains("[masked:token]"), "{said}");
    assert!(!said.chars().any(|c| c != '\n' && (c.is_control() || c == '\u{202e}')), "{said:?}");
    assert!(!said.contains("hunter2") && !said.contains("0123456789abcdef"), "{said}");
}

#[test]
fn a_wrong_setting_stops_the_start_and_a_panic_is_one_line() {
    let d = Dir::new();
    for (name, value) in [("KOVAL_MESSAGES_LEVEL", "debug"), ("KOVAL_MESSAGES_FORMAT", "xml")] {
        let (said, code) = d.start(true, &[(name, value)]).until(&|_| false);
        assert!(code == Some(1) && said.lines().count() == 2 && said.contains(&format!("{name} must be one of")) && said.contains(&format!("{name} musi być")), "{said}");
    }
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let (said, code) = d.start(true, &[("KOVAL_PORT", &port)]).until(&|_| false);
    assert_eq!(code, Some(101), "{said}");
    let last = said.lines().last().unwrap();
    assert!(last.starts_with("<3>ERROR thread 'main' panicked at ") && last.ends_with(&format!(": Failed to bind to 127.0.0.1:{port}")), "{said}");
}
