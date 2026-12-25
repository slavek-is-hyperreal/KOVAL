//! The whole installer, run by real shells against a mock server on this machine: a temporary HOME, a PATH of
//! chosen tools, no terminal (`setsid`), and a `sudo` that only records that it was called.

use super::{render_install_script, ProbeChoice};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const TOOLS: &[&str] = &[
    "uname", "mktemp", "rm", "od", "tr", "getconf", "chmod", "grep", "sed", "awk", "tar", "gzip", "mkdir", "cp", "cat", "basename", "dirname", "sort",
    "head", "tail", "cut", "find", "mv", "ls", "readlink",
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Shell {
    /// `dash` with the system's GNU tools.
    Dash,
    /// `dash` with the BusyBox tools.
    DashBusyboxTools,
    /// BusyBox `sh`, which runs its own tools whatever `PATH` says.
    Busybox,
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
}

impl Served {
    fn of(entries: &[Entry]) -> Self {
        let archive = archive(entries);
        let sha = format!("\"{}\"", hex(&archive));
        Served { archive, sha, bundle: true, down: 0, redirect: None, status: None, build: None }
    }
}

fn hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn serve(served: Served) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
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
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            std::io::copy(&mut reader.take(length), &mut std::io::sink()).ok();
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
            log.lock().unwrap().push(path.clone());
            if let Some((_, status, to)) = served.redirect.as_ref().filter(|(prefix, ..)| path.starts_with(prefix)) {
                let head = format!("HTTP/1.1 {status} X\r\nLocation: {to}{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                stream.write_all(head.as_bytes()).ok();
                continue;
            }
            let (code, body): (&str, Vec<u8>) = if path.starts_with("/probe/static/") {
                ("200 OK", b"#!/bin/sh\necho '{}'\n".to_vec())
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
        }
    });
    (url, seen)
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
            Shell::Dash => m.tool("curl"),
            _ => m.tool("wget"),
        }
        // A busy wait would make the retry tests slow.
        m.script("sleep", "exit 0");
        m.script("sudo", &format!("echo \"$@\" >> '{}'; exit 1", m.root.join("sudo-called").display()));
        m
    }

    pub(crate) fn tool(&self, name: &str) {
        let real = match (self.shell, name) {
            (Shell::Dash, _) | (_, "curl" | "shasum" | "openssl") => program(name),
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
        let template = include_str!("../assets/install.sh");
        let script = render_install_script(template, &url, "https://example.com/p", "main", ProbeChoice::default()).unwrap();
        let path = self.root.join("install.sh");
        std::fs::write(&path, edit(script)).unwrap();
        // Piped into the shell, as with `curl ... | sh`; `setsid`: there is no terminal to ask.
        let mut command = Command::new(program("setsid").expect("the test needs setsid"));
        command.arg("-w");
        match self.shell {
            Shell::Busybox => command.arg(program("busybox").unwrap()).arg("sh"),
            _ => command.arg(program("dash").unwrap()),
        };
        let out = command
            .stdin(std::fs::File::open(&path).unwrap())
            .env_clear()
            .env("PATH", self.root.join("bin"))
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("KOVAL_LANG", "en")
            .env("KOVAL_TOKEN", "tok")
            .envs(env.iter().copied())
            .current_dir(&self.root)
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let requests = seen.lock().unwrap().clone();
        Run { ok: out.status.success(), out: text, requests }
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
        let r = m.run(Served::of(&good()), &[]);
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

/// Ctrl+C, a closed terminal or a stop leave neither the folder nor the bearer behind.
#[test]
fn installer_leaves_nothing_behind_when_it_is_stopped() {
    let mut left = Vec::new();
    for (shell, client) in clients() {
        for signal in ["INT", "TERM"] {
            let m = machine_with(shell, client);
            let mut served = Served::of(&good());
            served.status = Some("{\"status\":\"building\"}".into());
            let (url, seen) = serve(served);
            let script = render_install_script(include_str!("../assets/install.sh"), &url, "https://example.com/p", "main", ProbeChoice::default()).unwrap();
            std::fs::write(m.root.join("install.sh"), script).unwrap();
            let mut command = Command::new(program("setsid").unwrap());
            command.arg(program("env").unwrap()).arg("--default-signal=INT,TERM");
            match shell {
                Shell::Busybox => command.arg(program("busybox").unwrap()).arg("sh"),
                _ => command.arg(program("dash").unwrap()),
            };
            let mut child = command
                .stdin(std::fs::File::open(m.root.join("install.sh")).unwrap())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .env_clear()
                .env("PATH", m.root.join("bin"))
                .env("HOME", m.root.join("home"))
                .env("TMPDIR", m.root.join("tmp"))
                .env("KOVAL_TOKEN", "bearer-of-the-test")
                .spawn()
                .unwrap();
            let start = std::time::Instant::now();
            while seen.lock().unwrap().iter().filter(|p| p.ends_with("/status")).count() < 2 {
                assert!(start.elapsed().as_secs() < 30, "{shell:?} {client}: never asked for the status");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            // the whole foreground group, as a terminal does it
            Command::new("sh").args(["-c", &format!("kill -s {signal} -- -{}", child.id())]).status().unwrap();
            child.wait().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(200));
            let found = Command::new("grep").args(["-rl", "bearer-of-the-test"]).arg(m.root.join("tmp")).output().unwrap().stdout;
            let folders = std::fs::read_dir(m.root.join("tmp")).unwrap().count();
            if folders > 0 {
                left.push(format!("{shell:?} {client} {signal}: {folders} folder, the bearer in {:?}", String::from_utf8_lossy(&found).lines().map(|l| l.rsplit('/').next().unwrap()).collect::<Vec<_>>()));
            }
        }
    }
    assert!(left.is_empty(), "{}", left.join("\n"));
}

/// The first request with a one-time code carries the code: it does not follow a redirect either.
#[test]
fn installer_sends_a_code_to_the_server_address_only() {
    let mut wrong = Vec::new();
    for (shell, client) in clients() {
        for status in [301, 302, 303, 307, 308] {
            let (other, arrived) = serve(Served::of(&good()));
            let m = machine_with(shell, client);
            let mut served = Served::of(&good());
            served.redirect = Some(("/", status, other));
            let r = m.run(served, &[("KOVAL_TOKEN", ""), ("KOVAL_INSTALL_CODE", "ABCDEFGH")]);
            assert_eq!(r.requests, ["/install-pass"], "{client} {status}: {}", r.out);
            let arrived = arrived.lock().unwrap();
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
