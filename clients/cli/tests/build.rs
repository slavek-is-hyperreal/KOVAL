//! `koval build` and `koval job download` against a mock server.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Reply {
    status: &'static str,
    content_type: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    /// `Content-Length` to claim, when not the body's (a broken transfer).
    claimed: Option<usize>,
    /// Keep the connection open after the body.
    hang: bool,
}

fn reply(status: &'static str, body: impl Into<Vec<u8>>) -> Reply {
    Reply { status, content_type: "application/json", headers: vec![], body: body.into(), claimed: None, hang: false }
}

fn ok(body: impl Into<Vec<u8>>) -> Reply {
    reply("200 OK", body)
}

fn not_found() -> Reply {
    reply("404 Not Found", r#"{"schema":1,"code":"KV-N0001","message":"Job not found"}"#)
}

type Requests = Arc<Mutex<Vec<String>>>;

/// Answers by "METHOD /path"; anything else is 404. Records whole requests.
fn server(routes: Vec<(&'static str, Reply)>) -> (String, Requests) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Requests = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (routes, log) = (routes.clone(), log.clone());
            std::thread::spawn(move || serve(stream, &routes, &log));
        }
    });
    (url, seen)
}

fn serve(mut stream: std::net::TcpStream, routes: &[(&str, Reply)], log: &Requests) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let route = head.split(" HTTP/").next().unwrap_or("").to_string();
    log.lock().unwrap().push(format!("{head}\r\n{}", String::from_utf8_lossy(&body)));
    // Several replies for one route answer in turn; the last one repeats.
    let before = log.lock().unwrap().iter().filter(|s| s.split(" HTTP/").next() == Some(route.as_str())).count() - 1;
    let all: Vec<&Reply> = routes.iter().filter(|(k, _)| *k == route).map(|(_, r)| r).collect();
    let r = all.get(before).or(all.last()).map(|r| (*r).clone()).unwrap_or_else(not_found);
    let mut out = format!("HTTP/1.1 {}\r\ncontent-type: {}\r\nconnection: close\r\n", r.status, r.content_type);
    for (k, v) in &r.headers {
        out += &format!("{k}: {v}\r\n");
    }
    // A stream that stays open has no length: the close would end it.
    if !r.hang || r.claimed.is_some() {
        out += &format!("content-length: {}\r\n", r.claimed.unwrap_or(r.body.len()));
    }
    out += "\r\n";
    let _ = stream.write_all(out.as_bytes()).and_then(|()| stream.write_all(&r.body)).and_then(|()| stream.flush());
    if r.hang {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

fn command(server: &str, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    c.args(args);
    for k in ["KOVAL_OIDC_ISSUER", "KOVAL_OIDC_CLIENT_ID", "KOVAL_OIDC_CLIENT_SECRET_FILE", "KOVAL_OUTPUT", "NO_COLOR"] {
        c.env_remove(k);
    }
    c.env("KOVAL_LANG", "en").env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json").env("KOVAL_SERVER", server).env("KOVAL_TOKEN", "t");
    c
}

fn koval(server: &str, args: &[&str]) -> Output {
    command(server, args).output().expect("run koval")
}

fn docs(o: &Output) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(&o.stdout).lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not NDJSON: {e}: {l}"))).collect()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// (exit, code of the last document)
fn failure(o: &Output) -> (Option<i32>, String) {
    let last = docs(o).pop().unwrap();
    assert_eq!(last["type"], "error", "{last}");
    (o.status.code(), last["code"].as_str().unwrap().to_string())
}

/// An empty directory of one test.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("koval-build-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn profile(dir: &Path) -> String {
    let p = dir.join("profile.json");
    std::fs::write(&p, serde_json::to_string(&schema::HardwareProfile::default()).unwrap()).unwrap();
    p.to_string_lossy().into_owned()
}

fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut c = Command::new("gzip").arg("-c").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = c.stdin.take().unwrap();
    let data = data.to_vec();
    let writer = std::thread::spawn(move || input.write_all(&data).unwrap());
    let out = c.wait_with_output().unwrap();
    writer.join().unwrap();
    out.stdout
}

/// One tar entry with a header made by hand, so that hostile ones are possible.
fn entry(name: &str, kind: u8, link: &str, data: &[u8]) -> Vec<u8> {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..108].copy_from_slice(if name.starts_with("bin/") { b"0000755\0" } else { b"0000644\0" });
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h[257..263].copy_from_slice(b"ustar\0");
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = h.to_vec();
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(512), 0);
    out
}

fn archive(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut tar = entries.concat();
    tar.resize(tar.len() + 1024, 0);
    gzip(&tar)
}

const DONE: &str = r#"{"status":"done","queued_at":"t0","started_at":"t1","finished_at":"t2","error_msg":null,"position":null,"job_type":"standard","build_metadata":{"schema":1,"swarog":{"applied":true,"decision":"the plain build used AVX2","scan":[{"file":"bin/app","outside":0}],"guarded":[],"unproven":[],"exceptions":[],"warnings":["slower memcpy"]},"time_travel":{"verdict":"pass","instants":[{}],"warnings":[]},"c_target":{"glibc_required":"2.36"}}}"#;

fn status(state: &str) -> Reply {
    ok(format!(r#"{{"status":"{state}","queued_at":"t0","started_at":null,"finished_at":null,"error_msg":"KV-B0002: the reason","position":null,"job_type":"standard"}}"#))
}

fn binary(data: &[u8]) -> Reply {
    Reply { headers: vec![("x-sha256", sha256(data))], content_type: "application/octet-stream", ..ok(data) }
}

fn log_stream(end: &str) -> Reply {
    let body = format!("event: log\nid: 1\ndata: {{\"seq\":1,\"first\":1,\"lines\":[\"compiling\"]}}\n\nevent: end\ndata: {{\"status\":\"{end}\"}}\n\n");
    Reply { content_type: "text/event-stream", ..ok(body) }
}

#[test]
fn build_submits_the_options_of_plan() {
    let d = temp("submit");
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    let p = profile(&d);
    let o = koval(&srv, &["build", "https://example.invalid/p", "--ref", "v1", "--profile", &p, "--cmake-arg", "-DA=1", "--source-dir", "source", "--bin", "a", "--swarog", "auto", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let doc = docs(&o).remove(0);
    assert_eq!((doc["type"].as_str(), doc["job"].as_str(), doc["git_ref"].as_str()), (Some("build_submitted"), Some("j1"), Some("v1")));
    let sent = seen.lock().unwrap()[0].clone();
    let body: schema::JobRequest = serde_json::from_str(sent.rsplit("\r\n").next().unwrap()).unwrap();
    assert_eq!(body.git_ref, "v1");
    assert_eq!(body.cmake_args, Some(vec!["-DA=1".to_string()]));
    assert_eq!(body.options.binaries, vec!["a".to_string()]);
    assert_eq!(body.options.source_dir.as_deref(), Some("source"));
    let o = koval(&srv, &["build", "https://example.invalid/p", "--profile", &p]);
    assert!(text(&o).contains("koval job download j1"), "{}", text(&o));
}

#[test]
fn build_without_a_profile_sends_this_machine() {
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    let o = koval(&srv, &["build", "https://example.invalid/p", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let sent = seen.lock().unwrap()[0].clone();
    let body: schema::JobRequest = serde_json::from_str(sent.rsplit("\r\n").next().unwrap()).unwrap();
    assert!(body.hardware.cpu.core_count > 0);
}

#[test]
fn build_output_waits_and_downloads() {
    let d = temp("output");
    let data = archive(&[entry("bin/app", b'0', "", b"#!/bin/sh\n"), entry("lib/liba.so", b'0', "", b"\x7fELF")]);
    let routes = vec![
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/log/stream", log_stream("done")),
        ("GET /build/j1/status", ok(DONE)),
        ("GET /build/j1/binary", binary(&data)),
    ];
    let (srv, _) = server(routes);
    let p = profile(&d);
    let out = d.join("out");
    let o = koval(&srv, &["build", "https://example.invalid/p", "--profile", &p, "--output", out.to_str().unwrap(), "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let all = docs(&o);
    let types: Vec<&str> = all.iter().map(|v| v["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["build_submitted", "log", "status", "result", "downloaded"]);
    assert_eq!(all[3]["build_metadata"]["swarog"]["applied"], true);
    assert_eq!((all[4]["checked"].as_bool(), all[4]["verify_command"].is_null()), (Some(true), true));
    assert_eq!(files(&out), ["j1.tar.gz", "p"]);
    let program = out.join("p/bin/app");
    assert_eq!(all[4]["programs"], serde_json::json!([program]));
    // The next build of the project does not touch the first one.
    std::fs::rename(out.join("j1.tar.gz"), d.join("first.tar.gz")).unwrap();
    let o = koval(&srv, &["build", "https://example.invalid/p.git", "--output", out.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(files(&out), ["j1.tar.gz", "p", "p-j1"]);
    // No pinned keys and no bundle: runnable, but not called ready.
    assert!(text(&o).contains(&format!("Program: {}", out.join("p-j1/bin/app").display())), "{}", text(&o));
    assert!(text(&o).contains("Not signed") && !text(&o).contains("Ready"), "{}", text(&o));
    assert_eq!(std::fs::read(out.join("j1.tar.gz")).unwrap(), data);
    // People see the log, the decision, the scan and the time test.
    let o = koval(&srv, &["build", "https://example.invalid/p", "--profile", &p, "--wait"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    for want in ["compiling", "SWARog:    applied - the plain build used AVX2", "1 file(s), 0 instruction(s) outside", "Time test: pass", "glibc 2.36", "warning: slower memcpy"] {
        assert!(text(&o).contains(want), "missing {want:?} in {}", text(&o));
    }
}

#[test]
fn a_failed_build_exits_1_with_its_reason() {
    let d = temp("failed");
    let (srv, _) = server(vec![
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/log/stream", log_stream("failed")),
        ("GET /build/j1/status", status("failed")),
    ]);
    let o = koval(&srv, &["build", "https://example.invalid/p", "--profile", &profile(&d), "--wait", "--json"]);
    assert_eq!(failure(&o), (Some(1), "KV-B0001".to_string()));
    assert!(docs(&o).pop().unwrap()["message"].as_str().unwrap().contains("the reason"));
    let o = koval(&srv, &["job", "download", "j1", "--output", d.to_str().unwrap(), "--json"]);
    assert_eq!(failure(&o), (Some(1), "KV-B0001".to_string()));
}

/// Refused by Guard: nothing was built, so there is nothing to wait for or download.
#[test]
fn a_build_that_guard_refused_exits_5_with_the_repair() {
    let refused = |code: &str| {
        let status = format!(r#"{{"status":"failed","queued_at":"t","started_at":null,"finished_at":"t","error_msg":"{code}: refused by KOVAL Guard (policy deny): fips204 0.5.1: update it to 0.5.2 or newer","position":null,"job_type":"standard"}}"#);
        let (url, _) = server(vec![("POST /build", ok(r#"{"id":"j1"}"#)), ("GET /build/j1/log/stream", log_stream("failed")), ("GET /build/j1/status", ok(status))]);
        let dir = temp("guard-refused");
        koval(&url, &["build", "https://example.invalid/p", "--profile", &profile(&dir), "--wait"])
    };
    for code in ["KV-G0001", "KV-G0002"] {
        let o = refused(code);
        let said = text(&o);
        assert_eq!(o.status.code(), Some(5), "{said}");
        assert!(said.contains("0.5.2") && !said.contains("job download"), "{said}");
    }
}

#[test]
fn a_job_lost_to_a_server_restart_is_not_the_projects_fault() {
    let d = temp("restarted");
    let failed = r#"{"status":"failed","queued_at":"t0","started_at":null,"finished_at":null,"error_msg":"KV-I0001: the KOVAL server stopped while this build was running.","position":null,"job_type":"standard"}"#;
    let (srv, _) = server(vec![("GET /build/j1/status", ok(failed))]);
    for args in [&["job", "wait", "j1", "--json"][..], &["job", "download", "j1", "--output", d.to_str().unwrap(), "--json"][..]] {
        let o = koval(&srv, args);
        assert_eq!(failure(&o), (Some(10), "KV-I0001".to_string()), "{}", text(&o));
        assert!(!text(&o).contains("fix the project"), "{}", text(&o));
    }
}

#[test]
fn only_a_finished_job_has_a_download() {
    let d = temp("states");
    let dir = d.to_str().unwrap();
    let (srv, seen) = server(vec![("GET /build/j2/status", status("building")), ("GET /build/j3/status", status("cancelled"))]);
    for (job, exit, code) in [("nope", 7, "KV-N0001"), ("j2", 13, "KV-N0002"), ("j3", 14, "KV-C0001"), ("../x", 2, "KV-U0001")] {
        let o = koval(&srv, &["job", "download", job, "--output", dir, "--json"]);
        assert_eq!(failure(&o), (Some(exit), code.to_string()), "{job}");
    }
    assert!(files(&d).is_empty());
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("/binary")));
}

#[test]
fn a_wrong_checksum_and_a_broken_transfer_leave_nothing() {
    let d = temp("checksum");
    let dir = d.to_str().unwrap();
    let data = archive(&[entry("app", b'0', "", b"program")]);
    let wrong = Reply { headers: vec![("x-sha256", "0".repeat(64))], ..ok(data.clone()) };
    let short = Reply { claimed: Some(data.len() + 100), ..binary(&data) };
    for (reply, exit, code) in [(wrong, 20, "KV-V0001"), (short, 10, "KV-I0002")] {
        let (srv, _) = server(vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", reply)]);
        let o = koval(&srv, &["job", "download", "j1", "--output", dir, "--json"]);
        assert_eq!(failure(&o), (Some(exit), code.to_string()), "{}", text(&o));
        assert!(files(&d).is_empty(), "{:?}", files(&d));
    }
}

#[test]
fn an_existing_file_needs_force_and_a_bundle_names_verify() {
    let d = temp("force");
    let dir = d.to_str().unwrap();
    let data = archive(&[entry("app", b'0', "", b"program")]);
    let bundle = {
        use koval_provenance::bundle::{self, Bundle};
        use koval_provenance::keys::{Algorithm, SecretKey, Signer};
        use koval_provenance::merkle;
        let key = SecretKey::generate(Algorithm::MlDsa87).unwrap();
        let signers: [&dyn Signer; 1] = [&key];
        let env = bundle::sign_statement(&Default::default(), &signers).unwrap();
        let leaves = vec![merkle::leaf_hash(b"x")];
        let cp = bundle::sign_checkpoint("urn:koval:builder:test", &leaves, &signers).unwrap();
        serde_json::to_vec(&Bundle::new(env, bundle::log_proof(&leaves, 0, cp).unwrap())).unwrap()
    };
    let (srv, seen) = server(vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", binary(&data)), ("GET /build/j1/provenance", ok(bundle))]);
    std::fs::write(d.join("j1.tar.gz"), b"mine").unwrap();
    let o = koval(&srv, &["job", "download", "j1", "--output", dir, "--json"]);
    assert_eq!(failure(&o), (Some(2), "KV-U0005".to_string()));
    assert_eq!(std::fs::read(d.join("j1.tar.gz")).unwrap(), b"mine");
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("/binary")));
    let o = koval(&srv, &["job", "download", "j1", "--output", dir, "--force"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(std::fs::read(d.join("j1.tar.gz")).unwrap(), data);
    let shown = text(&o);
    assert!(shown.contains("koval verify ") && shown.contains("j1.tar.gz --job j1"), "{shown}");
    assert!(shown.contains("Signature not verified: no pinned keys"), "{shown}");
}

/// Downloads `data` with `--extract` into a new directory.
fn extract(name: &str, data: &[u8]) -> (PathBuf, Output) {
    let d = temp(name);
    let (srv, _) = server(vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", binary(data))]);
    let o = koval(&srv, &["job", "download", "j1", "--output", d.to_str().unwrap(), "--extract", "--json"]);
    (d, o)
}

#[test]
fn extraction_refuses_what_leaves_the_directory_or_is_not_a_file() {
    let good = || entry("app", b'0', "", b"program");
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("absolute", entry("/tmp/koval-hostile", b'0', "", b"x"), "absolute"),
        ("parent", entry("a/../../hostile", b'0', "", b"x"), "leaves the target"),
        ("link-outside", entry("lib.so", b'2', "../app", b""), "not to a file name"),
        ("link-absolute", entry("lib.so", b'2', "/etc/passwd", b""), "not to a file name"),
        ("link-dot", entry("lib.so", b'2', "..", b""), "not to a file name"),
        ("link-dangling", entry("lib.so", b'2', "gone", b""), "does not end at a file"),
        ("link-other-directory", entry("lib/x.so", b'2', "app", b""), "does not end at a file"),
        ("link-cycle", [entry("a.so", b'2', "b.so", b""), entry("b.so", b'2', "a.so", b"")].concat(), "cycle"),
        ("link-self", entry("a.so", b'2', "a.so", b""), "cycle"),
        ("link-named-as-file", entry("app", b'2', "app", b""), "cycle"),
        ("file-named-as-link", [entry("x", b'2', "app", b""), entry("x", b'0', "", b"y")].concat(), "cannot be written"),
        ("directory-with-data", entry("d", b'5', "", b"y"), "with data"),
        ("link-with-data", entry("l", b'2', "app", b"y"), "with data"),
        ("chain-too-long", (0..10).map(|i| entry(&format!("l{i}"), b'2', &if i == 9 { "app".to_string() } else { format!("l{}", i + 1) }, b"")).collect::<Vec<_>>().concat(), "more than 8"),
        ("below-link", [entry("d", b'2', "app", b""), entry("d/f", b'0', "", b"y")].concat(), "passes through the link"),
        ("hardlink", entry("b", b'1', "app", b""), "hard link"),
        ("fifo", entry("pipe", b'6', "", b""), "neither a file"),
        ("twice", entry("app", b'0', "", b"other"), "cannot be written"),
    ];
    for (name, bad, why) in cases {
        let (d, o) = extract(name, &archive(&[good(), bad]));
        assert_eq!(failure(&o), (Some(2), "KV-U0005".to_string()), "{name}");
        assert!(docs(&o)[0]["message"].as_str().unwrap().contains(why), "{name}: {}", text(&o));
        assert_eq!(files(&d), ["j1.tar.gz"], "{name}");
    }
    assert!(!Path::new("/tmp/koval-hostile").exists());
    // Data after the end of the archive.
    let mut tar = good();
    tar.resize(tar.len() + 3 * (1 << 20), 0);
    let (d, o) = extract("trailing", &gzip(&tar));
    assert!(text(&o).contains("after its end"), "{}", text(&o));
    assert_eq!(files(&d), ["j1.tar.gz"]);
    // Something else behind the end mark.
    let (d, o) = extract("more", &gzip(&[good(), vec![0; 1024], entry("b", b'0', "", b"y")].concat()));
    assert!(text(&o).contains("after its end"), "{}", text(&o));
    assert_eq!(files(&d), ["j1.tar.gz"]);
    // Cut short: no end blocks.
    let (d, o) = extract("short", &gzip(&good()));
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert_eq!(files(&d), ["j1.tar.gz"]);
}

#[test]
fn extraction_of_an_archive_made_by_tar_keeps_names_and_the_executable_bit() {
    use std::os::unix::fs::PermissionsExt;
    let src = temp("tar-src");
    let long = format!("include/{}/{}.h", "d".repeat(90), "f".repeat(90));
    std::fs::create_dir_all(src.join(&long).parent().unwrap()).unwrap();
    std::fs::write(src.join(&long), "header").unwrap();
    std::fs::write(src.join("app"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(src.join("app"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    for format in ["gnu", "posix"] {
        let tar = Command::new("tar").args([&format!("--format={format}"), "-czf", "-", "-C", src.to_str().unwrap(), "app", "include"]).output().unwrap();
        assert!(tar.status.success());
        let (d, o) = extract(&format!("tar-{format}"), &tar.stdout);
        assert_eq!(o.status.code(), Some(0), "{format}: {}", text(&o));
        assert_eq!(std::fs::read_to_string(d.join("j1").join(&long)).unwrap(), "header");
        let mode = std::fs::metadata(d.join("j1/app")).unwrap().permissions().mode();
        assert_eq!((mode & 0o100, mode & 0o7000), (0o100, 0), "{mode:o}");
        assert_eq!(files(&d), ["j1", "j1.tar.gz"]);
    }
}

/// Runs koval, waits for `ready`, sends Ctrl+C and returns the output.
fn interrupted(server: &str, args: &[&str], ready: impl Fn(&str) -> bool) -> (Option<i32>, String) {
    use std::os::unix::process::CommandExt;
    let mut c = command(server, args);
    // A test run in the background may inherit an ignored SIGINT.
    // SAFETY: signal(2) is safe to call between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        })
    };
    let mut child = c.stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "ended early: {seen}");
        seen.push_str(&line);
        if ready(&line) {
            break;
        }
    }
    // SAFETY: the child is ours and still running.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
    out.read_to_string(&mut seen).unwrap();
    (child.wait().unwrap().code(), seen)
}

#[test]
fn ctrl_c_while_waiting_leaves_the_build_running() {
    let d = temp("ctrlc");
    let stream = Reply { content_type: "text/event-stream", hang: true, ..ok("event: status\ndata: {\"status\":\"building\"}\n\n") };
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)), ("GET /build/j1/log/stream", stream)]);
    let p = profile(&d);
    let (code, out) = interrupted(&srv, &["build", "https://example.invalid/p", "--profile", &p, "--wait", "--json"], |l| l.contains("building"));
    assert_eq!(code, Some(130), "{out}");
    let last: serde_json::Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(last["code"], "KV-C0003");
    assert!(last["hint"].as_str().unwrap().contains("koval job cancel j1"), "{last}");
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("/cancel")));
}

#[test]
fn ctrl_c_while_downloading_removes_the_partial_file() {
    let d = temp("ctrlc-download");
    let slow = Reply { claimed: Some(1 << 20), hang: true, ..ok(vec![0u8; 1000]) };
    // The status document is printed by nothing here, so wait for the file.
    let (srv, _) = server(vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", slow)]);
    use std::os::unix::process::CommandExt;
    let mut c = command(&srv, &["job", "download", "j1", "--output", d.to_str().unwrap(), "--json"]);
    // SAFETY: as in `interrupted`.
    unsafe {
        c.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        })
    };
    let child = c.stdout(Stdio::piped()).spawn().unwrap();
    for _ in 0..200 {
        if !files(&d).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(files(&d)[0].ends_with(".partial"), "{:?}", files(&d));
    // SAFETY: the child is ours and still running.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
    let o = child.wait_with_output().unwrap();
    assert_eq!(failure(&o), (Some(130), "KV-C0003".to_string()));
    assert!(files(&d).is_empty(), "{:?}", files(&d));
}

#[test]
fn a_missing_log_stream_does_not_end_the_wait() {
    let d = temp("nostream");
    let (srv, _) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)), ("GET /build/j1/status", ok(DONE))]);
    let o = koval(&srv, &["build", "https://example.invalid/p", "--profile", &profile(&d), "--wait", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(docs(&o).pop().unwrap()["type"], "result");
}

#[test]
fn an_access_token_that_expires_while_waiting_is_renewed() {
    let d = temp("expiry");
    let secret = d.join("secret");
    std::fs::write(&secret, "s").unwrap();
    // The identity provider and the server are one mock; its URL is needed in
    // the discovery document, so the port is chosen first.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let token = |t: &str| ok(format!(r#"{{"access_token":"{t}","expires_in":1}}"#));
    let routes = vec![
        ("GET /.well-known/openid-configuration", ok(format!(r#"{{"issuer":"{url}","token_endpoint":"{url}/token"}}"#))),
        ("POST /token", token("first")),
        ("POST /token", token("second")),
        ("POST /token", token("third")),
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/status", status("building")),
        ("GET /build/j1/status", reply("401 Unauthorized", r#"{"schema":1,"code":"KV-A0002","message":"expired"}"#)),
        ("GET /build/j1/status", ok(DONE)),
    ];
    let seen: Requests = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &routes, &log);
        }
    });
    let o = command(&url, &["build", "https://example.invalid/p", "--profile", &profile(&d), "--wait", "--json"])
        .env_remove("KOVAL_TOKEN")
        .env("KOVAL_OIDC_ISSUER", &url)
        .env("KOVAL_OIDC_CLIENT_ID", "ci")
        .env("KOVAL_OIDC_CLIENT_SECRET_FILE", &secret)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let seen = seen.lock().unwrap();
    let last = seen.iter().rev().find(|r| r.starts_with("GET /build/j1/status")).unwrap();
    assert!(last.to_ascii_lowercase().contains("bearer third"), "{last}");
}

#[test]
fn extraction_keeps_the_links_between_library_names() {
    let src = temp("chain-src");
    std::fs::create_dir(src.join("lib")).unwrap();
    std::fs::write(src.join("lib/libfoo.so.1.2"), "code").unwrap();
    std::os::unix::fs::symlink("libfoo.so.1.2", src.join("lib/libfoo.so.1")).unwrap();
    std::os::unix::fs::symlink("libfoo.so.1", src.join("lib/libfoo.so")).unwrap();
    for format in ["gnu", "posix"] {
        // The links come first, as in the server's sorted list.
        let names = ["lib/libfoo.so", "lib/libfoo.so.1", "lib/libfoo.so.1.2"];
        let tar = Command::new("tar").args([&format!("--format={format}"), "-czf", "-", "-C", src.to_str().unwrap()]).args(names).output().unwrap();
        assert!(tar.status.success());
        let (d, o) = extract(&format!("chain-{format}"), &tar.stdout);
        assert_eq!(o.status.code(), Some(0), "{format}: {}", text(&o));
        let lib = d.join("j1/lib");
        assert_eq!(std::fs::read_link(lib.join("libfoo.so")).unwrap(), Path::new("libfoo.so.1"));
        assert_eq!(std::fs::read_link(lib.join("libfoo.so.1")).unwrap(), Path::new("libfoo.so.1.2"));
        assert_eq!(std::fs::read_to_string(lib.join("libfoo.so")).unwrap(), "code");
    }
}

#[test]
fn extraction_has_limits_that_can_be_raised() {
    let d = temp("limits");
    let dir = d.to_str().unwrap();
    let data = archive(&[entry("a", b'0', "", &vec![0u8; 1 << 20]), entry("b", b'0', "", b"x"), entry("c", b'2', "b", b"")]);
    let (srv, _) = server(vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", binary(&data))]);
    let run = |extra: &[&str]| koval(&srv, &[&["job", "download", "j1", "--output", dir, "--extract", "--json"], extra].concat());
    // The second refusal and the success need --force, as the hint says: the
    // archive of the first run is there.
    for (limit, says) in [(&["--max-size", "1"][..], "larger than 1 MiB"), (&["--max-entries", "2", "--force"][..], "more than 2 entries")] {
        let o = run(limit);
        assert_eq!(failure(&o), (Some(2), "KV-U0005".to_string()));
        let doc = docs(&o).remove(0);
        assert!(doc["message"].as_str().unwrap().contains(says) && doc["hint"].as_str().unwrap().contains(limit[0]) && doc["hint"].as_str().unwrap().contains("--force"), "{doc}");
        assert_eq!(files(&d), ["j1.tar.gz"]);
    }
    let o = run(&["--max-size", "2", "--max-entries", "3", "--force"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(files(&d), ["j1", "j1.tar.gz"]);
}

#[test]
fn without_ref_the_default_branch_is_asked_for_and_a_missing_ref_names_the_option() {
    let d = temp("ref");
    let failed = r#"{"status":"failed","queued_at":"t0","started_at":null,"finished_at":null,"error_msg":"Failed to fetch git ref: nope","position":null,"job_type":"standard"}"#;
    let (srv, seen) = server(vec![
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/status", ok(failed)),
        ("POST /plan", reply("422 Unprocessable Entity", r#"{"schema":1,"code":"KV-B0001","message":"Failed to fetch git ref: nope"}"#)),
    ]);
    let p = profile(&d);
    let url = "https://example.invalid/p";
    let sent = |i: usize| {
        let request = seen.lock().unwrap()[i].clone();
        serde_json::from_str::<schema::JobRequest>(request.rsplit("\r\n").next().unwrap()).unwrap().git_ref
    };
    assert_eq!(koval(&srv, &["build", url, "--profile", &p]).status.code(), Some(0));
    assert_eq!(koval(&srv, &["build", url, "--profile", &p, "--ref", "main"]).status.code(), Some(0));
    assert_eq!((sent(0).as_str(), sent(1).as_str()), ("HEAD", "main"));
    for args in [&["build", url, "--profile", &p, "--ref", "nope", "--wait", "--json"][..], &["plan", url, "--ref", "nope", "--json"][..]] {
        let o = koval(&srv, args);
        assert_eq!(failure(&o), (Some(1), "KV-B0001".to_string()), "{}", text(&o));
        assert!(docs(&o).pop().unwrap()["hint"].as_str().unwrap().contains("--ref"), "{}", text(&o));
    }
}

// ---- signatures at download ----

use koval_provenance::bundle::Bundle;
use koval_provenance::keys::{Algorithm, KeyList, SecretKey, Signer};

fn keys() -> &'static [SecretKey; 2] {
    static KEYS: std::sync::OnceLock<[SecretKey; 2]> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| [Algorithm::MlDsa87, Algorithm::SlhDsaSha2_256s].map(|a| SecretKey::generate(a).unwrap()))
}

type Facts = koval_provenance::statement::BuildFacts;

/// A bundle for `data`, made the way the server makes it.
fn signed(d: &Path, data: &[u8]) -> Bundle {
    signed_as(d, data, |_| {})
}

/// [`signed`] with other facts in the statement.
fn signed_as(d: &Path, data: &[u8], change: impl FnOnce(&mut Facts)) -> Bundle {
    use koval_provenance::{bundle, merkle};
    let file = d.join("signed-bytes");
    std::fs::write(&file, data).unwrap();
    let mut facts = Facts {
        artifact_name: "j1.tar.gz".into(),
        artifact_digests: koval_provenance::digest::digest_file(&file).unwrap(),
        job_id: "j1".into(),
        ..Default::default()
    };
    change(&mut facts);
    std::fs::remove_file(&file).unwrap();
    let [ml, slh] = keys();
    let signers: [&dyn Signer; 2] = [ml, slh];
    let env = bundle::sign_statement(&facts, &signers).unwrap();
    let leaves = vec![merkle::leaf_hash(&merkle::statement_leaf_data(&env.payload_bytes().unwrap()))];
    let cp = bundle::sign_checkpoint("urn:koval:builder:test", &leaves, &signers).unwrap();
    Bundle::new(env, bundle::log_proof(&leaves, 0, cp).unwrap())
}

fn bundle_reply(b: &Bundle) -> Reply {
    ok(serde_json::to_vec(b).unwrap())
}

/// A config directory with the pinned key file; returns the config path.
fn pinned(d: &Path) -> String {
    let home = d.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let [ml, slh] = keys();
    let list = KeyList { keys: vec![ml.public_key("active", None), slh.public_key("active", None)] };
    std::fs::write(home.join("trusted-keys.json"), serde_json::to_vec(&list).unwrap()).unwrap();
    home.join("config.json").to_string_lossy().into_owned()
}

fn with_config(config: &str, server: &str, args: &[&str]) -> Output {
    command(server, args).env("KOVAL_CONFIG", config).output().expect("run koval")
}

fn job(binary_reply: Reply, bundle: Option<Reply>) -> (String, Requests) {
    let mut routes = vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", binary_reply)];
    routes.extend(bundle.map(|b| ("GET /build/j1/provenance", b)));
    server(routes)
}

fn program() -> Vec<u8> {
    archive(&[entry("bin/app", b'0', "", b"#!/bin/sh\n")])
}

#[test]
fn a_good_signature_is_checked_with_the_pinned_keys() {
    let d = temp("sig-good");
    let config = pinned(&d);
    let data = program();
    let (srv, _) = job(binary(&data), Some(bundle_reply(&signed(&d, &data))));
    let out = d.join("out");
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", out.to_str().unwrap(), "--extract", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let doc = docs(&o).pop().unwrap();
    assert_eq!(doc["signature"]["state"], "verified", "{doc}");
    assert!(doc["signature"]["reason"].is_null());
    assert!(doc["signature"]["keys"].as_str().unwrap().ends_with("trusted-keys.json"), "{doc}");
    assert_eq!(files(&out), ["j1", "j1.tar.gz"]);
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", out.to_str().unwrap(), "--force"]);
    let shown = text(&o);
    assert!(shown.contains("Signature verified") && shown.contains("trusted-keys.json") && !shown.contains("--fetch-keys"), "{shown}");
}

/// A wrong signature, or a bundle for other bytes, is an error; nothing is
/// kept under the final name, nothing is unpacked, an older file stays.
#[test]
fn a_wrong_signature_or_a_bundle_of_another_file_leaves_nothing() {
    let d = temp("sig-bad");
    let config = pinned(&d);
    let data = program();
    let mut wrong = signed(&d, &data);
    let s = &mut wrong.dsse_envelope.signatures[0].sig;
    let other = if s.starts_with('A') { "B" } else { "A" };
    s.replace_range(..1, other);
    let another = signed(&d, b"other bytes");
    let out = d.join("out");
    let dir = out.to_str().unwrap();
    for (bundle, code) in [(wrong, "KV-V0003"), (another, "KV-V0004")] {
        let (srv, _) = job(binary(&data), Some(bundle_reply(&bundle)));
        let o = with_config(&config, &srv, &["job", "download", "j1", "--output", dir, "--extract", "--json"]);
        assert_eq!(failure(&o), (Some(20), code.to_string()), "{}", text(&o));
        assert!(files(&out).is_empty(), "{:?}", files(&out));
        let error = docs(&o).pop().unwrap();
        assert!(!error.to_string().contains(".partial"), "{error}");
        assert!(error["details"]["artifact"].as_str().unwrap().ends_with("j1.tar.gz"), "{error}");
        std::fs::write(out.join("j1.tar.gz"), b"mine").unwrap();
        let o = with_config(&config, &srv, &["job", "download", "j1", "--output", dir, "--force", "--allow-unsigned", "--json"]);
        assert_eq!(failure(&o), (Some(20), code.to_string()), "{}", text(&o));
        assert_eq!((files(&out), std::fs::read(out.join("j1.tar.gz")).unwrap()), (vec!["j1.tar.gz".to_string()], b"mine".to_vec()));
        std::fs::remove_file(out.join("j1.tar.gz")).unwrap();
    }
}

#[test]
fn build_output_with_a_wrong_signature_fails_without_a_download() {
    let d = temp("sig-build");
    let config = pinned(&d);
    let data = program();
    let (srv, _) = server(vec![
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/log/stream", log_stream("done")),
        ("GET /build/j1/status", ok(DONE)),
        ("GET /build/j1/binary", binary(&data)),
        ("GET /build/j1/provenance", bundle_reply(&signed(&d, b"other bytes"))),
    ]);
    let out = d.join("out");
    let p = profile(&d);
    let o = with_config(&config, &srv, &["build", "https://example.invalid/p", "--profile", &p, "--output", out.to_str().unwrap(), "--json"]);
    assert_eq!(failure(&o), (Some(20), "KV-V0004".to_string()), "{}", text(&o));
    assert!(files(&out).is_empty(), "{:?}", files(&out));
    // Fetching the same again is not the advice for a failed signature.
    assert!(!docs(&o).pop().unwrap()["hint"].as_str().unwrap().contains("job download"), "{}", text(&o));
}

#[test]
fn build_output_of_an_unsigned_job_with_pinned_keys_names_the_way_out() {
    let d = temp("sig-build-unsigned");
    let config = pinned(&d);
    let (srv, _) = server(vec![
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/log/stream", log_stream("done")),
        ("GET /build/j1/status", ok(DONE)),
        ("GET /build/j1/binary", binary(&program())),
    ]);
    let out = d.join("out");
    let p = profile(&d);
    let o = with_config(&config, &srv, &["build", "https://example.invalid/p", "--profile", &p, "--output", out.to_str().unwrap(), "--json"]);
    assert_eq!(failure(&o), (Some(20), "KV-V0002".to_string()), "{}", text(&o));
    assert!(files(&out).is_empty(), "{:?}", files(&out));
    assert!(docs(&o).pop().unwrap()["hint"].as_str().unwrap().contains("--allow-unsigned"), "{}", text(&o));
}

/// With pinned keys a missing or unreadable bundle cannot pass for a check.
#[test]
fn pinned_keys_refuse_an_unsigned_job_unless_allowed() {
    let d = temp("sig-unsigned");
    let config = pinned(&d);
    let data = program();
    let out = d.join("out");
    let dir = out.to_str().unwrap();
    let (srv, _) = job(binary(&data), None);
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", dir, "--json"]);
    assert_eq!(failure(&o), (Some(20), "KV-V0002".to_string()), "{}", text(&o));
    assert!(files(&out).is_empty(), "{:?}", files(&out));
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", dir, "--allow-unsigned", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(docs(&o).pop().unwrap()["signature"]["state"], "not_signed");
    let (srv, _) = job(binary(&data), Some(reply("500 Internal Server Error", "broken")));
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", dir, "--force", "--allow-unsigned", "--json"]);
    assert_ne!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(docs(&o).pop().unwrap()["type"], "error");
}

#[test]
fn an_unusable_key_file_stops_before_the_transfer() {
    let d = temp("sig-keyfile");
    let config = pinned(&d);
    std::fs::write(d.join("home/trusted-keys.json"), "{").unwrap();
    let (srv, seen) = job(binary(&program()), None);
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", d.join("out").to_str().unwrap(), "--json"]);
    assert_eq!(failure(&o), (Some(2), "KV-V0008".to_string()), "{}", text(&o));
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("/binary")));
}

/// Without pinned keys nothing is called signed, verified or ready, and the
/// server's own keys are not offered as proof.
#[test]
fn without_pinned_keys_the_signature_is_not_verified() {
    let d = temp("sig-nokeys");
    let data = program();
    let good = bundle_reply(&signed(&d, &data));
    let cases = [
        (Some(good), "not_verified", Some("no_pinned_keys"), "Signature not verified: no pinned keys"),
        (None, "not_signed", None, "Not signed"),
        (Some(reply("500 Internal Server Error", "broken")), "not_verified", Some("bundle_unavailable"), "Signature not verified"),
    ];
    for (i, (bundle, state, reason, words)) in cases.into_iter().enumerate() {
        // No SHA-256 stated: then nothing at all was compared.
        let (srv, _) = job(ok(data.clone()), bundle);
        let out = d.join(format!("out{i}"));
        let args = ["job", "download", "j1", "--output", out.to_str().unwrap(), "--extract"];
        let o = koval(&srv, &[&args[..], &["--json"]].concat());
        assert_eq!(o.status.code(), Some(0), "{}", text(&o));
        let doc = docs(&o).pop().unwrap();
        assert_eq!((doc["signature"]["state"].as_str(), doc["signature"]["reason"].as_str()), (Some(state), reason), "{doc}");
        assert!(doc["signature"]["keys"].is_null());
        // The field keeps its meaning; people are not shown that form.
        match reason {
            Some("no_pinned_keys") => assert!(doc["verify_command"].as_str().unwrap().ends_with(" --fetch-keys"), "{doc}"),
            _ => assert!(doc["verify_command"].is_null(), "{doc}"),
        }
        let o = koval(&srv, &[&args[..], &["--force"]].concat());
        let shown = text(&o);
        assert!(shown.contains(words), "missing {words:?} in {shown}");
        assert!(!shown.contains("Ready") && !shown.contains("Signed;") && !shown.contains("--fetch-keys"), "{shown}");
        if reason == Some("no_pinned_keys") {
            assert!(shown.contains("/nonexistent-koval-test/trusted-keys.json") && shown.contains("/keys"), "{shown}");
        }
    }
}

// ---- revoked keys ----

/// The server's key list with the given status of the ML-DSA key.
fn key_list(ml_status: &str) -> Vec<u8> {
    let [ml, slh] = keys();
    serde_json::to_vec(&KeyList { keys: vec![ml.public_key(ml_status, None), slh.public_key("active", None)] }).unwrap()
}

/// A finished, signed job whose server answers `GET /keys` with `keys_reply`.
fn job_with_keys(d: &Path, keys_reply: Reply) -> (String, Requests) {
    let data = program();
    server(vec![("GET /build/j1/status", ok(DONE)), ("GET /build/j1/binary", binary(&data)), ("GET /build/j1/provenance", bundle_reply(&signed(d, &data))), ("GET /keys", keys_reply)])
}

#[test]
fn a_download_signed_with_a_revoked_key_gets_no_name() {
    let d = temp("rev-server");
    let config = pinned(&d);
    let out = d.join("out");
    let args = ["job", "download", "j1", "--output", out.to_str().unwrap(), "--extract", "--json"];
    // Revoked on the server only; then in the pinned file only.
    for (on_server, pinned_status) in [("revoked", "active"), ("active", "revoked")] {
        std::fs::write(d.join("home/trusted-keys.json"), key_list(pinned_status)).unwrap();
        let (srv, _) = job_with_keys(&d, ok(key_list(on_server)));
        let o = with_config(&config, &srv, &args);
        assert_eq!(failure(&o), (Some(20), "KV-V0005".to_string()), "{}", text(&o));
        assert!(files(&out).is_empty(), "{:?}", files(&out));
        let error = docs(&o).pop().unwrap();
        assert!(error["message"].as_str().unwrap().contains("revoked"), "{error}");
        assert!(error["hint"].as_str().unwrap().contains("build the program again"), "{error}");
        assert_eq!(error["details"]["revocations"]["checked"], true, "{error}");
    }
}

#[test]
fn a_download_says_whether_revocations_were_checked() {
    let d = temp("rev-said");
    let config = pinned(&d);
    let out = d.join("out");
    let args = ["job", "download", "j1", "--output", out.to_str().unwrap(), "--force"];
    let (srv, _) = job_with_keys(&d, ok(key_list("active")));
    let o = with_config(&config, &srv, &[&args[..], &["--json"]].concat());
    assert_eq!(docs(&o).pop().unwrap()["signature"]["revocations"]["checked"], true, "{}", text(&o));
    let (srv, _) = job_with_keys(&d, reply("503 Service Unavailable", "down"));
    let o = with_config(&config, &srv, &[&args[..], &["--json"]].concat());
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let doc = docs(&o).pop().unwrap();
    assert_eq!(doc["signature"]["state"], "verified", "{doc}");
    assert_eq!(doc["signature"]["revocations"]["checked"], false, "{doc}");
    assert_eq!(doc["signature"]["revocations"]["reason"], "unreachable", "{doc}");
    let o = with_config(&config, &srv, &args);
    assert!(text(&o).contains("NOT CHECKED"), "{}", text(&o));
}

/// `--fetch-keys` trusts the server's keys, but not against a revocation the
/// user has written down.
#[test]
fn fetched_keys_respect_the_revocations_of_the_pinned_file() {
    let d = temp("rev-fetch");
    let config = pinned(&d);
    let file = d.join("j1.tar.gz");
    std::fs::write(&file, program()).unwrap();
    let (srv, _) = job_with_keys(&d, ok(key_list("active")));
    let args = ["verify", file.to_str().unwrap(), "--job", "j1", "--fetch-keys", "--json"];
    let o = with_config(&config, &srv, &args);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    std::fs::write(d.join("home/trusted-keys.json"), key_list("revoked")).unwrap();
    let o = with_config(&config, &srv, &args);
    assert_eq!(failure(&o), (Some(20), "KV-V0005".to_string()), "{}", text(&o));
    std::fs::write(d.join("home/trusted-keys.json"), "{").unwrap();
    let o = with_config(&config, &srv, &args);
    assert_eq!(failure(&o), (Some(2), "KV-V0008".to_string()), "{}", text(&o));
    assert!(docs(&o).pop().unwrap()["hint"].as_str().unwrap().contains("Repair or remove"), "{}", text(&o));
}

#[test]
fn build_output_signed_with_a_revoked_key_says_what_to_do() {
    let d = temp("rev-build");
    let config = pinned(&d);
    let data = program();
    let (srv, _) = server(vec![
        ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
        ("GET /build/j1/log/stream", log_stream("done")),
        ("GET /build/j1/status", ok(DONE)),
        ("GET /build/j1/binary", binary(&data)),
        ("GET /build/j1/provenance", bundle_reply(&signed(&d, &data))),
        ("GET /keys", ok(key_list("revoked"))),
    ]);
    let out = d.join("out");
    let p = profile(&d);
    let o = with_config(&config, &srv, &["build", "https://example.invalid/p", "--profile", &p, "--output", out.to_str().unwrap(), "--json"]);
    assert_eq!(failure(&o), (Some(20), "KV-V0005".to_string()), "{}", text(&o));
    assert!(files(&out).is_empty(), "{:?}", files(&out));
    assert!(docs(&o).pop().unwrap()["hint"].as_str().unwrap().contains("build the program again"), "{}", text(&o));
}

const PGO: [&str; 3] = ["pgo", "instrument", "https://example.invalid/p"];

// ---- what the statement says was built ----

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_SHA: &str = "ffffffffffffffffffffffffffffffffffffffff";

/// What the server signs for job `j1` of `https://example.invalid/p`.
fn built(f: &mut Facts) {
    f.repository = "https://example.invalid/p".into();
    f.git_ref = "HEAD".into();
    f.commit = SHA.into();
    f.cache_status = "built".into();
    f.builder_id = "urn:koval:builder:test".into();
    f.builder_version = "9.9".into();
    f.finished_on = Some("2026-12-24T10:00:00Z".into());
}

#[test]
fn a_download_takes_only_the_statement_of_the_requested_job() {
    let d = temp("who-job");
    let config = pinned(&d);
    let data = program();
    let out = d.join("out");
    let dir = out.to_str().unwrap();
    std::fs::create_dir_all(&out).unwrap();
    for cache in ["built", "cache_hit"] {
        let b = signed_as(&d, &data, |f| {
            built(f);
            f.job_id = "j0".into();
            f.cache_status = cache.into();
        });
        let (srv, _) = job(binary(&data), Some(bundle_reply(&b)));
        std::fs::write(out.join("j1.tar.gz"), b"mine").unwrap();
        for more in [&["--force", "--extract"][..], &["--force", "--allow-unsigned"][..]] {
            let mut args = vec!["job", "download", "j1", "--output", dir, "--json"];
            args.extend(more);
            let o = with_config(&config, &srv, &args);
            assert_eq!(failure(&o), (Some(20), "KV-V0001".to_string()), "{cache}: {}", text(&o));
            let error = docs(&o).pop().unwrap();
            assert_eq!(error["details"]["first_failure"], "statement.job", "{error}");
            assert_eq!((files(&out), std::fs::read(out.join("j1.tar.gz")).unwrap()), (vec!["j1.tar.gz".to_string()], b"mine".to_vec()));
        }
    }
    // A cache hit is signed under its own job id.
    let b = signed_as(&d, &data, |f| {
        built(f);
        f.cache_status = "cache_hit".into();
    });
    let (srv, _) = job(binary(&data), Some(bundle_reply(&b)));
    let o = with_config(&config, &srv, &["job", "download", "j1", "--output", dir, "--force", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
}

#[test]
fn build_output_takes_only_what_was_asked_for() {
    let d = temp("who-build");
    let config = pinned(&d);
    let data = program();
    type Change = fn(&mut Facts);
    // (URL asked for, --ref, what differs from that statement, the failed check)
    let cases: [(&str, &str, Change, Option<&str>); 8] = [
        ("https://example.invalid/p", "HEAD", |_| {}, None),
        ("https://bob:secret@Example.invalid/p.git/", "HEAD", |_| {}, None),
        ("https://example.invalid/p", SHA, |f| f.git_ref = SHA.into(), None),
        ("https://example.invalid/p", "HEAD", |f| f.repository = "https://example.invalid/q".into(), Some("statement.project")),
        ("https://bob:secret@example.invalid/p", "HEAD", |f| f.repository.clear(), Some("statement.project")),
        ("https://example.invalid/p", "v1", |_| {}, Some("statement.ref")),
        ("https://example.invalid/p", SHA, |f| (f.git_ref, f.commit) = (SHA.into(), OTHER_SHA.into()), Some("statement.commit")),
        ("https://example.invalid/p", "HEAD", |f| f.job_id = "j0".into(), Some("statement.job")),
    ];
    let p = profile(&d);
    for (i, (url, git_ref, change, want)) in cases.into_iter().enumerate() {
        let b = signed_as(&d, &data, |f| {
            built(f);
            change(f);
        });
        let (srv, _) = server(vec![
            ("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#)),
            ("GET /build/j1/log/stream", log_stream("done")),
            ("GET /build/j1/status", ok(DONE)),
            ("GET /build/j1/binary", binary(&data)),
            ("GET /build/j1/provenance", bundle_reply(&b)),
        ]);
        let out = d.join(format!("out{i}"));
        let o = with_config(&config, &srv, &["build", url, "--ref", git_ref, "--profile", &p, "--output", out.to_str().unwrap(), "--json"]);
        let last = docs(&o).pop().unwrap();
        match want {
            None => assert_eq!((o.status.code(), last["type"].as_str()), (Some(0), Some("downloaded")), "case {i}: {}", text(&o)),
            Some(check) => {
                assert_eq!(failure(&o), (Some(20), "KV-V0001".to_string()), "case {i}: {}", text(&o));
                assert_eq!(last["details"]["first_failure"], check, "case {i}: {last}");
                assert!(!last.to_string().contains("secret"), "case {i}: {last}");
                assert!(files(&out).is_empty(), "case {i}: {:?}", files(&out));
            }
        }
    }
}

/// The artifact and bundle of `built`, on disk, and the pinned config.
fn on_disk(name: &str, change: impl FnOnce(&mut Facts)) -> (String, String, PathBuf) {
    let d = temp(name);
    let config = pinned(&d);
    let data = program();
    let artifact = d.join("j1.tar.gz");
    std::fs::write(&artifact, &data).unwrap();
    let b = signed_as(&d, &data, |f| {
        built(f);
        change(f);
    });
    std::fs::write(d.join("j1.provenance.json"), serde_json::to_vec(&b).unwrap()).unwrap();
    (config, artifact.to_string_lossy().into_owned(), d)
}

#[test]
fn verify_shows_what_was_signed() {
    let (config, artifact, _) = on_disk("who-shows", |f| {
        f.repository = "https://example.invalid/a\u{1b}[2J\nb".into();
        f.target = Some("x86_64-unknown-linux-gnu".into());
        f.cache_status = "cache_hit".into();
    });
    let o = with_config(&config, "http://127.0.0.1:1", &["verify", &artifact]);
    let shown = text(&o);
    assert_eq!(o.status.code(), Some(0), "{shown}");
    for want in ["https://example.invalid/a\u{fffd}[2J\u{fffd}b", SHA, "HEAD", "x86_64-unknown-linux-gnu", "Job:     j1,", "2026-12-24T10:00:00Z", "urn:koval:builder:test", "9.9", "from the cache"] {
        assert!(shown.contains(want), "missing {want:?} in {shown}");
    }
    assert!(!shown.contains('\u{1b}'), "{shown:?}");
}

#[test]
fn verify_demands_the_project_the_commit_and_the_job() {
    let (config, artifact, d) = on_disk("who-demands", |_| {});
    let run = |more: &[&str]| {
        let bundle = d.join("j1.provenance.json");
        let (srv, _) = server(vec![("GET /build/j1/provenance", ok(std::fs::read(bundle).unwrap())), ("GET /build/j2/provenance", ok(std::fs::read(d.join("j1.provenance.json")).unwrap()))]);
        let mut args = vec!["verify", &artifact, "--json"];
        args.extend(more);
        with_config(&config, &srv, &args)
    };
    let upper = SHA.to_uppercase();
    for more in [
        &[][..],
        &["--project", "https://example.invalid/p", "--commit", SHA],
        &["--project", "HTTPS://u:secret@EXAMPLE.invalid:443/p.git/", "--commit", &upper],
        &["--job", "j1"],
    ] {
        let o = run(more);
        assert_eq!(o.status.code(), Some(0), "{more:?}: {}", text(&o));
    }
    for (more, check) in [
        (&["--project", "https://u:secret@example.invalid/q"][..], "statement.project"),
        (&["--project", "https://example.invalid/P"][..], "statement.project"),
        (&["--commit", OTHER_SHA][..], "statement.commit"),
        (&["--job", "j2"][..], "statement.job"),
    ] {
        let o = run(more);
        assert_eq!(failure(&o), (Some(20), "KV-V0001".to_string()), "{more:?}: {}", text(&o));
        let error = docs(&o).pop().unwrap();
        assert_eq!(error["details"]["first_failure"], check, "{error}");
        assert!(!error.to_string().contains("secret") && error.get("verified").is_none(), "{error}");
    }
    for bad in [&["--commit", "0123456"][..], &["--commit", ""], &["--project", ""]] {
        let o = run(bad);
        assert_eq!(failure(&o), (Some(2), "KV-U0001".to_string()), "{bad:?}: {}", text(&o));
    }
}

/// The request of the only `POST /build` the server saw.
fn submitted(seen: &Requests) -> schema::JobRequest {
    let sent = seen.lock().unwrap();
    assert_eq!(sent.len(), 1, "{sent:?}");
    serde_json::from_str(sent[0].rsplit("\r\n").next().unwrap()).unwrap()
}

#[test]
fn pgo_instrument_sends_this_machine() {
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    let o = koval(&srv, &[&PGO[..], &["--json"]].concat());
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let body = submitted(&seen);
    let probe = docs(&koval(&srv, &["probe", "--json"])).remove(0);
    let here: Vec<String> = serde_json::from_value(probe["profile"]["cpu"]["flags"].clone()).unwrap();
    assert!(!here.is_empty());
    assert_eq!(body.hardware.cpu.flags, here);
    assert_eq!(body.pgo_phase.as_deref(), Some("instrument"));
}

#[test]
fn pgo_instrument_sends_the_profile_file() {
    let d = temp("pgo-profile");
    let mut wanted = schema::HardwareProfile::default();
    wanted.cpu.flags = vec!["sse2".into(), "avx2".into()];
    wanted.cpu.core_count = 7;
    let p = d.join("m.json");
    std::fs::write(&p, serde_json::to_string(&wanted).unwrap()).unwrap();
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    let o = koval(&srv, &[&PGO[..], &["--profile", p.to_str().unwrap(), "--json"]].concat());
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(serde_json::to_value(submitted(&seen).hardware).unwrap(), serde_json::to_value(&wanted).unwrap());
    // A file that cannot be used fails as it does for `build`.
    let bad = d.join("bad.json");
    std::fs::write(&bad, "{}").unwrap();
    for file in [bad.to_str().unwrap(), "/no/such/profile"] {
        let build = koval(&srv, &["build", "https://example.invalid/p", "--profile", file, "--json"]);
        let pgo = koval(&srv, &[&PGO[..], &["--profile", file, "--json"]].concat());
        assert_eq!(failure(&pgo), failure(&build), "{file}");
        assert_eq!(docs(&pgo)[0]["message"], docs(&build)[0]["message"]);
    }
    assert_eq!(seen.lock().unwrap().len(), 1);
}

/// `--cpu` never chose anything: any value is refused and nothing is sent.
#[test]
fn pgo_instrument_refuses_cpu() {
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    for value in ["native", "x86-64-v3"] {
        for server in [srv.as_str(), ""] {
            let o = koval(server, &[&PGO[..], &["--cpu", value, "--json"]].concat());
            assert_eq!(failure(&o), (Some(2), "KV-U0001".to_string()), "{}", text(&o));
            let doc = docs(&o).remove(0);
            assert!(doc["message"].as_str().unwrap().contains("--cpu"), "{doc}");
            assert!(doc["hint"].as_str().unwrap().contains("--profile"), "{doc}");
        }
    }
    let o = command(&srv, &[&PGO[..], &["--cpu", "native"]].concat()).env("KOVAL_LANG", "pl").output().unwrap();
    assert!(text(&o).contains("opcja --cpu") && text(&o).contains("--profile"), "{}", text(&o));
    assert!(seen.lock().unwrap().is_empty());
}

/// The text goes as it is, and the options beside it; the job names its digest.
#[test]
fn build_and_plan_send_the_text_of_the_recipe() {
    let d = temp("recipe");
    let text_of_file = "# mine\r\n[c]\nmake_args = [\"V=1\"]";
    let file = d.join("my.toml");
    std::fs::write(&file, text_of_file).unwrap();
    let file = file.to_str().unwrap();
    use sha2::Digest;
    let digest = format!("{:x}", sha2::Sha384::digest(text_of_file));
    let answer = format!(r#"{{"id":"j1","recipe":{{"sha384":"{digest}"}}}}"#);
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", answer))]);
    let p = profile(&d);
    let build = |srv: &str, more: &[&str]| koval(srv, &[&["build", "https://example.invalid/p", "--profile", &p, "--json"], more].concat());
    let o = build(&srv, &["--recipe", file, "--make-arg", "libs"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(docs(&o)[0]["recipe"]["sha384"], digest.as_str());
    let sent = submitted(&seen).options;
    assert_eq!((sent.recipe.as_deref(), sent.make_args), (Some(text_of_file), vec!["libs".to_string()]));

    // A server that knows no recipes builds without it: that is an error, and how to stop it is said.
    let (old, _) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    let o = build(&old, &["--recipe", file]);
    assert_eq!(failure(&o).1, "KV-I0003");
    assert!(text(&o).contains("koval job cancel j1"), "{}", text(&o));

    // Nothing is sent for a file that cannot be used.
    let huge = d.join("huge.toml");
    std::fs::write(&huge, "#".repeat(64 * 1024 + 1)).unwrap();
    let (srv, seen) = server(vec![("POST /build", reply("202 Accepted", r#"{"id":"j1"}"#))]);
    assert_eq!(failure(&build(&srv, &["--recipe", huge.to_str().unwrap()])), (Some(2), "KV-U0001".to_string()));
    assert_eq!(failure(&build(&srv, &["--recipe", "/no/such/recipe"])).1, "KV-U0005");
    assert!(seen.lock().unwrap().is_empty());
}

/// `job status --write-recipe`: a new file only, and only what belongs to the job.
#[test]
fn the_suggested_options_are_written_as_a_recipe() {
    let d = temp("write-recipe");
    let earlier = d.join("earlier.toml");
    std::fs::write(&earlier, "[cache]\ndefines = true\n").unwrap();
    use sha2::Digest;
    let digest = format!("{:x}", sha2::Sha384::digest("[cache]\ndefines = true\n"));
    let status = |more: &str, suggestions: &str| {
        ok(format!(r#"{{"status":"failed","queued_at":"t","started_at":null,"finished_at":null,"error_msg":"x","position":null,"job_type":"standard"{more},"build_metadata":{{"schema":1{suggestions}}}}}"#))
    };
    let s = |more: &str| format!(r#","suggestions":{{"proven":false,"project":"https://example.invalid/p","git_ref":"HEAD","items":[{{"field":"make_args","value":"V=1","reason":"feature_switch"}}],"request":{{"make_args":["V=1"]}},"tables":{{"c":{{"make_args":["V=1"]}}}}{more}}}"#);
    let used = format!(r#","recipe":{{"sha384":"{digest}"}}"#);
    let (srv, _) = server(vec![("GET /build/j1/status", status("", &s(""))), ("GET /build/j2/status", status(&used, &s(&used))), ("GET /build/j3/status", status("", ""))]);
    let new = d.join("new.toml");
    let run = |job: &str, more: &[&str]| koval(&srv, &[&["job", "status", job, "--write-recipe", new.to_str().unwrap()], more].concat());

    let o = run("j1", &["--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let written = docs(&o).remove(0);
    assert_eq!((written["type"].as_str(), written["command"].as_str()), (Some("recipe_written"), Some(format!("koval build https://example.invalid/p --recipe={}", new.display()).as_str())));
    let first = std::fs::read_to_string(&new).unwrap();
    assert!(first.starts_with("# ") && first.contains("[c]\nmake_args = [\"V=1\"]"), "{first}");
    // Never over a file that is there.
    assert_eq!(failure(&run("j1", &["--json"])).1, "KV-U0005");
    assert_eq!(std::fs::read_to_string(&new).unwrap(), first);
    std::fs::remove_file(&new).unwrap();

    // The recipe of the job is needed, and it must be that one.
    let old = earlier.to_str().unwrap();
    for (job, more) in [("j2", vec!["--json"]), ("j1", vec!["--json", "--recipe", old]), ("j3", vec!["--json"])] {
        assert_eq!(failure(&run(job, &more)).1, "KV-U0001", "{job}");
        assert!(!new.exists(), "{job}");
    }
    assert_eq!(run("j2", &["--recipe", old]).status.code(), Some(0));
    let both = std::fs::read_to_string(&new).unwrap();
    assert!(both.contains("defines = true") && both.contains("V=1"), "{both}");
}

/// What the server says about a build, in the language of the reader; for
/// programs one form, whatever the language.
#[test]
fn the_servers_sentences_are_in_the_language_of_the_reader() {
    let done = r#"{"status":"done","queued_at":"t0","started_at":"t1","finished_at":"t2","error_msg":null,"position":null,"job_type":"standard","build_metadata":{"schema":1,"texts":[
        {"en":"auto: instructions outside the target, SWARog not applied: no plugin","pl":"auto: SWARoga nie użyto: brak wtyczki"},{"en":"prog: not fully checked","pl":"prog: nie sprawdzono w całości"}],
        "swarog":{"applied":false,"decision":"auto: instructions outside the target, SWARog not applied: no plugin","scan":[],"warnings":["prog: not fully checked","words of LLVM"]}}}"#;
    let failed = r#"{"status":"failed","queued_at":"t0","started_at":null,"finished_at":"t1","error_msg":"KV-B0002: it does not fit","error_text":{"en":"KV-B0002: it does not fit","pl":"KV-B0002: nie pasuje"},"position":null,"job_type":"standard"}"#;
    let old = r#"{"status":"failed","queued_at":"t0","started_at":null,"finished_at":"t1","error_msg":"KV-B0002: it does not fit","position":null,"job_type":"standard"}"#;
    let (srv, _) = server(vec![("GET /build/j1/status", ok(done)), ("GET /build/j2/status", ok(failed)), ("GET /build/j3/status", ok(old))]);
    let of = |lang: &str, args: &[&str]| command(&srv, args).env("KOVAL_LANG", lang).output().unwrap();
    let said = |lang, job| text(&of(lang, &["job", "status", job]));
    let (en, pl) = (said("en", "j1"), said("pl", "j1"));
    assert!(en.contains("does not know: no plugin") && en.contains("not fully checked") && !en.contains("wtyczki"), "{en}");
    assert!(pl.contains("auto: SWARoga nie użyto: brak wtyczki") && pl.contains("nie sprawdzono w całości") && !pl.contains("no plugin") && pl.contains("words of LLVM"), "{pl}");
    for args in [&["job", "status", "j2"][..], &["job", "wait", "j2"], &["job", "download", "j2"]] {
        let (en, pl) = (text(&of("en", args)), text(&of("pl", args)));
        assert!(en.contains("KV-B0002: it does not fit") && !en.contains("nie pasuje"), "{args:?}: {en}");
        assert!(pl.contains("KV-B0002: nie pasuje") && !pl.contains("does not fit"), "{args:?}: {pl}");
    }
    let (en, pl) = (said("en", "j3"), said("pl", "j3"));
    assert!(en.contains("KV-B0002: it does not fit") && !en.contains("English only"), "{en}");
    assert!(pl.contains("tylko po angielsku: KV-B0002: it does not fit"), "{pl}");
    for args in [&["job", "status", "j1", "--json"][..], &["job", "status", "j2", "--json"], &["job", "wait", "j2", "--json"], &["job", "wait", "j3", "--json"], &["job", "download", "j2", "--json"]] {
        let (en, pl) = (of("en", args), of("pl", args));
        assert_eq!((en.status.code(), &en.stdout), (pl.status.code(), &pl.stdout), "{args:?}: {}", text(&pl));
    }
    assert_eq!(docs(&of("pl", &["job", "status", "j2", "--json"]))[0]["error_text"]["pl"], "KV-B0002: nie pasuje");
}
