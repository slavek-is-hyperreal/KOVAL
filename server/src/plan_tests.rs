//! The cache key of real jobs, and (below) `POST /plan` against them.

use crate::cache::{compute_cache_key, normalize_hardware, CacheKeyInput};
use crate::queue::Job;
use crate::{db, swarog};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// A temporary directory removed on drop.
struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("koval_plan_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A repository with these files, served under a unique `https://` URL.
/// Returns the URL and the commit.
fn remote(root: &Path, files: &[(&str, &str)]) -> (String, String) {
    let repo = root.join(format!("repo-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    for (name, content) in files {
        let p = repo.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "c"]);
    let url = format!("https://plan-test.invalid/{}", uuid::Uuid::new_v4());
    crate::worker::test_remotes::serve(&url, &repo);
    (url, git(&repo, &["rev-parse", "HEAD"]))
}

/// Sandbox configuration with stand-in images: enough for everything that
/// happens before a VM starts (the image identity is their digests).
fn vm_sandbox(root: &Path) -> crate::sandbox::Config {
    for (name, content) in [("kernel", "kernel"), ("rootfs", "rust image"), ("rootfs-c", "c image")] {
        std::fs::write(root.join(name), content).unwrap();
    }
    let root = root.to_path_buf();
    crate::sandbox::Config::from_lookup(move |k| {
        let p = |n: &str| Some(root.join(n).to_string_lossy().into_owned());
        match k {
            "KOVAL_FC_KERNEL" => p("kernel"),
            "KOVAL_FC_ROOTFS" => p("rootfs"),
            "KOVAL_FC_ROOTFS_C" => p("rootfs-c"),
            "KOVAL_FC_JOBS_DIR" => p("jobs"),
            _ => None,
        }
    })
    .unwrap()
}

fn host_sandbox() -> crate::sandbox::Config {
    crate::sandbox::Config::from_lookup(|k| (k == "KOVAL_SANDBOX").then(|| "host-unsafe-dev".to_string())).unwrap()
}

fn sha(s: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(s.as_bytes()))
}

fn image_id(rootfs: &str) -> String {
    format!("firecracker-vm kernel={} rootfs={}", sha("kernel"), sha(rootfs))
}

const HW_FLAGS: &[&str] = &["sse", "sse2", "lm", "pni", "ssse3", "sse4_1", "sse4_2", "popcnt", "avx"];
const TARGET_FEATURE: &str = "target-feature=+sse3,+ssse3,+sse4.1,+sse4.2,+popcnt,+avx";

fn hardware() -> schema::HardwareProfile {
    let mut h = schema::HardwareProfile::default();
    h.cpu.flags = HW_FLAGS.iter().map(|s| s.to_string()).collect();
    h.cpu.core_count = 4;
    h.memory.total_bytes = 8 << 30;
    h.memory.available_bytes = 1 << 30;
    h
}

fn job(project: &str) -> Job {
    Job {
        id: uuid::Uuid::new_v4().to_string(),
        token_id: 1,
        project: project.to_string(),
        git_ref: "main".to_string(),
        hardware: hardware(),
        binary: None,
        package: None,
        target: None,
        job_type: "standard".to_string(),
        pgo_source_job_id: None,
        cmake_args: None,
    }
}

/// Puts a finished job with an artifact into the cache under `key`.
fn seed_cache(conn: &Connection, root: &Path, key: &str) {
    let id = uuid::Uuid::new_v4().to_string();
    let path = root.join(format!("{id}.tar.gz"));
    std::fs::write(&path, "cached").unwrap();
    db::insert_job(conn, &id, 1, "p", "main", &Default::default(), "t", "standard", None).unwrap();
    db::update_job_status(conn, &id, "done", None, None, None).unwrap();
    db::insert_artifact(conn, &id, &path.to_string_lossy(), 6, &sha("cached")).unwrap();
    db::insert_cache_entry(conn, key, &id, "t").unwrap();
}

/// Runs a real job; it ends `done` without building only if the key it
/// computes is the seeded one (otherwise it goes on to a build that cannot
/// succeed here, or builds for real).
fn assert_job_uses_key(root: &Path, sandbox: crate::sandbox::Config, job: Job, key: &str) {
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    let artifacts = root.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    {
        let c = conn.lock().unwrap();
        db::insert_token(&c, "h", "t", "t").unwrap();
        seed_cache(&c, root, key);
        db::insert_job(&c, &job.id, 1, &job.project, &job.git_ref, &job.hardware, "t", &job.job_type, None).unwrap();
    }
    let id = job.id.clone();
    crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(sandbox)).unwrap();
    let c = conn.lock().unwrap();
    let s = db::get_job_status(&c, &id).unwrap().unwrap();
    assert_eq!(s.status, "done", "{:?}", s.error_msg);
    let (path, _, digest) = db::get_artifact(&c, &id).unwrap().unwrap();
    assert_eq!((std::fs::read_to_string(path).unwrap(), digest), ("cached".to_string(), sha("cached")), "not the cached artifact");
}

const RUST_MANIFEST: &str = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nsimd = []\n\n[workspace]\n";
const RUST_KOVAL: &str = "[[rules]]\ncpu_flags = [\"avx\"]\nrustflags = [\"-C\", \"opt-level=3\"]\nfeatures = [\"simd\"]\nenv = { FOO = \"1\", PATH = \"/x\" }\n";

/// The hand-written key of the Rust fixture: every input spelled out.
fn rust_key(url: &str, commit: &str, tool_versions: &str, in_vm: bool) -> String {
    let rustflags = format!("-C {TARGET_FEATURE} -C opt-level=3");
    let policy = swarog::parse_policy_or("", swarog::default_enable(false)).unwrap();
    let swarog = if in_vm { swarog::plan(policy, &hardware(), None, &Default::default(), None).cache_string() } else { String::new() };
    compute_cache_key(&CacheKeyInput {
        backend: "rust",
        tool_versions,
        job_type: "standard",
        pgo_profile_sha256: None,
        project: url,
        resolved_commit: commit,
        rustflags: &rustflags,
        features: vec!["simd"],
        env: BTreeMap::from([("FOO", "1")]),
        hardware: normalize_hardware(&hardware()),
        target: None,
        binary: None,
        package: None,
        swarog: &swarog,
        cmake_args: vec![],
        submodules: "",
        time_travel: "",
        swarog_ext: "",
    })
}

fn rust_remote(root: &Path) -> (String, String) {
    remote(root, &[("Cargo.toml", RUST_MANIFEST), ("src/main.rs", "fn main() {}\n"), ("koval.toml", RUST_KOVAL)])
}

#[test]
fn real_rust_job_in_vm_mode_uses_this_key() {
    let d = Dir::new();
    let (url, commit) = rust_remote(&d.0);
    let key = rust_key(&url, &commit, &image_id("rust image"), true);
    assert_job_uses_key(&d.0, vm_sandbox(&d.0), job(&url), &key);
}

#[test]
fn real_rust_job_on_the_host_uses_this_key() {
    let d = Dir::new();
    let (url, commit) = rust_remote(&d.0);
    let tools: String = ["rustc", "cargo"]
        .iter()
        .map(|t| format!("{t}={}\n", String::from_utf8_lossy(&Command::new(t).arg("-vV").current_dir(&d.0).output().unwrap().stdout).trim()))
        .collect();
    let key = rust_key(&url, &commit, &tools, false);
    assert_job_uses_key(&d.0, host_sandbox(), job(&url), &key);
}

#[test]
fn real_c_job_in_vm_mode_uses_this_key() {
    let d = Dir::new();
    let (url, commit) = remote(&d.0, &[("Makefile", "all:\n"), ("koval.toml", "[[rules]]\ncpu_flags = [\"avx\"]\ncflags = [\"-O3\"]\nldflags = [\"-s\"]\n")]);
    let mut c = crate::backend::c::CFlags::default();
    c.cflags = crate::backend::c::c_feature_flags(&["sse3", "ssse3", "sse4.1", "sse4.2", "popcnt", "avx"]);
    c.cflags.push("-O3".to_string());
    c.ldflags.push("-s".to_string());
    let rules = format!("{};guest={}", c.cache_string(), crate::sandbox::guest_c_script_sha256());
    let policy = swarog::parse_policy_or("", swarog::default_enable(true)).unwrap();
    let plan = swarog::plan(policy, &hardware(), None, &Default::default(), None).cache_string();
    let key = compute_cache_key(&CacheKeyInput {
        backend: "c",
        tool_versions: &image_id("c image"),
        job_type: "standard",
        pgo_profile_sha256: None,
        project: &url,
        resolved_commit: &commit,
        rustflags: &rules,
        features: vec![],
        env: BTreeMap::new(),
        hardware: normalize_hardware(&hardware()),
        target: None,
        binary: None,
        package: None,
        swarog: &plan,
        cmake_args: vec![],
        submodules: "",
        time_travel: "",
        swarog_ext: "",
    });
    assert_job_uses_key(&d.0, vm_sandbox(&d.0), job(&url), &key);
}
