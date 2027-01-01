//! The cargo backend: the build logic that used to live in `worker.rs`.

use crate::said::{said, Said};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use koval_plugin_format::manifest::{Detect, Hook};
use koval_plugin_format::protocol::Build;

use super::{BuildBackend, BuildError, BuildOutput, BuildRequest, Detection, Language};
use crate::sandbox::{Collect, Config};
use crate::worker::{add_hardware_json, finish_vm_run, RunError, VmJob, VmRun};
use crate::worker::{read_project_file, run_with_timeout, truncate_stderr};

pub struct RustBackend;

/// Rust as the manifest of its plugin describes it.
static LANGUAGE: LazyLock<Language> = LazyLock::new(|| {
    let targets = [
        "x86_64-unknown-linux-gnu",
        "x86_64-unknown-linux-musl",
        "i686-unknown-linux-gnu",
        "i686-unknown-linux-musl",
        "aarch64-unknown-linux-gnu",
        "armv7-unknown-linux-gnueabihf",
        "arm-unknown-linux-gnueabihf",
        "wasm32-unknown-unknown",
    ];
    Language {
        detect: vec![Detect { file: "Cargo.toml".to_string(), refuse: None }],
        targets: targets.map(str::to_string).to_vec(),
        flags: "rustflags".to_string(),
        fetch: "cargo".to_string(),
        // Why: `swarog::enable_of`.
        pass_default: "scan".to_string(),
        cache_values: Some("defines".to_string()),
        pgo: Some("rustc".to_string()),
        hooks: Some(vec![Hook { interface: "llvm-pass".to_string(), llvm: "23".to_string() }]),
        options: None,
    }
});

impl BuildBackend for RustBackend {
    fn id(&self) -> &'static str {
        "rust"
    }

    fn language(&self) -> &'static Language {
        &LANGUAGE
    }

    fn target(&self, requested: Option<&str>, _hardware: &schema::HardwareProfile) -> Option<String> {
        effective_target(requested).map(str::to_string)
    }

    fn root_image(&self, cfg: &Config) -> Result<Option<PathBuf>, Said> {
        // A server whose plugin builds Rust needs none, nor one without a VM.
        match cfg.rootfs.as_os_str().is_empty() && cfg.mode != crate::sandbox::Mode::HostUnsafeDev {
            true => Err(said!("Rust builds need a root filesystem: set KOVAL_FC_ROOTFS")),
            false => Ok(None),
        }
    }

    fn package_key_suffix(&self) -> &'static str {
        // Cargo jobs that name a package were once built without it: their old
        // cache entries may hold another program.
        ";cargo-package=2"
    }

    fn swarog_hint(&self) -> bool {
        true
    }

    fn run_in_vm(
        &self,
        cfg: &Config,
        v: &VmJob,
        vendor: Option<&Path>,
        vm_id: &str,
        with_swarog: bool,
    ) -> Result<VmRun, RunError> {
        let mode = v.detection.rust_mode().ok_or_else(|| "rust backend given a non-Rust detection".to_string())?;
        let vendor = vendor.ok_or_else(|| "rust backend given no vendored dependencies".to_string())?;
        run_in_vm(cfg, v, mode, vendor, vm_id, with_swarog)
    }

    fn build_system(&self, detection: &Detection) -> String {
        use BuildMode as M;
        match detection.rust_mode() {
            None => String::new(),
            Some(mode) => match mode {
                M::Workspace => "cargo, whole workspace".to_string(),
                M::PackageInWorkspace(p) => format!("cargo, package {p}"),
                M::PackageBinary(p, b) => format!("cargo, binary {b} of package {p}"),
                M::SpecificBinary(b) => format!("cargo, binary {b}"),
                M::MultiBin => "cargo, all binaries".to_string(),
                M::Binaries(names, None) => format!("cargo, binaries {}", names.join(", ")),
                M::Binaries(names, Some(p)) => format!("cargo, binaries {} of package {p}", names.join(", ")),
                M::SinglePackage(p) => format!("cargo, package {p}"),
            },
        }
    }

    fn detect(
        &self,
        src: &Path,
        _file: &str,
        binary: Option<&str>,
        package: Option<&str>,
    ) -> Result<Option<Detection>, Said> {
        // A missing Cargo.toml is an error (not `None`); `backend::select` asks
        // this backend only when the file exists, and the failure text must stay.
        let cargo_toml_content = match read_project_file(&src.join("Cargo.toml"))? {
            Some(c) => c,
            None => return Err(said!("Cargo.toml not found in project repository root")),
        };
        let mode = detect_build_mode(&cargo_toml_content, binary, package)?;
        if let Some(name) = package {
            check_package(src, name)?;
        }
        Ok(Some(Detection::Rust(mode)))
    }

    fn tool_versions(&self, src: &Path) -> String {
        toolchain_versions(src)
    }

    fn build(&self, req: &BuildRequest) -> Result<BuildOutput, BuildError> {
        let build_mode = match req.detection.rust_mode() {
            Some(m) => m,
            None => return Err(BuildError::Internal(said!("rust backend given a non-Rust detection"))),
        };
        let build_dir = req.src;
        let artifacts_dir = req.artifacts_dir;
        let features_joined = req.features.join(",");
        let cargo_args = prepare_cargo_args(build_mode, req.features, &features_joined, req.target);
        let envs = prepare_cargo_envs(req.env, req.flags, req.target);

        match run_cargo_build(&cargo_args, &envs, build_dir, req.timeout_secs) {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr_msg = String::from_utf8_lossy(&output.stderr);
                let truncated_stderr = truncate_stderr(&stderr_msg);
                return Err(BuildError::Failed(said!("Cargo compilation failed:\n{truncated_stderr}", truncated_stderr)));
            }
            Err(err) => return Err(BuildError::Failed(said!("Cargo system execution failed: {err}", err))),
        }

        // Find binaries and compress into tar.gz
        let archive_path = artifacts_dir.join(req.archive_name);
        let release_dir = match req.target {
            Some(t) => build_dir.join("target").join(t).join("release"),
            None => build_dir.join("target").join("release"),
        };
        let job_target = req.target;

        match build_mode {
            BuildMode::Workspace | BuildMode::PackageInWorkspace(_) | BuildMode::MultiBin | BuildMode::Binaries(..) => {
                let mut binaries = Vec::new();
                let dir_entries = match std::fs::read_dir(&release_dir) {
                    Ok(entries) => entries,
                    Err(err) => return Err(BuildError::Failed(said!("Failed to read target/release/ directory: {err}", err))),
                };

                for entry in dir_entries {
                    let entry = match entry {
                        Ok(e) => e,
                        Err(_) => continue,
                    };
                    let path = entry.path();
                    if path.is_file() {
                        if let Some(file_name) = path.file_name().and_then(|s| s.to_str()) {
                            if file_name.starts_with('.') || file_name == "build" {
                                continue;
                            }
                            let is_wasm_target = job_target == Some("wasm32-unknown-unknown");
                            let is_wasm_artifact = is_wasm_target && path.extension().is_some_and(|ext| {
                                ext == "wasm" || ext == "js" || ext == "wgsl"
                            });

                            if is_wasm_artifact {
                                binaries.push(path);
                            } else if path.extension().is_none() {
                                #[cfg(unix)]
                                {
                                    use std::os::unix::fs::PermissionsExt;
                                    if let Ok(metadata) = path.metadata() {
                                        let mode = metadata.permissions().mode();
                                        if mode & 0o111 != 0 {
                                            binaries.push(path);
                                        }
                                    }
                                }
                                #[cfg(not(unix))]
                                {
                                    binaries.push(path);
                                }
                            }
                        }
                    }
                }

                if binaries.is_empty() {
                    return Err(BuildError::Failed(said!("Build succeeded but no executable binaries found in release directory: {path}", path = release_dir.display())));
                }

                // Compress workspace binaries using local tar utility
                let archive_str = archive_path.to_str()
                    .ok_or_else(|| BuildError::Internal(said!("Invalid archive path: non-UTF8")))?
                    .to_string();
                let release_str = release_dir.to_str()
                    .ok_or_else(|| BuildError::Internal(said!("Invalid release dir: non-UTF8")))?
                    .to_string();

                let mut tar_args: Vec<String> = vec![
                    "-czf".to_string(),
                    archive_str,
                    "-C".to_string(),
                    release_str,
                    // File names come from the build output; never let them be parsed as options.
                    "--".to_string(),
                ];
                for bin in &binaries {
                    let name = bin.file_name()
                        .and_then(|s| s.to_str())
                        .ok_or_else(|| BuildError::Internal(said!("Invalid binary filename: non-UTF8")))?
                        .to_string();
                    tar_args.push(name);
                }

                let tar_refs: Vec<&str> = tar_args.iter().map(|s| s.as_str()).collect();
                let tar_status = run_with_timeout("tar", &tar_refs, &HashMap::new(), artifacts_dir, 600);

                match tar_status {
                    Ok(out) if out.status.success() => {}
                    _ => return Err(BuildError::Failed(said!("Failed to compress and package target compilation binaries"))),
                }
            }
            BuildMode::SpecificBinary(name) | BuildMode::PackageBinary(_, name) | BuildMode::SinglePackage(name) => {
                let is_wasm_target = job_target == Some("wasm32-unknown-unknown");
                let (target_bin_name, binary_path) = if is_wasm_target && !name.ends_with(".wasm") {
                    let wasm_name = format!("{}.wasm", name);
                    let p = release_dir.join(&wasm_name);
                    if p.exists() {
                        (wasm_name, p)
                    } else {
                        (name.clone(), release_dir.join(name))
                    }
                } else {
                    (name.clone(), release_dir.join(name))
                };

                if !binary_path.exists() {
                    return Err(BuildError::Failed(said!("Cargo succeeded but binary not found at {path}", path = binary_path.display())));
                }

                let archive_s = archive_path.to_string_lossy().to_string();
                let release_s = release_dir.to_string_lossy().to_string();
                let tar_status = run_with_timeout(
                    "tar",
                    &["-czf", &archive_s, "-C", &release_s, "--", &target_bin_name],
                    &HashMap::new(),
                    artifacts_dir,
                    600,
                );

                match tar_status {
                    Ok(out) if out.status.success() => {}
                    _ => return Err(BuildError::Failed(said!("Failed to compress and package target compilation binary"))),
                }
            }
        }

        Ok(BuildOutput { archive_path })
    }
}

/// Toolchain identification for the cache key. Run inside the project
/// directory so that a `rust-toolchain(.toml)` file is taken into account.
fn toolchain_versions(project_dir: &Path) -> String {
    let mut out = String::new();
    for tool in ["rustc", "cargo"] {
        // Same environment isolation and time limit as the build itself:
        // a rust-toolchain file in the project may select another toolchain.
        let version = run_with_timeout(tool, &["-vV"], &HashMap::new(), project_dir, 120)
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        out.push_str(tool);
        out.push('=');
        out.push_str(&version);
        out.push('\n');
    }
    out
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum BuildMode {
    Workspace,
    /// The package the request names (`cargo build -p`).
    PackageInWorkspace(String),
    SpecificBinary(String),
    /// One named binary of one named package.
    PackageBinary(String, String),
    MultiBin,
    SinglePackage(String),
    /// Several named binaries, of one package or of the workspace.
    Binaries(Vec<String>, Option<String>),
}

pub fn detect_build_mode(
    cargo_toml_content: &str,
    binary: Option<&str>,
    package: Option<&str>,
) -> Result<BuildMode, Said> {
    if let (Some(bin_name), None) = (binary, package) {
        return Ok(BuildMode::SpecificBinary(bin_name.to_string()));
    }

    let value: toml::Value = toml::from_str(cargo_toml_content)
        .map_err(|e| said!("Failed to parse Cargo.toml: {why}", why = e))?;

    let is_workspace = value.get("workspace").is_some();
    let is_package = value.get("package").is_some();

    if !is_workspace && !is_package {
        return Err(said!("Cargo.toml has neither a [package] nor a root [workspace] section"));
    }
    // A requested package is what gets built, whatever the root manifest is.
    if let Some(pkg) = package {
        return Ok(match binary {
            Some(bin) => BuildMode::PackageBinary(pkg.to_string(), bin.to_string()),
            None => BuildMode::PackageInWorkspace(pkg.to_string()),
        });
    }
    if !is_package {
        return Ok(BuildMode::Workspace);
    }

    let name = value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .ok_or_else(|| said!("Missing name field under [package] in Cargo.toml"))?;

    let has_multiple_bins = value.get("bin").and_then(|b| b.as_array()).is_some_and(|b| !b.is_empty());
    if has_multiple_bins {
        Ok(BuildMode::MultiBin)
    } else {
        Ok(BuildMode::SinglePackage(name.to_string()))
    }
}

/// Refuses a `-p` name that is not in the project's `Cargo.lock`, before any
/// build and also in `POST /plan`, which runs no cargo. Cargo can build any
/// package the lock holds. Without a readable lock nothing is refused here:
/// cargo then decides.
fn check_package(src: &Path, wanted: &str) -> Result<(), Said> {
    let lock = read_project_file(&src.join("Cargo.lock")).ok().flatten();
    let Some(lock) = lock.and_then(|c| toml::from_str::<toml::Value>(&c).ok()) else { return Ok(()) };
    let Some(packages) = lock.get("package").and_then(|p| p.as_array()) else { return Ok(()) };
    let name = |p: &toml::Value| p.get("name").and_then(|n| n.as_str()).map(str::to_string);
    if packages.iter().any(|p| name(p).as_deref() == Some(wanted)) {
        return Ok(());
    }
    // The project's own packages are those without a `source`.
    let mut own: Vec<String> = packages.iter().filter(|p| p.get("source").is_none()).filter_map(name).collect();
    own.sort();
    let more = if own.len() > 30 { ", ..." } else { "" };
    own.truncate(30);
    Err(said!("package {wanted} is not in this project's Cargo.lock; the project's own packages are: {own}{more}", wanted = format!("{:?}", wanted), own = own.join(", "), more))
}

pub fn prepare_cargo_args<'a>(
    build_mode: &'a BuildMode,
    features: &'a [String],
    features_joined: &'a str,
    target: Option<&'a str>,
) -> Vec<&'a str> {
    let mut cargo_args = vec!["build", "--release"];
    match build_mode {
        BuildMode::Workspace => {
            cargo_args.push("--workspace");
        }
        BuildMode::PackageInWorkspace(pkg) => {
            cargo_args.push("-p");
            cargo_args.push(pkg);
        }
        BuildMode::SpecificBinary(name) => {
            cargo_args.push("--bin");
            cargo_args.push(name);
        }
        BuildMode::PackageBinary(pkg, name) => {
            cargo_args.extend(["-p", pkg.as_str(), "--bin", name.as_str()]);
        }
        BuildMode::Binaries(names, package) => {
            match package {
                Some(p) => cargo_args.extend(["-p", p.as_str()]),
                None => cargo_args.push("--workspace"),
            }
            for name in names {
                cargo_args.extend(["--bin", name.as_str()]);
            }
        }
        BuildMode::MultiBin | BuildMode::SinglePackage(_) => {
            // default build
        }
    }

    if !features.is_empty() {
        cargo_args.push("--features");
        cargo_args.push(features_joined);
    }

    if let Some(t) = target {
        cargo_args.push("--target");
        cargo_args.push(t);
    }

    cargo_args
}

/// The target a Rust job builds for. `i686-unknown-linux-gnu` is what the
/// installer of a 32-bit x86 userland asks for, not knowing the project's
/// language; a Rust program for it is built static with musl (its linker is
/// in the Rust image), which also needs no glibc of any version.
pub fn effective_target(job_target: Option<&str>) -> Option<&str> {
    match job_target {
        Some(crate::ctarget::I686) => Some("i686-unknown-linux-musl"),
        other => other,
    }
}

/// Target triple of a SWARog build. It is always given to cargo, also when the
/// job names none (then it is the guest image's own triple): with `--target`
/// cargo compiles build scripts and proc-macros separately from the target
/// crates, and only the latter get `--target` on rustc's command line, which
/// is what the image's `RUSTC_WRAPPER` (`plugins/swarog/rustc-wrapper`) goes by.
pub fn swarog_target(job_target: Option<&str>) -> &str {
    job_target.unwrap_or("x86_64-unknown-linux-gnu")
}

pub fn prepare_cargo_envs(
    base_envs: &HashMap<String, String>,
    rustflags: &str,
    target: Option<&str>,
) -> HashMap<String, String> {
    let mut envs = base_envs.clone();
    if !rustflags.is_empty() {
        envs.insert("RUSTFLAGS".to_string(), rustflags.to_string());
    }
    if let Some(t) = target {
        if let Some((env_var, linker_bin)) = crate::targets::linker_env_for_target(t) {
            envs.insert(env_var, linker_bin);
        }
    }
    envs
}

pub fn run_cargo_build(
    cargo_args: &[&str],
    envs: &HashMap<String, String>,
    build_dir: &std::path::Path,
    timeout_secs: u64,
) -> Result<std::process::Output, std::io::Error> {
    run_with_timeout("cargo", cargo_args, envs, build_dir, timeout_secs)
}

/// The cargo arguments of the server's own script: offline, locked, vendored
/// sources only.
fn guest_args(mode: &BuildMode, features: &[String], target: Option<&str>) -> Vec<String> {
    let features_joined = features.join(",");
    let mut args: Vec<String> = prepare_cargo_args(mode, features, &features_joined, target).into_iter().map(String::from).collect();
    args.extend(["--offline", "--locked", "--config", "source.crates-io.replace-with=\"vendored-sources\"", "--config"].map(String::from));
    args.push(format!("source.vendored-sources.directory=\"{}\"", crate::sandbox::GUEST_VENDOR));
    args
}

/// What the script gives back.
fn guest_collect(mode: &BuildMode) -> Collect {
    match mode {
        BuildMode::SpecificBinary(n) | BuildMode::PackageBinary(_, n) | BuildMode::SinglePackage(n) => Collect::Single(n.clone()),
        // cargo builds only the named binaries: all it built is returned.
        _ => Collect::Multi,
    }
}

/// The same build in the words of the protocol, for the program of a plugin,
/// which makes cargo's arguments itself. The plugin's own tests compare them
/// with [`guest_args`] (`formats/plugin/tests/samples/rust-requests.json`).
fn request(mode: &BuildMode, features: &[String], target: Option<&str>, job_type: &str, env: &HashMap<String, String>) -> Build {
    use crate::sandbox::{GUEST_META, GUEST_OUT, GUEST_SRC, GUEST_VENDOR};
    let (programs, package, workspace) = match mode {
        BuildMode::Workspace => (Vec::new(), None, true),
        BuildMode::PackageInWorkspace(p) => (Vec::new(), Some(p.clone()), false),
        BuildMode::SpecificBinary(b) => (vec![b.clone()], None, false),
        BuildMode::PackageBinary(p, b) => (vec![b.clone()], Some(p.clone()), false),
        BuildMode::MultiBin | BuildMode::SinglePackage(_) => (Vec::new(), None, false),
        BuildMode::Binaries(names, p) => (names.clone(), p.clone(), p.is_none()),
    };
    Build {
        protocol: koval_plugin_format::manifest::PROTOCOL,
        command: "build".to_string(),
        src: GUEST_SRC.to_string(),
        source_dir: None,
        detected: "Cargo.toml".to_string(),
        out: GUEST_OUT.to_string(),
        meta: GUEST_META.to_string(),
        fetched: Some(GUEST_VENDOR.to_string()),
        target: target.map(str::to_string),
        mode: super::mode_of(job_type),
        programs,
        return_only: match guest_collect(mode) {
            Collect::Single(name) => Some(name),
            Collect::Multi => None,
        },
        package,
        workspace,
        features: features.to_vec(),
        options: Default::default(),
        env: env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
    }
}

/// One cargo build in a microVM, with or without SWARog. Every path handed to
/// the guest is a guest path.
fn run_in_vm(
    cfg: &Config,
    v: &VmJob,
    mode: &crate::backend::rust::BuildMode,
    vendor_dir: &Path,
    vm_id: &str,
    with_swarog: bool,
) -> Result<VmRun, RunError> {
    use crate::sandbox::{Guest, VmBuild, GUEST_META};

    let target = if with_swarog { Some(swarog_target(v.job.target.as_deref())) } else { v.job.target.as_deref() };

    // 1. Flags and environment with guest paths.
    let mut flags = v.rustflags.to_string();
    let mut meta_files = Vec::new();
    if let Some(p) = v.pgo_merged {
        flags = flags.replace(&*p.to_string_lossy(), &format!("{}/merged.profdata", GUEST_META));
        meta_files.push(("merged.profdata".to_string(), p.to_path_buf()));
    }
    let mut env = v.build_config.env.clone();
    add_hardware_json(v, &mut env, &mut meta_files).map_err(RunError::infrastructure)?;
    let mut env = prepare_cargo_envs(&env, &flags, target);
    if with_swarog {
        env.extend(v.swarog.ok_or_else(|| "SWARog build without a plan".to_string())?.pass_env());
    }
    env.insert("SOURCE_DATE_EPOCH".to_string(), v.source_date_epoch.to_string());

    // 2. What cargo is asked for: arguments for the server's script, or a request.
    let features = &v.build_config.features;
    let args = guest_args(mode, features, target);
    let request = cfg.entry.is_some().then(|| request(mode, features, target, &v.job.job_type, &env));
    let run = crate::sandbox::run_build(
        cfg,
        &VmBuild {
            guest: Guest::Rust,
            job_id: vm_id,
            src: v.build_dir,
            vendor: Some(vendor_dir),
            fetched: None,
            meta_files,
            env: &env,
            cargo_args: &args,
            collect: guest_collect(mode),
            target,
            timeout_secs: v.timeout_secs,
            time_travel: v.time_travel,
            ext_link: None,
            request,
        },
    );
    finish_vm_run(cfg, v, vm_id, with_swarog, run, koval_lang::known!("Cargo compilation"))
}

#[cfg(test)]
#[path = "rust_guest_tests.rs"]
mod guest_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_build_mode_workspace() {
        let toml = r#"
            [workspace]
            members = ["crate1", "crate2"]
        "#;
        let mode = detect_build_mode(toml, None, None).unwrap();
        assert_eq!(mode, BuildMode::Workspace);
    }

    #[test]
    fn test_detect_build_mode_workspace_with_specific_binary() {
        let toml = r#"
            [workspace]
            members = ["crate1", "crate2"]
        "#;
        let mode = detect_build_mode(toml, Some("server"), None).unwrap();
        assert_eq!(mode, BuildMode::SpecificBinary("server".to_string()));
    }

    #[test]
    fn test_detect_build_mode_workspace_with_package() {
        let toml = r#"
            [workspace]
            members = ["crate1", "crate2"]
        "#;
        let mode = detect_build_mode(toml, None, Some("crate1")).unwrap();
        assert_eq!(mode, BuildMode::PackageInWorkspace("crate1".to_string()));
    }

    #[test]
    fn test_detect_build_mode_workspace_with_package_and_specific_binary() {
        let toml = r#"
            [workspace]
            members = ["crate1", "crate2"]
        "#;
        let mode = detect_build_mode(toml, Some("server"), Some("crate1")).unwrap();
        assert_eq!(mode, BuildMode::PackageBinary("crate1".to_string(), "server".to_string()));
    }

    #[test]
    fn test_detect_build_mode_single_package() {
        let toml = r#"
            [package]
            name = "myapp"
            version = "0.1.0"
        "#;
        let mode = detect_build_mode(toml, None, None).unwrap();
        assert_eq!(mode, BuildMode::SinglePackage("myapp".to_string()));
    }

    #[test]
    fn test_detect_build_mode_single_package_with_specific_binary() {
        let toml = r#"
            [package]
            name = "myapp"
            version = "0.1.0"
        "#;
        let mode = detect_build_mode(toml, Some("alt"), None).unwrap();
        assert_eq!(mode, BuildMode::SpecificBinary("alt".to_string()));
    }

    #[test]
    fn test_detect_build_mode_multibin() {
        let toml = r#"
            [package]
            name = "myapp"
            version = "0.1.0"

            [[bin]]
            name = "bin1"
            path = "src/bin1.rs"

            [[bin]]
            name = "bin2"
            path = "src/bin2.rs"
        "#;
        let mode = detect_build_mode(toml, None, None).unwrap();
        assert_eq!(mode, BuildMode::MultiBin);
    }

    #[test]
    fn test_detect_build_mode_multibin_with_specific_binary() {
        let toml = r#"
            [package]
            name = "myapp"
            version = "0.1.0"

            [[bin]]
            name = "bin1"
            path = "src/bin1.rs"

            [[bin]]
            name = "bin2"
            path = "src/bin2.rs"
        "#;
        let mode = detect_build_mode(toml, Some("bin1"), None).unwrap();
        assert_eq!(mode, BuildMode::SpecificBinary("bin1".to_string()));
    }

    #[test]
    fn test_detect_build_mode_malformed() {
        let toml = r#"
            [package
            name = "myapp"
        "#;
        let res = detect_build_mode(toml, None, None);
        assert!(res.is_err());
    }

    #[test]
    fn test_detect_build_mode_single_explicit_bin() {
        let toml = r#"
            [package]
            name = "myapp"
            version = "0.1.0"

            [[bin]]
            name = "custom-bin-name"
            path = "src/main.rs"
        "#;
        let mode = detect_build_mode(toml, None, None).unwrap();
        assert_eq!(mode, BuildMode::MultiBin);
    }

    #[test]
    fn test_cargo_prepare_target() {
        // Test argument preparation with target
        let mode = BuildMode::Workspace;
        let features = vec!["feat1".to_string()];
        let feat_str = "feat1";
        let args = prepare_cargo_args(&mode, &features, feat_str, Some("aarch64-unknown-linux-gnu"));
        assert_eq!(args, vec!["build", "--release", "--workspace", "--features", "feat1", "--target", "aarch64-unknown-linux-gnu"]);

        // Test argument preparation without target
        let args_no_target = prepare_cargo_args(&mode, &features, feat_str, None);
        assert_eq!(args_no_target, vec!["build", "--release", "--workspace", "--features", "feat1"]);

        // Test environment preparation with target
        let mut base_envs = HashMap::new();
        base_envs.insert("SOME_VAR".to_string(), "val".to_string());
        let envs = prepare_cargo_envs(&base_envs, "-C target-feature=+avx2", Some("aarch64-unknown-linux-gnu"));
        assert_eq!(envs.get("SOME_VAR").unwrap(), "val");
        assert_eq!(envs.get("RUSTFLAGS").unwrap(), "-C target-feature=+avx2");
        assert_eq!(envs.get("CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER").unwrap(), "aarch64-linux-gnu-gcc");

        // Test environment preparation without target
        let envs_no_target = prepare_cargo_envs(&base_envs, "-C target-feature=+avx2", None);
        assert_eq!(envs_no_target.get("CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER"), None);
    }

    /// What the server's own script is given and what a plugin is asked for, for
    /// every kind of build. The file is the plugin's test too: it has to make
    /// the same arguments of each request. `KOVAL_WRITE_SAMPLES=1` writes it.
    #[test]
    fn the_request_says_what_the_arguments_say() {
        use crate::sandbox::Collect;
        let s = |v: &str| v.to_string();
        let modes = [
            BuildMode::Workspace,
            BuildMode::PackageInWorkspace(s("tool")),
            BuildMode::SpecificBinary(s("x")),
            BuildMode::PackageBinary(s("tool"), s("x")),
            BuildMode::MultiBin,
            BuildMode::SinglePackage(s("app")),
            BuildMode::Binaries(vec![s("x")], None),
            BuildMode::Binaries(vec![s("x"), s("y")], None),
            BuildMode::Binaries(vec![s("x"), s("y")], Some(s("tool"))),
        ];
        let env = HashMap::from([(s("RUSTFLAGS"), s("-C opt-level=3 -C target-feature=+avx")), (s("SOURCE_DATE_EPOCH"), s("1700000000"))]);
        let mut cases = Vec::new();
        for mode in &modes {
            for features in [vec![], vec![s("fast")], vec![s("fast"), s("tool/simd")]] {
                for target in [None, Some("x86_64-unknown-linux-gnu"), Some("wasm32-unknown-unknown")] {
                    let (collect, name) = match guest_collect(mode) {
                        Collect::Single(n) => ("single", n),
                        Collect::Multi => ("multi", String::new()),
                    };
                    cases.push(serde_json::json!({
                        "request": request(mode, &features, target, "standard", &env),
                        "args": guest_args(mode, &features, target),
                        "collect": [collect, name, target.unwrap_or("")],
                    }));
                }
            }
        }
        let lines: Vec<String> = cases.iter().map(|c| c.to_string()).collect();
        let distinct: std::collections::BTreeSet<String> = cases.iter().map(|c| c["request"].to_string()).collect();
        assert_eq!(distinct.len(), cases.len(), "two kinds of build with one request");
        let text = format!("[\n{}\n]\n", lines.join(",\n"));
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formats/plugin/tests/samples/rust-requests.json");
        if std::env::var_os("KOVAL_WRITE_SAMPLES").is_some() {
            std::fs::write(&file, &text).unwrap();
        }
        assert_eq!(std::fs::read_to_string(file).unwrap(), text);
    }

    #[test]
    fn test_pgo_rustflags_injection() {
        let base_flags = "-C target-cpu=native";
        let mut rustflags = base_flags.to_string();
        let inst_flags = ["-C".to_string(), "profile-generate=/tmp/pgo/job1".to_string()];
        if !rustflags.is_empty() {
            rustflags.push(' ');
        }
        rustflags.push_str(&inst_flags.join(" "));
        assert_eq!(rustflags, "-C target-cpu=native -C profile-generate=/tmp/pgo/job1");

        let mut rustflags_opt = base_flags.to_string();
        let opt_flags = ["-C".to_string(), "profile-use=/tmp/pgo/job1/merged.profdata".to_string(), "-C".to_string(), "llvm-args=-pgo-warn-missing-function".to_string()];
        if !rustflags_opt.is_empty() {
            rustflags_opt.push(' ');
        }
        rustflags_opt.push_str(&opt_flags.join(" "));
        assert_eq!(rustflags_opt, "-C target-cpu=native -C profile-use=/tmp/pgo/job1/merged.profdata -C llvm-args=-pgo-warn-missing-function");
    }

    /// A project on disk: `(path, content)`.
    fn project(files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("koval_pkg_{}", uuid::Uuid::new_v4()));
        for (path, content) in files {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, content).unwrap();
        }
        dir
    }

    fn manifest(name: &str, more: &str) -> String {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{more}")
    }

    /// A root package `app` that is also a workspace with a member `tool`.
    fn root_and_member() -> std::path::PathBuf {
        project(&[
            ("Cargo.toml", &manifest("app", "[workspace]\nmembers = [\"tool\"]\n")),
            ("src/main.rs", "fn main() {}\n"),
            ("tool/Cargo.toml", &manifest("tool", "")),
            ("tool/src/main.rs", "fn main() {}\n"),
            ("Cargo.lock", "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n"),
        ])
    }

    /// The cargo arguments for a request, or the refusal.
    fn args_for(dir: &Path, binary: Option<&str>, package: Option<&str>) -> Result<String, String> {
        let Some(Detection::Rust(mode)) = RustBackend.detect(dir, "Cargo.toml", binary, package)? else { panic!("not a Rust project") };
        Ok(prepare_cargo_args(&mode, &[], "", None).join(" "))
    }

    #[test]
    fn the_requested_package_is_what_cargo_is_asked_for() {
        let dir = root_and_member();
        assert_eq!(args_for(&dir, None, Some("tool")).unwrap(), "build --release -p tool");
        assert_eq!(args_for(&dir, None, Some("app")).unwrap(), "build --release -p app");
        assert_eq!(args_for(&dir, Some("x"), Some("tool")).unwrap(), "build --release -p tool --bin x");
        assert_eq!(args_for(&dir, Some("x"), None).unwrap(), "build --release --bin x");
        assert_eq!(args_for(&dir, None, None).unwrap(), "build --release");

        let mut several = RustBackend.detect(&dir, "Cargo.toml", None, Some("tool")).unwrap().unwrap();
        several.select_binaries(&["x".into(), "y".into()], Some("tool"));
        let Detection::Rust(mode) = several else { panic!() };
        assert_eq!(prepare_cargo_args(&mode, &[], "", None).join(" "), "build --release -p tool --bin x --bin y");
        std::fs::remove_dir_all(dir).ok();

        let single = project(&[
            ("Cargo.toml", &manifest("solo", "[[bin]]\nname = \"a\"\npath = \"a.rs\"\n")),
            ("Cargo.lock", "version = 4\n\n[[package]]\nname = \"solo\"\nversion = \"0.1.0\"\n"),
        ]);
        assert_eq!(args_for(&single, None, Some("solo")).unwrap(), "build --release -p solo");
        assert_eq!(args_for(&single, Some("a"), Some("solo")).unwrap(), "build --release -p solo --bin a");
        std::fs::remove_dir_all(single).ok();
    }

    #[test]
    fn a_package_the_project_does_not_have_is_refused() {
        let dir = root_and_member();
        for binary in [None, Some("tool")] {
            let e = args_for(&dir, binary, Some("nope")).unwrap_err();
            assert_eq!(e, "package \"nope\" is not in this project's Cargo.lock; the project's own packages are: app, tool");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// Whatever the lock holds is passed to cargo (path dependencies that are
    /// not members and registry dependencies too); without a lock, anything.
    #[test]
    fn the_lock_says_which_packages_there_are() {
        let lock = "version = 4\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"near\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"itoa\"\nversion = \"1.0.11\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
        let dir = project(&[("Cargo.toml", "[workspace]\n"), ("Cargo.lock", lock)]);
        for name in ["fx", "near", "itoa"] {
            assert_eq!(args_for(&dir, None, Some(name)).unwrap(), format!("build --release -p {name}"));
        }
        let e = args_for(&dir, None, Some("nope")).unwrap_err();
        assert!(e.ends_with("the project's own packages are: fx, near"), "{e}");
        std::fs::remove_dir_all(dir).ok();

        for files in [vec![("Cargo.toml", "[workspace]\n")], vec![("Cargo.toml", "[workspace]\n"), ("Cargo.lock", "[[package")]] {
            let dir = project(&files);
            assert_eq!(args_for(&dir, None, Some("maybe")).unwrap(), "build --release -p maybe");
            std::fs::remove_dir_all(dir).ok();
        }
    }

    /// The archive of a build holds the program that was asked for.
    #[test]
    fn the_archive_holds_the_program_of_the_requested_package() {
        for binary in [None, Some("tool")] {
            let dir = root_and_member();
            let detection = RustBackend.detect(&dir, "Cargo.toml", binary, Some("tool")).unwrap().unwrap();
            let built = RustBackend.build(&BuildRequest {
                src: &dir,
                detection: &detection,
                flags: "",
                features: &[],
                env: &HashMap::new(),
                target: None,
                artifacts_dir: &dir,
                archive_name: "out.tar.gz",
                timeout_secs: 120,
            });
            let archive = built.unwrap_or_else(|e| panic!("{e:?}")).archive_path;
            let list = std::process::Command::new("tar").arg("-tzf").arg(archive).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&list.stdout), "tool\n", "binary = {binary:?}");
            std::fs::remove_dir_all(dir).ok();
        }
    }

    #[test]
    fn test_compilation_timeout_case_28() {
        use uuid::Uuid;
        let temp_dir = std::env::temp_dir().join(format!("timeout_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(temp_dir.join("src")).unwrap();

        std::fs::write(
            temp_dir.join("Cargo.toml"),
            r#"[package]
name = "timeout_test"
version = "0.1.0"
"#
        ).unwrap();

        std::fs::write(
            temp_dir.join("src/main.rs"),
            "fn main() {}"
        ).unwrap();

        std::fs::write(
            temp_dir.join("build.rs"),
            r#"fn main() {
    std::thread::sleep(std::time::Duration::from_secs(10));
}"#
        ).unwrap();

        let start = std::time::Instant::now();
        let build_config_env = HashMap::new();
        let res = run_cargo_build(&["build", "--release"], &build_config_env, &temp_dir, 1);
        let duration = start.elapsed();

        assert!(res.is_err());
        let err = res.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(duration < std::time::Duration::from_secs(5));

        std::fs::remove_dir_all(&temp_dir).ok();
    }
}
