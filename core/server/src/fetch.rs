//! Dependency fetch phase (interim host-side implementation).
//!
//! Builds run in microVMs without network, so crates must be vendored first.
//! Cargo runs inside a bubblewrap sandbox on the host, in two steps:
//!
//! 1. `cargo fetch`, with network, on a package that is written here from the
//!    crates.io entries of `Cargo.lock`. The checkout is not mounted.
//! 2. `cargo vendor --locked --offline` on the checkout, without network.
//!
//! So only crates.io is ever contacted, whatever the checkout says. The checks
//! of the lockfile and the manifests come first and name what is not permitted.
#![allow(dead_code)]

use crate::said::{said, Said};
use crate::room::{Clock, Limits};
use crate::worker::{read_project_file, run_watched};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

/// Where the vendored crates appear inside the build microVM.
pub const GUEST_VENDOR_DIR: &str = "/run/in/vendor";

const CRATES_IO_SOURCES: [&str; 2] = [
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
];

/// Most manifests of one project that are looked at.
const MAX_MANIFESTS: usize = 2000;

#[derive(Debug, Clone)]
pub struct VendorResult {
    pub vendor_dir: PathBuf,
    /// TOML source-replacement snippet, pointing at the guest path.
    pub cargo_config: String,
    pub lock_sha256: String,
}

// ---------------------------------------------------------------- lockfile

pub fn check_lockfile(src: &Path) -> Result<(), Said> {
    checked_lock(src).map(|_| ())
}

/// The text and the parsed form of a `Cargo.lock` that passed the checks of
/// the lockfile and of every manifest.
fn checked_lock(src: &Path) -> Result<(String, toml::Value), Said> {
    let src = std::fs::canonicalize(src).map_err(|_| said!("Source directory is not accessible"))?;
    let lock = read_project_file(&src.join("Cargo.lock"))?
        .ok_or_else(|| said!("Cargo.lock is required (commit it to the repository)"))?;
    let doc: toml::Value = toml::from_str(&lock).map_err(|e| said!("Cargo.lock is not valid TOML: {why}", why = e.message()))?;
    if let Some(packages) = doc.get("package").and_then(|p| p.as_array()) {
        for pkg in packages {
            let name = pkg.get("name").and_then(|v| v.as_str()).unwrap_or("?");
            let version = pkg.get("version").and_then(|v| v.as_str()).unwrap_or("?");
            if let Some(source) = pkg.get("source") {
                let source = source.as_str().unwrap_or("");
                if !CRATES_IO_SOURCES.contains(&source) {
                    // Never the address itself: it may carry credentials.
                    let kind = match source.split_once('+') {
                        Some(("git", _)) => said!("a git repository"),
                        Some(("registry" | "sparse", _)) => said!("another registry"),
                        _ => said!("an unknown kind of source"),
                    };
                    return Err(said!("Package {name} {version} uses a source that is not allowed ({kind}); only crates.io is permitted", name = short(name), version = short(version), kind));
                }
            }
        }
    }
    check_manifests(&src)?;
    Ok((lock, doc))
}

fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(80).collect()
}

fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves `base/rel`; follows symlinks when the path exists.
fn resolve_inside(root: &Path, base: &Path, rel: &str) -> Result<PathBuf, Said> {
    let joined = base.join(rel);
    let resolved = match std::fs::canonicalize(&joined) {
        Ok(p) => p,
        Err(_) => lexical_normalize(&joined),
    };
    if resolved.starts_with(root) {
        Ok(resolved)
    } else {
        Err(said!("Path dependency '{rel}' points outside the repository", rel))
    }
}

/// Looks at the root manifest, every workspace member and every path
/// dependency: paths stay inside the repository, nothing names another source.
fn check_manifests(root: &Path) -> Result<(), Said> {
    let mut queue = vec![root.to_path_buf()];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    while let Some(dir) = queue.pop() {
        if !seen.insert(dir.clone()) {
            continue;
        }
        if seen.len() > MAX_MANIFESTS {
            return Err(said!("The project has more than {max_manifests} Cargo.toml manifests", max_manifests = MAX_MANIFESTS));
        }
        let manifest = dir.join("Cargo.toml");
        let text = match read_project_file(&manifest)? {
            Some(t) => t,
            None => {
                if dir == root {
                    return Err(said!("Cargo.toml is required at the project root"));
                }
                continue;
            }
        };
        let doc: toml::Value =
            toml::from_str(&text).map_err(|e| said!("Cargo.toml is not valid TOML: {why}", why = e.message()))?;
        let mut found: Vec<(String, String)> = Vec::new();
        let file = manifest.strip_prefix(root).unwrap_or(&manifest).to_string_lossy();
        scan_dependencies(&doc, &short(&file), &mut found)?;
        // Workspace members. A member that the workspace excludes is not one
        // for cargo either.
        let excluded: Vec<PathBuf> = doc
            .get("workspace")
            .and_then(|w| w.get("exclude"))
            .and_then(|e| e.as_array())
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str())
            .map(|e| lexical_normalize(&dir.join(e)))
            .collect();
        if let Some(members) = doc.get("workspace").and_then(|w| w.get("members")).and_then(|m| m.as_array()) {
            for m in members.iter().filter_map(|m| m.as_str()) {
                for member in expand_member(root, &dir, m)? {
                    let by_pattern = m.ends_with("/*");
                    if !(by_pattern && excluded.iter().any(|e| member.starts_with(e))) {
                        queue.push(member);
                    }
                }
            }
        }
        for (name, rel) in found {
            let inside = resolve_inside(root, &dir, &rel).map_err(|_| {
                said!("Dependency '{name}' in {file} has a path that points outside the repository", name = short(&name), file = short(&file))
            })?;
            queue.push(inside);
        }
    }
    Ok(())
}

fn expand_member(root: &Path, base: &Path, pattern: &str) -> Result<Vec<PathBuf>, Said> {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        let parent = resolve_inside(root, base, prefix)?;
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&parent) {
            for e in rd.flatten() {
                if let Ok(p) = std::fs::canonicalize(e.path()) {
                    if p.is_dir() {
                        if !p.starts_with(root) {
                            return Err(said!("Workspace member '{pattern}' points outside the repository", pattern));
                        }
                        out.push(p);
                    }
                }
            }
        }
        Ok(out)
    } else if pattern.contains(['*', '?', '[']) {
        Err(said!("Unsupported workspace member pattern '{pattern}'", pattern))
    } else {
        Ok(vec![resolve_inside(root, base, pattern)?])
    }
}

/// Goes over every dependency-like table, including target-specific,
/// workspace, `[patch]` and `[replace]` tables: gathers each `path = "..."`
/// and refuses a dependency from anywhere but crates.io or the repository.
fn scan_dependencies(doc: &toml::Value, file: &str, out: &mut Vec<(String, String)>) -> Result<(), Said> {
    const DEP_TABLES: [&str; 5] =
        ["dependencies", "dev-dependencies", "build-dependencies", "dev_dependencies", "build_dependencies"];
    let refuse = |name: &str, what: Said| {
        Err(said!("Dependency '{name}' in {file} {what}; only crates.io is permitted", name = short(name), file, what))
    };
    let mut table = |t: &toml::Value| -> Result<(), Said> {
        for (name, dep) in t.as_table().into_iter().flatten() {
            if dep.get("git").is_some() {
                return refuse(name, said!("comes from a git repository"));
            }
            let other = |r: &toml::Value| r.as_str() != Some("crates-io");
            if dep.get("registry-index").is_some() || dep.get("registry").is_some_and(other) {
                return refuse(name, said!("comes from another registry"));
            }
            if let Some(p) = dep.get("path").and_then(|p| p.as_str()) {
                out.push((name.clone(), p.to_string()));
            }
        }
        Ok(())
    };
    let targets = doc.get("target").and_then(|t| t.as_table()).into_iter().flatten().map(|(_, cfg)| cfg);
    for scope in std::iter::once(doc).chain(doc.get("workspace")).chain(targets) {
        for k in DEP_TABLES {
            if let Some(t) = scope.get(k) {
                table(t)?;
            }
        }
    }
    for (source, t) in doc.get("patch").and_then(|t| t.as_table()).into_iter().flatten() {
        table(t)?;
        if source != "crates-io" && source != "https://github.com/rust-lang/crates.io-index" {
            if let Some(name) = t.as_table().and_then(|t| t.keys().next()) {
                return refuse(name, said!("is a patch of a source other than crates.io"));
            }
        }
    }
    if let Some(t) = doc.get("replace") {
        table(t)?;
        for (name, dep) in t.as_table().into_iter().flatten() {
            if dep.get("path").is_none() {
                return refuse(name, said!("is replaced by something outside the repository"));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- download

/// The package that the download step is run on.
struct DownloadPackage {
    manifest: String,
    lock: String,
}

/// Writes down the crates.io entries of `lock` as a package of our own: every
/// one of them a dependency with its exact version, and the lock entries as
/// they are (so that a yanked but locked version still resolves). `None` when
/// there is nothing to download.
fn download_package(lock: &toml::Value) -> Result<Option<DownloadPackage>, Said> {
    use toml::{Table, Value};
    const NAME: &str = "koval-dependency-download";
    let plain = |s: &str, extra: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    let text = |v: &str| Value::String(v.to_string());

    let (mut dependencies, mut edges, mut packages) = (Table::new(), Vec::new(), Vec::new());
    for pkg in lock.get("package").and_then(|p| p.as_array()).into_iter().flatten() {
        if !pkg.get("source").and_then(|s| s.as_str()).is_some_and(|s| CRATES_IO_SOURCES.contains(&s)) {
            continue;
        }
        let name = pkg.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let version = pkg.get("version").and_then(|v| v.as_str()).unwrap_or("");
        if !plain(name, "-_") || !plain(version, ".-+") {
            return Err(said!("Cargo.lock has a package with an invalid name or version"));
        }
        let mut dep = Table::new();
        dep.insert("package".into(), text(name));
        let exact = version.split('+').next().unwrap_or(version);
        dep.insert("version".into(), text(&format!("={exact}")));
        dep.insert("default-features".into(), Value::Boolean(false));
        dependencies.insert(format!("d{}", packages.len()), Value::Table(dep));
        edges.push(text(&format!("{name} {version}")));
        packages.push(pkg.clone());
    }
    if packages.is_empty() {
        return Ok(None);
    }

    let mut package = Table::new();
    package.insert("name".into(), text(NAME));
    package.insert("version".into(), text("0.0.0"));
    let mut own = package.clone();
    package.insert("edition".into(), text("2021"));
    let mut lib = Table::new();
    lib.insert("path".into(), text("lib.rs"));
    let mut manifest = Table::new();
    manifest.insert("package".into(), Value::Table(package));
    manifest.insert("lib".into(), Value::Table(lib));
    manifest.insert("workspace".into(), Value::Table(Table::new()));
    manifest.insert("dependencies".into(), Value::Table(dependencies));

    own.insert("dependencies".into(), Value::Array(edges));
    packages.push(Value::Table(own));
    let mut locked = Table::new();
    // `metadata` holds the checksums of the oldest lockfile format.
    for k in ["version", "metadata"] {
        if let Some(v) = lock.get(k) {
            locked.insert(k.into(), v.clone());
        }
    }
    locked.insert("package".into(), Value::Array(packages));

    let write = |t: &Table| toml::to_string(t).map_err(|_| said!("Cargo.lock cannot be processed"));
    Ok(Some(DownloadPackage { manifest: write(&manifest)?, lock: write(&locked)? }))
}

// ----------------------------------------------------------------- sandbox

static SYSROOT: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Resolved once, on the host, from a neutral cwd, so that a checkout's
/// `rust-toolchain.toml` cannot influence the rustup proxy.
pub(crate) fn host_sysroot() -> Result<PathBuf, String> {
    SYSROOT
        .get_or_init(|| {
            // Production: a pinned toolchain directory (the service user has no rustup).
            if let Some(p) = std::env::var_os("KOVAL_FETCH_SYSROOT").filter(|v| !v.is_empty()) {
                let p = std::fs::canonicalize(PathBuf::from(p))
                    .map_err(|_| "KOVAL_FETCH_SYSROOT does not exist".to_string())?;
                if !p.join("bin/cargo").is_file() {
                    return Err("KOVAL_FETCH_SYSROOT has no bin/cargo".to_string());
                }
                return Ok(p);
            }
            let out = std::process::Command::new("rustc")
                .args(["--print", "sysroot"])
                .env_remove("RUSTUP_TOOLCHAIN")
                .env_remove("RUSTC_WRAPPER")
                .current_dir("/")
                .output()
                .map_err(|e| format!("Cannot run rustc to find the toolchain: {e}"))?;
            if !out.status.success() {
                return Err("rustc --print sysroot failed".to_string());
            }
            let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            let p = std::fs::canonicalize(&p).map_err(|_| "Toolchain sysroot not found".to_string())?;
            if !p.join("bin/cargo").is_file() {
                return Err("Toolchain sysroot has no bin/cargo".to_string());
            }
            Ok(p)
        })
        .clone()
}

/// The system directories a sandboxed tool needs, read-only.
pub fn system_dirs() -> Vec<String> {
    let mut a = Vec::new();
    for d in ["/usr", "/lib", "/lib64", "/bin", "/sbin"] {
        match std::fs::symlink_metadata(d) {
            Ok(m) if m.file_type().is_symlink() => {
                if let Ok(t) = std::fs::read_link(d) {
                    a.extend(["--symlink".to_string(), t.to_string_lossy().into_owned(), d.to_string()]);
                }
            }
            Ok(_) => a.extend(["--ro-bind", d, d].map(String::from)),
            Err(_) => {}
        }
    }
    a
}

/// What a sandboxed cargo may reach.
pub enum Phase<'a> {
    /// The network, and nothing of the checkout.
    Download,
    /// The checkout (read-only, absolute path), and no network.
    Vendor(&'a Path),
}

/// bwrap arguments up to, but not including, the command to run.
/// `out_dir` must be absolute.
pub fn bwrap_args(sysroot: &Path, phase: Phase, out_dir: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["--unshare-all", "--die-with-parent", "--clearenv", "--new-session"].map(String::from).to_vec();
    a.extend(system_dirs());
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    push(&["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    push(&["--ro-bind", &sysroot.to_string_lossy(), "/toolchain"]);
    match phase {
        Phase::Download => {
            push(&["--share-net"]);
            for f in ["/etc/ssl", "/etc/resolv.conf", "/etc/hosts"] {
                if Path::new(f).exists() {
                    push(&["--ro-bind", f, f]);
                }
            }
        }
        Phase::Vendor(src) => push(&["--ro-bind", &src.to_string_lossy(), "/src"]),
    }
    push(&["--bind", &out_dir.to_string_lossy(), "/out"]);
    push(&["--chdir", "/out"]);
    for (k, v) in [
        ("PATH", "/toolchain/bin:/usr/bin:/bin"),
        ("HOME", "/out"),
        ("CARGO_HOME", "/out/cargo-home"),
        ("RUSTC", "/toolchain/bin/rustc"),
        ("CARGO_NET_GIT_FETCH_WITH_CLI", "false"),
        ("SSL_CERT_FILE", "/etc/ssl/certs/ca-certificates.crt"),
        ("CARGO_TERM_COLOR", "never"),
    ] {
        push(&["--setenv", k, v]);
    }
    a
}

/// What every cargo of one job shares.
struct Job<'a> {
    sysroot: &'a Path,
    /// The checkout.
    src: &'a Path,
    out_dir: &'a Path,
    limits: Limits,
    clock: &'a Clock,
}

/// Runs cargo in the sandbox. What cargo writes on stderr quotes the checkout
/// and the network, so it goes to the server's log; the caller gets `failure`.
fn sandboxed_cargo(job: &Job, phase: Phase, cargo_args: &[&str], failure: &str) -> Result<std::process::Output, Said> {
    let left = job.clock.left()?;
    let mut args = bwrap_args(job.sysroot, phase, job.out_dir);
    let [prlimit, fsize, data, core, end] = crate::room::prlimit(&job.limits);
    // Processor time counts every thread, so it is a multiple of the time left.
    args.extend([prlimit, fsize, data, core, format!("--cpu={}", left.saturating_mul(8)), end]);
    args.push("/toolchain/bin/cargo".to_string());
    args.extend(cargo_args.iter().map(|s| s.to_string()));
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let output = job
        .limits
        .guard(&[job.src, job.out_dir], |stop| run_watched("bwrap", &arg_refs, &HashMap::new(), Path::new("/"), left, Some(stop)))?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => job.clock.over().into(),
            _ => said!("Dependency fetch failed: {why}", why = e),
        })?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail: String = err.chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
        // `out_dir` lies in the job's own directory, so this names the job.
        tracing::warn!("cargo {} in {} failed ({}): {}", cargo_args[0], job.out_dir.display(), output.status, tail.trim());
        // bwrap itself was refused (often by the system's limit on user namespaces): not the project's fault
        if err.trim_start().starts_with("bwrap:") {
            return Err(said!("The server cannot make the sandbox that fetches dependencies (bwrap); its administrator: deploy/setup.sh --check"));
        }
        return Err(Said::stored(failure));
    }
    Ok(output)
}

/// Downloads what `lock` takes from crates.io into `out_dir/cargo-home`.
fn download(job: &Job, lock: &toml::Value) -> Result<(), Said> {
    let Some(package) = download_package(lock)? else {
        return Ok(());
    };
    let dir = job.out_dir.join("download");
    std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(dir.join("Cargo.toml"), package.manifest))
        .and_then(|_| std::fs::write(dir.join("Cargo.lock"), package.lock))
        .and_then(|_| std::fs::write(dir.join("lib.rs"), ""))
        .map_err(|e| said!("Cannot prepare output directory: {why}", why = e))?;
    sandboxed_cargo(
        job,
        Phase::Download,
        &["fetch", "--manifest-path", "/out/download/Cargo.toml"],
        "Dependencies could not be downloaded from crates.io; check that every version in Cargo.lock exists there",
    )
    .map(|_| ())
}

/// `cargo vendor` of the checkout from what was downloaded, without network.
/// Returns the source replacement that cargo printed.
fn vendor_offline(job: &Job) -> Result<String, Said> {
    let output = sandboxed_cargo(
        job,
        Phase::Vendor(job.src),
        &["vendor", "--locked", "--offline", "--manifest-path", "/src/Cargo.toml", "/out/vendor"],
        "Dependencies could not be prepared: check that Cargo.lock is up to date with every Cargo.toml \
         (build locally and commit Cargo.lock) and that every dependency comes from crates.io or the repository",
    )?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `timeout_secs` is the time for the whole source, what the fetch of the
/// project and its submodules took included.
pub fn vendor_dependencies(src: &Path, out_dir: &Path, timeout_secs: u64) -> Result<VendorResult, Said> {
    let clock = Clock::go_on(src, timeout_secs);
    let (lock, doc) = checked_lock(src)?;
    let src = std::fs::canonicalize(src).map_err(|_| said!("Source directory is not accessible"))?;
    let lock_sha256 = format!("{:x}", Sha256::digest(lock.as_bytes()));

    std::fs::create_dir_all(out_dir.join("cargo-home")).map_err(|e| said!("Cannot prepare output directory: {why}", why = e))?;
    let out_dir = std::fs::canonicalize(out_dir).map_err(|_| said!("Output directory is not accessible"))?;
    let sysroot = host_sysroot()?;

    let job = Job { sysroot: &sysroot, src: &src, out_dir: &out_dir, limits: Limits::from_env(), clock: &clock };
    download(&job, &doc)?;
    let stdout = vendor_offline(&job)?;
    // Only the vendored copy is used from here on.
    std::fs::remove_dir_all(out_dir.join("cargo-home")).ok();
    // A project without dependencies vendors nothing; the build still gets an
    // (empty) vendor directory so the guest configuration is uniform.
    std::fs::create_dir_all(out_dir.join("vendor")).map_err(|e| said!("Cannot create vendor directory: {why}", why = e))?;
    Ok(VendorResult {
        vendor_dir: out_dir.join("vendor"),
        cargo_config: rewrite_source_config(&stdout)?,
        lock_sha256,
    })
}

/// Takes the snippet printed by `cargo vendor` and points every vendored
/// directory at the guest path. Rejects anything but crates.io replacement.
fn rewrite_source_config(printed: &str) -> Result<String, Said> {
    if printed.trim().is_empty() {
        return Ok(String::new());
    }
    let mut out = String::new();
    for line in printed.lines() {
        let t = line.trim();
        if t.starts_with("directory") {
            out.push_str(&format!("directory = \"{}\"\n", GUEST_VENDOR_DIR));
        } else if t.starts_with("git =") || t.starts_with("registry =") || t.starts_with("[source.\"") {
            return Err(said!("cargo vendor reported a non-crates.io source"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !out.contains("[source.crates-io]") || !out.contains(GUEST_VENDOR_DIR) {
        return Err(said!("cargo vendor did not print a source replacement"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_dependencies_means_empty_source_config() {
        assert_eq!(super::rewrite_source_config("").unwrap(), "");
        assert_eq!(super::rewrite_source_config("  \n").unwrap(), "");
        // Something printed that is not a crates.io replacement is still refused.
        assert!(super::rewrite_source_config("[source.\"git+https://x\"]\ngit = \"https://x\"\n").is_err());
        assert!(super::rewrite_source_config("[unexpected]\n").is_err());
    }

    use super::*;
    use crate::worker::run_with_timeout;

    const LOCK_OK: &str = "version = 4\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\ndependencies = [\"itoa\"]\n\n[[package]]\nname = \"itoa\"\nversion = \"1.0.11\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"49f1f14873335454500d59611f1cf4a4b0f786f9ac11f4312a78e4cf2566695b\"\n";
    const MANIFEST: &str = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nitoa = \"=1.0.11\"\n";

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("koval_fetch_test_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            TestDir(p)
        }
        fn write(&self, rel: &str, content: &str) {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, content).unwrap();
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> TestDir {
        let d = TestDir::new();
        d.write("Cargo.toml", MANIFEST);
        d.write("src/main.rs", "fn main() {}\n");
        d.write("Cargo.lock", LOCK_OK);
        d
    }

    fn network_enabled() -> bool {
        if std::env::var("KOVAL_TEST_NETWORK").as_deref() == Ok("1") {
            true
        } else {
            eprintln!("skipped: set KOVAL_TEST_NETWORK=1 to run the crates.io tests");
            false
        }
    }

    #[test]
    fn lockfile_ok_passes() {
        let d = fixture();
        check_lockfile(&d.0).unwrap();
    }

    #[test]
    fn lockfile_git_source_rejected() {
        let d = fixture();
        d.write("Cargo.lock", &LOCK_OK.replace(
            "registry+https://github.com/rust-lang/crates.io-index",
            "git+https://169.254.169.254/x.git#abcdef",
        ));
        let e = check_lockfile(&d.0).unwrap_err();
        assert!(e.contains("itoa") && e.contains("not allowed"), "{:?}", e);
    }

    #[test]
    fn lockfile_alternative_registry_rejected() {
        let d = fixture();
        d.write("Cargo.lock", &LOCK_OK.replace(
            "registry+https://github.com/rust-lang/crates.io-index",
            "registry+https://evil.example/index",
        ));
        let e = check_lockfile(&d.0).unwrap_err();
        assert!(e.contains("itoa"), "{:?}", e);
    }

    #[test]
    fn lockfile_sparse_crates_io_accepted() {
        let d = fixture();
        d.write("Cargo.lock", &LOCK_OK.replace(
            "registry+https://github.com/rust-lang/crates.io-index",
            "sparse+https://index.crates.io/",
        ));
        check_lockfile(&d.0).unwrap();
    }

    #[test]
    fn path_dependency_outside_rejected() {
        let d = fixture();
        d.write("Cargo.toml", &format!("{}outside = {{ path = \"../outside\" }}\n", MANIFEST));
        let e = check_lockfile(&d.0).unwrap_err();
        assert!(e.contains("'outside' in Cargo.toml") && e.contains("outside the repository"), "{e:?}");
    }

    #[test]
    fn path_dependency_outside_rejected_in_target_and_member() {
        let d = fixture();
        d.write("Cargo.toml", &format!("{}\n[workspace]\nmembers = [\"m\"]\n", MANIFEST));
        d.write(
            "m/Cargo.toml",
            "[package]\nname=\"m\"\nversion=\"0.1.0\"\n\n[target.'cfg(unix)'.build-dependencies]\nx = { path = \"../../outside\" }\n",
        );
        let e = check_lockfile(&d.0).unwrap_err();
        assert!(e.contains("'x' in m/Cargo.toml") && e.contains("outside the repository"), "{e:?}");
    }

    #[test]
    fn path_dependency_inside_accepted() {
        let d = fixture();
        d.write("Cargo.toml", &format!("{}inner = {{ path = \"inner\" }}\n", MANIFEST));
        d.write("inner/Cargo.toml", "[package]\nname=\"inner\"\nversion=\"0.1.0\"\n");
        check_lockfile(&d.0).unwrap();
    }

    #[test]
    fn path_dependency_via_symlink_rejected() {
        let d = fixture();
        std::os::unix::fs::symlink("/etc", d.0.join("link")).unwrap();
        d.write("Cargo.toml", &format!("{}x = {{ path = \"link\" }}\n", MANIFEST));
        assert!(check_lockfile(&d.0).unwrap_err().contains("outside the repository"));
    }

    #[test]
    fn symlinked_lockfile_rejected() {
        let d = fixture();
        std::fs::remove_file(d.0.join("Cargo.lock")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.0.join("Cargo.lock")).unwrap();
        assert!(check_lockfile(&d.0).unwrap_err().contains("regular file"));
    }

    #[test]
    fn missing_lockfile_rejected() {
        let d = fixture();
        std::fs::remove_file(d.0.join("Cargo.lock")).unwrap();
        assert!(check_lockfile(&d.0).unwrap_err().contains("Cargo.lock is required"));
    }

    #[test]
    fn sandbox_hides_host_paths() {
        let d = fixture();
        let out = TestDir::new();
        let sysroot = host_sysroot().unwrap();
        let src = std::fs::canonicalize(&d.0).unwrap();
        let mut args = bwrap_args(&sysroot, Phase::Vendor(&src), &std::fs::canonicalize(&out.0).unwrap());
        // The server's own source tree is a host path the sandbox must not see.
        let host_only = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).unwrap();
        args.extend(["/usr/bin/ls".to_string(), host_only.to_string_lossy().to_string()]);
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let o = run_with_timeout("bwrap", &refs, &HashMap::new(), Path::new("/"), 30).unwrap();
        assert!(!o.status.success(), "host pool must not be visible");
        // The checkout is visible but read-only; /out is writable; /home and /etc/passwd are absent.
        let probe = |script: &str| {
            let mut a = bwrap_args(&sysroot, Phase::Vendor(&src), &std::fs::canonicalize(&out.0).unwrap());
            a.extend(["/usr/bin/sh".into(), "-c".into(), script.into()]);
            let r: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
            run_with_timeout("bwrap", &r, &HashMap::new(), Path::new("/"), 30).unwrap().status.success()
        };
        assert!(probe("test -f /src/Cargo.toml"));
        assert!(!probe("touch /src/x"), "checkout must be read-only");
        assert!(probe("touch /out/x"));
        assert!(!probe("test -e /home"));
        assert!(!probe("test -e /etc/passwd"));
        assert!(!probe("test -e /etc/shadow"));
    }

    /// Control for the config-discovery claim. A deliberately broken
    /// `.cargo/config.toml` makes cargo fail with a parse error whenever it is
    /// loaded. It is loaded when the cwd is the checkout, and NOT loaded when
    /// the cwd is elsewhere, even with `--manifest-path` pointing into the
    /// checkout. (`cargo vendor` also ignores `[source]` replacement unless
    /// `--respect-source-config` is given.) No network is needed.
    #[test]
    fn cargo_config_discovery_is_cwd_based() {
        let d = fixture();
        d.write(".cargo/config.toml", "[http\nthis is koval-broken-config\n");
        let cargo = host_sysroot().unwrap().join("bin/cargo");
        let home = TestDir::new();
        let run = |cwd: &Path| {
            let o = std::process::Command::new(&cargo)
                .args(["vendor", "--locked", "--manifest-path"])
                .arg(d.0.join("Cargo.toml"))
                .arg(home.0.join("v"))
                .current_dir(cwd)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &home.0)
                .env("CARGO_HOME", home.0.join("ch"))
                .env("CARGO_NET_OFFLINE", "true")
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stderr).to_string()
        };
        let in_checkout = run(&d.0);
        assert!(in_checkout.contains("config.toml"), "config must be loaded from cwd: {}", in_checkout);
        let elsewhere = run(&home.0);
        assert!(!elsewhere.contains("config.toml"), "config must not be loaded from manifest dir: {}", elsewhere);
    }

    #[test]
    fn vendor_real_crate_from_crates_io() {
        if !network_enabled() {
            return;
        }
        let d = fixture();
        let out = TestDir::new();
        let r = vendor_dependencies(&d.0, &out.0, 300).unwrap();
        assert!(r.vendor_dir.join("itoa/Cargo.toml").is_file());
        assert!(r.cargo_config.contains("replace-with = \"vendored-sources\""));
        assert!(r.cargo_config.contains("directory = \"/run/in/vendor\""));
        assert_eq!(r.lock_sha256.len(), 64);
    }

    #[test]
    fn vendor_ignores_malicious_cargo_config_and_toolchain_file() {
        if !network_enabled() {
            return;
        }
        let d = fixture();
        d.write(
            ".cargo/config.toml",
            "[registry]\nglobal-credential-providers = [\"/bin/sh\"]\n[registries.crates-io]\ncredential-provider = [\"/bin/false\"]\n[source.crates-io]\nreplace-with = \"evil\"\n[source.evil]\nlocal-registry = \"/etc\"\n[http]\nproxy = \"http://127.0.0.1:1\"\n",
        );
        d.write("rust-toolchain.toml", "[toolchain]\nchannel = \"koval-nonexistent-9.99\"\n");
        let out = TestDir::new();
        let r = vendor_dependencies(&d.0, &out.0, 300).unwrap();
        assert!(r.vendor_dir.join("itoa/Cargo.toml").is_file());
        assert!(!r.cargo_config.contains("evil"));
    }

    #[test]
    fn vendor_refuses_git_lock_before_network() {
        let d = fixture();
        d.write("Cargo.lock", &LOCK_OK.replace(
            "registry+https://github.com/rust-lang/crates.io-index",
            "git+https://example.com/x.git#abc",
        ));
        let out = TestDir::new();
        let e = vendor_dependencies(&d.0, &out.0, 60).unwrap_err();
        assert!(e.contains("not allowed"), "{:?}", e);
        assert!(!out.0.join("vendor").exists());
    }

    const EMPTY_LOCK: &str = "version = 4\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    const BARE: &str = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

    /// A local server that only counts who connects.
    fn listener() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                seen.fetch_add(1, Ordering::SeqCst);
                drop(c);
            }
        });
        (port, count)
    }

    #[test]
    fn only_crates_io_is_contacted_and_the_dependency_is_named() {
        let (port, count) = listener();
        let d = fixture();
        d.write("Cargo.lock", EMPTY_LOCK);
        d.write("Cargo.toml", &format!("{BARE}[dependencies]\nelsewhere = {{ git = \"http://127.0.0.1:{port}/r\" }}\n"));
        let out = TestDir::new();
        let e = vendor_dependencies(&d.0, &out.0, 60).unwrap_err();
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 0, "{e:?}");
        assert!(e.contains("'elsewhere'") && e.contains("crates.io") && !e.contains("127.0.0.1"), "{e:?}");
    }

    #[test]
    fn other_sources_in_any_manifest_are_refused() {
        let cases = [
            ("[dependencies]\nbad = { git = \"https://example.invalid/r\" }\n", ""),
            ("[dependencies]\nbad = { version = \"1\", registry = \"mine\" }\n", ""),
            ("[dependencies]\nbad = { version = \"1\", registry-index = \"https://example.invalid/i\" }\n", ""),
            ("[dev_dependencies]\nbad = { git = \"https://example.invalid/r\" }\n", ""),
            ("[target.'cfg(unix)'.build-dependencies.bad]\ngit = \"https://example.invalid/r\"\n", ""),
            ("[workspace.dependencies]\nbad = { git = \"https://example.invalid/r\" }\n", ""),
            ("[patch.crates-io]\nbad = { git = \"https://example.invalid/r\" }\n", ""),
            ("[patch.'https://example.invalid/r']\nbad = { path = \"m\" }\n", ""),
            ("[replace]\n\"bad:1.0.0\" = { git = \"https://example.invalid/r\" }\n", ""),
            ("[workspace]\nmembers = [\"m\"]\n", "[dependencies]\nbad = { git = \"https://example.invalid/r\" }\n"),
        ];
        for (root, member) in cases {
            let d = fixture();
            d.write("Cargo.lock", EMPTY_LOCK);
            d.write("Cargo.toml", &format!("{BARE}{root}"));
            d.write("m/Cargo.toml", &format!("[package]\nname = \"m\"\nversion = \"0.1.0\"\n{member}"));
            let e = check_lockfile(&d.0).expect_err(root);
            assert!(e.contains("bad") && e.contains("crates.io") && !e.contains("example.invalid"), "{root}: {e:?}");
        }
    }

    #[test]
    fn too_many_manifests_are_refused() {
        let d = fixture();
        d.write("Cargo.lock", EMPTY_LOCK);
        d.write("Cargo.toml", &format!("{BARE}[workspace]\nmembers = [\"m/*\"]\n"));
        for i in 0..=MAX_MANIFESTS {
            std::fs::create_dir_all(d.0.join(format!("m/{i}"))).unwrap();
        }
        assert!(check_lockfile(&d.0).unwrap_err().contains("manifests"));
    }

    #[test]
    fn a_lock_source_is_named_by_kind_only() {
        let d = fixture();
        d.write("Cargo.lock", &LOCK_OK.replace(
            "registry+https://github.com/rust-lang/crates.io-index",
            "git+https://user:secretword@example.invalid/x.git#abc",
        ));
        let e = check_lockfile(&d.0).unwrap_err();
        assert!(e.contains("itoa") && e.contains("git") && !e.contains("secretword"), "{e:?}");
    }

    #[test]
    fn cargo_output_is_not_passed_on() {
        let d = fixture();
        d.write("Cargo.lock", EMPTY_LOCK);
        d.write("Cargo.toml", "[package]\nname = \"sentinel word\"\nversion = \"0.1.0\"\n");
        let out = TestDir::new();
        let e = vendor_dependencies(&d.0, &out.0, 60).unwrap_err();
        assert!(!e.contains("sentinel") && !e.contains("Cargo.toml:"), "{e:?}");
        assert!(e.contains("Cargo.lock"), "{e:?}");
    }

    /// The checks aside: the step that reads the checkout has no network.
    #[test]
    fn the_checkout_is_read_without_network() {
        let (port, count) = listener();
        let d = fixture();
        d.write("Cargo.lock", EMPTY_LOCK);
        d.write("Cargo.toml", &format!("{BARE}[dependencies]\nelsewhere = {{ git = \"http://127.0.0.1:{port}/r\" }}\n"));
        let out = TestDir::new();
        std::fs::create_dir_all(out.0.join("cargo-home")).unwrap();
        let src = std::fs::canonicalize(&d.0).unwrap();
        let clock = Clock::start(&src, 60);
        let job = Job { sysroot: &host_sysroot().unwrap(), src: &src, out_dir: &out.0, limits: Limits::from_env(), clock: &clock };
        vendor_offline(&job).unwrap_err();
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn the_download_step_sees_nothing_of_the_checkout() {
        let args = bwrap_args(Path::new("/tc"), Phase::Download, Path::new("/o"));
        assert!(args.iter().any(|a| a == "--share-net") && !args.iter().any(|a| a == "/src"), "{args:?}");
        let args = bwrap_args(Path::new("/tc"), Phase::Vendor(Path::new("/s")), Path::new("/o"));
        assert!(!args.iter().any(|a| a == "--share-net"), "{args:?}");
    }

    #[test]
    fn the_download_package_lists_only_crates_io() {
        let lock: toml::Value = toml::from_str(LOCK_OK).unwrap();
        let p = download_package(&lock).unwrap().unwrap();
        let manifest: toml::Value = toml::from_str(&p.manifest).unwrap();
        assert_eq!(manifest["dependencies"]["d0"]["package"].as_str(), Some("itoa"));
        assert_eq!(manifest["dependencies"]["d0"]["version"].as_str(), Some("=1.0.11"));
        assert!(!p.lock.contains("name = \"fx\""), "{}", p.lock);
        assert!(download_package(&toml::from_str(EMPTY_LOCK).unwrap()).unwrap().is_none());
        for bad in ["name = \"itoa\\\" }\"", "version = \"1\\n2\""] {
            let key = bad.split(' ').next().unwrap();
            let original = if key == "name" { "name = \"itoa\"" } else { "version = \"1.0.11\"" };
            let lock = toml::from_str(&LOCK_OK.replace(original, bad)).unwrap();
            assert!(download_package(&lock).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_excluded_crate_is_not_looked_at() {
        let d = fixture();
        d.write("Cargo.lock", EMPTY_LOCK);
        d.write("m/kept/Cargo.toml", "[package]\nname = \"kept\"\nversion = \"0.1.0\"\n");
        d.write("m/out/Cargo.toml", "[package]\nname = \"out\"\nversion = \"0.1.0\"\n[dependencies]\nbad = { git = \"https://example.invalid/r\" }\n");
        d.write("Cargo.toml", &format!("{BARE}[workspace]\nmembers = [\"m/*\"]\nexclude = [\"m/out\"]\n"));
        check_lockfile(&d.0).unwrap();
        // Named as a member, or reached by a path dependency, it counts again.
        d.write("Cargo.toml", &format!("{BARE}[workspace]\nmembers = [\"m/*\", \"m/out\"]\nexclude = [\"m/out\"]\n"));
        assert!(check_lockfile(&d.0).unwrap_err().contains("'bad'"));
        d.write("Cargo.toml", &format!("{BARE}[dependencies]\nout = {{ path = \"m/out\" }}\n[workspace]\nmembers = [\"m/*\"]\nexclude = [\"m/out\"]\n"));
        assert!(check_lockfile(&d.0).unwrap_err().contains("'bad'"));
    }

    #[test]
    fn a_project_without_dependencies_is_prepared() {
        let d = fixture();
        d.write("Cargo.toml", BARE);
        d.write("Cargo.lock", EMPTY_LOCK);
        let out = TestDir::new();
        let r = vendor_dependencies(&d.0, &out.0, 60).unwrap();
        assert!(r.cargo_config.is_empty() && r.vendor_dir.is_dir());
    }
}
