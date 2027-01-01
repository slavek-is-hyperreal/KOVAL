//! Everything a job decides before it builds: the fetched commit, the build
//! configuration, backend, flags, SWARog plan, guest image and cache key.
//!
//! Both the worker (`worker::run_job`) and `POST /plan` use these functions, so
//! a plan cannot drift from the build. `POST /plan` runs no code of the project.

use crate::said::{said, Said};
use crate::backend::{BuildBackend, Detection, Flags, Language};
use crate::db;
use crate::forge::{self, KovalToml};
use crate::queue::Job;
use crate::recipe::Files;
pub(crate) use crate::worker::c_default_flags;
use crate::worker::{
    commit_epoch, ext_link_plan, fetch_source, fetch_timeout_secs, read_project_file,
    resolve_cmake_args, sha256_file, swarog_plan, validate_git_ref, validate_project_url,
};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Why planning stopped. The worker records the message whatever the kind; the
/// plan endpoint uses the kind to choose the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// The project URL or git ref is not acceptable.
    Request(Said),
    /// The build would fail because of the project or the request.
    Project(Said),
    /// A problem of this server; the message may name host paths.
    Server(Said),
}

impl PlanError {
    pub fn message(&self) -> &Said {
        match self {
            PlanError::Request(m) | PlanError::Project(m) | PlanError::Server(m) => m,
        }
    }
}

use PlanError::{Project, Request, Server};

/// The fetched source and its `koval.toml`.
pub struct Checkout {
    pub resolved_sha: String,
    pub submodules: Vec<crate::submodules::SubmoduleInfo>,
    /// Committer time of the commit (`SOURCE_DATE_EPOCH`).
    pub source_date_epoch: String,
    /// The project's `koval.toml` and the recipe of the request.
    pub files: Files,
    pub config: KovalToml,
    /// The effective rule configuration, before `[cache] defines`.
    pub build_config: forge::BuildConfig,
}

/// Fetches the job's commit (and submodules) into `build_dir` and evaluates
/// `koval.toml`.
pub fn checkout(job: &Job, build_dir: &Path) -> Result<Checkout, PlanError> {
    validate_project_url(&job.project).map_err(Request)?;
    // Before any network access.
    validate_git_ref(&job.git_ref).map_err(Request)?;

    // The requested branch/tag/commit, resolved to a commit SHA.
    let resolved_sha = fetch_source(&job.project, &job.git_ref, build_dir).map_err(|e| {
        if e == crate::source::NOT_PUBLIC {
            Request(e)
        } else if e == crate::source::REDIRECTS || e.starts_with(crate::room::CODE_LIMIT) || e.starts_with("Failed to fetch git ref") || e.starts_with("Failed to checkout git ref") {
            Project(e)
        } else {
            Server(e)
        }
    })?;

    // Git submodules, only with `[source] submodules = true`: fetched here on
    // the host at the commits the parent pins, so the build VM needs no
    // network. Recorded in the job metadata and in the cache key.
    let project = read_project_file(&build_dir.join("koval.toml")).map_err(Project)?.unwrap_or_default();
    let files = Files::new(project, job.options.recipe.as_deref()).map_err(Project)?;
    let submodules = {
        let mut cfg = files.read("source", |raw| crate::submodules::parse_source_cfg(raw, crate::submodules::max_depth())).map_err(Project)?;
        // The request's choice wins over the files; the depth stays the file's.
        cfg.submodules = job.options.submodules.unwrap_or(cfg.submodules);
        crate::submodules::fetch_submodules(build_dir, &cfg, fetch_timeout_secs(), &crate::submodules::Opts::production())
            .map_err(|e| if e.starts_with(crate::room::CODE_SERVER) { Server(e) } else { Project(e) })?
    };

    // The commit's committer time, for reproducible timestamps in the build.
    // Deterministic per commit, so it is covered by the commit in the cache key.
    let source_date_epoch = commit_epoch(build_dir).map_err(Server)?;

    let config = files.rules_and_defaults().map_err(Project)?;
    let build_config = forge::effective_build_config(&job.hardware, &config, job.target.as_deref());
    Ok(Checkout { resolved_sha, submodules, source_date_epoch, files, config, build_config })
}

/// What [`plan`] needs besides the job.
pub struct Context<'a> {
    pub conn: &'a Arc<Mutex<Connection>>,
    pub build_dir: &'a Path,
    pub artifacts_dir: &'a Path,
    /// `false` (plan endpoint): without a VM, do not run `rustc`/`cargo` in a
    /// checkout that selects its own toolchain or cargo configuration; the
    /// cache key is then unknown.
    pub run_project_toolchain: bool,
}

/// The decisions of one job.
pub struct Plan {
    /// The target the job is built for: the job's own, or for C/C++ the one
    /// its profile needs (`ctarget::effective`).
    pub target: Option<String>,
    pub resolved_sha: String,
    pub submodules: Vec<crate::submodules::SubmoduleInfo>,
    /// `[[fetch]]`: named and checked, not fetched yet.
    pub fetch: Vec<schema::plan::FetchedSource>,
    pub source_date_epoch: String,
    pub files: Files,
    pub config: KovalToml,
    pub build_config: forge::BuildConfig,
    pub in_vm: bool,
    pub time_travel: Option<crate::timetravel::Policy>,
    pub cache_defines: bool,
    pub backend: &'static dyn BuildBackend,
    /// The id of the plugin that builds, or of the built-in language.
    pub language_id: String,
    /// The language as the plugin's manifest describes it, or the server itself.
    pub language: Language,
    pub detection: Detection,
    pub vm_cfg: crate::sandbox::Config,
    /// What the policy asked for; asked again before the result is kept.
    pub demands: crate::plugins::build::Demands,
    pub c_flags: crate::backend::c::CFlags,
    pub swarog: Option<crate::swarog::Plan>,
    /// Under `enable = "scan"`, whether the build image has SWARog (`None`: it
    /// could not be read). The plugin is not part of such a plan.
    pub scan_image: Option<bool>,
    pub ext_link: Option<crate::extlink::Plan>,
    pub cmake_args: Vec<String>,
    /// Effective `configure` and `make` arguments (C/C++ only).
    pub arguments: crate::options::Arguments,
    /// Rust flags including the PGO ones.
    pub rustflags: String,
    pub pgo_profile_sha256: Option<String>,
    pub pgo_merged: Option<PathBuf>,
    /// Guest image digests (VM) or host toolchain versions; `None` only when
    /// they would need running the project's own toolchain.
    pub tool_versions: Option<String>,
    /// `None` exactly when `tool_versions` is.
    pub cache_key: Option<String>,
    pub cacheable: bool,
}

/// Whether the language builds for the target and the kind of this job.
fn fits(language: &Language, job: &Job) -> Result<(), Said> {
    let target = job.target.as_deref().unwrap_or(crate::ctarget::X86_64);
    if !language.targets.iter().any(|t| t == target) {
        return Err(said!("the plugin of this language builds for {targets} only, not {target}", targets = language.targets.join(" and "), target));
    }
    let pgo = match Flags::of(language) {
        Flags::CFlags => "clang",
        Flags::RustFlags => "rustc",
    };
    if job.job_type.starts_with("pgo_") && language.pgo.as_deref() != Some(pgo) {
        return Err(said!("the plugin of this language has no profile-guided builds that this version of KOVAL knows"));
    }
    Ok(())
}

/// Whether the language has the options that were given, with so many entries.
fn takes(language: &Language, given: &[(&str, usize)]) -> Result<(), Said> {
    for (name, count) in given.iter().filter(|(_, n)| *n > 0) {
        match language.options.iter().flatten().find(|(k, _)| k.as_str() == *name) {
            None => return Err(said!("the plugin of this language has no option {name}", name)),
            Some((_, o)) if *count as u64 > o.max_items => return Err(said!("the plugin of this language takes at most {max_items} {name}, not {count}", max_items = o.max_items, name, count)),
            Some(_) => {}
        }
    }
    Ok(())
}

/// What is said of the root of the project, for another directory of it.
fn of_that_directory(e: &Said) -> Said {
    e.with(("project repository root", "that directory"), ("katalogu głównym repozytorium projektu", "tym katalogu"))
}

/// Decides how `checkout` would be built.
pub fn plan(
    job: &Job,
    checkout: Checkout,
    ctx: &Context,
    sandbox: impl FnOnce() -> Result<crate::sandbox::Config, String>,
) -> Result<Plan, PlanError> {
    let Checkout { resolved_sha, submodules, source_date_epoch, files, config, mut build_config } = checkout;
    let build_dir = ctx.build_dir;
    let submodules_cache = crate::submodules::cache_string(&submodules);

    // Where untrusted code runs. Misconfiguration fails the job; there is
    // never a fallback from the VM to a host build.
    let sandbox_cfg = sandbox().map_err(|e| Server(e.into()))?;
    let in_vm = sandbox_cfg.mode != crate::sandbox::Mode::HostUnsafeDev;

    // `[cache] defines = true`: cache sizes of the target as env for Rust builds
    // (C/C++ get -D flags below). Part of the env, so part of the cache key.
    let cache_defines = files.read("cache", crate::cachedefs::parse_enabled).map_err(Project)?;

    // Detect the project and determine build mode, in `source_dir` when the
    // request, the recipe or `koval.toml` (always the root's) names one.
    let source_dir = files.read("c", |raw| crate::options::source_dir(raw, &job.options)).map_err(Project)?;
    let project_dir = match &source_dir {
        Some(dir) => dir.in_checkout(build_dir).map_err(Project)?,
        None => build_dir.to_path_buf(),
    };
    // What each language builds with: an enabled plugin, whose manifest then
    // describes the language, or the server's own image. A language that is
    // stopped here stops only the projects that are written in it.
    let stop = |e| match e {
        crate::plugins::build::Stop::Say(m) => Project(m),
        crate::plugins::build::Stop::Failed(m) => Server(m),
    };
    // Before anything that the policy decides.
    let demands = crate::plugins::build::demands(&ctx.conn.lock().unwrap()).map_err(stop)?;
    let mut offers = match in_vm {
        true => crate::plugins::build::offers(ctx.conn, sandbox_cfg.plugins.as_ref(), sandbox_cfg.mem_mib).map_err(stop)?,
        false => crate::plugins::build::own_offers(),
    };
    // Whether the built-in C can have Meson is a matter of this server's blocks.
    if let Some(c) = offers.iter_mut().find(|o| o.id == "c") {
        crate::backend::c::with_blocks(&mut c.language, &sandbox_cfg.installed);
    }
    let of_dir = |e: Said| match &source_dir {
        Some(dir) => Project(said!("source_dir {path}: {why}", path = format!("{:?}", dir.path), why = of_that_directory(&e))),
        None => Project(e),
    };
    let asked: Vec<_> = offers.iter().map(|o| (o.id.as_str(), o.backend, &o.language)).collect();
    let (at, detect) = crate::backend::select_from(&asked, &project_dir, job.binary.as_deref(), job.package.as_deref()).map_err(of_dir)?;
    // Before what the language says of the project: it may not be ours to ask.
    if let Err(e) = &offers[at].plugin {
        return Err(stop(e.clone()));
    }
    let mut detection = detect().map_err(of_dir)?;
    let crate::plugins::build::Offer { id: language_id, backend, language, plugin } = offers.swap_remove(at);
    if let (Some(dir), None) = (&source_dir, detection.system()) {
        return Err(Project(said!("source_dir {path}: only supported for C/C++ projects, not for this project", path = format!("{:?}", dir.path))));
    }
    // Sources that the build would download. Only read here; a build fetches
    // them when the cache does not have the result.
    let fetch = files.read("fetch", crate::fetched::parse).map_err(Project)?;
    if !fetch.is_empty() && (detection.system().is_none() || !in_vm) {
        let why = if in_vm { said!("only for C and C++ projects (cargo's dependencies are fetched without it)") } else { said!("only for builds in the Firecracker sandbox") };
        return Err(Project(files.named("fetch", said!("{code}: koval.toml [[fetch]]: {why}", code = crate::fetched::CODE, why))));
    }
    if !job.options.binaries.is_empty() {
        detection.select_binaries(&job.options.binaries, job.package.as_deref());
    }
    // Each backend boots its own root filesystem; the cache key below must
    // name the same image, so both use this configuration.
    let plugin = plugin.map_err(stop)?;
    let mut vm_cfg = match plugin {
        Some(p) => sandbox_cfg.with_plugin(p),
        None => sandbox_cfg.for_backend(backend.id()).map_err(|e| Server(e.into()))?,
    };
    let stored = vm_cfg.plugin.as_ref().map(|p| p.stored());
    let sha384 = vm_cfg.plugin.as_ref().map(|p| p.sha384(ctx.conn)).transpose().map_err(stop)?;
    let image = match &stored {
        Some(path) => crate::sandbox::Image { path, of_plugin: sha384.as_deref(), passes: vm_cfg.passes() },
        None => (&vm_cfg.rootfs).into(),
    };
    // Tools that the image does not have. Meson comes by itself where the server's
    // own C, or the plugin in its place, builds; another language has its own.
    let meson = language_id == "c" && detection.system() == Some(crate::backend::c::CBuildSystem::Meson);
    let of_file = files.read("image", crate::blocks::of_file).map_err(Project)?;
    let wanted = crate::blocks::wanted(meson.then_some("meson.build"), (files.name("image"), &of_file), &job.options.blocks);
    if !wanted.is_empty() && !in_vm {
        return Err(Project(said!("blocks are only for builds in the Firecracker sandbox")));
    }
    vm_cfg.blocks = crate::blocks::choose(wanted, &sandbox_cfg.installed, image).map_err(Project)?;
    let cflags = Flags::of(&language) == Flags::CFlags;
    if cflags {
        build_config.env.retain(|k, _| !crate::backend::c::FLAG_VARIABLES.contains(&k.as_str()));
    }
    // From here on `job.target` is the effective target.
    let target = backend.target(job.target.as_deref(), &job.hardware);
    let effective = Job { target, ..job.clone() };
    let job: &Job = &effective;
    // Time-travel test (`[time_travel]`): validated here, before any VM
    // starts. It needs the VM (the guest clock is set, never the host's) and
    // a target the VM can execute. Instrumented PGO builds are not run.
    let time_travel = match files.read("time_travel", crate::timetravel::parse_policy) {
        Ok(Some(_)) if job.job_type == "pgo_instrument" => None,
        Ok(Some(p)) => {
            if !in_vm {
                return Err(Project(said!("{code}: [time_travel] runs only in the Firecracker sandbox, not with KOVAL_SANDBOX=host-unsafe-dev", code = crate::timetravel::CODE_FAILED)));
            }
            crate::timetravel::check_runnable(job.target.as_deref()).map_err(Project)?;
            Some(p)
        }
        Ok(None) => None,
        Err(e) => return Err(Project(e)),
    };
    let time_travel_cache = time_travel.as_ref().map(|p| p.cache_string()).unwrap_or_default();

    // `cache_values`: as `-D` flags under `cflags` (below), else in the env.
    let cache_values = cache_defines && language.cache_values.as_deref() == Some("defines");
    if cache_values && !cflags {
        for (k, v) in crate::cachedefs::rust_env(&job.hardware.cpu) {
            build_config.env.insert(k, v);
        }
    }
    backend.check_environment(job.target.as_deref(), in_vm).map_err(Project)?;
    // The server's own Rust has always left that to cargo.
    if cflags || vm_cfg.entry.is_some() {
        fits(&language, job).map_err(Project)?;
    }
    // C/C++ flags from the koval.toml rules (the Rust flags above stay as they were).
    // Default hardware rules first (the same CPU features as for Rust), then
    // the project's own rules. TODO: move cflags/ldflags into forge.
    let mut c_flags = crate::backend::c::CFlags::default();
    let mut c_flags_rules = String::new();
    let of_image = |e: Said| {
        // Messages of the project's policy start with its file or a KV code;
        // the others come from reading the build image.
        if e.starts_with(crate::plugins::build::CODE) {
            // Its files are not those that were authorized: off, as at a build.
            if let Some(Err(e)) = vm_cfg.plugin.as_ref().map(|p| p.spoiled(ctx.conn)) {
                return stop(e);
            }
        }
        if e.starts_with("KV-") || e.starts_with("koval.toml") || e.starts_with("recipe") || e.starts_with("swarog.allow") {
            Project(e)
        } else {
            Server(e)
        }
    };
    let mut passing = match in_vm {
        true => crate::plugins::build::passing(ctx.conn, sandbox_cfg.plugins.as_ref(), &language_id, &language).map_err(stop)?,
        false => crate::plugins::build::Passing::Image,
    };
    if let crate::plugins::build::Passing::Plugin(p) = &passing {
        passing = match crate::swarog::image_compiler(image, p.folder.trim_start_matches("llvm-")) {
            Ok(has) => passing.for_compiler(has),
            // Its image is not the authorized one: nothing is built in it.
            Err(e) if e.starts_with(crate::plugins::build::CODE) => return Err(of_image(e)),
            Err(e) => {
                tracing::warn!("The compiler of the build image, for the plugin swarog: {}", &*e);
                crate::plugins::build::Passing::Stopped(said!("the server cannot read which compiler its build image has, and the plugin swarog is made for one compiler"))
            }
        };
    }
    let swarog = swarog_plan(files.project(), job, &build_config.env, &language, in_vm, image, &passing).map_err(of_image)?;
    if let crate::plugins::build::Passing::Plugin(p) = passing {
        // Only a job that can have a build with SWARog uses it.
        if swarog.as_ref().is_some_and(|s| s.plugin.is_some() && s.can_apply().is_ok()) {
            vm_cfg.pass = Some(crate::sandbox::Pass { disk: crate::sandbox::PassDisk::Plugin(Box::new(p.disk)), folder: p.folder });
        }
    }
    // What reads the finished files. Without a VM only the server's own scan could.
    let scans = match &swarog {
        _ if !in_vm => Err("KOVAL_SANDBOX=host-unsafe-dev".into()),
        Some(p) if p.policy.enable == crate::swarog::Enable::Off => Err(p.not_scanned().unwrap_or_default()),
        p => Ok(p.as_ref().is_some_and(|p| p.scan)),
    };
    vm_cfg.scanning = crate::plugins::build::scanning(ctx.conn, sandbox_cfg.plugins.as_ref(), sandbox_cfg.mem_mib, scans).map_err(stop)?;
    if vm_cfg.scanning.every_file && !in_vm {
        return Err(Project(said!("{code}: the policy of this server requires that every executable file is scanned, which only builds in the Firecracker sandbox are", code = crate::plugins::build::CODE)));
    }
    // SWARog Ext link rules (`[swarog_ext] link`): never on by default.
    let ext_link = files.read("swarog_ext", |raw| ext_link_plan(raw, backend, job.target.as_deref(), in_vm)).map_err(Project)?;
    let ext_link_cache = ext_link.as_ref().map(|p| p.cache_string()).unwrap_or_default();
    if cflags {
        c_flags = files.read("rules", |raw| crate::backend::c::rule_flags(&job.hardware, &config, raw)).map_err(Project)?;
        let defaults = c_default_flags(&job.hardware, &config, job.target.as_deref());
        c_flags.cflags.splice(0..0, defaults);
        if cache_values {
            let pgo = job.job_type.starts_with("pgo_");
            crate::cachedefs::apply_c(&job.hardware.cpu, &build_config.env, pgo, &mut c_flags.cflags);
        }
        match detection.system() {
            Some(crate::backend::c::CBuildSystem::Meson) => c_flags.fp_guard(),
            _ => c_flags.finalize(),
        }
        let suffix = backend.flags_key_suffix(job.target.as_deref(), &job.hardware, vm_cfg.entry.is_none()).map_err(Project)?;
        c_flags_rules = format!("{}{suffix}", c_flags.cache_string());
    }

    // Extra CMake arguments: koval.toml `[c] cmake_args`, then the request's.
    // Refused host-side, before any VM starts, when the project is not built
    // with CMake (Rust, autotools, make).
    let cmake_args = files.read("c", |raw| resolve_cmake_args(&detection, raw, job.cmake_args.as_deref().unwrap_or_default())).map_err(Project)?;

    // `configure` and `make` arguments: koval.toml `[c]`, then the request's.
    let arguments = files.read("c", |raw| crate::options::arguments(detection.system(), raw, &job.options)).map_err(Project)?;
    if cflags {
        takes(&language, &[("cmake_args", cmake_args.len()), ("configure_args", arguments.configure.len()), ("make_args", arguments.make.len()), ("meson_args", arguments.meson.len())]).map_err(Project)?;
    }
    // Only what changes the build and is not in another field of the key.
    let mut options_cache = if arguments.configure.is_empty() && arguments.make.is_empty() && arguments.meson.is_empty() && job.options.binaries.is_empty() && source_dir.is_none() && fetch.is_empty() {
        String::new()
    } else {
        let mut changes = serde_json::json!({ "configure": arguments.configure, "make": arguments.make, "binaries": job.options.binaries });
        if !arguments.meson.is_empty() {
            changes["meson"] = serde_json::json!(arguments.meson);
        }
        if let Some(dir) = &source_dir {
            changes["source_dir"] = serde_json::json!(dir.path);
        }
        // With the address, so that a statement never names one that nobody asked.
        if !fetch.is_empty() {
            changes["fetch"] = serde_json::json!(fetch);
        }
        changes.to_string()
    };
    if job.package.is_some() {
        options_cache.push_str(backend.package_key_suffix());
    }

    // Compiler flags of PGO jobs.
    let mut rustflags = build_config.rustflags.clone();
    let mut pgo_profile_sha256: Option<String> = None;
    let mut pgo_merged: Option<PathBuf> = None;
    let clang_pgo = language.pgo.as_deref() == Some("clang");
    if job.job_type == "pgo_instrument" {
        if clang_pgo {
            c_flags.append(&crate::backend::c::pgo_instrument_flags(&ctx.artifacts_dir.join("pgo").join(&job.id)));
        } else {
            let inst_flags = crate::pgo::instrument_flags(&job.id, ctx.artifacts_dir);
            if !rustflags.is_empty() {
                rustflags.push(' ');
            }
            rustflags.push_str(&inst_flags.join(" "));
        }
    } else if job.job_type == "pgo_optimize" {
        let pgo_source_id = match &job.pgo_source_job_id {
            Some(id) => id,
            None => return Err(Project(said!("PGO optimize job missing source instrumentation job ID"))),
        };

        let profile = {
            let conn = ctx.conn.lock().unwrap();
            db::get_pgo_profile(&conn, pgo_source_id)
        };

        let profile = match profile {
            Ok(Some(p)) => p,
            Ok(None) => return Err(Project(said!("No PGO profile record found for source job ID: {pgo_source_id}", pgo_source_id))),
            Err(e) => return Err(Server(said!("Database error querying PGO profile: {why}", why = e))),
        };

        let merged_path_str = match &profile.merged_path {
            Some(path) => path,
            None => return Err(Project(said!("PGO source job {pgo_source_id} profile data has not been merged", pgo_source_id))),
        };

        let merged_path = PathBuf::from(merged_path_str);
        pgo_merged = Some(merged_path.clone());
        if !merged_path.exists() {
            return Err(Server(said!("Merged profile data at {merged_path} does not exist", merged_path = merged_path.display())));
        }

        pgo_profile_sha256 = Some(sha256_file(&merged_path).map_err(|e| Server(said!("Failed to hash merged PGO profile: {why}", why = e)))?);

        if clang_pgo {
            c_flags.append(&crate::backend::c::pgo_optimize_flags(&merged_path));
        } else {
            let opt_flags = crate::pgo::optimize_flags(&merged_path);
            if !rustflags.is_empty() {
                rustflags.push(' ');
            }
            rustflags.push_str(&opt_flags.join(" "));
        }
    }

    // The cache key: the resolved commit and the effective build
    // configuration (not mutable request fields).
    // In the VM the toolchain is part of the guest image: identify it by the
    // image digests, never by running rustc inside the untrusted checkout.
    let tool_versions = if in_vm {
        Some(crate::sandbox::image_identity(&vm_cfg).map_err(|e| Server(e.into()))?)
    } else if ctx.run_project_toolchain || !selects_toolchain(build_dir) {
        Some(backend.tool_versions(build_dir))
    } else {
        None
    };
    let swarog_cache = swarog.as_ref().map(|p| p.cache_string()).unwrap_or_default() + &vm_cfg.scanning.cache_string();
    let builder = crate::buildid::identity(&vm_cfg, in_vm, language.fetch != "cargo").map_err(|e| Server(e.into()))?;
    let cache_key = tool_versions.as_ref().map(|tool_versions| {
        let input = crate::cache::CacheKeyInput {
            backend: &language_id,
            tool_versions,
            job_type: &job.job_type,
            pgo_profile_sha256: pgo_profile_sha256.as_deref(),
            project: &job.project,
            resolved_commit: &resolved_sha,
            rustflags: if cflags { &c_flags_rules } else { &build_config.rustflags },
            swarog: swarog_cache.as_str(),
            features: build_config.features.iter().map(|s| s.as_str()).collect(),
            env: build_config.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect(),
            hardware: crate::cache::normalize_hardware(&job.hardware),
            target: job.target.as_deref(),
            binary: job.binary.as_deref(),
            package: job.package.as_deref(),
            cmake_args: cmake_args.iter().map(|s| s.as_str()).collect(),
            submodules: submodules_cache.as_str(),
            time_travel: time_travel_cache.as_str(),
            swarog_ext: ext_link_cache.as_str(),
            options: options_cache.as_str(),
        };
        #[cfg(test)]
        crate::plan_tests::capture::key(&builder, &input);
        crate::cache::cache_key_for(&builder, &input)
    });
    let cacheable = crate::cache::is_cacheable_job_type(&job.job_type);

    let scan_image = swarog
        .as_ref()
        .filter(|p| p.policy.enable == crate::swarog::Enable::Scan)
        .and_then(|p| p.has_swarog(image).ok());
    Ok(Plan {
        target: job.target.clone(),
        resolved_sha,
        submodules,
        fetch,
        source_date_epoch,
        files,
        config,
        build_config,
        in_vm,
        time_travel,
        cache_defines,
        backend,
        language_id,
        language,
        detection,
        vm_cfg,
        demands,
        c_flags,
        swarog,
        scan_image,
        ext_link,
        cmake_args,
        arguments,
        rustflags,
        pgo_profile_sha256,
        pgo_merged,
        tool_versions,
        cache_key,
        cacheable,
    })
}

/// Whether the checkout chooses the toolchain (`rust-toolchain`) or configures
/// cargo (`.cargo/config`), so that `rustc -vV` there may run a program of the
/// project. A symlink counts too.
fn selects_toolchain(build_dir: &Path) -> bool {
    ["rust-toolchain", "rust-toolchain.toml", ".cargo/config", ".cargo/config.toml", ".cargo"]
        .iter()
        .any(|f| std::fs::symlink_metadata(build_dir.join(f)).is_ok_and(|m| !m.is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Polish of these sentences holds the words that are replaced.
    #[test]
    fn what_is_said_of_the_root_is_said_of_a_directory_in_both_languages() {
        let empty = std::env::temp_dir().join(format!("koval_nothing_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&empty).unwrap();
        let offers = crate::plugins::build::own_offers();
        let asked: Vec<_> = offers.iter().map(|o| (o.id.as_str(), o.backend, &o.language)).collect();
        let nothing = crate::backend::select_from(&asked, &empty, None, None).err().unwrap();
        std::fs::remove_dir_all(&empty).unwrap();
        for e in [nothing, said!("{file} not found in project repository root", file = "x"), said!("Cargo.toml not found in project repository root")] {
            let line = of_that_directory(&e).line().unwrap();
            assert!(line.en.contains("that directory") && line.pl.contains("w tym katalogu") && !line.pl.contains("repozytorium"), "{line:?}");
        }
    }
}
