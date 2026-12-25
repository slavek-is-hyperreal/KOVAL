//! Cache sizes of the target for the build (`[cache]` in `koval.toml`).
//!
//! Opt-in: `[cache] defines = true`. C/C++ then get the `-DCACHEPARAMS_*`
//! macros of the CPC-1 convention (`CACHEPARAMS_L1D_BYTES`, `_WAYS`, `_SHARERS`, ...); Rust gets
//! the same names as environment variables for `build.rs`. With GCC the
//! `l1-cache-size`, `l1-cache-line-size` and `l2-cache-size` params are added
//! as well (clang has no such params, so it never gets them). Only values the
//! profile knows are passed. The values land in the flags / environment, so
//! they are part of the build cache key exactly when the option is on.

use schema::CpuProfile;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize, Default)]
struct RawFile {
    cache: Option<RawTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTable {
    #[serde(default)]
    defines: bool,
}

/// Is `[cache] defines = true` set? Errors on unknown keys or wrong types.
pub fn parse_enabled(raw_toml: &str) -> Result<bool, String> {
    let f: RawFile = toml::from_str(raw_toml).map_err(|e| format!("koval.toml [cache]: {}", e.message()))?;
    Ok(f.cache.map(|t| t.defines).unwrap_or(false))
}

/// The names of the values, in ONE place: `PREFIX` + suffix (convention CPC-1,
/// `CACHEPARAMS_*`). Renaming the set is a change of `PREFIX` (plus the
/// literals in the tests, the fixture `tests/fixtures/c/make-cache/main.c` and
/// `docs/koval-toml.md`).
pub const PREFIX: &str = "CACHEPARAMS_";
const VERSION: &str = "VERSION";
const L1D: &str = "L1D_BYTES";
const L2: &str = "L2_BYTES";
const LINE: &str = "LINE_BYTES";
const PAD: &str = "PAD_BYTES";

/// `(suffix, value)` pairs, in a fixed order; a value the profile does not
/// know (or that is 0) is left out, never passed as 0. Caches of the measurement CPU only.
fn raw_values(cpu: &CpuProfile) -> Vec<(&'static str, u64)> {
    let mut v = Vec::new();
    for (level, bytes, ways, sharers) in [
        (1, L1D, "L1D_WAYS", "L1D_SHARERS"),
        (2, L2, "L2_WAYS", "L2_SHARERS"),
        (3, "L3_BYTES", "L3_WAYS", "L3_SHARERS"),
    ] {
        if let Some(c) = cpu.data_cache(level) {
            v.push((bytes, c.size_bytes));
            v.extend([(ways, c.associativity.map(u64::from)), (sharers, c.shared_cpus.map(u64::from))].into_iter().filter_map(|(k, x)| Some((k, x.filter(|&x| x > 0)?))));
        }
    }
    let line = cpu.data_cache(1).and_then(|c| c.line_size).or(cpu.cache_line_size).filter(|&l| l > 0);
    if let Some(l) = line {
        v.push((LINE, l));
        // x86 and AArch64 prefetch adjacent lines: 128 bytes avoid false sharing.
        let wide = cpu.flags.iter().any(|f| f == "sse2" || f == "asimd");
        v.push((PAD, if wide { l.max(128) } else { l }));
    }
    if !v.is_empty() {
        v.insert(0, (VERSION, 1));
    }
    v
}

/// `(full name, value)` pairs.
pub fn values(cpu: &CpuProfile) -> Vec<(String, u64)> {
    raw_values(cpu).into_iter().map(|(k, v)| (format!("{}{}", PREFIX, k), v)).collect()
}

/// `-D` flags for C/C++.
pub fn c_defines(cpu: &CpuProfile) -> Vec<String> {
    values(cpu).into_iter().map(|(k, v)| format!("-D{}={}", k, v)).collect()
}

/// GCC `--param` flags (KiB for the sizes, bytes for the line).
pub fn gcc_params(cpu: &CpuProfile) -> Vec<String> {
    let mut v = Vec::new();
    for (k, x) in raw_values(cpu) {
        match k {
            L1D => v.push(format!("--param=l1-cache-size={}", x / 1024)),
            LINE => v.push(format!("--param=l1-cache-line-size={}", x)),
            L2 => v.push(format!("--param=l2-cache-size={}", x / 1024)),
            _ => {}
        }
    }
    v
}

/// Environment variables for Rust builds.
pub fn rust_env(cpu: &CpuProfile) -> Vec<(String, String)> {
    values(cpu).into_iter().map(|(k, v)| (k, v.to_string())).collect()
}

fn is_tool(v: Option<&String>, default: &str, gcc: &str) -> bool {
    let s = v.map(|s| s.as_str()).unwrap_or(default);
    let base = s.rsplit('/').next().unwrap_or(s);
    base.contains(gcc) && !base.contains("clang")
}

/// Do both the C and the C++ compiler of this build come from GCC? They share
/// one flag list, so `--param` is passed only when both are GCC. `env` is the
/// project's `env`; without `CC`/`CXX` the guest uses gcc, clang for PGO jobs.
pub fn uses_gcc(env: &HashMap<String, String>, pgo: bool) -> bool {
    let (cc, cxx) = if pgo { ("clang", "clang++") } else { ("gcc", "g++") };
    is_tool(env.get("CC"), cc, "gcc") && is_tool(env.get("CXX"), cxx, "g++")
}

/// Adds the C/C++ flags to `cflags` (before the caller computes the cache key).
pub fn apply_c(cpu: &CpuProfile, env: &HashMap<String, String>, pgo: bool, cflags: &mut Vec<String>) {
    cflags.extend(c_defines(cpu));
    if uses_gcc(env, pgo) {
        cflags.extend(gcc_params(cpu));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schema::CacheInfo;

    fn ci(level: u8, kind: &str, size: u64, line: Option<u64>) -> CacheInfo {
        CacheInfo { level, kind: kind.into(), size_bytes: size, line_size: line, ..Default::default() }
    }
    fn cpu() -> CpuProfile {
        CpuProfile {
            flags: vec!["sse2".into()],
            caches: Some(vec![
                ci(1, "instruction", 16384, Some(64)),
                CacheInfo { associativity: Some(8), shared_cpus: Some(2), ..ci(1, "data", 32768, Some(64)) },
                CacheInfo { shared_cpus: Some(2), ..ci(2, "unified", 1 << 20, Some(64)) },
                CacheInfo { shared_cpus: Some(16), ..ci(3, "unified", 32 << 20, Some(64)) },
            ]),
            ..Default::default()
        }
    }
    fn env(cc: Option<&str>, cxx: Option<&str>) -> HashMap<String, String> {
        let mut e = HashMap::new();
        if let Some(c) = cc { e.insert("CC".into(), c.into()); }
        if let Some(c) = cxx { e.insert("CXX".into(), c.into()); }
        e
    }

    #[test]
    fn koval_toml_validation() {
        assert_eq!(parse_enabled(""), Ok(false));
        assert_eq!(parse_enabled("[cache]\n"), Ok(false));
        assert_eq!(parse_enabled("[cache]\ndefines = true\n"), Ok(true));
        assert_eq!(parse_enabled("[cache]\ndefines = false\n"), Ok(false));
        assert!(parse_enabled("[cache]\ndefine = true\n").unwrap_err().contains("define"));
        assert!(parse_enabled("[cache]\ndefines = \"yes\"\n").is_err());
        assert_eq!(parse_enabled("[[rules]]\nmin_cores = 2\n"), Ok(false));
    }

    const DEFS: [&str; 15] = [
        "-DCACHEPARAMS_VERSION=1", "-DCACHEPARAMS_L1D_BYTES=32768", "-DCACHEPARAMS_L1D_WAYS=8", "-DCACHEPARAMS_L1D_SHARERS=2",
        "-DCACHEPARAMS_L2_BYTES=1048576", "-DCACHEPARAMS_L2_SHARERS=2", "-DCACHEPARAMS_L3_BYTES=33554432", "-DCACHEPARAMS_L3_SHARERS=16",
        "-DCACHEPARAMS_LINE_BYTES=64", "-DCACHEPARAMS_PAD_BYTES=128", "", "", "", "", "",
    ];

    #[test]
    fn gcc_flags_exact() {
        let mut f = vec!["-O2".to_string()];
        apply_c(&cpu(), &env(None, None), false, &mut f);
        let mut want = vec!["-O2"];
        want.extend(DEFS.iter().filter(|d| !d.is_empty()));
        want.extend(["--param=l1-cache-size=32", "--param=l2-cache-size=1024", "--param=l1-cache-line-size=64"]);
        assert_eq!(f, want);
    }

    #[test]
    fn clang_gets_no_params() {
        let want: Vec<&str> = DEFS.iter().copied().filter(|d| !d.is_empty()).collect();
        for (e, pgo) in [(env(Some("clang"), Some("clang++")), false), (env(None, None), true), (env(Some("gcc"), Some("clang++")), false), (env(Some("cc"), Some("c++")), false)] {
            let mut f = vec![];
            apply_c(&cpu(), &e, pgo, &mut f);
            assert_eq!(f, want, "{:?} pgo={}", e, pgo);
        }
        assert!(uses_gcc(&env(Some("/usr/bin/x86_64-linux-gnu-gcc-13"), Some("g++-13")), true));
    }

    #[test]
    fn rust_env_exact_and_partial_profiles() {
        let want: Vec<(String, String)> = DEFS.iter().filter(|d| !d.is_empty())
            .map(|d| d[2..].split_once('=').map(|(k, v)| (k.to_string(), v.to_string())).unwrap()).collect();
        assert_eq!(rust_env(&cpu()), want);
        // Old profile: nothing known except the line size; unknown values are left out, never 0.
        let old = CpuProfile { cache_line_size: Some(64), ..Default::default() };
        assert_eq!(c_defines(&old), ["-DCACHEPARAMS_VERSION=1", "-DCACHEPARAMS_LINE_BYTES=64", "-DCACHEPARAMS_PAD_BYTES=64"]);
        assert!(c_defines(&CpuProfile::default()).is_empty());
        assert!(gcc_params(&CpuProfile::default()).is_empty());
        // No L3 (small CPU): no L3 values.
        let mut c = cpu();
        c.caches.as_mut().unwrap().pop();
        assert!(!c_defines(&c).iter().any(|d| d.contains("L3")));
    }
}
