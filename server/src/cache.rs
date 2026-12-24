use schema::HardwareProfile;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Bump when the set or meaning of key fields changes. (Another server build
/// already has other keys: see `buildid`.)
const CACHE_KEY_VERSION: u32 = 6;

/// The inputs of a build artifact that the cache key covers.
///
/// The key is computed by the worker *after* the source has been fetched and
/// the build configuration has been evaluated, so it is based on the resolved
/// commit SHA and on the effective compiler configuration rather than on
/// mutable request fields such as a branch name.
#[derive(Debug, Clone, Serialize)]
pub struct CacheKeyInput<'a> {
    /// Build backend identifier (e.g. "rust").
    pub backend: &'a str,
    /// Toolchain version string(s) reported by the backend (e.g. `rustc -vV`).
    pub tool_versions: &'a str,
    /// Job type: "standard" or "pgo_optimize". Instrumented builds are never cached.
    pub job_type: &'a str,
    /// SHA-256 of the merged PGO profile for `pgo_optimize` jobs.
    pub pgo_profile_sha256: Option<&'a str>,
    pub project: &'a str,
    /// Commit SHA that was actually checked out.
    pub resolved_commit: &'a str,
    /// Effective compiler configuration produced by the koval.toml rule engine.
    pub rustflags: &'a str,
    pub features: Vec<&'a str>,
    pub env: BTreeMap<&'a str, &'a str>,
    /// Hardware profile with noisy benchmark fields removed. The build script
    /// of the project can read the profile, so it remains part of the key.
    pub hardware: HardwareProfile,
    pub target: Option<&'a str>,
    pub binary: Option<&'a str>,
    pub package: Option<&'a str>,
    /// SWARog plan of the job (policy, opt-ins, target features, plugin
    /// identity from the image); empty otherwise. See `swarog::Plan::cache_string`.
    pub swarog: &'a str,
    /// Effective extra CMake arguments (koval.toml, then request), in order.
    /// Empty for everything but CMake projects.
    pub cmake_args: Vec<&'a str>,
    /// Fetched git submodules as `path|url|commit` lines (see
    /// `submodules::cache_string`); empty when there are none.
    pub submodules: &'a str,
    /// `[time_travel]` test of the job (argv, instants, failure policy,
    /// timeout; see `timetravel::Policy::cache_string`); empty without one.
    /// Left out of the encoding when empty.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub time_travel: &'a str,    /// SWARog Ext link rules of the job (rule ids, the hashes of their files,
    /// the policy; see `extlink::Plan::cache_string`); empty without rules.
    /// Left out when empty, like `time_travel`.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub swarog_ext: &'a str,
    /// Effective `configure` and `make` arguments and the request's list of
    /// binaries, as JSON, and `;cargo-package=2` for a cargo job that names a
    /// package; left out when empty, like `time_travel`.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub options: &'a str,
}

#[derive(Serialize)]
struct Versioned<'a> {
    v: u32,
    /// Who builds (`buildid::identity`).
    server: &'a str,
    #[serde(flatten)]
    input: &'a CacheKeyInput<'a>,
}

/// Removes measurement fields that change between probe runs on the same
/// machine. Rule matching on these fields is still reflected in the key via
/// the effective build configuration (rustflags/features/env).
pub fn normalize_hardware(profile: &HardwareProfile) -> HardwareProfile {
    let mut p = profile.clone();
    p.memory.available_bytes = 0;
    p.memory.bandwidth_mbs = 0.0;
    p.memory.latency_ns_l1 = None;
    p.memory.latency_ns_l2 = None;
    p.memory.latency_ns_l3 = None;
    p.memory.latency_ns_ram = None;
    p.storage.read_speed_mbs = 0.0;
    p.storage.write_speed_mbs = 0.0;
    // Structured caches reach the build only through `[cache] defines`, which
    // puts the values into the flags / env (and so into the key) when on.
    p.cpu.caches = None;
    // What the probe says about its run and measures beyond the members above (bandwidths, piece sizes,
    // uncertain values) differs between runs. A build that is to use one of these values gets it through
    // its flags or environment, which are part of the key, as for `caches`.
    p.probe = None;
    // The speed and width of a PCIe link drop when the card saves power.
    for d in &mut p.gpu.devices {
        d.pcie_info = None;
    }
    p
}

/// The key of a test, with a fixed server identity. The server itself always
/// names its own (`cache_key_for`).
#[cfg(test)]
pub fn compute_cache_key(input: &CacheKeyInput<'_>) -> String {
    cache_key_for(crate::buildid::TEST_SERVER, input)
}

/// Computes the cache key as the SHA-256 of a canonical JSON encoding of the
/// inputs. Struct fields serialize in declaration order and maps are sorted,
/// so the encoding is deterministic and unambiguous.
pub fn cache_key_for(builder: &str, input: &CacheKeyInput<'_>) -> String {
    let mut sorted = input.clone();
    sorted.features.sort_unstable();
    let encoded = serde_json::to_vec(&Versioned { v: CACHE_KEY_VERSION, server: builder, input: &sorted })
        .expect("cache key input is always serializable");
    let mut hasher = Sha256::new();
    hasher.update(&encoded);
    format!("{:x}", hasher.finalize())
}

/// Only these job types may be stored in or served from the cache.
/// Instrumented builds embed a per-job profile path and must never be reused.
pub fn is_cacheable_job_type(job_type: &str) -> bool {
    matches!(job_type, "standard" | "pgo_optimize")
}

#[cfg(test)]
mod tests {
    use super::*;
    use schema::{CpuProfile, MemoryProfile, StorageProfile};

    fn hw(flags: &[&str], bandwidth: f64) -> HardwareProfile {
        HardwareProfile {
            cpu: CpuProfile {
                flags: flags.iter().map(|s| s.to_string()).collect(),
                cache_topology: "L1:32KB".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8 << 30,
                available_bytes: 1 << 30,
                bandwidth_mbs: bandwidth,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: true,
                read_speed_mbs: 450.0,
                write_speed_mbs: 400.0,
            },
            ..Default::default()
        }
    }

    /// The encoding of the key, for a fixed server identity: it changes only on
    /// purpose.
    #[test]
    fn keys_are_pinned() {
        let mut k = base(hw(&["avx2"], 0.0));
        assert_eq!(compute_cache_key(&k), "2e4450989b84d2146fe636a409804467b8aaabbd5f59d0590c5eb92d6fe26473");
        k.backend = "c";
        k.cmake_args = vec!["-DA=1"];
        k.time_travel = "t";
        k.swarog_ext = "x";
        assert_eq!(compute_cache_key(&k), "14af61952f80c2569fe22dc5be77d1fd853b3b90f87c243c094b8261cd9b1bfb");
    }

    fn base<'a>(hardware: HardwareProfile) -> CacheKeyInput<'a> {
        CacheKeyInput {
            backend: "rust",
            tool_versions: "rustc 1.0.0",
            job_type: "standard",
            pgo_profile_sha256: None,
            project: "https://example.com/p.git",
            resolved_commit: "0123456789abcdef0123456789abcdef01234567",
            rustflags: "-C target-cpu=native",
            features: vec!["a", "b"],
            env: BTreeMap::new(),
            hardware: normalize_hardware(&hardware),
            target: None,
            binary: None,
            package: None,
            swarog: "",
            cmake_args: vec![],
            submodules: "",
            time_travel: "",
            swarog_ext: "",
            options: "",
        }
    }

    #[test]
    fn test_cache_key_deterministic_and_feature_order_independent() {
        let a = base(hw(&["avx2"], 1.0));
        let mut b = base(hw(&["avx2"], 1.0));
        b.features = vec!["b", "a"];
        assert_eq!(compute_cache_key(&a), compute_cache_key(&b));
    }

    /// Golden value of the key for `base()`. Optional fields that are empty must
    /// not change the key.
    #[test]
    fn test_cache_key_golden_for_jobs_without_optional_fields() {
        assert_eq!(compute_cache_key(&base(hw(&["avx2"], 1.0))), "2e4450989b84d2146fe636a409804467b8aaabbd5f59d0590c5eb92d6fe26473");
    }

    #[test]
    fn test_cache_key_ignores_benchmark_noise() {
        let a = base(hw(&["avx2"], 10_000.0));
        let b = base(hw(&["avx2"], 10_100.0));
        assert_eq!(compute_cache_key(&a), compute_cache_key(&b));
    }

    #[test]
    fn test_cache_key_changes_with_every_input() {
        let k = compute_cache_key(&base(hw(&["avx2"], 1.0)));
        type Mutation = Box<dyn Fn(&mut CacheKeyInput)>;
        let variants: Vec<Mutation> = vec![
            Box::new(|i| i.backend = "c"),
            Box::new(|i| i.tool_versions = "rustc 1.0.1"),
            Box::new(|i| i.job_type = "pgo_optimize"),
            Box::new(|i| i.pgo_profile_sha256 = Some("ff")),
            Box::new(|i| i.project = "https://example.com/q.git"),
            Box::new(|i| i.resolved_commit = "1111111111111111111111111111111111111111"),
            // A bandwidth-dependent koval.toml rule shows up as different flags.
            Box::new(|i| i.rustflags = "-C target-cpu=native -C opt-level=3"),
            Box::new(|i| i.features = vec!["a"]),
            Box::new(|i| {
                i.env.insert("FOO", "1");
            }),
            Box::new(|i| i.hardware = normalize_hardware(&hw(&[], 1.0))),
            Box::new(|i| i.target = Some("i686-unknown-linux-musl")),
            Box::new(|i| i.target = Some("")),
            Box::new(|i| i.binary = Some("server")),
            Box::new(|i| i.binary = Some("")),
            Box::new(|i| i.package = Some("server")),
            Box::new(|i| i.cmake_args = vec!["-DA=1"]),
            Box::new(|i| i.swarog = "enable=Auto;plugin=none"),
            Box::new(|i| i.submodules = "3rdparty/x|https://example.com/x|1111111111111111111111111111111111111111"),
            Box::new(|i| i.time_travel = "run=[\"t\"];at=2147483640;on_failure=error;timeout=60"),
            Box::new(|i| i.swarog_ext = "link=[\"ct-memcmp\"]"),
        ];
        for (n, f) in variants.iter().enumerate() {
            let mut i = base(hw(&["avx2"], 1.0));
            f(&mut i);
            assert_ne!(k, compute_cache_key(&i), "variant {} did not change the key", n);
        }
    }

    #[test]
    fn test_cache_key_changes_with_the_server_build() {
        let input = base(hw(&["avx2"], 1.0));
        assert_ne!(cache_key_for("server=a", &input), cache_key_for("server=b", &input));
    }

    #[test]
    fn test_cache_key_ignores_what_the_probe_says_about_its_run() {
        let mut p = hw(&[], 0.0);
        p.probe = Some(schema::ProbeReport {
            version: 2,
            level: "full".into(),
            piece_sizes: vec![schema::PieceSize { job: "seq".into(), threads: 1, bytes: 32768, worst_ratio: None }],
            bandwidth: vec![schema::LevelBandwidth { level: "l1".into(), threads: 1, read_mbs: 1.0, ..Default::default() }],
            ..Default::default()
        });
        assert_eq!(compute_cache_key(&base(hw(&[], 0.0))), compute_cache_key(&base(p)));
    }

    #[test]
    fn test_cache_key_ignores_the_current_pcie_link() {
        let gpu = |link: &str| {
            let mut p = hw(&[], 0.0);
            p.gpu.devices = vec![schema::VulkanDeviceProfile { name: "g".into(), pcie_info: Some(link.into()), ..Default::default() }];
            base(p)
        };
        assert_eq!(compute_cache_key(&gpu("PCIe Link: x16 @ 8.0 GT/s PCIe")), compute_cache_key(&gpu("PCIe Link: x16 @ 2.5 GT/s PCIe")));
    }

    #[test]
    fn test_cache_key_covers_cache_sizes_only_with_the_option_on() {
        let mut with_caches = hw(&[], 0.0);
        with_caches.cpu.caches = Some(vec![schema::CacheInfo { level: 1, kind: "data".into(), size_bytes: 32768, ..Default::default() }]);
        let a = base(hw(&[], 0.0));
        let b = base(with_caches.clone());
        assert_eq!(compute_cache_key(&a), compute_cache_key(&b), "option off: not in the key");
        let flags = format!("-O2 {}", crate::cachedefs::c_defines(&with_caches.cpu).join(" "));
        let mut c = base(hw(&[], 0.0));
        c.rustflags = &flags;
        assert_ne!(compute_cache_key(&a), compute_cache_key(&c));
        let env = crate::cachedefs::rust_env(&with_caches.cpu);
        let mut d = base(hw(&[], 0.0));
        d.env = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_ne!(compute_cache_key(&a), compute_cache_key(&d));
    }

    #[test]
    fn test_cache_key_depends_on_build_options() {
        let base = base(hw(&["avx2"], 1.0));
        let mut with = base.clone();
        with.options = "{\"make\":[\"A=1\"]}";
        assert_ne!(compute_cache_key(&base), compute_cache_key(&with));
    }

    #[test]
    fn test_cache_key_depends_on_cmake_args_and_their_order() {
        let key = |args: Vec<&'static str>| {
            let mut i = base(hw(&["avx2"], 1.0));
            i.cmake_args = args;
            compute_cache_key(&i)
        };
        let none = key(vec![]);
        let a = key(vec!["-DA=1"]);
        let ab = key(vec!["-DA=1", "-DB=1"]);
        let ba = key(vec!["-DB=1", "-DA=1"]);
        assert_ne!(none, a);
        assert_ne!(a, ab);
        assert_ne!(ab, ba);
        assert_eq!(a, key(vec!["-DA=1"]));
        assert_ne!(a, key(vec!["-DA=0"]));
    }

    #[test]
    fn test_instrumented_builds_are_not_cacheable() {
        assert!(is_cacheable_job_type("standard"));
        assert!(is_cacheable_job_type("pgo_optimize"));
        assert!(!is_cacheable_job_type("pgo_instrument"));
    }
}
