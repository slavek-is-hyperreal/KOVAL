//! The whole installer, run by real shells against a mock server on this machine: a temporary HOME, a PATH of
//! chosen tools, no terminal (`setsid`), and a `sudo` that only records that it was called.

use super::{render_install_script, ProbeChoice};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOOLS: &[&str] = &[
    "uname", "mktemp", "rm", "od", "tr", "getconf", "chmod", "grep", "sed", "awk", "tar", "gzip", "mkdir", "cp", "cat", "basename", "dirname", "sort",
    "head", "tail", "cut", "find", "mv", "ls", "readlink", "mkfifo",
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Shell {
    /// `dash` with the system's GNU tools.
    Dash,
    /// `dash` with the BusyBox tools.
    DashBusyboxTools,
    /// BusyBox `sh`, which runs its own tools whatever `PATH` says.
    Busybox,
    /// `bash` with the system's GNU tools; only in the tests that say so ([`shells_and_bash`]).
    Bash,
}

pub(crate) fn program(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

/// The shells to run with. A test that ran nothing must not pass.
pub(crate) fn shells() -> Vec<Shell> {
    let mut all = Vec::new();
    if program("dash").is_some() {
        all.push(Shell::Dash);
        if program("busybox").is_some() {
            all.push(Shell::DashBusyboxTools);
        }
    }
    if program("busybox").is_some() {
        all.push(Shell::Busybox);
    }
    assert!(!all.is_empty(), "neither dash nor busybox is installed: the installer was not run");
    eprintln!("installer run with: {all:?}");
    all
}

fn shells_and_bash() -> Vec<Shell> {
    let mut all = shells();
    if program("bash").is_some() {
        all.push(Shell::Bash);
    }
    all
}

/// `shell` as the start of a command line, in a session of its own (no terminal).
fn alone(shell: Shell, before: &[&str]) -> Command {
    let mut command = Command::new(program("setsid").expect("the test needs setsid"));
    command.args(before);
    match shell {
        Shell::Busybox => command.arg(program("busybox").unwrap()).arg("sh"),
        Shell::Bash => command.arg(program("bash").unwrap()),
        _ => command.arg(program("dash").unwrap()),
    };
    command
}

/// A run on a busy machine takes some seconds. One that takes this long never ends.
pub(crate) const LIMIT: Duration = Duration::from_secs(180);

fn end_group(child: &mut Child) {
    Command::new("sh").args(["-c", &format!("kill -s KILL -- -{}", child.id())]).stderr(Stdio::null()).status().ok();
    child.kill().ok();
    child.wait().ok();
}

/// Waits for the end of a command that leads its own process group, and reads what it says meanwhile. After `limit` the
/// group is killed and the test fails: no test waits for ever.
pub(crate) fn finish(mut child: Child, limit: Duration, what: &str) -> Output {
    fn reader(from: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (to, all) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(mut from) = from {
                from.read_to_end(&mut text).ok();
            }
            to.send(text).ok();
        });
        all
    }
    let (out, err) = (reader(child.stdout.take()), reader(child.stderr.take()));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > limit {
            end_group(&mut child);
            let said = |from: std::sync::mpsc::Receiver<Vec<u8>>| String::from_utf8_lossy(&from.recv_timeout(Duration::from_secs(5)).unwrap_or_default()).into_owned();
            panic!("{what}: still running after {} s, killed. It said:\n{}{}", limit.as_secs(), said(out), said(err));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut said = |from: std::sync::mpsc::Receiver<Vec<u8>>| {
        from.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| {
            end_group(&mut child);
            panic!("{what}: it has ended, but something that it started still holds its output")
        })
    };
    let (stdout, stderr) = (said(out), said(err));
    Output { status, stdout, stderr }
}

// --- archives, written header by header so that every kind of entry can be made ---

#[derive(Clone)]
pub(crate) struct Entry {
    name: String,
    kind: u8,
    link: String,
    mode: u32,
    data: Vec<u8>,
}

fn entry(name: &str, kind: u8, link: &str, mode: u32, data: &[u8]) -> Entry {
    Entry { name: name.into(), kind, link: link.into(), mode, data: data.to_vec() }
}
fn file(name: &str) -> Entry {
    entry(name, b'0', "", 0o755, b"#!/bin/sh\necho hello\n")
}
fn symlink(name: &str, to: &str) -> Entry {
    entry(name, b'2', to, 0o777, b"")
}
fn dir(name: &str) -> Entry {
    entry(name, b'5', "", 0o755, b"")
}

fn header(e: &Entry, name: &str) -> [u8; 512] {
    let mut h = [0u8; 512];
    let mut put = |at: usize, len: usize, v: &[u8]| h[at..at + v.len().min(len)].copy_from_slice(&v[..v.len().min(len)]);
    put(0, 100, name.as_bytes());
    put(100, 8, format!("{:07o}", e.mode).as_bytes());
    put(108, 8, b"0000000");
    put(116, 8, b"0000000");
    put(124, 12, format!("{:011o}", e.data.len()).as_bytes());
    put(136, 12, b"14000000000");
    put(148, 8, b"        ");
    put(156, 1, &[e.kind]);
    put(157, 100, e.link.as_bytes());
    put(257, 8, b"ustar  \0");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().div_ceil(512) * 512, 0);
}

pub(crate) fn archive(entries: &[Entry]) -> Vec<u8> {
    let mut tar = Vec::new();
    for e in entries {
        if e.name.len() > 100 {
            let long = entry("././@LongLink", b'L', "", 0o644, format!("{}\0", e.name).as_bytes());
            tar.extend_from_slice(&header(&long, &long.name));
            tar.extend_from_slice(&long.data);
            pad(&mut tar);
        }
        tar.extend_from_slice(&header(e, &e.name));
        tar.extend_from_slice(&e.data);
        pad(&mut tar);
    }
    tar.resize(tar.len() + 1024, 0);
    let mut gzip = Command::new("gzip").arg("-c").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = gzip.stdin.take().unwrap();
    let write = std::thread::spawn(move || input.write_all(&tar).unwrap());
    let out = gzip.wait_with_output().unwrap().stdout;
    write.join().unwrap();
    out
}

pub(crate) fn good() -> Vec<Entry> {
    vec![
        file("prog"),
        dir("include/"),
        entry("include/foo.h", b'0', "", 0o644, b"int foo(void);\n"),
        dir("lib/"),
        entry("lib/libfoo.so.1.2", b'0', "", 0o755, b"library"),
        symlink("lib/libfoo.so.1", "libfoo.so.1.2"),
        symlink("lib/libfoo.so", "libfoo.so.1"),
        dir("lib/pkgconfig/"),
        entry("lib/pkgconfig/foo.pc", b'0', "", 0o644, b"prefix=/usr\nlibdir=/usr/lib\n"),
    ]
}

// --- the mock server ---

#[derive(Clone)]
struct Served {
    archive: Vec<u8>,
    /// What the status answer says about the checksum, as JSON.
    sha: String,
    bundle: bool,
    /// Status requests that get no answer before the server is "back".
    down: usize,
    /// Paths starting with the first member answer with this status and `Location: <third><path>`.
    redirect: Option<(&'static str, u16, String)>,
    /// The whole status answer, instead of the ordinary one.
    status: Option<String>,
    /// The answer to the build request, instead of the ordinary one.
    build: Option<String>,
    /// What is served after the archive was downloaded once: the next version of the program.
    next: Option<Box<Served>>,
    /// The hardware probe, instead of one that ends at once.
    probe: Option<String>,
}

impl Served {
    fn of(entries: &[Entry]) -> Self {
        let archive = archive(entries);
        let sha = format!("\"{}\"", hex(&archive));
        Served { archive, sha, bundle: true, down: 0, redirect: None, status: None, build: None, next: None, probe: None }
    }
}

fn hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn serve(served: Served) -> (String, Arc<Mutex<Vec<String>>>) {
    let (url, seen, _) = serve_and_keep(served);
    (url, seen)
}

type Kept<T> = Arc<Mutex<Vec<T>>>;

/// The address, the paths that were asked for, and all that arrived: headers and bodies.
fn serve_and_keep(mut served: Served) -> (String, Kept<String>, Kept<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let all = Arc::new(Mutex::new(Vec::new()));
    let kept = all.clone();
    let polls = Arc::new(AtomicUsize::new(0));
    // The thread ends with the test process.
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                kept.lock().unwrap().extend_from_slice(line.as_bytes());
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = Vec::new();
            reader.take(length).read_to_end(&mut body).ok();
            kept.lock().unwrap().extend_from_slice(&body);
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
            log.lock().unwrap().push(path.clone());
            if let Some((_, status, to)) = served.redirect.as_ref().filter(|(prefix, ..)| path.starts_with(prefix)) {
                let head = format!("HTTP/1.1 {status} X\r\nLocation: {to}{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                stream.write_all(head.as_bytes()).ok();
                continue;
            }
            let (code, body): (&str, Vec<u8>) = if path.starts_with("/probe/static/") {
                ("200 OK", served.probe.clone().unwrap_or_else(|| "#!/bin/sh\necho '{}'\n".into()).into_bytes())
            } else if path.starts_with("/forge/install") {
                ("200 OK", served.build.clone().unwrap_or_else(|| r#"{"status":"building","job_id":"job-1"}"#.into()).into_bytes())
            } else if path == "/build/job-1/status" {
                if polls.fetch_add(1, Ordering::SeqCst) < served.down {
                    continue;
                }
                ("200 OK", served.status.clone().unwrap_or_else(|| format!("{{\"status\":\"done\",\"artifact_sha256\":{}}}", served.sha)).into_bytes())
            } else if path == "/build/job-1/binary" {
                ("200 OK", served.archive.clone())
            } else if path == "/build/job-1/provenance" && served.bundle {
                ("200 OK", b"{}".to_vec())
            } else {
                ("404 Not Found", Vec::new())
            };
            let head = format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(head.as_bytes()).ok();
            stream.write_all(&body).ok();
            if path == "/build/job-1/binary" {
                if let Some(next) = served.next.take() {
                    served = *next;
                }
            }
        }
    });
    (url, seen, all)
}

// --- the machine the script runs on ---

pub(crate) struct Machine {
    pub(crate) root: PathBuf,
    pub(crate) shell: Shell,
}

pub(crate) struct Run {
    pub(crate) ok: bool,
    pub(crate) out: String,
    requests: Vec<String>,
}

impl Machine {
    pub(crate) fn new(shell: Shell) -> Self {
        let root = std::env::temp_dir().join(format!("koval_installer_{}", uuid::Uuid::new_v4()));
        for d in ["bin", "home", "tmp", "outside"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("outside/canary"), "canary").unwrap();
        let m = Machine { root, shell };
        for tool in TOOLS {
            m.tool(tool);
        }
        m.tool("sha256sum");
        // With the BusyBox tools there is no curl: the script uses its wget.
        match shell {
            Shell::Dash | Shell::Bash => m.tool("curl"),
            _ => m.tool("wget"),
        }
        // A busy wait would make the retry tests slow.
        m.script("sleep", "exit 0");
        m.script("sudo", &format!("echo \"$@\" >> '{}'; exit 1", m.root.join("sudo-called").display()));
        m
    }

    pub(crate) fn tool(&self, name: &str) {
        let real = match (self.shell, name) {
            (Shell::Dash | Shell::Bash, _) | (_, "curl" | "shasum" | "openssl") => program(name),
            _ => program("busybox"),
        };
        let real = real.unwrap_or_else(|| panic!("the test needs '{name}'"));
        let link = self.root.join("bin").join(name);
        std::fs::remove_file(&link).ok();
        std::os::unix::fs::symlink(real, link).unwrap();
    }

    fn remove(&self, name: &str) {
        std::fs::remove_file(self.root.join("bin").join(name)).unwrap();
    }

    pub(crate) fn script(&self, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let p = self.root.join("bin").join(name);
        std::fs::remove_file(&p).ok();
        std::fs::write(&p, format!("#!{}\n{body}\n", program("sh").unwrap().display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A `koval` that reads its standard input, records how it was called and ends with `status`.
    fn koval(&self, status: i32) {
        let log = self.root.join("koval-called");
        let cat = program("cat").unwrap();
        self.script("koval", &format!("{} >/dev/null; echo \"$KOVAL_SERVER $*\" >> '{}'; exit {status}", cat.display(), log.display()));
    }

    fn pin_keys(&self) {
        let d = self.root.join("home/.config/koval");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("trusted-keys.json"), "{}").unwrap();
    }

    fn run(&self, served: Served, env: &[(&str, &str)]) -> Run {
        self.run_edited(served, env, |script| script)
    }

    /// [`Machine::run`] with a script changed on the way.
    fn run_edited(&self, served: Served, env: &[(&str, &str)], edit: impl Fn(String) -> String) -> Run {
        let (url, seen) = serve(served);
        self.run_at(&url, &seen, env, edit)
    }

    /// [`Machine::run_edited`] with a server that is already there.
    fn run_at(&self, url: &str, seen: &Mutex<Vec<String>>, env: &[(&str, &str)], edit: impl Fn(String) -> String) -> Run {
        let template = include_str!("../assets/install.sh");
        let script = render_install_script(template, url, "https://example.com/p", "main", ProbeChoice::default()).unwrap();
        let path = self.root.join("install.sh");
        std::fs::write(&path, edit(script)).unwrap();
        // Piped into the shell, as with `curl ... | sh`; `setsid`: there is no terminal to ask.
        let child = alone(self.shell, &["-w"])
            .stdin(std::fs::File::open(&path).unwrap())
            .env_clear()
            .env("PATH", self.root.join("bin"))
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("KOVAL_LANG", "en")
            .env("KOVAL_TOKEN", "tok")
            .envs(env.iter().copied())
            .current_dir(&self.root)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let out = finish(child, LIMIT, &format!("{:?}", self.shell));
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let requests = seen.lock().unwrap().clone();
        Run { ok: out.status.success(), out: text, requests }
    }

    /// The same in a terminal, where `typed` is typed.
    fn run_in_a_terminal(&self, served: Served, typed: &str, edit: impl Fn(String) -> String) -> Run {
        let (url, seen) = serve(served);
        self.run_in_a_terminal_at(&url, &seen, typed, edit)
    }

    fn run_in_a_terminal_at(&self, url: &str, seen: &Mutex<Vec<String>>, typed: &str, edit: impl Fn(String) -> String) -> Run {
        let script = render_install_script(include_str!("../assets/install.sh"), url, "https://example.com/p", "main", ProbeChoice::default()).unwrap();
        std::fs::write(self.root.join("install.sh"), edit(script)).unwrap();
        let shell = match self.shell {
            Shell::Busybox => format!("{} sh", program("busybox").unwrap().display()),
            Shell::Bash => program("bash").unwrap().display().to_string(),
            _ => program("dash").unwrap().display().to_string(),
        };
        let mut child = Command::new(program("script").expect("the test needs script(1)"))
            .args(["-q", "-e", "-c", &format!("{shell} < '{}'", self.root.join("install.sh").display()), "/dev/null"])
            .env_clear()
            .env("PATH", self.root.join("bin"))
            .env("SHELL", "/bin/sh")
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("KOVAL_LANG", "en")
            .env("KOVAL_TOKEN", "tok")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Kept open until the end: its end would be an end of the terminal's input.
        let mut input = child.stdin.take().unwrap();
        input.write_all(typed.as_bytes()).unwrap();
        let out = finish(child, LIMIT, &format!("{:?} in a terminal", self.shell));
        drop(input);
        let requests = seen.lock().unwrap().clone();
        Run { ok: out.status.success(), out: String::from_utf8_lossy(&out.stdout).into_owned(), requests }
    }

    pub(crate) fn installed(&self, path: &str) -> bool {
        self.root.join("home/.local").join(path).symlink_metadata().is_ok()
    }

    /// Nothing installed, nothing written outside, `sudo` not called.
    fn untouched(&self) -> bool {
        let outside: Vec<_> = std::fs::read_dir(self.root.join("outside")).unwrap().map(|e| e.unwrap().file_name()).collect();
        !["home/.local/bin", "home/.local/lib", "home/.local/include", "sudo-called", "written", "tmp/written"].iter().any(|p| self.root.join(p).symlink_metadata().is_ok())
            && outside == ["canary"]
            && std::fs::read_to_string(self.root.join("outside/canary")).unwrap() == "canary"
    }

    fn assert_untouched(&self, what: &str) {
        assert!(self.untouched(), "{what}: something was installed or written");
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // An unpacked directory may have been left without permissions.
        Command::new("chmod").args(["-R", "u+rwX"]).arg(&self.root).status().ok();
        std::fs::remove_dir_all(&self.root).ok();
    }
}

#[test]
fn installer_installs_programs_and_libraries_and_claims_no_signature() {
    for shell in shells() {
        let m = Machine::new(shell);
        let r = m.run(Served::of(&good()), &[]);
        assert!(r.ok, "{shell:?}: {}", r.out);
        for p in ["bin/prog", "lib/libfoo.so", "lib/libfoo.so.1", "lib/libfoo.so.1.2", "include/foo.h"] {
            assert!(m.installed(p), "{shell:?}: {p}: {}", r.out);
        }
        let pc = std::fs::read_to_string(m.root.join("home/.local/lib/pkgconfig/foo.pc")).unwrap();
        assert!(pc.contains(&format!("libdir={}/lib", m.root.join("home/.local").display())), "{shell:?}: {pc}");
        assert!(r.out.contains("equals the one the server states"), "{shell:?}: {}", r.out);
        assert!(r.out.contains("Signature NOT checked"), "{shell:?}: {}", r.out);
        assert!(r.out.contains("koval job download job-1 --extract"), "{shell:?}: {}", r.out);
        assert!(r.out.contains("Program: ") && !r.out.contains("Ready, run it"), "{shell:?}: {}", r.out);
    }
}

/// The archive as the server itself packs it, with the system's `tar`.
#[test]
fn installer_takes_an_archive_the_server_packed() {
    for shell in shells() {
        let m = Machine::new(shell);
        let out = m.root.join("built");
        let long = format!("include/{}/{}.h", "d".repeat(90), "n".repeat(90));
        let names = ["prog", "[", "include/foo.h", long.as_str(), "lib/libfoo.a", "lib/pkgconfig/foo.pc", "share/pkgconfig/bar.pc"];
        for name in names {
            std::fs::create_dir_all(out.join(name).parent().unwrap()).unwrap();
            std::fs::write(out.join(name), "#!/bin/sh\n").unwrap();
        }
        let packed = m.root.join("packed.tar.gz");
        crate::worker::package_outputs(&out, &packed).unwrap();
        let mut served = Served::of(&good());
        served.archive = std::fs::read(&packed).unwrap();
        served.sha = format!("\"{}\"", hex(&served.archive));
        let r = m.run(served, &[]);
        assert!(r.ok, "{shell:?}: {}", r.out);
        for p in ["bin/prog", "bin/[", "include/foo.h", long.as_str(), "lib/libfoo.a", "lib/pkgconfig/foo.pc", "share/pkgconfig/bar.pc"] {
            assert!(m.installed(p), "{shell:?}: {p}: {}", r.out);
        }
    }
}

#[test]
fn installer_compares_the_checksum_with_any_of_four_programs() {
    for tool in ["shasum", "openssl", "busybox"] {
        if program(tool).is_none() || program("dash").is_none() {
            eprintln!("not run without {tool}");
            continue;
        }
        let m = Machine::new(Shell::Dash);
        m.remove("sha256sum");
        std::os::unix::fs::symlink(program(tool).unwrap(), m.root.join("bin").join(tool)).unwrap();
        let r = m.run(Served::of(&good()), &[]);
        assert!(r.ok && r.out.contains("equals the one the server states"), "{tool}: {}", r.out);
        let mut wrong = Served::of(&good());
        wrong.sha = format!("\"{}\"", "0".repeat(64));
        let m2 = Machine::new(Shell::Dash);
        m2.remove("sha256sum");
        std::os::unix::fs::symlink(program(tool).unwrap(), m2.root.join("bin").join(tool)).unwrap();
        let r = m2.run(wrong, &[("KOVAL_ALLOW_NO_CHECKSUM", "1")]);
        assert!(!r.ok && r.out.contains("does not have the SHA-256"), "{tool}: {}", r.out);
        m2.assert_untouched(tool);
    }
}

/// BusyBox `sh` brings its own `sha256sum`, so a machine without any such program is made with `dash`.
#[test]
fn installer_stops_without_a_checksum_unless_told() {
    if program("dash").is_none() {
        eprintln!("not run without dash");
        return;
    }
    let m = Machine::new(Shell::Dash);
    m.remove("sha256sum");
    let r = m.run(Served::of(&good()), &[]);
    assert!(!r.ok && r.out.contains("KOVAL_ALLOW_NO_CHECKSUM=1"), "{}", r.out);
    assert_eq!(r.requests, Vec::<String>::new(), "it must stop before anything is asked for");
    m.assert_untouched("no tool");
    let r = m.run(Served::of(&good()), &[("KOVAL_ALLOW_NO_CHECKSUM", "1")]);
    assert!(r.ok && r.out.contains("checksum was NOT compared"), "{}", r.out);
    assert!(!r.out.contains("equals the one") && m.installed("bin/prog"), "{}", r.out);
    for shell in shells() {
        for sha in ["null", "\"\"", "\"abc; id\""] {
            let m = Machine::new(shell);
            let mut served = Served::of(&good());
            served.sha = sha.into();
            let r = m.run(served, &[]);
            assert!(!r.ok && r.out.contains("stated no SHA-256"), "{shell:?} {sha}: {}", r.out);
            m.assert_untouched(sha);
        }
    }
}

#[test]
fn installer_has_the_signature_checked_by_koval_with_pinned_keys() {
    for shell in shells() {
        // Verified.
        let m = Machine::new(shell);
        m.pin_keys();
        m.koval(0);
        let r = m.run(Served::of(&good()), &[]);
        assert!(r.ok, "{shell:?}: {}", r.out);
        assert!(r.out.contains("Signature verified") && r.out.contains("Ready, run it: "), "{shell:?}: {}", r.out);
        assert!(!r.out.contains("NOT checked"), "{shell:?}: {}", r.out);
        let called = std::fs::read_to_string(m.root.join("koval-called")).unwrap();
        let words: Vec<&str> = called.split_whitespace().collect();
        assert!(words[0].starts_with("http://127.0.0.1:") && words[1] == "verify" && words[3] == "--bundle", "{called}");
        assert!(words[2].ends_with("/archive.tar.gz"), "{called}");
        // Refused by koval.
        let m = Machine::new(shell);
        m.pin_keys();
        m.koval(20);
        let r = m.run(Served::of(&good()), &[]);
        assert!(!r.ok && r.out.contains("did not succeed"), "{shell:?}: {}", r.out);
        m.assert_untouched("bad signature");
        // Keys, and nothing signed.
        let m = Machine::new(shell);
        m.pin_keys();
        m.koval(0);
        let mut served = Served::of(&good());
        served.bundle = false;
        let r = m.run(served, &[]);
        assert!(!r.ok && r.out.contains("koval job download job-1 --allow-unsigned"), "{shell:?}: {}", r.out);
        m.assert_untouched("unsigned");
        // koval without keys: it is not asked, and nothing is claimed.
        let m = Machine::new(shell);
        m.koval(0);
        let r = m.run(Served::of(&good()), &[]);
        assert!(r.ok && r.out.contains("no keys are pinned") && !r.out.contains("Ready"), "{shell:?}: {}", r.out);
        assert!(!m.root.join("koval-called").exists(), "{shell:?}");
        // Keys without koval.
        let m = Machine::new(shell);
        m.pin_keys();
        let r = m.run(Served::of(&good()), &[]);
        assert!(r.ok && r.out.contains("koval is not installed") && !r.out.contains("Ready"), "{shell:?}: {}", r.out);
    }
}

/// Only files, directories and links between files of one directory are unpacked.
#[test]
fn installer_accepts_only_files_directories_and_links_within_one_directory() {
    for shell in shells() {
        let outside = Machine::new(shell);
        let canary = outside.root.join("outside/canary").display().to_string();
        drop(outside);
        // Names that name the canary directory of the machine under test are filled in below.
        type Case = (&'static str, Box<dyn Fn(&str) -> Vec<Entry>>);
        let case = |name: &'static str, make: fn(&str) -> Vec<Entry>| -> Case { (name, Box::new(make)) };
        let cases: Vec<Case> = vec![
            case("link to an absolute path", |o| vec![file("prog"), dir("lib/"), symlink("lib/x.so", &format!("{o}/canary"))]),
            case("link upwards", |_| vec![file("prog"), dir("lib/"), symlink("lib/x.so", "../prog")]),
            case("link into another directory", |_| vec![dir("lib/"), file("lib/a"), symlink("prog", "lib/a")]),
            case("link to nothing", |_| vec![file("prog"), symlink("other", "missing")]),
            case("link cycle", |_| vec![file("prog"), symlink("a", "b"), symlink("b", "a")]),
            case("link to a directory", |_| vec![file("prog"), dir("lib/"), symlink("l", "lib")]),
            case("file below a link", |o| vec![symlink("d", o), file("d/written")]),
            case("file below a link with ./", |o| vec![symlink("./d", o), file("./d/written")]),
            case("link and file of one name", |o| vec![symlink("prog", &format!("{o}/canary")), file("prog")]),
            case("a name twice", |_| vec![file("prog"), file("./prog")]),
            case("absolute name", |o| vec![file(&format!("{o}/written"))]),
            case("name with ..", |_| vec![file("../written")]),
            case("name with .. inside", |_| vec![file("lib/../../written")]),
            case("long name with ..", |_| vec![file(&format!("{}/../../written", "a".repeat(120)))]),
            case("hard link", |_| vec![file("prog"), entry("other", b'1', "prog", 0o755, b"")]),
            case("hard link to outside", |o| vec![file("prog"), entry("other", b'1', &format!("{o}/canary"), 0o755, b"")]),
            case("character device", |_| vec![file("prog"), entry("dev", b'3', "", 0o644, b"")]),
            case("block device", |_| vec![file("prog"), entry("dev", b'4', "", 0o644, b"")]),
            case("pipe", |_| vec![file("prog"), entry("pipe", b'6', "", 0o644, b"")]),
            case("set-uid file", |_| vec![entry("prog", b'0', "", 0o4755, b"x")]),
            case("set-gid file", |_| vec![entry("prog", b'0', "", 0o2755, b"x")]),
            case("newline in a name", |_| vec![file("prog\nother")]),
            case("newline in a link target", |_| vec![file("prog"), symlink("l", "prog\n-rwxr-xr-x 0/0 1 2000-01-01 00:00 x")]),
            case("control character in a name", |_| vec![file("prog\u{1b}[2J")]),
            case("directory without permissions", |o| vec![file("prog"), entry("lib/", b'5', "", 0, b""), symlink("lib/x.so", &format!("{o}/canary"))]),
            case("top directory without permissions", |o| vec![entry("./", b'5', "", 0, b""), symlink("prog", &format!("{o}/canary"))]),
        ];
        let o = Path::new(&canary).parent().unwrap().display().to_string();
        let mut wrong = Vec::new();
        for (what, make) in &cases {
            let m = Machine::new(shell);
            let mine = m.root.join("outside").display().to_string();
            assert_eq!(o.len(), mine.len());
            let r = m.run(Served::of(&make(&mine)), &[]);
            let refused = !r.ok && r.out.contains("the archive was not unpacked");
            if !refused || !m.untouched() {
                wrong.push(*what);
            }
        }
        assert!(wrong.is_empty(), "{shell:?}: not refused, or something was touched: {wrong:?}");
        // Not an archive at all.
        let m = Machine::new(shell);
        let mut served = Served::of(&good());
        served.archive = b"<html>sorry</html>".to_vec();
        served.sha = format!("\"{}\"", hex(&served.archive));
        let r = m.run(served, &[]);
        assert!(!r.ok && r.out.contains("the archive was not unpacked"), "{shell:?}: {}", r.out);
    }
}

#[test]
fn installer_waits_for_a_restarted_server() {
    for shell in shells() {
        let m = Machine::new(shell);
        let mut served = Served::of(&good());
        served.down = 2;
        let r = m.run(served, &[]);
        assert!(r.ok && r.out.contains("trying again") && m.installed("bin/prog"), "{shell:?}: {}", r.out);
        assert_eq!(r.out.matches("trying again").count(), 1, "{}", r.out);
    }
    // The end of the patience: only where `sleep` can be replaced.
    if program("dash").is_some() {
        let m = Machine::new(Shell::Dash);
        let mut served = Served::of(&good());
        served.down = usize::MAX;
        let r = m.run(served, &[]);
        assert!(!r.ok && r.out.contains("keep failing"), "{}", r.out);
        assert_eq!(r.requests.iter().filter(|p| p.ends_with("/status")).count(), 60);
        m.assert_untouched("server gone");
    }
}

/// The clients of a machine with a real shell: curl, else the GNU wget of the system.
fn clients() -> Vec<(Shell, &'static str)> {
    let mut clients = Vec::new();
    for shell in shells() {
        match shell {
            Shell::Dash => {
                clients.push((shell, "curl"));
                if program("wget").is_some() {
                    clients.push((shell, "wget"));
                } else {
                    eprintln!("SKIPPED: no GNU wget on this machine");
                }
            }
            _ => clients.push((shell, "busybox wget")),
        }
    }
    clients
}

fn machine_with(shell: Shell, client: &str) -> Machine {
    let m = Machine::new(shell);
    if shell == Shell::Dash && client == "wget" {
        m.remove("curl");
        m.tool("wget");
    }
    m
}

#[test]
fn installer_keeps_to_the_server_address() {
    let mut wrong = Vec::new();
    for (shell, client) in clients() {
        // With BusyBox wget the redirect of the whole server is the case under test.
        let paths: &[&'static str] = match client {
            "busybox wget" => &["/"],
            _ => &["/", "/forge/install", "/build/job-1/status", "/build/job-1/binary", "/build/job-1/provenance"],
        };
        for &path in paths {
            for status in [301, 302, 307, 308] {
                let (other, arrived) = serve(Served::of(&good()));
                let m = machine_with(shell, client);
                if path.ends_with("provenance") {
                    m.koval(0);
                    m.pin_keys();
                }
                let mut served = Served::of(&good());
                served.redirect = Some((path, status, other));
                let r = m.run(served, &[]);
                let mut arrived = arrived.lock().unwrap().clone();
                if client == "busybox wget" {
                    arrived.retain(|p| !p.starts_with("/probe/static/"));
                }
                let what = format!("{client} {status} {path}");
                if !arrived.is_empty() {
                    wrong.push(format!("{what}: arrived elsewhere: {arrived:?}"));
                }
                if r.ok || !m.untouched() {
                    wrong.push(format!("{what}: installed"));
                }
                if path == "/" && !(r.out.contains("redirect") && r.out.contains("KOVAL_PUBLIC_URL") && r.requests.len() == 1) {
                    wrong.push(format!("{what}: not explained, requests {:?}: {}", r.requests, r.out));
                }
                if r.out.trim_end().ends_with("Server...") {
                    wrong.push(format!("{what}: ended without a word"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn installer_works_with_a_wget_that_cannot_show_headers() {
    let Some(busybox) = program("busybox") else {
        eprintln!("SKIPPED: no BusyBox on this machine");
        return;
    };
    let m = Machine::new(Shell::DashBusyboxTools);
    m.script("wget", &format!("case \"$*\" in *--help*) echo '\t-q\t\tQuiet' >&2; exit 0 ;; esac\nfor a in \"$@\"; do [ \"$a\" = -S ] && {{ echo 'wget: unrecognized option: S' >&2; exit 1; }}; done\nexec '{}' wget \"$@\"", busybox.display()));
    let r = m.run(Served::of(&good()), &[]);
    assert!(r.ok && m.installed("bin/prog"), "{}", r.out);
}

// --- further cases ---

#[test]
fn installer_prints_no_control_characters_of_a_failed_build() {
    let mut wrong = Vec::new();
    for shell in shells() {
        let m = Machine::new(shell);
        let mut served = Served::of(&good());
        let message = "error: x\r--> all is well \u{8}\u{c}\u{1b}[2J \u{9b}2J \u{202e}txt\nsecond line";
        served.status = Some(serde_json::json!({"status": "failed", "error_msg": message}).to_string());
        let r = m.run(served, &[]);
        assert!(!r.ok && r.out.contains("error: x"), "{shell:?}: {}", r.out);
        let bad: Vec<char> = r.out.chars().filter(|c| (c.is_control() && *c != '\n') || *c == '\u{202e}').collect();
        if !bad.is_empty() {
            wrong.push(format!("{shell:?}: {bad:?}"));
        }
        if !r.out.contains("second line") {
            wrong.push(format!("{shell:?}: only the first line of the message is shown"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A download that ends in the middle: whatever has arrived, nothing half is done.
#[test]
fn a_script_that_arrived_in_part_does_nothing() {
    let mut wrong = Vec::new();
    for shell in shells() {
        for end in ["\ntar -xzf \"$BIN_PATH\"", "\nPREFIX_DIR=$(dirname \"$INSTALL_DIR\")\n"] {
            let m = Machine::new(shell);
            let r = m.run_edited(Served::of(&[file("written"), file(".profile")]), &[], |script| {
                let at = script.find(end).expect("the line is in the script") + end.len();
                script[..at].to_string()
            });
            if !m.untouched() || m.root.join(".profile").exists() {
                wrong.push(format!("{shell:?}, cut after {:?}: files were written", end.trim()));
            }
            if r.ok {
                wrong.push(format!("{shell:?}, cut after {:?}: ended as a success", end.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Programs, like libraries, replace a link and are not written through it.
#[test]
fn installer_does_not_write_a_program_through_a_link() {
    for shell in shells() {
        let m = Machine::new(shell);
        std::fs::create_dir_all(m.root.join("home/.local/bin")).unwrap();
        std::os::unix::fs::symlink(m.root.join("outside/canary"), m.root.join("home/.local/bin/prog")).unwrap();
        let r = m.run(Served::of(&good()), &[(REPLACE, "prog")]);
        assert!(r.ok, "{shell:?}: {}", r.out);
        assert_eq!(std::fs::read_to_string(m.root.join("outside/canary")).unwrap(), "canary", "{shell:?}");
    }
}

/// What the archive holds is not run while it is being installed.
#[test]
fn installer_runs_no_program_of_the_archive() {
    let mut ran = Vec::new();
    for shell in shells() {
        let m = Machine::new(shell);
        let mark = m.root.join("outside/ran");
        let body = format!("#!{}\necho \"$0\" >> '{}'\n", program("sh").unwrap().display(), mark.display());
        let mut entries = vec![file("a-program")];
        entries.extend(["dirname", "find", "head", "sed", "tail"].map(|n| entry(n, b'0', "", 0o755, body.as_bytes())));
        entries.extend([dir("lib/"), entry("lib/libfoo.a", b'0', "", 0o644, b"x")]);
        let path = format!("{}:{}", m.root.join("home/.local/bin").display(), m.root.join("bin").display());
        m.run(Served::of(&entries), &[("PATH", &path)]);
        if let Ok(names) = std::fs::read_to_string(&mark) {
            ran.push(format!("{shell:?}: {:?}", names.lines().map(|l| l.rsplit('/').next().unwrap()).collect::<Vec<_>>()));
        }
    }
    assert!(ran.is_empty(), "{}", ran.join("\n"));
}

/// Is there a process of this group that has not ended?
fn running(group: u32) -> bool {
    let of_the_group = |stat: String| {
        // after the name in brackets: state, parent, group
        let mut rest = stat.rsplit(')').next().unwrap_or("").split_whitespace();
        let state = rest.next().unwrap_or("Z").to_string();
        !matches!(state.as_str(), "Z" | "X") && rest.nth(1) == Some(group.to_string().as_str())
    };
    std::fs::read_dir("/proc").unwrap().flatten().any(|p| std::fs::read_to_string(p.path().join("stat")).is_ok_and(of_the_group))
}

/// An installation that waits for its build, to be stopped by signals as a terminal sends them.
struct Waiting {
    m: Machine,
    shell: Shell,
    child: Child,
    seen: Arc<Mutex<Vec<String>>>,
    what: String,
}

impl Waiting {
    fn start(shell: Shell, client: &str, env: &[(&str, &str)], probe: Option<String>, edit: impl Fn(String) -> String) -> Self {
        let m = machine_with(shell, client);
        let mut served = Served::of(&good());
        served.status = Some("{\"status\":\"building\"}".into());
        served.probe = probe;
        let (url, seen) = serve(served);
        let script = render_install_script(include_str!("../assets/install.sh"), &url, "https://example.com/p", "main", ProbeChoice::default()).unwrap();
        std::fs::write(m.root.join("install.sh"), edit(script)).unwrap();
        let child = alone(shell, &[program("env").unwrap().to_str().unwrap(), "--default-signal=HUP,INT,TERM"])
            .stdin(std::fs::File::open(m.root.join("install.sh")).unwrap())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_clear()
            .current_dir(m.root.join("outside"))
            .env("PATH", m.root.join("bin"))
            .env("HOME", m.root.join("home"))
            .env("TMPDIR", m.root.join("tmp"))
            .env("KOVAL_TOKEN", "bearer-of-the-test")
            .envs(env.iter().copied())
            .spawn()
            .unwrap();
        Waiting { m, shell, child, seen, what: format!("{shell:?} {client}") }
    }

    fn until(&mut self, what: &str, come: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !come(self) {
            if start.elapsed() > Duration::from_secs(60) {
                end_group(&mut self.child);
                panic!("{}: {what} did not come in 60 s", self.what);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn asked_for_the_status(&self, times: usize) -> bool {
        self.seen.lock().unwrap().iter().filter(|p| p.ends_with("/status")).count() >= times
    }

    /// To the whole foreground group, as a terminal does it.
    fn signal(&self, signal: &str) {
        Command::new("sh").args(["-c", &format!("kill -s {signal} -- -{}", self.child.id())]).status().unwrap();
    }

    /// One signal, and what is wrong with the end that follows: `number` is the signal it has to end with.
    fn stop(self, signal: &str, number: i32) -> Vec<String> {
        self.signal(signal);
        let what = format!("{} {signal}", self.what);
        let group = self.child.id();
        let status = finish(self.child, Duration::from_secs(30), &what).status;
        let mut left = Vec::new();
        // By the signal, or with the status a shell gives for it: whoever started it from a shell sees the same.
        let by = std::os::unix::process::ExitStatusExt::signal(&status);
        // bash rarely (about 2 of 1000) stumbles over the action of a trap while it reads a "$(...)", and ends with 2. When
        // it never comes back from a Ctrl+C, the installer's second process kills it.
        let rare = self.shell == Shell::Bash && (status.code() == Some(2) || (number == 2 && by == Some(9)));
        if by != Some(number) && status.code() != Some(128 + number) && !rare {
            left.push(format!("{what}: ended with {status:?}"));
        }
        // What it had started may need a moment more.
        let tmp = self.m.root.join("tmp");
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) && (running(group) || std::fs::read_dir(&tmp).unwrap().count() > 0) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if running(group) {
            left.push(format!("{what}: a process of it still runs"));
            Command::new("sh").args(["-c", &format!("kill -s KILL -- -{group}")]).status().ok();
        }
        let found = Command::new("grep").args(["-rl", "bearer-of-the-test"]).arg(&tmp).output().unwrap().stdout;
        if !self.m.untouched() {
            left.push(format!("{what}: something was written into the directory it was started in"));
        }
        let folders = std::fs::read_dir(tmp).unwrap().count();
        if folders > 0 {
            left.push(format!("{what}: {folders} folder, the bearer in {:?}", String::from_utf8_lossy(&found).lines().map(|l| l.rsplit('/').next().unwrap()).collect::<Vec<_>>()));
        }
        left
    }
}

/// Ctrl+C, a closed terminal or a stop leave neither the folder nor the bearer behind, and are seen as what they are.
#[test]
fn installer_leaves_nothing_behind_when_it_is_stopped() {
    let mut left = Vec::new();
    let bash = program("bash").map(|_| (Shell::Bash, "curl"));
    for (shell, client) in clients().into_iter().chain(bash) {
        for (signal, number) in [("HUP", 1), ("INT", 2), ("TERM", 15)] {
            let mut w = Waiting::start(shell, client, &[], None, |s| s);
            w.until("the second request for the status", |w| w.asked_for_the_status(2));
            left.extend(w.stop(signal, number));
        }
    }
    assert!(left.is_empty(), "{}", left.join("\n"));
}

/// Puts `line` into the loop that waits for the build, after a mark that says when it is reached.
fn in_the_loop(script: String, line: &str) -> String {
    let at = "        JOB_STATUS=$(field status";
    assert_eq!(script.matches(at).count(), 1);
    script.replace(at, &format!("        : > \"$HOME/now\"\n        {line}\n{at}"))
}

/// bash forgets a Ctrl+C that arrives while a command substitution that has closed its output ends as usual.
fn forgetful() -> String {
    format!("LOST=$(exec >&-; trap : INT; '{}' 1; :)", program("sleep").unwrap().display())
}

fn reached(w: &mut Waiting, mark: &str) {
    w.until(mark, |w| w.m.root.join("home").join(mark).exists());
    std::thread::sleep(Duration::from_millis(300));
}

/// One Ctrl+C is enough at the worst moment too.
#[test]
fn installer_is_stopped_by_one_signal_that_the_shell_forgets() {
    let mut left = Vec::new();
    for shell in shells_and_bash() {
        let client = if matches!(shell, Shell::Dash | Shell::Bash) { "curl" } else { "busybox wget" };
        let mut w = Waiting::start(shell, client, &[], None, |s| in_the_loop(s, &forgetful()));
        reached(&mut w, "now");
        left.extend(w.stop("INT", 2));
    }
    assert!(left.is_empty(), "{}", left.join("\n"));
}

/// bash can also begin to send the signal to itself for ever. A loop that hears nothing stands for that.
#[test]
fn installer_ends_a_shell_that_no_longer_listens() {
    if program("bash").is_none() {
        eprintln!("SKIPPED: no bash on this machine");
        return;
    }
    let mut w = Waiting::start(Shell::Bash, "curl", &[], None, |s| in_the_loop(s, "trap '' INT; trap : USR1; while :; do :; done"));
    reached(&mut w, "now");
    let left = w.stop("INT", 9);
    assert!(left.is_empty(), "{}", left.join("\n"));
}

/// During a longer measurement Ctrl+C ends only that; the next one ends the installer.
#[test]
fn installer_goes_on_after_a_measurement_that_was_cut_short() {
    let mut left = Vec::new();
    for shell in shells_and_bash() {
        let client = if matches!(shell, Shell::Dash | Shell::Bash) { "curl" } else { "busybox wget" };
        // Like the real one, it goes on with the quick measurements for a moment.
        let sleep = program("sleep").unwrap().display().to_string();
        let probe = format!("#!/bin/sh\ntrap \"'{sleep}' 1; echo '{{}}'; exit 0\" INT\n: > \"$HOME/measuring\"\n'{sleep}' 20\nexit 1\n");
        let mut w = Waiting::start(shell, client, &[("KOVAL_PROBE_LEVEL", "standard")], Some(probe), |s| in_the_loop(s, &forgetful()));
        reached(&mut w, "measuring");
        w.signal("INT");
        reached(&mut w, "now");
        left.extend(w.stop("INT", 2));
    }
    assert!(left.is_empty(), "{}", left.join("\n"));
}

/// The first request with a one-time code carries the code: it does not follow a redirect either. BusyBox wget always
/// follows one, so its first request is one that holds no secret, and the only one.
#[test]
fn installer_sends_a_code_to_the_server_address_only() {
    let mut wrong = Vec::new();
    for (shell, client) in clients() {
        for status in [301, 302, 303, 307, 308] {
            let (other, arrived, sent) = serve_and_keep(Served::of(&good()));
            let m = machine_with(shell, client);
            let mut served = Served::of(&good());
            served.redirect = Some(("/", status, other));
            let r = m.run(served, &[("KOVAL_TOKEN", ""), ("KOVAL_INSTALL_CODE", "ABCDEFGH")]);
            let mut arrived = arrived.lock().unwrap().clone();
            if client == "busybox wget" {
                assert!(r.requests.len() == 1 && r.requests[0].starts_with("/probe/static/"), "{client} {status}: {:?} {}", r.requests, r.out);
                arrived.retain(|p| !p.starts_with("/probe/static/"));
            } else {
                assert_eq!(r.requests, ["/install-pass"], "{client} {status}: {}", r.out);
            }
            let sent = String::from_utf8_lossy(&sent.lock().unwrap()).to_uppercase();
            assert!(!sent.contains("ABCDEFGH") && !sent.contains("AUTHORIZATION"), "{client} {status}: {sent}");
            assert!(r.out.contains("answered with a redirect"), "{client} {status}: {}", r.out);
            if r.ok || !m.untouched() || !arrived.is_empty() {
                wrong.push(format!("{client} {status}: arrived elsewhere: {arrived:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The bearer goes to the server of the script, whatever address an answer names.
#[test]
fn installer_downloads_from_its_own_server_only() {
    for shell in shells() {
        let (other, arrived) = serve(Served::of(&good()));
        let m = Machine::new(shell);
        let mut served = Served::of(&good());
        served.build = Some(format!("{{\"status\":\"cached\",\"download_url\":\"{other}/x\",\"sha256\":{}}}", served.sha));
        let r = m.run(served, &[]);
        assert!(!r.ok && arrived.lock().unwrap().is_empty(), "{shell:?}: {:?}", arrived.lock().unwrap());
    }
}

/// A wget that shows no headers is not quiet instead, and a second address in its words is a redirect.
#[test]
fn installer_notices_a_redirect_without_headers() {
    let Some(busybox) = program("busybox") else {
        eprintln!("SKIPPED: no BusyBox on this machine");
        return;
    };
    let (other, arrived) = serve(Served::of(&good()));
    let m = Machine::new(Shell::DashBusyboxTools);
    m.script("wget", &format!("case \"$*\" in *--help*) echo '\t-q\t\tQuiet' >&2; exit 0 ;; esac\nexec '{}' wget \"$@\"", busybox.display()));
    let mut served = Served::of(&good());
    served.redirect = Some(("/", 302, other));
    let r = m.run(served, &[]);
    assert!(!r.ok && r.out.contains("answered with a redirect (to 127.0.0.1"), "{}", r.out);
    assert!(arrived.lock().unwrap().iter().all(|p| p.starts_with("/probe/static/")));
    m.assert_untouched("redirect");
}

/// The settings of the user's curl do not turn redirects on.
#[test]
fn installer_does_not_read_the_settings_of_curl() {
    if program("dash").is_none() {
        eprintln!("not run without dash");
        return;
    }
    for path in ["/install-pass", "/forge/install", "/build/job-1/binary"] {
        let (other, arrived) = serve(Served::of(&good()));
        let m = Machine::new(Shell::Dash);
        std::fs::write(m.root.join("home/.curlrc"), "location\n").unwrap();
        let mut served = Served::of(&good());
        served.redirect = Some((path, 307, other));
        let env: &[(&str, &str)] = if path == "/install-pass" { &[("KOVAL_TOKEN", ""), ("KOVAL_INSTALL_CODE", "ABCDEFGH")] } else { &[] };
        let r = m.run(served, env);
        assert!(!r.ok && arrived.lock().unwrap().is_empty(), "{path}: {:?}\n{}", arrived.lock().unwrap(), r.out);
        m.assert_untouched(path);
    }
}

/// The installer says what it sends before it does; with KOVAL_PROBE_SHOW=1 the file is seen first, and only a yes
/// sends it.
#[test]
fn installer_says_what_it_sends_and_can_be_told_to_ask_first() {
    let asked = |r: &Run| r.requests.iter().any(|p| p.starts_with("/forge/install"));
    let show = |s: String| s.replacen("# >>> what is sent\n", "# >>> what is sent\nKOVAL_PROBE_SHOW=1\n", 1);
    for shell in shells_and_bash() {
        let r = Machine::new(shell).run(Served::of(&good()), &[]);
        let (said, sent) = (r.out.find("--> Sending to "), r.out.find("--> Requesting optimal build"));
        assert!(r.ok && asked(&r) && said.is_some() && said < sent && r.out.contains("no serial numbers"), "{shell:?}: {}", r.out);

        for (typed, goes) in [("n\n", false), ("\n", false), ("y\nn\n", true)] { // the second no: not for all users
            let m = Machine::new(shell);
            let r = m.run_in_a_terminal(Served::of(&good()), typed, show);
            assert!(r.out.contains("Send this to "), "{shell:?} {typed:?}: {}", r.out);
            assert_eq!((asked(&r), r.ok), (goes, goes), "{shell:?} {typed:?}: {}", r.out);
            if !goes {
                assert!(r.out.contains("Nothing was sent and nothing was installed."), "{shell:?}: {}", r.out);
                m.assert_untouched("a no");
            }
        }

        // Nobody can be asked: nothing goes.
        let m = Machine::new(shell);
        let r = m.run_edited(Served::of(&good()), &[], |s| show(s).replace("/dev/tty", "/nonexistent/tty"));
        assert!(!r.ok && !asked(&r) && r.out.contains("needs a terminal"), "{shell:?}: {}", r.out);
        m.assert_untouched("no terminal");
    }
}

/// Only the fields of the answer itself count, not those of the objects inside it.
#[test]
fn installer_reads_the_status_of_the_job_and_not_of_its_parts() {
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let mut served = Served::of(&good());
        let metadata = r#"{"isa_scan":{"status":"not_run"},"list":[{"status":"failed","artifact_sha256":"0"}],"text":"a \"status\":\"failed\" \\"}"#;
        served.status = Some(format!("{{\"build_metadata\":{metadata},\n \"note\":null, \"status\" : \"done\",\"artifact_sha256\":{}}}", served.sha));
        let r = m.run(served, &[]);
        assert!(r.ok && m.installed("bin/prog"), "{shell:?}: {}", r.out);
    }
}

#[test]
fn installer_takes_no_job_number_that_is_an_address() {
    for shell in shells() {
        for job in ["../tokens", "a b", "", "1;id", "x\\u001b[2J"] {
            let m = Machine::new(shell);
            let mut served = Served::of(&good());
            served.build = Some(format!("{{\"status\":\"building\",\"job_id\":\"{job}\"}}\u{1b}]0;x\u{7}\u{9b}2J"));
            let r = m.run(served, &[]);
            assert!(!r.ok && r.out.contains("Unexpected response"), "{shell:?} {job}: {}", r.out);
            assert!(!r.out.chars().any(|c| c.is_control() && c != '\n'), "{shell:?} {job}: {:?}", r.out);
            assert_eq!(r.requests.len(), 2, "{shell:?} {job}: {:?}", r.requests);
        }
    }
}

/// Wherever a download ends: no request, no word, no success.
#[test]
fn no_part_of_the_script_does_anything() {
    let whole = render_install_script(include_str!("../assets/install.sh"), "http://127.0.0.1:9", "https://example.com/p", "main", ProbeChoice::default()).unwrap();
    let ends: Vec<usize> = whole.match_indices('\n').map(|(at, _)| at + 1).filter(|at| *at < whole.len()).collect();
    // The last lines one by one, the rest in steps.
    let last = ends.len() - 12;
    let begin = whole.find("\n{\n").unwrap() + 3;
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        for (n, end) in ends.iter().enumerate().filter(|(n, end)| **end >= begin && (n % 9 == 0 || *n > last)) {
            std::fs::write(m.root.join("install.sh"), &whole[..*end]).unwrap();
            let child = alone(shell, &["-w"])
                .stdin(std::fs::File::open(m.root.join("install.sh")).unwrap())
                .env_clear()
                .env("PATH", m.root.join("bin"))
                .env("HOME", m.root.join("home"))
                .env("TMPDIR", m.root.join("tmp"))
                .current_dir(&m.root)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let out = finish(child, LIMIT, &format!("{shell:?}, cut after line {}", n + 1));
            assert!(!out.status.success() && out.stdout.is_empty(), "{shell:?}, cut after line {}: {}", n + 1, String::from_utf8_lossy(&out.stdout));
        }
        m.assert_untouched("a part of the script");
    }
}

// --- names that are already used ---

const REPLACE: &str = "KOVAL_INSTALL_REPLACE";

#[test]
fn installer_asks_before_it_takes_the_name_of_a_command() {
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        m.script("other", "exit 0");
        let files = [file("prog"), file("sort"), file("other")];
        let r = m.run(Served::of(&files), &[]);
        assert!(!r.ok && r.out.contains(&format!("sort  ({})", m.root.join("bin/sort").display())), "{shell:?}: {}", r.out);
        assert!(r.out.contains("curl ... | KOVAL_INSTALL_REPLACE='other sort' sh"), "{shell:?}: {}", r.out);
        m.assert_untouched("no terminal");
        let r = m.run(Served::of(&files), &[(REPLACE, "sort")]);
        assert!(!r.ok && r.out.contains("KOVAL_INSTALL_REPLACE='other sort' sh") && !r.out.contains("sort  ("), "{shell:?}: {}", r.out);
        m.assert_untouched("one of two names");
        let r = m.run(Served::of(&files), &[(REPLACE, "sort other")]);
        assert!(r.ok && m.installed("bin/sort") && m.installed("bin/other") && m.installed("bin/prog"), "{shell:?}: {}", r.out);
    }
}

/// The words after `KOVAL_INSTALL_REPLACE=` in the line that was offered.
fn offered(r: &Run) -> String {
    let line = r.out.lines().find(|l| l.contains("curl ... | KOVAL_INSTALL_REPLACE='")).unwrap_or_else(|| panic!("no line to copy: {}", r.out));
    line.split('\'').nth(1).unwrap().to_string()
}

/// A name is a text of the project: it does not become a part of the line to copy.
#[test]
fn installer_offers_no_line_with_an_odd_name() {
    for shell in shells() {
        let m = Machine::new(shell);
        let odd = "x'; id; '";
        m.script(odd, "exit 0");
        let r = m.run(Served::of(&[file(odd)]), &[(REPLACE, odd)]);
        assert!(!r.ok && offered(&r).starts_with("files:") && !offered(&r).contains("id"), "{shell:?}: {}", r.out);
        m.assert_untouched("odd name");
    }
}

#[test]
fn installer_does_not_put_a_program_into_a_directory_of_its_name() {
    for shell in shells() {
        let m = Machine::new(shell);
        std::fs::create_dir_all(m.root.join("home/.local/bin/prog")).unwrap();
        let r = m.run(Served::of(&good()), &[(REPLACE, "prog")]);
        assert!(!r.ok && r.out.contains("is a directory"), "{shell:?}: {}", r.out);
        assert!(!m.installed("bin/prog/prog") && !m.installed("lib"), "{shell:?}");
        // The same for the other files, and a file where a directory is needed.
        for (in_the_way, is_dir) in [("include/foo.h", true), ("lib/pkgconfig", false)] {
            let m = Machine::new(shell);
            let there = m.root.join("home/.local").join(in_the_way);
            std::fs::create_dir_all(there.parent().unwrap()).unwrap();
            if is_dir {
                std::fs::create_dir(&there).unwrap();
            } else {
                std::fs::write(&there, "mine").unwrap();
            }
            let r = m.run(Served::of(&good()), &[]);
            assert!(!r.ok && r.out.contains(in_the_way) && r.out.contains("Nothing was installed"), "{shell:?} {in_the_way}: {}", r.out);
            assert!(!m.installed("bin"), "{shell:?} {in_the_way}");
        }
    }
}

/// What it installed itself, for the same project and from the same server, it replaces without a question.
#[test]
fn installer_updates_its_own_program_without_a_question() {
    let version = |n: &str| Served::of(&[entry("prog", b'0', "", 0o755, format!("#!/bin/sh\necho {n}\n").as_bytes())]);
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let mut served = version("one");
        served.next = Some(Box::new(version("two")));
        let (url, seen) = serve(served);
        let prog = m.root.join("home/.local/bin/prog");
        let run = |project: &str| m.run_at(&url, &seen, &[], |s| s.replace("PROJECT='https://example.com/p'", &format!("PROJECT='{project}'")));
        for n in ["one", "two"] {
            let r = run("https://example.com/p");
            assert!(r.ok && std::fs::read_to_string(&prog).unwrap().contains(n), "{shell:?} {n}: {}", r.out);
        }
        // Another project with a program of that name.
        let r = run("https://example.com/q");
        assert!(!r.ok && r.out.contains("KOVAL_INSTALL_REPLACE='prog'"), "{shell:?}: {}", r.out);
        // Another server.
        let r = m.run(version("three"), &[]);
        assert!(!r.ok && r.out.contains("KOVAL_INSTALL_REPLACE='prog'"), "{shell:?}: {}", r.out);
        // Changed since.
        std::fs::write(&prog, "my own").unwrap();
        let r = run("https://example.com/p");
        assert!(!r.ok && r.out.contains("KOVAL_INSTALL_REPLACE='prog'"), "{shell:?}: {}", r.out);
        assert_eq!(std::fs::read_to_string(&prog).unwrap(), "my own", "{shell:?}");
    }
}

/// Programs with the names of the tools the script uses, and a mark that says which of them ran.
fn tools_of_the_project(m: &Machine) -> (Vec<Entry>, String, PathBuf) {
    let names = ["awk", "cat", "chmod", "cp", "dirname", "env", "find", "head", "mkdir", "mv", "rm", "sed", "sh", "sha256sum", "tail"];
    let mark = m.root.join("outside/ran");
    let body = format!("#!{}\necho \"$0\" >> '{}'\n", program("sh").unwrap().display(), mark.display());
    let mut entries: Vec<Entry> = names.iter().map(|n| entry(n, b'0', "", 0o755, body.as_bytes())).collect();
    entries.extend([dir("lib/"), dir("lib/pkgconfig/"), entry("lib/pkgconfig/foo.pc", b'0', "", 0o644, b"prefix=/usr\n")]);
    (entries, names.join(" "), mark)
}

/// Also when every name was accepted: they are installed, and not run meanwhile.
#[test]
fn installer_runs_no_accepted_program_while_it_installs() {
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let (entries, names, mark) = tools_of_the_project(&m);
        // The directory under another name, before the others.
        std::fs::create_dir_all(m.root.join("home/.local/bin")).unwrap();
        std::os::unix::fs::symlink(m.root.join("home/.local/bin"), m.root.join("home/bin")).unwrap();
        let path = format!("{0}/bin:{0}/.local/bin/:{1}/bin", m.root.join("home").display(), m.root.display());
        let r = m.run(Served::of(&entries), &[("PATH", &path), (REPLACE, &names)]);
        assert!(r.ok && m.installed("bin/cp") && m.installed("bin/tail") && m.installed("lib/pkgconfig/foo.pc"), "{shell:?}: {}", r.out);
        assert!(!mark.exists(), "{shell:?}: {}", std::fs::read_to_string(&mark).unwrap());
        assert_eq!(std::fs::read_dir(m.root.join("tmp")).unwrap().count(), 0, "{shell:?}");
    }
}

/// The way for all users, with a stand-in `sudo` that looks into the new directory first, as the real one does, and
/// with directories of the test in place of the system's.
#[test]
fn installer_for_all_users_asks_and_runs_nothing_of_the_archive() {
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let (entries, _, mark) = tools_of_the_project(&m);
        let root = m.root.display().to_string();
        std::fs::create_dir_all(m.root.join("local/bin")).unwrap();
        m.script("sudo", &format!("echo \"$@\" >> '{root}/sudo-called'\ncase \"$*\" in *ldconfig*) exit 0 ;; esac\nPATH='{root}/local/bin:/usr/bin:/bin'\nexport PATH\nexec \"$@\""));
        let here = |s: String| s.replace("\"/usr/local/bin\"", &format!("\"{root}/local/bin\"")).replace("\"/var/lib/", &format!("\"{root}/var/"));
        let r = m.run_in_a_terminal(Served::of(&entries), "y\nn\n", here);
        assert!(!r.ok && r.out.contains("Install all the same?") && r.out.contains("Nothing was installed"), "{shell:?}: {}", r.out);
        assert!(!m.root.join("sudo-called").exists(), "{shell:?}");
        let r = m.run_in_a_terminal(Served::of(&entries), "y\ny\n", here);
        assert!(r.ok, "{shell:?}: {}", r.out);
        for made in ["local/bin/cp", "local/bin/tail", "local/lib/pkgconfig/foo.pc", "var/koval-installer/files"] {
            assert!(m.root.join(made).is_file(), "{shell:?}: {made}: {}", r.out);
        }
        assert!(!mark.exists(), "{shell:?}: {}", std::fs::read_to_string(&mark).unwrap());
        // The home directory stays as it was.
        assert!(!m.installed("bin") && !m.installed("state"), "{shell:?}");
    }
}

/// Nobody who gave no password is asked for it again, and the folder does not wait for an answer.
#[test]
fn installer_asks_for_the_password_once_when_it_is_refused() {
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let root = m.root.display().to_string();
        // Not with `echo`, which would take "-n" for its own.
        m.script("sudo", &format!("printf '%s\\n' \"$*\" >> '{root}/sudo-called'; exit 1"));
        let here = |s: String| s.replace("\"/usr/local/bin\"", &format!("\"{root}/local/bin\"")).replace("\"/var/lib/", &format!("\"{root}/var/"));
        let r = m.run_in_a_terminal(Served::of(&[file("prog")]), "y\n", here);
        assert!(!r.ok, "{shell:?}: {}", r.out);
        let calls = std::fs::read_to_string(m.root.join("sudo-called")).unwrap();
        let calls: Vec<&str> = calls.lines().collect();
        assert!(!calls[0].starts_with("-n") && calls[1..].iter().all(|c| c.starts_with("-n ")), "{shell:?}: {calls:?}");
        assert_eq!(std::fs::read_dir(m.root.join("tmp")).unwrap().count(), 0, "{shell:?}");
    }
}

/// A small BusyBox has an `od` without the options that are needed; the words of the server are shown all the same.
#[test]
fn installer_shows_messages_without_a_full_od() {
    if program("dash").is_none() {
        eprintln!("not run without dash");
        return;
    }
    let m = Machine::new(Shell::Dash);
    m.script("od", "echo 'od: invalid option' >&2; exit 1");
    let mut served = Served::of(&good());
    served.status = Some(serde_json::json!({"status": "failed", "error_msg": "error: x\r\u{1b}[2J\u{9b}2J\nsecond line"}).to_string());
    let r = m.run(served, &[]);
    assert!(!r.ok && r.out.contains("error: x") && r.out.contains("second line"), "{}", r.out);
    assert!(!r.out.chars().any(|c| c.is_control() && c != '\n'), "{:?}", r.out);
}

/// The reason in the language of the system, and the English when the server has no other.
#[test]
fn installer_says_why_a_build_failed_in_polish() {
    for shell in shells() {
        for (both, lang, want) in [(true, "pl_PL.UTF-8", "odrzucono 'x': za duży"), (true, "en", "refused: too large"), (false, "pl", "refused: too large")] {
            let m = Machine::new(shell);
            let mut served = Served::of(&good());
            let mut status = serde_json::json!({"status": "failed", "error_msg": "refused: too large"});
            if both {
                status["error_msg_pl"] = "odrzucono 'x': za duży".into();
            }
            served.status = Some(status.to_string());
            let r = m.run(served, &[("KOVAL_LANG", lang)]);
            assert!(!r.ok && r.out.contains(want), "{shell:?} {lang}: {}", r.out);
            assert_eq!(r.out.contains("refused"), want.contains("refused"), "{shell:?} {lang}: {}", r.out);
        }
    }
}

// --- libraries, headers and other files that are already there ---

impl Machine {
    fn have(&self, path: &str, text: &str) {
        let there = self.root.join("home/.local").join(path);
        std::fs::create_dir_all(there.parent().unwrap()).unwrap();
        std::fs::write(there, text).unwrap();
    }

    fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join("home/.local").join(path)).unwrap()
    }

    /// The way for all users with directories of the test, and a `sudo` that only starts what it is given; `ldconfig`
    /// does its work in the test's directory of libraries, without the list of the system.
    fn for_all_users(&self, entries: &[Entry], typed: &str) -> Run {
        let (url, seen) = serve(Served::of(entries));
        self.for_all_users_at(&url, &seen, typed)
    }

    fn for_all_users_at(&self, url: &str, seen: &Mutex<Vec<String>>, typed: &str) -> Run {
        let root = self.root.display().to_string();
        self.script("sudo", &format!("printf '%s\\n' \"$*\" >> '{root}/sudo-called'\ncase \"$*\" in *ldconfig*) exec /sbin/ldconfig -nN '{root}/local/lib' ;; esac\nexec \"$@\""));
        let here = |s: String| s.replace("\"/usr/local/bin\"", &format!("\"{root}/local/bin\"")).replace("\"/var/lib/", &format!("\"{root}/var/"));
        self.run_in_a_terminal_at(url, seen, typed, here)
    }
}

#[test]
fn installer_asks_before_it_replaces_a_file_it_did_not_put_there() {
    for shell in shells_and_bash() {
        for (path, link) in [("include/foo.h", false), ("lib/libfoo.so.1.2", false), ("lib/libfoo.so", true)] {
            let m = Machine::new(shell);
            m.have(path, "mine");
            if link {
                std::fs::remove_file(m.root.join("home/.local").join(path)).unwrap();
                std::os::unix::fs::symlink("nowhere", m.root.join("home/.local").join(path)).unwrap();
            }
            let mine = |m: &Machine| if link { m.root.join("home/.local").join(path).read_link().unwrap() == Path::new("nowhere") } else { m.text(path) == "mine" };
            let r = m.run(Served::of(&good()), &[]);
            assert!(!r.ok && r.out.contains(&format!("  {path}\n")) && mine(&m) && !m.installed("bin"), "{shell:?} {path}: {}", r.out);
            let line = offered(&r);
            assert!(line.starts_with("files:") && line.len() == 38, "{line}");
            // From one server: the same list, a longer one, and the first again.
            m.have("include/other.h", "mine");
            let mut more = good();
            more.push(entry("include/other.h", b'0', "", 0o644, b"theirs"));
            let mut longer = Served::of(&more);
            longer.next = Some(Box::new(Served::of(&good())));
            let mut served = Served::of(&good());
            served.next = Some(Box::new(longer));
            let (url, seen) = serve(served);
            let yes = offered(&m.run_at(&url, &seen, &[], |s| s));
            assert_ne!(yes, line, "a yes for another server");
            let r = m.run_at(&url, &seen, &[(REPLACE, &yes)], |s| s);
            assert!(!r.ok && r.out.contains("  include/other.h\n") && mine(&m), "{shell:?} {path}: {}", r.out);
            let r = m.run_at(&url, &seen, &[(REPLACE, &yes)], |s| s);
            assert_eq!(m.text("include/other.h"), "mine");
            assert!(r.ok && !mine(&m) && m.installed("bin/prog"), "{shell:?} {path}: {}", r.out);
        }
    }
}

/// Dangerous names are not lost among many harmless ones, and the line stays short.
#[test]
fn installer_shows_a_few_names_of_each_kind_and_a_number() {
    for shell in shells() {
        let m = Machine::new(shell);
        let mut entries = vec![file("sort"), dir("include/")];
        for n in 100..140 {
            let name = format!("include/a{n}.h");
            m.have(&name, "mine");
            entries.push(entry(&name, b'0', "", 0o644, b"theirs"));
        }
        let (url, seen) = serve(Served::of(&entries));
        let r = m.run_at(&url, &seen, &[], |s| s);
        assert!(!r.ok && r.out.contains("sort  (") && r.out.contains("... and 30 more"), "{shell:?}: {}", r.out);
        assert_eq!(r.out.matches("  include/a").count(), 10, "{shell:?}: {}", r.out);
        let line = offered(&r);
        assert!(line.starts_with("sort files:") && line.len() < 60, "{line}");
        // The name alone, the files alone.
        for part in line.split(' ') {
            assert!(!m.run_at(&url, &seen, &[(REPLACE, part)], |s| s).ok, "{shell:?}: {part}");
        }
        let r = m.run_at(&url, &seen, &[(REPLACE, &line)], |s| s);
        assert!(r.ok && m.text("include/a139.h") == "theirs", "{shell:?}: {}", r.out);
    }
    // In a terminal the whole list can be seen.
    let m = Machine::new(shells()[0]);
    let mut entries = vec![dir("include/")];
    for n in 100..140 {
        m.have(&format!("include/a{n}.h"), "mine");
        entries.push(entry(&format!("include/a{n}.h"), b'0', "", 0o644, b"theirs"));
    }
    let r = m.run_in_a_terminal(Served::of(&entries), "\nl\n\n", |s| s);
    assert!(!r.ok && r.out.contains("include/a139.h") && r.out.contains("Nothing was installed") && m.text("include/a139.h") == "mine", "{}", r.out);
}

/// Links, headers and the adapted pkg-config file too; also after an installation that stopped in the middle.
#[test]
fn installer_updates_all_its_own_files_without_a_question() {
    let version = |n: &str| {
        let mut all = good();
        for e in &mut all {
            if e.kind == b'0' {
                e.data.extend_from_slice(format!("# {n}\n").as_bytes());
            }
        }
        all.push(symlink("lib/libbar.so", if n == "one" { "libfoo.so" } else { "libfoo.so.1" }));
        all
    };
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let mut two = Served::of(&version("two"));
        two.next = Some(Box::new(two.clone()));
        let mut served = Served::of(&version("one"));
        served.next = Some(Box::new(two));
        let (url, seen) = serve(served);
        let r = m.run_at(&url, &seen, &[], |s| s);
        assert!(r.ok, "{shell:?}: {}", r.out);
        // The second one stops after a few files.
        let real = m.root.join("bin/mv").read_link().unwrap();
        let mv = if real.ends_with("busybox") { format!("'{}' mv", real.display()) } else { format!("'{}'", real.display()) };
        m.script("mv", &format!("case \"$*\" in *libfoo.so.1*) exit 1 ;; esac\nexec {mv} \"$@\""));
        let stopped = m.run_at(&url, &seen, &[], |s| s);
        if shell != Shell::Busybox {
            assert!(!stopped.ok && m.text("include/foo.h").contains("two") && !m.text("lib/libfoo.so.1.2").contains("two"), "{shell:?}: {}", stopped.out);
        }
        m.tool("mv");
        let r = m.run_at(&url, &seen, &[], |s| s);
        assert!(r.ok && m.text("lib/libfoo.so.1.2").contains("two") && m.text("lib/pkgconfig/foo.pc").contains("two"), "{shell:?}: {}", r.out);
        assert_eq!(m.root.join("home/.local/lib/libbar.so").read_link().unwrap(), Path::new("libfoo.so.1"), "{shell:?}");
        // One file of them changed since.
        m.have("include/foo.h", "mine");
        let r = m.run_at(&url, &seen, &[], |s| s);
        assert!(!r.ok && r.out.contains("  include/foo.h\n") && !r.out.contains("libfoo"), "{shell:?}: {}", r.out);
    }
}

/// A shared library with this name written in it, or nothing where `ldconfig` is not the one of glibc.
fn library(soname: &str) -> Option<Vec<u8>> {
    let glibc = Command::new("/sbin/ldconfig").arg("-p").output().map(|o| String::from_utf8_lossy(&o.stdout).contains("libc.so.6 ")).unwrap_or(false);
    if !glibc {
        eprintln!("SKIPPED: no ldconfig of glibc on this machine");
        return None;
    }
    let build = Machine::new(shells()[0]);
    std::fs::write(build.root.join("a.c"), "int f(void) { return 1; }\n").unwrap();
    let cc = Command::new("cc").args(["-shared", "-fPIC", "-nostdlib", &format!("-Wl,-soname,{soname}"), "-o"]).arg(build.root.join("a.so")).arg(build.root.join("a.c")).status().unwrap();
    assert!(cc.success());
    Some(std::fs::read(build.root.join("a.so")).unwrap())
}

/// For all users: a library that every program would load instead of the system's, whatever its file is called.
#[test]
fn installer_for_all_users_asks_about_libraries_of_the_system() {
    let Some(hidden) = library("libc.so.6") else { return };
    for shell in shells_and_bash() {
        for (path, data) in [("lib/libc.so.6", &b"x"[..]), ("lib/libinnocent.so", &hidden[..])] {
            let m = Machine::new(shell);
            let entries = [file("prog"), dir("lib/"), entry(path, b'0', "", 0o755, data)];
            let r = m.for_all_users(&entries, "y\nn\n");
            assert!(!r.ok && r.out.contains("  libc.so.6  (") && !m.root.join("sudo-called").exists(), "{shell:?} {path}: {}", r.out);
            let r = m.for_all_users(&entries, "y\ny\n");
            assert!(r.ok && m.root.join("local").join(path).is_file(), "{shell:?} {path}: {}", r.out);
        }
        // Its own name: no question.
        let m = Machine::new(shell);
        let r = m.for_all_users(&good(), "y\n");
        assert!(r.ok && m.root.join("local/lib/libfoo.so").exists() && !r.out.contains("Install all the same?"), "{shell:?}: {}", r.out);
    }
}

#[test]
fn installer_names_files_that_start_by_themselves() {
    for shell in shells_and_bash() {
        for path in ["share/systemd/user/x.service", "share/applications/x.desktop", "share/dbus-1/services/x.service", "share/gnome/autostart/x.desktop", "lib/systemd/system/x.service", "lib/tmpfiles.d/x.conf", "lib/sysusers.d/x.conf", "lib/userdb/x.user", "lib/confexts/x/etc/x", "lib/udev/rules.d/x.rules"] {
            let m = Machine::new(shell);
            let entries = [file("prog"), entry(path, b'0', "", 0o644, b"x"), entry("share/doc/readme", b'0', "", 0o644, b"x")];
            let r = m.for_all_users(&entries, "y\n\n");
            assert!(!r.ok && r.out.contains(&format!("  {path}")) && !r.out.contains("share/doc") && !m.root.join("sudo-called").exists(), "{shell:?} {path}: {}", r.out);
        }
    }
}

/// GNU wget writes "wget-log" into the directory it stands in when its terminal is closed.
#[test]
fn installer_starts_wget_in_its_own_folder() {
    let Some(busybox) = program("busybox") else {
        eprintln!("SKIPPED: no BusyBox on this machine");
        return;
    };
    for env in [&[][..], &[("KOVAL_TOKEN", ""), ("KOVAL_INSTALL_CODE", "ABCDEFGH")][..]] {
        let m = Machine::new(Shell::DashBusyboxTools);
        m.script("wget", &format!("case \"$*\" in *--help*) ;; *) pwd >> '{}/stood-in' ;; esac\nexec '{}' wget \"$@\"", m.root.display(), busybox.display()));
        m.run(Served::of(&good()), env);
        let places = std::fs::read_to_string(m.root.join("stood-in")).unwrap();
        let own = format!("{}/koval-install-", m.root.join("tmp").display());
        assert!(places.lines().count() > 1 && places.lines().all(|p| p.starts_with(&own)), "{places}");
    }
}

/// `ldconfig` leads the link with a library's own name to the newest file: a link that is there is asked about too.
#[test]
fn installer_for_all_users_asks_before_a_link_leads_elsewhere() {
    let Some(bar) = library("libbar.so.1") else { return };
    let with = |path: &str| [file("prog"), dir("lib/"), entry(path, b'0', "", 0o755, &bar)];
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let lib = m.root.join("local/lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("libbar.so.1.2"), &bar).unwrap();
        std::os::unix::fs::symlink("libbar.so.1.2", lib.join("libbar.so.1")).unwrap();
        let leads = || lib.join("libbar.so.1").read_link().unwrap().display().to_string();
        let mut served = Served::of(&with("lib/libbar.so.1.7"));
        let mut again = served.clone();
        again.next = Some(Box::new(Served::of(&with("lib/libbar.so.1.9"))));
        served.next = Some(Box::new(again));
        let (url, seen) = serve(served);
        let r = m.for_all_users_at(&url, &seen, "y\nn\n");
        assert!(!r.ok && r.out.contains("  lib/libbar.so.1\r\n") && leads() == "libbar.so.1.2" && !lib.join("libbar.so.1.7").exists(), "{shell:?}: {}", r.out);
        let r = m.for_all_users_at(&url, &seen, "y\ny\n");
        assert!(r.ok && leads() == "libbar.so.1.7", "{shell:?}: {} {}", leads(), r.out);
        // Now it is a link to a file of this project: no question.
        let r = m.for_all_users_at(&url, &seen, "y\n");
        assert!(r.ok && !r.out.contains("Install all the same?") && leads() == "libbar.so.1.9", "{shell:?}: {} {}", leads(), r.out);
    }
}

/// Names in libraries are plain names, without a path.
#[test]
fn installer_takes_no_library_whose_name_is_a_path() {
    for soname in ["../up.so.1", "a\n../up.so.1", "a -> ../up.so.1", "sub/up.so.1"] {
        let Some(up) = library(soname) else { return };
        for shell in shells_and_bash() {
            let m = Machine::new(shell);
            std::fs::create_dir_all(m.root.join("local/lib/sub")).unwrap();
            for link in ["local/up.so.1", "local/lib/sub/up.so.1"] {
                std::os::unix::fs::symlink("elsewhere", m.root.join(link)).unwrap();
            }
            let r = m.for_all_users(&[file("prog"), dir("lib/"), entry("lib/libup.so", b'0', "", 0o755, &up)], "y\ny\n");
            assert!(!r.ok && r.out.contains("Nothing was installed") && !m.root.join("sudo-called").exists(), "{shell:?} {soname:?}: {}", r.out);
            for link in ["local/up.so.1", "local/lib/sub/up.so.1"] {
                assert_eq!(m.root.join(link).read_link().unwrap(), Path::new("elsewhere"), "{shell:?} {soname:?}");
            }
        }
    }
}

// --- the same questions in one's own home ---

/// Without a terminal: refused with a line, installed with that line, and the next version without any question.
/// `asked` stands in the list; `versions` are two versions of the archive.
fn asked_once_at_home(shell: Shell, env: &[(&str, &str)], versions: [&[Entry]; 2], asked: &str) -> Machine {
    let m = Machine::new(shell);
    let mut accepted = Served::of(versions[0]);
    accepted.next = Some(Box::new(Served::of(versions[1])));
    let mut served = Served::of(versions[0]);
    served.next = Some(Box::new(accepted));
    let (url, seen) = serve(served);
    let r = m.run_at(&url, &seen, env, |s| s);
    assert!(!r.ok && r.out.contains(asked) && !m.installed("bin"), "{shell:?} {asked}: {}", r.out);
    let line = offered(&r);
    let mut with_yes = env.to_vec();
    with_yes.push((REPLACE, &line));
    let r = m.run_at(&url, &seen, &with_yes, |s| s);
    assert!(r.ok && m.installed("bin/prog"), "{shell:?} {asked}: {}", r.out);
    let r = m.run_at(&url, &seen, env, |s| s);
    assert!(r.ok && !r.out.contains(asked), "{shell:?} {asked}, the next version: {}", r.out);
    m
}

#[test]
fn installer_asks_at_home_about_files_that_start_by_themselves() {
    for shell in shells_and_bash() {
        for path in [
            "share/systemd/user/x.service",
            "share/dbus-1/services/x.service",
            "share/gnome/autostart/x.desktop",
            "share/applications/autostart/x.desktop",
            "share/applications/mimeapps.list",
            "lib/systemd/user/x.service",
            "lib/environment.d/x.conf",
        ] {
            let version = |n: &str| [file("prog"), entry(path, b'0', "", 0o644, n.as_bytes()), entry("share/doc/readme", b'0', "", 0o644, b"x")];
            let m = asked_once_at_home(shell, &[], [&version("one"), &version("two")], &format!("  {path}\n"));
            assert_eq!(m.text(path), "two", "{shell:?}");
        }
        // In a terminal the same question.
        let m = Machine::new(shell);
        let entries = [file("prog"), entry("share/systemd/user/x.service", b'0', "", 0o644, b"x")];
        let r = m.run_in_a_terminal(Served::of(&entries), "\nn\n", |s| s);
        assert!(!r.ok && r.out.contains("Install all the same?") && !m.installed("bin"), "{shell:?}: {}", r.out);
        let r = m.run_in_a_terminal(Served::of(&entries), "\ny\n", |s| s);
        assert!(r.ok && m.installed("share/systemd/user/x.service"), "{shell:?}: {}", r.out);
    }
}

/// An entry of the menu starts nothing by itself. It is asked about when it takes the place of one the system has:
/// `kde/b.desktop` and `kde-b.desktop` are one name (desktop file ID).
#[test]
fn installer_asks_at_home_about_menu_entries_of_the_system_only() {
    for shell in shells_and_bash() {
        let system = Machine::new(shell);
        let share = system.root.join("outside");
        std::fs::create_dir_all(share.join("applications/sub")).unwrap();
        for name in ["koval-test-a.desktop", "sub/c.desktop"] {
            std::fs::write(share.join("applications").join(name), "x").unwrap();
        }
        // as flatpak has them
        std::os::unix::fs::symlink("nowhere", share.join("applications/kde-b.desktop")).unwrap();
        let share = share.display().to_string();
        let env = [("XDG_DATA_DIRS", share.as_str())];
        let with = |name: &str, text: &str| [file("prog"), entry(&format!("share/applications/{name}"), b'0', "", 0o644, text.as_bytes())];
        for (name, theirs) in [("koval-test-a.desktop", "koval-test-a.desktop"), ("kde/b.desktop", "kde-b.desktop"), ("sub-c.desktop", "sub/c.desktop")] {
            asked_once_at_home(shell, &env, [&with(name, "one"), &with(name, "two")], &format!("  share/applications/{name}  ({share}/applications/{theirs})\n"));
        }
        for name in ["koval-test-other.desktop", "koval-test/a2.desktop"] {
            let m = Machine::new(shell);
            let r = m.run(Served::of(&with(name, "one")), &env);
            assert!(r.ok && m.installed(&format!("share/applications/{name}")) && !r.out.contains("by itself"), "{shell:?} {name}: {}", r.out);
        }
    }
}

/// Once ~/.local/lib is in LD_LIBRARY_PATH, a library there goes before the system's.
#[test]
fn installer_asks_at_home_about_libraries_of_the_system() {
    let Some(hidden) = library("libc.so.6") else { return };
    let Some(harmless) = library("libkovaltest.so.1") else { return };
    let mut hidden_two = hidden.clone();
    hidden_two.extend_from_slice(b"two");
    let with = |path: &str, data: &[u8]| [file("prog"), dir("lib/"), entry(path, b'0', "", 0o755, data)];
    for shell in shells_and_bash() {
        for (path, one, two) in [("lib/libc.so.6", &b"one"[..], &b"two"[..]), ("lib/glibc-hwcaps/x86-64-v3/libc.so.6", &b"one"[..], &b"two"[..]), ("lib/libinnocent.so", &hidden[..], &hidden_two[..])] {
            let m = asked_once_at_home(shell, &[], [&with(path, one), &with(path, two)], "  libc.so.6  (");
            assert_eq!(std::fs::read(m.root.join("home/.local").join(path)).unwrap(), two, "{shell:?} {path}");
        }
        // A library of ours that takes such a name only in its next version.
        let m = Machine::new(shell);
        let mut served = Served::of(&with("lib/libinnocent.so", &harmless));
        served.next = Some(Box::new(Served::of(&with("lib/libinnocent.so", &hidden))));
        let (url, seen) = serve(served);
        let r = m.run_at(&url, &seen, &[], |s| s);
        assert!(r.ok, "{shell:?}: {}", r.out);
        let r = m.run_at(&url, &seen, &[], |s| s);
        assert!(!r.ok && r.out.contains("  libc.so.6  (") && r.out.contains("LD_LIBRARY_PATH"), "{shell:?}: {}", r.out);
        assert_eq!(std::fs::read(m.root.join("home/.local/lib/libinnocent.so")).unwrap(), harmless, "{shell:?}");
    }
}

/// A path in place of a library's name is refused at home too: it would hide the names after it.
#[test]
fn installer_takes_no_library_whose_name_is_a_path_at_home() {
    let Some(up) = library("../up.so.1") else { return };
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let r = m.run(Served::of(&[file("prog"), dir("lib/"), entry("lib/libup.so", b'0', "", 0o755, &up)]), &[]);
        assert!(!r.ok && r.out.contains("(soname)") && !m.installed("bin"), "{shell:?}: {}", r.out);
    }
}

/// Languages run some files at every start: Python (module `site`), Perl (perlrun), fish (configuration files).
#[test]
fn installer_asks_about_files_that_a_language_runs_at_every_start() {
    let started = [
        "lib/python3.12/site-packages/x.pth",
        // read by the Python 3.11.2 of Debian 12, skipped by newer ones
        "lib/python3.11/dist-packages/.hidden.pth",
        "lib64/python3.15t/site-packages/x.start",
        "lib/app/venv/lib/python3.12/site-packages/x.pth",
        "lib/python3.12/site-packages/sitecustomize.py",
        "lib/python3.12/usercustomize/__init__.py",
        "lib/python3.12/lib-dynload/sitecustomize.cpython-312-x86_64-linux-gnu.so",
        "lib/pypy3.10/site-packages/usercustomize.pyc",
        "share/perl/5.38.2/sitecustomize.pl",
        "share/fish/vendor_conf.d/x.fish",
    ];
    let version = |n: &str| {
        let mut all = vec![file("prog")];
        all.extend(started.iter().map(|p| entry(p, b'0', "", 0o644, n.as_bytes())));
        all
    };
    let others = [
        "lib/python3.12/site-packages/foo/x.pth",
        "lib/python3.12/site-packages/foo/sitecustomize.py",
        "lib/python3.12/site-packages/sitecustomize_notes.py",
        "lib/python3.12/site-packages/foo.py",
        "lib/python3.12/x.pth",
        "share/doc/sitecustomize.py",
        "share/doc/x.pth",
        "share/fish/vendor_completions.d/x.fish",
    ];
    for shell in shells_and_bash() {
        let m = Machine::new(shell);
        let at_home = m.run(Served::of(&version("one")), &[]);
        let for_all = m.for_all_users(&version("one"), "y\nn\n");
        assert!(!m.installed("bin") && !m.root.join("sudo-called").exists(), "{shell:?}");
        for r in [at_home, for_all] {
            assert!(!r.ok && r.out.contains("such as Python"), "{shell:?}: {}", r.out);
            let missing: Vec<_> = started.iter().filter(|p| !r.out.lines().any(|l| l.trim_end() == format!("  {p}"))).collect();
            assert!(missing.is_empty(), "{shell:?}: not named: {missing:?}\n{}", r.out);
        }
        let m = asked_once_at_home(shell, &[], [&version("one"), &version("two")], &format!("  {}\n", started[0]));
        assert_eq!(m.text(started[0]), "two", "{shell:?}");
        // Files beside them that nothing runs by itself.
        let mut harmless = vec![file("prog")];
        harmless.extend(others.iter().map(|p| entry(p, b'0', "", 0o644, b"x")));
        let m = Machine::new(shell);
        let r = m.run(Served::of(&harmless), &[]);
        assert!(r.ok && others.iter().all(|p| m.installed(p)), "{shell:?}: {}", r.out);
    }
}
