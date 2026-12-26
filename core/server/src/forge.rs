use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use schema::HardwareProfile;

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ForgeRule {
    pub cpu_flags: Option<Vec<String>>,
    pub min_cores: Option<usize>,
    pub min_memory_gb: Option<f64>,
    pub min_memory_bandwidth: Option<f64>,
    pub require_io_uring: Option<bool>,
    pub require_o_direct: Option<bool>,
    pub min_storage_read_mbs: Option<f64>,
    pub min_gpu_vram_gb: Option<f64>,
    pub min_gpu_shared_memory_kb: Option<u32>,
    pub gpu_subgroup_size: Option<u32>,
    pub require_gpu_features: Option<Vec<String>>,
    pub require_gpu_driver: Option<String>,

    pub min_cpu_base_freq_mhz: Option<u64>,
    pub min_cpu_max_freq_mhz: Option<u64>,
    pub min_numa_nodes: Option<u32>,
    pub require_cache_line_size: Option<u64>,

    pub rustflags: Option<Vec<String>>,
    pub env: Option<HashMap<String, String>>,
    pub features: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct KovalToml {
    #[serde(default)]
    pub rules: Vec<ForgeRule>,
    /// `[defaults]` table: switches for the server-side default rules.
    #[serde(default)]
    pub defaults: Defaults,
}

/// `[defaults]` in koval.toml.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Defaults {
    /// Apply the server's default hardware rules (CPU features of the target
    /// profile). On unless the project sets `hardware = false`.
    #[serde(default = "default_true")]
    pub hardware: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults { hardware: true }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct BuildConfig {
    pub rustflags: String, // space-separated
    pub env: HashMap<String, String>,
    pub features: Vec<String>,
}

/// The configuration a job is built with: the server's default hardware rules
/// (unless the project opts out with `[defaults] hardware = false`) followed by
/// the project's own rules, so the project's flags come last and win.
/// `target` is the job's target triple (`None`: the build host's architecture).
/// The defaults are part of `rustflags`, hence part of the cache key.
pub fn effective_build_config(
    hardware: &HardwareProfile,
    config: &KovalToml,
    target: Option<&str>,
) -> BuildConfig {
    let mut build = build_config(hardware, config);
    if config.defaults.hardware {
        let mut flags = crate::hwdefaults::default_rustflags(hardware, target);
        if !flags.is_empty() {
            if !build.rustflags.is_empty() {
                flags.push(build.rustflags.clone());
            }
            build.rustflags = flags.join(" ");
        }
    }
    build
}

/// Whether every condition of `rule` holds for `hardware`.
pub fn rule_matches(rule: &ForgeRule, hardware: &HardwareProfile) -> bool {
    let mut matched = true;

    // 1. CPU flags match (all specified flags must be present)
    if let Some(ref req_flags) = rule.cpu_flags {
        let cpu_flags = &hardware.cpu.flags;
        if !req_flags.iter().all(|f| cpu_flags.contains(f)) {
            matched = false;
        }
    }

    // 2. Minimum cores
    if let Some(min_cores) = rule.min_cores {
        if hardware.cpu.core_count < min_cores {
            matched = false;
        }
    }

    // 3. Minimum memory in GB
    if let Some(min_mem) = rule.min_memory_gb {
        let total_gb = (hardware.memory.total_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
        if total_gb < min_mem {
            matched = false;
        }
    }

    // 4. Minimum memory bandwidth
    if let Some(min_bw) = rule.min_memory_bandwidth {
        if hardware.memory.bandwidth_mbs < min_bw {
            matched = false;
        }
    }

    // 5. io_uring
    if let Some(req_uring) = rule.require_io_uring {
        if hardware.storage.io_uring != req_uring {
            matched = false;
        }
    }

    // 6. O_DIRECT
    if let Some(req_direct) = rule.require_o_direct {
        if hardware.storage.o_direct != req_direct {
            matched = false;
        }
    }

    // 7. Storage read speed
    if let Some(min_read) = rule.min_storage_read_mbs {
        if hardware.storage.read_speed_mbs < min_read {
            matched = false;
        }
    }

    // 8. GPU criteria
    if rule.min_gpu_vram_gb.is_some()
        || rule.min_gpu_shared_memory_kb.is_some()
        || rule.gpu_subgroup_size.is_some()
        || rule.require_gpu_features.is_some()
        || rule.require_gpu_driver.is_some()
    {
        let mut has_matching_gpu = false;
        for dev in &hardware.gpu.devices {
            let mut dev_matches = true;

            if let Some(min_vram) = rule.min_gpu_vram_gb {
                let vram_gb = (dev.vram_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
                if vram_gb < min_vram {
                    dev_matches = false;
                }
            }

            if let Some(min_shared_kb) = rule.min_gpu_shared_memory_kb {
                if (dev.max_compute_shared_memory_bytes / 1024) < min_shared_kb {
                    dev_matches = false;
                }
            }

            if let Some(req_subgroup) = rule.gpu_subgroup_size {
                if dev.subgroup_size != req_subgroup {
                    dev_matches = false;
                }
            }

            if let Some(ref req_driver) = rule.require_gpu_driver {
                let d_name = dev.driver_name.as_deref().unwrap_or("");
                let d_info = dev.driver_info.as_deref().unwrap_or("");
                if !d_name.to_lowercase().contains(&req_driver.to_lowercase())
                    && !d_info.to_lowercase().contains(&req_driver.to_lowercase())
                {
                    dev_matches = false;
                }
            }

            if let Some(ref req_features) = rule.require_gpu_features {
                for feat in req_features {
                    let ok = match feat.as_str() {
                        "shader_int64" => dev.has_shader_int64,
                        "buffer_int64_atomics" => dev.has_buffer_int64_atomics,
                        "shared_int64_atomics" => dev.has_shared_int64_atomics,
                        "vulkan_memory_model" => dev.has_vulkan_memory_model,
                        "timeline_semaphores" => dev.has_timeline_semaphores,
                        "buffer_device_address" => dev.has_buffer_device_address,
                        subgroup_op if subgroup_op.starts_with("subgroup_") => {
                            let op = subgroup_op.trim_start_matches("subgroup_");
                            dev.supported_subgroup_operations.iter().any(|s| s.eq_ignore_ascii_case(op))
                        }
                        _ => false,
                    };
                    if !ok {
                        dev_matches = false;
                        break;
                    }
                }
            }

            if dev_matches {
                has_matching_gpu = true;
                break;
            }
        }
        if !has_matching_gpu {
            matched = false;
        }
    }

    // 9. min_cpu_base_freq_mhz
    if let Some(min_base) = rule.min_cpu_base_freq_mhz {
        match hardware.cpu.cpu_base_freq_mhz {
            Some(freq) if freq >= min_base => {}
            _ => matched = false,
        }
    }

    // 10. min_cpu_max_freq_mhz
    if let Some(min_max) = rule.min_cpu_max_freq_mhz {
        match hardware.cpu.cpu_max_freq_mhz {
            Some(freq) if freq >= min_max => {}
            _ => matched = false,
        }
    }

    // 11. min_numa_nodes
    if let Some(min_nodes) = rule.min_numa_nodes {
        if hardware.numa.node_count < min_nodes {
            matched = false;
        }
    }

    // 12. require_cache_line_size
    if let Some(req_line_size) = rule.require_cache_line_size {
        match hardware.cpu.cache_line_size {
            Some(line_size) if line_size == req_line_size => {}
            _ => matched = false,
        }
    }

    matched
}

/// Pure function: matches HardwareProfile and KovalToml rules to produce BuildConfig
/// (project rules only; see [`effective_build_config`] for what a job gets).
pub fn build_config(hardware: &HardwareProfile, config: &KovalToml) -> BuildConfig {
    let mut collected_flags: Vec<String> = Vec::new();
    let mut collected_env: HashMap<String, String> = HashMap::new();
    let mut collected_features: Vec<String> = Vec::new();

    for rule in &config.rules {
        // Apply rule if matched
        if rule_matches(rule, hardware) {
            if let Some(ref flags) = rule.rustflags {
                collected_flags.extend(flags.iter().cloned());
            }
            if let Some(ref env) = rule.env {
                for (k, v) in env {
                    if is_blocked_env(k) {
                        eprintln!("Warning: environment variable '{}' from koval.toml is blocked.", k);
                    } else {
                        collected_env.insert(k.clone(), v.clone());
                    }
                }
            }
            if let Some(ref features) = rule.features {
                collected_features.extend(features.iter().cloned());
            }
        }
    }

    // De-duplicate features
    collected_features.sort();
    collected_features.dedup();

    BuildConfig {
        rustflags: collected_flags.join(" "),
        env: collected_env,
        features: collected_features,
    }
}

/// Variables that decide which programs, libraries or start-up files the tools
/// of the build image use. Neither a rule's `env` nor a variable on make's
/// command line (which make hands on to its commands) may set them.
pub(crate) fn redirects_tools(name: &str) -> bool {
    const TOOLS: &[&str] = &["PATH", "AS", "COMPILER_PATH", "GCC_EXEC_PREFIX", "CCC_OVERRIDE_OPTIONS", "BASH_ENV", "SHELLOPTS", "BASHOPTS", "IFS"];
    TOOLS.contains(&name) || name.starts_with("LD_")
}

/// Environment variables a project's `koval.toml` may not set: the
/// server's own settings and secrets, values the server provides to the build
/// (`KOVAL_HARDWARE_JSON`), the search path, and the dynamic loader's controls
/// (`LD_*`: preload, library path, audit). Builds run inside a VM, so this is
/// defence in depth: it keeps a project from redirecting which compiler,
/// linker or libraries the guest image's toolchain runs. Projects may still
/// use their own `KOVAL_*` names (e.g. `KOVAL_AVX2`).
pub(crate) fn is_blocked_env(name: &str) -> bool {
    const SERVER: &[&str] = &[
        "KOVAL_DB", "KOVAL_ADMIN_TOKEN", "KOVAL_BCRYPT_COST", "KOVAL_PORT", "KOVAL_BIND",
        "KOVAL_PUBLIC_URL", "KOVAL_PANEL_URL", "KOVAL_RATE_LIMIT", "KOVAL_QUEUE_CAPACITY",
        "KOVAL_MAX_CONCURRENT_BUILDS", "KOVAL_BUILD_TIMEOUT_SECS", "KOVAL_FETCH_TIMEOUT_SECS",
        "KOVAL_MAX_CONCURRENT_PLANS", "KOVAL_PLAN_TIMEOUT_SECS",
        "KOVAL_ARTIFACTS_DIR", "KOVAL_SANDBOX", "KOVAL_JAIL_HELPER", "KOVAL_AUTH_MODE",
        "KOVAL_HARDWARE_JSON", "KOVAL_LDFLAGS", "KOVAL_C_TARGET", "KOVAL_CC_FLAGS", "KOVAL_SOURCE_DIR", "KOVAL_AS", "KOVAL_FETCHED_DIR", "KOVAL_FETCH_SYSROOT", "KOVAL_LLVM_PROFDATA", "KOVAL_DATA_DIR",
    ];
    // SWAROG_*: SWARog's opt-ins, target and report come only from the
    // `[swarog]` table and the server (never through `env`).
    const SERVER_PREFIXES: &[&str] = &["KOVAL_WEBHOOK_", "KOVAL_OIDC_", "KOVAL_FC_", "KOVAL_TEST_", "KOVAL_SWAROG", "SWAROG_"];
    // Toolchain selection and configuration: a project must not swap the
    // compiler, add wrappers, turn on unstable features of a stable
    // toolchain (RUSTC_BOOTSTRAP) or override cargo's configuration and flags
    // (CARGO_* config variables, CARGO_ENCODED_RUSTFLAGS, RUSTFLAGS); flags come
    // from `[[rules]]` and the hardware defaults.
    const TOOLCHAIN: &[&str] = &["RUSTC", "RUSTDOC", "RUSTFLAGS", "RUSTDOCFLAGS"];
    const TOOLCHAIN_PREFIXES: &[&str] = &["RUSTC_", "RUSTDOC_"];
    let upper = name.to_ascii_uppercase();
    // CARGO_*: blocked except the job count and profile settings (opt-level,
    // lto, codegen-units, debug ...), which do not change the toolchain or its
    // flags; per-profile rustflags are blocked too.
    let cargo_blocked = upper.starts_with("CARGO_")
        && !(upper == "CARGO_BUILD_JOBS"
            || (upper.starts_with("CARGO_PROFILE_") && !upper.ends_with("_RUSTFLAGS")));
    // `OUT` is where the build scripts leave the result; make's own settings
    // are `[c] make_args`' to give.
    const BUILD: &[&str] = &["OUT", "MAKEFLAGS", "GNUMAKEFLAGS", "MAKEFILES", "MFLAGS", "MAKEOVERRIDES"];
    redirects_tools(&upper)
        || BUILD.contains(&upper.as_str())
        || TOOLCHAIN.contains(&upper.as_str())
        || TOOLCHAIN_PREFIXES.iter().any(|p| upper.starts_with(p))
        || cargo_blocked
        || SERVER.contains(&upper.as_str())
        || SERVER_PREFIXES.iter().any(|p| upper.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use schema::{CpuProfile, MemoryProfile, StorageProfile, GpuProfile, VulkanDeviceProfile};

    fn get_fixture_hardware() -> HardwareProfile {
        HardwareProfile {
            cpu: CpuProfile {
                flags: vec!["avx2".to_string(), "sse4.1".to_string(), "aes".to_string()],
                cache_topology: "L1:32KB".to_string(),
                core_count: 8,
                cache_line_size: Some(64),
                cpu_base_freq_mhz: Some(2500),
                cpu_max_freq_mhz: Some(4200),
                caches: None,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 17179869184, // 16 GB
                available_bytes: 8589934592,
                bandwidth_mbs: 25000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: true,
                o_direct: true,
                read_speed_mbs: 3500.0,
                write_speed_mbs: 3000.0,
            },
            gpu: GpuProfile {
                devices: vec![VulkanDeviceProfile {
                    name: "NVIDIA RTX 4090".to_string(),
                    vram_bytes: 25769803776, // 24 GB
                    pcie_info: None,
                    ..Default::default()
                }],
            },
            numa: schema::NumaProfile {
                node_count: 2,
                nodes: vec![
                    schema::NumaNode {
                        id: 0,
                        cpu_list: "0-3".to_string(),
                        memory_mb: 8192,
                        distances: vec![10, 20],
                    },
                    schema::NumaNode {
                        id: 1,
                        cpu_list: "4-7".to_string(),
                        memory_mb: 8192,
                        distances: vec![20, 10],
                    },
                ],
            },
            browser: None,
            probe: None,
        }
    }

    #[test]
    fn test_forge_avx2_rule_matching() {
        let hardware = get_fixture_hardware();
        let config = KovalToml {
            rules: vec![ForgeRule {
                cpu_flags: Some(vec!["avx2".to_string(), "aes".to_string()]),
                rustflags: Some(vec!["-C".to_string(), "target-feature=+avx2".to_string()]),
                env: Some([("KOVAL_AVX2".to_string(), "1".to_string())].into_iter().collect()),
                features: Some(vec!["avx2-acceleration".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };

        let build = build_config(&hardware, &config);
        assert_eq!(build.rustflags, "-C target-feature=+avx2");
        assert_eq!(build.env.get("KOVAL_AVX2").unwrap(), "1");
        assert_eq!(build.features, vec!["avx2-acceleration".to_string()]);
    }

    #[test]
    fn test_forge_min_memory_and_gpu_matching() {
        let hardware = get_fixture_hardware();
        let config = KovalToml {
            rules: vec![
                ForgeRule {
                    min_memory_gb: Some(15.0),
                    min_gpu_vram_gb: Some(20.0),
                    rustflags: Some(vec!["-C".to_string(), "opt-level=3".to_string()]),
                    features: Some(vec!["cuda".to_string()]),
                    ..Default::default()
                },
                ForgeRule {
                    min_gpu_vram_gb: Some(30.0), // Should NOT match (hardware has 24GB)
                    features: Some(vec!["ultra-textures".to_string()]),
                    ..Default::default()
                }
            ],
            ..Default::default()
        };

        let build = build_config(&hardware, &config);
        assert_eq!(build.rustflags, "-C opt-level=3");
        assert_eq!(build.features, vec!["cuda".to_string()]);
    }

    #[test]
    fn test_forge_fallback_when_hardware_field_missing() {
        // Create an empty hardware profile representing minimal/missing properties
        let minimal_hardware = HardwareProfile {
            cpu: CpuProfile {
                flags: vec![],
                cache_topology: "".to_string(),
                core_count: 1,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 512 * 1024 * 1024, // 512 MB
                available_bytes: 256 * 1024 * 1024,
                bandwidth_mbs: 1000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 10.0,
                write_speed_mbs: 10.0,
            },
            gpu: GpuProfile { devices: vec![] }, // Missing GPU
            ..Default::default()
        };

        let config = KovalToml {
            rules: vec![
                ForgeRule {
                    min_gpu_vram_gb: Some(8.0),
                    rustflags: Some(vec!["-C".to_string(), "target-cpu=native".to_string()]),
                    ..Default::default()
                },
                ForgeRule {
                    min_cores: Some(4),
                    features: Some(vec!["parallel".to_string()]),
                    ..Default::default()
                }
            ],
            ..Default::default()
        };

        let build = build_config(&minimal_hardware, &config);
        assert_eq!(build.rustflags, "");
        assert!(build.features.is_empty());
        assert!(build.env.is_empty());
    }

    #[test]
    fn test_forge_min_cpu_base_freq_mhz() {
        let hardware = get_fixture_hardware();

        // Match
        let config_match = KovalToml {
            rules: vec![ForgeRule {
                min_cpu_base_freq_mhz: Some(2000),
                features: Some(vec!["base-freq-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_match = build_config(&hardware, &config_match);
        assert_eq!(build_match.features, vec!["base-freq-ok".to_string()]);

        // Exclude
        let config_exclude = KovalToml {
            rules: vec![ForgeRule {
                min_cpu_base_freq_mhz: Some(3000),
                features: Some(vec!["base-freq-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_exclude = build_config(&hardware, &config_exclude);
        assert!(build_exclude.features.is_empty());
    }

    #[test]
    fn test_forge_min_cpu_max_freq_mhz() {
        let hardware = get_fixture_hardware();

        // Match
        let config_match = KovalToml {
            rules: vec![ForgeRule {
                min_cpu_max_freq_mhz: Some(4000),
                features: Some(vec!["max-freq-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_match = build_config(&hardware, &config_match);
        assert_eq!(build_match.features, vec!["max-freq-ok".to_string()]);

        // Exclude
        let config_exclude = KovalToml {
            rules: vec![ForgeRule {
                min_cpu_max_freq_mhz: Some(5000),
                features: Some(vec!["max-freq-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_exclude = build_config(&hardware, &config_exclude);
        assert!(build_exclude.features.is_empty());
    }

    #[test]
    fn test_forge_min_numa_nodes() {
        let hardware = get_fixture_hardware();

        // Match
        let config_match = KovalToml {
            rules: vec![ForgeRule {
                min_numa_nodes: Some(2),
                features: Some(vec!["numa-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_match = build_config(&hardware, &config_match);
        assert_eq!(build_match.features, vec!["numa-ok".to_string()]);

        // Exclude
        let config_exclude = KovalToml {
            rules: vec![ForgeRule {
                min_numa_nodes: Some(3),
                features: Some(vec!["numa-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_exclude = build_config(&hardware, &config_exclude);
        assert!(build_exclude.features.is_empty());
    }

    #[test]
    fn test_forge_require_cache_line_size() {
        let hardware = get_fixture_hardware();

        // Match
        let config_match = KovalToml {
            rules: vec![ForgeRule {
                require_cache_line_size: Some(64),
                features: Some(vec!["cache-line-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_match = build_config(&hardware, &config_match);
        assert_eq!(build_match.features, vec!["cache-line-ok".to_string()]);

        // Exclude
        let config_exclude = KovalToml {
            rules: vec![ForgeRule {
                require_cache_line_size: Some(128),
                features: Some(vec!["cache-line-ok".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_exclude = build_config(&hardware, &config_exclude);
        assert!(build_exclude.features.is_empty());
    }

    #[test]
    fn test_forge_backward_compatibility() {
        // Legacies: new fields on CpuProfile and Numa are default/None
        let legacy_hardware = HardwareProfile {
            cpu: CpuProfile {
                flags: vec!["avx2".to_string()],
                cache_topology: "".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8192,
                available_bytes: 4096,
                bandwidth_mbs: 1000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 100.0,
                write_speed_mbs: 100.0,
            },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };

        // Rule specifying CPU base frequency should NOT match because legacy is None
        let config = KovalToml {
            rules: vec![
                ForgeRule {
                    min_cpu_base_freq_mhz: Some(1000),
                    features: Some(vec!["base-ok".to_string()]),
                    ..Default::default()
                },
                ForgeRule {
                    min_numa_nodes: Some(1),
                    features: Some(vec!["numa-ok".to_string()]),
                    ..Default::default()
                },
                ForgeRule {
                    cpu_flags: Some(vec!["avx2".to_string()]),
                    features: Some(vec!["avx2-ok".to_string()]),
                    ..Default::default()
                }
            ],
            ..Default::default()
        };

        let build = build_config(&legacy_hardware, &config);
        assert_eq!(build.features, vec!["avx2-ok".to_string()]);
    }

    #[test]
    fn test_forge_env_blocklist_case_27() {
        let hardware = get_fixture_hardware();
        let config = KovalToml {
            rules: vec![ForgeRule {
                env: Some([
                    ("SAFE_ENV_VAR".to_string(), "ok".to_string()),
                    ("KOVAL_DB".to_string(), "/secret/path".to_string()),
                    ("KOVAL_ADMIN_TOKEN".to_string(), "supersecret".to_string()),
                ].into_iter().collect()),
                ..Default::default()
            }],
            ..Default::default()
        };

        let build = build_config(&hardware, &config);
        assert_eq!(build.env.get("SAFE_ENV_VAR").unwrap(), "ok");
        assert!(!build.env.contains_key("KOVAL_DB"));
        assert!(!build.env.contains_key("KOVAL_ADMIN_TOKEN"));
    }

    #[test]
    fn test_forge_env_blocklist_path_and_loader() {
        let hardware = get_fixture_hardware();
        let config = KovalToml {
            rules: vec![ForgeRule {
                env: Some([
                    ("SAFE_ENV_VAR".to_string(), "ok".to_string()),
                    ("PATH".to_string(), "/evil/bin".to_string()),
                    ("LD_PRELOAD".to_string(), "/evil/x.so".to_string()),
                    ("LD_LIBRARY_PATH".to_string(), "/evil/lib".to_string()),
                    ("ld_audit".to_string(), "/evil/a.so".to_string()),
                    ("KOVAL_OIDC_ISSUER".to_string(), "https://evil".to_string()),
                    ("RUSTC_BOOTSTRAP".to_string(), "1".to_string()),
                    ("RUSTC_WRAPPER".to_string(), "/evil/w".to_string()),
                    ("RUSTC".to_string(), "/evil/rustc".to_string()),
                    ("CARGO_ENCODED_RUSTFLAGS".to_string(), "-Zx".to_string()),
                    ("cargo_build_rustflags".to_string(), "-Zx".to_string()),
                    ("RUSTFLAGS".to_string(), "-Zx".to_string()),
                    ("CARGO_BUILD_JOBS".to_string(), "4".to_string()),
                    ("CARGO_PROFILE_RELEASE_LTO".to_string(), "true".to_string()),
                    ("CARGO_PROFILE_RELEASE_RUSTFLAGS".to_string(), "-Zx".to_string()),
                    ("CARGO_INCREMENTAL".to_string(), "1".to_string()),
                    ("SWAROG_ALLOW".to_string(), "aes-table".to_string()),
                    ("swarog_lower_all".to_string(), "1".to_string()),
                    ("SWAROG_REPORT".to_string(), "/elsewhere".to_string()),
                ].into_iter().collect()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build = build_config(&hardware, &config);
        assert_eq!(build.env.get("SAFE_ENV_VAR").unwrap(), "ok");
        assert_eq!(build.env.get("CARGO_BUILD_JOBS").map(String::as_str), Some("4"));
        assert_eq!(build.env.get("CARGO_PROFILE_RELEASE_LTO").map(String::as_str), Some("true"));
        for k in ["PATH", "LD_PRELOAD", "LD_LIBRARY_PATH", "ld_audit", "KOVAL_OIDC_ISSUER", "SWAROG_ALLOW", "swarog_lower_all", "SWAROG_REPORT", "KOVAL_SWAROG", "KOVAL_SWAROG_CONF",
                  "RUSTC_BOOTSTRAP", "RUSTC_WRAPPER", "RUSTC", "CARGO_ENCODED_RUSTFLAGS", "cargo_build_rustflags", "RUSTFLAGS",
                  "CARGO_PROFILE_RELEASE_RUSTFLAGS", "CARGO_INCREMENTAL"] {
            assert!(!build.env.contains_key(k), "{k} must be blocked");
        }
    }

    #[test]
    fn test_forge_gpu_compute_rules() {
        let mut hardware = get_fixture_hardware();
        hardware.gpu.devices[0].subgroup_size = 64;
        hardware.gpu.devices[0].max_compute_shared_memory_bytes = 65536;
        hardware.gpu.devices[0].has_buffer_int64_atomics = true;
        hardware.gpu.devices[0].has_shared_int64_atomics = true;
        hardware.gpu.devices[0].has_shader_int64 = true;
        hardware.gpu.devices[0].driver_name = Some("radv".to_string());
        hardware.gpu.devices[0].supported_subgroup_operations = vec!["basic".to_string(), "shuffle".to_string()];

        let config_match = KovalToml {
            rules: vec![ForgeRule {
                gpu_subgroup_size: Some(64),
                min_gpu_shared_memory_kb: Some(64),
                require_gpu_driver: Some("radv".to_string()),
                require_gpu_features: Some(vec![
                    "shader_int64".to_string(),
                    "buffer_int64_atomics".to_string(),
                    "shared_int64_atomics".to_string(),
                    "subgroup_shuffle".to_string(),
                ]),
                features: Some(vec!["vulkan-opt".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };

        let build = build_config(&hardware, &config_match);
        assert_eq!(build.features, vec!["vulkan-opt".to_string()]);

        // Mismatched subgroup size (e.g. asking for 32 on 64)
        let config_mismatch = KovalToml {
            rules: vec![ForgeRule {
                gpu_subgroup_size: Some(32),
                features: Some(vec!["vulkan-opt".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let build_mismatch = build_config(&hardware, &config_mismatch);
        assert!(build_mismatch.features.is_empty());
    }

    // ---- default hardware rules ----

    const LINUX: Option<&str> = Some("x86_64-unknown-linux-gnu");

    fn project_rule() -> KovalToml {
        KovalToml {
            rules: vec![ForgeRule {
                rustflags: Some(vec!["-C".to_string(), "opt-level=3".to_string()]),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn test_defaults_apply_without_koval_toml() {
        use crate::hwdefaults::tests::{profile, IVY};
        let b = effective_build_config(&profile(IVY), &KovalToml::default(), LINUX);
        assert!(b.rustflags.starts_with("-C target-feature=+sse3,"), "{}", b.rustflags);
        assert!(b.rustflags.contains("+avx,") && b.rustflags.contains("+sse4.2"));
        assert!(!b.rustflags.contains("avx2") && !b.rustflags.contains("fma"));
    }

    #[test]
    fn test_defaults_opt_out_and_toml_parsing() {
        use crate::hwdefaults::tests::{profile, IVY};
        let off: KovalToml = toml::from_str("[defaults]\nhardware = false\n").unwrap();
        assert!(!off.defaults.hardware);
        assert_eq!(effective_build_config(&profile(IVY), &off, LINUX).rustflags, "");
        let on: KovalToml = toml::from_str("").unwrap();
        assert!(on.defaults.hardware);
        let on2: KovalToml = toml::from_str("[defaults]\n").unwrap();
        assert!(on2.defaults.hardware);
    }

    #[test]
    fn test_project_rules_are_appended_after_defaults() {
        use crate::hwdefaults::tests::{profile, IVY};
        let b = effective_build_config(&profile(IVY), &project_rule(), LINUX);
        assert!(b.rustflags.starts_with("-C target-feature="), "{}", b.rustflags);
        assert!(b.rustflags.ends_with(" -C opt-level=3"), "{}", b.rustflags);
        // With the opt-out only the project's own flags remain.
        let mut t = project_rule();
        t.defaults.hardware = false;
        assert_eq!(effective_build_config(&profile(IVY), &t, LINUX).rustflags, "-C opt-level=3");
    }

    #[test]
    fn test_defaults_skip_cross_arch_target() {
        use crate::hwdefaults::tests::{profile, HASWELL};
        let b = effective_build_config(&profile(HASWELL), &project_rule(), Some("aarch64-unknown-linux-gnu"));
        assert_eq!(b.rustflags, "-C opt-level=3");
    }

    #[test]
    fn test_cache_key_changes_with_default_rules() {
        use crate::cache::{compute_cache_key, CacheKeyInput};
        use crate::hwdefaults::tests::{profile, HASWELL, IVY};
        let key = |hw: &HardwareProfile, cfg: &KovalToml| {
            let b = effective_build_config(hw, cfg, LINUX);
            compute_cache_key(&CacheKeyInput {
                backend: "rust",
                tool_versions: "t",
                job_type: "standard",
                pgo_profile_sha256: None,
                project: "https://example.invalid/p",
                resolved_commit: "abc",
                rustflags: &b.rustflags,
                swarog: "",
                features: vec![],
                env: Default::default(),
                hardware: crate::cache::normalize_hardware(hw),
                target: None,
                binary: None,
                package: None,
                cmake_args: vec![],
                submodules: "",
                time_travel: "",
                swarog_ext: "",
                options: "",
            })
        };
        let cfg = project_rule();
        assert_ne!(key(&profile(IVY), &cfg), key(&profile(HASWELL), &cfg));
        // The flags alone move the key: same hardware, defaults on vs off.
        let mut off = project_rule();
        off.defaults.hardware = false;
        assert_ne!(key(&profile(IVY), &cfg), key(&profile(IVY), &off));
        assert_eq!(key(&profile(IVY), &cfg), key(&profile(IVY), &cfg));
    }
}
