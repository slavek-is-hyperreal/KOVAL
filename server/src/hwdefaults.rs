//! Default hardware rules.
//!
//! A project does not have to ship a `koval.toml` to benefit from the target
//! machine: the server derives a conservative set of CPU features from the
//! probe's hardware profile and turns them into compiler flags. The module is
//! deliberately split in two layers:
//!
//! 1. [`cpu_features`] is backend neutral: probe flag names in, canonical
//!    [`CpuFeature`]s out (allow-list only, prerequisites enforced).
//! 2. [`rustflags`] maps the features to Rust/LLVM flags. Other backends
//!    (C/C++ `-m...`) can add their own mapping from the same list.
//!
//! Only features that the probe reports are enabled, and never
//! `target-cpu=native`: the build host (the microVM host) is not the target
//! machine. Nothing here changes numeric results. Rust never contracts
//! `a * b + c` into an FMA on its own (only an explicit `mul_add` does), and
//! LLVM does not reassociate floating point without fast-math, so enabling
//! `fma`, `avx2` or `avx512*` changes speed only, not output.

use schema::HardwareProfile;

/// Instruction-set families the defaults know about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    X86,
    Aarch64,
}

/// A CPU feature, named canonically (LLVM spelling, which is also what Rust
/// accepts in `-C target-feature`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CpuFeature {
    Sse3,
    Ssse3,
    Sse41,
    Sse42,
    Popcnt,
    Avx,
    Avx2,
    Fma,
    F16c,
    Bmi1,
    Bmi2,
    Lzcnt,
    Movbe,
    Aes,
    Pclmulqdq,
    Sha,
    Avx512f,
    Avx512bw,
    Avx512cd,
    Avx512dq,
    Avx512vl,
    // aarch64
    Neon,
    Crc,
    ArmAes,
    Sha2,
    Dotprod,
}

impl CpuFeature {
    /// Canonical (LLVM) name.
    pub fn name(self) -> &'static str {
        use CpuFeature::*;
        match self {
            Sse3 => "sse3",
            Ssse3 => "ssse3",
            Sse41 => "sse4.1",
            Sse42 => "sse4.2",
            Popcnt => "popcnt",
            Avx => "avx",
            Avx2 => "avx2",
            Fma => "fma",
            F16c => "f16c",
            Bmi1 => "bmi1",
            Bmi2 => "bmi2",
            Lzcnt => "lzcnt",
            Movbe => "movbe",
            Aes | ArmAes => "aes",
            Pclmulqdq => "pclmulqdq",
            Sha => "sha",
            Avx512f => "avx512f",
            Avx512bw => "avx512bw",
            Avx512cd => "avx512cd",
            Avx512dq => "avx512dq",
            Avx512vl => "avx512vl",
            Neon => "neon",
            Crc => "crc",
            Sha2 => "sha2",
            Dotprod => "dotprod",
        }
    }

    fn family(self) -> Family {
        use CpuFeature::*;
        match self {
            Neon | Crc | ArmAes | Sha2 | Dotprod => Family::Aarch64,
            _ => Family::X86,
        }
    }

    /// Features that must also be present for this one to be safe to enable.
    fn requires(self) -> &'static [CpuFeature] {
        use CpuFeature::*;
        match self {
            Ssse3 => &[Sse3],
            Sse41 => &[Ssse3],
            Sse42 => &[Sse41],
            Avx => &[Sse42],
            Avx2 | Fma | F16c => &[Avx],
            Bmi2 => &[Bmi1],
            Avx512f => &[Avx2, Fma],
            Avx512bw | Avx512cd | Avx512dq | Avx512vl => &[Avx512f],
            ArmAes | Sha2 | Dotprod | Crc => &[Neon],
            _ => &[],
        }
    }
}

/// Probe flag name (`/proc/cpuinfo` spelling) to feature. Allow-list: anything
/// not listed here is ignored.
fn from_probe_flag(family: Family, flag: &str) -> Option<CpuFeature> {
    use CpuFeature::*;
    Some(match (family, flag) {
        (Family::X86, "pni") | (Family::X86, "sse3") => Sse3,
        (Family::X86, "ssse3") => Ssse3,
        (Family::X86, "sse4_1") | (Family::X86, "sse4.1") => Sse41,
        (Family::X86, "sse4_2") | (Family::X86, "sse4.2") => Sse42,
        (Family::X86, "popcnt") => Popcnt,
        (Family::X86, "avx") => Avx,
        (Family::X86, "avx2") => Avx2,
        (Family::X86, "fma") => Fma,
        (Family::X86, "f16c") => F16c,
        (Family::X86, "bmi1") => Bmi1,
        (Family::X86, "bmi2") => Bmi2,
        (Family::X86, "abm") | (Family::X86, "lzcnt") => Lzcnt,
        (Family::X86, "movbe") => Movbe,
        (Family::X86, "aes") => Aes,
        (Family::X86, "pclmulqdq") => Pclmulqdq,
        (Family::X86, "sha") | (Family::X86, "sha_ni") => Sha,
        (Family::X86, "avx512f") => Avx512f,
        (Family::X86, "avx512bw") => Avx512bw,
        (Family::X86, "avx512cd") => Avx512cd,
        (Family::X86, "avx512dq") => Avx512dq,
        (Family::X86, "avx512vl") => Avx512vl,
        (Family::Aarch64, "asimd") | (Family::Aarch64, "neon") => Neon,
        (Family::Aarch64, "crc32") | (Family::Aarch64, "crc") => Crc,
        (Family::Aarch64, "aes") => ArmAes,
        (Family::Aarch64, "sha2") => Sha2,
        (Family::Aarch64, "asimddp") | (Family::Aarch64, "dotprod") => Dotprod,
        _ => return None,
    })
}

/// Family of a target triple (`x86_64-unknown-linux-gnu`, `aarch64-...`).
/// `None` for architectures without defaults.
pub fn family_of_triple(triple: &str) -> Option<Family> {
    let arch = triple.split('-').next()?;
    match arch {
        "x86_64" | "x86_64h" | "i686" | "i586" | "i386" => Some(Family::X86),
        "aarch64" | "arm64" | "aarch64_be" => Some(Family::Aarch64),
        _ => None,
    }
}

/// The probe does not record the architecture, so infer it from the flags:
/// `sse2`/`lm` are always present on x86-64, `asimd`/`neon` on aarch64.
pub fn profile_family(profile: &HardwareProfile) -> Option<Family> {
    let has = |n: &str| profile.cpu.flags.iter().any(|f| f == n);
    if has("sse2") || has("lm") || has("fpu") && has("mmx") {
        Some(Family::X86)
    } else if has("asimd") || has("neon") {
        Some(Family::Aarch64)
    } else {
        None
    }
}

/// Architecture of the machine that runs the builds, used when a job has no
/// explicit `target`. (A job without a target is compiled for the build host,
/// not for the profile's machine, so this is not "profile = host".)
pub(crate) fn build_host_family() -> Option<Family> {
    match std::env::consts::ARCH {
        "x86_64" | "x86" => Some(Family::X86),
        "aarch64" => Some(Family::Aarch64),
        _ => None,
    }
}

/// Canonical CPU features to enable for `target` (a triple; `None` means the
/// build host's own architecture). Empty when the profile's architecture does
/// not match the target's, so an x86 profile never leaks x86 flags into an
/// aarch64 build. The result is sorted and deduplicated, so it is stable.
pub fn cpu_features(profile: &HardwareProfile, target: Option<&str>) -> Vec<CpuFeature> {
    let target_family = match target {
        Some(t) => family_of_triple(t),
        None => build_host_family(),
    };
    let (Some(tf), Some(pf)) = (target_family, profile_family(profile)) else {
        return Vec::new();
    };
    if tf != pf {
        return Vec::new();
    }
    let mut found: Vec<CpuFeature> = profile
        .cpu
        .flags
        .iter()
        .filter_map(|f| from_probe_flag(tf, f))
        .filter(|f| f.family() == tf)
        .collect();
    found.sort();
    found.dedup();
    // Drop features whose prerequisites are missing (e.g. a hypervisor that
    // masks avx but leaks avx2). Iterate to a fixed point.
    loop {
        let before = found.len();
        let snapshot = found.clone();
        found.retain(|f| f.requires().iter().all(|r| snapshot.contains(r)));
        if found.len() == before {
            break;
        }
    }
    found
}

/// Rust flags (as separate tokens) for the given features: one explicit
/// `-C target-feature=+a,+b` list, or nothing.
pub fn rustflags(features: &[CpuFeature]) -> Vec<String> {
    if features.is_empty() {
        return Vec::new();
    }
    let list: Vec<String> = features.iter().map(|f| format!("+{}", f.name())).collect();
    vec!["-C".to_string(), format!("target-feature={}", list.join(","))]
}

/// Default rustflags for a job, or an empty list.
pub fn default_rustflags(profile: &HardwareProfile, target: Option<&str>) -> Vec<String> {
    rustflags(&cpu_features(profile, target))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn profile(flags: &[&str]) -> HardwareProfile {
        let mut p = HardwareProfile::default();
        p.cpu.flags = flags.iter().map(|s| s.to_string()).collect();
        p
    }

    pub const IVY: &[&str] = &[
        "fpu", "mmx", "sse", "sse2", "lm", "pni", "pclmulqdq", "ssse3", "sse4_1", "sse4_2", "popcnt",
        "aes", "xsave", "avx", "f16c", "rdrand", "fsgsbase", "smep", "erms", "xsaveopt", "vmx",
    ];
    pub const HASWELL: &[&str] = &[
        "fpu", "mmx", "sse", "sse2", "lm", "pni", "pclmulqdq", "ssse3", "fma", "sse4_1", "sse4_2",
        "movbe", "popcnt", "aes", "xsave", "avx", "f16c", "avx2", "bmi1", "bmi2", "abm",
    ];

    fn names(p: &HardwareProfile, t: Option<&str>) -> Vec<&'static str> {
        cpu_features(p, t).into_iter().map(|f| f.name()).collect()
    }

    #[test]
    fn ivy_bridge_profile_file_gets_avx_but_not_avx2() {
        // A real probe profile can be supplied via KOVAL_TEST_PROFILE.
        let Some(path) = std::env::var_os("KOVAL_TEST_PROFILE") else {
            eprintln!("skipped: set KOVAL_TEST_PROFILE to a probe JSON of an Ivy Bridge machine");
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            eprintln!("skipped: {:?} not readable", path);
            return;
        };
        let p: HardwareProfile = serde_json::from_str(&text).unwrap();
        let n = names(&p, Some("x86_64-unknown-linux-gnu"));
        for want in ["sse3", "ssse3", "sse4.1", "sse4.2", "popcnt", "avx", "f16c", "aes", "pclmulqdq"] {
            assert!(n.contains(&want), "missing {want}: {n:?}");
        }
        for no in ["avx2", "fma", "bmi1", "bmi2", "lzcnt"] {
            assert!(!n.contains(&no), "unexpected {no}: {n:?}");
        }
    }

    #[test]
    fn ivy_bridge_exact_flags() {
        let f = default_rustflags(&profile(IVY), Some("x86_64-unknown-linux-gnu"));
        assert_eq!(
            f,
            vec!["-C", "target-feature=+sse3,+ssse3,+sse4.1,+sse4.2,+popcnt,+avx,+f16c,+aes,+pclmulqdq"]
        );
    }

    #[test]
    fn haswell_gets_avx2_fma_bmi() {
        let n = names(&profile(HASWELL), Some("x86_64-unknown-linux-gnu"));
        for want in ["avx2", "fma", "bmi1", "bmi2", "lzcnt", "movbe"] {
            assert!(n.contains(&want), "missing {want}: {n:?}");
        }
    }

    #[test]
    fn cross_arch_target_gets_no_x86_features() {
        let p = profile(HASWELL);
        assert!(cpu_features(&p, Some("aarch64-unknown-linux-gnu")).is_empty());
        assert!(default_rustflags(&p, Some("armv7-unknown-linux-gnueabihf")).is_empty());
        assert!(default_rustflags(&p, Some("riscv64gc-unknown-linux-gnu")).is_empty());
    }

    #[test]
    fn aarch64_profile_maps_arm_features_and_not_x86_target() {
        let p = profile(&["fp", "asimd", "aes", "pmull", "sha1", "sha2", "crc32", "asimddp", "atomics"]);
        let n = names(&p, Some("aarch64-unknown-linux-gnu"));
        assert_eq!(n, vec!["neon", "crc", "aes", "sha2", "dotprod"]);
        assert!(cpu_features(&p, Some("x86_64-unknown-linux-gnu")).is_empty());
    }

    #[test]
    fn unknown_flags_are_ignored() {
        let p = profile(&["sse2", "lm", "totally_made_up", "avx512_vnni", "rdrand", "sse4_2"]);
        // sse4.2 without ssse3/sse4.1/sse3 is dropped by the prerequisite check.
        assert!(names(&p, Some("x86_64-unknown-linux-gnu")).is_empty());
        let p = profile(&["sse2", "lm", "pni", "made_up", "popcnt"]);
        assert_eq!(names(&p, Some("x86_64-unknown-linux-gnu")), vec!["sse3", "popcnt"]);
    }

    #[test]
    fn inconsistent_flags_lose_dependents() {
        // avx2 reported without avx (masked by a hypervisor): drop it.
        let p = profile(&["sse2", "lm", "pni", "ssse3", "sse4_1", "sse4_2", "avx2", "fma"]);
        let n = names(&p, Some("x86_64-unknown-linux-gnu"));
        assert!(!n.contains(&"avx2") && !n.contains(&"fma"), "{n:?}");
    }

    #[test]
    fn empty_or_unrecognised_architecture_gives_nothing() {
        assert!(cpu_features(&HardwareProfile::default(), Some("x86_64-unknown-linux-gnu")).is_empty());
    }
}
