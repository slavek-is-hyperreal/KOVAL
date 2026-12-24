//! Dependency fetch phase (interim host-side implementation).
//!
//! Builds run in microVMs without network, so crates must be vendored first.
//! `cargo vendor` runs inside a bubblewrap sandbox on the host. It does not
//! execute build scripts or proc macros, but it parses untrusted manifests and
//! talks to the network, hence the lockfile policy and the sandbox below.
#![allow(dead_code)]

use crate::worker::{read_project_file, run_with_timeout};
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

#[derive(Debug, Clone)]
pub struct VendorResult {
    pub vendor_dir: PathBuf,
    /// TOML source-replacement snippet, pointing at the guest path.
    pub cargo_config: String,
    pub lock_sha256: String,
}

// ---------------------------------------------------------------- lockfile

pub fn check_lockfile(src: &Path) -> Result<(), String> {
    let src = std::fs::canonicalize(src).map_err(|_| "Source directory is not accessible".to_string())?;
    let lock = read_project_file(&src.join("Cargo.lock"))?
        .ok_or_else(|| "Cargo.lock is required (commit it to the repository)".to_string())?;
    let doc: toml::Value = toml::from_str(&lock).map_err(|e| format!("Cargo.lock is not valid TOML: {}", e.message()))?;
    if let Some(packages) = doc.get("package").and_then(|p| p.as_array()) {
        for pkg in packages {
            let name = pkg.get("name").and_then(|v| v.as_str()).unwrap_or("?");
            let version = pkg.get("version").and_then(|v| v.as_str()).unwrap_or("?");
            if let Some(source) = pkg.get("source") {
                let source = source.as_str().unwrap_or("");
                if !CRATES_IO_SOURCES.contains(&source) {
                    return Err(format!(
                        "Package {} {} uses a source that is not allowed ({}); only crates.io is permitted",
                        name,
                        version,
                        source.chars().take(120).collect::<String>()
                    ));
                }
            }
        }
    }
    check_path_dependencies(&src)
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
fn resolve_inside(root: &Path, base: &Path, rel: &str) -> Result<PathBuf, String> {
    let joined = base.join(rel);
    let resolved = match std::fs::canonicalize(&joined) {
        Ok(p) => p,
        Err(_) => lexical_normalize(&joined),
    };
    if resolved.starts_with(root) {
        Ok(resolved)
    } else {
        Err(format!("Path dependency '{}' points outside the repository", rel))
    }
}

fn check_path_dependencies(root: &Path) -> Result<(), String> {
    let mut queue = vec![root.to_path_buf()];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    while let Some(dir) = queue.pop() {
        if !seen.insert(dir.clone()) || seen.len() > 2000 {
            continue;
        }
        let manifest = dir.join("Cargo.toml");
        let text = match read_project_file(&manifest)? {
            Some(t) => t,
            None => {
                if dir == root {
                    return Err("Cargo.toml is required at the project root".to_string());
                }
                continue;
            }
        };
        let doc: toml::Value =
            toml::from_str(&text).map_err(|e| format!("Cargo.toml is not valid TOML: {}", e.message()))?;
        let mut found: Vec<String> = Vec::new();
        collect_dep_paths(&doc, &mut found);
        // Workspace members.
        if let Some(members) = doc.get("workspace").and_then(|w| w.get("members")).and_then(|m| m.as_array()) {
            for m in members.iter().filter_map(|m| m.as_str()) {
                for member in expand_member(root, &dir, m)? {
                    queue.push(member);
                }
            }
        }
        for rel in found {
            queue.push(resolve_inside(root, &dir, &rel)?);
        }
    }
    Ok(())
}

fn expand_member(root: &Path, base: &Path, pattern: &str) -> Result<Vec<PathBuf>, String> {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        let parent = resolve_inside(root, base, prefix)?;
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&parent) {
            for e in rd.flatten() {
                if let Ok(p) = std::fs::canonicalize(e.path()) {
                    if p.is_dir() {
                        if !p.starts_with(root) {
                            return Err(format!("Workspace member '{}' points outside the repository", pattern));
                        }
                        out.push(p);
                    }
                }
            }
        }
        Ok(out)
    } else if pattern.contains(['*', '?', '[']) {
        Err(format!("Unsupported workspace member pattern '{}'", pattern))
    } else {
        Ok(vec![resolve_inside(root, base, pattern)?])
    }
}

/// Gathers every `path = "..."` in dependency-like tables, including
/// target-specific, workspace, `[patch]` and `[replace]` tables.
fn collect_dep_paths(doc: &toml::Value, out: &mut Vec<String>) {
    const DEP_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    fn table_paths(t: &toml::Value, out: &mut Vec<String>) {
        if let Some(tbl) = t.as_table() {
            for (_, dep) in tbl {
                if let Some(p) = dep.get("path").and_then(|p| p.as_str()) {
                    out.push(p.to_string());
                }
            }
        }
    }
    for k in DEP_TABLES {
        if let Some(t) = doc.get(k) {
            table_paths(t, out);
        }
    }
    if let Some(t) = doc.get("workspace").and_then(|w| w.get("dependencies")) {
        table_paths(t, out);
    }
    if let Some(targets) = doc.get("target").and_then(|t| t.as_table()) {
        for (_, cfg) in targets {
            for k in DEP_TABLES {
                if let Some(t) = cfg.get(k) {
                    table_paths(t, out);
                }
            }
        }
    }
    if let Some(patch) = doc.get("patch").and_then(|t| t.as_table()) {
        for (_, registry) in patch {
            table_paths(registry, out);
        }
    }
    if let Some(t) = doc.get("replace") {
        table_paths(t, out);
    }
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
                .map_err(|e| format!("Cannot run rustc to find the toolchain: {}", e))?;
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

/// bwrap arguments up to, but not including, the command to run.
/// `src` and `out_dir` must be absolute.
pub fn bwrap_args(sysroot: &Path, src: &Path, out_dir: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["--unshare-all", "--share-net", "--die-with-parent", "--clearenv", "--new-session"].map(String::from).to_vec();
    a.extend(system_dirs());
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    for f in ["/etc/ssl", "/etc/resolv.conf", "/etc/hosts"] {
        if Path::new(f).exists() {
            push(&["--ro-bind", f, f]);
        }
    }
    push(&["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    push(&["--ro-bind", &sysroot.to_string_lossy(), "/toolchain"]);
    push(&["--ro-bind", &src.to_string_lossy(), "/src"]);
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

pub fn vendor_dependencies(src: &Path, out_dir: &Path, timeout_secs: u64) -> Result<VendorResult, String> {
    check_lockfile(src)?;
    let src = std::fs::canonicalize(src).map_err(|_| "Source directory is not accessible".to_string())?;
    let lock = read_project_file(&src.join("Cargo.lock"))?
        .ok_or_else(|| "Cargo.lock is required (commit it to the repository)".to_string())?;
    let lock_sha256 = format!("{:x}", Sha256::digest(lock.as_bytes()));

    std::fs::create_dir_all(out_dir.join("cargo-home")).map_err(|e| format!("Cannot prepare output directory: {}", e))?;
    let out_dir = std::fs::canonicalize(out_dir).map_err(|_| "Output directory is not accessible".to_string())?;
    let sysroot = host_sysroot()?;

    let mut args = bwrap_args(&sysroot, &src, &out_dir);
    args.extend(
        ["/toolchain/bin/cargo", "vendor", "--locked", "--manifest-path", "/src/Cargo.toml", "/out/vendor"]
            .iter()
            .map(|s| s.to_string()),
    );
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let output = run_with_timeout("bwrap", &arg_refs, &HashMap::new(), Path::new("/"), timeout_secs)
        .map_err(|e| format!("Dependency fetch failed: {}", e))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail: String = err.chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(format!("cargo vendor failed: {}", tail.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A project without dependencies vendors nothing; the build still gets an
    // (empty) vendor directory so the guest configuration is uniform.
    std::fs::create_dir_all(out_dir.join("vendor")).map_err(|e| format!("Cannot create vendor directory: {}", e))?;
    Ok(VendorResult {
        vendor_dir: out_dir.join("vendor"),
        cargo_config: rewrite_source_config(&stdout)?,
        lock_sha256,
    })
}

/// Takes the snippet printed by `cargo vendor` and points every vendored
/// directory at the guest path. Rejects anything but crates.io replacement.
fn rewrite_source_config(printed: &str) -> Result<String, String> {
    if printed.trim().is_empty() {
        return Ok(String::new());
    }
    let mut out = String::new();
    for line in printed.lines() {
        let t = line.trim();
        if t.starts_with("directory") {
            out.push_str(&format!("directory = \"{}\"\n", GUEST_VENDOR_DIR));
        } else if t.starts_with("git =") || t.starts_with("registry =") || t.starts_with("[source.\"") {
            return Err("cargo vendor reported a non-crates.io source".to_string());
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !out.contains("[source.crates-io]") || !out.contains(GUEST_VENDOR_DIR) {
        return Err("cargo vendor did not print a source replacement".to_string());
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
        assert!(e.contains("itoa") && e.contains("not allowed"), "{}", e);
    }

    #[test]
    fn lockfile_alternative_registry_rejected() {
        let d = fixture();
        d.write("Cargo.lock", &LOCK_OK.replace(
            "registry+https://github.com/rust-lang/crates.io-index",
            "registry+https://evil.example/index",
        ));
        let e = check_lockfile(&d.0).unwrap_err();
        assert!(e.contains("itoa"), "{}", e);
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
        assert!(check_lockfile(&d.0).unwrap_err().contains("outside the repository"));
    }

    #[test]
    fn path_dependency_outside_rejected_in_target_and_member() {
        let d = fixture();
        d.write("Cargo.toml", &format!("{}\n[workspace]\nmembers = [\"m\"]\n", MANIFEST));
        d.write(
            "m/Cargo.toml",
            "[package]\nname=\"m\"\nversion=\"0.1.0\"\n\n[target.'cfg(unix)'.build-dependencies]\nx = { path = \"../../outside\" }\n",
        );
        assert!(check_lockfile(&d.0).unwrap_err().contains("outside the repository"));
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
        let mut args = bwrap_args(&sysroot, &std::fs::canonicalize(&d.0).unwrap(), &std::fs::canonicalize(&out.0).unwrap());
        // The server's own source tree is a host path the sandbox must not see.
        let host_only = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).unwrap();
        args.extend(["/usr/bin/ls".to_string(), host_only.to_string_lossy().to_string()]);
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let o = run_with_timeout("bwrap", &refs, &HashMap::new(), Path::new("/"), 30).unwrap();
        assert!(!o.status.success(), "host pool must not be visible");
        // The checkout is visible but read-only; /out is writable; /home and /etc/passwd are absent.
        let probe = |script: &str| {
            let mut a = bwrap_args(&sysroot, &std::fs::canonicalize(&d.0).unwrap(), &std::fs::canonicalize(&out.0).unwrap());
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
        assert!(e.contains("not allowed"), "{}", e);
        assert!(!out.0.join("vendor").exists());
    }
}
