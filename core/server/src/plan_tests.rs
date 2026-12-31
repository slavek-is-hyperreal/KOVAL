//! The cache key of real jobs, and (below) `POST /plan` against them.

use crate::cache::{cache_key_for, normalize_hardware, CacheKeyInput};
use crate::queue::Job;
use crate::{db, swarog};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// A temporary directory removed on drop.
pub(crate) struct Dir(pub(crate) PathBuf);
impl Dir {
    pub(crate) fn new() -> Self {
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
pub(crate) fn remote(root: &Path, files: &[(&str, &str)]) -> (String, String) {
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
pub(crate) fn vm_sandbox(root: &Path) -> crate::sandbox::Config {
    for (name, content) in [("kernel", "kernel"), ("rootfs", "rust image"), ("rootfs-c", "c image"), ("koval-jail", "jail helper")] {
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
            "KOVAL_JAIL_HELPER" => p("koval-jail"),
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

/// Profiles that name nothing above x86-64: the basic flags, the word
/// `koval pgo instrument` sent up to December 2026, nothing at all.
const BASIC_PROFILES: &[&[&str]] = &[&["fpu", "sse", "sse2", "lm"], &["native"], &[]];

#[test]
fn a_profile_with_nothing_above_x86_64_is_scanned() {
    for flags in BASIC_PROFILES {
        let jobs = runs_on(flags, "standard", "", &[Launch::Dirty], 1);
        let (status, error, meta, _) = &jobs[0];
        assert_eq!(status.as_str(), "failed", "{flags:?}: {meta}");
        assert!(error.starts_with("KV-B0002") && error.contains("avx2"), "{flags:?}: {error}");
        let jobs = runs_on(flags, "standard", "[swarog]\nenable = \"scan\"\n", &[Launch::Dirty], 1);
        let (status, error, meta, _) = &jobs[0];
        assert_eq!(status.as_str(), "done", "{flags:?}: {error}");
        assert!(meta["swarog"]["warnings"].to_string().contains("cannot execute"), "{flags:?}: {meta}");
        let jobs = runs_on(flags, "standard", "", &[Launch::Clean], 1);
        let (status, error, meta, _) = &jobs[0];
        assert_eq!(status.as_str(), "done", "{flags:?}: {error}");
        assert!(meta["swarog"]["scan"][0]["instructions"].as_u64().unwrap() > 0, "{flags:?}: {meta}");
        assert!(meta.get("isa_scan").is_none(), "{flags:?}: {meta}");
    }
}

#[test]
fn a_job_that_checked_nothing_says_so() {
    for (toml, launch, why) in [
        ("[swarog]\nenable = false\n", Launch::Dirty, "enable = false"),
        ("", Launch::Script, "no x86 program or library"),
    ] {
        let jobs = runs_on(HW_FLAGS, "standard", toml, &[launch], 2);
        for (status, error, meta, _) in &jobs {
            assert_eq!(status.as_str(), "done", "{error}");
            assert_eq!(meta["isa_scan"]["status"], "not_run", "{toml:?}: {meta}");
            assert!(meta["isa_scan"]["reason"].as_str().unwrap().contains(why), "{toml:?}: {meta}");
        }
    }
}

/// Only what is returned counts: the scan of a left-out library checks nothing.
#[test]
fn a_left_out_library_is_not_a_check() {
    let jobs = runs_on(HW_FLAGS, "standard", "", &[Launch::ScriptAndLibrary, Launch::Fails], 1);
    let (status, error, meta, _) = &jobs[0];
    assert_eq!(status.as_str(), "done", "{error}");
    assert_eq!(meta["swarog"]["left_out"][0]["file"], "libx.a", "{meta}");
    assert!(meta["isa_scan"]["reason"].as_str().unwrap_or("").contains("left out"), "{meta}");
}

/// ARM flags in the profile of a job for x86: the program is scanned against the x86 baseline,
/// and ARM's `aes` permits nothing.
#[test]
fn an_arm_profile_does_not_switch_the_scan_off() {
    let jobs = runs_on(&["asimd", "aes"], "standard", "", &[Launch::Dirty], 1);
    let (status, error, meta, _) = &jobs[0];
    assert_eq!(status.as_str(), "failed", "{meta}");
    assert!(error.starts_with("KV-B0002"), "{error}");
}

/// The plain build has AVX2: a basic profile gets the same rebuild with SWARog as any other.
#[test]
fn a_profile_with_nothing_above_x86_64_is_rebuilt() {
    use Launch::{Clean, Dirty};
    for flags in BASIC_PROFILES {
        let jobs = runs_on(flags, "standard", "", &[Dirty, Clean], 1);
        let (status, error, meta, launches) = &jobs[0];
        assert_eq!((status.as_str(), *launches), ("done", 2), "{flags:?}: {error}");
        assert_eq!(meta["swarog"]["applied"], true, "{flags:?}: {meta}");
        let jobs = runs_on(flags, "standard", "", &[Dirty, Dirty], 1);
        let (status, error, _, launches) = &jobs[0];
        assert_eq!((status.as_str(), *launches), ("failed", 2), "{flags:?}");
        assert!(error.starts_with("KV-B0002") && error.contains("the SWARog build still has"), "{flags:?}: {error}");
    }
}

/// A basic profile (older `koval pgo instrument`): no rebuild for PGO, so it fails.
#[test]
fn a_pgo_job_for_a_basic_profile_is_scanned() {
    let jobs = runs_on(&["native"], "pgo_instrument", "", &[Launch::Dirty], 1);
    let (status, error, meta, launches) = &jobs[0];
    assert_eq!((status.as_str(), *launches), ("failed", 1), "{meta}");
    assert!(error.starts_with("KV-B0002") && error.contains("PGO jobs are not rebuilt"), "{error}");
}

/// Without a VM nothing is scanned, and the job says so.
#[test]
fn a_job_without_a_vm_says_that_nothing_was_checked() {
    let root = Dir::new();
    let manifest = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let lock = "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    let (url, _) = remote(&root.0, &[("Cargo.toml", manifest), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n")]);
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    db::insert_token(&conn.lock().unwrap(), "h", "t", "t").unwrap();
    let artifacts = root.0.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    let job = job(&url);
    let id = job.id.clone();
    db::insert_job(&conn.lock().unwrap(), &id, 1, &job.project, &job.git_ref, &job.hardware, "t", &job.job_type, None).unwrap();
    crate::worker::process_job_with(&conn, job, &artifacts, || Ok(host_sandbox())).unwrap();
    let c = conn.lock().unwrap();
    let status = db::get_job_status(&c, &id).unwrap().unwrap();
    assert_eq!(status.status, "done", "{:?}", status.error_msg);
    let meta: serde_json::Value = serde_json::from_str(&db::get_job_build_metadata(&c, &id).unwrap().unwrap_or("{}".into())).unwrap();
    assert_eq!(meta["isa_scan"]["status"], "not_run", "{meta}");
    assert!(meta["isa_scan"]["reason"].as_str().unwrap().contains("without the Firecracker sandbox"), "{meta}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_shows_the_scan_of_a_basic_profile() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[("Makefile", "all:\n")]);
    for flags in BASIC_PROFILES {
        let mut body = request(&url);
        body["hardware"]["cpu"]["flags"] = json!(flags);
        let plan = plan_of(&s, &body).await;
        assert_eq!(plan.swarog.isa_scan, "after_build", "{flags:?}: {}", plan.swarog.reason);
    }
}

fn image_id(rootfs: &str) -> String {
    format!("firecracker-vm kernel={} rootfs={}", sha("kernel"), sha(rootfs))
}

/// Who builds, hand-written: the server and the files outside it that take
/// part in the build (`buildid::identity`).
fn builder(backend: &str, in_vm: bool) -> String {
    let mut id = "server=test-server".to_string();
    if in_vm {
        id.push_str(&format!(" jail={} conf=none", sha("jail helper")));
        if backend == "rust" {
            id.push_str(" cargo=test-cargo");
        }
    }
    id
}

const HW_FLAGS: &[&str] = &["sse", "sse2", "lm", "pni", "ssse3", "sse4_1", "sse4_2", "popcnt", "avx"];
const TARGET_FEATURE: &str = "target-feature=+sse3,+ssse3,+sse4.1,+sse4.2,+popcnt,+avx";

fn hardware() -> schema::HardwareProfile {
    let mut h = schema::HardwareProfile::default();
    h.cpu.flags = HW_FLAGS.iter().map(|s| s.to_string()).collect();
    h.cpu.core_count = 4;
    h.cpu.cache_line_size = Some(64);
    h.memory.total_bytes = 8 << 30;
    h.memory.available_bytes = 1 << 30;
    h
}

pub(crate) fn job(project: &str) -> Job {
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
        options: Default::default(),
    }
}

/// Puts a finished job with an artifact into the cache under `key`.
pub(crate) fn seed_cache(conn: &Connection, root: &Path, key: &str) {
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
    let recorded: Option<String> = c.query_row("SELECT resolved_commit FROM jobs WHERE id = ?1", [&id], |r| r.get(0)).unwrap();
    assert_eq!(recorded.map(|r| r.len()), Some(40), "the worker did not record the commit");
    let (path, _, digest) = db::get_artifact(&c, &id).unwrap().unwrap();
    assert_eq!((std::fs::read_to_string(path).unwrap(), digest), ("cached".to_string(), sha("cached")), "not the cached artifact");
}

/// The worker holds the server's only connection behind a mutex: a write that
/// fails must end the job and leave the mutex free.
#[test]
fn a_commit_that_cannot_be_recorded_fails_the_job() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    let job = job(&url);
    {
        let c = conn.lock().unwrap();
        db::insert_token(&c, "h", "t", "t").unwrap();
        db::insert_job(&c, &job.id, 1, &job.project, &job.git_ref, &job.hardware, "t", &job.job_type, None).unwrap();
        c.execute_batch("CREATE TRIGGER t BEFORE UPDATE OF resolved_commit ON jobs BEGIN SELECT RAISE(ABORT, 'x'); END;").unwrap();
    }
    let (id, sandbox, artifacts) = (job.id.clone(), host_sandbox(), d.0.join("artifacts"));
    let (done, finished) = std::sync::mpsc::channel();
    let worker_conn = conn.clone();
    std::thread::spawn(move || {
        crate::worker::process_job_with(&worker_conn, job, &artifacts, move || Ok(sandbox)).unwrap();
        done.send(()).ok();
    });
    finished.recv_timeout(Duration::from_secs(60)).expect("the worker hangs");
    let status = db::get_job_status(&conn.lock().unwrap(), &id).unwrap().unwrap();
    assert_eq!(status.status, "failed", "{:?}", status.error_msg);
    assert!(status.error_msg.unwrap().contains("cannot record the commit"));
}

const RUST_MANIFEST: &str = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nsimd = []\n\n[workspace]\n";
const RUST_KOVAL: &str = "[[rules]]\ncpu_flags = [\"avx\"]\nrustflags = [\"-C\", \"opt-level=3\"]\nfeatures = [\"simd\"]\nenv = { FOO = \"1\", PATH = \"/x\" }\n";

/// The hand-written key of the Rust fixture: every input spelled out.
fn rust_key(url: &str, commit: &str, tool_versions: &str, in_vm: bool) -> String {
    rust_key_for(url, commit, tool_versions, in_vm, None, "")
}

fn rust_key_for(url: &str, commit: &str, tool_versions: &str, in_vm: bool, package: Option<&str>, options: &str) -> String {
    let rustflags = format!("-C {TARGET_FEATURE} -C opt-level=3");
    let policy = swarog::parse_policy_or("", swarog::default_enable(false)).unwrap();
    let swarog = if in_vm { swarog::plan(policy, &hardware(), None, &Default::default(), None).cache_string() } else { String::new() };
    cache_key_for(&builder("rust", in_vm), &CacheKeyInput {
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
        package,
        swarog: &swarog,
        cmake_args: vec![],
        submodules: "",
        time_travel: "",
        swarog_ext: "",
        options,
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

/// cargo takes the flags of KOVAL or those of the project's own configuration.
/// Which of them, the plan says, and nothing changes for the build.
#[tokio::test]
async fn the_plan_says_whose_compiler_flags_cargo_uses() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let of = async |config: &str, koval: &str| {
        let root = d.0.join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&root).unwrap();
        let (url, _) = remote(&root, &[("Cargo.toml", RUST_MANIFEST), ("src/main.rs", "fn main() {}\n"), ("koval.toml", koval), (".cargo/config.toml", config)]);
        plan_of(&s, &request(&url)).await
    };
    let flags = "[target.x86_64-unknown-linux-gnu]\nrustflags = [\"--cfg\", \"fast\"]\n";
    let warned = |p: &BuildPlan| p.warnings.iter().filter(|w| w.contains(".cargo/config.toml")).cloned().collect::<Vec<_>>();
    let none = of(flags, "[defaults]\nhardware = false\n").await;
    assert!(joined(&none, "rustflags").is_empty() && warned(&none)[0].contains("cargo uses the rustflags of the project's"), "{:?}", none.warnings);
    assert!(warned(&of(flags, "").await)[0].contains("have no effect"));
    assert!(warned(&of("[build]\njobs = 1\n", "").await).is_empty());
}

/// A job for `HEAD` takes the default branch and is cached under its commit.
#[test]
fn a_job_for_head_uses_the_key_of_the_default_branch_commit() {
    let d = Dir::new();
    let (url, commit) = rust_remote(&d.0);
    let repo = PathBuf::from(crate::worker::test_remotes::resolve(&url));
    git(&repo, &["branch", "-m", "dev"]);
    let key = rust_key(&url, &commit, &image_id("rust image"), true);
    let mut j = job(&url);
    j.git_ref = "HEAD".to_string();
    assert_job_uses_key(&d.0, vm_sandbox(&d.0), j, &key);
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
    let key = cache_key_for(&builder("c", true), &CacheKeyInput {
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
        options: "",
    });
    assert_job_uses_key(&d.0, vm_sandbox(&d.0), job(&url), &key);
}

// ---------------------------------------------------------------------------
// POST /plan
// ---------------------------------------------------------------------------

use crate::live::StreamSlots;
use crate::routes::plan::PlanSettings;
use crate::routes::AppState;
use axum::{body::Body, http::header, http::Request, http::StatusCode, Router};
use schema::plan::BuildPlan;
use serde_json::{json, Value};
use std::time::Duration;
use tower::util::ServiceExt;

pub(crate) struct Server {
    pub(crate) app: Router,
    pub(crate) state: AppState,
    /// Base directory of the plan checkouts.
    plans: PathBuf,
    pub(crate) token: i64,
}

pub(crate) fn server(root: &Path, sandbox: Option<crate::sandbox::Config>, timeout: Duration, rate: usize) -> Server {
    let conn = db::init_db(":memory:").unwrap();
    let ts = crate::clock::now_stored();
    let token = crate::auth::store_token(&conn, "alice", "Alice", &ts, false).unwrap();
    crate::auth::store_token(&conn, "bob", "Bob", &ts, false).unwrap();
    let plans = root.join("plans");
    std::fs::create_dir_all(&plans).unwrap();
    let (queue, _rx) = crate::queue::JobQueue::new(5);
    let state = AppState {
        conn: Arc::new(Mutex::new(conn)),
        queue: Arc::new(queue),
        artifacts_dir: root.join("artifacts"),
        rate_limit_limit: rate,
        auth: Default::default(),
        streams: Default::default(),
        plans: Arc::new(PlanSettings { slots: Arc::new(StreamSlots::new(1, 2)), timeout, dir: plans.clone(), sandbox }),
    };
    let app = crate::router(state.clone());
    Server { app, state, plans, token }
}

pub(crate) fn vm_server(root: &Path) -> Server {
    server(root, Some(vm_sandbox(root)), Duration::from_secs(60), 100)
}

pub(crate) fn request(project: &str) -> Value {
    json!({ "project": project, "git_ref": "main", "hardware": hardware() })
}

fn http(bearer: Option<&str>, body: String) -> Request<Body> {
    let mut r = Request::builder().method("POST").uri("/plan").header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = bearer {
        r = r.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    r.body(Body::from(body)).unwrap()
}

pub(crate) async fn send(s: &Server, bearer: Option<&str>, body: String) -> (StatusCode, Value) {
    let r = s.app.clone().oneshot(http(bearer, body)).await.unwrap();
    let status = r.status();
    let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn with_fields(url: &str, fields: Value) -> Value {
    let mut r = request(url);
    for (k, v) in fields.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

/// The `(value, source)` of every flag of a kind.
fn of_kind(plan: &BuildPlan, kind: &str) -> Vec<(String, String)> {
    plan.flags.iter().filter(|f| f.kind == kind).map(|f| (f.value.clone(), f.source.clone())).collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

#[tokio::test]
async fn the_plan_shows_the_options_of_the_request_and_their_source() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[("Makefile", "all:\n"), ("koval.toml", "[c]\nmake_args = [\"V=1\"]\n")]);
    let bare = plan_of(&s, &request(&url)).await;
    let options = json!({
        "make_args": ["libs"],
        "binaries": ["a", "b"],
        "submodules": false,
        "swarog": { "enable": "auto", "allow": ["fma-unfused"] },
    });
    let plan = plan_of(&s, &with_fields(&url, options)).await;
    assert_eq!(of_kind(&plan, "make_arg"), [pair("V=1", "koval.toml [c] make_args"), pair("libs", "build request (make_args)")]);
    assert_eq!(of_kind(&plan, "binary"), [pair("a", "build request (binaries)"), pair("b", "build request (binaries)")]);
    let requested = of_kind(&plan, "request");
    assert!(requested.iter().any(|(v, _)| v == "submodules=false"), "{requested:?}");
    assert!(requested.iter().any(|(v, _)| v.starts_with("swarog=") && v.contains("fma-unfused")), "{requested:?}");
    assert_eq!(plan.swarog.allow, ["fma-unfused"]);
    assert_ne!(plan.cache.key, bare.cache.key);
    // Each option that changes the build changes the key on its own.
    let mut keys = vec![bare.cache.key.clone()];
    for one in [json!({ "make_args": ["libs"] }), json!({ "binaries": ["a"] }), json!({ "swarog": { "allow": ["fma-unfused"] } })] {
        let key = plan_of(&s, &with_fields(&url, one.clone())).await.cache.key;
        assert!(!keys.contains(&key), "{one}");
        keys.push(key);
    }

    let (url, _) = remote(&d.0, &[("configure", "#!/bin/sh\n")]);
    let plan = plan_of(&s, &with_fields(&url, json!({ "configure_args": ["--enable-avx", "auto"] }))).await;
    assert_eq!(
        of_kind(&plan, "configure_arg"),
        [pair("--enable-avx", "build request (configure_args)"), pair("auto", "build request (configure_args)")]
    );
}

#[tokio::test]
async fn the_plan_refuses_an_unknown_key_of_the_c_table() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[("Makefile", "all:\n"), ("koval.toml", "[c]\nmake_arg = [\"V=1\"]\n")]);
    let (status, v) = send(&s, Some("alice"), request(&url).to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let message = v["message"].as_str().unwrap();
    assert!(message.starts_with("koval.toml [c]: unknown key \"make_arg\"; the nearest known key is \"make_args\""), "{v}");
    assert_eq!(left_behind(&s), 0);
}

/// A Rust project whose `koval.toml` adds `[c] cmake_args` to the usual rules.
fn rust_remote_with_cmake_args(root: &Path) -> (String, String) {
    let toml = format!("{RUST_KOVAL}\n[c]\ncmake_args = [\"-DA=1\"]\n");
    remote(root, &[("Cargo.toml", RUST_MANIFEST), ("src/main.rs", "fn main() {}\n"), ("koval.toml", &toml)])
}

#[tokio::test]
async fn the_plan_refuses_cmake_args_in_the_file_of_a_rust_project() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = rust_remote_with_cmake_args(&d.0);
    let (status, v) = send(&s, Some("alice"), request(&url).to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("cmake_args are only supported for C/C++"), "{v}");
    assert_eq!(left_behind(&s), 0);
}

/// The job itself, not only the plan: the cache holds what it would have been served.
#[test]
fn a_rust_job_with_cmake_args_in_its_file_fails() {
    let d = Dir::new();
    let (url, commit) = rust_remote_with_cmake_args(&d.0);
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    let artifacts = d.0.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    let job = job(&url);
    {
        let c = conn.lock().unwrap();
        db::insert_token(&c, "h", "t", "t").unwrap();
        seed_cache(&c, &d.0, &rust_key(&url, &commit, &image_id("rust image"), true));
        db::insert_job(&c, &job.id, 1, &job.project, &job.git_ref, &job.hardware, "t", &job.job_type, None).unwrap();
    }
    let (id, sandbox) = (job.id.clone(), vm_sandbox(&d.0));
    crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(sandbox)).unwrap();
    let s = db::get_job_status(&conn.lock().unwrap(), &id).unwrap().unwrap();
    assert_eq!(s.status, "failed", "{:?}", s.error_msg);
    assert!(s.error_msg.as_deref().unwrap_or_default().contains("cmake_args are only supported for C/C++"), "{:?}", s.error_msg);
}

#[tokio::test]
async fn the_request_chooses_submodules_over_koval_toml() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    // A submodule with a refused URL: the plan fails exactly when it is fetched.
    for (toml, request_says, fetched) in [
        ("", None, false),
        ("", Some(true), true),
        ("[source]\nsubmodules = true\n", None, true),
        ("[source]\nsubmodules = true\n", Some(false), false),
    ] {
        let (url, commit) = remote(
            &d.0,
            &[("Makefile", "all:\n"), ("koval.toml", toml), (".gitmodules", "[submodule \"x\"]\n\tpath = x\n\turl = http://example.invalid/x\n")],
        );
        let repo = PathBuf::from(crate::worker::test_remotes::resolve(&url).trim_start_matches("file://"));
        git(&repo, &["update-index", "--add", "--cacheinfo", &format!("160000,{commit},x")]);
        git(&repo, &["commit", "-q", "-m", "submodule"]);
        let mut body = request(&url);
        if let Some(v) = request_says {
            body["submodules"] = json!(v);
        }
        let (status, answer) = send(&s, Some("alice"), body.to_string()).await;
        assert_eq!(status != StatusCode::OK, fetched, "{toml:?} {request_says:?}: {answer}");
        if fetched {
            assert!(answer["message"].as_str().unwrap().starts_with("KV-B0005"), "{answer}");
        }
    }
}

/// `source_dir` of the request or of `[c]`: where the project is looked for.
#[tokio::test]
async fn the_plan_looks_for_the_project_in_the_source_dir() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let cmake = "project(t C)\n";
    let files = [("code/CMakeLists.txt", cmake), ("other/dir/Makefile", "all:\n"), ("rust/Cargo.toml", RUST_MANIFEST), ("rust/src/main.rs", "fn main() {}\n"), ("README", "x")];
    let (bare, _) = remote(&d.0, &files);
    let (url, _) = remote(&d.0, &[&files[..], &[("koval.toml", "[c]\nsource_dir = \"code\"\n\n[[rules]]\ncflags = [\"-DROOT_FILE\"]\n")]].concat());

    let asked = plan_of(&s, &with_fields(&bare, json!({ "source_dir": "code" }))).await;
    assert_eq!(asked.build_system, "cmake");
    assert_eq!(of_kind(&asked, "source_dir"), [pair("code", "build request (source_dir)")]);
    let file = plan_of(&s, &request(&url)).await;
    assert_eq!(file.build_system, "cmake");
    assert_eq!(of_kind(&file, "source_dir"), [pair("code", "koval.toml [c] source_dir")]);
    // `koval.toml` stays the one of the repository's root.
    assert!(joined(&file, "cflags").contains("-DROOT_FILE"), "{:?}", file.flags);
    // The request wins, and another directory is another key.
    let other = plan_of(&s, &with_fields(&url, json!({ "source_dir": "other/dir" }))).await;
    assert_eq!(other.build_system, "make");
    assert_ne!(other.cache.key.unwrap(), file.cache.key.unwrap());

    for (dir, want) in [("missing", "missing"), ("README", "README"), ("rust", "C/C++")] {
        let (status, v) = send(&s, Some("alice"), with_fields(&bare, json!({ "source_dir": dir })).to_string()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{dir}: {v}");
        let message = v["message"].as_str().unwrap();
        assert!(message.contains("source_dir") && message.contains(want), "{dir}: {v}");
    }
    // A directory without a project says where it looked.
    let (status, v) = send(&s, Some("alice"), with_fields(&bare, json!({ "source_dir": "other" })).to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["message"].as_str().unwrap().starts_with("source_dir \"other\": No supported project"), "{v}");
    assert_eq!(left_behind(&s), 0);
}

/// Two directories with the same build system: only the key tells them apart.
#[tokio::test]
async fn the_source_dir_is_part_of_the_cache_key() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[("Makefile", "all:\n"), ("a/Makefile", "all:\n"), ("b/Makefile", "all:\n")]);
    let mut keys = Vec::new();
    for fields in [json!({}), json!({ "source_dir": "a" }), json!({ "source_dir": "b" })] {
        let key = plan_of(&s, &with_fields(&url, fields.clone())).await.cache.key.unwrap();
        assert!(!keys.contains(&key), "{fields}");
        keys.push(key);
    }
}

/// No link on the way, neither out of the checkout nor inside it.
#[tokio::test]
async fn a_source_dir_through_a_link_is_refused() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let outside = d.0.join("outside");
    std::fs::create_dir_all(outside.join("sub")).unwrap();
    std::fs::write(outside.join("sub/Makefile"), "all:\n").unwrap();
    std::fs::write(outside.join("Makefile"), "all:\n").unwrap();
    let (url, _) = remote(&d.0, &[("code/Makefile", "all:\n")]);
    let repo = PathBuf::from(crate::worker::test_remotes::resolve(&url).trim_start_matches("file://"));
    std::os::unix::fs::symlink(&outside, repo.join("out")).unwrap();
    std::os::unix::fs::symlink("code", repo.join("in")).unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "links"]);
    for dir in ["out", "out/sub", "in"] {
        let (status, v) = send(&s, Some("alice"), with_fields(&url, json!({ "source_dir": dir })).to_string()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{dir}: {v}");
        assert!(v["message"].as_str().unwrap().contains("symbolic link"), "{dir}: {v}");
    }
}

async fn plan_of(s: &Server, request: &Value) -> BuildPlan {
    let (status, body) = send(s, Some("alice"), request.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    serde_json::from_value(body).unwrap()
}

fn left_behind(s: &Server) -> usize {
    std::fs::read_dir(&s.plans).unwrap().count()
}

fn rows(s: &Server) -> Vec<i64> {
    let c = s.state.conn.lock().unwrap();
    ["jobs", "user_cache", "artifacts", "transparency_log", "webhooks"]
        .iter()
        .map(|t| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap())
        .collect()
}

fn joined(plan: &BuildPlan, kind: &str) -> String {
    plan.flags.iter().filter(|f| f.kind == kind).map(|f| f.value.as_str()).collect::<Vec<_>>().join(" ")
}

/// The plan's key is the key a real job computes: seed it, and the job ends
/// `done` with the seeded artifact; the next plan reports the hit.
async fn assert_key_is_the_jobs(root: &Path, s: &Server, sandbox: crate::sandbox::Config, url: &str) -> BuildPlan {
    let plan = plan_of(s, &request(url)).await;
    assert_eq!(plan.cache.status, "miss");
    let key = plan.cache.key.clone().expect("key");
    let (dir, u, k) = (root.to_path_buf(), url.to_string(), key.clone());
    tokio::task::spawn_blocking(move || assert_job_uses_key(&dir, sandbox, job(&u), &k)).await.unwrap();
    seed_cache(&s.state.conn.lock().unwrap(), root, &key);
    let again = plan_of(s, &request(url)).await;
    assert_eq!((again.cache.status.as_str(), again.cache.key.as_deref()), ("hit", Some(key.as_str())));
    assert_eq!(left_behind(s), 0);
    plan
}

/// The jail helper is not part of the executable and starts the VM with its own
/// copy of the boot arguments: another helper, another key.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_jail_helper_changes_the_key() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let s = vm_server(&d.0);
    let before = plan_of(&s, &request(&url)).await.cache.key.expect("a key");
    assert_eq!(plan_of(&s, &request(&url)).await.cache.key.as_deref(), Some(before.as_str()), "nothing changed");
    std::fs::write(d.0.join("koval-jail"), "the helper after an update").unwrap();
    assert_ne!(plan_of(&s, &request(&url)).await.cache.key.as_deref(), Some(before.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_of_a_rust_project_in_the_vm() {
    let d = Dir::new();
    let (url, commit) = rust_remote(&d.0);
    let s = vm_server(&d.0);
    let before = rows(&s);
    let first = plan_of(&s, &request(&url)).await;
    assert_eq!(rows(&s), before, "a plan writes nothing");
    let (root, sandbox) = (d.0.clone(), vm_sandbox(&d.0));
    let key = first.cache.key.clone().unwrap();
    assert_eq!(key, rust_key(&url, &commit, &image_id("rust image"), true));
    let u = url.clone();
    tokio::task::spawn_blocking(move || assert_job_uses_key(&root, sandbox, job(&u), &key)).await.unwrap();

    assert_eq!((first.schema, first.kind.as_str()), (1, "build_plan"));
    assert_eq!(first.commit, commit);
    assert_eq!((first.backend.as_str(), first.sandbox.as_str()), ("rust", "firecracker"));
    assert_eq!(first.image.as_ref().unwrap().rootfs, sha("rust image"));
    assert_eq!(first.toolchain, None);
    assert_eq!(joined(&first, "rustflags"), format!("-C {TARGET_FEATURE} -C opt-level=3"));
    assert!(first.flags[0].source.starts_with("default hardware rules"), "{:?}", first.flags[0]);
    assert_eq!(first.flags[1].source, "koval.toml [[rules]] #1 (cpu_flags=[\"avx\"])");
    assert_eq!(joined(&first, "feature"), "simd");
    assert_eq!(joined(&first, "env"), "FOO=1");
    assert!(first.warnings.iter().any(|w| w.contains("PATH is blocked")), "{:?}", first.warnings);
    assert_eq!(first.cache.status, "miss");

    seed_cache(&s.state.conn.lock().unwrap(), &d.0, first.cache.key.as_deref().unwrap());
    assert_eq!(plan_of(&s, &request(&url)).await.cache.status, "hit");
    // another user has an own cache: the same key, and nothing in it
    let (_, body) = send(&s, Some("bob"), request(&url).to_string()).await;
    assert_eq!(body["cache"]["status"], "miss");
    assert_eq!(body["cache"]["key"].as_str(), first.cache.key.as_deref());
    assert!(!body.to_string().contains("tar.gz") && !body.to_string().contains("job_id"));
    // another profile is another key
    let mut other = request(&url);
    other["hardware"]["cpu"]["core_count"] = json!(64);
    let other = plan_of(&s, &other).await;
    assert_eq!(other.cache.status, "miss");
    assert_ne!(other.cache.key, first.cache.key);
    // instrumented builds are never cached
    let mut pgo = request(&url);
    pgo["pgo_phase"] = json!("instrument");
    let pgo = plan_of(&s, &pgo).await;
    assert_eq!((pgo.job_type.as_str(), pgo.cache.status.as_str()), ("pgo_instrument", "not_cacheable"));
    assert!(joined(&pgo, "rustflags").ends_with("(the directory is chosen per job)"));
    assert!(!serde_json::to_string(&pgo).unwrap().contains(d.0.to_str().unwrap()), "no host paths");
    assert_eq!(left_behind(&s), 0);
}

#[test]
fn plan_of_a_rust_project_on_the_host_has_the_jobs_key() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let s = server(&d.0, Some(host_sandbox()), Duration::from_secs(60), 100);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let plan = rt.block_on(plan_of(&s, &request(&url)));
    assert_eq!((plan.sandbox.as_str(), plan.image.clone()), ("host-unsafe-dev", None));
    assert!(plan.toolchain.as_deref().unwrap().starts_with("rustc="));
    assert_eq!(plan.swarog.applied, "no");
    assert_job_uses_key(&d.0, host_sandbox(), job(&url), plan.cache.key.as_deref().unwrap());
}

/// Replaces the stored archive of a job by `mark`, so that a later job shows
/// whose archive it was given: `mark` again, or what it built itself.
fn mark_artifact(conn: &Connection, job: &str, mark: &str) {
    let (path, _, _) = db::get_artifact(conn, job).unwrap().unwrap();
    std::fs::write(&path, mark).unwrap();
    conn.execute("UPDATE artifacts SET sha256 = ?1 WHERE job_id = ?2", [sha(mark).as_str(), job]).unwrap();
}

/// Two users send the same request: each builds once, and each is given the
/// own program the second time, also after the other built in between.
#[test]
fn every_user_has_an_own_cache() {
    let root = Dir::new();
    let manifest = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let lock = "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    let (url, _) = remote(&root.0, &[("Cargo.toml", manifest), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n")]);
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    let users = ["alice", "bob"].map(|n| db::insert_token(&conn.lock().unwrap(), n, n, "t").unwrap());
    let artifacts = root.0.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    // Runs a job of `user`; returns its id and the content of its archive.
    let run = |user: i64| {
        let job = Job { token_id: user, ..job(&url) };
        let id = job.id.clone();
        db::insert_job(&conn.lock().unwrap(), &id, user, &job.project, &job.git_ref, &job.hardware, "t", &job.job_type, None).unwrap();
        crate::worker::process_job_with(&conn, job, &artifacts, || Ok(host_sandbox())).unwrap();
        let c = conn.lock().unwrap();
        let status = db::get_job_status(&c, &id).unwrap().unwrap();
        assert_eq!(status.status, "done", "{:?}", status.error_msg);
        let (path, _, _) = db::get_artifact(&c, &id).unwrap().unwrap();
        (id, std::fs::read(path).unwrap())
    };

    let (first_of_alice, _) = run(users[0]);
    mark_artifact(&conn.lock().unwrap(), &first_of_alice, "of alice");
    let (first_of_bob, got) = run(users[1]);
    assert_ne!(got, b"of alice", "bob was given the program alice built");
    mark_artifact(&conn.lock().unwrap(), &first_of_bob, "of bob");
    assert_eq!(run(users[0]).1, b"of alice", "alice's second job");
    assert_eq!(run(users[1]).1, b"of bob", "bob's second job");
}

/// `POST /plan` answers from the caller's own cache: what somebody else built
/// changes nothing in the answer, and a revoked user gets none.
#[tokio::test(flavor = "multi_thread")]
async fn plan_tells_a_user_only_about_the_own_cache() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let s = vm_server(&d.0);
    let body = request(&url).to_string();
    let (_, before) = send(&s, Some("bob"), body.clone()).await;
    assert_eq!(before["cache"]["status"], "miss", "{before}");
    seed_cache(&s.state.conn.lock().unwrap(), &d.0, before["cache"]["key"].as_str().unwrap());

    assert_eq!(plan_of(&s, &request(&url)).await.cache.status, "hit", "alice built it");
    assert_eq!(send(&s, Some("bob"), body.clone()).await, (StatusCode::OK, before.clone()));

    db::revoke_token(&s.state.conn.lock().unwrap(), s.token).unwrap();
    assert_eq!(send(&s, Some("alice"), body.clone()).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send(&s, Some("bob"), body).await, (StatusCode::OK, before));
}

/// The installer of a 32-bit userland asks for i686-unknown-linux-gnu whatever
/// the language; a Rust project gets the musl target, and a C project keeps it.
#[tokio::test]
async fn the_32_bit_target_of_the_installer_is_musl_for_rust() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let s = vm_server(&d.0);
    let gnu = plan_of(&s, &with_fields(&url, json!({ "target": "i686-unknown-linux-gnu" }))).await;
    assert_eq!(gnu.target.as_deref(), Some("i686-unknown-linux-musl"));
    let musl = plan_of(&s, &with_fields(&url, json!({ "target": "i686-unknown-linux-musl" }))).await;
    assert_eq!(gnu.cache.key, musl.cache.key);
    let c = Dir::new();
    let (url, _) = remote(&c.0, &[("Makefile", "all:\n")]);
    let plan = plan_of(&s, &with_fields(&url, json!({ "target": "i686-unknown-linux-gnu" }))).await;
    assert_eq!(plan.target.as_deref(), Some("i686-unknown-linux-gnu"));
    assert!(of_kind(&plan, "cflags").iter().any(|(v, _)| v == "-march=i686"), "{:?}", plan.flags);
}

const C_KOVAL: &str = "[[rules]]\ncpu_flags = [\"avx\"]\ncflags = [\"-O3\"]\ncxxflags = [\"-fno-rtti\"]\nldflags = [\"-s\"]\nrustflags = [\"-g\"]\n\n[[rules]]\nmin_cores = 64\ncflags = [\"-DNEVER\"]\n\n[cache]\ndefines = true\n\n[swarog]\nenable = \"auto\"\n\n[[swarog.exception]]\nfile = \"a.so\"\nfeatures = [\"lzcnt\"]\nreason = \"r\"\nuntil = \"roadmap item\"\n";

#[test]
fn plan_of_a_c_project_has_the_jobs_key_and_flags() {
    let d = Dir::new();
    let (url, _) = remote(&d.0, &[("Makefile", "all:\n\t$(error a plan must not run make)\n"), ("koval.toml", C_KOVAL)]);
    let s = vm_server(&d.0);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let plan = rt.block_on(assert_key_is_the_jobs(&d.0, &s, vm_sandbox(&d.0), &url));
    assert_eq!((plan.backend.as_str(), plan.build_system.as_str()), ("c", "make"));
    assert_eq!(plan.image.as_ref().unwrap().rootfs, sha("c image"));

    // The listed flags are exactly the job's.
    let job = job(&url);
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    let build = d.0.join("checkout");
    let context = crate::planning::Context { conn: &conn, build_dir: &build, artifacts_dir: &d.0, run_project_toolchain: true };
    let sandbox = vm_sandbox(&d.0);
    let p = crate::planning::plan(&job, crate::planning::checkout(&job, &build).unwrap(), &context, move || Ok(sandbox)).unwrap();
    assert_eq!(joined(&plan, "cflags"), p.c_flags.cflags.join(" "));
    assert_eq!(joined(&plan, "cxxflags"), p.c_flags.cxxflags.join(" "));
    assert_eq!(joined(&plan, "ldflags"), p.c_flags.ldflags.join(" "));
    assert!(joined(&plan, "cflags").contains("-DCACHEPARAMS_VERSION=1") && !joined(&plan, "cflags").contains("NEVER"));
    assert!(plan.flags.iter().any(|f| f.value == "-O3" && f.source == "koval.toml [[rules]] #1 (cpu_flags=[\"avx\"])"));
    assert!(plan.flags.iter().any(|f| f.source == "[cache] defines = true"));
    assert!(plan.cache_defines);
    // What only a build can tell is not guessed; no plugin means no rebuild.
    assert_eq!((plan.swarog.mode.as_str(), plan.swarog.applied.as_str(), plan.swarog.isa_scan.as_str()), ("auto", "no", "after_build"));
    assert!(plan.swarog.reason.contains("this server has no SWARog for this build"), "{}", plan.swarog.reason);
    assert!(plan.warnings.iter().any(|w| w.contains("deprecated")), "{:?}", plan.warnings);
    assert!(plan.warnings.iter().any(|w| w.contains("rustflags and features do nothing")), "{:?}", plan.warnings);
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_refuses_bad_requests() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let s = vm_server(&d.0);
    let code = |v: &Value| v["code"].as_str().unwrap_or_default().to_string();
    let ok = request(&url);
    let with = |k: &str, v: Value| {
        let mut r = ok.clone();
        r[k] = v;
        r.to_string()
    };

    for bearer in [None, Some("mallory")] {
        let (st, v) = send(&s, bearer, "{}".to_string()).await;
        assert_eq!((st, code(&v).as_str()), (StatusCode::UNAUTHORIZED, "KV-A0002"));
        assert!(!v.to_string().contains("hardware"), "schema leaked to an anonymous caller");
    }
    let (st, v) = send(&s, Some("alice"), "{".to_string()).await;
    assert_eq!((st, code(&v).as_str()), (StatusCode::UNPROCESSABLE_ENTITY, "KV-U0004"));
    for body in [
        with("target", json!("sparc-unknown-linux-gnu")),
        with("binary", json!("-x")),
        with("package", json!("a b")),
        with("cmake_args", json!(["-DCMAKE_C_COMPILER=gcc"])),
        with("configure_args", json!(["--prefix=/x"])),
        with("make_args", json!(["SHELL=/bin/x"])),
        with("binaries", json!(["../x"])),
        with("source_dir", json!("../x")),
        with("source_dir", json!("/etc")),
        with("source_dir", json!("")),
        with("source_dir", json!("a/./b")),
        with("source_dir", json!("a//b")),
        with("source_dir", json!(".git")),
        with("source_dir", json!("a b")),
        with("source_dir", json!("x".repeat(257))),
        with("swarog", json!({ "enable": false })),
        with("pgo_phase", json!("optimize")),
        with("project", json!("file:///etc")),
        with("project", json!("http://example.com/r")),
        with("git_ref", json!("--upload-pack=x")),
        with("git_ref", json!("a..b")),
    ] {
        let (st, v) = send(&s, Some("alice"), body.clone()).await;
        assert_eq!((st, code(&v).as_str()), (StatusCode::BAD_REQUEST, "KV-U0004"), "{body}: {v}");
    }
    assert_eq!(left_behind(&s), 0);
}

/// `package` is checked by the plan, and its cache entries are apart from
/// those stored while the field was ignored.
#[tokio::test(flavor = "multi_thread")]
async fn plan_of_a_requested_package() {
    let d = Dir::new();
    let lock = "version = 4\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    let (url, commit) = remote(&d.0, &[("Cargo.toml", RUST_MANIFEST), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n"), ("koval.toml", RUST_KOVAL)]);
    let s = vm_server(&d.0);
    let mut body = request(&url);
    body["package"] = json!("nope");
    let (status, v) = send(&s, Some("alice"), body.to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(v["code"], "KV-B0001", "{v}");
    assert!(v["message"].as_str().unwrap().ends_with("the project's own packages are: fx"), "{v}");

    let tools = image_id("rust image");
    seed_cache(&s.state.conn.lock().unwrap(), &d.0, &rust_key_for(&url, &commit, &tools, true, Some("fx"), ""));
    body["package"] = json!("fx");
    let plan = plan_of(&s, &body).await;
    assert_eq!(plan.cache.status, "miss");
    assert_eq!(plan.cache.key.unwrap(), rust_key_for(&url, &commit, &tools, true, Some("fx"), ";cargo-package=2"));
    assert_eq!(plan.build_system, "cargo, package fx");
    body["binary"] = json!("fx");
    assert_eq!(plan_of(&s, &body).await.build_system, "cargo, binary fx of package fx");
    body.as_object_mut().unwrap().remove("binary");
    body["binaries"] = json!(["fx"]);
    assert_eq!(plan_of(&s, &body).await.build_system, "cargo, binaries fx of package fx");
    assert_eq!(left_behind(&s), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_reports_why_the_build_would_fail() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let huge = format!("# {}\n", "x".repeat(1024 * 1024));
    let manifest = ("Cargo.toml", RUST_MANIFEST);
    type Files<'a> = Vec<(&'a str, &'a str)>;
    let cases: Vec<(Files, &str, &str)> = vec![
        (vec![manifest, ("koval.toml", &huge)], "KV-B0001", "koval.toml is too large"),
        (vec![manifest, ("koval.toml", "[[rules]\n")], "KV-B0001", "invalid table header"),
        (vec![("README", "x")], "KV-B0001", "No supported project"),
        (vec![manifest, ("koval.toml", "[time_travel]\nrun = [\"x\"]\nat = [\"2038-02-30T00:00:00Z\"]\n")], "KV-B0008", "time_travel"),
        (vec![manifest, ("koval.toml", "[[swarog.exception]]\nfile = \"a\"\nfeatures = [\"avx\"]\nreason = \"r\"\nuntil = \"2020-01-01\"\n")], "KV-B0004", "2020-01-01"),
    ];
    for (files, want_code, want) in cases {
        let (url, _) = remote(&d.0, &files);
        let (st, v) = send(&s, Some("alice"), request(&url).to_string()).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{want}: {v}");
        assert_eq!(v["code"], want_code, "{v}");
        assert!(v["message"].as_str().unwrap().contains(want), "{v}");
    }
    // a ref the repository does not have: the fetch fails
    let (url, _) = remote(&d.0, &[manifest]);
    let mut r = request(&url);
    r["git_ref"] = json!("no-such-branch");
    let (st, v) = send(&s, Some("alice"), r.to_string()).await;
    assert_eq!((st, v["message"].as_str().unwrap()), (StatusCode::UNPROCESSABLE_ENTITY, "Failed to fetch git ref: no-such-branch"));
    assert_eq!(left_behind(&s), 0);
    assert_eq!(s.state.plans.slots.count(s.token), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_hides_server_problems() {
    let d = Dir::new();
    let (url, _) = rust_remote(&d.0);
    let mut sandbox = vm_sandbox(&d.0);
    sandbox.rootfs = d.0.join("missing-image");
    let s = server(&d.0, Some(sandbox), Duration::from_secs(60), 100);
    let (st, v) = send(&s, Some("alice"), request(&url).to_string()).await;
    assert_eq!((st, v["code"].as_str().unwrap()), (StatusCode::INTERNAL_SERVER_ERROR, "KV-I0001"));
    assert!(!v.to_string().contains("missing-image") && !v.to_string().contains(d.0.to_str().unwrap()), "{v}");
    assert_eq!(left_behind(&s), 0);
}

/// Without a VM, a checkout that selects its toolchain is not run: the
/// toolchain here is a script of the project that leaves a mark.
#[tokio::test(flavor = "multi_thread")]
async fn plan_does_not_run_a_toolchain_chosen_by_the_project() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new();
    let mark = d.0.join("ran");
    let repo_files: Vec<(&str, &str)> = vec![("Cargo.toml", RUST_MANIFEST), ("rust-toolchain.toml", "[toolchain]\npath = \"tc\"\n")];
    let script = format!("#!/bin/sh\ntouch {}\n", mark.display());
    let mut files = repo_files.clone();
    files.push(("tc/bin/rustc", &script));
    files.push(("tc/bin/cargo", &script));
    let (url, _) = remote(&d.0, &files);
    // git keeps the executable bit
    let repo = PathBuf::from(crate::worker::test_remotes::resolve(&url));
    for f in ["tc/bin/rustc", "tc/bin/cargo"] {
        std::fs::set_permissions(repo.join(f), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(&repo, &["commit", "-qam", "x"]);
    let s = server(&d.0, Some(host_sandbox()), Duration::from_secs(60), 100);
    let plan = plan_of(&s, &request(&url)).await;
    assert_eq!((plan.cache.status.as_str(), plan.cache.key, plan.toolchain), ("unknown", None, None));
    assert!(!mark.exists(), "a program of the project ran");
}

/// A plan whose fetch hangs: a server that accepts and never answers.
async fn silent_remote() -> (tokio::net::TcpListener, String) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}/p", l.local_addr().unwrap());
    crate::source::test_fixtures::allow(&url);
    (l, url)
}

/// git is gone (its connection closes), the checkout removed, the slot free.
async fn assert_stopped(s: &Server, mut held: tokio::net::TcpStream) {
    use tokio::io::AsyncReadExt;
    let closed = tokio::time::timeout(Duration::from_secs(20), async {
        let mut buf = [0u8; 4096];
        while matches!(held.read(&mut buf).await, Ok(n) if n > 0) {}
    })
    .await;
    assert!(closed.is_ok(), "git still holds the connection");
    for _ in 0..200 {
        if left_behind(s) == 0 && s.state.plans.slots.count(s.token) == (0, 0) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not cleaned up: {} dirs, slots {:?}", left_behind(s), s.state.plans.slots.count(s.token));
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_deadline_stops_the_fetch() {
    let d = Dir::new();
    let s = server(&d.0, Some(vm_sandbox(&d.0)), Duration::from_secs(3), 100);
    let (listener, url) = silent_remote().await;
    let call = tokio::spawn({
        let app = s.app.clone();
        let body = request(&url).to_string();
        async move { app.oneshot(http(Some("alice"), body)).await.unwrap() }
    });
    let (held, _) = tokio::time::timeout(Duration::from_secs(20), listener.accept()).await.expect("git connects").unwrap();
    // one plan per user at a time
    let (st, v) = send(&s, Some("alice"), request(&url).to_string()).await;
    assert_eq!((st, v["code"].as_str().unwrap()), (StatusCode::TOO_MANY_REQUESTS, "KV-R0001"));
    let r = call.await.unwrap();
    assert_eq!(r.status(), StatusCode::GATEWAY_TIMEOUT);
    let v: Value = serde_json::from_slice(&axum::body::to_bytes(r.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(v["code"], "KV-I0004");
    assert_stopped(&s, held).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_stops_when_the_client_goes_away() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (listener, url) = silent_remote().await;
    let call = tokio::spawn({
        let app = s.app.clone();
        let body = request(&url).to_string();
        async move { app.oneshot(http(Some("alice"), body)).await.unwrap() }
    });
    let (held, _) = tokio::time::timeout(Duration::from_secs(20), listener.accept()).await.expect("git connects").unwrap();
    assert_eq!(left_behind(&s), 1);
    // what hyper does with the handler's future on a disconnect
    call.abort();
    assert_stopped(&s, held).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_is_rate_limited_like_a_build() {
    let d = Dir::new();
    let s = server(&d.0, Some(vm_sandbox(&d.0)), Duration::from_secs(60), 2);
    let bad = request("http://x").to_string();
    for _ in 0..2 {
        assert_eq!(send(&s, Some("alice"), bad.clone()).await.0, StatusCode::BAD_REQUEST);
    }
    let (st, v) = send(&s, Some("alice"), bad).await;
    assert_eq!((st, v["code"].as_str().unwrap()), (StatusCode::TOO_MANY_REQUESTS, "KV-R0001"));
}

/// A build that must fail for a reason the checkout shows is announced, unless
/// the cache serves it: then no build runs.
#[tokio::test(flavor = "multi_thread")]
async fn plan_warns_about_a_build_that_cannot_succeed() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let failing = |p: &BuildPlan| p.warnings.iter().filter(|w| w.starts_with("the build would fail: ")).cloned().collect::<Vec<_>>();

    // Rust without Cargo.lock: the dependency fetch refuses it.
    let (url, _) = rust_remote(&d.0);
    let miss = plan_of(&s, &request(&url)).await;
    assert_eq!(failing(&miss), ["the build would fail: Cargo.lock is required (commit it to the repository)"]);
    seed_cache(&s.state.conn.lock().unwrap(), &d.0, miss.cache.key.as_deref().unwrap());
    let hit = plan_of(&s, &request(&url)).await;
    assert_eq!((hit.cache.status.as_str(), failing(&hit).len()), ("hit", 0));

    // with a lockfile there is nothing to announce
    let lock = "version = 4\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    let (url, _) = remote(&d.0, &[("Cargo.toml", RUST_MANIFEST), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n")]);
    assert_eq!(failing(&plan_of(&s, &request(&url)).await), Vec::<String>::new());

    // C: a flag with a space cannot be passed to the guest.
    let (url, _) = remote(&d.0, &[("Makefile", "all:\n"), ("koval.toml", "[[rules]]\ncflags = [\"-O2 -g\"]\n")]);
    let c = plan_of(&s, &request(&url)).await;
    assert_eq!(failing(&c).len(), 1, "{:?}", c.warnings);
    assert!(failing(&c)[0].contains("-O2 -g"));
    // PGO instrumentation flags, with their server paths, are not checked or shown
    let mut pgo = request(&url);
    pgo["pgo_phase"] = json!("instrument");
    assert!(!serde_json::to_string(&plan_of(&s, &pgo).await).unwrap().contains(d.0.to_str().unwrap()));
}

/// A stand-in Firecracker (`KOVAL_SANDBOX=direct-dev`): launch number `n`
/// writes `<n>.tar` as the guest's output disk, or does not start the VM when
/// there is no such file.
const FAKE_VMM: &str = "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho >> \"$d/launches\"\nn=$(($(wc -l < \"$d/launches\")))\n[ -f \"$d/$n.tar\" ] || exit 1\ncat \"$d/$n.tar\" > out.img\n";

/// What one launch of the stand-in VM does.
#[derive(Clone, Copy)]
enum Launch {
    /// The build succeeds; its program has an AVX2 instruction.
    Dirty,
    /// The build succeeds; its program fits the target.
    Clean,
    /// The build of the project fails in the guest.
    Fails,
    /// The VM does not start.
    NoVm,
    /// The build succeeds; it returns a script and no program.
    Script,
    /// A script and a static library with AVX2 code, which is left out.
    ScriptAndLibrary,
    /// The build returns something the server's extractor refuses.
    Refused,
}

/// Runs the same C job `jobs` times against one database, so that the cache
/// works between them. Returns, per job, its status, error message, build
/// metadata and the number of VM launches so far.
fn rebuilds(koval_toml: &str, launches: &[Launch], jobs: usize) -> Vec<(String, String, serde_json::Value, usize)> {
    runs_on(HW_FLAGS, "standard", koval_toml, launches, jobs)
}

/// [`rebuilds`] for a profile with these CPU flags.
fn runs_on(flags: &[&str], job_type: &str, koval_toml: &str, launches: &[Launch], jobs: usize) -> Vec<(String, String, serde_json::Value, usize)> {
    runs_of(&[("Makefile", "all:\n"), ("koval.toml", koval_toml)], flags, job_type, launches, jobs).into_iter().map(|j| (j.0, j.1, j.2, j.3)).collect()
}

/// [`runs_on`] for a project with these files; also returns each job's log.
fn runs_of(files: &[(&str, &str)], flags: &[&str], job_type: &str, launches: &[Launch], jobs: usize) -> Vec<(String, String, serde_json::Value, usize, String)> {
    use std::os::unix::fs::PermissionsExt;
    let root = Dir::new();
    let dir = root.0.clone();
    let run = |cmd: &str, args: &[&str]| {
        let status = Command::new(cmd).args(args).current_dir(&dir).stdout(std::process::Stdio::null()).status().unwrap();
        assert!(status.success(), "{cmd} {args:?}");
    };
    for (name, body) in [("dirty", "__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");"), ("clean", "")] {
        std::fs::write(dir.join(format!("{name}.c")), format!("int main(void) {{ {body} return 0; }}\n")).unwrap();
        run("gcc", &["-o", name, &format!("{name}.c")]);
    }
    for (i, launch) in launches.iter().enumerate() {
        let (program, exit) = match launch {
            Launch::Dirty => ("dirty", "0"),
            Launch::Clean => ("clean", "0"),
            Launch::Refused => ("clean", "0"),
            Launch::Fails => ("clean", "2"),
            Launch::Script | Launch::ScriptAndLibrary => ("run.sh", "0"),
            Launch::NoVm => continue,
        };
        let guest = dir.join(format!("guest{i}"));
        std::fs::create_dir_all(guest.join("koval-out")).unwrap();
        if program == "run.sh" {
            std::fs::write(guest.join("koval-out/prog"), "#!/bin/sh\n").unwrap();
        } else {
            std::fs::copy(dir.join(program), guest.join("koval-out/prog")).unwrap();
        }
        if matches!(launch, Launch::ScriptAndLibrary) {
            run("gcc", &["-c", "-o", "dirty.o", "dirty.c"]);
            run("ar", &["rcs", &format!("guest{i}/koval-out/libx.a"), "dirty.o"]);
        }
        if matches!(launch, Launch::Refused) {
            std::os::unix::fs::symlink("/etc/passwd", guest.join("koval-out/link")).unwrap();
        }
        std::fs::write(guest.join("exit_code"), exit).unwrap();
        std::fs::write(guest.join("log"), "log\n").unwrap();
        run("tar", &["--format=posix", "-cf", &format!("{}.tar", i + 1), "-C", &format!("guest{i}"), "koval-out", "exit_code", "log"]);
    }
    let vmm = dir.join("vmm");
    std::fs::write(&vmm, FAKE_VMM).unwrap();
    std::fs::set_permissions(&vmm, std::fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["kernel", "rootfs", "rootfs-c"] {
        std::fs::write(dir.join(name), name).unwrap();
    }
    // Without a plugin in the image there is no second build.
    let plugin = swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() };
    swarog::test_images::serve(&dir.join("rootfs-c"), plugin);
    let vm_dir = dir.clone();
    let sandbox = crate::sandbox::Config::from_lookup(move |k| {
        let p = |n: &str| Some(vm_dir.join(n).to_string_lossy().into_owned());
        match k {
            "KOVAL_SANDBOX" => Some("direct-dev".to_string()),
            "KOVAL_FC_KERNEL" => p("kernel"),
            "KOVAL_FC_ROOTFS" => p("rootfs"),
            "KOVAL_FC_ROOTFS_C" => p("rootfs-c"),
            "KOVAL_FC_JOBS_DIR" => p("jobs"),
            "KOVAL_FC_BIN" => p("vmm"),
            _ => None,
        }
    })
    .unwrap();

    let (url, _) = remote(&dir, files);
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    db::insert_token(&conn.lock().unwrap(), "h", "t", "t").unwrap();
    let artifacts = dir.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    (0..jobs)
        .map(|_| {
            let mut job = job(&url);
            job.hardware.cpu.flags = flags.iter().map(|s| s.to_string()).collect();
            job.job_type = job_type.to_string();
            let id = job.id.clone();
            db::insert_job(&conn.lock().unwrap(), &id, 1, &job.project, &job.git_ref, &job.hardware, "t", &job.job_type, None).unwrap();
            let sandbox = sandbox.clone();
            crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(sandbox)).unwrap();
            let c = conn.lock().unwrap();
            let status = db::get_job_status(&c, &id).unwrap().unwrap();
            let meta = db::get_job_build_metadata(&c, &id).unwrap();
            let meta = meta.map(|m| serde_json::from_str(&m).unwrap()).unwrap_or_default();
            let launched = std::fs::read_to_string(dir.join("launches")).unwrap_or_default().lines().count();
            let log = std::fs::read_to_string(crate::worker::job_log_path(&artifacts, &id)).unwrap_or_default();
            (status.status, status.error_msg.unwrap_or_default(), meta, launched, log)
        })
        .collect()
}

const WARN: &str = "[swarog]\non_violation = \"warn\"\n";

/// The whole way of a refused build: the log names the options before the
/// rebuild, the answer has them as data, and a rebuild whose result the
/// server refuses is not said to be worth another try.
#[test]
fn a_refused_build_ends_with_options_to_build_again_with() {
    use Launch::{Dirty, Refused};
    let files = [
        ("Makefile", "CFLAGS += $(MOREFLAGS)\nall:\n"),
        ("a.c", "#ifndef DYNAMIC_AVX2\n#define DYNAMIC_AVX2 1\n#endif\n#if DYNAMIC_AVX2\n#endif\n"),
    ];
    let jobs = runs_of(&files, HW_FLAGS, "standard", &[Dirty, Refused], 1);
    let (status, error, meta, launches, log) = &jobs[0];
    assert_eq!((status.as_str(), *launches), ("failed", 2), "{error}");
    assert!(error.contains("would again for the same request") && error.contains("REJECTED") && !error.contains("build again)"), "{error}");
    assert!(error.contains("\nKoval suggests ") && error.contains("make_args MOREFLAGS=-DDYNAMIC_AVX2=0"), "{error}");
    let s = &meta["suggestions"];
    assert_eq!((&s["proven"], &s["request"]["make_args"][0]), (&serde_json::json!(false), &serde_json::json!("MOREFLAGS=-DDYNAMIC_AVX2=0")), "{meta}");
    assert_eq!((s["items"][0]["file"].as_str(), s["items"][0]["line"].as_u64()), (Some("a.c"), Some(1)), "{meta}");
    assert_eq!(s["refused"][0]["file"], "prog", "{meta}");
    let at = |text: &str| log.find(text).unwrap_or_else(|| panic!("no {text:?} in {log}"));
    assert!(at("MOREFLAGS=-DDYNAMIC_AVX2=0") < at(crate::worker::BUILD_2_HEADER), "{log}");
}

#[test]
fn a_rebuild_lost_to_the_server_is_not_cached() {
    use Launch::{Clean, Dirty, NoVm};
    let jobs = rebuilds(WARN, &[Dirty, NoVm, Dirty, Clean], 3);
    let (status, error, meta, launches) = &jobs[0];
    assert_eq!((status.as_str(), *launches), ("done", 2), "{error}");
    assert_eq!(meta["swarog"]["applied"], false, "{meta}");
    let sw = &meta["swarog"];
    assert!(sw["rebuild_failed"].as_str().unwrap().contains("firecracker exited"), "{meta}");
    assert!(sw["decision"].as_str().unwrap().starts_with("auto: the rebuild with SWARog did not happen: "), "{meta}");
    assert!(sw["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("is not cached")), "{meta}");
    // The same job again is built again: no cache hit.
    let (status, error, meta, launches) = &jobs[1];
    assert_eq!((status.as_str(), *launches), ("done", 4), "{error} {meta}");
    assert_eq!(meta["swarog"]["applied"], true, "{meta}");
    assert!(meta["swarog"].get("rebuild_failed").is_none(), "{meta}");
    // The good result is cached.
    assert_eq!(jobs[2].3, 4);
    assert_eq!(jobs[2].2["swarog"]["applied"], true);
}

/// The control: a project that does not compile with SWARog gets the same
/// plain build every time, so that one is cached.
#[test]
fn a_project_that_fails_to_rebuild_is_cached() {
    use Launch::{Dirty, Fails};
    let jobs = rebuilds(WARN, &[Dirty, Fails], 2);
    assert_eq!((jobs[0].0.as_str(), jobs[0].3), ("done", 2), "{}", jobs[0].1);
    assert_eq!((jobs[1].0.as_str(), jobs[1].3), ("done", 2), "{}", jobs[1].1);
    assert_eq!(jobs[1].2, jobs[0].2);
    let sw = &jobs[0].2["swarog"];
    assert!(sw.get("rebuild_failed").is_none(), "{sw}");
    assert!(sw["decision"].as_str().unwrap().contains("SWARog not applied: "), "{sw}");
}

// ---- pinned: what every fixture plans, keys and hands to the guest ----------

/// What planning and the build hand on, recorded by the hooks in `planning`
/// (the input of the cache key) and `sandbox::run_build` (the guest's).
pub(crate) mod capture {
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    }

    pub fn start() {
        SEEN.with(|s| *s.borrow_mut() = Some(Vec::new()));
    }

    pub fn active() -> bool {
        SEEN.with(|s| s.borrow().is_some())
    }

    pub fn take() -> Vec<String> {
        SEEN.with(|s| s.borrow_mut().take()).unwrap_or_default()
    }

    pub fn key(builder: &str, input: &crate::cache::CacheKeyInput) {
        SEEN.with(|s| {
            if let Some(v) = s.borrow_mut().as_mut() {
                v.push(format!("key builder={builder}\n{input:#?}"));
            }
        });
    }

    /// True: the run was recorded and the VM is not to be started.
    pub fn guest(b: &crate::sandbox::VmBuild) -> bool {
        SEEN.with(|s| {
            let mut s = s.borrow_mut();
            let Some(v) = s.as_mut() else { return false };
            let mut env: Vec<String> = b.env.iter().map(|(k, val)| format!("{k}={val}")).collect();
            env.sort();
            v.push(format!(
                "guest {:?} job={} src={} vendor={} meta={:?}\nenv={env:#?}\nargs={:#?}\ncollect={:?} target={:?} timeout={}\ntime_travel={:?}\next_link={:?}",
                b.guest,
                b.job_id,
                b.src.display(),
                b.vendor.is_some(),
                b.meta_files.iter().map(|(n, p)| (n, p.display().to_string())).collect::<Vec<_>>(),
                b.cargo_args,
                b.collect,
                b.target,
                b.timeout_secs,
                b.time_travel.map(|t| t.cache_string()),
                b.ext_link.map(|x| &x.policy.link),
            ));
            true
        })
    }
}

/// A repository with exactly these files and a fixed commit, under a fixed URL.
fn pinned_remote(root: &Path, case: &str, files: &[(String, Vec<u8>)]) -> String {
    let repo = root.join(format!("repo-{case}"));
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    for (name, content) in files {
        let p = repo.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }
    git(&repo, &["-c", "core.fileMode=false", "add", "-A"]);
    let status = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "c"])
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .status()
        .unwrap();
    assert!(status.success());
    let url = format!("https://pinned.invalid/{case}");
    crate::worker::test_remotes::serve(&url, &repo);
    url
}

fn fixture(name: &str) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.file_name().unwrap() == "target" {
                continue;
            }
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push((p.strip_prefix(base).unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
            }
        }
    }
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    let mut out = Vec::new();
    walk(&base, &base, &mut out);
    out.sort();
    out
}

/// `files` with `name` set to `content`.
fn with_file(mut files: Vec<(String, Vec<u8>)>, name: &str, content: &str) -> Vec<(String, Vec<u8>)> {
    files.retain(|(n, _)| n != name);
    files.push((name.to_string(), content.as_bytes().to_vec()));
    files
}

/// The files of a repository: name and content.
type Files = Vec<(String, Vec<u8>)>;

#[derive(Default, Clone)]
struct Variant {
    profile32: bool,
    job_type: &'static str,
    target: Option<&'static str>,
    cmake_args: &'static [&'static str],
    options: &'static str,
    binary: Option<&'static str>,
    package: Option<&'static str>,
    /// `None`: the VM sandbox with all images.
    sandbox: &'static str,
}

/// Everything one case decides, as text with the temporary names masked.
fn record(root: &Path, case: &str, files: &[(String, Vec<u8>)], v: &Variant) -> String {
    let url = pinned_remote(root, case, files);
    let sandbox = match v.sandbox {
        "host" => host_sandbox(),
        "no-rootfs-c" => {
            let mut c = vm_sandbox(root);
            c.rootfs_c = None;
            c
        }
        "no-plugin" => vm_sandbox(root),
        _ => {
            let c = vm_sandbox(root);
            let plugin = swarog::PluginIdentity { swarog_version: "t".into(), commit: "t".into(), ..Default::default() };
            swarog::test_images::serve(&c.rootfs, plugin.clone());
            swarog::test_images::serve(c.rootfs_c.as_deref().unwrap(), plugin);
            c
        }
    };
    let mut j = job(&url);
    j.id = "00000000-0000-4000-8000-000000000001".to_string();
    j.binary = v.binary.map(str::to_string);
    j.package = v.package.map(str::to_string);
    j.target = v.target.map(str::to_string);
    if !v.job_type.is_empty() {
        j.job_type = v.job_type.to_string();
    }
    if !v.cmake_args.is_empty() {
        j.cmake_args = Some(v.cmake_args.iter().map(|s| s.to_string()).collect());
    }
    if !v.options.is_empty() {
        j.options = serde_json::from_str(v.options).unwrap();
    }
    j.hardware.cpu.flags = if v.profile32 {
        ["fpu", "sse", "sse2", "ssse3"].iter().map(|s| s.to_string()).collect()
    } else {
        HW_FLAGS.iter().chain(&["fpu", "avx2", "fma"]).map(|s| s.to_string()).collect()
    };
    let artifacts = root.join("artifacts");
    let build = root.join(format!("build-{case}"));
    std::fs::create_dir_all(&artifacts).unwrap();
    let conn = Arc::new(Mutex::new(db::init_db(":memory:").unwrap()));
    {
        let c = conn.lock().unwrap();
        db::insert_token(&c, "h", "t", "t").unwrap();
        if v.job_type == "pgo_optimize" {
            let merged = root.join("merged.profdata");
            std::fs::write(&merged, "profile").unwrap();
            db::insert_job(&c, "src", 1, &j.project, &j.git_ref, &j.hardware, "t", "pgo_instrument", None).unwrap();
            db::insert_pgo_profile(&c, "src", "d", "t").unwrap();
            db::update_pgo_merged_path(&c, "src", &merged.to_string_lossy()).unwrap();
            j.pgo_source_job_id = Some("src".to_string());
        }
        db::insert_job(&c, &j.id, 1, &j.project, &j.git_ref, &j.hardware, "t", &j.job_type, None).unwrap();
    }

    let mut out = Vec::new();
    // The plan, as `POST /plan` makes it.
    capture::start();
    let planned = crate::planning::checkout(&j, &build).and_then(|checkout| {
        let ctx = crate::planning::Context { conn: &conn, build_dir: &build, artifacts_dir: &artifacts, run_project_toolchain: false };
        let s = sandbox.clone();
        crate::planning::plan(&j, checkout, &ctx, move || Ok(s))
    });
    let mut key = String::new();
    // Without a VM the key holds this machine's `rustc -vV`.
    let mut toolchain = None;
    match planned {
        Ok(p) => {
            key = p.cache_key.clone().unwrap_or_default();
            toolchain = p.tool_versions.clone().filter(|_| !p.in_vm);
            out.push(format!(
                "plan target={:?} c_flags={:?} rustflags={:?} rootfs={:?} cacheable={} scan_image={:?}",
                p.target,
                p.c_flags,
                p.rustflags,
                p.vm_cfg.rootfs.file_name(),
                p.cacheable,
                p.scan_image
            ));
            let cache = schema::plan::PlanCache { status: "miss".to_string(), key: p.cache_key.clone(), reason: String::new() };
            let described = crate::plan_report::describe(&j, &p, &build, cache);
            out.push(match described {
                // Where the settings come from decides nothing; `recipe_tests` looks at it.
                Ok(d) => serde_json::to_string_pretty(&BuildPlan { settings: Vec::new(), ..d })
                    .unwrap()
                    .replace("  \"settings\": [],\n", "")
                    .replace("  \"recipe\": null,\n", ""),
                Err(e) => format!("describe failed: {e}"),
            });
        }
        Err(e) => out.push(format!("plan failed: {e:?}")),
    }
    out.extend(capture::take());

    // The job itself, up to the start of its first VM. On the host it would
    // really build, so only the plan counts there.
    if v.sandbox != "host" {
        capture::start();
        let id = j.id.clone();
        let s = sandbox.clone();
        crate::worker::process_job_with(&conn, j, &artifacts, move || Ok(s)).unwrap();
        let status = db::get_job_status(&conn.lock().unwrap(), &id).unwrap().unwrap();
        out.push(format!("job {} {:?}", status.status, status.error_msg));
        out.extend(capture::take().into_iter().filter(|r| !r.starts_with("key ")));
    }

    let mut text = out.join("\n");
    if !key.is_empty() {
        text = text.replace(&key, "<key>");
    }
    if let Some(t) = toolchain {
        // As it stands in the JSON of the plan and in the key's `Debug` form.
        let quoted = format!("{t:?}");
        text = text.replace(&quoted[1..quoted.len() - 1], "<toolchain>");
    }
    // The guest scripts and SWARog's rule files are other packages' own: an
    // edit there changes keys, not the core's decisions.
    text = text.replace(&crate::sandbox::guest_c_script_sha256(), "<guest-c>");
    for rule in crate::extlink::builtin() {
        let one = crate::extlink::parse_policy(&format!("[swarog_ext]\nlink = [{:?}]\n", rule.id), &crate::extlink::builtin());
        if let Some(plan) = one.ok().flatten().and_then(|p| crate::extlink::plan(p, &crate::extlink::builtin(), &["c", "c++"], None, true).ok()) {
            let cache = format!("{:?}", plan.cache_string());
            text = text.replace(&cache[1..cache.len() - 1], "<ext>");
        }
    }
    text = mask_digests(&text);
    text = text.replace(&root.to_string_lossy().into_owned(), "<root>");
    text.replace(std::env::temp_dir().to_string_lossy().trim_end_matches('/'), "<tmp>")
}

/// The digests inside a `swarog_ext` key text depend on SWARog's rule files.
fn mask_digests(text: &str) -> String {
    text.lines()
        .map(|l| if l.trim_start().starts_with("swarog_ext: \"") && l.len() > 40 { "    swarog_ext: <ext>," } else { l })
        .collect::<Vec<_>>()
        .join("\n")
}

fn pinned_cases(root: &Path) -> Vec<(String, String)> {
    let v = Variant::default;
    let p32 = || Variant { profile32: true, ..v() };
    let mut cases: Vec<(String, Files, Variant)> = Vec::new();
    let mut add = |name: &str, files: Vec<(String, Vec<u8>)>, variant: Variant| cases.push((name.to_string(), files, variant));

    for f in ["asm-cmake", "asm-make", "asm-refused", "asm-sse", "cmake-avx2", "cmake-simd", "i686-asm64", "i686-autotools", "i686-cmake", "i686-dispatch", "i686-make", "make-cache", "make-cpp", "make-extlink", "make-y2038"] {
        add(&format!("{f}-64"), fixture(&format!("c/{f}")), v());
        add(&format!("{f}-32"), fixture(&format!("c/{f}")), p32());
    }
    let rust = || fixture("rust/avx2-demo");
    add("rust-64", rust(), v());
    add("rust-32", rust(), p32());
    add("rust-musl32", rust(), Variant { target: Some("i686-unknown-linux-musl"), ..p32() });
    add("rust-wasm", rust(), Variant { target: Some("wasm32-wasip1"), ..v() });
    add("rust-host", rust(), Variant { sandbox: "host", ..v() });

    let cache = "[cache]\ndefines = true\n";
    let swarog = |m: &str| format!("[swarog]\nenable = {m}\n");
    let make = || fixture("c/make-cache");
    let cmake = || fixture("c/cmake-simd");
    let auto = || fixture("c/i686-autotools");
    add("make-cache-defines", with_file(make(), "koval.toml", cache), v());
    add("rust-cache-defines", with_file(rust(), "koval.toml", cache), v());
    for (name, files) in [("make", make()), ("rust", rust())] {
        add(&format!("{name}-pgo-instrument"), files.clone(), Variant { job_type: "pgo_instrument", ..v() });
        add(&format!("{name}-pgo-optimize"), files.clone(), Variant { job_type: "pgo_optimize", ..v() });
        add(&format!("{name}-pgo-defines"), with_file(files.clone(), "koval.toml", cache), Variant { job_type: "pgo_instrument", ..v() });
        for (m, value) in [("on", "true"), ("off", "false"), ("scan", "\"scan\""), ("auto", "\"auto\""), ("bad", "3")] {
            add(&format!("{name}-swarog-{m}"), with_file(files.clone(), "koval.toml", &swarog(value)), v());
        }
        add(&format!("{name}-time-travel"), with_file(files.clone(), "koval.toml", "[time_travel]\nat = [\"2040-01-01T00:00:00Z\"]\nrun = [\"prog\"]\n"), v());
        add(&format!("{name}-time-travel-host"), with_file(files.clone(), "koval.toml", "[time_travel]\nat = [\"2040-01-01T00:00:00Z\"]\nrun = [\"prog\"]\n"), Variant { sandbox: "host", ..v() });
        add(&format!("{name}-ext-link"), with_file(files.clone(), "koval.toml", "[swarog_ext]\nlink = [\"ct-memcmp\"]\n"), v());
    }
    let rules = "[[rules]]\ncpu_flags = [\"avx\"]\ncflags = [\"-O3\"]\ncxxflags = [\"-fno-plt\"]\nldflags = [\"-s\"]\nrustflags = [\"-C\", \"opt-level=3\"]\nfeatures = [\"x\"]\nenv = { FOO = \"1\", CC = \"tcc\", PATH = \"/x\" }\n";
    add("make-rules", with_file(make(), "koval.toml", rules), v());
    add("make-rules-32", with_file(make(), "koval.toml", rules), p32());
    add("rust-rules", with_file(rust(), "koval.toml", rules), v());
    add("make-no-defaults", with_file(make(), "koval.toml", "[defaults]\nhardware = false\n"), v());
    add("cmake-args", with_file(cmake(), "koval.toml", "[c]\ncmake_args = [\"-DA=1\"]\n"), Variant { cmake_args: &["-DB=2"], ..v() });
    add("cmake-args-make", make(), Variant { cmake_args: &["-DB=2"], ..v() });
    add("cmake-args-rust", rust(), Variant { cmake_args: &["-DB=2"], ..v() });
    add("configure-args", auto(), Variant { options: r#"{"configure_args":["--disable-x"],"make_args":["V=1"]}"#, ..v() });
    add("make-args", make(), Variant { options: r#"{"make_args":["V=1"],"binaries":["cachedemo"]}"#, ..v() });
    add("make-binary", make(), Variant { binary: Some("cachedemo"), ..v() });
    add("make-bad-binary", make(), Variant { binary: Some("../x"), ..v() });
    add("make-package", make(), Variant { package: Some("cachedemo"), ..v() });
    add("rust-binaries", rust(), Variant { options: r#"{"binaries":["avx2-demo"]}"#, ..v() });
    add("rust-package", rust(), Variant { package: Some("avx2-demo"), ..v() });
    add("rust-options-c", rust(), Variant { options: r#"{"make_args":["V=1"]}"#, ..v() });
    for (name, files) in [("make", make()), ("rust", rust())] {
        add(&format!("{name}-no-plugin"), files, Variant { sandbox: "no-plugin", ..v() });
    }
    add("make-host", make(), Variant { sandbox: "host", ..v() });
    add("make-no-image", make(), Variant { sandbox: "no-rootfs-c", ..v() });
    add("rust-no-image-c", rust(), Variant { sandbox: "no-rootfs-c", ..v() });
    add("make-bad-target", make(), Variant { target: Some("wasm32-wasip1"), ..v() });
    add("make-musl", make(), Variant { target: Some("i686-unknown-linux-musl"), ..v() });

    let tree = |names: &[&str]| -> Vec<(String, Vec<u8>)> {
        names.iter().map(|n| (n.to_string(), if *n == "Cargo.toml" { RUST_MANIFEST.into() } else { b"x\n".to_vec() })).collect()
    };
    for (name, files) in [
        ("meson", tree(&["meson.build"])),
        ("meson-make", tree(&["meson.build", "Makefile"])),
        ("meson-cargo", tree(&["meson.build", "Cargo.toml"])),
        ("meson-cmake", tree(&["meson.build", "CMakeLists.txt"])),
        ("configure-make", tree(&["configure", "Makefile"])),
        ("lower-makefile", tree(&["makefile"])),
        ("gnu-makefile", tree(&["GNUmakefile"])),
        ("nothing", tree(&["README"])),
        ("bad-cargo", vec![("Cargo.toml".to_string(), b"nonsense [".to_vec()), ("Makefile".to_string(), b"all:\n".to_vec())]),
        ("cargo-make", tree(&["Cargo.toml", "Makefile"])),
    ] {
        add(name, files, v());
    }
    cases.iter().map(|(name, files, variant)| (name.clone(), record(root, name, files, variant))).collect()
}

/// Cache keys (their inputs), plans and guest inputs of all fixtures, as they
/// were before the languages described themselves. One line of `PINNED` per
/// case: its name and the SHA-256 of its record. `KOVAL_PINNED_DUMP=DIR`
/// writes the records, to compare two trees. A changed line is a changed
/// decision: find out why before you record the new one.
#[test]
fn every_fixture_plans_keys_and_guest_inputs_as_pinned() {
    let d = Dir::new();
    let got = pinned_cases(&d.0);
    if let Ok(dir) = std::env::var("KOVAL_PINNED_DUMP") {
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in &got {
            std::fs::write(Path::new(&dir).join(name), text).unwrap();
        }
    }
    let lines: String = got.iter().map(|(name, text)| format!("{name} {}\n", sha(text))).collect();
    assert_eq!(lines, include_str!("plan_pinned.txt"));
}

#[path = "recipe_tests.rs"]
mod recipe;
#[path = "fetch_table_tests.rs"]
mod fetch_table;
