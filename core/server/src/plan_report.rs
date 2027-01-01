//! Describes a [`planning::Plan`] for `POST /plan`: where every flag comes
//! from, what SWARog would do and what is only known after a build.

use crate::backend::Flags as FlagKind;
use crate::cache::is_cacheable_job_type;
use crate::forge::ForgeRule;
use crate::queue::Job;
use crate::swarog::{Enable, PassOrigin};
use crate::{forge, planning};
use std::path::Path;
use schema::plan::{BuildPlan, PlanCache, PlanBlock, PlanFlag, PlanImage, PlanPlugin, PlanSubmodule, PlanSwarog, PlanTimeTravel, PLAN_SCHEMA};

/// What the build cache holds for the plan's key, as seen by the caller.
pub fn cache_answer(job_type: &str, key: Option<&str>, stored: bool) -> PlanCache {
    let (status, reason) = if !is_cacheable_job_type(job_type) {
        ("not_cacheable", "instrumented PGO builds are never stored or served from the cache")
    } else if key.is_none() {
        ("unknown", "the checkout selects its own toolchain or cargo configuration; without a VM a plan does not run it")
    } else if stored {
        ("hit", "your cache holds an artifact for this key; the job verifies its digest before serving it")
    } else {
        ("miss", "your cache holds no artifact for this key")
    };
    PlanCache { status: status.to_string(), key: key.map(str::to_string), reason: reason.to_string() }
}

/// The conditions of a rule, for a person: `cpu_flags=["avx"], min_cores=4`.
fn conditions(rule: &ForgeRule) -> String {
    let value = serde_json::to_value(rule).unwrap_or_default();
    let list: Vec<String> = value
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| !v.is_null() && !["rustflags", "env", "features"].contains(&k.as_str()))
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if list.is_empty() {
        "no conditions".to_string()
    } else {
        list.join(", ")
    }
}

fn rule_source(plan: &planning::Plan, i: usize) -> String {
    format!("{} [[rules]] #{} ({})", plan.files.name("rules"), i + 1, conditions(&plan.config.rules[i]))
}

const DEFAULTS_SOURCE: &str = "default hardware rules (CPU features of the profile; [defaults] hardware = false turns them off)";
const PGO_VALUE: &str = "profile generation flags (the directory is chosen per job)";
const PGO_SOURCE: &str = "pgo_phase = instrument";
const OPT_SOURCE: &str = "no optimisation level was chosen, and CFLAGS replace the build system's own default";
const FP_SOURCE: &str = "determinism guard: the target has FMA and the project did not choose -ffp-contract";

struct Flags(Vec<PlanFlag>);

impl Flags {
    fn add(&mut self, kind: &str, value: impl Into<String>, source: impl Into<String>) {
        self.0.push(PlanFlag { kind: kind.to_string(), value: value.into(), source: source.into() });
    }
}

/// Every flag, feature, environment variable and CMake argument of the plan.
/// The `rustflags` entries joined, and the `cflags` / `cxxflags` / `ldflags`
/// entries in order, are exactly what the job passes on (tested).
/// Origin of the flags of `ctarget::CTarget::wrapper_flags`.
const WRAPPER_SOURCE: &str = "32-bit x86 target: in front of the other flags in every compiler call";

fn flags(job: &Job, plan: &planning::Plan) -> Result<Vec<PlanFlag>, String> {
    let config = &plan.config;
    // Nobody wrote more than one file: then the bare name of the table will do.
    let table = |name: &str, what: &str| if plan.files.name(name) == "recipe" { format!("recipe {what}") } else { what.to_string() };
    let matching: Vec<usize> = (0..config.rules.len()).filter(|&i| forge::rule_matches(&config.rules[i], &job.hardware)).collect();
    let target = job.target.as_deref();
    let mut out = Flags(Vec::new());

    if FlagKind::of(&plan.language) == FlagKind::CFlags {
        let mut defaults = planning::c_default_flags(&job.hardware, config, target);
        let mut taken = [0usize; 3];
        for f in defaults.drain(..) {
            taken[0] += 1;
            out.add("cflags", f, DEFAULTS_SOURCE);
        }
        for (i, f) in crate::backend::c::rule_flags_by_rule(&job.hardware, config, plan.files.text("rules"))? {
            for (n, (kind, list)) in [("cflags", f.cflags), ("cxxflags", f.cxxflags), ("ldflags", f.ldflags)].into_iter().enumerate() {
                for v in list {
                    taken[n] += 1;
                    out.add(kind, v, rule_source(plan, i));
                }
            }
        }
        if plan.cache_defines {
            let mut defines = Vec::new();
            crate::cachedefs::apply_c(&job.hardware.cpu, &plan.build_config.env, job.job_type.starts_with("pgo_"), &mut defines);
            for v in defines {
                taken[0] += 1;
                out.add("cflags", v, table("cache", "[cache] defines = true"));
            }
        }
        // What `finalize` and the PGO step appended after those.
        let c = &plan.c_flags;
        for (n, (kind, list)) in [("cflags", &c.cflags), ("cxxflags", &c.cxxflags), ("ldflags", &c.ldflags)].into_iter().enumerate() {
            for v in list.iter().skip(taken[n]) {
                if v.starts_with("-fprofile-instr-generate=") {
                    out.add(kind, PGO_VALUE, PGO_SOURCE);
                } else if v == crate::backend::c::DEFAULT_OPT {
                    out.add(kind, v.clone(), OPT_SOURCE);
                } else {
                    out.add(kind, v.clone(), FP_SOURCE);
                }
            }
        }
        // Added by the guest step of a build that certainly uses SWARog.
        if plan.swarog.as_ref().is_some_and(|p| p.first_with_swarog) && crate::backend::c::swarog_needs_fp_guard(c) {
            out.add("cflags", "-ffp-contract=off", "SWARog build: results must not depend on the target's FMA");
        }
        if let Some(x) = &plan.ext_link {
            let (cflags, ldflags) = x.build_flags();
            let source = &table("swarog_ext", "[swarog_ext] link rules");
            cflags.into_iter().for_each(|v| out.add("cflags", v, source));
            ldflags.into_iter().for_each(|v| out.add("ldflags", v, source));
        }
        // The compiler wrappers of a 32-bit build put these in front of all of the above.
        for v in plan.backend.wrapper_flags(target, &job.hardware)? {
            out.add("cflags", v, WRAPPER_SOURCE);
        }
    } else {
        if config.defaults.hardware {
            let defaults = crate::hwdefaults::default_rustflags(&job.hardware, target);
            if !defaults.is_empty() {
                out.add("rustflags", defaults.join(" "), DEFAULTS_SOURCE);
            }
        }
        for &i in &matching {
            if let Some(f) = config.rules[i].rustflags.as_ref().filter(|f| !f.is_empty()) {
                out.add("rustflags", f.join(" "), rule_source(plan, i));
            }
        }
        if plan.rustflags != plan.build_config.rustflags {
            out.add("rustflags", PGO_VALUE, PGO_SOURCE);
        }
        for feature in &plan.build_config.features {
            if let Some(&i) = matching.iter().find(|&&i| config.rules[i].features.iter().flatten().any(|f| f == feature)) {
                out.add("feature", feature.clone(), rule_source(plan, i));
            }
        }
    }

    let cache_env: Vec<String> = if plan.cache_defines && FlagKind::of(&plan.language) != FlagKind::CFlags {
        crate::cachedefs::rust_env(&job.hardware.cpu).into_iter().map(|(k, _)| k).collect()
    } else {
        Vec::new()
    };
    let mut env: Vec<(&String, &String)> = plan.build_config.env.iter().collect();
    env.sort();
    for (k, v) in env {
        let source = if cache_env.contains(k) {
            table("cache", "[cache] defines = true")
        } else {
            // A later rule overrides an earlier one.
            let rule = matching.iter().rev().find(|&&i| config.rules[i].env.as_ref().is_some_and(|e| e.contains_key(k)));
            rule.map(|&i| rule_source(plan, i)).unwrap_or_default()
        };
        out.add("env", format!("{k}={v}"), source);
    }

    let a = &plan.arguments;
    let c = plan.files.name("c");
    for (kind, list, from_toml) in [("configure_arg", &a.configure, a.configure_from_toml), ("make_arg", &a.make, a.make_from_toml), ("meson_arg", &a.meson, a.meson_from_toml)] {
        for (n, v) in list.iter().enumerate() {
            let source = if n < from_toml { format!("{c} [c] {kind}s") } else { format!("build request ({kind}s)") };
            out.add(kind, v.clone(), source);
        }
    }
    if let Some(dir) = &a.source_dir {
        let source = if dir.from_toml { format!("{c} [c] source_dir") } else { "build request (source_dir)".to_string() };
        out.add("source_dir", dir.path.clone(), source);
    }
    for b in &job.options.binaries {
        out.add("binary", b.clone(), "build request (binaries)");
    }
    if let Some(s) = job.options.submodules {
        out.add("request", format!("submodules={s}"), format!("build request (overrides {} [source])", plan.files.name("source")));
    }
    if let Some(s) = &job.options.swarog {
        out.add("request", format!("swarog={}", serde_json::json!(s)), format!("build request (overrides {} [swarog])", plan.files.name("swarog")));
    }
    if plan.swarog.as_ref().is_some_and(|p| p.policy.x87 == crate::swarog::X87::Exact) {
        out.add("env", "SWAROG_X87=exact", format!("{} [swarog] x87", plan.files.name("swarog")));
    }

    // The file's arguments come first, the request's last.
    let from_request = job.cmake_args.as_ref().map_or(0, Vec::len);
    let from_toml = plan.cmake_args.len().saturating_sub(from_request);
    for (n, a) in plan.cmake_args.iter().enumerate() {
        let source = if n < from_toml { format!("{c} [c] cmake_args") } else { "build request (cmake_args)".to_string() };
        out.add("cmake_arg", a.clone(), source);
    }
    Ok(out.0)
}

fn swarog_section(swarog: Option<&crate::swarog::Plan>, job_type: &str, scan_image: Option<bool>) -> PlanSwarog {
    let mut s = PlanSwarog { applied: "no".to_string(), isa_scan: "not_run".to_string(), mode: "off".to_string(), ..Default::default() };
    let Some(p) = swarog else {
        s.reason = "builds without the VM sandbox have no SWARog plugin and are not scanned".to_string();
        return s;
    };
    s.mode = match p.policy.enable {
        Enable::Off => "off",
        Enable::Scan => "scan",
        Enable::Auto => "auto",
        Enable::On => "on",
    }
    .to_string();
    s.target_features = p.features.clone();
    s.allow = p.policy.allow.clone();
    s.plugin = p.plugin.as_ref().map(|x| format!("{} ({}, LLVM {})", x.swarog_version, x.commit, x.llvm_version));
    if p.scan {
        s.isa_scan = "after_build".to_string();
    }
    let (applied, reason) = if let Some(why) = p.not_scanned() {
        ("no", why.to_string())
    } else if p.first_with_swarog {
        ("yes", "[swarog] enable = true".to_string())
    } else if p.policy.enable == Enable::Scan {
        // `auto` never rebuilds a PGO job.
        let how = if job_type == "standard" { "[swarog] enable = \"auto\" in koval.toml or --swarog auto" } else { "[swarog] enable = true in koval.toml" };
        let can = match scan_image {
            _ if matches!(p.origin, PassOrigin::Stopped(_)) => p.can_apply().err().unwrap_or_default().into(),
            Some(true) => format!("{how} switches SWARog on"),
            Some(false) => "this server has no SWARog for this build".to_string(),
            None => "whether the build image has SWARog could not be read".to_string(),
        };
        ("no", format!("enable = \"scan\": the binaries are only scanned; {can}"))
    } else if let Err(e) = p.can_apply() {
        ("no", format!("enable = \"auto\" cannot rebuild with SWARog here: {}", &*e))
    } else if job_type != "standard" {
        ("no", "PGO jobs are not rebuilt with SWARog under enable = \"auto\"".to_string())
    } else {
        ("unknown", "enable = \"auto\": rebuilt with SWARog only if the ISA scan of the plain build finds instructions the target lacks".to_string())
    };
    s.applied = applied.to_string();
    s.reason = if p.policy.x87 == crate::swarog::X87::Exact {
        format!("{reason}; x87 = exact (float rounded after each operation; double not yet exact)")
    } else {
        reason
    };
    s
}

fn warnings(job: &Job, plan: &planning::Plan) -> Vec<String> {
    let mut w = Vec::new();
    let config = &plan.config;
    if job.hardware.cpu.flags.is_empty() {
        w.push("the hardware profile names no CPU features: the build gets no CPU-specific flags".to_string());
    } else if config.defaults.hardware
        // A 32-bit CPU with nothing above SSE2 is an ordinary C/C++ target.
        && !plan.backend.plain_target(job.target.as_deref())
        && crate::hwdefaults::cpu_features(&job.hardware, job.target.as_deref()).is_empty()
    {
        w.push("the default hardware rules add nothing: the profile's CPU does not fit the target architecture or names no known feature".to_string());
    }
    let matching: Vec<usize> = (0..config.rules.len()).filter(|&i| forge::rule_matches(&config.rules[i], &job.hardware)).collect();
    let file = plan.files.name("rules");
    for table in plan.files.replaced() {
        w.push(format!("the recipe's [{table}] replaces the project's [{table}] whole: nothing of that table in koval.toml is used"));
    }
    if !config.rules.is_empty() && matching.is_empty() {
        w.push(format!("none of the {} {file} [[rules]] matches this hardware profile", config.rules.len()));
    }
    for &i in &matching {
        let rule = &config.rules[i];
        let mut blocked: Vec<&str> = rule.env.iter().flatten().map(|(k, _)| k.as_str()).filter(|k| forge::is_blocked_env(k)).collect();
        if FlagKind::of(&plan.language) == FlagKind::CFlags {
            for name in crate::backend::c::FLAG_VARIABLES.iter().filter(|n| rule.env.iter().flatten().any(|(k, _)| k == *n)) {
                w.push(format!("{file} [[rules]] #{}: {name} in env will not be set: use cflags, cxxflags or ldflags of the rule", i + 1));
            }
        }
        blocked.sort_unstable();
        for name in blocked {
            w.push(format!("{file} [[rules]] #{}: the environment variable {name} is blocked and will not be set", i + 1));
        }
        if FlagKind::of(&plan.language) == FlagKind::CFlags && (rule.rustflags.is_some() || rule.features.is_some()) {
            w.push(format!("{file} [[rules]] #{}: rustflags and features do nothing in a C/C++ build", i + 1));
        }
    }
    if plan.swarog.as_ref().is_some_and(|p| !p.policy.exceptions.is_empty()) {
        w.push("[[swarog.exception]] is deprecated and will be removed in a later release: code proven to run only after a CPUID test is accepted without it".to_string());
    }
    w
}

/// What becomes of compiler flags in the project's own cargo configuration:
/// cargo takes `RUSTFLAGS` or them, never both (The Cargo Book, "Configuration",
/// `build.rustflags`). The commit is in the cache key, so they are too.
fn cargo_flags(plan: &planning::Plan, build_dir: &Path) -> Option<String> {
    if FlagKind::of(&plan.language) != FlagKind::RustFlags {
        return None;
    }
    // A folder of the checkout, not a link to somewhere else.
    if !std::fs::symlink_metadata(build_dir.join(".cargo")).is_ok_and(|m| m.is_dir()) {
        return None;
    }
    let file = [".cargo/config", ".cargo/config.toml"].into_iter().find(|f| {
        let read = crate::worker::read_project_file(&build_dir.join(f)).ok().flatten();
        let Some(config) = read.and_then(|t| toml::from_str::<toml::Table>(&t).ok()) else { return false };
        let has = |t: Option<&toml::Value>| t.is_some_and(|t| t.get("rustflags").is_some());
        has(config.get("build")) || config.get("target").and_then(|t| t.as_table()).is_some_and(|t| t.values().any(|t| has(Some(t))))
    })?;
    Some(if plan.rustflags.is_empty() {
        format!("this build gets no compiler flags from KOVAL, so cargo uses the rustflags of the project's {file}")
    } else {
        format!("the rustflags in the project's {file} have no effect: cargo uses the flags of KOVAL instead. Put them into [[rules]] of koval.toml")
    })
}

/// Failures of the build that the checkout already shows, by the checks the
/// worker runs after planning: the dependency fetch's lockfile policy (Rust)
/// and the flag syntax of the guest environment (C/C++). A cache hit reaches
/// neither.
fn certain_failures(plan: &planning::Plan, build_dir: &Path) -> Vec<String> {
    let found = if !plan.in_vm {
        None
    } else if FlagKind::of(&plan.language) == FlagKind::CFlags {
        // Without the PGO flags: their paths are the server's.
        let mut flags = plan.c_flags.clone();
        for list in [&mut flags.cflags, &mut flags.ldflags] {
            list.retain(|f| !f.starts_with("-fprofile-instr-generate="));
        }
        flags.env_pairs().err()
    } else {
        crate::fetch::check_lockfile(build_dir).err()
    };
    found.map(|e| format!("the build would fail: {}", &*e)).into_iter().collect()
}

/// The answer of the plan endpoint for the checkout in `build_dir`.
pub fn describe(
    job: &Job,
    plan: &planning::Plan,
    build_dir: &Path,
    cache: PlanCache,
) -> Result<BuildPlan, String> {
    let mut all_warnings = if cache.status == "hit" { Vec::new() } else { certain_failures(plan, build_dir) };
    all_warnings.extend(warnings(job, plan));
    all_warnings.extend(cargo_flags(plan, build_dir));
    let build_system = plan.backend.build_system(&plan.detection);
    let image = plan.in_vm.then(|| plan.tool_versions.as_deref().and_then(crate::provenance::image_digests)).flatten().map(|d| {
        let digest = |name: &str| d.iter().find(|(n, _)| n == name).and_then(|(_, set)| set.get("sha256")).cloned().unwrap_or_default();
        PlanImage { kernel: digest("kernel"), rootfs: digest("rootfs") }
    });
    let pass = plan.vm_cfg.pass.as_ref().and_then(|p| p.plugin());
    let plugins = [plan.vm_cfg.plugin.as_ref(), plan.vm_cfg.scanning.by.as_ref(), pass].into_iter().flatten().map(|p| PlanPlugin { id: p.id.clone(), version: p.version.clone(), digest: p.digest.clone() }).collect();
    Ok(BuildPlan {
        schema: PLAN_SCHEMA,
        kind: "build_plan".to_string(),
        project: job.project.clone(),
        git_ref: job.git_ref.clone(),
        commit: plan.resolved_sha.clone(),
        submodules: plan
            .submodules
            .iter()
            .map(|s| PlanSubmodule { path: s.path.clone(), url: s.url.clone(), commit: s.commit.clone() })
            .collect(),
        fetch: plan.fetch.clone(),
        backend: plan.language_id.clone(),
        build_system,
        job_type: job.job_type.clone(),
        target: job.target.clone(),
        sandbox: if plan.in_vm { "firecracker" } else { "host-unsafe-dev" }.to_string(),
        image,
        blocks: plan.vm_cfg.blocks.iter().map(|b| PlanBlock { name: b.name.clone(), sha256: b.sha256.clone(), source: b.source.clone() }).collect(),
        plugins,
        toolchain: if plan.in_vm { None } else { plan.tool_versions.clone() },
        source_date_epoch: plan.source_date_epoch.clone(),
        flags: flags(job, plan)?,
        settings: plan.files.settings(job, crate::swarog::enable_of(&plan.language.pass_default))?,
        recipe: crate::recipe::used(&job.options),
        cache_defines: plan.cache_defines,
        swarog: swarog_section(plan.swarog.as_ref(), &job.job_type, plan.scan_image),
        link_rules: plan.ext_link.as_ref().map(|x| x.policy.link.clone()).unwrap_or_default(),
        time_travel: plan.time_travel.as_ref().map(|t| PlanTimeTravel {
            run: t.run.clone(),
            at: t.at.iter().map(|i| i.at.clone()).collect(),
            on_failure: match t.on_failure {
                crate::timetravel::OnFailure::Error => "error",
                crate::timetravel::OnFailure::Warn => "warn",
            }
            .to_string(),
            timeout_secs: t.timeout_secs,
        }),
        cache,
        warnings: all_warnings,
        guard: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarog::{Plan, PluginIdentity, Policy};

    /// What only a build can tell is `unknown`; everything else is decided.
    #[test]
    fn swarog_applied_is_unknown_only_for_an_auto_rebuild_that_can_happen() {
        let plugin = PluginIdentity {
            swarog_version: "t".into(), commit: "t".into(), llvm_version: "19".into(), plugin_path: "/p".into(),
            plugin_sha256: "00".into(), wrapper_sha256: String::new(), assembler_sha256: String::new(), smoke_test: String::new(),
        };
        let base = Plan {
            target_cpu: "x86-64",
            compilers: (crate::swarog::GUEST_CC, crate::swarog::GUEST_CXX),
            origin: Default::default(),
            policy: Policy { enable: Enable::Auto, ..Default::default() },
            scan: true,
            unscannable: None,
            first_with_swarog: false,
            features: vec!["+sse2".into()],
            compiler_overridden: None,
            plugin: Some(plugin),
        };
        let with = |enable: Enable, change: &dyn Fn(&mut Plan)| {
            let mut p = base.clone();
            p.policy.enable = enable;
            p.first_with_swarog = enable == Enable::On;
            p.scan = enable != Enable::Off;
            change(&mut p);
            p
        };
        let same = |_: &mut Plan| {};
        let cases: [(&str, Plan, &str, &str); 8] = [
            ("auto", with(Enable::Auto, &same), "standard", "unknown"),
            ("auto, PGO", with(Enable::Auto, &same), "pgo_instrument", "no"),
            ("auto, CC set", with(Enable::Auto, &|p| p.compiler_overridden = Some("CC".into())), "standard", "no"),
            ("auto, no plugin", with(Enable::Auto, &|p| p.plugin = None), "standard", "no"),
            ("on", with(Enable::On, &same), "standard", "yes"),
            ("scan", with(Enable::Scan, &same), "standard", "no"),
            ("off", with(Enable::Off, &same), "standard", "no"),
            ("not x86", with(Enable::Auto, &|p| { p.scan = false; p.unscannable = Some("not x86".into()); p.features = Vec::new() }), "standard", "no"),
        ];
        for (name, plan, job_type, want) in cases {
            let s = swarog_section(Some(&plan), job_type, None);
            assert_eq!(s.applied, want, "{name}: {}", s.reason);
            assert_eq!(s.isa_scan == "after_build", plan.scan, "{name}");
        }
        assert_eq!(swarog_section(None, "standard", None).applied, "no");
        let scan = with(Enable::Scan, &same);
        for (image, job_type, said) in [
            (Some(true), "standard", "--swarog auto switches SWARog on"),
            (Some(true), "pgo_instrument", "[swarog] enable = true in koval.toml switches SWARog on"),
            (Some(false), "standard", "this server has no SWARog for this build"),
            (None, "standard", "could not be read"),
        ] {
            let s = swarog_section(Some(&scan), job_type, image);
            assert!(s.reason.contains(said), "{}", s.reason);
        }
    }
}
