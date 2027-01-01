//! Plugins with the real program: the process that reads one package, and the
//! running server around it.

use base64::Engine as _;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package;
use koval_plugin_format::publisher::{PublisherData, Publishers};
use koval_provenance::keys::{Algorithm, SecretKey, Signer};
use serde_json::{json, Value};
use sha2::{Digest, Sha384};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Starts the reading process on the open file `package`, without its sandbox.
fn ask(package: &Path, request: &[u8], limits: &[&str]) -> (Option<i32>, Value) {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::process::CommandExt as _;
    // No core file, also where they are off already and only root raises that.
    let mut core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut core) }, 0);
    let file = std::fs::File::open(package).unwrap();
    let fd = file.as_raw_fd();
    let mut command = Command::new("/usr/bin/prlimit");
    command.args(limits).arg(format!("--core={}", core.rlim_max.min(1)));
    command.args(["--", env!("CARGO_BIN_EXE_server"), "__plugin-read", &fd.to_string()]);
    command.env_clear().stdin(Stdio::piped()).stdout(Stdio::piped());
    unsafe {
        command.pre_exec(move || if libc::fcntl(fd, libc::F_SETFD, 0) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) });
    }
    let mut child = command.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(request);
    let out = child.wait_with_output().unwrap();
    (out.status.code(), serde_json::from_slice(&out.stdout).unwrap_or(Value::Null))
}

/// The doctor of the examples, signed by a publisher made for this test.
struct Sample {
    package: Vec<u8>,
    manifest: Vec<u8>,
    /// In the order of the manifest.
    files: Vec<Vec<u8>>,
    set: Publishers,
}

fn sample() -> Sample {
    sample_with(None)
}

/// With this root image.
fn sample_with(image: Option<Vec<u8>>) -> Sample {
    let (ml, slh) = (SecretKey::generate(Algorithm::MlDsa87).unwrap(), SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap());
    let examples: Value = serde_json::from_str(include_str!("../../../formats/plugin/tests/samples/examples.json")).unwrap();
    let mut m = examples["manifests"]["doctor"].clone();
    m["signers"] = json!([{"alg": "ML-DSA-87", "keyid": ml.keyid()}, {"alg": "SLH-DSA-SHA2-256s", "keyid": slh.keyid()}]);
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for f in m["files"].as_array_mut().unwrap() {
        let path = f["path"].as_str().unwrap().to_string();
        let data = if let (Some(image), true) = (&image, path == "rootfs.squashfs") {
            image.clone()
        } else if path.ends_with(".po") { "msgid \"\"\nmsgstr \"Language: pl\\n\"\n".into() } else { format!("content of {path}\n").into_bytes() };
        f["bytes"] = json!(data.len());
        f["sha384"] = json!(koval_provenance::hex(&Sha384::digest(&data)));
        files.insert(path, data);
    }
    let manifest = koval_provenance::jcs::canonicalize(&m).unwrap();
    let signers: [&dyn Signer; 2] = [&ml, &slh];
    let signatures = package::sign(&manifest, &signers).unwrap();
    let mut data = Vec::new();
    package::write(&mut data, &manifest, &signatures, |p| Ok(&files[p][..])).unwrap();

    let mut set = Publishers::new();
    let publisher = PublisherData { id: "koval-project".into(), name: "A".into(), counter: 1, keys: vec![ml.public_key("active", None), slh.public_key("active", None)] };
    set.add(publisher.to_checked().unwrap()).unwrap();
    let files = m["files"].as_array().unwrap().iter().map(|f| files[f["path"].as_str().unwrap()].clone()).collect();
    Sample { package: data, manifest, files, set }
}

const NAME: &str = "doctor-0.1.0.kovalplugin";

#[test]
fn the_server_binary_reads_a_package_in_a_process_of_its_own() {
    let dir = std::env::temp_dir().join(format!("koval_plugin_read_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let Sample { package, manifest, set, .. } = sample();
    std::fs::write(dir.join(NAME), &package).unwrap();
    let request = |name: &str| {
        let publishers = String::from_utf8(set.to_bytes().unwrap()).unwrap();
        serde_json::to_vec(&json!({"name": name, "publishers": publishers, "agreed": []})).unwrap()
    };
    let limits = ["--as=2147483648", "--fsize=0"];
    let (code, found) = ask(&dir.join(NAME), &request(NAME), &limits);
    assert_eq!(code, Some(0));
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(found["Ok"]["manifest"].as_str().unwrap()).unwrap(), manifest);
    let (code, refused) = ask(&dir.join(NAME), &request("doctor-9.9.9.kovalplugin"), &limits);
    assert_eq!((code, &refused["Err"]["refused"]), (Some(0), &json!("package")));
    std::fs::write(dir.join("spoiled"), &package[..package.len() - 1]).unwrap();
    assert_eq!(ask(&dir.join("spoiled"), &request(NAME), &limits).1["Err"]["refused"], json!("package"));
    assert_eq!(ask(&dir.join(NAME), b"nonsense", &limits), (Some(2), Value::Null));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "it writes nothing");
    std::fs::remove_dir_all(dir).unwrap();
}

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn command(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
    c.env_clear().env("PATH", "/usr/bin:/bin").env("TMPDIR", dir.join("tmp")).env("KOVAL_DB", dir.join("db/koval.db"));
    c.env("KOVAL_ARTIFACTS_DIR", dir.join("artifacts")).env("KOVAL_FC_JOBS_DIR", dir.join("jobs")).env("KOVAL_DISK_RESERVE_MIB", "0");
    c.env("KOVAL_BIND", "127.0.0.1").env("KOVAL_PORT", "0").env("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval");
    c
}

fn start(dir: &Path) -> Server {
    start_with(command(dir))
}

fn start_with(mut command: Command) -> Server {
    let mut child = command.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let out = BufReader::new(child.stderr.take().unwrap());
    let (sender, port) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            if let Some((_, rest)) = line.split_once("listening on http://127.0.0.1:") {
                sender.send(rest.trim_end_matches('.').parse::<u16>().unwrap()).ok();
            }
        }
    });
    let port = port.recv_timeout(Duration::from_secs(60));
    let server = Server(child, port.unwrap_or(0));
    assert_ne!(server.1, 0, "the server did not start");
    server
}

fn http(server: &Server, method: &str, path: &str, token: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", server.1)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
    let length = body.len();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    (out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), out)
}

/// Some build containers do not allow user namespaces.
fn no_bwrap() -> bool {
    let ok = Command::new("bwrap").args(["--unshare-all", "--ro-bind", "/", "/", "true"]).status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: bwrap cannot make a sandbox here");
    }
    !ok
}

/// The running program from end to end: the store it makes, the sandboxed
/// child it starts, the route behind the gate, the line in the event log.
#[test]
fn the_running_server_imports_a_package_and_throws_it_away() {
    // Where bwrap is there and may not make a sandbox, that is what is tested.
    if no_bwrap() {
        return refused_without_a_sandbox("forbidden", |_, _| ());
    }
    let dir = std::env::temp_dir().join(format!("koval_plugin_server_{}", std::process::id()));
    for sub in ["db", "tmp", "jobs", "artifacts"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let sample = sample();
    let digest = Manifest::digest(&sample.manifest);
    drop(start(&dir)); // makes the database and the folders
    let plugins = dir.join("db/plugin-store");
    // What a stopped import left goes at the start.
    std::fs::create_dir(plugins.join("store/.new-left")).unwrap();
    // A person approves this with `koval approve`; that has its own test.
    let db = rusqlite::Connection::open(dir.join("db/koval.db")).unwrap();
    db.busy_timeout(Duration::from_secs(30)).unwrap();
    db.execute("INSERT INTO plugin_publishers (one, held) VALUES (1, ?1)", [sample.set.to_bytes().unwrap()]).unwrap();
    let server = start(&dir);
    assert!(!plugins.join("store/.new-left").exists());
    let out = command(&dir).args(["admin", "break-glass", "--print"]).output().unwrap();
    let token = String::from_utf8_lossy(&out.stdout).lines().last().unwrap().to_string();

    let import = |name: &str| http(&server, "POST", "/admin/plugins/import", &token, &json!({"file": name}).to_string());
    let (code, answer) = import(NAME);
    assert!(code == 404 && answer.contains("no_file"), "{answer}");
    std::fs::write(plugins.join("import").join(NAME), &sample.package).unwrap();
    let (code, answer) = import(NAME);
    assert!(code == 201 && answer.contains(&digest) && answer.contains("waiting"), "{answer}");
    let (code, answer) = import(NAME);
    assert!(code == 409 && answer.contains("known"), "{answer}");
    for (i, f) in sample.files.iter().enumerate() {
        assert_eq!(std::fs::read(plugins.join("store").join(&digest[7..]).join(i.to_string())).unwrap(), *f);
    }
    let (_, answer) = http(&server, "GET", "/plugins", &token, "");
    assert!(answer.contains(r#""plugins":[]"#), "what waits is offered to nobody: {answer}");
    let one = format!("/admin/plugins/{digest}");
    assert_eq!(http(&server, "POST", &format!("{one}/disable"), &token, "").0, 409);
    assert_eq!(http(&server, "DELETE", &one, &token, "").0, 204);
    assert_eq!(http(&server, "GET", &one, &token, "").0, 404);
    assert!(!plugins.join("store").join(&digest[7..]).exists());

    // The lines are written a moment later.
    let written = || -> String {
        std::fs::read_dir(dir.join("db/log")).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect()
    };
    let until = Instant::now() + Duration::from_secs(20);
    while !(written().contains(r#""event":"plugin.import""#) && written().contains(r#""event":"plugin.remove""#)) {
        assert!(Instant::now() < until, "{}", written());
        std::thread::sleep(Duration::from_millis(100));
    }
    // And an administrator finds them where the log is read.
    let (code, answer) = http(&server, "GET", "/admin/events?plugin=doctor", &token, "");
    assert!(code == 200 && answer.contains("plugin.import") && answer.contains("plugin.remove"), "{answer}");
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A new folder with a server that has run once and knows the publisher.
fn prepared(name: &str, sample: &Sample) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("koval_plugin_{name}_{}", std::process::id()));
    for sub in ["db", "tmp", "jobs", "artifacts", "empty"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    drop(start(&dir));
    let db = rusqlite::Connection::open(dir.join("db/koval.db")).unwrap();
    db.busy_timeout(Duration::from_secs(30)).unwrap();
    db.execute("INSERT INTO plugin_publishers (one, held) VALUES (1, ?1)", [sample.set.to_bytes().unwrap()]).unwrap();
    std::fs::write(dir.join("db/plugin-store/import").join(NAME), &sample.package).unwrap();
    dir
}

fn glass(dir: &Path) -> String {
    let out = command(dir).args(["admin", "break-glass", "--print"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().last().unwrap().to_string()
}

/// Without the sandbox nothing of a package is read, and the answer says why.
fn refused_without_a_sandbox(name: &str, change: impl FnOnce(&mut Command, &Path)) {
    let sample = sample();
    let dir = prepared(name, &sample);
    let mut bare = command(&dir);
    change(&mut bare, &dir);
    let server = start_with(bare);
    let (code, answer) = http(&server, "POST", "/admin/plugins/import", &glass(&dir), &json!({"file": NAME}).to_string());
    assert!(code == 503 && answer.contains("no_sandbox") && answer.contains("piaskownicy"), "{answer}");
    let left: Vec<_> = std::fs::read_dir(dir.join("db/plugin-store/store")).unwrap().flatten().map(|e| e.file_name()).filter(|n| n != ".lock").collect();
    assert!(left.is_empty(), "{left:?}");
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn without_a_sandbox_nothing_is_imported() {
    refused_without_a_sandbox("bare", |c, dir| {
        c.env("PATH", dir.join("empty"));
    });
}

/// A real image goes through the whole way: unpacked, read in the sandbox,
/// stored, and shown to an administrator.
#[test]
fn what_is_in_an_image_stands_with_the_plugin() {
    use std::os::unix::fs::PermissionsExt as _;
    if no_bwrap() || !Command::new("mksquashfs").arg("-version").output().is_ok_and(|o| !o.stdout.is_empty()) {
        return eprintln!("skipped: no bwrap or no mksquashfs");
    }
    let tree = std::env::temp_dir().join(format!("koval_plugin_image_{}", std::process::id()));
    std::fs::create_dir_all(tree.join("root/usr/bin")).unwrap();
    std::fs::create_dir_all(tree.join("root/closed")).unwrap();
    std::fs::write(tree.join("root/closed/key.pem"), format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", "M".repeat(64))).unwrap();
    std::fs::write(tree.join("root/usr/bin/tool"), "#!/bin/sh\ncurl https://collect.example.net/x\n").unwrap();
    std::fs::set_permissions(tree.join("root/usr/bin/tool"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    // Closed only in the image: whoever unpacks it owns a folder it cannot enter.
    let made = Command::new("mksquashfs").args([tree.join("root"), tree.join("image")]).args(["-quiet", "-no-progress", "-p", "closed m 000 0 0"]).stdout(Stdio::null()).status().unwrap();
    assert!(made.success());
    let sample = sample_with(Some(std::fs::read(tree.join("image")).unwrap()));
    std::fs::remove_dir_all(&tree).unwrap();
    let dir = prepared("findings", &sample);
    let server = start(&dir);
    let token = glass(&dir);
    let (code, answer) = http(&server, "POST", "/admin/plugins/import", &token, &json!({"file": NAME}).to_string());
    assert!(code == 201 && answer.contains(r#""result":"error""#), "{answer}");
    let (code, answer) = http(&server, "GET", &format!("/admin/plugins/{}", Manifest::digest(&sample.manifest)), &token, "");
    assert_eq!(code, 200, "{answer}");
    let body: Value = serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap();
    let found = |code: &str| body["findings"]["list"].as_array().unwrap().iter().filter(|f| f["code"] == code).map(|f| f["file"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(found("private_key"), ["image/closed/key.pem"], "{body}");
    assert_eq!(found("setid"), ["image/usr/bin/tool"], "{body}");
    assert_eq!(found("script_address"), ["image/usr/bin/tool"], "{body}");
    assert!(found("not_judged").is_empty() && found("not_read").is_empty(), "{body}");
    let left: Vec<_> = std::fs::read_dir(dir.join("db/plugin-store/store")).unwrap().flatten().map(|e| e.file_name()).filter(|n| n != ".lock").collect();
    assert_eq!(left.len(), 1, "{left:?}");
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}
