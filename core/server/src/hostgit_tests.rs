//! What the host does with a source: `git` and `cargo` with their limits, and
//! the answers that carry big files. Settings come from the environment, so
//! those tests run one step in a child process (this same test program).

use crate::queue::JobQueue;
use crate::routes::AppState;
use crate::submodules::{fetch_submodules, Opts, SourceCfg};
use crate::worker::{commit_epoch, fetch_source, fetch_timeout_secs, run_with_timeout};
use crate::{auth, db};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use futures_util::StreamExt;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tower::util::ServiceExt;

const STEP: &str = "KOVAL_TEST_HOSTGIT_STEP";
const DIR: &str = "KOVAL_TEST_HOSTGIT_DIR";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("koval_hostgit_{name}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
    fn program(&self, rel: &str, text: &str) {
        let p = self.write(rel, text);
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

/// A repository with one file of `size` bytes that compress to almost nothing.
fn repo(d: &Dir, name: &str, size: usize) -> (PathBuf, String) {
    let r = d.0.join(name);
    std::fs::create_dir_all(&r).unwrap();
    git(&r, &["init", "-q", "-b", "main"]);
    std::fs::write(r.join("data"), vec![b'x'; size]).unwrap();
    git(&r, &["add", "-A"]);
    git(&r, &["commit", "-q", "-m", "c"]);
    let head = git(&r, &["rev-parse", "HEAD"]);
    (r, head)
}

/// The repository `parent` with these repositories as submodules.
fn parent(d: &Dir, subs: &[(PathBuf, String)]) {
    let (p, _) = repo(d, "parent", 10);
    let mut text = String::new();
    for (i, (path, commit)) in subs.iter().enumerate() {
        text.push_str(&format!("[submodule \"s{i}\"]\n\tpath = s{i}\n\turl = file://{}\n", path.display()));
        git(&p, &["update-index", "--add", "--cacheinfo", &format!("160000,{commit},s{i}")]);
    }
    std::fs::write(p.join(".gitmodules"), text).unwrap();
    git(&p, &["add", ".gitmodules"]);
    git(&p, &["commit", "-q", "-m", "p"]);
}

/// Runs `step` in a child with these variables; what it returned, as text.
fn child(d: &Dir, step: &str, envs: &[(&str, &str)]) -> String {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "hostgit_tests::one_step", "--nocapture", "--test-threads=1"])
        .env(STEP, step)
        .env(DIR, &d.0)
        .envs(envs.iter().copied())
        .output()
        .unwrap();
    std::fs::read_to_string(d.0.join("answer"))
        .unwrap_or_else(|_| panic!("{step}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// Not a test of its own: the child of the tests below.
#[test]
fn one_step() {
    let (Ok(step), Ok(dir)) = (std::env::var(STEP), std::env::var(DIR)) else { return };
    let dir = PathBuf::from(dir);
    let work = dir.join("work");
    let source = |name: &str| fetch_source(&format!("file://{}", dir.join(name).display()), "main", &work);
    let answer = match step.as_str() {
        "source" => source("repo").and_then(|sha| Ok(format!("ok {sha} {}", commit_epoch(&work)?))).map_err(String::from),
        "submodules" => source("parent").map_err(|e| format!("parent: {}", &*e)).and_then(|_| {
            let opts = Opts { check_url: |_| Ok(()), allow_file: true };
            let subs = fetch_submodules(&work, &SourceCfg { submodules: true, depth: 1 }, fetch_timeout_secs(), &opts)?;
            Ok(format!("ok {}", subs.len()))
        }),
        "fetched" => {
            // What the project took before counts: files in the checkout, and time.
            let number = |k: &str| std::env::var(k).unwrap().parse::<u64>().unwrap();
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("data"), vec![0; number("KOVAL_TEST_BEFORE") as usize]).unwrap();
            let before = crate::room::Clock::start(&work, 60);
            std::thread::sleep(std::time::Duration::from_secs(number("KOVAL_TEST_SPENT")));
            drop(before);
            let url = "https://fetched.invalid/a.tar";
            crate::worker::test_remotes::serve(url, std::path::Path::new(&std::env::var("KOVAL_TEST_AT").unwrap()));
            let s = schema::plan::FetchedSource { name: "lib".into(), url: url.into(), digest: std::env::var("KOVAL_TEST_DIGEST").unwrap(), subdir: None };
            let start = std::time::Instant::now();
            crate::fetched::fetch(&[s], &work, &dir.join("meta"), fetch_timeout_secs()).map(|_| "ok".to_string()).map_err(|e| format!("{} after {} s", &*e, start.elapsed().as_secs()))
        }
        "vendor" => crate::fetch::vendor_dependencies(&dir.join("project"), &dir.join("out"), 20).map(|_| "ok".to_string()).map_err(String::from),
        other => panic!("{other}"),
    };
    std::fs::write(dir.join("answer"), answer.unwrap_or_else(|e| e)).unwrap();
}

/// The account's own configuration takes no part: filters, templates with
/// hooks, attributes.
#[test]
fn the_configuration_of_the_account_is_not_used() {
    let d = Dir::new("config");
    let (sub, _) = repo(&d, "sub", 10);
    std::fs::write(sub.join(".gitattributes"), "data filter=mark\n").unwrap();
    git(&sub, &["add", "-A"]);
    git(&sub, &["commit", "-q", "-m", "a"]);
    let commit = git(&sub, &["rev-parse", "HEAD"]);
    parent(&d, &[(sub, commit)]);
    let mark = d.0.join("mark");
    let mark = mark.display();
    d.write(
        "home/.gitconfig",
        &format!("[filter \"mark\"]\n\tsmudge = \"echo smudge >> {mark}; cat\"\n[init]\n\ttemplateDir = {}\n", d.0.join("template").display()),
    );
    d.write("home/.config/git/attributes", "* filter=mark\n");
    d.program("template/hooks/post-checkout", &format!("#!/bin/sh\necho hook >> {mark}\n"));
    let home = d.0.join("home");
    let answer = child(&d, "submodules", &[("HOME", home.to_str().unwrap())]);
    assert_eq!(answer, "ok 1");
    assert_eq!(std::fs::read_to_string(d.0.join("mark")).unwrap_or_default(), "", "something of the account ran");
    assert_eq!(std::fs::read(d.0.join("work/s0/data")).unwrap(), [b'x'; 10]);
    assert!(!d.0.join("work/.git/hooks/post-checkout").exists());
}

#[test]
fn a_source_larger_than_the_limit_is_refused() {
    let d = Dir::new("size");
    let (big, commit) = repo(&d, "repo", 4 << 20);
    let answer = child(&d, "source", &[("KOVAL_MAX_SOURCE_MIB", "1")]);
    assert!(answer.starts_with("KV-B0011: ") && answer.contains("KOVAL_MAX_SOURCE_MIB"), "{answer}");
    std::fs::remove_dir_all(d.0.join("work")).unwrap();
    assert!(child(&d, "source", &[("KOVAL_MAX_SOURCE_MIB", "64")]).starts_with("ok "));
    std::fs::remove_dir_all(d.0.join("work")).unwrap();
    // One limit for the project with its submodules.
    parent(&d, &[(big, commit)]);
    let answer = child(&d, "submodules", &[("KOVAL_MAX_SOURCE_MIB", "1")]);
    assert!(answer.starts_with("KV-B0011: "), "{answer}");
}

#[test]
fn nothing_is_fetched_when_the_disk_is_low() {
    let d = Dir::new("reserve");
    repo(&d, "repo", 10);
    let answer = child(&d, "source", &[("KOVAL_DISK_RESERVE_MIB", "1000000000000")]);
    assert!(answer.starts_with("KV-I0001: ") && answer.contains("KOVAL_DISK_RESERVE_MIB"), "{answer}");
    assert!(!d.0.join("work/.git/FETCH_HEAD").exists());
}

/// One deadline for the project and its submodules, and no second try after it.
#[test]
fn the_deadline_is_shared() {
    let d = Dir::new("deadline");
    let subs = [repo(&d, "a", 10), repo(&d, "b", 10)];
    parent(&d, &subs);
    let log = d.0.join("fetches");
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v git"]).output().unwrap().stdout).unwrap();
    d.program(
        "bin/git",
        &format!("#!/bin/sh\ncase \"$*\" in *\" fetch \"*) echo x >> {}; sleep 5 ;; esac\nexec {} \"$@\"\n", log.display(), real.trim()),
    );
    let path = format!("{}:{}", d.0.join("bin").display(), std::env::var("PATH").unwrap());
    let answer = child(&d, "submodules", &[("PATH", &path), ("KOVAL_FETCH_TIMEOUT_SECS", "8")]);
    assert!(answer.starts_with("KV-B0011: ") && answer.contains("KOVAL_FETCH_TIMEOUT_SECS"), "{answer}");
    assert_eq!(std::fs::read_to_string(log).unwrap().lines().count(), 2);
}

/// One limit of size and one of time for the project and the sources of `[[fetch]]`.
#[test]
fn fetched_sources_share_the_limits_of_the_project() {
    use sha2::Digest;
    use std::io::{Read, Write};
    let d = Dir::new("fetched");
    d.write("pack/data", &"x".repeat(700 << 10));
    let tar = Command::new("tar").args(["-cf", "-", "-C"]).arg(d.0.join("pack")).arg("data").output().unwrap().stdout;
    let digest = format!("sha256:{:x}", sha2::Sha256::digest(&tar));
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut b = [0u8; 4096];
            let n = c.read(&mut b).unwrap_or(0);
            // "/much" sends 64 MiB and does not say so.
            let length = if String::from_utf8_lossy(&b[..n]).starts_with("GET /much") { String::new() } else { format!("Content-Length: {}\r\n", tar.len()) };
            let _ = write!(c, "HTTP/1.1 200 OK\r\n{length}Connection: close\r\n\r\n");
            if String::from_utf8_lossy(&b[..n]).starts_with("GET /much") {
                for _ in 0..256 {
                    let _ = c.write_all(&[b'x'; 256 << 10]);
                }
            } else if String::from_utf8_lossy(&b[..n]).starts_with("GET /slow") {
                std::thread::spawn(move || while c.write_all(b"x").is_ok() { std::thread::sleep(std::time::Duration::from_millis(100)) });
            } else {
                let _ = c.write_all(&tar);
            }
        }
    });
    // The archive and what is in it: 1.4 MiB of 3.
    let run = |before: &str, spent: &str, path: &str| {
        for used in ["work", "meta"] {
            std::fs::remove_dir_all(d.0.join(used)).ok();
        }
        let at = format!("{at}{path}");
        child(&d, "fetched", &[("KOVAL_TEST_BEFORE", before), ("KOVAL_TEST_SPENT", spent), ("KOVAL_TEST_AT", &at), ("KOVAL_TEST_DIGEST", &digest), ("KOVAL_MAX_SOURCE_MIB", "3"), ("KOVAL_FETCH_TIMEOUT_SECS", "5")])
    };
    assert_eq!(run("0", "0", "/a"), "ok");
    let answer = run("2000000", "0", "/a");
    assert!(answer.starts_with("KV-B0011: ") && answer.contains("KOVAL_MAX_SOURCE_MIB"), "{answer}");
    // Counted while it arrives, not only looked at from time to time.
    let answer = run("0", "0", "/much");
    assert!(answer.starts_with("KV-B0011: ") && answer.contains("KOVAL_MAX_SOURCE_MIB"), "{answer}");
    let kept = std::fs::metadata(d.0.join("meta/fetching/archive")).map_or(0, |m| m.len());
    assert!(kept <= 4 << 20, "{kept} bytes were written");
    let answer = run("0", "4", "/slow");
    assert!(answer.starts_with("KV-B0011: ") && answer.contains("KOVAL_FETCH_TIMEOUT_SECS"), "{answer}");
    let secs: u64 = answer.rsplit(" after ").next().unwrap().trim_end_matches(" s").parse().unwrap();
    assert!(secs <= 2, "the 4 s before count: {answer}");
}

/// Some build containers do not allow user namespaces.
fn no_bwrap() -> bool {
    let ok = Command::new("bwrap").args(["--unshare-all", "--ro-bind", "/", "/", "true"]).status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: bwrap cannot make a sandbox here");
    }
    !ok
}

/// A project without dependencies, and a stand-in for cargo.
fn vendoring(d: &Dir, cargo: &str) -> String {
    d.write("project/Cargo.toml", "[package]\nname = \"p\"\nversion = \"0.1.0\"\n");
    d.write("project/Cargo.lock", "version = 4\n\n[[package]]\nname = \"p\"\nversion = \"0.1.0\"\n");
    d.program("sysroot/bin/cargo", &format!("#!/bin/sh\nmkdir -p /out/vendor\n{cargo}\n"));
    d.0.join("sysroot").to_str().unwrap().to_string()
}

#[test]
fn cargo_has_limits() {
    if no_bwrap() {
        return;
    }
    let d = Dir::new("cargo");
    let sysroot = vendoring(&d, "for l in d f t; do ulimit -$l; done > /out/limits");
    assert_eq!(child(&d, "vendor", &[("KOVAL_FETCH_SYSROOT", &sysroot)]), "ok");
    let limits = std::fs::read_to_string(d.0.join("out/limits")).unwrap();
    assert_eq!(limits.lines().count(), 3, "{limits}");
    assert!(!limits.contains("unlimited"), "memory, file size, time: {limits}");
}

/// Stopped while it writes, not when it has ended.
#[test]
fn cargo_is_stopped_when_it_writes_too_much() {
    if no_bwrap() {
        return;
    }
    let d = Dir::new("growing");
    let sysroot = vendoring(&d, "i=0; while true; do i=$((i+1)); head -c 1048576 /dev/zero > /out/vendor/$i; sleep 0.1; done");
    let start = Instant::now();
    let answer = child(&d, "vendor", &[("KOVAL_FETCH_SYSROOT", &sysroot), ("KOVAL_MAX_SOURCE_MIB", "4")]);
    assert!(answer.starts_with("KV-B0011: ") && answer.contains("KOVAL_MAX_SOURCE_MIB"), "{answer}");
    assert!(start.elapsed() < Duration::from_secs(19), "{:?}", start.elapsed());
}

#[test]
fn kept_output_is_bounded_and_the_rest_is_read() {
    let run = |script: &str| run_with_timeout("sh", &["-c", script], &HashMap::new(), &std::env::temp_dir(), 60).unwrap();
    let zeros = "head -c 33554432 /dev/zero";
    let o = run(&format!("(echo first; {zeros}; echo last) >&2; exit 3"));
    assert_eq!(o.status.code(), Some(3), "the command ran to its end");
    assert!(o.stderr.len() <= 16 << 20, "{}", o.stderr.len());
    assert!(o.stderr.starts_with(b"first\n") && o.stderr.ends_with(b"last\n"));
    let o = run(&format!("echo first; {zeros}"));
    assert!(o.status.success() && o.stdout.starts_with(b"first\n"));
    assert!(o.stdout.len() <= 16 << 20, "{}", o.stdout.len());
}

// ------------------------------------------------------------ big answers

const SIZE: usize = 3 << 20;

/// The real routes, with one finished job whose artifact and merged profile
/// have `SIZE` bytes.
fn app(d: &Dir) -> axum::Router {
    let conn = db::init_db(":memory:").unwrap();
    let ts = crate::clock::now_stored();
    let alice = auth::store_token(&conn, "alice_bearer", "Alice", &ts, false).unwrap();
    db::insert_job(&conn, "job", alice, "https://example.com/a", "main", &Default::default(), &ts, "pgo_instrument", None).unwrap();
    db::update_job_status(&conn, "job", "done", None, Some(&ts), None).unwrap();
    let content: Vec<u8> = (0..SIZE).map(|i| (i % 251) as u8).collect();
    let file = d.0.join("big");
    std::fs::write(&file, content).unwrap();
    let file = file.to_str().unwrap();
    db::insert_artifact(&conn, "job", file, SIZE as u64, "abc").unwrap();
    db::insert_pgo_profile(&conn, "job", d.0.to_str().unwrap(), &ts).unwrap();
    db::update_pgo_merged_path(&conn, "job", file).unwrap();
    let (queue, _) = JobQueue::new(5);
    crate::router(AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: d.0.clone(),
        rate_limit_limit: 100,
        auth: Default::default(),
        streams: Default::default(),
        plans: Default::default(),
    })
}

#[tokio::test]
async fn big_files_are_sent_in_pieces() {
    let d = Dir::new("pieces");
    let app = app(&d);
    let get = |uri: &'static str| {
        let request = Request::get(uri).header(header::AUTHORIZATION, "Bearer alice_bearer").body(Body::empty()).unwrap();
        app.clone().oneshot(request)
    };
    for uri in ["/build/job/binary", "/pgo/profiles/job/merged.profdata"] {
        let r = get(uri).await.unwrap();
        assert_eq!(r.status(), StatusCode::OK, "{uri}");
        assert_eq!(r.headers()[header::CONTENT_LENGTH], SIZE.to_string().as_str(), "{uri}");
        assert_eq!(r.headers()[header::CONTENT_TYPE], "application/octet-stream");
        assert_eq!(r.headers().contains_key("x-sha256"), uri.starts_with("/build"));
        let (mut all, mut largest) = (Vec::new(), 0);
        let mut body = r.into_body().into_data_stream();
        while let Some(piece) = body.next().await {
            let piece = piece.unwrap();
            largest = largest.max(piece.len());
            all.extend_from_slice(&piece);
        }
        assert!(all.len() == SIZE && all.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8), "{uri}: content");
        assert!(largest <= 1 << 20, "{uri}: a piece of {largest} bytes");
    }
    std::fs::remove_file(d.0.join("big")).unwrap();
    for uri in ["/build/job/binary", "/pgo/profiles/job/merged.profdata"] {
        assert_eq!(get(uri).await.unwrap().status(), StatusCode::NOT_FOUND, "{uri}");
    }
}
