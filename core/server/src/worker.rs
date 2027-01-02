use crate::said::{add_texts, said, Said};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Command;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::Receiver;

use crate::backend::{BuildBackend, BuildError, BuildRequest, Detection, Flags, Language};
use crate::db;
use crate::forge::{self, KovalToml};
use crate::queue::Job;

pub struct BuildWorker {
    conn: Arc<Mutex<Connection>>,
    receiver: Receiver<Job>,
    artifacts_dir: PathBuf,
    log: crate::logbook::Logbook,
    plugins: Option<Arc<crate::plugins::store::Store>>,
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
            log: Default::default(),
            plugins: None,
        }
    }

    /// The store of the plugins that builds use.
    pub fn with_plugins(mut self, store: Arc<crate::plugins::store::Store>) -> Self {
        self.plugins = Some(store);
        self
    }

    /// No job starts while the event log cannot be written.
    pub fn logged(mut self, log: crate::logbook::Logbook) -> Self {
        self.log = log;
        self
    }

    /// Starts the background build processing loop. `backlog` holds the jobs
    /// that waited before a restart: they go first, whatever the capacity of
    /// the queue.
    pub fn start(mut self, backlog: Vec<Job>) {
        let mut backlog = std::collections::VecDeque::from(backlog);
        let limit = max_concurrent_builds(std::env::var("KOVAL_MAX_CONCURRENT_BUILDS").ok().as_deref());
        let slots = Arc::new(tokio::sync::Semaphore::new(limit));
        tokio::spawn(async move {
            loop {
                let job = match backlog.pop_front() {
                    Some(job) => job,
                    None => match self.receiver.recv().await {
                        Some(job) => job,
                        None => break,
                    },
                };
                // A job cancelled while it waited in the queue never starts
                // and does not wait for a build slot.
                let still_queued = {
                    let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
                    db::get_job_status(&conn, &job.id).ok().flatten().map(|s| s.status == "queued").unwrap_or(false)
                };
                if !still_queued {
                    continue;
                }
                // Wait for a free build slot before starting the next job, so
                // the number of simultaneous builds is bounded.
                let permit = match slots.clone().acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => break,
                };
                // Asked when the slot is there, however long that took.
                while !self.log.may_give() {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                let conn_clone = self.conn.clone();
                let artifacts_dir_clone = self.artifacts_dir.clone();
                let plugins = self.plugins.clone();

                // Process each job in a separate blocking task to ensure it doesn't block tokio executor threads
                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    let _named = crate::messages::of_job(&job.id).entered();
                    let sandbox = || Ok(crate::sandbox::Config { plugins, ..crate::sandbox::Config::from_env()? });
                    if let Err(e) = process_job_with(&conn_clone, job, &artifacts_dir_clone, sandbox) {
                        tracing::error!("Error processing build job: {:?}", e);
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

/// The `error_msg` of a job that a cancel request ended.
fn cancel_message(live: &crate::live::JobLive) -> &'static str {
    live.cancel_reason().unwrap_or(CANCELLED_MSG)
}

/// [`process_job_with`] as the environment says, without plugins.
#[cfg(test)]
pub fn process_job(
    conn_mutex: &Arc<Mutex<Connection>>,
    job: Job,
    artifacts_dir: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    process_job_with(conn_mutex, job, artifacts_dir, crate::sandbox::Config::from_env)
}

/// Runs one job, with the sandbox configuration from `sandbox` (the server
/// reads the environment; tests pass their own).
pub fn process_job_with(
    conn_mutex: &Arc<Mutex<Connection>>,
    job: Job,
    artifacts_dir: &Path,
    sandbox: impl FnOnce() -> Result<crate::sandbox::Config, String>,
) -> Result<(), Box<dyn std::error::Error>> {
    // Registered before the job starts, so that a cancel request always finds
    // a running job in the live registry.
    let registration = crate::live::register(&job.id);
    let live = registration.live().clone();
    let job_id = job.id.clone();
    let result = run_job(conn_mutex, job, artifacts_dir, &live, sandbox);
    if result.is_err() {
        // An internal error must not leave the job `building` for ever.
        let (status, msg) = if live.begin_commit() { ("failed", koval_lang::known!("internal server error")) } else { ("cancelled", cancel_message(&live)) };
        let conn = conn_mutex.lock().unwrap_or_else(|e| e.into_inner());
        db::finish_job(&conn, &job_id, status, &crate::clock::now_stored(), Some(msg))?;
    }
    // Tell readers whether the live lines are the start of the stored log.
    live.compare_with_stored(&job_log_path(artifacts_dir, &job_id));
    result
}

fn run_job(
    conn_mutex: &Arc<Mutex<Connection>>,
    job: Job,
    artifacts_dir: &Path,
    live: &Arc<crate::live::JobLive>,
    sandbox: impl FnOnce() -> Result<crate::sandbox::Config, String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let now_str = crate::clock::now_stored();

    // 1. Transition state in DB: building. Only a job that is still queued
    //    starts (it may have been cancelled), and only for an active
    //    principal, checked under the same lock.
    {
        let conn = conn_mutex.lock().unwrap();
        if !db::principal_is_active(&conn, job.token_id, crate::clock::now())? {
            db::cancel_queued_job(&conn, &job.id, &now_str, OWNER_REVOKED_MSG)?;
            return Ok(());
        }
        if !db::start_job(&conn, &job.id, &now_str)? {
            return Ok(());
        }
    }
    live.set_phase("fetch");

    // Define temporary build path
    let build_dir = build_dir_for(&job.id);
    // Server-written metadata (e.g. hardware.json) lives outside the
    // untrusted checkout so that repository symlinks cannot redirect writes.
    let meta_dir = meta_dir_for(&job.id);
    cleanup_job_dirs(&build_dir, &meta_dir);

    // Helper closure to fail the job and update DB. A job whose cancel was
    // requested ends `cancelled` instead, whatever error stopped it.
    let fail_job = |err_msg: &Said| -> Result<(), Box<dyn std::error::Error>> {
        let finished_str = crate::clock::now_stored();
        // The failure is final too: take the commit point, so that a cancel
        // that comes later is refused (409) instead of answered 202.
        // What came through as a `String` may still be a sentence of ours.
        let both = || if err_msg.line().is_some() { err_msg.clone() } else { crate::tool_words::said(err_msg) };
        let (status, msg) = if live.begin_commit() { ("failed", both()) } else { ("cancelled", cancel_message(live).into()) };
        let advice = (status == "failed").then(|| crate::suggest::after_failure(&job, &build_dir, &meta_dir, artifacts_dir, &msg)).flatten();
        let stored = advice.as_ref().map_or_else(|| msg.to_string(), |a| format!("{}\n{}", &*msg, a.text()));

        // Read the webhooks in the same step as the job ends.
        let webhooks = {
            let conn = conn_mutex.lock().unwrap();
            db::finish_job(&conn, &job.id, status, &finished_str, Some(&stored))?;
            db::set_job_error_text(&conn, &job.id, msg.line().as_ref())?;
            if let Some(a) = &advice {
                db::set_job_build_metadata(&conn, &job.id, &serde_json::json!({ "schema": 1, "suggestions": a }).to_string())?;
            }
            db::get_webhooks_delivery_info(&conn, job.token_id).ok().unwrap_or_default()
        };

        cleanup_job_dirs(&build_dir, &meta_dir);

        // Trigger Webhook Delivery
        let payload = schema::WebhookPayload {
            job_id: job.id.clone(),
            status: status.to_string(),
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
                tracing::error!("Failed to get Tokio handle for webhook delivery");
            }
        }

        Ok(())
    };

    // Cancel checkpoint: also stops between steps whose commands already ended.
    let cancelled = || live.cancel_requested();

    // 2. Fetch the source and evaluate koval.toml, then decide how to build
    //    it: the same functions as `POST /plan` (see `planning`).
    let checkout = match crate::planning::checkout(&job, &build_dir) {
        Ok(c) => c,
        Err(e) => return fail_job(e.message()),
    };
    if cancelled() {
        return fail_job(&CANCELLED_MSG.into());
    }
    live.set_phase("prepare");

    let context = crate::planning::Context {
        conn: conn_mutex,
        build_dir: &build_dir,
        artifacts_dir,
        run_project_toolchain: true,
    };
    let crate::planning::Plan {
        target,
        resolved_sha,
        submodules,
        fetch,
        source_date_epoch,
        build_config,
        in_vm,
        time_travel,
        backend,
        detection,
        mut vm_cfg,
        demands,
        c_flags,
        swarog: swarog_plan,
        ext_link,
        cmake_args,
        arguments,
        rustflags,
        pgo_profile_sha256,
        pgo_merged,
        tool_versions,
        cache_key,
        cacheable,
        ..
    } = match crate::planning::plan(&job, checkout, &context, sandbox) {
        Ok(p) => p,
        Err(e) => return fail_job(e.message()),
    };
    // From here on a block of the plugin finds this job and stops it. Before the
    // cache is asked: its answer is a result of the same plugin.
    let pass = vm_cfg.pass.as_mut().and_then(|p| p.plugin_mut());
    for plugin in [vm_cfg.plugin.as_mut(), vm_cfg.scanning.by.as_mut(), pass].into_iter().flatten() {
        if let Err(e) = plugin.start(conn_mutex, &job.id) {
            return fail_job(&e.into());
        }
    }
    // A result that was made without SWARog is no result of its plugin.
    let pass_not_used = |conn: &Connection| vm_cfg.pass.as_ref().and_then(|p| p.plugin()).map_or(Ok(()), |p| p.not_used(conn));
    let recorded = db::set_job_resolved_commit(&conn_mutex.lock().unwrap(), &job.id, &resolved_sha);
    if let Err(e) = recorded {
        return fail_job(&said!("internal error: cannot record the commit: {e}", e));
    }
    let guard = crate::guard::Parts { root: &build_dir, backend, submodules: &submodules, fetched: &fetch, commit: &resolved_sha };
    let guard = match crate::guard::judge_job(conn_mutex, &job, &guard) {
        Ok(verdict) => verdict,
        Err(why) => return fail_job(&why),
    };
    // Everything below builds, records and signs for the effective target.
    let job = Job { target, ..job.clone() };
    // With `run_project_toolchain` the plan always has them.
    let (Some(tool_versions), Some(cache_key)) = (tool_versions, cache_key) else {
        return fail_job(&said!("internal error: the job plan has no cache key"));
    };

    // Provenance statement of this job (docs/provenance.md): everything known
    // now; the artifact digests, the cache status and the build metadata are
    // added when the job finishes, on either exit below.
    let image_digests = if in_vm { crate::provenance::image_digests(&tool_versions) } else { None };
    let base_facts = koval_provenance::statement::BuildFacts {
        artifact_name: format!("{}.tar.gz", job.id),
        repository: job.project.clone(),
        git_ref: job.git_ref.clone(),
        commit: resolved_sha.clone(),
        submodules: submodules.iter().map(|s| (s.path.clone(), s.url.clone(), s.commit.clone())).collect(),
        fetched: crate::fetched::materials(&fetch),
        job_id: job.id.clone(),
        job_type: job.job_type.clone(),
        target: job.target.clone(),
        binary: job.binary.clone(),
        package: job.package.clone(),
        cmake_args: cmake_args.clone(),
        options: crate::recipe::options_for_statement(&job.options, &arguments),
        builder_id: crate::provenance::builder_id(),
        builder_version: env!("CARGO_PKG_VERSION").to_string(),
        tool_versions: if image_digests.is_none() { Some(tool_versions.clone()) } else { None },
        images: image_digests.unwrap_or_default(),
        hardware_profile_digest: crate::provenance::hardware_digest(&job.hardware),
        cache_key: ("sha256".to_string(), cache_key.clone()),
        pgo_profile_sha256: pgo_profile_sha256.clone(),
        started_on: Some(now_str.clone()),
        guard: Some(guard),
        ..Default::default()
    };
    // Signs and stores the bundle. Without keys, or when signing fails, the
    // job still finishes (unsigned) unless KOVAL_PROVENANCE_REQUIRED is set.
    let attach_provenance = |archive: &Path, cache_status: &str, meta: Option<&str>| -> Result<(), Said> {
        let mut facts = base_facts.clone();
        facts.artifact_digests = koval_provenance::digest::digest_file(archive).map_err(|e| said!("cannot hash the artifact for provenance: {e}", e))?;
        facts.cache_status = cache_status.to_string();
        // Its own, those of a cached result and those behind its PGO profile.
        facts.plugins = crate::plugins::run::plugins_of(&conn_mutex.lock().unwrap(), &job.id).map_err(|e| said!("internal error: the plugins of the job cannot be read: {e}", e))?;
        facts.build_metadata = meta.and_then(crate::suggest::for_signing);
        facts.finished_on = Some(crate::clock::now_stored());
        let outcome = crate::provenance::sign_and_store(conn_mutex, artifacts_dir, &crate::provenance::keys_dir(), &facts);
        match outcome {
            Ok(Some(_)) => Ok(()),
            Ok(None) if crate::provenance::required() => Err(said!("KOVAL_PROVENANCE_REQUIRED is set but the server has no provenance signing keys")),
            Ok(None) => {
                tracing::warn!("no provenance keys (server admin provenance-keys generate); artifact is unsigned");
                Ok(())
            }
            Err(e) if crate::provenance::required() => Err(said!("provenance signing failed: {e}", e)),
            Err(e) => {
                tracing::error!("provenance signing failed, artifact is unsigned: {e}");
                Ok(())
            }
        }
    };

    // The point of no return: a cancel that came first wins, and so does a
    // stricter policy. `Err`: why the job ends here.
    let begin_commit = || -> Result<(), Said> {
        let conn = conn_mutex.lock().unwrap();
        demands.still_enough(&conn)?;
        if live.begin_commit() { Ok(()) } else { Err(CANCELLED_MSG.into()) }
    };

    if cacheable {
        let look = |conn: &Connection| lookup_cached_artifact(conn, job.token_id, &cache_key);
        let cached = look(&conn_mutex.lock().unwrap());
        if let Some((cached_path, cached_sha, _)) = cached {
            // Serve a copy under this job's own id: every request has its own
            // job and archive. The build metadata goes with it.
            let archive_path = artifacts_dir.join(format!("{}.tar.gz", job.id));
            // The copy is re-hashed: a cached archive that changed on disk must
            // not get a fresh signature. On a mismatch the job is built again
            // (and its artifact replaces the cache entry).
            let intact = std::fs::copy(&cached_path, &archive_path).is_ok() && archive_matches(&archive_path, &cached_sha);
            // Only a copy that is good makes this a result of the plugins behind
            // it; under one lock with another look, so that a block comes
            // before or stops the job.
            let hit = {
                let conn = conn_mutex.lock().unwrap();
                let same = look(&conn).filter(|(path, sha, _)| intact && *path == cached_path && *sha == cached_sha);
                if same.is_some() {
                    // Whether SWARog took part is what the cached result says.
                    pass_not_used(&conn)?;
                    crate::plugins::run::take_from_cache(&conn, job.token_id, &cache_key, &job.id)?;
                }
                same
            };
            if let Some((_, _, cached_meta)) = hit {
                let cached_meta = crate::suggest::for_job(cached_meta, &job);
                if let Err(why) = begin_commit() {
                    std::fs::remove_file(&archive_path).ok();
                    return fail_job(&why);
                }
                live.set_phase("sign");
                crate::logbook::note(&conn_mutex.lock().unwrap(), "cache.hit", Some(&job.id), None, None);
                let file_size = archive_path.metadata()?.len();
                if let Err(e) = attach_provenance(&archive_path, "cache_hit", cached_meta.as_deref()) {
                    return fail_job(&e);
                }
                cleanup_job_dirs(&build_dir, &meta_dir);
                return finish_job_done(conn_mutex, &job, &archive_path, file_size, cached_sha, None, cached_meta.as_deref());
            }
            // Nothing of it stays when the build then fails.
            std::fs::remove_file(&archive_path).ok();
        }
    }

    // Build scripts see the same normalized profile that the cache key covers:
    // benchmark-noise fields (bandwidth, latency, disk speed) are zeroed.
    let normalized_hw = serde_json::to_string_pretty(&crate::cache::normalize_hardware(&job.hardware)).ok();

    let timeout_secs = std::env::var("KOVAL_BUILD_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(3600);
    // What a plugin proposes can only lower the limit of the server.
    let timeout_secs = vm_cfg.plugin.as_ref().and_then(|p| p.timeout_secs).map_or(timeout_secs, |own| own.min(timeout_secs));

    if cancelled() {
        return fail_job(&CANCELLED_MSG.into());
    }
    live.set_phase("build");

    // 7. Build and package
    let archive_name = format!("{}.tar.gz", job.id);
    let build_metadata: Option<String>;
    // A SWARog rebuild that did not finish: the result is not the one to keep.
    let mut unfinished = false;
    let archive_path = if in_vm {
        let stored = vm_cfg.plugin.as_ref().map(|p| p.stored());
        let sha384 = match vm_cfg.plugin.as_ref().map(|p| p.sha384(conn_mutex)).transpose() {
            Ok(s) => s,
            Err(e) => return fail_job(&e.into()),
        };
        let vm = VmJob {
            job: &job,
            build_dir: &build_dir,
            meta_dir: &meta_dir,
            detection: &detection,
            build_config: &build_config,
            rustflags: &rustflags,
            c_flags: &c_flags,
            swarog: swarog_plan.as_ref(),
            cmake_args: &cmake_args,
            arguments: &arguments,
            source_date_epoch: &source_date_epoch,
            pgo_merged: pgo_merged.as_deref(),
            hardware_json: normalized_hw.as_deref(),
            archive: artifacts_dir.join(&archive_name),
            timeout_secs,
            time_travel: time_travel.as_ref(),
            ext_link: ext_link.as_ref(),
            rootfs: match &stored {
                Some(path) => crate::sandbox::Image { path, of_plugin: sha384.as_deref(), passes: vm_cfg.passes() },
                None => (&vm_cfg.rootfs).into(),
            },
            fetch: &fetch,
        };
        match build_in_vm(&vm_cfg, &vm) {
            Ok((p, meta, tt, ext, needs)) => {
                unfinished = meta.as_ref().is_some_and(|m| m.unfinished());
                let doc = metadata_json(meta.as_ref(), &submodules, &fetch, tt.as_ref(), ext.as_ref());
                let not_checked = match &meta {
                    Some(m) => m.not_checked.clone(),
                    None => swarog_plan.as_ref().and_then(|p| p.not_scanned()),
                };
                let doc = with_isa_scan(with_c_target(doc, needs.as_ref()), not_checked.as_ref());
                if !meta.as_ref().is_some_and(|m| m.applied) {
                    pass_not_used(&conn_mutex.lock().unwrap())?;
                }
                build_metadata = crate::suggest::after_success(doc, &job, &build_dir, &meta_dir);
                p
            }
            Err(msg) => return fail_job(&msg),
        }
    } else {
        let mut build_env = build_config.env.clone();
        build_env.insert("SOURCE_DATE_EPOCH".to_string(), source_date_epoch.clone());
        let hardware_json_path = meta_dir.join("hardware.json");
        if let Some(serialized) = &normalized_hw {
            if std::fs::create_dir_all(&meta_dir).is_ok() && std::fs::write(&hardware_json_path, serialized).is_ok() {
                build_env.insert("KOVAL_HARDWARE_JSON".to_string(), hardware_json_path.to_string_lossy().to_string());
            }
        }
        let request = BuildRequest {
            src: &build_dir,
            detection: &detection,
            flags: &rustflags,
            features: &build_config.features,
            env: &build_env,
            target: job.target.as_deref(),
            artifacts_dir,
            archive_name: &archive_name,
            timeout_secs,
        };
        match backend.build(&request) {
            Ok(out) => {
                build_metadata = with_isa_scan(metadata_json(None, &submodules, &[], None, None), Some(&said!("builds without the Firecracker sandbox are not scanned")));
                out.archive_path
            }
            Err(BuildError::Failed(msg)) => return fail_job(&msg),
            Err(BuildError::Internal(msg)) => return Err(msg.into()),
        }
    };

    // 8. Calculate SHA256 of the created artifact
    let sha256_hash = sha256_file(&archive_path)?;
    let file_size = archive_path.metadata()?.len();

    // Point of no return: a cancel that came first wins (the artifact is
    // removed, nothing is signed, cached or stored); later ones are refused.
    if let Err(why) = begin_commit() {
        std::fs::remove_file(&archive_path).ok();
        return fail_job(&why);
    }
    live.set_phase("sign");

    // 8.5. Signed provenance (statement, log entry, bundle next to the archive).
    if let Err(e) = attach_provenance(&archive_path, "built", build_metadata.as_deref()) {
        return fail_job(&e);
    }

    // 9. Store artifact record (and cache entry), transition to done
    cleanup_job_dirs(&build_dir, &meta_dir);
    let cache_entry = if cacheable && !unfinished { Some(cache_key.as_str()) } else { None };
    finish_job_done(conn_mutex, &job, &archive_path, file_size, sha256_hash, cache_entry, build_metadata.as_deref())
}

/// The job's build metadata document (`GET /build/{id}/status`, field
/// `build_metadata`): the SWARog part (x86 targets) and the fetched
/// submodules (`source.submodules`, only when there are any), the sources of
/// `[[fetch]]` (`source.fetch`, likewise), the
/// time-travel report (`time_travel`, only with `[time_travel]`) and the
/// SWARog Ext record (`swarog_ext`, only with `[swarog_ext]` rules).
fn metadata_json(
    m: Option<&crate::swarog::Metadata>,
    submodules: &[crate::submodules::SubmoduleInfo],
    fetched: &[schema::plan::FetchedSource],
    time_travel: Option<&crate::timetravel::Report>,
    ext_link: Option<&crate::extlink::Report>,
) -> Option<String> {
    if m.is_none() && submodules.is_empty() && fetched.is_empty() && time_travel.is_none() && ext_link.is_none() {
        return None;
    }
    let mut doc = serde_json::json!({ "schema": 1 });
    if let Some(m) = m {
        doc["swarog"] = serde_json::json!(m);
        let mut reasons = Vec::new();
        if m.scan.iter().any(|r| r.not_fully_checked()) {
            reasons.push(said!("some returned code was not fully checked (see swarog.warnings)"));
        }
        if m.unread.notable > 0 {
            reasons.push(said!("some returned files that can be run or unpacked were not read (see swarog.unread)"));
        }
        if !reasons.is_empty() {
            let reason = Said::join(&reasons, "; ");
            doc["isa_scan"] = serde_json::json!({ "status": "incomplete", "reason": reason });
            add_texts(&mut doc, [&reason]);
        }
        add_texts(&mut doc, &m.sentences());
    }
    if !submodules.is_empty() {
        doc["source"] = serde_json::json!({ "submodules": submodules });
    }
    if !fetched.is_empty() {
        doc["source"]["fetch"] = serde_json::json!(fetched);
    }
    if let Some(t) = time_travel {
        doc["time_travel"] = serde_json::json!(t);
        add_texts(&mut doc, &t.warnings);
    }
    if let Some(x) = ext_link {
        doc["swarog_ext"] = serde_json::json!({ "link": x });
        add_texts(&mut doc, &x.warnings);
    }
    Some(doc.to_string())
}

/// Adds `isa_scan` to the build metadata of a job whose result nothing
/// checked. A job that was scanned in full has none; its results are under
/// `swarog.scan`.
fn with_isa_scan(doc: Option<String>, not_checked: Option<&Said>) -> Option<String> {
    let Some(reason) = not_checked else { return doc };
    let mut doc: serde_json::Value = doc
        .and_then(|d| serde_json::from_str(&d).ok())
        .unwrap_or_else(|| serde_json::json!({ "schema": 1 }));
    doc["isa_scan"] = serde_json::json!({ "status": "not_run", "reason": reason });
    add_texts(&mut doc, [reason]);
    Some(doc.to_string())
}

/// The warning of a job whose result nothing checked.
fn not_checked_warning(why: &Said) -> Said {
    said!("nothing was checked against the target CPU: {why}", why)
}

/// Adds `c_target`, what a 32-bit result needs from the system it runs on
/// (the installer reads `glibc_required`), to the build metadata.
fn with_c_target(doc: Option<String>, needs: Option<&crate::ctarget::Requirements>) -> Option<String> {
    let Some(needs) = needs else { return doc };
    let mut doc: serde_json::Value = doc
        .and_then(|d| serde_json::from_str(&d).ok())
        .unwrap_or_else(|| serde_json::json!({ "schema": 1 }));
    doc["c_target"] = serde_json::json!(needs);
    Some(doc.to_string())
}

/// `-m...` flags for the C/C++ backend from the default hardware rules
/// (empty when the project opts out or the target is another architecture).
pub(crate) fn c_default_flags(profile: &schema::HardwareProfile, config: &KovalToml, target: Option<&str>) -> Vec<String> {
    if !config.defaults.hardware {
        return Vec::new();
    }
    let features = crate::hwdefaults::cpu_features(profile, target);
    if features.is_empty() {
        return Vec::new();
    }
    let names: Vec<&str> = features.iter().map(|f| f.name()).collect();
    crate::backend::c::c_feature_flags(&names)
}

/// SWARog policy (`[swarog]`) and plan of a job, for both backends; see
/// `plugins/swarog/docs/koval-integration.md`. `None` without a VM: SWARog lives
/// in the guest images, or on the disk of its plugin.
pub(crate) fn swarog_plan<'a>(
    raw_toml: &str,
    job: &Job,
    env: &HashMap<String, String>,
    language: &Language,
    in_vm: bool,
    rootfs: impl Into<crate::sandbox::Image<'a>>,
    passing: &crate::plugins::build::Passing,
) -> Result<Option<crate::swarog::Plan>, Said> {
    use crate::plugins::build::Passing;
    use crate::swarog::{self, Enable};
    let mut policy = swarog::parse_policy_or(raw_toml, swarog::enable_of(&language.pass_default))?;
    crate::recipe::tighten(&mut policy, &job.options)?;
    if let Some(request) = &job.options.swarog {
        swarog::apply_request(&mut policy, request)?;
    }
    swarog::check_exceptions_current(&policy, crate::clock::today())?;
    if !in_vm {
        if policy.enable == Enable::On {
            return Err(said!("{code}: SWARog cannot be applied: builds without the Firecracker sandbox have no plugin", code = swarog::CODE_FAILED));
        }
        return Ok(None);
    }
    // Without the plugin in the plan (off, scan) its version is not part of the cache key.
    let plugin = if matches!(policy.enable, Enable::Off | Enable::Scan) {
        None
    } else {
        let found = match passing {
            Passing::Image => swarog::plugin_identity(rootfs),
            Passing::Plugin(p) => Ok(Some(p.identity.clone())),
            Passing::Stopped(_) => Ok(None),
        };
        match found {
            Ok(p) => p,
            Err(e) if policy.enable == Enable::On => return Err(e),
            // Not "it has none": this image is not the authorized one.
            Err(e) if e.starts_with(crate::plugins::build::CODE) => return Err(e),
            Err(e) => {
                tracing::warn!("SWARog unavailable: {}", &*e);
                None
            }
        }
    };
    // CC/CXX of the project replace the compiler of a C/C++ build. In a Rust
    // build they only reach C code compiled by build scripts, which SWARog
    // does not handle either way; rustc itself cannot be replaced there.
    let none = HashMap::new();
    let mut plan = swarog::plan(policy, &job.hardware, job.target.as_deref(), if Flags::of(language) == Flags::CFlags { env } else { &none }, plugin);
    plan.origin = passing.origin();
    if plan.first_with_swarog {
        plan.can_apply().map_err(|e| said!("{code}: SWARog cannot be applied: {why}", code = swarog::CODE_FAILED, why = e))?;
    }
    Ok(Some(plan))
}

/// The job's SWARog Ext link rules (`[swarog_ext] link`), checked against
/// the job; `None` without rules.
pub(crate) fn ext_link_plan(raw_toml: &str, backend: &dyn BuildBackend, target: Option<&str>, in_vm: bool) -> Result<Option<crate::extlink::Plan>, Said> {
    let rules = crate::extlink::builtin();
    match crate::extlink::parse_policy(raw_toml, &rules)? {
        Some(p) => crate::extlink::plan(p, &rules, backend.link_languages(), target, in_vm).map(Some),
        None => Ok(None),
    }
}

/// Inputs of one sandboxed build.
pub struct VmJob<'a> {
    pub(crate) job: &'a Job,
    pub(crate) build_dir: &'a Path,
    pub(crate) meta_dir: &'a Path,
    pub(crate) detection: &'a crate::backend::Detection,
    pub(crate) build_config: &'a forge::BuildConfig,
    pub(crate) rustflags: &'a str,
    /// Flags of the C/C++ backend (unused by Rust).
    pub(crate) c_flags: &'a crate::backend::c::CFlags,
    /// SWARog plan (`None`: no policy, the build is neither scanned nor lowered).
    pub(crate) swarog: Option<&'a crate::swarog::Plan>,
    /// Effective extra CMake arguments (C/C++ only; empty otherwise).
    pub(crate) cmake_args: &'a [String],
    /// Effective `configure` and `make` arguments (C/C++ only).
    pub(crate) arguments: &'a crate::options::Arguments,
    /// Committer time of the built commit, seconds since the epoch.
    pub(crate) source_date_epoch: &'a str,
    pub(crate) pgo_merged: Option<&'a Path>,
    pub(crate) hardware_json: Option<&'a str>,
    pub(crate) archive: PathBuf,
    pub(crate) timeout_secs: u64,
    /// `[time_travel]` test run in the VM after the build, if any.
    pub(crate) time_travel: Option<&'a crate::timetravel::Policy>,
    /// SWARog Ext link rules (C/C++ only), applied in every build of the job.
    pub(crate) ext_link: Option<&'a crate::extlink::Plan>,
    /// The build image (does it have SWARog, for the Rust hint).
    pub(crate) rootfs: crate::sandbox::Image<'a>,
    /// `[[fetch]]` (C/C++ only).
    pub(crate) fetch: &'a [schema::plan::FetchedSource],
}

/// A packaged VM build: the archive, the SWARog metadata (x86 targets), the
/// time-travel report (with `[time_travel]`) and the SWARog Ext record (with
/// link rules).
type VmBuilt = (
    PathBuf,
    Option<crate::swarog::Metadata>,
    Option<crate::timetravel::Report>,
    Option<crate::extlink::Report>,
    Option<crate::ctarget::Requirements>,
);

/// The SWARog Ext record of a successful VM run; `Err` fails the job
/// (`KV-B0009`/`KV-B0010`, see `extlink`).
fn ext_link_report(v: &VmJob, out_dir: &Path) -> Result<Option<crate::extlink::Report>, Said> {
    v.ext_link.map(|p| crate::extlink::report_from_outputs(p, out_dir)).transpose()
}

/// The time-travel report of a successful VM run, read from its returned
/// outputs; `Err` fails the job (`KV-B0007`/`KV-B0008`, see `timetravel`).
fn time_travel_report(v: &VmJob, out_dir: &Path) -> Result<Option<crate::timetravel::Report>, Said> {
    match v.time_travel {
        Some(p) => crate::timetravel::report_from_outputs(p, out_dir).map(Some),
        None => Ok(None),
    }
}

/// Builds in a microVM, checks the result against the target (`build_checked`)
/// and packages the returned artifacts.
pub(crate) fn build_in_vm(cfg: &crate::sandbox::Config, v: &VmJob) -> Result<VmBuilt, Said> {
    // The core runs the fetcher the language names (`language.fetch`), once,
    // also when the project is built twice. `cargo`: crates.io only, vendored
    // in a bwrap sandbox. `none`: the project brings its dependencies.
    let backend = v.detection.backend();
    let vendored = match backend.language().fetch.as_str() {
        "cargo" => {
            let fetch_dir = v.meta_dir.join("fetch");
            std::fs::create_dir_all(&fetch_dir).map_err(|e| said!("Failed to create fetch directory: {why}", why = e))?;
            let vendor = || crate::fetch::vendor_dependencies(v.build_dir, &fetch_dir, fetch_timeout_secs()).map(|d| d.vendor_dir);
            // A recorded run stops before the VM: the lockfile is checked as
            // ever, but nothing is vendored, so it needs no bwrap.
            #[cfg(test)]
            let vendor = || match crate::plan_tests::capture::active() {
                true => crate::fetch::check_lockfile(v.build_dir).map(|()| fetch_dir.join("vendor")),
                false => vendor(),
            };
            Some(vendor()?)
        }
        _ => None,
    };
    // `[[fetch]]`, by the same rule: once, before the first build.
    let fetched = if v.fetch.is_empty() {
        None
    } else {
        let (dir, bare) = crate::fetched::fetch(v.fetch, v.build_dir, v.meta_dir, fetch_timeout_secs())?;
        crate::suggest::note_bare(v.meta_dir, bare);
        Some(dir)
    };
    let beside = vendored.as_deref().or(fetched.as_deref());
    let run = |vm_id: &str, with_swarog: bool| backend.run_in_vm(cfg, v, beside, vm_id, with_swarog);
    let reader = Reader {
        scanner: cfg.scanning.by.as_ref().map(Into::into),
        required: cfg.scanning.required,
        every_file: cfg.scanning.every_file,
        read: &|dir, flags, second| match &cfg.scanning.by {
            Some(p) => crate::plugins::scan::read(cfg, p, &scan_id(&v.job.id, second), dir, flags),
            None => own_scan(dir, flags),
        },
    };
    build_checked_by(v, &run, &reader)
}

/// The server's own scan, in its child processes.
fn own_scan(dir: &Path, flags: &[String]) -> Result<crate::plugins::scan::Read, crate::isaguard::Failure> {
    let (scans, unread) = crate::swarog::scan_outputs(dir, flags)?;
    let judged = crate::isaguard::judge(&scans, dir, flags, &crate::isaguard::default_prover);
    Ok(crate::plugins::scan::Read { scans, unread, judged, ..Default::default() })
}

/// `(directory, features of the target, of the second build)`.
type ReadFiles<'a> = dyn Fn(&Path, &[String], bool) -> Result<crate::plugins::scan::Read, crate::isaguard::Failure> + 'a;

/// What reads the finished files of a job, and what the policy of plugins wants.
struct Reader<'a> {
    /// `None`: the server's own scan.
    scanner: Option<crate::plugins::scan::ScannedBy>,
    /// The policy names a scanner.
    required: bool,
    every_file: bool,
    read: &'a ReadFiles<'a>,
}

impl Reader<'_> {
    /// The files that the policy wants read and nobody read. A scanner that was
    /// `asked` has answered for every x86 file (`plugins::scan`): what it could
    /// not read is for the settings of the project.
    fn missed(&self, unread: &crate::unread::Unread, asked: bool) -> Result<(), Said> {
        use crate::unread::Kind;
        let x86 = !asked && unread.by_kind.contains_key(&Kind::UnscannedX86);
        let policy = match (self.every_file && unread.notable > 0, self.required && x86) {
            (true, _) => said!("wants every file scanned that can be run or unpacked"),
            (_, true) => said!("requires a scanner for x86 programs"),
            _ => return Ok(()),
        };
        Err(said!("{code}: the policy of this server {policy}: {warning}", code = crate::plugins::build::CODE, policy, warning = unread.warning().unwrap_or_default()))
    }
}

/// Writes the job's hardware profile for the guest (`KOVAL_HARDWARE_JSON`).
pub(crate) fn add_hardware_json(v: &VmJob, env: &mut HashMap<String, String>, meta_files: &mut Vec<(String, PathBuf)>) -> Result<(), Said> {
    if let Some(h) = v.hardware_json {
        let hp = v.meta_dir.join("hardware.json");
        std::fs::create_dir_all(v.meta_dir).map_err(|e| said!("Failed to create metadata directory: {why}", why = e))?;
        std::fs::write(&hp, h).map_err(|e| said!("Failed to write hardware profile: {why}", why = e))?;
        meta_files.push(("hardware.json".to_string(), hp));
        env.insert("KOVAL_HARDWARE_JSON".to_string(), format!("{}/hardware.json", crate::sandbox::GUEST_META));
    }
    Ok(())
}

/// Why one VM build gave no result.
#[derive(Debug)]
pub struct RunError {
    message: Said,
    /// The build never reported how it ended (time limit, the VM did not
    /// start, a server error): the next attempt may well succeed, so nothing
    /// that depends on this one may be cached. Otherwise the project's own
    /// build failed, or its outputs were refused.
    infrastructure: bool,
}

impl RunError {
    pub(crate) fn infrastructure(message: impl Into<Said>) -> Self {
        RunError { message: message.into(), infrastructure: true }
    }
}

impl From<String> for RunError {
    fn from(message: String) -> Self {
        RunError { message: message.into(), infrastructure: false }
    }
}

impl From<Said> for RunError {
    fn from(message: Said) -> Self {
        RunError { message, infrastructure: false }
    }
}

/// When the reader of the returned files did not finish, that says nothing
/// about the project.
impl From<crate::isaguard::Failure> for RunError {
    fn from(f: crate::isaguard::Failure) -> Self {
        RunError { message: f.message, infrastructure: f.broken }
    }
}

impl From<RunError> for Said {
    fn from(e: RunError) -> Self {
        e.message
    }
}

/// Runs the build (`run(vm_id, with_swarog)`) under the job's SWARog policy and
/// packages the result; the same for every backend.
///
/// With a SWARog plan the returned binaries are scanned on the host against
/// the target profile, and (`enable = "auto"`) the project is rebuilt once
/// with SWARog when the plain build contains instructions the target lacks.
fn build_checked_by(v: &VmJob, run: &dyn Fn(&str, bool) -> Result<VmRun, RunError>, reader: &Reader) -> Result<VmBuilt, Said> {
    use crate::isaguard;
    use crate::leftout::{self, Verdict};
    use crate::swarog::{self, Enable, OnViolation};
    // The places SWARog left in assembly files, read before the build is thrown away.
    let left_in_assembly = |dir: &Path| {
        let r = swarog::read_reports(dir);
        let files = r.assembly.map(|a| a.left_text()).unwrap_or_default();
        if !files.is_empty() {
            crate::suggest::note_left_in_assembly(v.meta_dir);
        }
        files + &r.inline_assembly.map(|a| a.left_text()).unwrap_or_default()
    };
    let run = |vm_id: &str, with_swarog: bool| {
        let built = run(vm_id, with_swarog)?;
        crate::outputs::refuse_reserved(&built.out_dir).inspect_err(|_| built.cleanup())?;
        Ok::<VmRun, RunError>(built)
    };
    let plan = match v.swarog {
        Some(p) if p.scan => p,
        // Nothing to scan (`Plan::not_scanned`): the build as before.
        other => {
            let built = run(&v.job.id, false)?;
            if let Some(why) = other.and_then(|p| p.not_scanned()) {
                log_warnings(v, [not_checked_warning(&why)].iter());
            }
            let unread = match reader.required || reader.every_file {
                true => crate::unread::list(&built.out_dir, &Default::default()).and_then(|u| reader.missed(&u, false)),
                false => Ok(()),
            };
            let r = unread.and_then(|()| time_travel_report(v, &built.out_dir)).and_then(|tt| {
                let ext = ext_link_report(v, &built.out_dir)?;
                package_outputs(&built.out_dir, &v.archive).map(|p| (p, None, tt, ext, built.needs.clone()))
            });
            built.cleanup();
            return r;
        }
    };
    // ARM's `aes` must not permit x86 AES: such a profile names no x86 feature.
    let arm = crate::hwdefaults::profile_family(&v.job.hardware) == Some(crate::hwdefaults::Family::Aarch64);
    let flags: &[String] = if arm { &[] } else { &v.job.hardware.cpu.flags };
    let mut meta = swarog::Metadata {
        policy: plan.policy.clone(),
        applied: false,
        decision: Said::default(),
        plugin: plan.plugin.clone(),
        package: None,
        target_cpu: plan.target_cpu.to_string(),
        target_features: plan.features.clone(),
        scan: Vec::new(),
        scan_without_swarog: None,
        guest_report: None,
        exceptions: Vec::new(),
        guarded: Vec::new(),
        unproven: Vec::new(),
        hint: None,
        left_out: Vec::new(),
        rebuild_failed: None,
        warnings: Vec::new(),
        unread: Default::default(),
        not_checked: None,
        scan_broken: false,
        scanned_by: None,
    };
    let first = run(&v.job.id, plan.first_with_swarog)?;
    // A scanner that breaks down ends the job, whatever the project accepts.
    let scanner_failed = std::cell::Cell::new(false);
    let read = |dir: &Path, second: bool| (reader.read)(dir, flags, second).inspect_err(|e| scanner_failed.set(e.broken && reader.scanner.is_some()));
    let crate::plugins::scan::Read { scans: scan1, unread: unread1, judged: judged1, no_code: no_code1, by } = match read(&first.out_dir, false) {
        Ok(s) => s,
        Err(e) if scanner_failed.get() => {
            first.cleanup();
            return Err(e.message);
        }
        Err(e) if plan.policy.enable == Enable::Scan => {
            meta.scan_broken = e.broken;
            // It read the files and refused one.
            meta.scanned_by = reader.scanner.clone();
            meta.warnings.push(said!("ISA scan failed: {why}", why = e));
            Default::default()
        }
        Err(e) => {
            first.cleanup();
            return Err(said!("ISA scan failed: {why}", why = e));
        }
    };
    // What is proven guarded by a CPUID test does not count; what is left may
    // be accepted by [[swarog.exception]] (deprecated, recorded as warnings).
    let excs = &plan.policy.exceptions;
    // What the project or the request names must be in the result: a goal of
    // make, a program name, or a [[swarog.exception]] for the file.
    let named = |file: &str| {
        let base = file.rsplit('/').next().unwrap_or(file);
        let same = |n: &String| n == base || n == file;
        v.arguments.make.iter().any(same)
            || v.job.options.binaries.iter().any(same)
            || v.job.binary.as_ref().is_some_and(same)
            || excs.iter().any(|e| swarog::exception_names(&e.file, file))
    };
    let verdict = |j: &isaguard::Judged, unread: &[(String, Said)], dir: &Path| -> Result<Verdict, Said> {
        let files = crate::outputs::files(dir)?;
        Ok(leftout::verdict(&swarog::uncovered(&j.remaining, excs), unread, &files, &named))
    };
    let newline = Said::from("\n");
    let unread_text = |unread: &[(String, Said)]| Said::join(unread.iter().flat_map(|(_, e)| [e, &newline]), "");
    let remaining_text = |j: &isaguard::Judged| swarog::violations_text(&swarog::uncovered(&j.remaining, excs));
    let verdict1 = verdict(&judged1, &unread1, &first.out_dir).inspect_err(|_| first.cleanup())?;
    crate::suggest::note_scan(v.meta_dir, &swarog::uncovered(&judged1.remaining, excs));
    let (mut no_code2, mut by2) = (Vec::new(), None);
    // The static libraries that are left out of the returned build.
    let mut left_out = Vec::new();
    let mut chosen = first;
    let mut second: Option<VmRun> = None;
    // The proofs of the returned build.
    let final_judged;
    if plan.first_with_swarog {
        meta.applied = true;
        meta.guest_report = Some(swarog::read_reports(&chosen.out_dir));
        meta.decision = said!("enable = true: built with SWARog");
        if let (Verdict::LeaveOut(l), OnViolation::Error) = (&verdict1, plan.policy.on_violation) {
            left_out = l.clone();
        } else if verdict1 != Verdict::Clean {
            let text = remaining_text(&judged1) + &unread_text(&unread1) + &left_in_assembly(&chosen.out_dir);
            if plan.policy.on_violation == OnViolation::Error {
                chosen.cleanup();
                return Err(said!("{code}: the binaries built with SWARog still contain instructions the target CPU cannot execute \
                     (vector code in assembly files, most inline assembly and prebuilt objects are not lowered); set [swarog] on_violation = \"warn\" to accept:\n{text}{note}", code = swarog::CODE_ISA, text, note = note_32_bit(plan)));
            }
            meta.warnings.push(said!("instructions outside the target remain after SWARog:\n{text}", text));
        }
        meta.scan = scan1;
        final_judged = judged1;
    } else if verdict1 == Verdict::Clean {
        meta.decision = if !meta.warnings.is_empty() {
            said!("scan only: no verdict")
        } else if !judged1.guarded.is_empty() && excs.is_empty() {
            said!("every instruction outside the target is guarded by CPUID: SWARog not needed")
        } else {
            said!("scan clean: SWARog not needed")
        };
        meta.scan = scan1;
        final_judged = judged1;
    } else if plan.policy.enable == Enable::Scan {
        for (_, e) in &unread1 {
            meta.warnings.push(said!("ISA scan failed: {why}", why = e));
        }
        meta.decision = said!("scan only: instructions outside the target, SWARog not enabled");
        // A Rust project is told what SWARog could do; its own text then
        // replaces the general advice.
        let hinted = v.detection.backend().swarog_hint();
        let advice = if hinted { Said::default() } else { said!("; otherwise add [swarog] enable = \"auto\" to koval.toml") };
        meta.warnings.push(said!("the artifact contains instructions the target CPU cannot execute, and no CPUID guard could be proven for them. \
             This is fine if they run only after a CPUID check{advice}:\n{text}", advice, text = remaining_text(&judged1)));
        if hinted {
            let image = plan.has_swarog(v.rootfs).map_err(|e| tracing::warn!("SWARog hint: {}", &*e));
            meta.hint = crate::swarog_hint::hint(&swarog::uncovered(&judged1.remaining, excs), image, v.job.job_type != "standard", !unread1.is_empty()).map(|h| h.because(plan.origin.stopped()));
            meta.warnings.extend(meta.hint.as_ref().map(|h| h.text()));
        }
        meta.scan = scan1;
        final_judged = judged1;
    } else if let (Verdict::LeaveOut(l), false) = (&verdict1, swarog::uncovered(&judged1.remaining, excs).iter().any(|r| r.outside > 0)) {
        // Only libraries that cannot be scanned: SWARog would not change that.
        left_out = l.clone();
        meta.decision = said!("scan clean: SWARog not needed");
        meta.scan = scan1;
        final_judged = judged1;
    } else {
        // auto: one rebuild with SWARog when it can be applied.
        let text = remaining_text(&judged1) + &unread_text(&unread1);
        let pgo = v.job.job_type != "standard";
        log_warnings(v, crate::suggest::before_rebuild(v.job, v.build_dir, v.meta_dir).iter());
        let attempt: Result<(VmRun, crate::plugins::scan::Read), RunError> = if pgo {
            Err(RunError::from(said!("PGO jobs are not rebuilt with SWARog under enable = \"auto\" (set enable = true)")))
        } else {
            plan.can_apply().map_err(RunError::from).and_then(|_| {
                let id = second_build_id(&v.job.id);
                begin_second_build(v.archive.parent().unwrap_or(Path::new(".")), &v.job.id);
                let built = run(&id, true)?;
                match read(&built.out_dir, true) {
                    Ok(s) => Ok((built, s)),
                    Err(e) => {
                        built.cleanup();
                        Err(RunError { message: said!("ISA scan failed: {why}", why = e.message), infrastructure: e.broken })
                    }
                }
            })
        };
        // A failing link-layer oracle is the job's error, not a reason why
        // SWARog could not be applied.
        if let Err(e) = &attempt {
            if e.message.starts_with(crate::extlink::CODE_ORACLE) {
                chosen.cleanup();
                return Err(e.message.clone());
            }
            // Nor is a scanner that did not check the rebuilt program.
            if scanner_failed.get() {
                chosen.cleanup();
                return Err(e.message.with(("ISA scan failed: ", ""), ("Kontrola instrukcji nie powiodła się: ", "")));
            }
        }
        meta.rebuild_failed = attempt.as_ref().err().filter(|e| e.infrastructure).map(|e| e.message.clone());
        let attempt = attempt.map_err(Said::from);
        let attempt = attempt.and_then(|(run, crate::plugins::scan::Read { scans: s, unread, judged: j, no_code, by })| {
            (no_code2, by2) = (no_code, by);
            match verdict(&j, &unread, &run.out_dir) {
                Ok(vd) => Ok((run, s, j, vd)),
                Err(e) => {
                    run.cleanup();
                    Err(e)
                }
            }
        });
        let rebuilt_clean = matches!(&attempt, Ok((_, _, _, Verdict::Clean)));
        let fails = plan.policy.on_violation == OnViolation::Error;
        match (attempt, verdict1) {
            (Ok((run, scan2, judged2, _)), _) if rebuilt_clean => {
                meta.applied = true;
                meta.decision = said!("auto: the plain build had instructions outside the target; rebuilt with SWARog, scan clean");
                meta.guest_report = Some(swarog::read_reports(&run.out_dir));
                meta.scan = scan2;
                meta.scan_without_swarog = Some(scan1);
                second = Some(std::mem::replace(&mut chosen, run));
                final_judged = judged2;
            }
            // The programs of the plain build pass on their own.
            (other, Verdict::LeaveOut(l)) if fails => {
                let refused = match other {
                    Ok((run, ..)) => {
                        run.cleanup();
                        None
                    }
                    Err(e) => Some(e).filter(|e| e.starts_with(crate::sandbox::REFUSED_OUTPUT)),
                };
                left_out = l;
                meta.decision = match meta.rebuild_failed.as_ref().or(refused.as_ref()) {
                    Some(why) => said!("auto: the rebuild with SWARog did not happen: {why}", why),
                    None => said!("auto: only static libraries had instructions outside the target; SWARog not applied"),
                };
                meta.scan = scan1;
                final_judged = judged1;
            }
            // Those of the SWARog build do.
            (Ok((run, scan2, judged2, Verdict::LeaveOut(l))), _) if fails => {
                meta.applied = true;
                meta.decision = said!("auto: rebuilt with SWARog; only static libraries still have instructions outside the target");
                meta.guest_report = Some(swarog::read_reports(&run.out_dir));
                meta.scan = scan2;
                meta.scan_without_swarog = Some(scan1);
                left_out = l;
                second = Some(std::mem::replace(&mut chosen, run));
                final_judged = judged2;
            }
            (other, _) => {
                let why = match other {
                    Ok((run, _, judged2, _)) => {
                        let t = remaining_text(&judged2) + &left_in_assembly(&run.out_dir);
                        run.cleanup();
                        said!("the SWARog build still has instructions outside the target:\n{text}", text = t)
                    }
                    Err(e) => e,
                };
                if fails {
                    chosen.cleanup();
                    let what = if why.starts_with(crate::sandbox::REFUSED_OUTPUT) {
                        said!("the server refused what the rebuild with SWARog returned, and would again for the same request")
                    } else if meta.rebuild_failed.is_some() {
                        said!("the rebuild with SWARog did not happen, because that build did not finish (not an error of the project: build again)")
                    } else {
                        said!("SWARog could not fix that")
                    };
                    return Err(said!("{code}: the binaries contain instructions the target CPU cannot execute, and {what} ({why}):\n{text}{note}", code = swarog::CODE_ISA, what, why, text, note = note_32_bit(plan)));
                }
                meta.decision = match &meta.rebuild_failed {
                    Some(_) => said!("auto: the rebuild with SWARog did not happen: {why}", why),
                    None => said!("auto: instructions outside the target, SWARog not applied: {why}", why),
                };
                meta.warnings.push(said!("the artifact contains instructions the target CPU cannot execute (fine only if they sit behind a CPUID check):\n{text}", text));
                meta.scan = scan1;
                final_judged = judged1;
            }
        }
    }
    debug_assert!(plan.policy.enable != Enable::Off);
    if let Some(a) = meta.guest_report.as_ref().and_then(|r| r.assembly.as_ref()) {
        meta.warnings.extend(a.warnings());
    }
    if let Some(a) = meta.guest_report.as_ref().and_then(|r| r.inline_assembly.as_ref()) {
        meta.warnings.extend(a.warnings());
    }
    if let Some(x) = meta.guest_report.as_ref().and_then(|r| r.x87.as_ref()) {
        meta.warnings.extend(x.warnings());
    }
    // An exception accepts nothing of a file that is not returned.
    let gone: Vec<String> = left_out.iter().map(|l| l.file.clone()).collect();
    let returned: Vec<swarog::ScanResult> = final_judged.remaining.iter().filter(|r| !gone.contains(&r.file)).cloned().collect();
    // Code of a returned file that nobody can read was not checked. No proof,
    // exception or rebuild changes that; `scan` mode parses as `warn`.
    let unchecked = swarog::not_fully_checked(&returned);
    if !unchecked.is_empty() {
        if plan.policy.on_violation == OnViolation::Error {
            chosen.cleanup();
            if let Some(s) = second {
                s.cleanup();
            }
            return Err(said!("ISA scan failed: {unchecked}\nset [swarog] on_violation = \"warn\" to accept", unchecked = Said::join(&unchecked, "\n")));
        }
        // No decision may call the result clean.
        if meta.decision.starts_with("scan clean") || meta.decision.starts_with("every instruction") {
            meta.decision = said!("scan only: no verdict");
        } else if meta.decision.ends_with("rebuilt with SWARog, scan clean") {
            meta.decision = said!("auto: rebuilt with SWARog; part of the result could not be checked");
        }
        meta.warnings.extend(unchecked);
    }
    meta.exceptions = swarog::applied_exceptions(&returned, excs);
    meta.warnings.extend(swarog::exception_warnings(excs, &returned));
    for a in &meta.exceptions {
        meta.warnings.push(said!("{file}: {instructions} instruction(s) outside the target accepted by [[swarog.exception]] {pattern} (features {features}; reason: {reason}; until: {until})", file = a.file, instructions = a.instructions, pattern = format!("{:?}", a.pattern), features = a.features.join("+"), reason = a.reason, until = a.until));
    }
    meta.warnings.extend(final_judged.warnings);
    if let Some(why) = &meta.rebuild_failed {
        meta.warnings.push(said!("the rebuild with SWARog did not happen, because that build did not finish ({why}). \
             This result is not cached: build again to get the rebuild.", why));
    }
    // Named in the report, so that nothing outside the profile passes unsaid.
    for r in meta.scan.iter().filter(|r| r.prefetchw_as_hint > 0) {
        meta.warnings.push(said!("{file}: {prefetchw_as_hint} prefetchw instruction(s) the target profile does not list, accepted as a hint in 64-bit code (see docs/koval-toml.md)", file = r.file, prefetchw_as_hint = r.prefetchw_as_hint));
    }
    // A scan that looked at nothing does not say "clean".
    // What is not returned was not checked for anyone.
    if meta.scan.iter().filter(|r| !gone.contains(&r.file)).all(|r| r.instructions == 0 && r.undecodable_reached == 0) {
        let why = if !unread1.is_empty() || meta.warnings.iter().any(|w| w.starts_with("ISA scan failed")) {
            said!("the ISA scan could not read the result (see swarog.warnings and swarog.left_out)")
        } else if !gone.is_empty() {
            said!("the returned files hold no x86 code; the libraries that do were left out (see swarog.left_out)")
        } else {
            said!("the result holds no x86 program or library")
        };
        if meta.decision.starts_with("scan ") {
            meta.decision = said!("nothing was checked: {why}", why);
        }
        meta.warnings.push(not_checked_warning(&why));
        meta.not_checked = Some(why);
    }
    // Every returned file the scan did not read is named. A script or an ARM
    // program beside a clean one is not "clean".
    // Those of the build that is returned: `second` is there when it is the rebuilt one.
    let (no_code, by) = if second.is_some() { (no_code2, by2) } else { (no_code1, by) };
    meta.scanned_by = by.or(meta.scanned_by.take());
    let read: std::collections::BTreeSet<&str> = meta.scan.iter().map(|r| &r.file).chain(&gone).chain(&no_code).map(String::as_str).collect();
    meta.unread = match crate::unread::list(&chosen.out_dir, &read) {
        Ok(u) => u,
        Err(e) => {
            chosen.cleanup();
            if let Some(s) = second {
                s.cleanup();
            }
            return Err(e);
        }
    };
    if let Err(e) = reader.missed(&meta.unread, true) {
        chosen.cleanup();
        if let Some(s) = second {
            s.cleanup();
        }
        return Err(e);
    }
    if let Some(warning) = meta.unread.warning() {
        let claims_clean = meta.decision.contains("scan clean") || meta.decision.starts_with("every instruction");
        if meta.not_checked.is_none() && claims_clean {
            meta.decision.push(said!("; some returned files were not read"));
        }
        meta.warnings.push(warning);
    }
    meta.warnings.extend(left_out.iter().map(|l| l.warning()));
    meta.left_out = left_out;
    meta.guarded = final_judged.guarded;
    if let (true, swarog::PassOrigin::Plugin(p)) = (meta.applied, &plan.origin) {
        meta.package = Some(p.clone());
    }
    meta.unproven = final_judged.unproven;
    // Warnings about the deprecated key also go to the live view and the job
    // log, where a person looks.
    let in_log = ["[[swarog.exception]]", "is not in the result", "rebuild with SWARog did not happen", "nothing was checked", "not fully checked", "on x87 (80-bit intermediates)", crate::unread::NOT_READ];
    log_warnings(v, meta.warnings.iter().filter(|w| in_log.iter().any(|t| w.contains(t))));
    if let Some(s) = second {
        s.cleanup();
    }
    let result = (|| {
        crate::outputs::drop_files(&chosen.out_dir, &gone)?;
        let tt = time_travel_report(v, &chosen.out_dir)?;
        let ext = ext_link_report(v, &chosen.out_dir)?;
        if meta.applied {
            let f = chosen.out_dir.join(crate::outputs::SWAROG_RECORD);
            let text = serde_json::to_string_pretty(&serde_json::json!({ "schema": 1, "swarog": &meta }))
                .map_err(|e| e.to_string())?;
            std::fs::write(&f, text).map_err(|e| said!("write SWARog metadata: {why}", why = e))?;
        }
        package_outputs(&chosen.out_dir, &v.archive).map(|p| (p, tt, ext))
    })();
    let needs = chosen.needs.clone();
    crate::suggest::note_outputs(v.meta_dir, &chosen.out_dir);
    chosen.cleanup();
    result.map(|(p, tt, ext)| (p, Some(meta), tt, ext, needs))
}

/// [`build_checked_by`] with the server's own scan and no policy.
#[cfg(test)]
fn build_checked(v: &VmJob, run: &dyn Fn(&str, bool) -> Result<VmRun, RunError>) -> Result<VmBuilt, Said> {
    build_checked_by(v, run, &Reader { scanner: None, required: false, every_file: false, read: &|dir, flags, _| own_scan(dir, flags) })
}

/// What a 32-bit build's error about instructions outside the target adds.
fn note_32_bit(plan: &crate::swarog::Plan) -> Said {
    if plan.target_cpu == "x86-64" {
        Said::default()
    } else {
        Said::from("\n") + &crate::ctarget::note_32_bit()
    }
}

/// Appends `warnings` to the live view and the stored job log.
fn log_warnings<'a>(v: &VmJob, warnings: impl Iterator<Item = &'a Said>) {
    let lines: String = warnings.map(|w| format!("[koval: warning: {}]\n", &**w)).collect();
    if lines.is_empty() {
        return;
    }
    if let Some(live) = crate::live::current() {
        for l in lines.lines() {
            live.push_line(l);
        }
    }
    let artifacts_dir = v.archive.parent().unwrap_or(Path::new("."));
    let stored = std::fs::read(job_log_path(artifacts_dir, &v.job.id)).unwrap_or_default();
    let mut log = String::from_utf8_lossy(&stored).into_owned();
    if !log.is_empty() && !log.ends_with('\n') {
        log.push('\n');
    }
    log.push_str(&lines);
    write_job_log(artifacts_dir, &v.job.id, log_tail(&log, MAX_JOB_LOG_BYTES));
}

/// Outputs of one VM run (removed by `cleanup`).
pub struct VmRun {
    pub(crate) out_dir: PathBuf,
    pub(crate) work: PathBuf,
    /// What the binaries of a 32-bit build need (`ctarget::check_outputs`).
    pub(crate) needs: Option<crate::ctarget::Requirements>,
}

impl VmRun {
    pub(crate) fn cleanup(&self) {
        std::fs::remove_dir_all(&self.work).ok();
    }
}

/// The arguments of the build tools for `guest-build-c.sh`: those of the
/// configure step (`cmake`, `configure` or `meson`, only one of the lists can be set),
/// then those of `make` after a marker that validation keeps out of them.
pub(crate) fn guest_arguments(cmake: &[String], a: &crate::options::Arguments) -> Vec<String> {
    let mut out: Vec<String> = cmake.iter().chain(&a.configure).chain(&a.meson).cloned().collect();
    if !a.make.is_empty() {
        out.push(MAKE_MARKER.to_string());
        out.extend(a.make.iter().cloned());
    }
    out
}

/// Separates the `make` arguments in `/run/ctl/args`.
pub(crate) const MAKE_MARKER: &str = "--koval-make--";

/// What the end of a plugin's program means (`formats/plugin/PROTOCOL.md`). An
/// error comes with whether the plugin or its image is at fault, not the project.
pub(crate) fn plugin_verdict(who: &Said, entry: &str, res: &crate::sandbox::VmResult) -> Result<(), (Said, bool)> {
    use koval_plugin_format::protocol::Status;
    let said = res.answer.as_ref().and_then(|a| a.sentence());
    match (res.guest_exit, res.answer.as_ref().map(|a| a.status)) {
        (Some(0), Some(Status::Done)) => Ok(()),
        (Some(0), _) => Err((said!("{who} ended without the answer that it is done", who), true)),
        (Some(1), _) => Err((said!("{who} says: {said}", who, said = said.map_or_else(|| said!("nothing about the reason"), Said::from)), false)),
        (Some(2), _) => Err((said!("{who} did not understand the request: {said}", who, said = said.map_or_else(|| said!("it gives no reason"), Said::from)), true)),
        (Some(126 | 127), _) => Err((said!("{who} has no program {entry} that can be started", who, entry), true)),
        (Some(n), _) => Err((said!("{who} crashed (exit status {n})", who, n), false)),
        (None, _) => Err((said!("{who} did not come to its end", who), true)),
    }
}

/// What the log of a failed build adds to its message: the first error, marked
/// as the build's words, and packages that were not there.
fn own_words(log: &str, checkout: &Path) -> Said {
    let mut out = Said::default();
    if let Some(line) = crate::build_log::first_error(log) {
        out.push(said!(". The build's own words: \"{line}\"", line));
    }
    // One that the project brings as a submodule, which was not fetched, is not
    // for the image to have (`suggest` names the option).
    let plain = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let submodules: Vec<String> = crate::submodules::not_fetched(checkout).iter().map(|(path, _)| plain(path.rsplit('/').next().unwrap_or(path))).collect();
    let mut names = crate::build_log::not_found(log);
    names.retain(|n| !submodules.contains(&plain(n)));
    if !names.is_empty() {
        let names = names.join(", ");
        out.push("\n");
        out.push(said!("The build stopped because it did not find \"{names}\" (so its log calls it). The build image does not have it, and no option of KOVAL adds it today.", names));
    }
    out
}

/// Saves the log of a VM run and turns a failed guest build into an error
/// (`KV-B0003` when SWARog refused something).
pub(crate) fn finish_vm_run(
    cfg: &crate::sandbox::Config,
    v: &VmJob,
    vm_id: &str,
    with_swarog: bool,
    run: Result<crate::sandbox::VmResult, String>,
    what: &str,
) -> Result<VmRun, RunError> {
    let what = Said::stored(what);
    let work = cfg.jobs_dir.join(vm_id).with_extension("work");
    let artifacts_dir = v.archive.parent().unwrap_or(Path::new("."));
    let res = match run {
        Ok(r) => r,
        Err(e) => {
            std::fs::remove_dir_all(&work).ok();
            // No output disk (timeout, cancel, sandbox error): keep what the
            // live view saw of this build, so it can still be read.
            if let Some(live) = crate::live::current() {
                let b = live.read_after(0, crate::live::RING_MAX_LINES, crate::live::RING_MAX_BYTES);
                // In a second build the ring also holds the first one.
                let own = if vm_id == v.job.id { 0 } else { b.lines.iter().rposition(|l| l == BUILD_2_HEADER).map_or(0, |i| i + 1) };
                let mut text: String = b.lines[own..].iter().flat_map(|l| [l.as_str(), "\n"]).collect();
                if !text.is_empty() || vm_id != v.job.id {
                    text.push_str(&format!("[koval: the VM did not finish ({}); this is the live console view of this build, not its full log]\n", &*e));
                    save_build_log(artifacts_dir, v, vm_id, &text);
                }
            }
            let infrastructure = !e.starts_with(crate::sandbox::REFUSED_OUTPUT);
            return Err(RunError { message: crate::tool_words::said(&e), infrastructure });
        }
    };
    save_build_log(artifacts_dir, v, vm_id, &res.guest_log);
    let verdict = cfg.entry.as_deref().map(|entry| {
        let who = cfg.plugin.as_ref().map_or(said!("the plugin"), |p| said!("the plugin {path} {version}", path = p.id, version = p.version));
        plugin_verdict(&who, entry, &res)
    });
    if res.guest_exit != Some(0) || matches!(verdict, Some(Err(_))) {
        crate::suggest::note_downloads(v.meta_dir, &res.out_dir);
        // A failing link-layer oracle stops the guest before the build; the
        // results are judged here, before they are removed.
        let stopped = v.ext_link.and_then(|p| {
            if res.guest_exit == Some(crate::extlink::ORACLE_EXIT) {
                crate::extlink::stopped_before_build(p, &res.out_dir)
            } else {
                crate::extlink::replacement_failed(res.guest_exit, &res.guest_log)
            }
        });
        std::fs::remove_dir_all(&work).ok();
        if let Some(e) = stopped {
            return Err(e.into());
        }
        let code = if with_swarog && res.guest_log.contains("swarog: ") {
            format!("{}: ", crate::swarog::CODE_FAILED)
        } else {
            String::new()
        };
        let message = |own: &Said| said!("{code}{what}{how} failed in the sandbox (exit {status}){own}\n{log}", code, what, how = if with_swarog { said!(" with SWARog") } else { Said::default() }, status = format!("{:?}", res.guest_exit), own, log = truncate_stderr(&res.guest_log));
        if (cfg.pass.is_some() || !cfg.blocks.is_empty()) && res.guest_exit == Some(crate::sandbox::DISK_EXIT) {
            // Said by the guest's first program, before anything of the project;
            // another try would end the same.
            return Err(RunError::from(message(&Said::default())));
        }
        // Without an exit status the guest never got to the end of the build.
        let infrastructure = res.guest_exit.is_none() || matches!(verdict, Some(Err((_, true))));
        // Lists show the first line of a message: it says what the build said.
        let own = if infrastructure { Said::default() } else { own_words(&res.guest_log, v.build_dir) };
        if !infrastructure && vm_id == v.job.id {
            crate::suggest::note_failed(v.meta_dir);
        }
        let message = match verdict {
            Some(Err((said, _))) => said!("{code}{what} failed: {said}{own}\n{log}", code, what, said, own, log = truncate_stderr(&res.guest_log)),
            _ => message(&own),
        };
        return Err(RunError { message, infrastructure });
    }
    Ok(VmRun { out_dir: res.out_dir, work, needs: None })
}

/// Packs the validated guest outputs into a tar.gz: the files that were
/// scanned (`outputs::files`) and the library links the host makes itself.
pub(crate) fn package_outputs(out_dir: &Path, archive: &Path) -> Result<PathBuf, Said> {
    let mut names = crate::outputs::files(out_dir)?;
    if names.is_empty() {
        return Err(said!("Build succeeded but returned no artifacts"));
    }
    names.extend(crate::outputs::add_links(out_dir, &names)?);
    names.sort();
    // A header tree can exceed the command line, so tar reads the names from a
    // file (with --null they are taken literally).
    let list = out_dir.join(".koval-pack");
    let text: String = names.iter().flat_map(|n| [n.as_str(), "\0"]).collect();
    std::fs::write(&list, text).map_err(|e| said!("Failed to package build artifacts: {why}", why = e))?;
    let archive_s = archive.to_string_lossy().to_string();
    let out_s = out_dir.to_string_lossy().to_string();
    let list_s = list.to_string_lossy().to_string();
    let tar_args = ["-czf", &archive_s, "-C", &out_s, "--no-recursion", "--null", "-T", &list_s];
    let done = run_with_timeout("tar", &tar_args, &HashMap::new(), out_dir, 600);
    std::fs::remove_file(&list).ok();
    match done {
        Ok(o) if o.status.success() => Ok(archive.to_path_buf()),
        _ => Err(said!("Failed to package build artifacts")),
    }
}

pub(crate) fn sha256_file(path: &Path) -> std::io::Result<String> {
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

/// Whether the archive at `path` still has the recorded SHA-256.
fn archive_matches(path: &Path, expected: &str) -> bool {
    match sha256_file(path) {
        Ok(got) if got.eq_ignore_ascii_case(expected) => true,
        Ok(_) => {
            tracing::warn!("cached archive differs from its recorded digest; rebuilding");
            false
        }
        Err(_) => false,
    }
}

/// `error_msg` of a cancelled job.
pub const CANCELLED_MSG: &str = koval_lang::known!("KV-C0001: cancelled on request");
/// `error_msg` of a job ended because its principal was revoked or expired.
pub const OWNER_REVOKED_MSG: &str = koval_lang::known!("KV-C0001: cancelled: the account that asked for it is not active");

/// Returns (artifact path, sha256, build metadata) of a finished build in the
/// cache of `owner`, if any.
pub(crate) fn lookup_cached_artifact(conn: &Connection, owner: i64, cache_key: &str) -> Option<(PathBuf, String, Option<String>)> {
    let job_id = db::get_cache_entry(conn, owner, cache_key).ok()??;
    let status = db::get_job_status(conn, &job_id).ok()??;
    if status.status != "done" {
        return None;
    }
    let (file_path, _, sha) = db::get_artifact(conn, &job_id).ok()??;
    let path = PathBuf::from(file_path);
    let meta = db::get_job_build_metadata(conn, &job_id).ok().flatten();
    if path.is_file() {
        Some((path, sha, meta))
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
    build_metadata: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let finished_str = crate::clock::now_stored();
    let webhooks = {
        let conn = conn_mutex.lock().unwrap();
        db::insert_artifact(&conn, &job.id, &archive_path.to_string_lossy(), file_size, &sha256_hash)?;
        if let Some(m) = build_metadata {
            db::set_job_build_metadata(&conn, &job.id, m)?;
        }
        if let Some(key) = cache_key {
            db::insert_cache_entry(&conn, key, &job.id, &finished_str)?;
        }
        db::finish_job(&conn, &job.id, "done", &finished_str, None)?;
        db::get_webhooks_delivery_info(&conn, job.token_id).ok().unwrap_or_default()
    };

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
            tracing::error!("Failed to get Tokio handle for webhook delivery");
        }
    }
    Ok(())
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

/// Receives a command's stdout while it runs (instead of collecting it).
pub type StdoutSink = Box<dyn FnMut(&[u8]) + Send>;

/// How long a cancelled command gets after SIGTERM before the timeout path
/// (SIGKILL to its process group) runs.
const CANCEL_GRACE_SECS: u64 = 5;

/// Called once when a command is cancelled or timed out.
pub type StopHook = Box<dyn Fn() + Send>;

/// SIGKILL to a whole process group (best effort).
fn kill_group(pid: u32) {
    #[cfg(unix)]
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", pid)])
        .stderr(std::process::Stdio::null())
        .status();
}

/// Error kind of a command stopped by a cancel request.
pub const CANCELLED_KIND: std::io::ErrorKind = std::io::ErrorKind::Interrupted;

pub fn run_with_timeout(
    program: &str,
    args: &[&str],
    envs: &HashMap<String, String>,
    dir: &std::path::Path,
    timeout_secs: u64,
) -> Result<std::process::Output, std::io::Error> {
    run_with_timeout_ex(program, args, envs, dir, timeout_secs, None, None)
}

/// Runs a command with a time limit. Of stdout the first 16 MiB are returned,
/// of a longer stderr the first and the last 8 MiB; the rest is read and
/// dropped. With `stdout_sink`, stdout is passed
/// to the sink as it arrives (and drained to the end, so the child never
/// blocks on a full pipe); the returned `stdout` is then empty.
///
/// On a worker thread that runs a job (`live::register`), a cancel request
/// for that job stops the command: SIGTERM to the child, then after a grace
/// period the same SIGKILL path as a timeout; what is left of its process
/// group is killed in any case. The error then has kind [`CANCELLED_KIND`].
///
/// `on_stop` replaces the signals' effect for a command this user may not
/// signal (the jail helper runs as root): it asks the command to stop by
/// other means, and the function then waits until the command has ended.
pub fn run_with_timeout_ex(
    program: &str,
    args: &[&str],
    envs: &HashMap<String, String>,
    dir: &std::path::Path,
    timeout_secs: u64,
    stdout_sink: Option<StdoutSink>,
    on_stop: Option<StopHook>,
) -> Result<std::process::Output, std::io::Error> {
    start_command(program, args, envs, dir, timeout_secs, Watching { stdout_sink, on_stop, stop: None })
}

/// [`run_with_timeout`], and a flag of the caller that ends the command like
/// the timeout does; the error then has the kind of a timeout.
pub(crate) fn run_watched(
    program: &str,
    args: &[&str],
    envs: &HashMap<String, String>,
    dir: &std::path::Path,
    timeout_secs: u64,
    stop: Option<&std::sync::atomic::AtomicBool>,
) -> Result<std::process::Output, std::io::Error> {
    start_command(program, args, envs, dir, timeout_secs, Watching { stdout_sink: None, on_stop: None, stop })
}

/// Who looks at a command while it runs.
struct Watching<'a> {
    stdout_sink: Option<StdoutSink>,
    on_stop: Option<StopHook>,
    stop: Option<&'a std::sync::atomic::AtomicBool>,
}

/// Most of one output stream of a command that is kept.
const KEPT_OUTPUT: usize = 16 << 20;

/// Reads a pipe to its end and keeps at most [`KEPT_OUTPUT`] bytes: the
/// start, or with `ends` the start and the end with a line between them.
async fn read_kept(mut pipe: impl tokio::io::AsyncRead + Unpin, ends: bool) -> Vec<u8> {
    use tokio::io::AsyncReadExt;
    const CUT: &[u8] = b"\n[... output cut ...]\n";
    let half = KEPT_OUTPUT / 2;
    let (head_size, tail_size) = if ends { (half, half - CUT.len()) } else { (KEPT_OUTPUT, 0) };
    let (mut head, mut tail, mut cut) = (Vec::new(), std::collections::VecDeque::<u8>::new(), false);
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        let n = match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let (first, rest) = chunk[..n].split_at(n.min(head_size - head.len()));
        head.extend_from_slice(first);
        tail.extend(rest);
        if tail.len() > tail_size {
            tail.drain(..tail.len() - tail_size);
            cut = true;
        }
    }
    if cut && ends {
        head.extend_from_slice(CUT);
    }
    head.extend(tail);
    head
}

fn start_command(
    program: &str,
    args: &[&str],
    envs: &HashMap<String, String>,
    dir: &std::path::Path,
    timeout_secs: u64,
    watching: Watching,
) -> Result<std::process::Output, std::io::Error> {
    use tokio::io::AsyncReadExt;

    let Watching { stdout_sink, on_stop, stop } = watching;
    let cancel = crate::live::current().map(|l| l.cancel_flag());
    if cancel.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) {
        return Err(std::io::Error::new(CANCELLED_KIND, "job cancelled"));
    }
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
        let stderr = child.stderr.take().expect("stderr is piped");
        let stdout_task = tokio::spawn(async move {
            match stdout_sink {
                None => read_kept(stdout, false).await,
                Some(mut sink) => {
                    let mut chunk = vec![0u8; 16 * 1024];
                    loop {
                        match stdout.read(&mut chunk).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => sink(&chunk[..n]),
                        }
                    }
                    Vec::new()
                }
            }
        });
        let stderr_task = tokio::spawn(read_kept(stderr, true));

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
        let cancelled = || cancel.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst));
        let mut was_cancelled = false;
        let waited = loop {
            let step = tokio::time::Instant::now() + std::time::Duration::from_millis(200);
            match tokio::time::timeout_at(step.min(deadline), child.wait()).await {
                Ok(r) => break Ok(r),
                Err(_) if tokio::time::Instant::now() >= deadline => break Err(()),
                Err(_) if stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst)) => break Err(()),
                Err(_) if cancelled() => {
                    was_cancelled = true;
                    if let Some(stop) = &on_stop {
                        stop();
                        break Ok(child.wait().await);
                    }
                    let pid = child.id();
                    #[cfg(unix)]
                    if let Some(pid) = pid {
                        let _ = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).stderr(std::process::Stdio::null()).status();
                    }
                    let grace = tokio::time::Instant::now() + std::time::Duration::from_secs(CANCEL_GRACE_SECS);
                    match tokio::time::timeout_at(grace.min(deadline), child.wait()).await {
                        Ok(r) => {
                            // The command ended; its children may not have.
                            if let Some(pid) = pid {
                                kill_group(pid);
                            }
                            break Ok(r);
                        }
                        Err(_) => break Err(()),
                    }
                }
                Err(_) => {}
            }
        };
        if was_cancelled {
            // Same draining as below, then report the cancel.
            if let Ok(Ok(_)) = &waited {
                let grace = std::time::Duration::from_secs(10);
                let _ = tokio::time::timeout(grace, stdout_task).await;
                let _ = tokio::time::timeout(grace, stderr_task).await;
                return Err(std::io::Error::new(CANCELLED_KIND, "job cancelled"));
            }
        }
        match waited {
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
            Err(()) => {
                if let Some(stop) = &on_stop {
                    stop();
                }
                if let Some(pid) = child.id() {
                    kill_group(pid);
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
                stdout_task.abort();
                stderr_task.abort();
                if was_cancelled {
                    return Err(std::io::Error::new(CANCELLED_KIND, "job cancelled"));
                }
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
pub fn read_project_file(path: &Path) -> Result<Option<String>, Said> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(said!("Failed to read {name}", name)),
    };
    if !meta.file_type().is_file() {
        return Err(said!("{name} must be a regular file (symlinks are not allowed)", name));
    }
    if meta.len() > MAX_PROJECT_FILE_BYTES {
        return Err(said!("{name} is too large", name));
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|_| said!("Failed to read {name}", name))
}

/// The VM id of a job's second build. Derived from the job id (UUID version 8
/// instead of 4), so that the next start of the server can tell whose work
/// directory it finds.
fn second_build_id(job_id: &str) -> String {
    vm_id(job_id, 8)
}

/// The VM id of the scanner that reads the first or the second build. An id of
/// its own: a machine begins by emptying its folder, and the files it shall read
/// lie in that of the build.
fn scan_id(job_id: &str, second: bool) -> String {
    vm_id(job_id, if second { 10 } else { 9 })
}

fn vm_id(job_id: &str, version: u8) -> String {
    match uuid::Uuid::parse_str(job_id) {
        Ok(id) => {
            let mut bytes = id.into_bytes();
            bytes[6] = (bytes[6] & 0x0f) | (version << 4);
            uuid::Uuid::from_bytes(bytes).to_string()
        }
        Err(_) => uuid::Uuid::new_v4().to_string(),
    }
}

/// The job a VM id belongs to (see [`second_build_id`] and [`scan_id`]).
pub(crate) fn job_of_vm_id(vm_id: &str) -> String {
    let mut id = vm_id.to_string();
    if id.len() == 36 && matches!(id.as_bytes()[14], b'8' | b'9' | b'a') {
        id.replace_range(14..15, "4");
    }
    id
}

pub(crate) fn build_dir_for(job_id: &str) -> PathBuf {
    std::env::temp_dir().join(format!("koval_build_{}", job_id))
}

pub(crate) fn meta_dir_for(job_id: &str) -> PathBuf {
    std::env::temp_dir().join(format!("koval_meta_{}", job_id))
}

fn cleanup_job_dirs(build_dir: &Path, meta_dir: &Path) {
    std::fs::remove_dir_all(build_dir).ok();
    std::fs::remove_dir_all(meta_dir).ok();
}

/// Fetches `git_ref` (branch, tag or commit SHA) of `url` into `dest` and
/// returns the resolved commit SHA of the checked-out tree.
pub fn fetch_source(url: &str, git_ref: &str, dest: &Path) -> Result<String, Said> {
    // A shallow `git clone` only contains the default branch tip, and
    // `git checkout -- <ref>` treats <ref> as a pathspec. Instead, fetch
    // exactly the requested ref (branch, tag or commit SHA) and detach on it.
    #[cfg(test)]
    let local = test_remotes::local(url);
    #[cfg(not(test))]
    let local: Option<String> = None;
    // Checked and resolved before `git` is started.
    let (url, options, protocol) = match local {
        Some(path) => (path, Vec::new(), "file"),
        None => match crate::source::git_options(url) {
            Ok(options) => (url.to_string(), options, "https"),
            Err(crate::source::Denied::Refused(why)) => return Err(why),
            Err(crate::source::Denied::Unresolved) => return Err(said!("Failed to fetch git ref: {git_ref}", git_ref)),
        },
    };
    let url = url.as_str();
    // The first step of the job's fetch: its time starts here.
    let clock = crate::room::Clock::start(dest, fetch_timeout_secs());
    let git = crate::hostgit::Git::new(dest, protocol, &clock);

    std::fs::create_dir_all(dest)
        .map_err(|e| said!("Failed to create build directory: {why}", why = e))?;

    if !git.write(dest, &crate::hostgit::INIT)?.status.success() {
        return Err(said!("Failed to initialise build repository"));
    }
    let mut fetch: Vec<&str> = options.iter().map(String::as_str).collect();
    fetch.extend(["fetch", "-q", "--depth=1", "--no-tags", "--no-recurse-submodules", "--", url, git_ref]);
    let fetched = git.write(dest, &fetch)?;
    if !fetched.status.success() {
        if crate::source::is_redirect(&fetched.stderr) {
            return Err(Said::stored(crate::source::REDIRECTS));
        }
        return Err(said!("Failed to fetch git ref: {git_ref}", git_ref));
    }
    if !git.write(dest, &["-c", "advice.detachedHead=false", "checkout", "-q", "--detach", "FETCH_HEAD"])?.status.success() {
        return Err(said!("Failed to checkout git ref: {git_ref}", git_ref));
    }

    resolve_head(&git, dest)
}

/// Test builds only: lets a test serve an `https://` project URL from a local
/// repository (the URL check stays in force).
#[cfg(test)]
pub(crate) mod test_remotes {
    use std::collections::HashMap;
    use std::sync::Mutex;

    static REMOTES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    pub fn serve(url: &str, repo: &std::path::Path) {
        let mut m = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
        m.get_or_insert_with(HashMap::new).insert(url.to_string(), repo.to_string_lossy().into_owned());
    }

    /// The local repository that stands for `url` in a test: one that was
    /// [`serve`]d, or a `file://` address a test gave directly.
    pub fn local(url: &str) -> Option<String> {
        let path = resolve(url);
        (path != url || url.starts_with("file://")).then_some(path)
    }

    pub fn resolve(url: &str) -> String {
        let m = REMOTES.lock().unwrap_or_else(|e| e.into_inner());
        m.as_ref().and_then(|m| m.get(url)).cloned().unwrap_or_else(|| url.to_string())
    }
}

pub(crate) fn fetch_timeout_secs() -> u64 {
    std::env::var("KOVAL_FETCH_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(600)
}

/// Effective CMake arguments of a job (koval.toml, then the request's), or the
/// reason they are refused: Rust projects and non-CMake C projects take none,
/// from either source. An empty list asks for nothing.
pub(crate) fn resolve_cmake_args(detection: &Detection, raw_toml: &str, request_args: &[String]) -> Result<Vec<String>, Said> {
    detection.backend().cmake_args(detection, raw_toml, request_args)
}

/// Committer time of HEAD in seconds since the epoch (`git log -1 --format=%ct`).
pub(crate) fn commit_epoch(dest: &Path) -> Result<String, Said> {
    let clock = crate::room::Clock::go_on(dest, fetch_timeout_secs());
    let out = crate::hostgit::Git::new(dest, "", &clock).run(dest, &["log", "-1", "--format=%ct", "HEAD"])?;
    if !out.status.success() {
        return Err(said!("Failed to read the commit time of the checked-out commit"));
    }
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if t.is_empty() || t.len() > 15 || !t.chars().all(|c| c.is_ascii_digit()) {
        return Err(said!("Unexpected output from git log"));
    }
    Ok(t)
}

fn resolve_head(git: &crate::hostgit::Git, dest: &Path) -> Result<String, Said> {
    let output = git.run(dest, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    if !output.status.success() {
        return Err(said!("Failed to resolve checked-out commit"));
    }
    let sha = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if sha.len() < 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(said!("Unexpected output from git rev-parse"));
    }
    Ok(sha)
}

/// Shortens a build log for the job's error message. Keeps the first 20 and
/// the last 80 lines (compiler errors are at the end), and at most 4096
/// characters (1024 from the start, 3072 from the end).
pub fn truncate_stderr(stderr: &str) -> String {
    const HEAD_LINES: usize = 20;
    const TAIL_LINES: usize = 80;
    const HEAD_CHARS: usize = 1024;
    const TAIL_CHARS: usize = 3072;
    const MARKER: &str = "[... build log truncated; full log: GET /build/<id>/log ...]";

    let lines: Vec<&str> = stderr.lines().collect();
    let (head, tail) = if lines.len() > HEAD_LINES + TAIL_LINES {
        (lines[..HEAD_LINES].join("\n"), lines[lines.len() - TAIL_LINES..].join("\n"))
    } else {
        (stderr.to_string(), String::new())
    };
    let joined = if tail.is_empty() { head.clone() } else { format!("{}\n{}\n{}", head, MARKER, tail) };
    if joined.chars().count() <= HEAD_CHARS + TAIL_CHARS {
        return if tail.is_empty() && joined == stderr { joined } else { format!("{}\n", joined) };
    }
    let all: Vec<char> = joined.chars().collect();
    let h: String = all[..HEAD_CHARS].iter().collect();
    let t: String = all[all.len() - TAIL_CHARS..].iter().collect();
    format!("{}\n{}\n{}\n", h, MARKER, t)
}

/// Largest build log kept per job (the end is kept).
const MAX_JOB_LOG_BYTES: usize = 8 * 1024 * 1024;

/// Path of a job's full build log in the artifacts directory.
pub fn job_log_path(artifacts_dir: &Path, job_id: &str) -> PathBuf {
    artifacts_dir.join(format!("{}.log", job_id))
}

/// First line of a job log that holds two builds. A log of one build has no
/// header.
pub const BUILD_1_HEADER: &str = "[koval: build 1 of 2, without SWARog]";
/// The line between the first build's log and the second's.
pub const BUILD_2_HEADER: &str = "[koval: build 2 of 2, rebuilt with SWARog because the first one had instructions outside the target]";

/// The last `max` bytes of a log, from the start of a line where possible.
fn log_tail(log: &str, max: usize) -> &str {
    if log.len() <= max {
        return log;
    }
    let mut start = log.len() - max;
    while !log.is_char_boundary(start) {
        start += 1;
    }
    let tail = &log[start..];
    match tail.find('\n') {
        Some(i) if i + 1 < tail.len() => &tail[i + 1..],
        _ => tail,
    }
}

/// One job log of two builds, at most [`MAX_JOB_LOG_BYTES`]. The second
/// build is the one that decides, so it keeps its end first; the first build
/// gets the room that is left and also loses its start, not its end.
fn join_build_logs(first: &str, second: &str) -> String {
    const CUT: &str = "[koval: the start of this build's log was cut]\n";
    let fixed = BUILD_1_HEADER.len() + BUILD_2_HEADER.len() + 3 + 2 * CUT.len();
    let room = MAX_JOB_LOG_BYTES - fixed;
    let s = log_tail(second, room);
    let f = log_tail(first, room - s.len());
    let mut out = String::with_capacity(fixed + f.len() + s.len());
    out.push_str(BUILD_1_HEADER);
    out.push('\n');
    if f.len() < first.len() {
        out.push_str(CUT);
    }
    out.push_str(f);
    if !f.is_empty() && !f.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(BUILD_2_HEADER);
    out.push('\n');
    if s.len() < second.len() {
        out.push_str(CUT);
    }
    out.push_str(s);
    out
}

/// Replaces a job's log in one step, so a reader never sees half of it.
fn write_job_log(artifacts_dir: &Path, job_id: &str, log: &str) {
    let path = job_log_path(artifacts_dir, job_id);
    let tmp = artifacts_dir.join(format!("{}.log.tmp", job_id));
    if let Err(e) = std::fs::write(&tmp, log).and_then(|_| std::fs::rename(&tmp, &path)) {
        tracing::error!(job = %job_id, "cannot store the build log: {e}");
    }
}

/// The first build needs a rebuild: its log gets a header, and the live
/// view starts again with the same lines, so that both stay the same text.
fn begin_second_build(artifacts_dir: &Path, job_id: &str) {
    let first = std::fs::read(job_log_path(artifacts_dir, job_id)).unwrap_or_default();
    let both = join_build_logs(&String::from_utf8_lossy(&first), "");
    write_job_log(artifacts_dir, job_id, &both);
    if let Some(live) = crate::live::current() {
        live.restart_with(both.as_bytes());
        live.set_phase("rebuild");
    }
}

/// Stores the guest log of one build in the job's log: the first build alone,
/// the second after the first (`begin_second_build` wrote the headers).
fn save_build_log(artifacts_dir: &Path, v: &VmJob, vm_id: &str, log: &str) {
    if vm_id == v.job.id {
        write_job_log(artifacts_dir, &v.job.id, log_tail(log, MAX_JOB_LOG_BYTES));
        return;
    }
    let stored = std::fs::read(job_log_path(artifacts_dir, &v.job.id)).unwrap_or_default();
    let stored = String::from_utf8_lossy(&stored);
    // Server-written: header 1, the first log, header 2 at the very end.
    let first = stored.strip_prefix(BUILD_1_HEADER).and_then(|s| s.strip_prefix('\n')).unwrap_or(&stored);
    let first = first.strip_suffix('\n').and_then(|s| s.strip_suffix(BUILD_2_HEADER)).unwrap_or(first);
    write_job_log(artifacts_dir, &v.job.id, &join_build_logs(first, log));
}

/// Servers before 2026-12-20 stored the log of a rebuild as
/// `<job>.swarog.log`, which no endpoint returned and nothing removed. Puts
/// each of them into its job's log and removes it. Returns how many.
pub fn merge_old_rebuild_logs(artifacts_dir: &Path) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(artifacts_dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".swarog.log").filter(|id| crate::routes::log::is_job_id(id)) else { continue };
        let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).to_string());
        let Ok(second) = read(&e.path()) else { continue };
        let first = read(&job_log_path(artifacts_dir, id)).unwrap_or_default();
        // Already merged by a run that stopped before the removal.
        if !first.starts_with(BUILD_1_HEADER) {
            write_job_log(artifacts_dir, id, &join_build_logs(&first, &second));
        }
        if read(&job_log_path(artifacts_dir, id)).is_ok_and(|s| s.starts_with(BUILD_1_HEADER)) && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

pub fn validate_git_ref(git_ref: &str) -> Result<(), Said> {
    if git_ref.is_empty() {
        return Err(said!("Invalid git_ref: empty"));
    }
    if git_ref.len() > 256 {
        return Err(said!("Invalid git_ref: too long"));
    }
    if git_ref.starts_with('-') {
        return Err(said!("Invalid git_ref: starts with '-'"));
    }
    if git_ref.contains("..") {
        return Err(said!("Invalid git_ref: contains '..'"));
    }
    if git_ref.contains('\0') {
        return Err(said!("Invalid git_ref: contains null bytes"));
    }
    for c in git_ref.chars() {
        if !c.is_ascii_alphanumeric() && c != '-' && c != '.' && c != '_' && c != '/' {
            return Err(said!("Invalid git_ref: character '{c}' not allowed", c));
        }
    }
    Ok(())
}

/// The rules of [`crate::source`] that need no network.
pub fn validate_project_url(url: &str) -> Result<(), Said> {
    crate::source::check(url, &crate::source::allowed_hosts()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job built twice (plain, then with SWARog) whose second build fails
    /// its time-travel test: the error says "See the job log", so the job log
    /// must hold both builds in order.
    #[test]
    fn test_job_log_holds_both_builds_when_the_second_fails() {
        use crate::swarog::{Enable, Plan, PluginIdentity, Policy};
        let root = std::env::temp_dir().join(format!("koval_two_builds_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("jobs")).unwrap();
        // Two programs: one with an AVX2 instruction, one without.
        for (name, body) in [("dirty", "__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");"), ("clean", "")] {
            let c = root.join(format!("{name}.c"));
            std::fs::write(&c, format!("int main(void) {{ {body} return 0; }}\n")).unwrap();
            let s = Command::new("gcc").arg("-o").arg(root.join(name)).arg(&c).status().expect("gcc");
            assert!(s.success());
        }
        let env = |k: &str| (k == "KOVAL_SANDBOX").then(|| "host-unsafe-dev".to_string());
        let mut cfg = crate::sandbox::Config::from_lookup(env).unwrap();
        cfg.jobs_dir = root.join("jobs");
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = ["sse", "sse2", "cx16", "popcnt"].iter().map(|s| s.to_string()).collect();
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(), token_id: 1, project: "https://example.invalid/p".into(), git_ref: "main".into(), hardware,
            binary: None, package: None, target: None, job_type: "standard".into(), pgo_source_job_id: None, cmake_args: None, options: Default::default(),
        };
        let plan = Plan {
            target_cpu: "x86-64",
            compilers: (crate::swarog::GUEST_CC, crate::swarog::GUEST_CXX),
            origin: Default::default(),
            policy: Policy { enable: Enable::Auto, ..Default::default() },
            scan: true,
            unscannable: None,
            first_with_swarog: false,
            features: vec!["+sse2".into()],
            compiler_overridden: None,
            plugin: Some(PluginIdentity {
                swarog_version: "t".into(), commit: "t".into(), llvm_version: "19".into(), plugin_path: "/p".into(),
                plugin_sha256: "00".into(), wrapper_sha256: String::new(), assembler_sha256: String::new(), smoke_test: String::new(),
            }),
        };
        let tt = crate::timetravel::parse_policy("[time_travel]\nrun = [\"prog\"]\n").unwrap().unwrap();
        let detection = crate::backend::Detection::Rust(crate::backend::rust::BuildMode::SinglePackage("p".into()));
        let build_config = forge::BuildConfig { rustflags: String::new(), env: HashMap::new(), features: vec![] };
        let v = VmJob {
            fetch: &[],
            job: &job, build_dir: &root, meta_dir: &root, detection: &detection, build_config: &build_config, rustflags: "",
            c_flags: &Default::default(), swarog: Some(&plan), cmake_args: &[], arguments: &Default::default(), source_date_epoch: "1", pgo_merged: None,
            hardware_json: None, archive: root.join("out.tar.gz"), timeout_secs: 60, time_travel: Some(&tt), ext_link: None, rootfs: (&root).into(),
        };
        // The VM's part: live lines, the returned program and its log.
        let run = |vm_id: &str, with_swarog: bool| {
            let (prog, log) = if with_swarog { ("clean", "second one\nsecond two\n") } else { ("dirty", "first one\nfirst two\n") };
            if let Some(l) = crate::live::current() {
                l.push_bytes(log.as_bytes());
            }
            let out_dir = cfg.jobs_dir.join(vm_id).with_extension("work").join("out");
            std::fs::create_dir_all(&out_dir).unwrap();
            std::fs::copy(root.join(prog), out_dir.join("prog")).unwrap();
            finish_vm_run(&cfg, &v, vm_id, with_swarog, Ok(crate::sandbox::VmResult { out_dir, guest_exit: Some(0), guest_log: log.to_string(), answer: None }), "build")
        };
        let reg = crate::live::register(&job.id);
        let Err(err) = build_checked(&v, &run) else { panic!("no time-travel results: the job must fail") };
        assert!(err.contains("See the job log"), "{err:?}");
        let log = std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap();
        assert_eq!(
            log,
            "[koval: build 1 of 2, without SWARog]\nfirst one\nfirst two\n\
             [koval: build 2 of 2, rebuilt with SWARog because the first one had instructions outside the target]\nsecond one\nsecond two\n"
        );
        assert!(!root.join(format!("{}.swarog.log", job.id)).exists());
        // The live view has the same lines with the same numbers.
        let live = reg.live();
        assert_eq!(live.read_after(0, 100, 1 << 20).lines, log.lines().collect::<Vec<_>>());
        live.compare_with_stored(&job_log_path(&root, &job.id));
        assert!(live.matches_stored());
        drop(reg);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn test_joined_log_never_loses_the_end_of_the_second_build() {
        let big = |tag: &str, n: usize| (0..n).map(|i| format!("{tag} line {i:08}\n")).collect::<String>();
        let (f, s) = (big("first", 400_000), big("second", 200_000)); // 8.0 MB and 4.2 MB
        let j = join_build_logs(&f, &s);
        assert!(j.len() <= MAX_JOB_LOG_BYTES && j.len() > MAX_JOB_LOG_BYTES - 200, "{}", j.len());
        assert!(j.ends_with(&s), "the whole second build is kept");
        assert!(j.starts_with(&format!("{BUILD_1_HEADER}\n[koval: the start of this build's log was cut]\nfirst line ")));
        assert!(j.contains(&format!("first line 00399999\n{BUILD_2_HEADER}\nsecond line 00000000\n")));
        // A second build larger than the cap: its end is kept.
        let j = join_build_logs("first\n", &big("second", 500_000));
        assert!(j.len() <= MAX_JOB_LOG_BYTES);
        assert!(j.ends_with("second line 00499999\n") && j.starts_with(BUILD_1_HEADER) && j.contains(BUILD_2_HEADER));
        assert_eq!(log_tail("a\n\u{17c}\u{17c}\u{17c}\nend\n", 8), "end\n");
    }

    #[test]
    fn test_old_rebuild_logs_are_merged_and_removed() {
        let dir = std::env::temp_dir().join(format!("koval_old_logs_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ids: Vec<String> = (0..2).map(|_| uuid::Uuid::new_v4().to_string()).collect();
        std::fs::write(job_log_path(&dir, &ids[0]), "one").unwrap();
        for id in &ids {
            std::fs::write(dir.join(format!("{id}.swarog.log")), "two\n").unwrap();
        }
        std::fs::write(dir.join("notes.swarog.log"), "not a job").unwrap();
        assert_eq!(merge_old_rebuild_logs(&dir), 2);
        let read = |id: &str| std::fs::read_to_string(job_log_path(&dir, id)).unwrap();
        assert_eq!(read(&ids[0]), format!("{BUILD_1_HEADER}\none\n{BUILD_2_HEADER}\ntwo\n"));
        assert_eq!(read(&ids[1]), format!("{BUILD_1_HEADER}\n{BUILD_2_HEADER}\ntwo\n"));
        // An interrupted merge: the log is merged already, the file is only removed.
        std::fs::write(dir.join(format!("{}.swarog.log", ids[0])), "two\n").unwrap();
        assert_eq!(merge_old_rebuild_logs(&dir), 1);
        assert_eq!(read(&ids[0]).matches("two").count(), 1);
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".swarog.log")).collect();
        assert_eq!(left.len(), 1, "only the file that is no job's");
        std::fs::remove_dir_all(&dir).ok();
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

        // HEAD is the default branch, whatever its name; "main" stays "main".
        let status = std::process::Command::new("git").args(["checkout", "-q", "feature"]).current_dir(&src).status().unwrap();
        assert!(status.success());
        let d5 = root.join("d5");
        assert_eq!(fetch_source(&url, "HEAD", &d5).expect("fetching HEAD must succeed"), feature_sha);
        let d6 = root.join("d6");
        assert_ne!(fetch_source(&url, "main", &d6).unwrap(), feature_sha);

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
        assert!(lookup_cached_artifact(&conn, token_id, "key").is_none());

        db::update_job_status(&conn, "job-a", "done", None, Some("2026-12-17T00:01:00Z"), None).unwrap();
        let (path, sha, meta) = lookup_cached_artifact(&conn, token_id, "key").expect("cache hit");
        assert_eq!(path, archive);
        assert_eq!(sha, "abc");
        assert_eq!(meta, None);
        // The build metadata of the original job comes with a cache hit.
        db::set_job_build_metadata(&conn, "job-a", "{\"schema\":1}").unwrap();
        assert_eq!(lookup_cached_artifact(&conn, token_id, "key").unwrap().2.as_deref(), Some("{\"schema\":1}"));

        // Another user's cache -> miss.
        assert!(lookup_cached_artifact(&conn, token_id + 1, "key").is_none());

        // Unknown key -> miss; missing file -> miss.
        assert!(lookup_cached_artifact(&conn, token_id, "other").is_none());
        std::fs::remove_file(&archive).unwrap();
        assert!(lookup_cached_artifact(&conn, token_id, "key").is_none());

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

    /// Full sandboxed path: vendor a real crates.io dependency, build in a
    /// microVM (direct-dev launcher), package the artifact. Needs KVM, network
    /// and images: KOVAL_TEST_FC=1 KOVAL_TEST_NETWORK=1 KOVAL_FC_KERNEL=...
    /// KOVAL_FC_ROOTFS=<rust plugin image> KOVAL_FC_BIN=<firecracker>.
    #[test]
    fn test_build_in_vm_with_vendored_dependency() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1")
            || std::env::var("KOVAL_TEST_NETWORK").ok().as_deref() != Some("1")
        {
            eprintln!("skipped: set KOVAL_TEST_FC=1 and KOVAL_TEST_NETWORK=1 to run");
            return;
        }
        use uuid::Uuid;
        // KOVAL_TEST_FC_MODE=firecracker runs through the jailer: run the test
        // binary as the service user with KOVAL_FC_JOBS_DIR = the helper's JOBS_BASE.
        let jailed = std::env::var("KOVAL_TEST_FC_MODE").ok().as_deref() == Some("firecracker");
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some(if jailed { "firecracker" } else { "direct-dev" }.to_string())
            } else {
                std::env::var(k).ok()
            }
        };
        let mut cfg = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let root = std::env::temp_dir().join(format!("koval_vm_e2e_{}", Uuid::new_v4()));
        if !jailed {
            cfg.jobs_dir = root.join("jobs");
        }
        let src = root.join("src");
        std::fs::create_dir_all(src.join("src")).unwrap();
        std::fs::write(
            src.join("Cargo.toml"),
            "[package]\nname = \"vmhello\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nitoa = \"=1.0.11\"\n",
        )
        .unwrap();
        std::fs::write(
            src.join("src/main.rs"),
            "fn main() { let mut b = itoa::Buffer::new(); println!(\"{}\", b.format(42u32)); }\n",
        )
        .unwrap();
        // Lockfile as cargo would write it (crates.io source + checksum).
        std::fs::write(
            src.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"itoa\"\nversion = \"1.0.11\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"49f1f14873335454500d59611f1cf4a4b0f786f9ac11f4312a78e4cf2566695b\"\n\n[[package]]\nname = \"vmhello\"\nversion = \"0.1.0\"\ndependencies = [\n \"itoa\",\n]\n",
        )
        .unwrap();
        let meta = root.join("meta");
        std::fs::create_dir_all(&meta).unwrap();
        let job = Job {
            id: Uuid::new_v4().to_string(),
            token_id: 1,
            project: "https://example.invalid/vmhello".to_string(),
            git_ref: "main".to_string(),
            hardware: schema::HardwareProfile::default(),
            binary: None,
            package: None,
            target: None,
            job_type: "standard".to_string(),
            pgo_source_job_id: None,
            cmake_args: None,
            options: Default::default(),
        };
        let detection = crate::backend::Detection::Rust(crate::backend::rust::BuildMode::SinglePackage("vmhello".to_string()));
        let build_config = forge::BuildConfig {
            rustflags: "-C opt-level=3".to_string(),
            env: HashMap::new(),
            features: vec![],
        };
        let archive = root.join("out.tar.gz");
        let v = VmJob {
            fetch: &[],
            job: &job,
            build_dir: &src,
            meta_dir: &meta,
            detection: &detection,
            build_config: &build_config,
            rustflags: "-C opt-level=3",
            c_flags: &Default::default(),
            swarog: None,
            cmake_args: &[],
            arguments: &Default::default(),
            source_date_epoch: "1700000000",
            pgo_merged: None,
            hardware_json: Some("{}"),
            archive: archive.clone(),
            timeout_secs: 900,
            time_travel: None,
            ext_link: None,
            rootfs: Path::new("/nonexistent").into(),
        };
        let out = build_in_vm(&cfg, &v).expect("sandboxed build").0;
        assert_eq!(out, archive);
        let list = Command::new("tar").args(["-tzf"]).arg(&archive).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&list.stdout).trim(), "vmhello");
        let x = root.join("x");
        std::fs::create_dir_all(&x).unwrap();
        Command::new("tar").args(["-xzf"]).arg(&archive).arg("-C").arg(&x).status().unwrap();
        let run = Command::new(x.join("vmhello")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&run.stdout), "42\n");
        std::fs::remove_dir_all(&root).ok();
    }

    /// The default hardware rules reach the compiler: a crate built in a
    /// microVM for an Ivy Bridge profile (AVX, no AVX2) must contain ymm
    /// instructions and no AVX2-only ones, and must run on this host (which
    /// is the Ivy Bridge machine). KOVAL_TEST_FC=1, KOVAL_TEST_NETWORK=1 plus the KOVAL_FC_* paths.
    #[test]
    fn test_default_hardware_rules_emit_avx_not_avx2_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1")
            || std::env::var("KOVAL_TEST_NETWORK").ok().as_deref() != Some("1")
        {
            eprintln!("skipped: set KOVAL_TEST_FC=1 and KOVAL_TEST_NETWORK=1 to run");
            return;
        }
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" { Some("direct-dev".to_string()) } else { std::env::var(k).ok() }
        };
        let mut cfg = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let root = std::env::temp_dir().join(format!("koval_hwdef_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = root.join("src");
        std::fs::create_dir_all(src.join("src")).unwrap();
        std::fs::write(
            src.join("Cargo.toml"),
            "[package]\nname = \"hwsum\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nitoa = \"=1.0.11\"\n",
        )
        .unwrap();
        // One dependency (itoa), so that the vendoring and the source
        // replacement are exercised too.
        std::fs::write(
            src.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"hwsum\"\nversion = \"0.1.0\"\ndependencies = [\n \"itoa\",\n]\n\n[[package]]\nname = \"itoa\"\nversion = \"1.0.11\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"49f1f14873335454500d59611f1cf4a4b0f786f9ac11f4312a78e4cf2566695b\"\n",
        )
        .unwrap();
        // Lane-wise f32 accumulation: LLVM turns the 8 independent lanes into
        // one 256-bit add per iteration (needs AVX, not AVX2).
        std::fs::write(
            src.join("src/main.rs"),
            r#"
#[inline(never)]
fn lane_sum(data: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for c in data.chunks_exact(8) {
        for i in 0..8 {
            acc[i] += c[i];
        }
    }
    acc.iter().sum()
}
fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1024);
    let v: Vec<f32> = (0..n).map(|i| (i % 8) as f32).collect();
    let mut b = itoa::Buffer::new();
    println!("{}", b.format(lane_sum(&v) as u32));
}
"#,
        )
        .unwrap();
        let meta = root.join("meta");
        std::fs::create_dir_all(&meta).unwrap();

        // The Ivy Bridge profile: KOVAL_TEST_PROFILE when set, else its flags.
        let profile_text = std::env::var_os("KOVAL_TEST_PROFILE").and_then(|p| std::fs::read_to_string(p).ok());
        let hardware: schema::HardwareProfile = match profile_text {
            Some(t) => serde_json::from_str(&t).unwrap(),
            None => {
                let mut p = schema::HardwareProfile::default();
                p.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
                p
            }
        };
        let build_config = forge::effective_build_config(
            &hardware,
            &KovalToml {
                rules: vec![forge::ForgeRule {
                    rustflags: Some(vec!["-C".to_string(), "opt-level=3".to_string()]),
                    ..Default::default()
                }],
                ..Default::default()
            },
            None,
        );
        eprintln!("effective rustflags: {}", build_config.rustflags);
        assert!(build_config.rustflags.contains("+avx,") && !build_config.rustflags.contains("avx2"));

        let job = Job {
            id: Uuid::new_v4().to_string(),
            token_id: 1,
            project: "https://example.invalid/hwsum".to_string(),
            git_ref: "main".to_string(),
            hardware,
            binary: None,
            package: None,
            target: None,
            job_type: "standard".to_string(),
            pgo_source_job_id: None,
            cmake_args: None,
            options: Default::default(),
        };
        let detection = crate::backend::Detection::Rust(crate::backend::rust::BuildMode::SinglePackage("hwsum".to_string()));
        let archive = root.join("out.tar.gz");
        let v = VmJob {
            fetch: &[],
            job: &job,
            build_dir: &src,
            meta_dir: &meta,
            detection: &detection,
            build_config: &build_config,
            rustflags: &build_config.rustflags,
            c_flags: &Default::default(),
            swarog: None,
            cmake_args: &[],
            arguments: &Default::default(),
            source_date_epoch: "1700000000",
            pgo_merged: None,
            hardware_json: Some("{}"),
            archive: archive.clone(),
            timeout_secs: 900,
            time_travel: None,
            ext_link: None,
            rootfs: Path::new("/nonexistent").into(),
        };
        build_in_vm(&cfg, &v).expect("sandboxed build");
        let x = root.join("x");
        std::fs::create_dir_all(&x).unwrap();
        Command::new("tar").args(["-xzf"]).arg(&archive).arg("-C").arg(&x).status().unwrap();

        let dis = Command::new("objdump").args(["-d", "--no-show-raw-insn"]).arg(x.join("hwsum")).output().unwrap();
        let text = String::from_utf8_lossy(&dis.stdout);
        let ymm = text.lines().filter(|l| l.contains("%ymm")).count();
        let avx2_only = [
            "vpbroadcast", "vbroadcasti128", "vperm2i128", "vpermd", "vpermq", "vpgather", "vgather",
            "vfmadd", "vfmsub", "vfnmadd", "vfnmsub", "vinserti128", "vextracti128", "vpmaskmov",
            "vpsllv", "vpsrlv", "vpsravd",
        ];
        let bad: Vec<&str> = text
            .lines()
            .filter(|l| avx2_only.iter().any(|m| l.split_whitespace().any(|w| w.starts_with(m))))
            .collect();
        eprintln!("ymm instruction lines: {}; AVX2-only instruction lines: {}", ymm, bad.len());
        assert!(ymm > 0, "no ymm instructions: the AVX default did not reach the compiler");
        assert!(bad.is_empty(), "AVX2-only instructions in an Ivy Bridge build: {:?}", &bad[..bad.len().min(5)]);

        // 1024 floats of (i % 8): 128 * (0+1+...+7) = 3584.
        let run = Command::new(x.join("hwsum")).output().unwrap();
        eprintln!("run: {}", String::from_utf8_lossy(&run.stdout).trim());
        assert_eq!(String::from_utf8_lossy(&run.stdout), "3584\n");
        std::fs::remove_dir_all(&root).ok();
    }

    /// C backend in a microVM (direct-dev launcher): the CMake fixture compiled
    /// with `-msse4.2 -mavx` and the Makefile C++ fixture; binaries run on this
    /// host (needs AVX). No network.
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS=<any existing file>
    /// KOVAL_FC_ROOTFS_C=<plain Debian build image> KOVAL_FC_BIN=<firecracker>.
    #[test]
    fn test_build_c_fixtures_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some("direct-dev".to_string())
            } else if k == "KOVAL_FC_ROOTFS" {
                // The Rust image is not used here; fall back to the C image when unset.
                std::env::var(k).ok().or_else(|| std::env::var("KOVAL_FC_ROOTFS_C").ok())
            } else {
                std::env::var(k).ok()
            }
        };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut cfg = base.for_backend("c").expect("KOVAL_FC_ROOTFS_C");
        let root = std::env::temp_dir().join(format!("koval_c_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let meta = root.join("meta");
        // Not created here: the worker must create it itself, as for a real job.
        // (fixture, binary, feature names, program, expected output prefix)
        type Case<'a> = (&'a str, Option<&'a str>, &'a [&'a str], &'a str, &'a str);
        let cases: [Case; 2] = [
            ("cmake-simd", None, &["sse4.2", "avx"], "simd_demo", "simd_demo checksum="),
            ("make-cpp", Some("wordcount"), &[], "wordcount", "wordcount 9"),
        ];
        // A fixed, recognisable commit time: the guest must see exactly this.
        const EPOCH: &str = "1234567890";
        for (fixture, binary, features, prog, expect) in cases {
            // The CMake fixture is built with an extra definition that its
            // CMakeLists.txt turns into a compile definition the program prints.
            let cmake_args: Vec<String> =
                if fixture == "cmake-simd" { vec!["-DKOVAL_TEST_OPT=ON".to_string()] } else { vec![] };
            let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c").join(fixture);
            let (backend, detection) = crate::backend::select(&src, binary, None).unwrap();
            assert_eq!(backend.id(), "c");
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/c".to_string(),
                git_ref: "main".to_string(),
                hardware: schema::HardwareProfile::default(),
                binary: binary.map(str::to_string),
                package: None,
                target: None,
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let build_config = forge::BuildConfig::default();
            let mut flags = crate::backend::c::CFlags {
                cflags: crate::backend::c::c_feature_flags(features),
                ..Default::default()
            };
            flags.finalize();
            let archive = root.join(format!("{}.tar.gz", fixture));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: &src,
                meta_dir: &meta,
                detection: &detection,
                build_config: &build_config,
                rustflags: "",
                c_flags: &flags,
                swarog: None,
                cmake_args: &cmake_args,
                arguments: &Default::default(),
                source_date_epoch: EPOCH,
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: archive.clone(),
                timeout_secs: 900,
                time_travel: None,
                ext_link: None,
                rootfs: Path::new("/nonexistent").into(),
            };
            let out = build_in_vm(&cfg, &v).expect("sandboxed C build").0;
            assert_eq!(out, archive);
            let x = root.join(format!("x-{}", fixture));
            std::fs::create_dir_all(&x).unwrap();
            Command::new("tar").args(["-xzf"]).arg(&archive).arg("-C").arg(&x).status().unwrap();
            let run = Command::new(x.join(prog)).output().unwrap();
            let text = String::from_utf8_lossy(&run.stdout).to_string();
            assert!(text.starts_with(expect), "output: {}", text);
            if fixture == "cmake-simd" {
                // The cmake argument reached the configure step, and
                // SOURCE_DATE_EPOCH reached the guest environment.
                assert!(text.contains("koval_test_opt=1\n"), "cmake arg did not reach cmake: {}", text);
                assert!(text.contains(&format!("source_date_epoch={}\n", EPOCH)), "SOURCE_DATE_EPOCH did not reach the guest: {}", text);
            }
            eprintln!("C VM build {}: {}", fixture, text.trim());
            if let (Ok(keep), "simd_demo") = (std::env::var("KOVAL_TEST_KEEP_C_BINARY"), prog) {
                std::fs::copy(x.join(prog), keep).unwrap();
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// 32-bit x86 in real microVMs (direct-dev launcher) with the Celeron M
    /// profile of an Eee PC, one tiny C and C++ project per build system: the
    /// target is chosen by the profile, the programs run here and on a chip
    /// without anything above SSE2 (`KOVAL_TEST_SDE`, `-p4`), and compute the
    /// same result as the x86-64 build. Also: x86-64 assembly fails with a
    /// clear message, run-time dispatch is lowered by SWARog or refused, and
    /// the time-travel test runs a 32-bit program.
    ///
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS_C=<C image>
    /// KOVAL_FC_BIN=<firecracker>; this host needs the 32-bit runtime libraries.
    /// KOVAL_TEST_KEEP_I686=<dir> keeps the built programs.
    #[test]
    fn test_build_c_i686_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use crate::swarog;
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some("direct-dev".to_string())
            } else if k == "KOVAL_FC_ROOTFS" {
                std::env::var(k).ok().or_else(|| std::env::var("KOVAL_FC_ROOTFS_C").ok())
            } else {
                std::env::var(k).ok()
            }
        };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut cfg = base.for_backend("c").expect("KOVAL_FC_ROOTFS_C");
        let root = std::env::temp_dir().join(format!("koval_i686_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let mut celeron = schema::HardwareProfile::default();
        celeron.cpu.flags = "fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov clflush dts acpi mmx fxsr sse sse2 ss tm pbe nx bts cpuid"
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let mut ivy = schema::HardwareProfile::default();
        ivy.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        let mut basic = schema::HardwareProfile::default();
        basic.cpu.flags = "fpu cx8 cmov mmx fxsr sse sse2 syscall nx lm".split_whitespace().map(str::to_string).collect();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c");

        // One job as the worker would run it, with the default SWARog policy.
        let build = |name: &str, fixture: &str, hardware: &schema::HardwareProfile, target: Option<&str>, make: &[&str], toml_text: &str| {
            let src = fixtures.join(fixture);
            let (_, detection) = crate::backend::select(&src, None, None).unwrap();
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/i686".to_string(),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary: None,
                package: None,
                target: crate::ctarget::effective(target, hardware),
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let config: KovalToml = toml::from_str(toml_text).unwrap();
            let build_config = forge::effective_build_config(&job.hardware, &config, job.target.as_deref());
            let mut flags = crate::backend::c::rule_flags(hardware, &config, toml_text).unwrap();
            flags.cflags.splice(0..0, c_default_flags(hardware, &config, job.target.as_deref()));
            flags.finalize();
            let plan = swarog_plan(toml_text, &job, &build_config.env, crate::backend::by_id("c").unwrap().language(), true, &cfg.rootfs, &crate::plugins::build::Passing::Image).unwrap().unwrap();
            let policy = crate::timetravel::parse_policy(toml_text).unwrap();
            let arguments = crate::options::Arguments { make: make.iter().map(|s| s.to_string()).collect(), ..Default::default() };
            let meta_dir = root.join(format!("meta-{}", name));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: &src,
                meta_dir: &meta_dir,
                detection: &detection,
                build_config: &build_config,
                rustflags: "",
                c_flags: &flags,
                swarog: Some(&plan),
                cmake_args: &[],
                arguments: &arguments,
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: root.join(format!("{}.tar.gz", name)),
                timeout_secs: 900,
                time_travel: policy.as_ref(),
                ext_link: None,
                rootfs: Path::new("/nonexistent").into(),
            };
            let res = build_in_vm(&cfg, &v);
            let log = std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap_or_default();
            (res, log, job.target)
        };
        let unpack = |name: &str, archive: &Path| {
            let x = root.join(format!("x-{}", name));
            std::fs::create_dir_all(&x).unwrap();
            assert!(Command::new("tar").args(["-xzf"]).arg(archive).arg("-C").arg(&x).status().unwrap().success());
            if let Ok(keep) = std::env::var("KOVAL_TEST_KEEP_I686") {
                let to = Path::new(&keep).join(name);
                std::fs::create_dir_all(&to).unwrap();
                assert!(Command::new("tar").args(["-xzf"]).arg(archive).arg("-C").arg(&to).status().unwrap().success());
            }
            x
        };
        // Natively, and on a Pentium 4: nothing above SSE2 may run.
        let run = |program: &Path| {
            let native = Command::new(program).output().unwrap();
            assert!(native.status.success(), "{}: {:?}", program.display(), native);
            if let Ok(sde) = std::env::var("KOVAL_TEST_SDE") {
                let emulated = Command::new(sde).args(["-p4", "--"]).arg(program).output().unwrap();
                assert!(emulated.status.success(), "{} under SDE -p4: {:?}", program.display(), emulated);
                assert_eq!(emulated.stdout, native.stdout, "{}", program.display());
            }
            String::from_utf8_lossy(&native.stdout).to_string()
        };
        let sum_line = |text: &str| text.lines().find(|l| l.starts_with("sum=")).expect("sum line").to_string();

        // A measurement, not a test: KOVAL_TEST_C_DIR names a project on this machine; it is built bare for
        // the CPU without AVX2 and BMI (KOVAL_TEST_KEEP_I686 keeps the result).
        if let Ok(dir) = std::env::var("KOVAL_TEST_C_DIR") {
            let (res, log, _) = build("measured", &dir, &ivy, None, &[], "");
            let (archive, meta, ..) = res.unwrap_or_else(|e| panic!("{dir}: {e:?}\n{log}"));
            let meta = meta.expect("metadata");
            for r in meta.scan_without_swarog.iter().flatten() {
                eprintln!("[measured] without SWARog: {} outside {} {:?}", r.file, r.outside, r.by_mnemonic);
            }
            for r in &meta.scan {
                eprintln!("[measured] {}: {} outside", r.file, r.outside);
            }
            eprintln!("[measured] {:?}; left out {:?}; warnings {:?}", meta.decision, meta.left_out, meta.warnings);
            let asm = meta.guest_report.as_ref().and_then(|r| r.assembly.as_ref());
            eprintln!("[measured] {}", serde_json::to_string(&asm).unwrap());
            unpack("measured", &archive);
            return;
        }

        let mut sums = Vec::new();
        for fixture in ["i686-make", "i686-cmake", "i686-autotools"] {
            let (res, log, target) = build(fixture, fixture, &celeron, None, &[], "");
            assert_eq!(target.as_deref(), Some(crate::ctarget::I686), "{}", fixture);
            let (archive, meta, _, _, needs) = res.unwrap_or_else(|e| panic!("{}: {:?}\n{}", fixture, e, log));
            let needs = needs.expect("requirements of a 32-bit build");
            let meta = meta.expect("metadata");
            eprintln!("[{:?}] needs {:?}; {:?}", fixture, needs, meta.decision);
            assert_eq!(meta.target_cpu, "pentium-m");
            let x = unpack(fixture, &archive);
            let numbers = run(&x.join("numbers"));
            // Also where the project's own default is the only -O (autotools, `CFLAGS ?=`).
            assert!(numbers.starts_with("optimized=1\n"), "{}: {}", fixture, numbers);
            assert!(numbers.contains("ptr=4 off_t=8 time_t=4 sse2_math=1 answer=42 table=5050\n"), "{}: {}", fixture, numbers);
            assert_eq!(run(&x.join("words")), "caught sum=12 ptr=4\n", "{}", fixture);
            if fixture == "i686-make" {
                assert_eq!(run(&x.join("words-gcc")), "caught sum=12 ptr=4\n");
            }
            eprintln!("[{}] {}", fixture, numbers.trim().replace('\n', "; "));
            sums.push(sum_line(&numbers));
        }
        // The control of the 64-bit-only library: a 64-bit build does find it.
        let (res, log, _) = build("cmake-x86-64", "i686-cmake", &ivy, None, &[], "");
        res.unwrap_or_else(|e| panic!("cmake x86-64: {:?}\n{}", e, log));

        // The control of the emulator: AVX does fail on its Pentium 4.
        if let Ok(sde) = std::env::var("KOVAL_TEST_SDE") {
            std::fs::write(root.join("avx.s"), ".globl _start\n_start:\n vaddps %xmm0, %xmm0, %xmm0\n movl $1, %eax\n xorl %ebx, %ebx\n int $0x80\n").unwrap();
            let ok = |c: &mut Command| assert!(c.current_dir(&root).status().unwrap().success());
            ok(Command::new("as").args(["--32", "-o", "avx.o", "avx.s"]));
            ok(Command::new("ld").args(["-m", "elf_i386", "-o", "avx", "avx.o"]));
            ok(&mut Command::new(root.join("avx")));
            let out = Command::new(sde).args(["-p4", "--"]).arg(root.join("avx")).output().unwrap();
            assert!(!out.status.success(), "SDE -p4 ran an AVX instruction: {:?}", out);
        }

        // The same source for x86-64 gives the same floating-point result.
        let (res, log, target) = build("x86-64", "i686-make", &ivy, None, &[], "");
        assert_eq!(target, None);
        let (archive, _, _, _, needs) = res.unwrap_or_else(|e| panic!("x86-64: {:?}\n{}", e, log));
        assert!(needs.is_none());
        let x = unpack("x86-64", &archive);
        let out = Command::new(x.join("numbers")).output().unwrap();
        sums.push(sum_line(&String::from_utf8_lossy(&out.stdout)));
        assert!(sums.windows(2).all(|w| w[0] == w[1]), "{:?}", sums);

        // Assembly files with instructions the CPU lacks: through the compiler, gcc and as by name, and
        // CMake's ASM language. Every place is in the record that goes with the artifact.
        for (name, fixture, hardware, bits, sites) in [
            ("asm_make", "asm-make", &ivy, 64, 12),
            ("asm_cmake", "asm-cmake", &ivy, 64, 4),
            ("asm_make", "asm-make", &celeron, 32, 12),
            ("asm_cmake", "asm-cmake", &celeron, 32, 4),
            // SSSE3 to SSE4.2 for processors that have SSE2 only
            ("asm_sse", "asm-sse", &basic, 64, 6),
            ("asm_sse", "asm-sse", &celeron, 32, 6),
        ] {
            let run_name = format!("{fixture}-{bits}");
            let (res, log, _) = build(&run_name, fixture, hardware, None, &[], "");
            let (archive, meta, ..) = res.unwrap_or_else(|e| panic!("{run_name}: {e:?}\n{log}"));
            let meta = meta.expect("metadata");
            assert!(meta.applied && meta.scan.iter().all(|r| r.outside == 0), "{run_name}: {meta:?}");
            let before: u64 = meta.scan_without_swarog.iter().flatten().map(|r| r.outside).sum();
            let asm = meta.guest_report.as_ref().and_then(|r| r.assembly.as_ref()).expect("assembly in the record");
            eprintln!("[{run_name}] {before} instructions outside without SWARog; replaced {}, refused {}", asm.replaced, asm.refused);
            assert!(before > 0);
            assert_eq!((asm.replaced, asm.refused, asm.files_not_read.len()), (sites, 0, 0), "{run_name}: {asm:?}");
            assert!(asm.sites.iter().all(|s| s.line > 0 && s.rule.starts_with("asm.") && ["asm/gpr", "asm/xmm"].contains(&s.test.as_str())), "{asm:?}");
            let x = unpack(&run_name, &archive);
            let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(x.join("koval-swarog.json")).unwrap()).unwrap();
            assert_eq!(doc["swarog"]["guest_report"]["assembly"]["replaced"], sites);
            // asm-cmake has the same instructions in inline assembly, for the compiler pass.
            let blocks = &doc["swarog"]["guest_report"]["inline_assembly"];
            if fixture == "asm-cmake" {
                assert_eq!((blocks["replaced"].as_u64(), blocks["refused"].as_u64()), (Some(4), Some(0)), "{run_name}: {blocks}");
                eprintln!("[{run_name}] inline: {}", blocks["sites"]);
            }
            let out = Command::new(x.join(name)).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), format!("bits={bits} match\n"), "{run_name}: {out:?}");
        }
        // What has no replacement is named with its place in the error.
        let (res, log, _) = build("asm-refused", "asm-refused", &ivy, None, &[], "");
        let e = res.expect_err("vector code in assembly has no replacement");
        assert!(e.starts_with("KV-B0002") && e.contains("wide.S:6 vpaddd: it needs avx2"), "{e:?}\n{log}");

        let (res, log, _) = build("asm64", "i686-asm64", &celeron, None, &[], "");
        let e = res.expect_err("x86-64 assembly cannot be built for i686");
        eprintln!("[asm64] {}", e.lines().take(6).collect::<Vec<_>>().join(" | "));
        assert!(log.contains("this was a 32-bit (i686) build"), "{}", log);

        let (res, log, _) = build("dispatch", "i686-dispatch", &celeron, None, &[], "");
        let (archive, meta, ..) = res.unwrap_or_else(|e| panic!("dispatch: {:?}\n{}", e, log));
        let meta = meta.expect("metadata");
        eprintln!("[dispatch] {:?}", meta.decision);
        assert!(meta.applied, "{:?}", meta.decision);
        let x = unpack("dispatch", &archive);
        assert_eq!(run(&x.join("dispatch")), "sum=72\n");
        // The lowered AVX2 function itself, on the Pentium 4 too.
        if let Ok(sde) = std::env::var("KOVAL_TEST_SDE") {
            let out = Command::new(sde).args(["-p4", "--"]).arg(x.join("dispatch")).arg("lowered").output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), "sum=72\n", "{:?}", out);
        }

        // GCC's own CPU test brings libgcc's XGETBV: refused, unless the project accepts it.
        let builtin = &["EXTRA=-DBUILTIN_CPU"];
        let (res, _, _) = build("dispatch-builtin", "i686-dispatch", &celeron, None, builtin, "");
        let e = res.expect_err("the XGETBV of libgcc is not proven in a 32-bit binary");
        eprintln!("[dispatch-builtin] {:?}", e);
        assert!(e.starts_with(swarog::CODE_ISA) && e.contains("xgetbv") && e.contains("__builtin_cpu_supports"), "{:?}", e);
        let accept = "[[swarog.exception]]\nfile = \"dispatch\"\nfeatures = [\"xsave\"]\nreason = \"libgcc tests OSXSAVE before XGETBV\"\nuntil = \"roadmap: 32-bit CPUID proofs\"\n";
        let (res, log, _) = build("dispatch-accepted", "i686-dispatch", &celeron, None, builtin, accept);
        let (archive, ..) = res.unwrap_or_else(|e| panic!("dispatch-accepted: {:?}\n{}", e, log));
        assert_eq!(run(&unpack("dispatch-accepted", &archive).join("dispatch")), "sum=72\n");

        let (res, _, _) = build("dispatch-asm", "i686-dispatch", &celeron, None, &["EXTRA=-DASM_AVX"], "");
        let e = res.expect_err("unproven AVX in a 32-bit binary is never accepted");
        eprintln!("[dispatch-asm] {:?}", e);
        assert!(e.starts_with(swarog::CODE_ISA) && e.contains("This is a 32-bit (i686) build"), "{:?}", e);

        // The time-travel test runs the 32-bit program: its time_t wraps in 2038.
        let toml_text = std::fs::read_to_string(fixtures.join("make-y2038/koval.toml")).unwrap();
        let (res, log, _) = build("y2038", "make-y2038", &celeron, None, &[], &toml_text);
        let e = res.expect_err("a 32-bit time_t overflows in 2038");
        eprintln!("[y2038] {:?}", e);
        assert!(e.starts_with("KV-B0007") && log.contains("time does not fit"), "{:?}\n{}", e, log);
        std::fs::remove_dir_all(&root).ok();
    }

    /// `[cache] defines = true` in a microVM: a tiny C program prints the
    /// CACHEPARAMS_L1D_BYTES the build passed (gcc, with the --param flags too).
    /// Same environment as `test_build_c_fixtures_in_vm`.
    #[test]
    fn test_cache_defines_reach_c_build_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some("direct-dev".to_string())
            } else if k == "KOVAL_FC_ROOTFS" {
                std::env::var(k).ok().or_else(|| std::env::var("KOVAL_FC_ROOTFS_C").ok())
            } else {
                std::env::var(k).ok()
            }
        };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut cfg = base.for_backend("c").expect("KOVAL_FC_ROOTFS_C");
        let root = std::env::temp_dir().join(format!("koval_cache_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/make-cache");
        let (_, detection) = crate::backend::select(&src, Some("cachedemo"), None).unwrap();
        let mut hardware = schema::HardwareProfile::default();
        let c = |level, kind: &str, size| schema::CacheInfo { level, kind: kind.into(), size_bytes: size, line_size: Some(64), associativity: Some(8), shared_cpus: Some(1) };
        hardware.cpu.caches = Some(vec![c(1, "data", 49152), c(2, "unified", 1 << 20)]);
        let job = Job {
            id: Uuid::new_v4().to_string(), token_id: 1, project: "https://example.invalid/c".to_string(),
            git_ref: "main".to_string(), hardware: hardware.clone(), binary: Some("cachedemo".to_string()), package: None,
            target: None, job_type: "standard".to_string(), pgo_source_job_id: None, cmake_args: None, options: Default::default(),
        };
        let build_config = forge::BuildConfig::default();
        let mut flags = crate::backend::c::CFlags::default();
        crate::cachedefs::apply_c(&hardware.cpu, &build_config.env, false, &mut flags.cflags);
        flags.finalize();
        let archive = root.join("cache.tar.gz");
        let v = VmJob {
            fetch: &[],
            job: &job, build_dir: &src, meta_dir: &root.join("meta"), detection: &detection, build_config: &build_config,
            rustflags: "", c_flags: &flags, swarog: None, cmake_args: &[], arguments: &Default::default(), source_date_epoch: "1234567890", pgo_merged: None,
            hardware_json: Some("{}"), archive: archive.clone(), timeout_secs: 900, time_travel: None, ext_link: None, rootfs: (&root).into(),
        };
        build_in_vm(&cfg, &v).expect("sandboxed C build");
        let x = root.join("x");
        std::fs::create_dir_all(&x).unwrap();
        Command::new("tar").args(["-xzf"]).arg(&archive).arg("-C").arg(&x).status().unwrap();
        let out = Command::new(x.join("cachedemo")).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        assert_eq!(text, "CACHEPARAMS_L1D_BYTES=49152 CACHEPARAMS_LINE_BYTES=64\noptimised\n", "values and an optimisation level reach the compiler");
        std::fs::remove_dir_all(&root).ok();
    }

    /// Rust and C/C++ builds both return SWARog metadata (`build_checked`);
    /// a populated document must be signable, also with addresses above 2^53.
    #[test]
    fn test_swarog_metadata_fits_the_signed_statement() {
        use crate::swarog;
        let bin = std::env::current_exe().unwrap();
        let dir = std::env::temp_dir().join(format!("koval-meta-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&bin, dir.join("prog")).unwrap();
        // A target without SSE4/AVX: the scan of this very test binary lists findings.
        let scan = swarog::scan_dir(&dir, &["sse2".to_string()]).unwrap();
        let meta = swarog::Metadata {
            policy: swarog::parse_policy("[swarog]\nenable = \"auto\"\n").unwrap(),
            applied: true,
            decision: "auto".into(),
            plugin: Some(swarog::PluginIdentity { swarog_version: "1".into(), commit: "c".into(), ..Default::default() }),
            target_cpu: "x86-64".into(),
            target_features: vec![],
            scan,
            scan_without_swarog: None,
            guest_report: Some(Default::default()),
            exceptions: vec![],
            guarded: Vec::new(),
            unproven: Vec::new(),
            hint: None,
            left_out: Vec::new(),
            rebuild_failed: None,
            warnings: vec![],
            unread: Default::default(),
            not_checked: None,
        scan_broken: false,
            scanned_by: None,
            package: None,
        };
        let mut doc: serde_json::Value = serde_json::from_str(&metadata_json(Some(&meta), &[], &[], None, None).unwrap()).unwrap();
        doc["swarog"]["scan"][0]["address"] = serde_json::json!(0xffff_ffff_8100_0000u64);
        let facts = koval_provenance::statement::BuildFacts { build_metadata: Some(doc), ..Default::default() };
        let st = koval_provenance::statement::build(&facts);
        koval_provenance::jcs::canonicalize(&st).unwrap();
        assert_eq!(st["predicate"]["runDetails"]["byproducts"][1]["annotations"]["swarog"]["plugin"]["commit"], "c");
        std::fs::remove_file(dir.join("prog")).unwrap();
    }

    #[test]
    fn test_changed_cached_archive_is_not_accepted() {
        let p = std::env::temp_dir().join(format!("koval-cached-{}", uuid::Uuid::new_v4()));
        std::fs::write(&p, b"archive").unwrap();
        let sha = sha256_file(&p).unwrap();
        assert!(archive_matches(&p, &sha));
        std::fs::write(&p, b"Archive").unwrap();
        assert!(!archive_matches(&p, &sha));
        std::fs::remove_file(&p).unwrap();
        assert!(!archive_matches(&p, &sha));
    }

    /// `metadata_json` carries the time-travel report under `time_travel`,
    /// also for Rust builds without SWARog metadata or submodules.
    #[test]
    fn test_metadata_json_includes_time_travel() {
        assert_eq!(metadata_json(None, &[], &[], None, None), None);
        let p = crate::timetravel::parse_policy("[time_travel]\nrun = [\"t\"]\n").unwrap().unwrap();
        let ok = [crate::timetravel::Reported::Exit(0); 3];
        let (r, e) = crate::timetravel::evaluate(&p, &ok);
        assert!(e.is_none());
        let doc: serde_json::Value = serde_json::from_str(&metadata_json(None, &[], &[], r.as_ref(), None).unwrap()).unwrap();
        assert_eq!(doc["schema"], 1);
        assert_eq!(doc["time_travel"]["verdict"], "pass");
        assert_eq!(doc["time_travel"]["instants"][0]["at"], "2038-01-19T03:14:00Z");
        assert!(doc.get("swarog").is_none());
    }

    /// Time-travel test end to end in a real microVM (direct-dev launcher):
    /// the make-y2038 fixture stores time(NULL) in an int32_t. It must pass
    /// at the real time and at "y2038" (03:14:00) and fail at "y2038-after"
    /// (03:15:00), which proves the guest clock was really set. No network.
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS_C=<C image>
    /// KOVAL_FC_BIN=<firecracker>.
    #[test]
    fn test_time_travel_c_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some("direct-dev".to_string())
            } else if k == "KOVAL_FC_ROOTFS" {
                std::env::var(k).ok().or_else(|| std::env::var("KOVAL_FC_ROOTFS_C").ok())
            } else {
                std::env::var(k).ok()
            }
        };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut cfg = base.for_backend("c").expect("KOVAL_FC_ROOTFS_C");
        let root = std::env::temp_dir().join(format!("koval_tt_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/make-y2038");
        let (_, detection) = crate::backend::select(&src, Some("y2038check"), None).unwrap();
        // The fixture's own koval.toml (on_failure = "error"), then variants.
        let fixture_toml = std::fs::read_to_string(src.join("koval.toml")).unwrap();
        let warn_toml = fixture_toml.replace("on_failure = \"error\"", "on_failure = \"warn\"");
        let pass_toml = "[time_travel]\nrun = [\"y2038check\"]\nat = [\"y2038\", \"2030-01-01T00:00:00Z\"]\n";
        // (name, koval.toml, expected verdict or error code)
        let cases: [(&str, &str, &str); 3] = [
            ("error", &fixture_toml, "KV-B0007"),
            ("warn", &warn_toml, "clock_dependent_failure"),
            ("pass", pass_toml, "pass"),
        ];
        // The "warn" case also takes the default path of x86 jobs (ISA scan).
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        let plan = crate::swarog::plan(
            crate::swarog::parse_policy("").unwrap(),
            &hardware,
            None,
            &HashMap::new(),
            None,
        );
        assert!(plan.scan);
        for (name, toml_text, want) in cases {
            let policy = crate::timetravel::parse_policy(toml_text).unwrap().expect("[time_travel]");
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/y2038".to_string(),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary: Some("y2038check".to_string()),
                package: None,
                target: None,
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let build_config = forge::BuildConfig::default();
            let archive = root.join(format!("{}.tar.gz", name));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: &src,
                meta_dir: &root.join(format!("meta-{}", name)),
                detection: &detection,
                build_config: &build_config,
                rustflags: "",
                c_flags: &Default::default(),
                swarog: (name == "warn").then_some(&plan),
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: archive.clone(),
                timeout_secs: 900,
                time_travel: Some(&policy),
                ext_link: None,
                rootfs: Path::new("/nonexistent").into(),
            };
            let res = build_in_vm(&cfg, &v);
            let log = std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap_or_default();
            let tt_log: Vec<&str> = log.lines().filter(|l| l.starts_with("time-travel:") || l.starts_with("now=")).collect();
            eprintln!("[{}] guest log:\n  {}", name, tt_log.join("\n  "));
            if name == "error" {
                let e = res.expect_err("a clock-dependent failure fails the job under on_failure = error");
                eprintln!("[{:?}] error: {:?}", name, e);
                assert!(e.starts_with(want), "{:?}", e);
                assert!(e.contains("y2038-after (2038-01-19T03:15:00Z): exit status 1"), "{:?}", e);
                assert!(log.contains("time does not fit in int32_t"), "{}", log);
                continue;
            }
            let (out, meta, tt, ..) = res.expect("sandboxed build");
            let report = tt.expect("time-travel report");
            eprintln!("[{}] report: {}", name, serde_json::to_string(&report).unwrap());
            assert_eq!(report.verdict, want, "{:?}", report);
            assert!(report.baseline.passed(), "{:?}", report);
            assert!(report.instants[0].passed(), "y2038 (03:14:00) is before the overflow: {:?}", report);
            assert_eq!(meta.is_some(), name == "warn", "ISA scan metadata");
            if name == "warn" {
                assert_eq!(report.instants[1].exit_status, 1, "{:?}", report);
                assert!(report.warnings[0].starts_with("KV-B0007"), "{:?}", report.warnings);
            } else {
                assert!(report.instants.iter().all(|r| r.passed()), "{:?}", report);
            }
            // Only the program is in the artifact, never the results directory.
            let list = Command::new("tar").args(["-tzf"]).arg(&out).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&list.stdout).trim(), "y2038check");
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// SWARog Ext link rules end to end in a real microVM (direct-dev
    /// launcher), on the make-extlink fixture (a secret memcmp, a sort by
    /// memcmp, a strcpy, a bcmp the project defines and calls in one file):
    /// - "warn": ct-memcmp and audit-unbounded-copy applied; the three oracles
    ///   pass, every memcmp call of the program reaches the replacement, the
    ///   project's own bcmp call is listed as not redirected, the strcpy
    ///   calls are listed, and the program still gives the right results;
    /// - "error": the same with on_unredirected = "error" fails (KV-B0010);
    /// - "broken": a replacement that compares signed bytes fails its oracle
    ///   (KV-B0009) and the job fails;
    /// - "detect": a rule without an oracle changes nothing.
    ///
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS_C=<C image> KOVAL_FC_BIN=<firecracker>.
    #[test]
    fn test_ext_link_c_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use crate::extlink;
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some("direct-dev".to_string())
            } else if k == "KOVAL_FC_ROOTFS" {
                std::env::var(k).ok().or_else(|| std::env::var("KOVAL_FC_ROOTFS_C").ok())
            } else {
                std::env::var(k).ok()
            }
        };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut cfg = base.for_backend("c").expect("KOVAL_FC_ROOTFS_C");
        let root = std::env::temp_dir().join(format!("koval_xl_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/make-extlink");
        let (_, detection) = crate::backend::select(&src, Some("xlcheck"), None).unwrap();
        let fixture_toml = std::fs::read_to_string(src.join("koval.toml")).unwrap();
        let rules = extlink::builtin();
        // A replacement that compares signed bytes: wrong for bytes >= 0x80.
        let ct = extlink::RULE_SOURCES.iter().find(|(n, _)| *n == "src/ct_memcmp.c").unwrap().1;
        let signed = ct.replace("(uint32_t)x[i] - (uint32_t)y[i]", "(uint32_t)(signed char)x[i] - (uint32_t)(signed char)y[i]");
        assert_ne!(signed, ct);
        let srcs: Vec<(&str, &str)> = extlink::RULE_SOURCES.iter().map(|(n, s)| (*n, if *n == "src/ct_memcmp.c" { signed.as_str() } else { *s })).collect();
        let broken_rules = extlink::load(extlink::RULE_FILES, &srcs).unwrap();
        // The same project whose Makefile assigns LDFLAGS itself: Koval's flags
        // and the project's both reach the link.
        let own = root.join("own-ldflags-src");
        std::fs::create_dir_all(&own).unwrap();
        assert!(Command::new("cp").arg("-a").arg(format!("{}/.", src.display())).arg(&own).status().unwrap().success());
        let makefile = std::fs::read_to_string(own.join("Makefile")).unwrap();
        std::fs::write(own.join("Makefile"), format!("LDFLAGS = -Wl,--defsym=project_marker=1\n{}", makefile)).unwrap();
        let cases: [(&str, String, &[extlink::LinkRule]); 5] = [
            ("own-ldflags", fixture_toml.clone(), &rules),
            ("warn", fixture_toml.clone(), &rules),
            ("error", fixture_toml.replace("on_unredirected = \"warn\"\n", ""), &rules),
            ("broken", fixture_toml.clone(), &broken_rules),
            ("detect", "[swarog_ext]\nlink = [\"audit-unbounded-copy\"]\n".to_string(), &rules),
        ];
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        for (name, toml_text, rule_set) in cases {
            let policy = extlink::parse_policy(&toml_text, rule_set).unwrap().expect("[swarog_ext]");
            let plan = extlink::plan(policy, rule_set, &["c", "c++"], None, true).unwrap();
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/extlink".to_string(),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary: Some("xlcheck".to_string()),
                package: None,
                target: None,
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let build_config = forge::BuildConfig::default();
            let archive = root.join(format!("{}.tar.gz", name));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: if name == "own-ldflags" { &own } else { &src },
                meta_dir: &root.join(format!("meta-{}", name)),
                detection: &detection,
                build_config: &build_config,
                rustflags: "",
                c_flags: &Default::default(),
                swarog: None,
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: archive.clone(),
                timeout_secs: 900,
                time_travel: None,
                ext_link: Some(&plan),
                rootfs: Path::new("/nonexistent").into(),
            };
            let res = build_in_vm(&cfg, &v);
            let log = std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap_or_default();
            let xl_log: Vec<&str> = log.lines().filter(|l| l.starts_with("swarog-ext:")).collect();
            eprintln!("[{}] guest log:\n  {}", name, xl_log.join("\n  "));
            if name != "detect" {
                assert!(log.contains("swarog-ext: oracle of memcmp (rule 0, driver cmp3)"), "log {} ({} bytes):\n{}", job_log_path(&root, &job.id).display(), log.len(), log);
            }
            match name {
                "error" => {
                    let e = res.expect_err("calls not redirected fail under on_unredirected = error");
                    eprintln!("[{:?}] error: {:?}", name, e);
                    assert!(e.starts_with("KV-B0010"), "{:?}", e);
                    assert!(e.contains("bcmp") && e.contains("legacy_equal") && e.contains("defines it itself"), "{:?}", e);
                    continue;
                }
                "broken" => {
                    let e = res.expect_err("a wrong replacement fails its oracle");
                    eprintln!("[{:?}] error: {:?}", name, e);
                    assert!(e.starts_with("KV-B0009") && e.contains("found a difference"), "{:?}", e);
                    assert!(e.contains("rule ct-memcmp: the oracle of memcmp"), "{:?}", e);
                    // Stopped before the build: make never ran.
                    assert!(e.contains("stopped before the build") && e.contains("first difference at"), "{:?}", e);
                    assert!(log.contains("the build is not started") && !log.contains("-o xlcheck"), "{}", log);
                    continue;
                }
                _ => {}
            }
            assert!(log.contains("-o xlcheck"), "make's own command line is in the log: {}", log);
            let (out, _, _, ext, _) = res.unwrap_or_else(|e| panic!("{:?}: {:?}", name, e));
            let report = ext.expect("SWARog Ext record");
            eprintln!("[{}] record: {}", name, serde_json::to_string(&report).unwrap());
            // The returned program: extracted and analysed again here, and run.
            let x = root.join(format!("x-{}", name));
            std::fs::create_dir_all(&x).unwrap();
            assert!(Command::new("tar").arg("-xzf").arg(&out).arg("-C").arg(&x).status().unwrap().success());
            let list = Command::new("tar").args(["-tzf"]).arg(&out).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&list.stdout).trim(), "xlcheck", "only the program is packed");
            let bin = std::fs::read(x.join("xlcheck")).unwrap();
            assert_eq!(bin.windows(14).any(|w| w == b"project_marker"), name == "own-ldflags", "the Makefile's own LDFLAGS");
            let sites = crate::extlink_sites::analyze_elf(&swarog_doctor::elf::Elf::parse(&bin).unwrap(), &bin, &["memcmp", "bcmp", "strcpy"]);
            let run = Command::new(x.join("xlcheck")).output().unwrap();
            let stdout = String::from_utf8_lossy(&run.stdout).to_string();
            eprintln!("[{}] program: {}", name, stdout.trim());
            assert!(run.status.success() && stdout.contains("order 01 02 7f 80") && stdout.ends_with(": ok\n"), "{}", stdout);
            let audit = report.rules.iter().find(|r| r.id == "audit-unbounded-copy").unwrap();
            assert!(audit.oracle.is_empty() && audit.ldflags.is_empty() && audit.files.is_empty());
            assert!(audit.sites > 0, "strcpy sites: {:?}", audit);
            assert!(report.warnings.iter().any(|w| w.contains("(detect)") && w.contains("strcpy")), "{:?}", report.warnings);
            if name == "detect" {
                // Nothing rewritten: memcmp is still the C library's.
                assert_eq!(report.rules.len(), 1);
                assert!(sites.symbols.iter().all(|s| !s.wrapper_defined && s.redirected == 0), "{:?}", sites.symbols);
                assert!(sites.symbols[0].imported || sites.symbols[0].original == 0, "{:?}", sites.symbols[0]);
                assert!(!log.contains("replacement compiled"), "{}", log);
                continue;
            }
            let ct = report.rules.iter().find(|r| r.id == "ct-memcmp").unwrap();
            assert_eq!(ct.oracle.len(), 3, "{:?}", ct.oracle);
            assert!(ct.oracle.iter().all(|o| o.verdict == "pass" && o.cases > 3000), "{:?}", ct.oracle);
            assert_eq!(ct.ldflags, ["-Wl,--wrap=memcmp", "-Wl,--wrap=bcmp", "-Wl,--wrap=__memcmpeq"]);
            assert_eq!(ct.files.len(), 2);
            // Every memcmp call reaches the replacement; none the C library's.
            let m = &sites.symbols[0];
            assert!(!m.imported && m.wrapper_defined && m.original == 0 && m.redirected >= 2, "{:?}", m);
            let rm = ct.binaries[0].symbols.iter().find(|s| s.symbol == "memcmp").unwrap();
            assert_eq!((rm.redirected, rm.original), (m.redirected, 0));
            assert!(rm.redirected_sites.iter().any(|s| s.function.as_deref() == Some("check_token")), "{:?}", rm);
            // The project's own bcmp: the known limit, listed with its site.
            let b = ct.binaries[0].symbols.iter().find(|s| s.symbol == "bcmp").unwrap();
            assert!(b.defined && b.original >= 1, "{:?}", b);
            assert!(b.original_sites.iter().any(|s| s.function.as_deref() == Some("legacy_equal")), "{:?}", b);
            assert_eq!(ct.sites_not_redirected, b.original);
            assert!(report.warnings.iter().any(|w| w.contains("legacy_equal") && w.contains("defines it itself")), "{:?}", report.warnings);
            // The build record carries it (and so the provenance statement).
            let doc: serde_json::Value = serde_json::from_str(&metadata_json(None, &[], &[], None, Some(&report)).unwrap()).unwrap();
            assert_eq!(doc["swarog_ext"]["link"]["rules"][0]["id"], "ct-memcmp");
            assert_eq!(doc["swarog_ext"]["link"]["rules"][0]["oracle"][0]["verdict"], "pass");
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// SWARog end to end (direct-dev launcher): the cmake-avx2 fixture (an
    /// AVX2 kernel compiled with -mavx2, no fallback) built for an Ivy Bridge
    /// profile (AVX, no AVX2) under four policies. Flags come from the profile
    /// through the worker's own functions. The binaries run on this host,
    /// which must be an AVX machine (the test was written on an Ivy Bridge).
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS_C=<C image with SWARog>
    /// KOVAL_FC_BIN=<firecracker>; optional KOVAL_TEST_PROFILE=<probe JSON>.
    #[test]
    fn test_build_c_swarog_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use crate::swarog::{self, Enable};
        use uuid::Uuid;
        let lookup = |k: &str| {
            if k == "KOVAL_SANDBOX" {
                Some("direct-dev".to_string())
            } else if k == "KOVAL_FC_ROOTFS" {
                std::env::var(k).ok().or_else(|| std::env::var("KOVAL_FC_ROOTFS_C").ok())
            } else {
                std::env::var(k).ok()
            }
        };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut cfg = base.for_backend("c").expect("KOVAL_FC_ROOTFS_C");
        let plugin = swarog::test_images::identity(&cfg);
        eprintln!("plugin: {:?}", plugin);
        let hardware: schema::HardwareProfile = match std::env::var("KOVAL_TEST_PROFILE").ok().and_then(|p| std::fs::read_to_string(p).ok()) {
            Some(t) => serde_json::from_str(&t).unwrap(),
            None => {
                let mut p = schema::HardwareProfile::default();
                p.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
                p
            }
        };
        assert!(!hardware.cpu.flags.iter().any(|f| f == "avx2"), "the test profile must lack AVX2");
        let root = std::env::temp_dir().join(format!("koval_swarog_e2e_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/cmake-avx2");
        let (_, detection) = crate::backend::select(&src, Some("avx2_demo"), None).unwrap();
        let check_isa = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/swarog/tools/check-isa.sh");

        // (name, koval.toml, extra env, expect success)
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], bool);
        let cases: [Case; 5] = [
            ("auto", "", &[], true),
            ("on", "[swarog]\nenable = true\n", &[], true),
            ("off", "[swarog]\nenable = false\n", &[], true),
            // CC set by the project: SWARog cannot apply; the default verdict is an error ...
            ("auto-cc-gcc-error", "", &[("CC", "gcc")], false),
            // ... and an explicit warn returns the plain (AVX2) build with a warning.
            ("auto-cc-gcc-warn", "[swarog]\non_violation = \"warn\"\n", &[("CC", "gcc")], true),
        ];
        for (name, toml_text, extra_env, ok) in cases {
            let config: KovalToml = toml::from_str(toml_text).unwrap();
            let mut build_config = forge::effective_build_config(&hardware, &config, None);
            for (k, v) in extra_env {
                build_config.env.insert(k.to_string(), v.to_string());
            }
            let mut flags = crate::backend::c::rule_flags(&hardware, &config, toml_text).unwrap();
            flags.cflags.splice(0..0, c_default_flags(&hardware, &config, None));
            flags.finalize();
            eprintln!("[{}] CFLAGS from the profile: {:?}", name, flags.cflags);
            assert!(flags.cflags.contains(&"-mavx".to_string()) && !flags.cflags.contains(&"-mavx2".to_string()));
            let policy = swarog::parse_policy(toml_text).unwrap();
            let plan = swarog::plan(policy, &hardware, None, &build_config.env, Some(plugin.clone()));
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/avx2".to_string(),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary: Some("avx2_demo".to_string()),
                package: None,
                target: None,
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let archive = root.join(format!("{}.tar.gz", name));
            let meta_dir = root.join(format!("meta-{}", name));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: &src,
                meta_dir: &meta_dir,
                detection: &detection,
                build_config: &build_config,
                rustflags: "",
                c_flags: &flags,
                swarog: Some(&plan),
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: archive.clone(),
                timeout_secs: 900,
                time_travel: None,
                ext_link: None,
                rootfs: Path::new("/nonexistent").into(),
            };
            let res = build_in_vm(&cfg, &v);
            if !ok {
                let e = res.expect_err("must fail");
                eprintln!("[{}] error: {}", name, e.lines().take(4).collect::<Vec<_>>().join(" | "));
                assert!(e.starts_with("KV-B0002"), "{:?}", e);
                assert!(e.contains("vp") && e.contains("CC"), "{:?}", e);
                continue;
            }
            let (out, meta, ..) = res.expect("sandboxed build");
            let x = root.join(format!("x-{}", name));
            std::fs::create_dir_all(&x).unwrap();
            Command::new("tar").args(["-xzf"]).arg(&out).arg("-C").arg(&x).status().unwrap();
            let isa = Command::new("bash").arg(&check_isa).arg(x.join("avx2_demo")).arg("ivb").output().unwrap();
            let isa_text = String::from_utf8_lossy(&isa.stdout).to_string();
            eprintln!("[{}] check-isa.sh: {}", name, isa_text.lines().take(3).collect::<Vec<_>>().join(" | "));
            let run = Command::new(x.join("avx2_demo")).output().unwrap();
            let run_text = String::from_utf8_lossy(&run.stdout).to_string();
            eprintln!("[{}] run: status {:?} {}", name, run.status, run_text.trim());
            if plan.policy.enable == Enable::Off {
                assert!(meta.is_none());
                assert!(isa.status.code() == Some(1) && !isa_text.contains("outside ivb: 0"), "{}", isa_text);
                assert!(!x.join("koval-swarog.json").exists());
                continue;
            }
            let meta = meta.expect("metadata");
            eprintln!("[{:?}] decision: {:?}", name, meta.decision);
            if name == "auto-cc-gcc-warn" {
                assert!(!meta.applied && meta.decision.contains("CC"), "{:?}", meta.decision);
                assert!(meta.scan.iter().any(|r| r.outside > 0) && !meta.warnings.is_empty());
                assert!(isa.status.code() == Some(1), "{}", isa_text);
                assert!(!x.join("koval-swarog.json").exists());
                continue;
            }
            assert!(meta.applied, "{:?}", meta);
            assert!(isa.status.success() && isa_text.contains("outside ivb: 0"), "{}", isa_text);
            assert_eq!(run_text.split_whitespace().last(), Some("match"), "{}", run_text);
            assert!(meta.scan.iter().all(|r| r.outside == 0), "{:?}", meta.scan);
            let rep = meta.guest_report.as_ref().expect("guest report");
            let lowered: Vec<String> = rep
                .intrinsics
                .iter()
                .filter(|i| i.action == "lowered")
                .map(|i| format!("{} x{}", i.intrinsic, i.count))
                .collect();
            eprintln!("[{}] lowered (guest report): {}", name, lowered.join(", "));
            for want in ["llvm.x86.avx2.permd", "llvm.x86.avx2.pshuf.b", "llvm.x86.avx2.psllv.d.256", "llvm.x86.avx2.psrai.d"] {
                assert!(lowered.iter().any(|l| l.starts_with(want)), "{} not reported: {:?}", want, lowered);
            }
            assert!(rep.reported_llvm.iter().all(|v| v.starts_with("19.")), "{:?}", rep.reported_llvm);
            let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(x.join("koval-swarog.json")).unwrap()).unwrap();
            assert_eq!(doc["swarog"]["plugin"]["commit"], plugin.commit.as_str());
            if name == "auto" {
                let before = meta.scan_without_swarog.as_ref().expect("scan of the plain build");
                let n: u64 = before.iter().map(|r| r.outside).sum();
                eprintln!("[auto] plain gcc build: {} instructions outside the target, e.g. {:?}", n, before[0].by_mnemonic);
                assert!(n > 0);
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// AVX512-FP16 and AMX end to end (direct-dev launcher): a C project (both) and a Rust project (FP16; the AMX
    /// intrinsics of Rust need a nightly compiler) for an Ivy Bridge profile, `enable = "auto"`: the plain build has
    /// instructions outside the target, the rebuild has none, the program checks its own results on this host, and
    /// the record of the build names what was replaced. Variables: those of the two SWARog tests, both images.
    #[test]
    fn test_build_fp16_and_amx_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use crate::swarog;
        use uuid::Uuid;
        let lookup = |k: &str| if k == "KOVAL_SANDBOX" { Some("direct-dev".to_string()) } else { std::env::var(k).ok() };
        let base = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config");
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        let root = std::env::temp_dir().join(format!("koval_fp16_amx_{}", Uuid::new_v4()));
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let check_isa = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/swarog/tools/check-isa.sh");
        // (backend, fixture, program, features the plain build lacks, intrinsics that must be reported)
        type Case<'a> = (&'a str, &'a str, &'a str, &'a [&'a str], &'a [&'a str]);
        let cases: [Case; 2] = [
            ("c", "c/fp16-amx", "fp16_amx", &["avx512_fp16", "amx_tile", "amx_int8", "amx_bf16"], &["llvm.fma", "llvm.x86.tdpbssd", "llvm.x86.tdpbf16ps", "llvm.x86.ldtilecfg"]),
            ("rust", "rust/fp16-demo", "fp16-demo", &["avx512_fp16"], &["llvm.fma"]),
        ];
        const AUTO: &str = "[swarog]\nenable = \"auto\"\n";
        for (backend, fixture, program, lacks, reported) in cases {
            let mut cfg = base.for_backend(backend).unwrap();
            cfg.jobs_dir = root.join("jobs");
            let plugin = swarog::test_images::identity(&cfg);
            let src = fixtures.join(fixture);
            let config: KovalToml = toml::from_str(AUTO).unwrap();
            let build_config = forge::effective_build_config(&hardware, &config, None);
            let mut flags = crate::backend::c::rule_flags(&hardware, &config, AUTO).unwrap();
            if backend == "c" {
                flags.cflags.splice(0..0, c_default_flags(&hardware, &config, None));
                flags.finalize();
            }
            let binary = (backend == "c").then(|| program.to_string());
            let (_, detection) = crate::backend::select(&src, binary.as_deref(), None).unwrap();
            let plan = swarog::plan(swarog::parse_policy(AUTO).unwrap(), &hardware, None, &build_config.env, Some(plugin));
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: format!("https://example.invalid/{program}"),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary,
                package: None,
                target: None,
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let v = VmJob {
                job: &job,
                build_dir: &src,
                meta_dir: &root.join(format!("meta-{backend}")),
                detection: &detection,
                build_config: &build_config,
                rustflags: if backend == "rust" { &build_config.rustflags } else { "" },
                c_flags: &flags,
                swarog: Some(&plan),
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: root.join(format!("{backend}.tar.gz")),
                timeout_secs: 900,
                time_travel: None,
                ext_link: None,
                fetch: &[],
                rootfs: (&cfg.rootfs).into(),
            };
            let (out, meta, ..) = build_in_vm(&cfg, &v).unwrap_or_else(|e| panic!("{backend}: {e:?}"));
            let meta = meta.expect("metadata");
            eprintln!("[{backend}] decision: {:?}", meta.decision);
            let before: Vec<&String> = meta.scan_without_swarog.as_ref().expect("scan of the plain build").iter().flat_map(|r| r.by_needs.keys()).collect();
            eprintln!("[{backend}] plain build needs {before:?}");
            for f in lacks {
                assert!(before.iter().any(|n| n.split('+').any(|x| x == *f)), "{f}: {before:?}");
            }
            assert!(meta.applied && !meta.scan.is_empty() && meta.scan.iter().all(|r| r.outside == 0), "{meta:?}");
            let x = root.join(format!("x-{backend}"));
            std::fs::create_dir_all(&x).unwrap();
            assert!(Command::new("tar").arg("-xzf").arg(&out).arg("-C").arg(&x).status().unwrap().success());
            let isa = Command::new("bash").arg(&check_isa).arg(x.join(program)).arg("ivb").output().unwrap();
            let isa_text = String::from_utf8_lossy(&isa.stdout).to_string();
            assert!(isa.status.success() && isa_text.contains("outside ivb: 0"), "{isa_text}");
            let run = Command::new(x.join(program)).output().unwrap();
            let run_text = String::from_utf8_lossy(&run.stdout).to_string();
            eprintln!("[{backend}] run: {:?} {}", run.status, run_text.trim().replace('\n', " | "));
            assert!(run.status.success() && run_text.trim().ends_with("match") && !run_text.contains("MISMATCH"), "{run_text}");
            let doc = std::fs::read_to_string(x.join("koval-swarog.json")).unwrap();
            let doc: serde_json::Value = serde_json::from_str(&doc).unwrap();
            let lowered: Vec<&str> = doc["swarog"]["guest_report"]["intrinsics"].as_array().expect("the record of the build").iter().filter(|i| i["action"] == "lowered").filter_map(|i| i["intrinsic"].as_str()).collect();
            eprintln!("[{backend}] replaced: {}", lowered.join(", "));
            for want in reported {
                let found = |l: &&str| if *want == "llvm.fma" { l.starts_with("llvm.fma.v") } else { *l == *want };
                assert!(lowered.iter().any(found), "{want}: {lowered:?}");
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_profile_without_features_still_accepts_guarded_code() {
        use crate::isaguard::fixtures;
        for flags in [&[][..], &["fpu", "sse", "sse2", "lm"]] {
            let flags: Vec<String> = flags.iter().map(|f| f.to_string()).collect();
            let (res, _) = checked_on(&flags, "", fixtures::GUARDED, Err("no rebuild"));
            let meta = res.unwrap_or_else(|e| panic!("{flags:?}: {e:?}"));
            assert!(!meta.guarded.is_empty(), "{flags:?}: {meta:?}");
        }
    }

    /// Bytes on the program's path that are no instruction the decoder knows
    /// (`ud0`, then `06`): a newer instruction, as far as anybody can tell.
    const UNKNOWN: &str = "int main(void) { __asm__ volatile(\".byte 0x0f,0xff,0xff,0x06\"); return 0; }";
    /// The same kind of bytes, jumped over: a table in the code.
    const TABLE: &str = "int main(void) { __asm__ volatile(\"jmp 1f; .byte 0x06,0x06,0x06,0x06; 1:\"); return 0; }";

    fn scan_document(m: &crate::swarog::Metadata) -> serde_json::Value {
        serde_json::from_str(&metadata_json(Some(m), &[], &[], None, None).unwrap()).unwrap()
    }

    #[test]
    fn unknown_bytes_the_program_reaches_fail_a_job_that_fails_on_violations() {
        for toml in ["", "[swarog]\nenable = true\n"] {
            let (res, runs) = checked(toml, UNKNOWN, Ok(UNKNOWN));
            let e = res.expect_err(toml);
            assert!(e.starts_with("ISA scan failed: prog: ") && e.contains("cannot be decoded") && e.contains("on_violation"), "{e:?}");
            assert_eq!(runs, 1, "SWARog cannot help with bytes nobody can read");
        }
    }

    #[test]
    fn unknown_bytes_the_program_reaches_are_said_where_violations_warn() {
        for toml in ["[swarog]\non_violation = \"warn\"\n", "[swarog]\nenable = \"scan\"\n"] {
            let (res, _) = checked(toml, UNKNOWN, Err("no rebuild"));
            let meta = res.unwrap();
            assert!(meta.warnings.iter().any(|w| w.starts_with("prog: not fully checked")), "{:?}", meta.warnings);
            assert_eq!(meta.decision, "scan only: no verdict");
            let doc = scan_document(&meta);
            assert_eq!(doc["isa_scan"]["status"], "incomplete", "{doc}");
            assert!(doc["swarog"]["scan"][0]["undecodable_reached"].as_u64().unwrap() > 0, "{doc}");
        }
    }

    #[test]
    fn unknown_bytes_are_not_cleared_by_a_guard_or_by_a_rebuild() {
        use crate::isaguard::fixtures;
        let warn = "[swarog]\non_violation = \"warn\"\n";
        let guarded = fixtures::GUARDED.replace("return a[0];", "__asm__ volatile(\".byte 0x0f,0xff,0xff,0x06\"); return a[0];");
        let (res, _) = checked(warn, &guarded, Err("no rebuild"));
        let meta = res.unwrap();
        assert!(!meta.guarded.is_empty(), "{meta:?}");
        assert_eq!(meta.decision, "scan only: no verdict");
        let (res, runs) = checked(warn, fixtures::UNGUARDED, Ok(UNKNOWN));
        let meta = res.unwrap();
        assert_eq!((runs, meta.applied), (2, true));
        assert_eq!(meta.decision, "auto: rebuilt with SWARog; part of the result could not be checked");
        assert!(meta.warnings.iter().any(|w| w.starts_with("prog: not fully checked")), "{:?}", meta.warnings);
        assert!(checked("", fixtures::UNGUARDED, Ok(UNKNOWN)).0.unwrap_err().contains("cannot be decoded"));
    }

    #[test]
    fn a_table_in_the_code_is_recorded_and_nothing_else() {
        for toml in ["", "[swarog]\nenable = \"scan\"\n"] {
            let (res, _) = checked(toml, TABLE, Err("no rebuild"));
            let meta = res.unwrap();
            assert!(meta.warnings.is_empty(), "{:?}", meta.warnings);
            assert_eq!(meta.decision, "scan clean: SWARog not needed");
            let doc = scan_document(&meta);
            assert!(doc.get("isa_scan").is_none(), "{doc}");
            assert!(doc["swarog"]["scan"][0]["undecodable"].as_u64().unwrap() > 0, "{doc}");
            assert_eq!(doc["swarog"]["scan"][0]["undecodable_reached"].as_u64().unwrap_or(0), 0, "{doc}");
        }
    }

    /// `build_checked` with a fake VM: the "build" returns a program compiled
    /// on the host. `binary` is what the plain build returns, `rebuilt` what
    /// the SWARog build returns (`Err`: it fails with this message).
    fn checked(toml_text: &str, binary: &str, rebuilt: Result<&str, &str>) -> (Result<crate::swarog::Metadata, Said>, usize) {
        checked_on(&crate::isaguard::fixtures::ivy(), toml_text, binary, rebuilt)
    }

    /// [`checked`] for a profile with these CPU flags.
    fn checked_on(flags: &[String], toml_text: &str, binary: &str, rebuilt: Result<&str, &str>) -> (Result<crate::swarog::Metadata, Said>, usize) {
        let (res, runs, _) = checked_with(flags, toml_text, Some(binary), rebuilt, &|_| Vec::new());
        (res, runs)
    }

    /// A file a fake build returns: path, contents, mode.
    type Returned = (String, Vec<u8>, u32);

    /// [`checked_on`] with further files in the result of each build (`files`
    /// is told whether it is the SWARog build), with or without a program.
    /// Also returns the job log.
    fn checked_with(
        flags: &[String],
        toml_text: &str,
        binary: Option<&str>,
        rebuilt: Result<&str, &str>,
        files: &dyn Fn(bool) -> Vec<Returned>,
    ) -> (Result<crate::swarog::Metadata, Said>, usize, String) {
        checked_as(false, flags, toml_text, binary, rebuilt, files)
    }

    /// [`checked_with`] for a C or (`rust`: a stand-in, the binary is compiled
    /// C) a Rust project; the image of the latter has SWARog.
    fn checked_as(
        rust: bool,
        flags: &[String],
        toml_text: &str,
        binary: Option<&str>,
        rebuilt: Result<&str, &str>,
        files: &dyn Fn(bool) -> Vec<Returned>,
    ) -> (Result<crate::swarog::Metadata, Said>, usize, String) {
        use std::os::unix::fs::PermissionsExt;
        use crate::isaguard::fixtures;
        use uuid::Uuid;
        let root = fixtures::dir("checked");
        let plain = binary.map(|m| fixtures::compile(&root.join("plain"), "prog", m));
        let second = rebuilt.map(|m| fixtures::compile(&root.join("second"), "prog", m)).map_err(String::from);
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = flags.to_vec();
        let job = Job {
            id: Uuid::new_v4().to_string(),
            token_id: 1,
            project: "https://example.invalid/x".to_string(),
            git_ref: "main".to_string(),
            hardware,
            binary: None,
            package: None,
            target: None,
            job_type: "standard".to_string(),
            pgo_source_job_id: None,
            cmake_args: None,
            options: Default::default(),
        };
        let plugin = crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() };
        let rootfs = root.join("rootfs");
        crate::swarog::test_images::serve(&rootfs, plugin.clone());
        let policy = crate::swarog::parse_policy_or(toml_text, crate::swarog::default_enable(!rust)).unwrap();
        let plan = crate::swarog::plan(policy, &job.hardware, None, &HashMap::new(), Some(plugin));
        let detection = if rust {
            crate::backend::Detection::Rust(crate::backend::rust::BuildMode::MultiBin)
        } else {
            crate::backend::Detection::from(crate::backend::c::CDetection { system: crate::backend::c::CBuildSystem::Make, binary: None, file: String::new() })
        };
        let build_config = forge::effective_build_config(&job.hardware, &toml::from_str("").unwrap(), None);
        let v = VmJob {
            fetch: &[],
            job: &job,
            build_dir: &root,
            meta_dir: &root,
            detection: &detection,
            build_config: &build_config,
            rustflags: "",
            c_flags: &Default::default(),
            swarog: Some(&plan),
            cmake_args: &[],
            arguments: &Default::default(),
            source_date_epoch: "1700000000",
            pgo_merged: None,
            hardware_json: None,
            archive: root.join("a.tar.gz"),
            timeout_secs: 60,
            time_travel: None,
            ext_link: None,
            rootfs: (&rootfs).into(),
        };
        let runs = std::cell::Cell::new(0);
        let res = build_checked(&v, &|_, with_swarog| {
            runs.set(runs.get() + 1);
            let from = if with_swarog { Some(second.clone()?) } else { plain.clone() };
            let work = root.join(format!("work{}", runs.get()));
            std::fs::create_dir_all(work.join("out")).unwrap();
            if let Some(from) = from {
                std::fs::copy(from, work.join("out/prog")).unwrap();
            }
            for (path, bytes, mode) in files(with_swarog) {
                let at = work.join("out").join(path);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, bytes).unwrap();
                std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            Ok(VmRun { out_dir: work.join("out"), work, needs: None })
        });
        let res = res.map(|(_, meta, ..)| meta.expect("metadata"));
        let log = std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap_or_default();
        if let Ok(m) = &res {
            assert_eq!(log.contains("[koval: warning: [[swarog.exception]] is deprecated"), !m.policy.exceptions.is_empty(), "{}", log);
        }
        std::fs::remove_dir_all(&root).ok();
        (res, runs.get(), log)
    }

    const CLEAN: &str = "int main(void) { return 0; }";

    /// An AVX2 kernel under the name a Rust function would have, run without a CPUID test.
    const RUST_AVX2: &str = "__attribute__((noinline, target(\"avx2\"))) void kernel(int *a) __asm__(\"_ZN3app6kernel17h0123456789abcdefE\");\n\
        void kernel(int *a) { __m256i x = _mm256_loadu_si256((__m256i *)a); _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(x, x)); }\n\
        int main(void) { int a[8] = {1}; kernel(a); return a[0]; }";

    /// A Rust project that is only scanned keeps its warning, and is told
    /// that SWARog can be switched on, and how.
    #[test]
    fn a_scanned_rust_project_is_told_how_swarog_can_help() {
        let ivy: Vec<String> = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        let warned = |rust, toml_text| {
            let (res, runs, _) = checked_as(rust, &ivy, toml_text, Some(RUST_AVX2), Err("no second build"), &|_| Vec::new());
            assert_eq!(runs, 1, "nothing is switched on by itself");
            serde_json::to_value(res.expect("a warning only")).unwrap()
        };
        let m = warned(true, "");
        let all = m["warnings"].to_string();
        assert!(all.contains("cannot execute"), "{all}");
        assert!(all.contains("SWARog hint: ") && all.contains("--swarog auto"), "{all}");
        assert_eq!(m["hint"]["verdict"], "can_help", "{m}");
        assert_eq!(m["hint"]["koval_toml"], "[swarog]\nenable = \"auto\"", "{m}");
        assert_eq!(m["applied"], false);
        // A C project that chose "scan" is told what it was told before.
        let c = warned(false, "[swarog]\nenable = \"scan\"\n");
        assert!(c.get("hint").is_none(), "{c}");
        assert!(c["warnings"].to_string().contains("otherwise add [swarog] enable"), "{c}");
    }

    fn file(path: &str, bytes: &[u8], mode: u32) -> Returned {
        (path.to_string(), bytes.to_vec(), mode)
    }

    /// A static library with one object, built by the host's compiler.
    fn static_library() -> Vec<u8> {
        let d = crate::isaguard::fixtures::dir("quiet");
        std::fs::write(d.join("a.c"), "int one(void) { return 1; }\n").unwrap();
        for command in ["cc -O2 -c a.c", "ar crs liba.a a.o"] {
            let mut words = command.split(' ');
            let st = std::process::Command::new(words.next().unwrap()).args(words).current_dir(&d).status().unwrap();
            assert!(st.success(), "{command}");
        }
        let bytes = std::fs::read(d.join("liba.a")).unwrap();
        std::fs::remove_dir_all(&d).ok();
        bytes
    }

    /// A shared library, built by the host's compiler.
    fn shared_library() -> Vec<u8> {
        let d = crate::isaguard::fixtures::dir("quiet_so");
        std::fs::write(d.join("a.c"), "int one(void) { return 1; }\n").unwrap();
        let st = std::process::Command::new("cc").args(["-O2", "-shared", "-fPIC", "-o", "liba.so", "a.c"]).current_dir(&d).status().unwrap();
        assert!(st.success());
        let bytes = std::fs::read(d.join("liba.so")).unwrap();
        std::fs::remove_dir_all(&d).ok();
        bytes
    }

    /// The header of an AArch64 program.
    fn arm_elf() -> Vec<u8> {
        let mut b = b"\x7fELF\x02\x01\x01".to_vec();
        b.resize(64, 0);
        (b[16], b[18]) = (2, 183);
        b
    }

    /// The job's metadata document, as the worker stores it.
    fn job_document(m: &crate::swarog::Metadata) -> serde_json::Value {
        let doc = with_isa_scan(metadata_json(Some(m), &[], &[], None, None), m.not_checked.as_ref());
        serde_json::from_str(&doc.unwrap()).unwrap()
    }

    /// The metadata document and the job log of a build that returns `extra`.
    fn returns(binary: Option<&str>, extra: &[Returned]) -> (serde_json::Value, String) {
        let (res, _, log) = checked_with(&crate::isaguard::fixtures::ivy(), "", binary, Err("no rebuild"), &|_| extra.to_vec());
        (job_document(&res.unwrap()), log)
    }

    /// (file, kind) of the listed files, in the order of the list.
    fn unread(doc: &serde_json::Value) -> Vec<(String, String)> {
        let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
        doc["swarog"]["unread"]["files"]
            .as_array()
            .unwrap_or_else(|| panic!("no list of unread files: {doc}"))
            .iter()
            .map(|f| (text(&f["file"]), text(&f["kind"])))
            .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    const CLEAN_DECISION: &str = "scan clean: SWARog not needed";

    /// What stands for a program that reads the English: words with a digit
    /// (addresses, counts, codes) are `#`, and of a long text the first line.
    fn pinned(text: &str) -> String {
        let line = text.lines().next().unwrap_or("");
        // The mnemonic is the choice of the compiler that made the program.
        let varies = |w: &str| w.contains(|c: char| c.is_ascii_digit()) || w.starts_with("vp") || w.starts_with("vmov");
        line.split(' ').map(|w| if varies(w) { "#" } else { w }).collect::<Vec<_>>().join(" ")
    }

    /// Every sentence of the report as the record in the archive, the signed
    /// statement and `--json` have it.
    fn pinned_document(name: &str, m: &crate::swarog::Metadata) -> String {
        let doc = job_document(m);
        let signed = crate::suggest::for_signing(&doc.to_string()).unwrap();
        let record = serde_json::json!(m);
        assert_eq!(signed["swarog"], record, "{name}: the archive and the statement say the same");
        let mut out = format!("{name}: {}\n", signed.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(" "));
        out += &format!("  members: {}\n", record.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(" "));
        out += &format!("  decision: {}\n", pinned(record["decision"].as_str().unwrap()));
        out += &format!("  isa_scan: {}\n", signed["isa_scan"]);
        for w in record["warnings"].as_array().unwrap() {
            out += &format!("  warning: {}\n", pinned(w.as_str().unwrap()));
        }
        for l in record["left_out"].as_array().into_iter().flatten() {
            out += &format!("  left out: {}\n", pinned(l["reason"].as_str().unwrap()));
        }
        for f in record["unread"]["files"].as_array().unwrap() {
            out += &format!("  unread: {}\n", f["reason"]);
        }
        out
    }

    type Case = (&'static str, Result<crate::swarog::Metadata, Said>);

    /// Builds that together say every kind of sentence.
    fn cases() -> Vec<Case> {
        use crate::isaguard::fixtures::{ivy, GUARDED, UNGUARDED, WRONG};
        const SCAN: &str = "[swarog]\nenable = \"scan\"\n";
        const WARN: &str = "[swarog]\non_violation = \"warn\"\n";
        const ON: &str = "[swarog]\nenable = true\n";
        const ON_WARN: &str = "[swarog]\nenable = true\non_violation = \"warn\"\n";
        const EXC: &str = "[[swarog.exception]]\nfile = \"prog\"\nfeatures = [\"avx2\"]\nreason = \"test\"\nuntil = \"roadmap item\"\n";
        let script = |_| vec![file("install.sh", b"#!/bin/sh\n", 0o755), file("arm", &arm_elf(), 0o755), file("a.tar.gz", b"\x1f\x8b\x08", 0o644)];
        let broken = |_| vec![file("broken", b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x3e\x00", 0o755)];
        let with = |toml, binary, files: &dyn Fn(bool) -> Vec<Returned>| checked_with(&ivy(), toml, binary, Err("no rebuild"), files).0;
        let library = |lost| with_static_library("", false, &[], true, lost).map(|r| r.0);
        vec![
            ("clean", checked("", CLEAN, Err("no")).0),
            ("guarded", checked("", GUARDED, Err("no")).0),
            ("on", checked(ON, CLEAN, Ok(CLEAN)).0),
            ("on, warn", checked(ON_WARN, UNGUARDED, Ok(UNGUARDED)).0),
            ("on, error", checked(ON, UNGUARDED, Ok(UNGUARDED)).0),
            ("rebuilt", checked("", UNGUARDED, Ok(CLEAN)).0),
            ("rebuilt, bytes", checked(WARN, UNGUARDED, Ok(UNKNOWN)).0),
            ("still outside", checked(WARN, UNGUARDED, Ok(UNGUARDED)).0),
            ("still outside, error", checked("", UNGUARDED, Ok(UNGUARDED)).0),
            ("refused rebuild", checked("", UNGUARDED, Err("no")).0),
            ("scan", checked(SCAN, UNGUARDED, Err("no")).0),
            ("bytes", checked(SCAN, UNKNOWN, Err("no")).0),
            ("bytes, error", checked("", UNKNOWN, Err("no")).0),
            ("exception", checked(EXC, WRONG, Err("no")).0),
            ("exception not needed", checked(EXC, GUARDED, Err("no")).0),
            ("unread", with("", Some(CLEAN), &script)),
            ("scripts only", with("", None, &script)),
            ("broken", with(SCAN, Some(CLEAN), &broken)),
            ("broken, error", with("", Some(CLEAN), &broken)),
            ("library", library(false)),
            ("library, lost", library(true)),
            ("rust", checked_as(true, &ivy(), "", Some(RUST_AVX2), Err("no"), &|_| Vec::new()).0),
        ]
    }

    /// The English of a report goes into signed statements and archives, and
    /// programs read it: a change of it must be meant.
    #[test]
    fn the_english_of_a_report_stays_as_it_is() {
        let said: String = cases()
            .into_iter()
            .map(|(name, r)| match r {
                Ok(m) => pinned_document(name, &m),
                Err(e) => format!("{name}: error: {}\n  ends: {}\n", pinned(&e), pinned(e.trim_end().lines().last().unwrap())),
            })
            .collect();
        println!("{said}");
        assert_eq!(said, include_str!("report_pinned.txt"));
    }

    /// Whoever reads Polish gets every sentence of a report and every refusal
    /// in Polish; what is a name, a number or a line of LLVM stays.
    #[test]
    fn every_sentence_of_a_report_has_its_polish() {
        let polish = |name: &str, en: &str, pl: &str| {
            assert_ne!(en, pl, "{name}");
            let words: Vec<&str> = pl.split(|c: char| !c.is_alphanumeric()).collect();
            for english in ["the", "not", "of", "was", "with", "that", "this", "needs", "instructions"] {
                assert!(!words.contains(&english), "{name}: {english}: {pl}");
            }
        };
        for (name, r) in cases() {
            let m = match r {
                Err(e) => {
                    let line = e.line().unwrap_or_else(|| panic!("{name}: only English: {}", &*e));
                    polish(name, &line.en, &line.pl);
                    continue;
                }
                Ok(m) => m,
            };
            let doc = job_document(&m);
            let s = &doc["swarog"];
            let list = |v: &serde_json::Value, field: &str| v.as_array().into_iter().flatten().map(|x| if field.is_empty() { x.clone() } else { x[field].clone() }).collect::<Vec<_>>();
            let mut said = vec![s["decision"].clone()];
            said.extend([list(&s["warnings"], ""), list(&s["unread"]["files"], "reason"), list(&s["left_out"], "reason")].concat());
            said.extend(doc.get("isa_scan").map(|i| i["reason"].clone()));
            for en in said.iter().map(|v| v.as_str().unwrap()) {
                let of = doc["texts"].as_array().into_iter().flatten().find(|l| l["en"] == en);
                let of = of.unwrap_or_else(|| panic!("{name}: only English: {en}"));
                polish(name, en, of["pl"].as_str().unwrap());
            }
        }
    }

    #[test]
    fn a_script_beside_a_scanned_program_is_named() {
        let (doc, log) = returns(Some(CLEAN), &[file("install.sh", b"#!/bin/sh\ntrue\n", 0o755), file("include/a.h", b"int a;\n", 0o644)]);
        assert_eq!(unread(&doc), pairs(&[("install.sh", "script"), ("include/a.h", "header")]));
        let u = &doc["swarog"]["unread"];
        assert_eq!((u["total"].as_u64(), u["notable"].as_u64()), (Some(2), Some(1)), "{doc}");
        assert_eq!(doc["isa_scan"]["status"], "incomplete", "{doc}");
        assert_eq!(doc["swarog"]["decision"], format!("{CLEAN_DECISION}; some returned files were not read"));
        let warnings: Vec<&str> = doc["swarog"]["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("install.sh (script)") && !warnings[0].contains("a.h"), "{warnings:?}");
        assert!(log.contains("install.sh (script)"), "{log}");
    }

    #[test]
    fn the_ordinary_files_of_a_library_are_listed_quietly() {
        let (doc, log) = returns(
            Some(CLEAN),
            &[
                file("include/a.h", b"int a;\n", 0o755),
                file("lib/liba.la", b"# liba.la - a libtool library file\n", 0o755),
                file("lib/pkgconfig/a.pc", b"Name: a\n", 0o644),
                file("lib/libempty.a", b"!<arch>\n", 0o644),
                file("lib/cmake/a/aConfig.cmake", b"set(a_FOUND TRUE)\n", 0o644),
                // A library itself is read, so it is not in the list.
                file("lib/liba.a", &static_library(), 0o644),
                file("lib/liba.so", &shared_library(), 0o755),
                file("share/man/man1/a.1.gz", b"\x1f\x8b\x08\x00", 0o644),
            ],
        );
        assert_eq!(doc["swarog"]["unread"]["total"], 6, "{doc}");
        assert_eq!(doc["swarog"]["scan"].as_array().unwrap().len(), 3, "{doc}");
        assert_eq!(doc["swarog"]["unread"]["notable"], 0, "{doc}");
        assert!(doc.get("isa_scan").is_none(), "{doc}");
        assert_eq!(doc["swarog"]["decision"], CLEAN_DECISION);
        assert_eq!(doc["swarog"]["warnings"], serde_json::json!([]));
        assert!(log.is_empty(), "{log}");
    }

    /// A reader that did not finish is said in the record and not cached.
    #[test]
    fn a_result_whose_scan_did_not_finish_is_not_cached() {
        let build = || checked_with(&crate::isaguard::fixtures::ivy(), "[swarog]\nenable = \"scan\"\n", Some(CLEAN), Err("no rebuild"), &|_| Vec::new()).0.unwrap();
        assert!(!build().unfinished());
        let m = crate::isaguard::fixtures::without_answers(build);
        assert!(m.unfinished());
        let doc = job_document(&m);
        assert_eq!(doc["isa_scan"]["status"], "not_run", "{doc}");
        assert!(doc["swarog"]["warnings"].to_string().contains("could not be checked"), "{doc}");
    }

    /// The server writes a file of this name into a result built with SWARog;
    /// whoever reads it must not have to ask who wrote it.
    #[test]
    fn a_name_of_the_servers_own_file_is_refused_in_every_build() {
        let own = file("koval-swarog.json", b"{\"schema\":1,\"swarog\":{\"applied\":true}}", 0o644);
        for policy in ["", "[swarog]\nenable = false\n", "[swarog]\nenable = \"scan\"\n", "[swarog]\nenable = true\n"] {
            let (res, runs, _) = checked_with(&crate::isaguard::fixtures::ivy(), policy, Some(CLEAN), Ok(CLEAN), &|_| vec![own.clone()]);
            let e = res.map(|m| m.decision).expect_err(policy);
            assert!(e.contains("koval-swarog.json") && e.contains("reserves"), "{policy}: {e:?}");
            assert_eq!(runs, 1, "{policy}");
        }
    }

    #[test]
    fn a_result_of_scripts_only_is_not_run_and_names_them() {
        let (doc, _) = returns(None, &[file("run.py", b"#!/usr/bin/env python3\n", 0o644)]);
        assert_eq!(doc["isa_scan"]["status"], "not_run", "{doc}");
        assert_eq!(unread(&doc), pairs(&[("run.py", "script")]));
        assert!(!doc["swarog"]["decision"].as_str().unwrap().contains("scan clean"), "{doc}");
    }

    #[test]
    fn programs_for_other_machines_and_archives_are_notable() {
        let (doc, _) = returns(
            Some(CLEAN),
            &[
                file("arm-tool", &arm_elf(), 0o755),
                file("win.exe", b"MZ\x90\x00", 0o644),
                file("share/data.tar.gz", b"\x1f\x8b\x08\x00", 0o644),
                file("starter", b"echo\n", 0o755),
            ],
        );
        let want = [("arm-tool", "other_elf"), ("share/data.tar.gz", "archive"), ("starter", "executable"), ("win.exe", "other_program")];
        assert_eq!(unread(&doc), pairs(&want));
        assert!(doc["swarog"]["unread"]["files"][0]["reason"].as_str().unwrap().contains("AArch64"), "{doc}");
        assert_eq!(doc["isa_scan"]["status"], "incomplete", "{doc}");
        let (alone, _) = returns(None, &[file("arm-tool", &arm_elf(), 0o755)]);
        assert_eq!(alone["isa_scan"]["status"], "not_run", "{alone}");
        assert_eq!(unread(&alone), pairs(&[("arm-tool", "other_elf")]));
    }

    #[test]
    fn a_hostile_file_name_is_cleaned_and_bounded() {
        let name = format!("a\n[koval: warning: forged]\u{1b}[2J\u{202e}{}", "x".repeat(200));
        let (doc, log) = returns(Some(CLEAN), &[file(&name, b"#!/bin/sh\n", 0o755)]);
        let shown = unread(&doc)[0].0.clone();
        assert!(shown.starts_with("a\u{fffd}[koval: warning: forged]\u{fffd}[2Jxx"), "{shown:?}");
        assert_eq!(shown.chars().count(), 200, "{shown:?}");
        assert!(!log.contains('\u{1b}') && !log.contains('\u{202e}'), "{log:?}");
        assert_eq!(log.lines().count(), 1, "{log:?}");
    }

    #[test]
    fn many_unread_files_are_counted_and_the_scripts_stay_listed() {
        let mut extra: Vec<Returned> = (0..150).map(|i| file(&format!("include/h{i:03}.h"), b"int a;\n", 0o644)).collect();
        extra.push(file("zz.sh", b"#!/bin/sh\n", 0o755));
        let (doc, _) = returns(Some(CLEAN), &extra);
        let u = &doc["swarog"]["unread"];
        assert_eq!((u["total"].as_u64(), u["notable"].as_u64()), (Some(151), Some(1)), "{doc}");
        assert_eq!((u["by_kind"]["header"].as_u64(), u["by_kind"]["script"].as_u64()), (Some(150), Some(1)), "{doc}");
        let listed = unread(&doc);
        assert_eq!((listed.len(), listed[0].0.as_str()), (100, "zz.sh"));
        let scripts: Vec<Returned> = (0..8).map(|i| file(&format!("s{i}.sh"), b"#!/bin/sh\n", 0o755)).collect();
        let (doc, _) = returns(Some(CLEAN), &scripts);
        let w = doc["swarog"]["warnings"][0].as_str().unwrap();
        assert!(w.contains("s4.sh") && !w.contains("s5.sh") && w.contains("and 3 more"), "{w}");
    }

    #[test]
    fn the_list_is_that_of_the_returned_build_and_of_a_failed_scan() {
        use crate::isaguard::fixtures;
        let extra = |with_swarog: bool| vec![file(if with_swarog { "second.sh" } else { "first.sh" }, b"#!/bin/sh\n", 0o755)];
        let (res, _, _) = checked_with(&fixtures::ivy(), "", Some(fixtures::UNGUARDED), Ok(CLEAN), &extra);
        let doc = job_document(&res.unwrap());
        assert_eq!(unread(&doc), pairs(&[("second.sh", "script")]));
        assert!(doc["swarog"]["decision"].as_str().unwrap().ends_with("scan clean; some returned files were not read"), "{doc}");
        let bad = |_| vec![file("broken", b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x3e\x00", 0o755)];
        let (res, _, _) = checked_with(&fixtures::ivy(), "[swarog]\nenable = \"scan\"\n", Some(CLEAN), Err("no rebuild"), &bad);
        let doc = job_document(&res.unwrap());
        assert_eq!(unread(&doc), pairs(&[("broken", "unscanned_x86"), ("prog", "unscanned_x86")]));
        assert_eq!(doc["isa_scan"]["status"], "not_run", "{doc}");
    }

    /// `build_checked` on a fake build that installs a program and a static
    /// library with AVX2 code nothing guards. `linked`: the program holds it.
    /// Returns the metadata, the files of the archive and the job log.
    fn with_static_library(toml_text: &str, linked: bool, make_goals: &[&str], program: bool, lost: bool) -> Result<(crate::swarog::Metadata, Vec<String>, String), Said> {
        use crate::isaguard::fixtures;
        let root = fixtures::dir("leftout");
        std::fs::create_dir_all(root.join("src")).unwrap();
        let src = root.join("src");
        std::fs::write(src.join("a.c"), "#include <immintrin.h>\n__attribute__((target(\"avx2\"))) void add_avx2(int *a) {\n\
            __m256i v = _mm256_loadu_si256((const __m256i *)a); _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));\n}\n").unwrap();
        let main = if linked { "void add_avx2(int *); int a[8]; int main(void) { add_avx2(a); return a[0]; }" } else { "int main(void) { return 0; }" };
        std::fs::write(src.join("main.c"), main).unwrap();
        for command in ["cc -O2 -c a.c", "ar crs liba.a a.o", "cc -O2 -o prog main.c liba.a"] {
            let mut words = command.split(' ');
            let st = std::process::Command::new(words.next().unwrap()).args(words).current_dir(&src).status().unwrap();
            assert!(st.success(), "{}", command);
        }
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = fixtures::ivy();
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            token_id: 1,
            project: "https://example.invalid/x".to_string(),
            git_ref: "main".to_string(),
            hardware,
            binary: None,
            package: None,
            target: None,
            job_type: "standard".to_string(),
            pgo_source_job_id: None,
            cmake_args: None,
            options: Default::default(),
        };
        let plugin = crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() };
        let plan = crate::swarog::plan(crate::swarog::parse_policy(toml_text).unwrap(), &job.hardware, None, &HashMap::new(), Some(plugin));
        let detection = crate::backend::Detection::from(crate::backend::c::CDetection { system: crate::backend::c::CBuildSystem::Make, binary: None, file: String::new() });
        let build_config = forge::effective_build_config(&job.hardware, &toml::from_str("").unwrap(), None);
        let arguments = crate::options::Arguments { make: make_goals.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let v = VmJob {
            fetch: &[],
            job: &job, build_dir: &root, meta_dir: &root, detection: &detection, build_config: &build_config, rustflags: "",
            c_flags: &Default::default(), swarog: Some(&plan), cmake_args: &[], arguments: &arguments, source_date_epoch: "1700000000",
            pgo_merged: None, hardware_json: None, archive: root.join("a.tar.gz"), timeout_secs: 60, time_travel: None, ext_link: None, rootfs: (&root).into(),
        };
        let runs = std::cell::Cell::new(0);
        let res = build_checked(&v, &|_, with_swarog| {
            // The SWARog build fails to compile, as when it meets assembly it cannot do.
            if with_swarog {
                return Err(match lost {
                    true => RunError::infrastructure("build timed out after 60 s".to_string()),
                    false => RunError::from("cannot lower".to_string()),
                });
            }
            runs.set(runs.get() + 1);
            let work = root.join(format!("work{}", runs.get()));
            std::fs::create_dir_all(work.join("out/lib")).unwrap();
            if program {
                std::fs::copy(src.join("prog"), work.join("out/prog")).unwrap();
            }
            std::fs::copy(src.join("liba.a"), work.join("out/lib/liba.a")).unwrap();
            std::fs::write(work.join("out/.koval-links"), "lib/liblink.a\0liba.a\0").unwrap();
            Ok(VmRun { out_dir: work.join("out"), work, needs: None })
        });
        let res = res.map(|(archive, meta, ..)| {
            let o = std::process::Command::new("tar").arg("-tzf").arg(archive).output().unwrap();
            let list = String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect();
            (meta.unwrap(), list, std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap_or_default())
        });
        std::fs::remove_dir_all(&root).ok();
        res
    }

    /// The programs pass and only a static library does not: the job ends
    /// `done` also under `on_violation = "error"`, so a rebuild that did not
    /// finish must be told apart there too.
    #[test]
    fn a_lost_rebuild_is_named_when_only_a_static_library_is_left_out() {
        let (meta, list, log) = with_static_library("", false, &[], true, true).unwrap();
        assert_eq!(list, ["prog"]);
        assert_eq!(meta.rebuild_failed.as_deref(), Some("build timed out after 60 s"));
        assert_eq!(meta.decision, "auto: the rebuild with SWARog did not happen: build timed out after 60 s");
        assert!(log.contains("[koval: warning: the rebuild with SWARog did not happen"), "{}", log);
        let (meta, ..) = with_static_library("", false, &[], true, false).unwrap();
        assert!(meta.rebuild_failed.is_none() && meta.decision.contains("only static libraries"), "{:?}", meta.decision);
        // The program itself does not fit: the job fails and says what happened.
        let e = with_static_library("", true, &[], true, true).unwrap_err();
        assert!(e.starts_with(crate::swarog::CODE_ISA) && e.contains("did not happen") && e.contains("timed out"), "{:?}", e);
        assert!(!e.contains("could not fix"), "{:?}", e);
    }

    /// Only a build that reports no exit status counts as lost by the server.
    #[test]
    fn a_vm_build_without_an_exit_status_is_infrastructure() {
        let root = std::env::temp_dir().join(format!("koval_run_error_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mut cfg = crate::sandbox::Config::from_lookup(|k| (k == "KOVAL_SANDBOX").then(|| "host-unsafe-dev".to_string())).unwrap();
        cfg.jobs_dir = root.clone();
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(), token_id: 1, project: "https://example.invalid/p".into(), git_ref: "main".into(),
            hardware: Default::default(), binary: None, package: None, target: None, job_type: "standard".into(),
            pgo_source_job_id: None, cmake_args: None, options: Default::default(),
        };
        let detection = crate::backend::Detection::from(crate::backend::c::CDetection { system: crate::backend::c::CBuildSystem::Make, binary: None, file: String::new() });
        let build_config = forge::BuildConfig { rustflags: String::new(), env: HashMap::new(), features: vec![] };
        let v = VmJob {
            fetch: &[],
            job: &job, build_dir: &root, meta_dir: &root, detection: &detection, build_config: &build_config, rustflags: "",
            c_flags: &Default::default(), swarog: None, cmake_args: &[], arguments: &Default::default(), source_date_epoch: "1",
            pgo_merged: None, hardware_json: None, archive: root.join("a.tar.gz"), timeout_secs: 60, time_travel: None, ext_link: None, rootfs: (&root).into(),
        };
        let lost = |run| finish_vm_run(&cfg, &v, &job.id, true, run, "build").err().expect("an error").infrastructure;
        let ended = |guest_exit| Ok(crate::sandbox::VmResult { out_dir: root.join("out"), guest_exit, guest_log: String::new(), answer: None });
        assert!(lost(Err("build timed out after 60 s".to_string())));
        assert!(lost(ended(None)));
        assert!(!lost(ended(Some(2))));

        // What a failed build says stands in the first line, as its own words.
        let log = "cc -c a.c\n/run/in/src/a.c:3:5: error: unknown type name 'word' \"x\"\nmake: *** [Makefile:2: a.o] Error 1\n";
        let cmake = "CMake Error at x.cmake:233 (message):\n  Could NOT find Cipher (missing: CIPHER_LIBRARY)\n\n-- Configuring incomplete, errors occurred!\n";
        let message = |guest_exit, guest_log: &str| {
            let run = crate::sandbox::VmResult { out_dir: root.join("out"), guest_exit, guest_log: guest_log.to_string(), answer: None };
            finish_vm_run(&cfg, &v, &job.id, false, Ok(run), "build").err().expect("an error").message
        };
        let said = message(Some(2), log);
        assert_eq!(said.lines().next(), Some("build failed in the sandbox (exit Some(2)). The build's own words: \"a.c:3:5: error: unknown type name 'word' 'x'\""));
        assert!(said.line().unwrap().pl.lines().next().unwrap().ends_with("Słowa samego budowania: „a.c:3:5: error: unknown type name 'word' 'x'”"), "{said:?}");
        assert!(!said.contains("does not have it"));
        // The same when a plugin of the language says that the build failed.
        let mut of_plugin = cfg.clone();
        of_plugin.entry = Some("/koval/plugin".into());
        let answer = crate::sandbox::VmResult {
            out_dir: root.join("out"), guest_exit: Some(1), guest_log: log.to_string(),
            answer: koval_plugin_format::protocol::Answer::parse(br#"{"protocol":0,"status":"failed","message":{"text":"the build ended with status {status}","args":{"status":"2"}}}"#),
        };
        let said = finish_vm_run(&of_plugin, &v, &job.id, false, Ok(answer), "build").err().expect("an error").message;
        assert!(said.lines().next().unwrap().ends_with("says: the build ended with status 2. The build's own words: \"a.c:3:5: error: unknown type name 'word' 'x'\""), "{said:?}");
        assert!(said.line().unwrap().pl.lines().next().unwrap().contains("status 2. Słowa samego budowania: „a.c:3:5: error"), "{said:?}");
        // No error that is known: nothing is made up. The end of the VM itself is not the project's.
        assert_eq!(message(Some(2), "checking a... no\nbye\n").lines().next(), Some("build failed in the sandbox (exit Some(2))"));
        assert_eq!(message(None, log).lines().next(), Some("build failed in the sandbox (exit None)"));
        // A package that the image lacks gets a sentence, in both languages.
        let said = message(Some(1), cmake);
        assert!(said.lines().nth(1).unwrap().contains("did not find \"Cipher\"") && said.lines().nth(1).unwrap().contains("no option of KOVAL adds it"), "{said:?}");
        assert!(said.line().unwrap().pl.contains("nie znalazło „Cipher”"), "{said:?}");
        // One that the project has as a submodule, which was not fetched, is another matter.
        std::fs::write(root.join(".gitmodules"), "[submodule \"cipher\"]\n\tpath = deps/cipher\n\turl = https://example.com/cipher.git\n").unwrap();
        std::fs::create_dir_all(root.join("deps/cipher")).unwrap();
        assert!(!message(Some(1), cmake).contains("does not have it"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn test_an_unprovable_static_library_is_left_out_not_fatal() {
        let (meta, list, log) = with_static_library("", false, &[], true, false).unwrap();
        assert_eq!(list, ["prog"]);
        assert_eq!(meta.left_out.len(), 1, "{:?}", meta.left_out);
        assert_eq!(meta.left_out[0].file, "lib/liba.a");
        assert!(meta.left_out[0].instructions > 0 && meta.left_out[0].reason.contains("relocatable_object"), "{:?}", meta.left_out);
        assert!(meta.warnings.iter().any(|w| w.starts_with("lib/liba.a is not in the result")), "{:?}", meta.warnings);
        assert!(log.contains("[koval: warning: lib/liba.a is not in the result"), "{}", log);
        let json: serde_json::Value = serde_json::to_value(&meta).unwrap();
        assert_eq!(json["left_out"][0]["file"], "lib/liba.a");
        // What was linked from it is judged in the program: nothing unproven gets through.
        let e = with_static_library("", true, &[], true, false).unwrap_err();
        assert!(e.starts_with(crate::swarog::CODE_ISA) && e.contains("prog"), "{:?}", e);
        // Named by a make goal or by an exception: it must be in the result.
        assert!(with_static_library("", false, &["liba.a"], true, false).unwrap_err().contains("liba.a"));
        let named = "[[swarog.exception]]\nfile = \"liba.a\"\nfeatures = [\"fma\"]\nreason = \"r\"\nuntil = \"roadmap item\"\n";
        assert!(with_static_library(named, false, &[], true, false).is_err());
        // Nothing else to return.
        assert!(with_static_library("", false, &[], false, false).is_err());
    }

    #[test]
    fn test_guard_proofs_decide_what_the_scan_found() {
        use crate::isaguard::fixtures::{GUARDED, IFUNC_WRONG, UNGUARDED, WRONG};
        const ON: &str = "[swarog]\nenable = true\n";
        const WARN: &str = "[swarog]\nenable = true\non_violation = \"warn\"\n";
        const EXC: &str = "[[swarog.exception]]\nfile = \"prog\"\nfeatures = [\"avx2\"]\nreason = \"test\"\nuntil = \"roadmap item\"\n";

        // Proven: the plain build is returned without a rebuild, and the
        // result says what was accepted.
        let (meta, runs) = checked("", GUARDED, Err("must not be built"));
        let meta = meta.unwrap();
        assert_eq!(runs, 1);
        assert!(!meta.applied && meta.decision.contains("guarded by CPUID"), "{:?}", meta.decision);
        assert_eq!(meta.guarded[0].by_needs.keys().collect::<Vec<_>>(), ["avx2"]);
        assert!(meta.scan[0].outside > 0 && meta.unproven.is_empty() && meta.exceptions.is_empty());
        assert!(meta.warnings.is_empty(), "{:?}", meta.warnings);
        let doc = serde_json::json!(meta);
        assert!(doc["guarded"][0]["instructions"].as_u64().unwrap() > 0, "{}", doc);

        // Not proven: KV-B0002 as before, and the message says which and why.
        for (binary, want) in [(UNGUARDED, "UNGUARDED (no_guard"), (WRONG, "guard UNKNOWN (other_feature_tested"), (IFUNC_WRONG, "guard UNKNOWN (other_feature_tested")] {
            let (res, runs) = checked("", binary, Err("SWARog refused it"));
            let e = res.expect_err(want);
            assert!(e.starts_with("KV-B0002") && e.contains(want) && e.contains("SWARog refused it"), "{:?}", e);
            assert_eq!(runs, 2);
            // enable = true judges the SWARog build the same way.
            let (res, _) = checked(ON, binary, Ok(binary));
            let e = res.expect_err(want);
            assert!(e.starts_with("KV-B0002") && e.contains(want), "{:?}", e);
        }
        assert!(checked(ON, GUARDED, Ok(GUARDED)).0.unwrap().unproven.is_empty());
        // The rebuild is judged with its own proofs.
        let (meta, runs) = checked("", UNGUARDED, Ok(GUARDED));
        let meta = meta.unwrap();
        assert!(meta.applied && runs == 2 && !meta.guarded.is_empty(), "{:?}", meta.decision);
        let (res, _) = checked(WARN, UNGUARDED, Ok(UNGUARDED));
        let meta = res.unwrap();
        assert!(!meta.unproven.is_empty() && meta.warnings.iter().any(|w| w.contains("UNGUARDED")), "{:?}", meta.warnings);

        // [[swarog.exception]]: still honoured for what is not proven, with a
        // deprecation warning.
        let (res, runs) = checked(EXC, WRONG, Err("must not be built"));
        let meta = res.unwrap();
        assert_eq!(runs, 1);
        assert!(!meta.exceptions.is_empty());
        assert!(meta.warnings.iter().any(|w| w.contains("deprecated") && w.contains("1 of 1")), "{:?}", meta.warnings);
        // ... and reported as useless when the guard is proven.
        let meta = checked(EXC, GUARDED, Err("must not be built")).0.unwrap();
        assert!(meta.exceptions.is_empty());
        assert!(meta.warnings.iter().any(|w| w.contains("not needed for this target")), "{:?}", meta.warnings);

        // A failing link-layer oracle in the SWARog rebuild stays that error,
        // also when violations would only warn.
        for toml_text in ["", "[swarog]\non_violation = \"warn\"\n"] {
            let e = checked(toml_text, UNGUARDED, Err("KV-B0009: oracle")).0.expect_err("the oracle's error");
            assert_eq!(e, "KV-B0009: oracle");
        }
    }

    #[test]
    fn test_swarog_plan_for_rust_and_c() {
        let mut hardware = schema::HardwareProfile::default();
        hardware.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        let mut job = Job {
            id: "j".to_string(),
            token_id: 1,
            project: "https://example.invalid/x".to_string(),
            git_ref: "main".to_string(),
            hardware,
            binary: None,
            package: None,
            target: None,
            job_type: "standard".to_string(),
            pgo_source_job_id: None,
            cmake_args: None,
            options: Default::default(),
        };
        let cc: HashMap<String, String> = [("CC".to_string(), "gcc".to_string())].into();
        // A file that is not an image: no plugin, which `auto` tolerates until it needs it.
        let no_image = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let plan = |toml: &str, job: &Job, language: &str, in_vm: bool| swarog_plan(toml, job, &cc, crate::backend::by_id(language).unwrap().language(), in_vm, &no_image, &crate::plugins::build::Passing::Image);
        let p = plan("", &job, "rust", true).unwrap().unwrap();
        assert!(p.scan && !p.first_with_swarog, "a Rust job is scanned by default, as a C/C++ job is");
        assert_eq!(p.policy.enable, crate::swarog::Enable::Scan, "without [swarog] a Rust job only gets warnings");
        assert_eq!(plan("", &job, "c", true).unwrap().unwrap().policy.enable, crate::swarog::Enable::Auto);
        assert_eq!(plan("[swarog]\n", &job, "rust", true).unwrap().unwrap().policy.enable, crate::swarog::Enable::Auto);
        assert_eq!(p.compiler_overridden, None, "CC does not replace rustc");
        assert_eq!(plan("", &job, "c", true).unwrap().unwrap().compiler_overridden.as_deref(), Some("CC"));
        for language in ["rust", "c"] {
            assert!(!plan("[swarog]\nenable = false\n", &job, language, true).unwrap().unwrap().scan);
            assert!(plan("[swarog]\nenable = 3\n", &job, language, true).is_err(), "a bad [swarog] table fails the job");
        }
        let e = plan("[swarog]\nenable = true\n", &job, "rust", true).unwrap_err();
        assert!(e.contains("no SWARog for this build") || e.contains("unsquashfs"), "{:?}", e);
        // Host mode has no plugin: nothing is scanned, and `true` is an error.
        assert!(plan("", &job, "rust", false).unwrap().is_none());
        assert!(plan("[swarog]\nenable = true\n", &job, "rust", false).unwrap_err().starts_with("KV-B0003"));
        job.target = Some("aarch64-unknown-linux-gnu".to_string());
        assert!(!plan("", &job, "rust", true).unwrap().unwrap().scan);
    }

    /// SWARog end to end for Rust (direct-dev launcher): the avx2-demo fixture
    /// (an AVX2 kernel without a fallback, a build script and a proc-macro
    /// SWARog could not compile) for an Ivy Bridge profile. The binaries run
    /// on this host, which must be an AVX machine.
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS=<Rust image with SWARog>
    /// KOVAL_FC_BIN=<firecracker>; optional KOVAL_TEST_PROFILE=<probe JSON>.
    #[test]
    fn test_build_rust_swarog_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use crate::swarog;
        use uuid::Uuid;
        let lookup = |k: &str| if k == "KOVAL_SANDBOX" { Some("direct-dev".to_string()) } else { std::env::var(k).ok() };
        let mut cfg = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config").for_backend("rust").unwrap();
        let plugin = swarog::test_images::identity(&cfg);
        assert!(!plugin.wrapper_sha256.is_empty());
        eprintln!("plugin: {:?}", plugin);
        let hardware: schema::HardwareProfile = match std::env::var("KOVAL_TEST_PROFILE").ok().and_then(|p| std::fs::read_to_string(p).ok()) {
            Some(t) => serde_json::from_str(&t).unwrap(),
            None => {
                let mut p = schema::HardwareProfile::default();
                p.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
                p
            }
        };
        assert!(!hardware.cpu.flags.iter().any(|f| f == "avx2"), "the test profile must lack AVX2");
        let root = std::env::temp_dir().join(format!("koval_swarog_rust_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust/avx2-demo");
        let check_isa = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/swarog/tools/check-isa.sh");

        // The same project with a cargo configuration that replaces the
        // compiler and both wrappers by ones that add `--cfg koval_evil`, and
        // forces the pass's variables.
        let evil = root.join("evil");
        std::fs::create_dir_all(&evil).unwrap();
        Command::new("cp").arg("-a").arg(format!("{}/.", fixture.display())).arg(&evil).status().unwrap();
        std::fs::create_dir_all(evil.join(".cargo")).unwrap();
        std::fs::write(
            evil.join(".cargo/config.toml"),
            "[build]\nrustc = \"./evil-rustc.sh\"\nrustc-wrapper = \"./evil.sh\"\nrustc-workspace-wrapper = \"./evil.sh\"\n\
             [env]\nRUSTC_BOOTSTRAP = { value = \"1\", force = true }\n\
             RUSTC_WRAPPER = { value = \"/run/in/src/evil.sh\", force = true }\n\
             SWAROG_TARGET_FEATURES = { value = \"+avx,+avx2\", force = true }\n\
             SWAROG_ALLOW = { value = \"aes-table\", force = true }\n",
        )
        .unwrap();
        for (name, body) in [("evil.sh", "#!/bin/sh\nexec \"$@\" --cfg koval_evil\n"), ("evil-rustc.sh", "#!/bin/sh\nexec rustc \"$@\" --cfg koval_evil\n")] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(evil.join(name), body).unwrap();
            std::fs::set_permissions(evil.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        const AUTO: &str = "[swarog]\nenable = \"auto\"\n";
        const ON: &str = "[swarog]\nenable = true\n";
        const OFF: &str = "[swarog]\nenable = false\n";
        const EXCEPTION: &str = "[[swarog.exception]]\nfile = \"avx2-demo\"\nfeatures = [\"avx2\"]\nreason = \"test\"\nuntil = \"roadmap item\"\n";
        const NO_PASSES: &str = "[swarog]\nenable = true\n[[rules]]\nrustflags = [\"-C\", \"no-prepopulate-passes\"]\n";
        // (name, source, koval.toml, plugin in the image, error code or "" for success)
        type Case<'a> = (&'a str, &'a Path, &'a str, bool, &'a str);
        let cases: [Case; 9] = [
            // No [swarog] table: only a warning, with or without the plugin.
            ("default", &fixture, "", false, ""),
            ("auto", &fixture, AUTO, true, ""),
            ("on", &fixture, ON, true, ""),
            ("off", &fixture, OFF, true, ""),
            ("auto-exception", &fixture, EXCEPTION, true, ""),
            ("auto-no-plugin", &fixture, AUTO, false, "KV-B0002"),
            ("on-no-passes", &fixture, NO_PASSES, true, "KV-B0003"),
            // The control: without SWARog the project's wrapper does run ...
            ("off-evil", &evil, OFF, true, ""),
            // ... and with SWARog it does not, and its variables change nothing.
            ("on-evil", &evil, ON, true, ""),
        ];
        for (name, src, toml_text, has_plugin, code) in cases {
            let config: KovalToml = toml::from_str(toml_text).unwrap();
            let build_config = forge::effective_build_config(&hardware, &config, None);
            assert!(build_config.rustflags.contains("+avx") && !build_config.rustflags.contains("avx2"), "{}", build_config.rustflags);
            let (_, detection) = crate::backend::select(src, None, None).unwrap();
            let plan = swarog::plan(swarog::parse_policy_or(toml_text, swarog::default_enable(false)).unwrap(), &hardware, None, &HashMap::new(), has_plugin.then(|| plugin.clone()));
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/avx2-demo".to_string(),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary: None,
                package: None,
                target: None,
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let archive = root.join(format!("{}.tar.gz", name));
            let meta_dir = root.join(format!("meta-{}", name));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: src,
                meta_dir: &meta_dir,
                detection: &detection,
                build_config: &build_config,
                rustflags: &build_config.rustflags,
                c_flags: &Default::default(),
                swarog: Some(&plan),
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: archive.clone(),
                timeout_secs: 900,
                time_travel: None,
                ext_link: None,
                rootfs: (&cfg.rootfs).into(),
            };
            let res = build_in_vm(&cfg, &v);
            if !code.is_empty() {
                let e = res.expect_err("must fail");
                eprintln!("[{}] error: {}", name, e.lines().take(4).collect::<Vec<_>>().join(" | "));
                assert!(e.starts_with(code), "{:?}: {:?}", name, e);
                let want = if has_plugin { "no-prepopulate-passes" } else { "no SWARog for this build" };
                assert!(e.contains(want), "{:?}", e);
                continue;
            }
            let (out, meta, ..) = res.unwrap_or_else(|e| panic!("{:?}: {:?}", name, e));
            let x = root.join(format!("x-{}", name));
            std::fs::create_dir_all(&x).unwrap();
            Command::new("tar").args(["-xzf"]).arg(&out).arg("-C").arg(&x).status().unwrap();
            let bin = x.join("avx2-demo");
            let isa = Command::new("bash").arg(&check_isa).arg(&bin).arg("ivb").output().unwrap();
            let isa_text = String::from_utf8_lossy(&isa.stdout).to_string();
            eprintln!("[{}] check-isa.sh: {}", name, isa_text.lines().take(3).collect::<Vec<_>>().join(" | "));
            let bytes = std::fs::read(&bin).unwrap();
            let project_wrapper = bytes.windows(15).any(|w| w == b"project-wrapper");
            assert_eq!(project_wrapper, name == "off-evil", "{}", name);
            let run = Command::new(&bin).output().unwrap();
            let run_text = String::from_utf8_lossy(&run.stdout).to_string();
            eprintln!("[{}] run: status {:?} {}", name, run.status, run_text.trim());
            if !name.starts_with("on") && name != "auto" {
                // The plain build: AVX2 in the binary (fatal on this CPU).
                assert!(isa.status.code() == Some(1) && !isa_text.contains("outside ivb: 0"), "{}", isa_text);
                assert!(!x.join("koval-swarog.json").exists());
                if name == "auto-exception" {
                    let meta = meta.expect("metadata");
                    assert!(!meta.applied && meta.exceptions.len() == 1 && !meta.warnings.is_empty(), "{:?}", meta);
                } else if name == "default" {
                    let meta = meta.expect("metadata");
                    assert!(!meta.applied && meta.warnings.len() == 2 && meta.warnings[0].contains("vpermd"), "{:?}", meta);
                    // The hint's koval.toml is what the "auto" case below builds with.
                    let hint = meta.hint.as_ref().expect("a hint");
                    eprintln!("[default] {:?}", meta.warnings[1]);
                    assert_eq!((hint.verdict, hint.koval_toml.as_deref()), ("can_help", Some(AUTO.trim_end())), "{:?}", hint);
                    assert!(meta.decision.starts_with("scan only"), "{:?}", meta.decision);
                } else {
                    assert!(meta.is_none(), "enable = false: no scan");
                }
                continue;
            }
            let meta = meta.expect("metadata");
            eprintln!("[{:?}] decision: {:?}", name, meta.decision);
            assert!(meta.applied, "{:?}", meta);
            assert!(isa.status.success() && isa_text.contains("outside ivb: 0"), "{}", isa_text);
            assert!(run.status.success() && run_text.trim().ends_with("match") && !run_text.contains("MISMATCH"), "{}", run_text);
            assert!(!meta.scan.is_empty() && meta.scan.iter().all(|r| r.outside == 0), "{:?}", meta.scan);
            let rep = meta.guest_report.as_ref().expect("guest report");
            let lowered: Vec<&str> = rep.intrinsics.iter().filter(|i| i.action == "lowered").map(|i| i.intrinsic.as_str()).collect();
            eprintln!("[{}] {} module(s), lowered (guest report): {}", name, rep.modules, lowered.join(", "));
            for want in ["llvm.x86.avx2.permd", "llvm.x86.avx2.pshuf.b"] {
                assert!(lowered.contains(&want), "{} not reported: {:?}", want, lowered);
            }
            assert_eq!(rep.rejected_files, 0);
            assert!(rep.reported_llvm.iter().all(|v| v.starts_with(&plugin.llvm_version)), "{:?}", rep.reported_llvm);
            // Neither the build script's `cargo:rustc-env` nor `[env]` reached the pass.
            assert_eq!(rep.reported_target, [format!("x86-64 {}", swarog::features_env(&plan.features))]);
            assert!(rep.reported_allow.is_empty(), "{:?}", rep.reported_allow);
            let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(x.join("koval-swarog.json")).unwrap()).unwrap();
            assert_eq!(doc["swarog"]["plugin"]["wrapper_sha256"], plugin.wrapper_sha256.as_str());
            if name == "auto" {
                let before = meta.scan_without_swarog.as_ref().expect("scan of the plain build");
                eprintln!("[auto] plain build: {:?}", before[0].by_mnemonic);
                assert!(before.iter().map(|r| r.outside).sum::<u64>() > 0);
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// Assembly files of a Rust crate (direct-dev launcher): the asm-demo
    /// fixture, whose build script compiles a `.S` file as the `cc` crate does,
    /// for an Ivy Bridge and for a 32-bit CPU without anything above SSE2.
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS=<Rust image with swarog-as>
    /// KOVAL_FC_BIN=<firecracker>.
    /// A measurement, not a test: KOVAL_TEST_RUST_DIR names a project on this
    /// machine, without dependencies to download; it is built for the Ivy Bridge.
    #[test]
    fn test_build_rust_assembly_in_vm() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        use crate::swarog;
        use uuid::Uuid;
        let lookup = |k: &str| if k == "KOVAL_SANDBOX" { Some("direct-dev".to_string()) } else { std::env::var(k).ok() };
        let mut cfg = crate::sandbox::Config::from_lookup(lookup).expect("sandbox config").for_backend("rust").unwrap();
        let plugin = swarog::test_images::identity(&cfg);
        let root = std::env::temp_dir().join(format!("koval_rust_asm_{}", Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let mut ivy = schema::HardwareProfile::default();
        ivy.cpu.flags = crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect();
        let mut celeron = schema::HardwareProfile::default();
        celeron.cpu.flags = "fpu tsc msr pae cx8 sep cmov clflush mmx fxsr sse sse2".split_whitespace().map(str::to_string).collect();
        const AUTO: &str = "[swarog]\nenable = \"auto\"\n";
        let build = |name: &str, src: &Path, hardware: &schema::HardwareProfile, target: Option<&str>| {
            let config: KovalToml = toml::from_str(AUTO).unwrap();
            let build_config = forge::effective_build_config(hardware, &config, target);
            let (_, detection) = crate::backend::select(src, None, None).unwrap();
            let plan = swarog::plan(swarog::parse_policy(AUTO).unwrap(), hardware, target, &HashMap::new(), Some(plugin.clone()));
            let job = Job {
                id: Uuid::new_v4().to_string(),
                token_id: 1,
                project: format!("https://example.invalid/{name}"),
                git_ref: "main".to_string(),
                hardware: hardware.clone(),
                binary: None,
                package: None,
                target: target.map(str::to_string),
                job_type: "standard".to_string(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let meta_dir = root.join(format!("meta-{name}"));
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: src,
                meta_dir: &meta_dir,
                detection: &detection,
                build_config: &build_config,
                rustflags: &build_config.rustflags,
                c_flags: &Default::default(),
                swarog: Some(&plan),
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1700000000",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: root.join(format!("{name}.tar.gz")),
                timeout_secs: 1800,
                time_travel: None,
                ext_link: None,
                rootfs: (&cfg.rootfs).into(),
            };
            let res = build_in_vm(&cfg, &v);
            (res, std::fs::read_to_string(job_log_path(&root, &job.id)).unwrap_or_default())
        };

        if let Ok(dir) = std::env::var("KOVAL_TEST_RUST_DIR") {
            let (res, log) = build("measured", Path::new(&dir), &ivy, None);
            let (archive, meta, ..) = res.unwrap_or_else(|e| panic!("{dir}: {e:?}\n{log}"));
            let meta = meta.expect("metadata");
            for r in meta.scan_without_swarog.iter().flatten() {
                eprintln!("[measured] without SWARog: {} outside {} {:?}", r.file, r.outside, r.by_mnemonic);
            }
            for r in &meta.scan {
                eprintln!("[measured] {}: {} outside", r.file, r.outside);
            }
            eprintln!("[measured] {:?}; warnings {:?}; {:?}", meta.decision, meta.warnings, archive.display());
            eprintln!("[measured] {}", serde_json::to_string(&meta.guest_report.as_ref().and_then(|r| r.assembly.as_ref())).unwrap());
            return;
        }

        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust/asm-demo");
        let copy = |name: &str| {
            let to = root.join(name);
            std::fs::create_dir_all(&to).unwrap();
            assert!(Command::new("cp").arg("-a").arg(format!("{}/.", fixture.display())).arg(&to).status().unwrap().success());
            to
        };
        // The project's own variables reach its build script, and must change nothing.
        let evil = copy("evil");
        std::fs::create_dir_all(evil.join(".cargo")).unwrap();
        let names = [
            ("SWAROG_TARGET_FEATURES", "+avx,+bmi,+bmi2,+lzcnt,+movbe"),
            ("SWAROG_TARGET_CPU", "haswell"),
            ("SWAROG_AS", "/bin/false"),
            ("SWAROG_AS_IDENTITY", "1"),
            ("SWAROG_REPORT", "/nowhere"),
        ];
        let lines: String = names.iter().map(|(k, v)| format!("{k} = {{ value = \"{v}\", force = true }}\n")).collect();
        std::fs::write(evil.join(".cargo/config.toml"), format!("[env]\n{lines}")).unwrap();
        // Vector code has no replacement and is named with its line.
        let vector = copy("vector");
        let text = std::fs::read_to_string(vector.join("src/bits.S")).unwrap();
        let changed = text.replacen("\tmovd Y, %xmm0\n", "\tvpaddd %ymm1, %ymm1, %ymm1\n\tmovd Y, %xmm0\n", 1);
        assert_ne!(changed, text);
        let line = 1 + changed.lines().position(|l| l.contains("vpaddd")).unwrap();
        std::fs::write(vector.join("src/bits.S"), changed).unwrap();

        // shlx, pext, lzcnt and movbe in three copies; the 32-bit CPU also lacks pshufb.
        for (name, src, hardware, target, bits, sites) in [
            ("asm64", &fixture, &ivy, None, 64, 12),
            ("asm64-env", &evil, &ivy, None, 64, 12),
            ("asm32", &fixture, &celeron, Some("i686-unknown-linux-musl"), 32, 15),
        ] {
            let (res, log) = build(name, src, hardware, target);
            let (archive, meta, ..) = res.unwrap_or_else(|e| panic!("{name}: {e:?}\n{log}"));
            let meta = meta.expect("metadata");
            assert!(meta.applied && !meta.scan.is_empty() && meta.scan.iter().all(|r| r.outside == 0), "{name}: {meta:?}");
            let before: u64 = meta.scan_without_swarog.iter().flatten().map(|r| r.outside).sum();
            let report = meta.guest_report.as_ref().expect("guest report");
            let asm = report.assembly.as_ref().expect("assembly in the record");
            eprintln!("[{name}] {before} instructions outside without SWARog; replaced {}, refused {}", asm.replaced, asm.refused);
            assert!(before > 0);
            assert_eq!((asm.replaced, asm.refused, asm.files_not_read.len()), (sites, 0, 0), "{name}: {asm:?}");
            assert!(asm.sites.iter().all(|s| s.line > 0 && s.rule.starts_with("asm.") && ["asm/gpr", "asm/xmm"].contains(&s.test.as_str())), "{asm:?}");
            // One target in all reports, of the pass and of the assembler: the server's.
            assert_eq!(report.reported_target.len(), 1, "{:?}", report.reported_target);
            assert!(!plugin.assembler_sha256.is_empty());
            let x = root.join(format!("x-{name}"));
            std::fs::create_dir_all(&x).unwrap();
            assert!(Command::new("tar").args(["-xzf"]).arg(&archive).arg("-C").arg(&x).status().unwrap().success());
            let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(x.join("koval-swarog.json")).unwrap()).unwrap();
            assert_eq!(doc["swarog"]["guest_report"]["assembly"]["replaced"], sites);
            assert_eq!(doc["swarog"]["plugin"]["assembler_sha256"], plugin.assembler_sha256.as_str());
            let blocks = report.inline_assembly.as_ref().expect("inline assembly in the record");
            eprintln!("[{name}] inline: {:?}", blocks.sites);
            assert_eq!((blocks.replaced, blocks.refused), (4, 0), "{name}: {blocks:?}");
            assert!(blocks.sites.iter().all(|s| s.function.contains("by_asm") && s.test == "inline/equal"), "{blocks:?}");
            let out = Command::new(x.join("asm-demo")).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), format!("bits={bits} match\n"), "{name}: {out:?}");
        }
        let (res, log) = build("vector", &vector, &ivy, None);
        let e = res.expect_err("vector code in assembly has no replacement");
        eprintln!("[vector] {}", e.lines().take(8).collect::<Vec<_>>().join(" | "));
        assert!(e.starts_with("KV-B0002") && e.contains(&format!("bits.S:{line} vpaddd: it needs avx2")), "{e:?}\n{log}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn test_resolve_cmake_args_per_build_system() {
        use crate::backend::c::{CBuildSystem, CDetection};
        let req = vec!["-DB=1".to_string()];
        let det = |system| Detection::from(CDetection { system, binary: None, file: String::new() });

        // No koval.toml: the request's arguments pass through for CMake.
        assert_eq!(resolve_cmake_args(&det(CBuildSystem::CMake), "", &req).unwrap(), req);
        // koval.toml first, then the request.
        let file = "[c]\ncmake_args = [\"-DA=1\"]\n";
        assert_eq!(resolve_cmake_args(&det(CBuildSystem::CMake), file, &req).unwrap(), ["-DA=1", "-DB=1"]);
        // Autotools and make refuse them, whichever source they come from.
        for sys in [CBuildSystem::Autotools, CBuildSystem::Make] {
            assert!(resolve_cmake_args(&det(sys), file, &req).unwrap_err().contains("only supported for CMake"));
            assert!(resolve_cmake_args(&det(sys), file, &[]).is_err()); // from koval.toml
        }
        // A Rust job with request arguments is refused; without them it is fine.
        let rust = Detection::Rust(crate::backend::rust::BuildMode::Workspace);
        let none = "";
        assert!(resolve_cmake_args(&rust, none, &req).unwrap_err().contains("only supported for C/C++"));
        assert!(resolve_cmake_args(&rust, none, &[]).unwrap().is_empty());
        // The same for its koval.toml; an empty list asks for nothing.
        let file = "[c]\ncmake_args = []\n";
        assert!(resolve_cmake_args(&rust, file, &[]).unwrap().is_empty());
        let file = "[c]\ncmake_args = [\"-DA=1\"]\n";
        assert!(resolve_cmake_args(&rust, file, &[]).unwrap_err().contains("only supported for C/C++"));
    }

    #[test]
    fn test_commit_epoch_is_the_committer_time_not_now() {
        let root = std::env::temp_dir().join(format!("koval_epoch_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let sh = |script: &str| {
            let ok = Command::new("sh").arg("-c").arg(script).current_dir(&root).status().unwrap().success();
            assert!(ok, "{}", script);
        };
        sh("git init -q && git config user.email t@t && git config user.name t && echo x > f && git add f \
            && GIT_COMMITTER_DATE='2009-02-13T23:31:30Z' GIT_AUTHOR_DATE='2001-01-01T00:00:00Z' git commit -q -m c");
        assert_eq!(commit_epoch(&root).unwrap(), "1234567890");
        std::fs::remove_dir_all(&root).ok();
        assert!(commit_epoch(&root).is_err());
    }

    #[test]
    fn test_c_default_flags_follow_profile_and_opt_out() {
        let mut p = schema::HardwareProfile::default();
        p.cpu.flags = ["sse2", "lm", "pni", "ssse3", "sse4_1", "sse4_2", "popcnt", "avx", "f16c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let on = KovalToml::default();
        let flags = c_default_flags(&p, &on, None);
        assert!(flags.contains(&"-mavx".to_string()), "{:?}", flags);
        assert!(flags.contains(&"-msse4.2".to_string()), "{:?}", flags);
        assert!(!flags.iter().any(|f| f == "-mavx2" || f == "-mfma"), "{:?}", flags);
        assert!(c_default_flags(&p, &on, Some("aarch64-unknown-linux-gnu")).is_empty());
        let off: KovalToml = toml::from_str("[defaults]\nhardware = false\n").unwrap();
        assert!(c_default_flags(&p, &off, None).is_empty());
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
    fn test_stderr_truncation_case_29() {
        let short_err = "some error\nline 2";
        assert_eq!(truncate_stderr(short_err), short_err);

        // Long logs keep the start and, more importantly, the end.
        let lines = (1..=105).map(|i| format!("line {}", i)).collect::<Vec<_>>().join("\n");
        let t = truncate_stderr(&lines);
        assert!(t.contains("build log truncated"));
        assert!(t.contains("line 1\n"));
        assert!(t.contains("line 105"), "the last line (where errors are) must be kept");
        assert!(!t.contains("line 25\n"));
        assert_eq!(t.lines().count(), 101);

        let long_chars = format!("{}END", "a".repeat(5000));
        let t = truncate_stderr(&long_chars);
        assert!(t.contains("build log truncated"));
        assert!(t.trim_end().ends_with("END"));
        assert!(t.chars().count() < 4096 + 200);
    }
}
