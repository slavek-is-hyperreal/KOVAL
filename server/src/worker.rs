use chrono::Utc;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::Receiver;

use crate::db;
use crate::forge::{self, KovalToml};
use crate::queue::Job;

pub struct BuildWorker {
    conn: Arc<Mutex<Connection>>,
    receiver: Receiver<Job>,
    artifacts_dir: PathBuf,
}

impl BuildWorker {
    pub fn new(
        conn: Arc<Mutex<Connection>>,
        receiver: Receiver<Job>,
        artifacts_dir: PathBuf,
    ) -> Self {
        // Ensure artifacts directory exists
        std::fs::create_dir_all(&artifacts_dir).ok();
        Self {
            conn,
            receiver,
            artifacts_dir,
        }
    }

    /// Starts the background build processing loop
    pub fn start(mut self) {
        let limit = max_concurrent_builds(std::env::var("KOVAL_MAX_CONCURRENT_BUILDS").ok().as_deref());
        let slots = Arc::new(tokio::sync::Semaphore::new(limit));
        tokio::spawn(async move {
            while let Some(job) = self.receiver.recv().await {
                // Wait for a free build slot before starting the next job, so
                // the number of simultaneous builds is bounded.
                let permit = match slots.clone().acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => break,
                };
                let conn_clone = self.conn.clone();
                let artifacts_dir_clone = self.artifacts_dir.clone();

                // Process each job in a separate blocking task to ensure it doesn't block tokio executor threads
                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    if let Err(e) = process_job(&conn_clone, job, &artifacts_dir_clone) {
                        eprintln!("Error processing build job: {:?}", e);
                    }
                });
            }
        });
    }
}

/// Number of builds that may run at the same time (`KOVAL_MAX_CONCURRENT_BUILDS`,
/// default 1, minimum 1).
pub fn max_concurrent_builds(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(1)
}

pub fn process_job(
    conn_mutex: &Arc<Mutex<Connection>>,
    job: Job,
    artifacts_dir: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let now_str = Utc::now().to_rfc3339();

    // 1. Transition state in DB: building
    {
        let conn = conn_mutex.lock().unwrap();
        db::update_job_status(&conn, &job.id, "building", Some(&now_str), None, None)?;
    }

    // Define temporary build path
    let build_dir = build_dir_for(&job.id);
    // Server-written metadata (e.g. hardware.json) lives outside the
    // untrusted checkout so that repository symlinks cannot redirect writes.
    let meta_dir = meta_dir_for(&job.id);
    cleanup_job_dirs(&build_dir, &meta_dir);

    // Helper closure to fail the job and update DB
    let fail_job = |err_msg: &str| -> Result<(), Box<dyn std::error::Error>> {
        let finished_str = Utc::now().to_rfc3339();
        let webhooks = {
            let conn = conn_mutex.lock().unwrap();
            db::get_webhooks_delivery_info(&conn, job.token_id).ok().unwrap_or_default()
        };

        {
            let conn = conn_mutex.lock().unwrap();
            db::update_job_status(&conn, &job.id, "failed", None, Some(&finished_str), Some(err_msg))?;
        }

        cleanup_job_dirs(&build_dir, &meta_dir);

        // Trigger Webhook Delivery
        let payload = schema::WebhookPayload {
            job_id: job.id.clone(),
            status: "failed".to_string(),
            finished_at: Some(finished_str),
            project: job.project.clone(),
            sha256: None,
        };

        if !webhooks.is_empty() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    crate::webhook::deliver(payload, webhooks).await;
                });
            } else {
                eprintln!("Failed to get Tokio handle for webhook delivery");
            }
        }

        Ok(())
    };

    // 1.5. Validate Project URL
    if let Err(err) = validate_project_url(&job.project) {
        return fail_job(&err);
    }

    // 2. Validate git_ref before any network access
    if let Err(err) = validate_git_ref(&job.git_ref) {
        return fail_job(&err);
    }

    // 3. Fetch the requested branch/tag/commit and resolve it to a commit SHA
    let resolved_sha = match fetch_source(&job.project, &job.git_ref, &build_dir) {
        Ok(sha) => sha,
        Err(err) => return fail_job(&err),
    };

    // 4. Parse koval.toml and evaluate Build Configuration
    let config = match read_project_file(&build_dir.join("koval.toml")) {
        Ok(Some(content)) => match toml::from_str::<KovalToml>(&content) {
            Ok(parsed) => parsed,
            Err(err) => return fail_job(&format!("Failed to parse koval.toml: {}", err.message())),
        },
        Ok(None) => KovalToml::default(),
        Err(err) => return fail_job(&err),
    };

    let build_config = forge::build_config(&job.hardware, &config);

    // 5. Parse and determine build mode
    let cargo_toml_content = match read_project_file(&build_dir.join("Cargo.toml")) {
        Ok(Some(c)) => c,
        Ok(None) => return fail_job("Cargo.toml not found in project repository root"),
        Err(err) => return fail_job(&err),
    };

    let build_mode = match detect_build_mode(&cargo_toml_content, job.binary.as_deref(), job.package.as_deref()) {
        Ok(mode) => mode,
        Err(err) => return fail_job(&err),
    };

    // 6. Run Cargo Build compilation based on build mode
    let mut rustflags = build_config.rustflags.clone();
    let mut pgo_profile_sha256: Option<String> = None;
    if job.job_type == "pgo_instrument" {
        let inst_flags = crate::pgo::instrument_flags(&job.id, artifacts_dir);
        if !rustflags.is_empty() {
            rustflags.push(' ');
        }
        rustflags.push_str(&inst_flags.join(" "));
    } else if job.job_type == "pgo_optimize" {
        let pgo_source_id = match &job.pgo_source_job_id {
            Some(id) => id,
            None => return fail_job("PGO optimize job missing source instrumentation job ID"),
        };

        let profile = {
            let conn = conn_mutex.lock().unwrap();
            db::get_pgo_profile(&conn, pgo_source_id)
        };

        let profile = match profile {
            Ok(Some(p)) => p,
            Ok(None) => return fail_job(&format!("No PGO profile record found for source job ID: {}", pgo_source_id)),
            Err(e) => return fail_job(&format!("Database error querying PGO profile: {}", e)),
        };

        let merged_path_str = match &profile.merged_path {
            Some(path) => path,
            None => return fail_job(&format!("PGO source job {} profile data has not been merged", pgo_source_id)),
        };

        let merged_path = std::path::PathBuf::from(merged_path_str);
        if !merged_path.exists() {
            return fail_job(&format!("Merged profile data at {} does not exist", merged_path.display()));
        }

        pgo_profile_sha256 = match sha256_file(&merged_path) {
            Ok(h) => Some(h),
            Err(e) => return fail_job(&format!("Failed to hash merged PGO profile: {}", e)),
        };

        let opt_flags = crate::pgo::optimize_flags(&merged_path);
        if !rustflags.is_empty() {
            rustflags.push(' ');
        }
        rustflags.push_str(&opt_flags.join(" "));
    }

    // 5.5. Build cache lookup, keyed on the resolved commit and the
    // effective build configuration (not on mutable request fields).
    let tool_versions = toolchain_versions(&build_dir);
    let cache_key = {
        let input = crate::cache::CacheKeyInput {
            backend: "rust",
            tool_versions: &tool_versions,
            job_type: &job.job_type,
            pgo_profile_sha256: pgo_profile_sha256.as_deref(),
            project: &job.project,
            resolved_commit: &resolved_sha,
            rustflags: &build_config.rustflags,
            features: build_config.features.iter().map(|s| s.as_str()).collect(),
            env: build_config.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect(),
            hardware: crate::cache::normalize_hardware(&job.hardware),
            target: job.target.as_deref(),
            binary: job.binary.as_deref(),
            package: job.package.as_deref(),
        };
        crate::cache::compute_cache_key(&input)
    };
    let cacheable = crate::cache::is_cacheable_job_type(&job.job_type);

    if cacheable {
        let cached = {
            let conn = conn_mutex.lock().unwrap();
            lookup_cached_artifact(&conn, &cache_key)
        };
        if let Some((cached_path, cached_sha)) = cached {
            // Serve a copy under this job's own id, so that job ids of other
            // tokens are never handed out.
            let archive_path = artifacts_dir.join(format!("{}.tar.gz", job.id));
            if std::fs::copy(&cached_path, &archive_path).is_ok() {
                let file_size = archive_path.metadata()?.len();
                cleanup_job_dirs(&build_dir, &meta_dir);
                return finish_job_done(conn_mutex, &job, &archive_path, file_size, cached_sha, None);
            }
        }
    }

    let features_joined = build_config.features.join(",");
    let cargo_args = prepare_cargo_args(
        &build_mode,
        &build_config.features,
        &features_joined,
        job.target.as_deref(),
    );
    let mut build_env = build_config.env.clone();
    let hardware_json_path = meta_dir.join("hardware.json");
    // Build scripts see the same normalized profile that the cache key covers:
    // benchmark-noise fields (bandwidth, latency, disk speed) are zeroed.
    if let Ok(serialized) = serde_json::to_string_pretty(&crate::cache::normalize_hardware(&job.hardware)) {
        if std::fs::create_dir_all(&meta_dir).is_ok() && std::fs::write(&hardware_json_path, serialized).is_ok() {
            build_env.insert("KOVAL_HARDWARE_JSON".to_string(), hardware_json_path.to_string_lossy().to_string());
        }
    }
    let envs = prepare_cargo_envs(&build_env, &rustflags, job.target.as_deref());

    let timeout_secs = std::env::var("KOVAL_BUILD_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(3600);

    let build_output = run_cargo_build(&cargo_args, &envs, &build_dir, timeout_secs);

    let build_success = match build_output {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            let stderr_msg = String::from_utf8_lossy(&output.stderr);
            let truncated_stderr = truncate_stderr(&stderr_msg);
            let full_err = format!("Cargo compilation failed:\n{}", truncated_stderr);
            return fail_job(&full_err);
        }
        Err(err) => return fail_job(&format!("Cargo system execution failed: {}", err)),
    };

    if build_success {
        // 7. Find binaries and compress into tar.gz
        let archive_filename = format!("{}.tar.gz", job.id);
        let archive_path = artifacts_dir.join(&archive_filename);
        let release_dir = match &job.target {
            Some(t) => build_dir.join("target").join(t).join("release"),
            None => build_dir.join("target").join("release"),
        };

        match &build_mode {
            BuildMode::Workspace | BuildMode::PackageInWorkspace(_) | BuildMode::MultiBin => {
                let mut binaries = Vec::new();
                let dir_entries = match std::fs::read_dir(&release_dir) {
                    Ok(entries) => entries,
                    Err(err) => return fail_job(&format!("Failed to read target/release/ directory: {}", err)),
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
                            let is_wasm_target = job.target.as_deref() == Some("wasm32-unknown-unknown");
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
                    return fail_job(&format!("Build succeeded but no executable binaries found in release directory: {}", release_dir.display()));
                }

                // Compress workspace binaries using local tar utility
                let archive_str = archive_path.to_str()
                    .ok_or("Invalid archive path: non-UTF8")?
                    .to_string();
                let release_str = release_dir.to_str()
                    .ok_or("Invalid release dir: non-UTF8")?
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
                        .ok_or("Invalid binary filename: non-UTF8")?
                        .to_string();
                    tar_args.push(name);
                }

                let tar_refs: Vec<&str> = tar_args.iter().map(|s| s.as_str()).collect();
                let tar_status = run_with_timeout("tar", &tar_refs, &HashMap::new(), artifacts_dir, 600);

                match tar_status {
                    Ok(out) if out.status.success() => {}
                    _ => return fail_job("Failed to compress and package target compilation binaries"),
                }
            }
            BuildMode::SpecificBinary(name) | BuildMode::SinglePackage(name) => {
                let is_wasm_target = job.target.as_deref() == Some("wasm32-unknown-unknown");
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
                    return fail_job(&format!(
                        "Cargo succeeded but binary not found at {}",
                        binary_path.display()
                    ));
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
                    _ => return fail_job("Failed to compress and package target compilation binary"),
                }
            }
        }

        // 8. Calculate SHA256 of the created artifact
        let sha256_hash = sha256_file(&archive_path)?;
        let file_size = archive_path.metadata()?.len();

        // 9. Store artifact record (and cache entry), transition to done
        cleanup_job_dirs(&build_dir, &meta_dir);
        let cache_entry = if cacheable { Some(cache_key.as_str()) } else { None };
        return finish_job_done(conn_mutex, &job, &archive_path, file_size, sha256_hash, cache_entry);
    }

    // 10. Clean up workspace directory
    cleanup_job_dirs(&build_dir, &meta_dir);
    Ok(())
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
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

/// Returns (artifact path, sha256) of a finished cached build, if any.
fn lookup_cached_artifact(conn: &Connection, cache_key: &str) -> Option<(PathBuf, String)> {
    let job_id = db::get_cache_entry(conn, cache_key).ok()??;
    let status = db::get_job_status(conn, &job_id).ok()??;
    if status.status != "done" {
        return None;
    }
    let (file_path, _, sha) = db::get_artifact(conn, &job_id).ok()??;
    let path = PathBuf::from(file_path);
    if path.is_file() {
        Some((path, sha))
    } else {
        None
    }
}

fn finish_job_done(
    conn_mutex: &Arc<Mutex<Connection>>,
    job: &Job,
    archive_path: &Path,
    file_size: u64,
    sha256_hash: String,
    cache_key: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let finished_str = Utc::now().to_rfc3339();
    let webhooks = {
        let conn = conn_mutex.lock().unwrap();
        db::get_webhooks_delivery_info(&conn, job.token_id).ok().unwrap_or_default()
    };

    {
        let conn = conn_mutex.lock().unwrap();
        db::insert_artifact(&conn, &job.id, &archive_path.to_string_lossy(), file_size, &sha256_hash)?;
        if let Some(key) = cache_key {
            db::insert_cache_entry(&conn, key, &job.id, &finished_str)?;
        }
        db::update_job_status(&conn, &job.id, "done", None, Some(&finished_str), None)?;
    }

    let payload = schema::WebhookPayload {
        job_id: job.id.clone(),
        status: "done".to_string(),
        finished_at: Some(finished_str),
        project: job.project.clone(),
        sha256: Some(sha256_hash),
    };

    if !webhooks.is_empty() {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                crate::webhook::deliver(payload, webhooks).await;
            });
        } else {
            eprintln!("Failed to get Tokio handle for webhook delivery");
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum BuildMode {
    Workspace,
    PackageInWorkspace(String),
    SpecificBinary(String),
    MultiBin,
    SinglePackage(String),
}

pub fn detect_build_mode(
    cargo_toml_content: &str,
    binary: Option<&str>,
    package: Option<&str>,
) -> Result<BuildMode, String> {
    if let Some(bin_name) = binary {
        return Ok(BuildMode::SpecificBinary(bin_name.to_string()));
    }

    let value: toml::Value = toml::from_str(cargo_toml_content)
        .map_err(|e| format!("Failed to parse Cargo.toml: {}", e))?;

    let is_workspace = value.get("workspace").is_some();
    let is_package = value.get("package").is_some();

    if is_workspace && !is_package {
        if let Some(pkg_name) = package {
            Ok(BuildMode::PackageInWorkspace(pkg_name.to_string()))
        } else {
            Ok(BuildMode::Workspace)
        }
    } else if is_package {
        let name = value
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .ok_or_else(|| "Missing name field under [package] in Cargo.toml".to_string())?;

        let bin_sections = value.get("bin").and_then(|b| b.as_array());
        let has_multiple_bins = if let Some(bins) = bin_sections {
            !bins.is_empty()
        } else {
            false
        };

        if has_multiple_bins {
            Ok(BuildMode::MultiBin)
        } else {
            Ok(BuildMode::SinglePackage(name.to_string()))
        }
    } else {
        Err("Cargo.toml has neither a [package] nor a root [workspace] section".to_string())
    }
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

/// Environment variables inherited from the server process by build
/// commands. Everything else (database paths, admin tokens, secrets) is
/// cleared; per-job variables are passed explicitly via `envs`.
const INHERITED_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "CARGO_BUILD_JOBS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "GIT_SSL_CAINFO",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
];

pub fn run_with_timeout(
    program: &str,
    args: &[&str],
    envs: &HashMap<String, String>,
    dir: &std::path::Path,
    timeout_secs: u64,
) -> Result<std::process::Output, std::io::Error> {
    use tokio::io::AsyncReadExt;

    let execute = async {
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args).env_clear();
        for key in INHERITED_ENV {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.envs(envs)
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        // Own process group, so that a timeout also stops build scripts and
        // compiler subprocesses, not only the top-level command.
        #[cfg(unix)]
        cmd.process_group(0);

        let mut child = cmd.spawn()?;

        // Drain both pipes while waiting; otherwise a child that writes more
        // than a pipe buffer blocks forever.
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let mut stderr = child.stderr.take().expect("stderr is piped");
        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf).await;
            buf
        });
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf).await;
            buf
        });

        match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), child.wait()).await {
            Ok(Ok(status)) => {
                // A leftover grandchild could keep the pipes open; do not wait forever.
                let grace = std::time::Duration::from_secs(10);
                let stdout = tokio::time::timeout(grace, stdout_task)
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .unwrap_or_default();
                let stderr = tokio::time::timeout(grace, stderr_task)
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .unwrap_or_default();
                Ok(std::process::Output { status, stdout, stderr })
            }
            Ok(Err(e)) => Err(e),
            Err(_) => {
                #[cfg(unix)]
                if let Some(pid) = child.id() {
                    let _ = std::process::Command::new("kill")
                        .args(["-KILL", "--", &format!("-{}", pid)])
                        .status();
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
                stdout_task.abort();
                stderr_task.abort();
                Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "Build command timed out"))
            }
        }
    };

    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(execute),
        Err(_) => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(execute)
        }
    }
}

const MAX_PROJECT_FILE_BYTES: u64 = 1024 * 1024;

/// Reads a configuration file from the untrusted project checkout.
/// Returns Ok(None) if it does not exist. Symlinks, non-regular files and
/// oversized files are rejected, so a repository cannot make the server read
/// files outside the checkout.
pub fn read_project_file(path: &Path) -> Result<Option<String>, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("Failed to read {}", name)),
    };
    if !meta.file_type().is_file() {
        return Err(format!("{} must be a regular file (symlinks are not allowed)", name));
    }
    if meta.len() > MAX_PROJECT_FILE_BYTES {
        return Err(format!("{} is too large", name));
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|_| format!("Failed to read {}", name))
}

fn build_dir_for(job_id: &str) -> PathBuf {
    std::env::temp_dir().join(format!("koval_build_{}", job_id))
}

fn meta_dir_for(job_id: &str) -> PathBuf {
    std::env::temp_dir().join(format!("koval_meta_{}", job_id))
}

fn cleanup_job_dirs(build_dir: &Path, meta_dir: &Path) {
    std::fs::remove_dir_all(build_dir).ok();
    std::fs::remove_dir_all(meta_dir).ok();
}

/// Fetches `git_ref` (branch, tag or commit SHA) of `url` into `dest` and
/// returns the resolved commit SHA of the checked-out tree.
pub fn fetch_source(url: &str, git_ref: &str, dest: &Path) -> Result<String, String> {
    // A shallow `git clone` only contains the default branch tip, and
    // `git checkout -- <ref>` treats <ref> as a pathspec. Instead, fetch
    // exactly the requested ref (branch, tag or commit SHA) and detach on it.
    let timeout = fetch_timeout_secs();
    let dest_str = dest.to_string_lossy().to_string();
    let mut env = HashMap::new();
    env.insert("GIT_TERMINAL_PROMPT".to_string(), "0".to_string());
    let git = |args: &[&str]| -> bool {
        let mut full: Vec<&str> = vec!["-c", "protocol.ext.allow=never", "-C", &dest_str];
        full.extend_from_slice(args);
        run_with_timeout("git", &full, &env, dest, timeout)
            .map(|o| o.status.success())
            .unwrap_or(false)
    };

    std::fs::create_dir_all(dest)
        .map_err(|e| format!("Failed to create build directory: {}", e))?;

    if !git(&["init", "-q"]) {
        return Err("Failed to initialise build repository".to_string());
    }
    if !git(&["fetch", "-q", "--depth=1", "--no-tags", "--no-recurse-submodules", "--", url, git_ref]) {
        return Err(format!("Failed to fetch git ref: {}", git_ref));
    }
    if !git(&["-c", "advice.detachedHead=false", "checkout", "-q", "--detach", "FETCH_HEAD"]) {
        return Err(format!("Failed to checkout git ref: {}", git_ref));
    }

    resolve_head(dest)
}

fn fetch_timeout_secs() -> u64 {
    std::env::var("KOVAL_FETCH_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(600)
}

fn resolve_head(dest: &Path) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dest)
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .map_err(|e| format!("Failed to run git rev-parse: {}", e))?;
    if !output.status.success() {
        return Err("Failed to resolve checked-out commit".to_string());
    }
    let sha = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if sha.len() < 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Unexpected output from git rev-parse".to_string());
    }
    Ok(sha)
}

pub fn truncate_stderr(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().collect();
    let was_truncated_by_lines = lines.len() > 100;
    
    let line_truncated_str = if was_truncated_by_lines {
        lines[..100].join("\n")
    } else {
        stderr.to_string()
    };

    let char_count = line_truncated_str.chars().count();
    let was_truncated_by_chars = char_count > 4096;

    let final_str = if was_truncated_by_chars {
        line_truncated_str.chars().take(4096).collect::<String>()
    } else {
        line_truncated_str
    };

    if was_truncated_by_lines || was_truncated_by_chars {
        let mut truncated = final_str;
        if !truncated.ends_with('\n') {
            truncated.push('\n');
        }
        truncated.push_str("[... stderr truncated due to size limits ...]\n");
        truncated
    } else {
        final_str
    }
}

pub fn validate_git_ref(git_ref: &str) -> Result<(), String> {
    if git_ref.is_empty() {
        return Err("Invalid git_ref: empty".to_string());
    }
    if git_ref.len() > 256 {
        return Err("Invalid git_ref: too long".to_string());
    }
    if git_ref.starts_with('-') {
        return Err("Invalid git_ref: starts with '-'".to_string());
    }
    if git_ref.contains("..") {
        return Err("Invalid git_ref: contains '..'".to_string());
    }
    if git_ref.contains('\0') {
        return Err("Invalid git_ref: contains null bytes".to_string());
    }
    for c in git_ref.chars() {
        if !c.is_ascii_alphanumeric() && c != '-' && c != '.' && c != '_' && c != '/' {
            return Err(format!("Invalid git_ref: character '{}' not allowed", c));
        }
    }
    Ok(())
}

pub fn validate_project_url(url: &str) -> Result<(), String> {
    if url.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) {
        Ok(())
    } else {
        Err("Only https:// project URLs are permitted".to_string())
    }
}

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
        assert_eq!(mode, BuildMode::SpecificBinary("server".to_string()));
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

    #[test]
    fn test_git_ref_validation() {
        // Test case 8
        assert!(validate_git_ref("main").is_ok());
        // Test case 9
        assert!(validate_git_ref("v1.2.3").is_ok());
        // Test case 10
        assert!(validate_git_ref("feature/my-branch").is_ok());
        // Test case 11
        assert!(validate_git_ref("abc123def456").is_ok());
        // Test case 12
        assert!(validate_git_ref("--orphan").is_err());
        // Test case 13
        assert!(validate_git_ref("refs/../../../etc").is_err());
        // Test case 14
        assert!(validate_git_ref("").is_err());
        // Test case 15
        assert!(validate_git_ref(&"a".repeat(257)).is_err());
    }

    #[test]
    fn test_project_url_validation() {
        // Test case 1
        assert!(validate_project_url("https://github.com/user/repo").is_ok());
        // Test case 2
        assert!(validate_project_url("http://github.com/user/repo").is_err());
        // Test case 3
        assert!(validate_project_url("file:///etc/passwd").is_err());
        // Test case 4
        assert!(validate_project_url("git://github.com/user/repo").is_err());
        // Test case 5
        assert!(validate_project_url("ssh://user@host/repo").is_err());
        // Test case 6
        assert!(validate_project_url("").is_err());
        // Test case 7
        assert!(validate_project_url("not-a-url").is_err());
        // Check case-insensitivity
        assert!(validate_project_url("HTTPS://github.com/user/repo").is_ok());
    }

    fn make_two_branch_repo(root: &std::path::Path) -> (std::path::PathBuf, String, String) {
        use std::process::Command;
        let src = root.join("src_repo");
        std::fs::create_dir_all(&src).unwrap();
        let git = |args: &[&str]| {
            let st = Command::new("git").args(args).current_dir(&src).status().unwrap();
            assert!(st.success(), "git {:?} failed", args);
        };
        let head = || {
            let out = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&src).output().unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.name", "Test User"]);
        git(&["config", "user.email", "test@example.com"]);
        std::fs::write(src.join("file.txt"), b"main 1").unwrap();
        git(&["add", "file.txt"]);
        git(&["commit", "-q", "-m", "main 1"]);
        let first = head();
        std::fs::write(src.join("file.txt"), b"main 2").unwrap();
        git(&["commit", "-q", "-am", "main 2"]);
        git(&["checkout", "-q", "-b", "feature"]);
        std::fs::write(src.join("file.txt"), b"feature").unwrap();
        git(&["commit", "-q", "-am", "feature"]);
        let feature = head();
        git(&["checkout", "-q", "main"]);
        (src, first, feature)
    }

    #[test]
    fn test_fetch_source_resolves_branch_and_commit() {
        use uuid::Uuid;
        let root = std::env::temp_dir().join(format!("git_fetch_test_{}", Uuid::new_v4()));
        let (src, first_sha, feature_sha) = make_two_branch_repo(&root);
        let url = format!("file://{}", src.to_string_lossy());

        // Default branch by name.
        let d1 = root.join("d1");
        let sha = fetch_source(&url, "main", &d1).expect("fetching main must succeed");
        assert_eq!(std::fs::read_to_string(d1.join("file.txt")).unwrap(), "main 2");
        assert_eq!(sha.len(), 40);

        // Non-default branch.
        let d2 = root.join("d2");
        let sha = fetch_source(&url, "feature", &d2).expect("fetching feature must succeed");
        assert_eq!(sha, feature_sha);
        assert_eq!(std::fs::read_to_string(d2.join("file.txt")).unwrap(), "feature");

        // An older commit by full SHA.
        let d3 = root.join("d3");
        let sha = fetch_source(&url, &first_sha, &d3).expect("fetching a commit SHA must succeed");
        assert_eq!(sha, first_sha);
        assert_eq!(std::fs::read_to_string(d3.join("file.txt")).unwrap(), "main 1");

        // Unknown ref fails cleanly.
        let d4 = root.join("d4");
        assert!(fetch_source(&url, "no-such-branch", &d4).is_err());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn test_lookup_cached_artifact_requires_done_job_and_file() {
        use uuid::Uuid;
        let conn = db::init_db(":memory:").unwrap();
        let token_id = db::insert_token(&conn, "$2b$12$x", "t", "2026-12-17T00:00:00Z").unwrap();
        let hw = schema::HardwareProfile::default();
        db::insert_job(&conn, "job-a", token_id, "p", "main", &hw, "2026-12-17T00:00:00Z", "standard", None).unwrap();

        let dir = std::env::temp_dir().join(format!("koval_cache_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("job-a.tar.gz");
        std::fs::write(&archive, b"artifact").unwrap();
        db::insert_artifact(&conn, "job-a", &archive.to_string_lossy(), 8, "abc").unwrap();
        db::insert_cache_entry(&conn, "key", "job-a", "2026-12-17T00:00:00Z").unwrap();

        // Not done yet -> miss.
        assert!(lookup_cached_artifact(&conn, "key").is_none());

        db::update_job_status(&conn, "job-a", "done", None, Some("2026-12-17T00:01:00Z"), None).unwrap();
        let (path, sha) = lookup_cached_artifact(&conn, "key").expect("cache hit");
        assert_eq!(path, archive);
        assert_eq!(sha, "abc");

        // Unknown key -> miss; missing file -> miss.
        assert!(lookup_cached_artifact(&conn, "other").is_none());
        std::fs::remove_file(&archive).unwrap();
        assert!(lookup_cached_artifact(&conn, "key").is_none());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_validate_project_url_non_ascii_does_not_panic() {
        // Byte 8 falls inside a multi-byte character in both inputs.
        assert!(validate_project_url("https:/é").is_err());
        assert!(validate_project_url("aaaaaaaé/repo").is_err());
    }

    #[test]
    fn test_run_with_timeout_large_output_does_not_deadlock() {
        let dir = std::env::temp_dir();
        // ~1 MiB on stderr and stdout, far beyond a pipe buffer.
        let script = "head -c 1048576 /dev/zero | tr '\\0' x >&2; head -c 1048576 /dev/zero | tr '\\0' y";
        let out = run_with_timeout("sh", &["-c", script], &HashMap::new(), &dir, 20)
            .expect("command must finish well before the timeout");
        assert!(out.status.success());
        assert_eq!(out.stderr.len(), 1048576);
        assert_eq!(out.stdout.len(), 1048576);
    }

    #[test]
    fn test_run_with_timeout_does_not_leak_server_environment() {
        std::env::set_var("KOVAL_TEST_SERVER_SECRET", "do-not-leak");
        let dir = std::env::temp_dir();
        let mut envs = HashMap::new();
        envs.insert("KOVAL_EXPLICIT".to_string(), "ok".to_string());
        let out = run_with_timeout(
            "sh",
            &["-c", "test -z \"$KOVAL_TEST_SERVER_SECRET\" && test \"$KOVAL_EXPLICIT\" = ok"],
            &envs,
            &dir,
            20,
        )
        .unwrap();
        assert!(out.status.success(), "server environment leaked into build process");
    }

    #[cfg(unix)]
    #[test]
    fn test_read_project_file_rejects_symlinks() {
        use uuid::Uuid;
        let dir = std::env::temp_dir().join(format!("koval_symlink_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "token = \"s3cr3t\"").unwrap();
        let link = dir.join("koval.toml");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        assert!(read_project_file(&link).is_err(), "symlinked project file must be rejected");

        let regular = dir.join("Cargo.toml");
        std::fs::write(&regular, "[package]").unwrap();
        assert_eq!(read_project_file(&regular).unwrap().as_deref(), Some("[package]"));
        assert_eq!(read_project_file(&dir.join("missing.toml")).unwrap(), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_hardware_metadata_is_written_outside_the_checkout() {
        let build_dir = build_dir_for("job-x");
        let meta_dir = meta_dir_for("job-x");
        assert!(!meta_dir.starts_with(&build_dir));
        assert!(!build_dir.starts_with(&meta_dir));
    }

    #[test]
    fn test_max_concurrent_builds_parsing() {
        assert_eq!(max_concurrent_builds(None), 1);
        assert_eq!(max_concurrent_builds(Some("3")), 3);
        assert_eq!(max_concurrent_builds(Some("0")), 1);
        assert_eq!(max_concurrent_builds(Some("abc")), 1);
    }

    #[test]
    fn test_git_clone_depth() {
        use std::process::Command;
        use uuid::Uuid;

        let base_temp = std::env::temp_dir().join(format!("git_test_{}", Uuid::new_v4()));
        let src_dir = base_temp.join("src_repo");
        let dest_dir = base_temp.join("dest_repo");
        std::fs::create_dir_all(&src_dir).unwrap();

        let run_git = |args: &[&str], dir: &std::path::Path| {
            Command::new("git")
                .args(args)
                .current_dir(dir)
                .status()
                .unwrap();
        };

        run_git(&["init"], &src_dir);
        run_git(&["config", "user.name", "Test User"], &src_dir);
        run_git(&["config", "user.email", "test@example.com"], &src_dir);
        run_git(&["config", "init.defaultBranch", "main"], &src_dir);

        let file_path = src_dir.join("file.txt");
        std::fs::write(&file_path, b"version 1").unwrap();
        run_git(&["add", "file.txt"], &src_dir);
        run_git(&["commit", "-m", "commit 1"], &src_dir);

        std::fs::write(&file_path, b"version 2").unwrap();
        run_git(&["add", "file.txt"], &src_dir);
        run_git(&["commit", "-m", "commit 2"], &src_dir);

        let status = Command::new("git")
            .args(["clone", "--depth=1", &format!("file://{}", src_dir.to_string_lossy()), &dest_dir.to_string_lossy()])
            .status()
            .unwrap();
        assert!(status.success());

        let output = Command::new("git")
            .args(["rev-list", "--count", "HEAD"])
            .current_dir(&dest_dir)
            .output()
            .unwrap();
        let count_str = String::from_utf8(output.stdout).unwrap();
        let count: usize = count_str.trim().parse().unwrap();
        assert_eq!(count, 1);

        std::fs::remove_dir_all(&base_temp).ok();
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

    #[test]
    fn test_stderr_truncation_case_29() {
        let short_err = "some error\nline 2";
        assert_eq!(truncate_stderr(short_err), short_err);

        let hundred_and_five_lines = (1..=105).map(|i| format!("line {}", i)).collect::<Vec<_>>().join("\n");
        let truncated_lines = truncate_stderr(&hundred_and_five_lines);
        assert!(truncated_lines.contains("[... stderr truncated due to size limits ...]"));
        let line_count = truncated_lines.lines().count();
        assert_eq!(line_count, 101);

        let long_chars = "a".repeat(5000);
        let truncated_chars = truncate_stderr(&long_chars);
        assert!(truncated_chars.contains("[... stderr truncated due to size limits ...]"));
        assert_eq!(truncated_chars.lines().next().unwrap().len(), 4096);
    }
}
