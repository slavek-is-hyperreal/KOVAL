//! SWARog in C/C++ builds: policy, target features, guest environment,
//! the host-side ISA scan of returned binaries, and the build metadata.
//!
//! Design: `swarog/docs/koval-integration.md`. In short:
//!
//! - `[swarog] enable = "auto"` (default): build as before (no SWARog); the
//!   host scans the returned binaries against the target profile; only when
//!   they contain instructions the target lacks is the project rebuilt once
//!   with SWARog. A build whose binaries fit the target is never changed;
//!   one that does not fit and cannot be fixed fails (`KV-B0002`) unless
//!   `on_violation = "warn"`.
//! - `enable = true`: always build with SWARog (clang + the pass plugin).
//! - `enable = false`: no SWARog and no scan (the behaviour before SWARog).
//!
//! The guest is untrusted: the verdict on a binary comes from the host scan
//! (`scan_elf`), never from anything the guest reports. The per-module
//! reports the pass writes in the guest are recorded as guest claims.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use schema::HardwareProfile;
use serde::{Deserialize, Serialize};

use crate::hwdefaults::{self, CpuFeature, Family};

/// Paths inside the C/C++ guest image (`deploy/images/build-c-image.sh`).
pub const GUEST_CC: &str = "/usr/lib/koval/swarog/bin/cc";
pub const GUEST_CXX: &str = "/usr/lib/koval/swarog/bin/c++";
/// Image manifest of the plugin, read on the host from the trusted image.
pub const IMAGE_MANIFEST: &str = "etc/koval/swarog.json";
/// Subdirectory of the guest's output directory that carries the reports.
/// It never reaches the artifact archive (only top-level files are packed).
pub const REPORT_SUBDIR: &str = ".koval-swarog";

/// Error codes at the start of a failed job's message (catalogue:
/// `core/src/error.rs`).
pub const CODE_ISA: &str = "KV-B0002";
pub const CODE_FAILED: &str = "KV-B0003";

/// Opt-ins the pass knows (`SWAROG_ALLOW`); anything else is refused.
pub const OPT_INS: &[&str] = &["rtm-abort", "clflush-nop", "rdtscp-lfence", "aes-table", "fma-unfused"];

/// Limits on the guest-written reports (untrusted input).
const REPORT_MAX_FILES: usize = 20_000;
const REPORT_MAX_FILE_BYTES: u64 = 4 << 20;
const REPORT_MAX_TOTAL_BYTES: u64 = 64 << 20;
/// Largest file the scanner reads.
const SCAN_MAX_FILE_BYTES: u64 = 512 << 20;
/// Violations listed per binary in errors and metadata.
const SCAN_LIST_MAX: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Enable {
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnViolation {
    Error,
    Warn,
}

/// `[swarog]` of a `koval.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Policy {
    pub enable: Enable,
    /// Opt-ins, sorted and deduplicated; only from `koval.toml`.
    pub allow: Vec<String>,
    pub on_violation: OnViolation,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { enable: Enable::Auto, allow: Vec::new(), on_violation: OnViolation::Error }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawEnable {
    Bool(bool),
    Str(String),
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawTable {
    enable: Option<RawEnable>,
    allow: Option<Vec<String>>,
    on_violation: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawFile {
    swarog: Option<RawTable>,
}

/// Parses `[swarog]` (a second parse of `koval.toml`, like `[c]`). Defaults:
/// `enable = "auto"`, `on_violation = "error"`.
pub fn parse_policy(raw_toml: &str) -> Result<Policy, String> {
    let f: RawFile = toml::from_str(raw_toml).map_err(|e| format!("koval.toml [swarog]: {}", e.message()))?;
    let t = f.swarog.unwrap_or_default();
    let enable = match t.enable {
        None => Enable::Auto,
        Some(RawEnable::Bool(true)) => Enable::On,
        Some(RawEnable::Bool(false)) => Enable::Off,
        Some(RawEnable::Str(s)) if s == "auto" => Enable::Auto,
        Some(RawEnable::Str(s)) => return Err(format!("koval.toml [swarog] enable: expected true, false or \"auto\", not {:?}", s)),
    };
    let mut allow = t.allow.unwrap_or_default();
    for a in &allow {
        if !OPT_INS.contains(&a.as_str()) {
            return Err(format!("koval.toml [swarog] allow: unknown opt-in {:?} (known: {})", a, OPT_INS.join(", ")));
        }
    }
    allow.sort();
    allow.dedup();
    let on_violation = match t.on_violation.as_deref() {
        None | Some("error") => OnViolation::Error,
        Some("warn") => OnViolation::Warn,
        Some(o) => return Err(format!("koval.toml [swarog] on_violation: expected \"error\" or \"warn\", not {:?}", o)),
    };
    if enable == Enable::Off && (!allow.is_empty() || t.on_violation.is_some()) {
        return Err("koval.toml [swarog]: allow and on_violation need SWARog enabled (enable = false)".to_string());
    }
    Ok(Policy { enable, allow, on_violation })
}

// ---------------------------------------------------------------------------
// Target features
// ---------------------------------------------------------------------------

/// Probe flag, LLVM feature name, prerequisites (LLVM names). Features the
/// CPU can execute beyond the default `-m` set of `hwdefaults`: system
/// instructions and newer SIMD extensions. They do not change what the
/// compiler is asked to use; they make SWARog keep an intrinsic native when
/// the target has it (e.g. `_rdrand32_step` on an Ivy Bridge).
const EXTRA_FEATURES: &[(&str, &str, &[&str])] = &[
    ("rdrand", "rdrnd", &[]),
    ("rdseed", "rdseed", &[]),
    ("xsave", "xsave", &[]),
    ("xsaveopt", "xsaveopt", &["xsave"]),
    ("xsavec", "xsavec", &["xsave"]),
    ("xsaves", "xsaves", &["xsave"]),
    ("fsgsbase", "fsgsbase", &[]),
    ("cx16", "cx16", &[]),
    ("lahf_lm", "sahf", &[]),
    ("adx", "adx", &[]),
    ("clflushopt", "clflushopt", &[]),
    ("clwb", "clwb", &[]),
    ("rtm", "rtm", &[]),
    ("3dnowprefetch", "prfchw", &[]),
    ("rdpid", "rdpid", &[]),
    ("movdiri", "movdiri", &[]),
    ("movdir64b", "movdir64b", &[]),
    ("invpcid", "invpcid", &[]),
    ("gfni", "gfni", &["sse2"]),
    ("vaes", "vaes", &["aes", "avx"]),
    ("vpclmulqdq", "vpclmulqdq", &["pclmul", "avx"]),
    ("avx_vnni", "avxvnni", &["avx2"]),
    ("avx512ifma", "avx512ifma", &["avx512f"]),
    ("avx512vbmi", "avx512vbmi", &["avx512bw"]),
    ("avx512_vbmi2", "avx512vbmi2", &["avx512bw"]),
    ("avx512_vnni", "avx512vnni", &["avx512f"]),
    ("avx512_bitalg", "avx512bitalg", &["avx512bw"]),
    ("avx512_vpopcntdq", "avx512vpopcntdq", &["avx512f"]),
    ("avx512_bf16", "avx512bf16", &["avx512bw"]),
    ("avx512_fp16", "avx512fp16", &["avx512bw", "avx512dq", "avx512vl"]),
];

/// LLVM spelling of a `hwdefaults` feature (the `-m` set uses GCC/LLVM
/// names that differ in two places).
fn llvm_name(f: CpuFeature) -> &'static str {
    match f {
        CpuFeature::Bmi1 => "bmi",
        CpuFeature::Pclmulqdq => "pclmul",
        other => other.name(),
    }
}

/// The ISA features of the target in LLVM spelling, sorted: the default
/// hardware features (`hwdefaults::cpu_features`, the set the compiler gets
/// as `-m` flags) plus `EXTRA_FEATURES` the profile reports. Baseline x86-64
/// features (sse, sse2, cmov, cx8, fxsr, mmx) come from the CPU name
/// `x86-64`. Empty when the target or profile is not x86.
pub fn target_features(profile: &HardwareProfile, target: Option<&str>) -> Vec<String> {
    let base = hwdefaults::cpu_features(profile, target);
    if base.is_empty() && hwdefaults::profile_family(profile) != Some(Family::X86) {
        return Vec::new();
    }
    if let Some(t) = target {
        if hwdefaults::family_of_triple(t) != Some(Family::X86) {
            return Vec::new();
        }
    }
    let mut set: BTreeSet<String> = base.iter().map(|f| llvm_name(*f).to_string()).collect();
    set.insert("sse2".to_string());
    let has = |n: &str| profile.cpu.flags.iter().any(|f| f == n);
    loop {
        let before = set.len();
        for (probe, llvm, needs) in EXTRA_FEATURES {
            if has(probe) && needs.iter().all(|n| set.contains(*n)) {
                set.insert(llvm.to_string());
            }
        }
        if set.len() == before {
            break;
        }
    }
    // LLVM selects the CRC32 instruction under its own `crc32` feature, which
    // every SSE4.2 CPU has; without it SWARog lowers CRC32 in software
    // (correct, but slower).
    if set.contains("sse4.2") {
        set.insert("crc32".to_string());
    }
    set.remove("sse2");
    set.into_iter().collect()
}

/// `SWAROG_TARGET_FEATURES` value: `+a,+b,...` (baseline x86-64 comes from
/// `SWAROG_TARGET_CPU=x86-64`).
pub fn features_env(features: &[String]) -> String {
    features.iter().map(|f| format!("+{}", f)).collect::<Vec<_>>().join(",")
}

// ---------------------------------------------------------------------------
// Plugin identity (from the trusted image)
// ---------------------------------------------------------------------------

/// `/etc/koval/swarog.json` of the C image, written by the image build.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginIdentity {
    pub swarog_version: String,
    pub commit: String,
    pub llvm_version: String,
    pub plugin_path: String,
    pub plugin_sha256: String,
    #[serde(default)]
    pub smoke_test: String,
}

impl PluginIdentity {
    pub fn cache_string(&self) -> String {
        format!(
            "swarog={};commit={};llvm={};sha256={}",
            self.swarog_version, self.commit, self.llvm_version, self.plugin_sha256
        )
    }
}

/// Reads the plugin manifest out of the squashfs image with `unsquashfs`
/// (the image is trusted; nothing from the guest is used). `Ok(None)` when
/// the image has no SWARog. Cached per (path, size, mtime).
pub fn plugin_identity(rootfs: &Path) -> Result<Option<PluginIdentity>, String> {
    use std::sync::{Mutex, OnceLock};
    type Key = (std::path::PathBuf, u64, std::time::SystemTime);
    type Entries = BTreeMap<String, (Key, Option<PluginIdentity>)>;
    static CACHE: OnceLock<Mutex<Entries>> = OnceLock::new();
    let m = std::fs::metadata(rootfs).map_err(|e| format!("{}: {}", rootfs.display(), e))?;
    let key: Key = (rootfs.to_path_buf(), m.len(), m.modified().map_err(|e| e.to_string())?);
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    let ks = rootfs.to_string_lossy().to_string();
    if let Some((k, v)) = cache.lock().unwrap().get(&ks) {
        if *k == key {
            return Ok(v.clone());
        }
    }
    let tool = ["/usr/bin/unsquashfs", "/usr/sbin/unsquashfs", "/bin/unsquashfs"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .ok_or("unsquashfs (squashfs-tools) is needed on the host to read the SWARog manifest of the C image")?;
    let out = std::process::Command::new(tool)
        .arg("-cat")
        .arg(rootfs)
        .arg(IMAGE_MANIFEST)
        .output()
        .map_err(|e| format!("unsquashfs: {}", e))?;
    let v = if out.status.success() && !out.stdout.is_empty() {
        let id: PluginIdentity = serde_json::from_slice(&out.stdout)
            .map_err(|e| format!("C image {}: bad {}: {}", rootfs.display(), IMAGE_MANIFEST, e))?;
        Some(id)
    } else {
        None
    };
    cache.lock().unwrap().insert(ks, (key, v.clone()));
    Ok(v)
}

// ---------------------------------------------------------------------------
// Plan of one job
// ---------------------------------------------------------------------------

/// What the worker does for one C/C++ job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub policy: Policy,
    /// Scan the returned binaries on the host (x86 targets, SWARog not off).
    pub scan: bool,
    /// Build with SWARog from the start (`enable = true`).
    pub first_with_swarog: bool,
    /// Target features in LLVM spelling (scan and pass).
    pub features: Vec<String>,
    /// The project sets `CC`/`CXX` itself; SWARog cannot be applied.
    pub compiler_overridden: Option<String>,
    pub plugin: Option<PluginIdentity>,
}

impl Plan {
    /// Text for the cache key: everything that decides what this job builds.
    pub fn cache_string(&self) -> String {
        format!(
            "enable={:?};allow={:?};on_violation={:?};scan={};features={:?};cc_override={:?};plugin={}",
            self.policy.enable,
            self.policy.allow,
            self.policy.on_violation,
            self.scan,
            self.features,
            self.compiler_overridden,
            self.plugin.as_ref().map(|p| p.cache_string()).unwrap_or_else(|| "none".to_string())
        )
    }

    /// True when a SWARog build can run at all in this image.
    pub fn can_apply(&self) -> Result<(), String> {
        if self.plugin.is_none() {
            return Err("the C/C++ build image has no SWARog plugin (rebuild it with deploy/images/build-c-image.sh)".to_string());
        }
        if let Some(cc) = &self.compiler_overridden {
            return Err(format!("koval.toml sets {} itself; SWARog needs the image's clang wrapper (remove it or set [swarog] enable = false)", cc));
        }
        if self.features.is_empty() {
            return Err("the target is not x86 or the hardware profile has no x86 features".to_string());
        }
        Ok(())
    }

    /// Guest environment for a SWARog build (`KOVAL_SWAROG=1` makes the
    /// guest script check the plugin and collect the reports).
    pub fn guest_env(&self) -> Vec<(String, String)> {
        let mut e = vec![
            ("KOVAL_SWAROG".to_string(), "1".to_string()),
            ("CC".to_string(), GUEST_CC.to_string()),
            ("CXX".to_string(), GUEST_CXX.to_string()),
            ("SWAROG_TARGET_CPU".to_string(), "x86-64".to_string()),
            ("SWAROG_TARGET_FEATURES".to_string(), features_env(&self.features)),
        ];
        if !self.policy.allow.is_empty() {
            e.push(("SWAROG_ALLOW".to_string(), self.policy.allow.join(",")));
        }
        e
    }
}

/// Decides the plan. `env` is the project's build environment (for a
/// `CC`/`CXX` override), `pgo` whether this is a PGO job (no SWARog: the
/// profile of the instrumented build must match the optimized one, so the
/// auto retry would mix compilers; `enable = true` builds both with SWARog).
pub fn plan(
    policy: Policy,
    profile: &HardwareProfile,
    target: Option<&str>,
    env: &std::collections::HashMap<String, String>,
    plugin: Option<PluginIdentity>,
) -> Plan {
    let features = target_features(profile, target);
    let compiler_overridden = ["CC", "CXX"].iter().find(|k| env.contains_key(**k)).map(|k| k.to_string());
    let x86 = !features.is_empty();
    Plan {
        scan: policy.enable != Enable::Off && x86,
        first_with_swarog: policy.enable == Enable::On,
        features,
        compiler_overridden,
        plugin,
        policy,
    }
}

// ---------------------------------------------------------------------------
// Host-side ISA scan
// ---------------------------------------------------------------------------

/// Probe flag(s) that allow an instruction of an iced CPUID feature, or
/// `None` for the x86-64 baseline (always allowed), or `Some(&[])` for
/// features no supported target has (always a violation).
fn feature_flags(f: iced_x86::CpuidFeature) -> Option<&'static [&'static str]> {
    use iced_x86::CpuidFeature as C;
    Some(match f {
        // x86-64 baseline, and hint-space encodings that execute as NOPs on
        // CPUs without the feature (endbr64, rdssp/incssp, bnd/xacquire prefixes).
        C::INTEL8086 | C::INTEL186 | C::INTEL286 | C::INTEL386 | C::INTEL486 | C::X64 | C::CMOV | C::CX8 | C::FPU
        | C::FPU287 | C::FPU387 | C::FXSR | C::MMX | C::SSE | C::SSE2 | C::CPUID | C::MULTIBYTENOP | C::PAUSE
        | C::TSC | C::SYSCALL | C::CLFSH | C::SEP | C::MSR | C::RDPMC | C::CET_IBT | C::CET_SS | C::HLE | C::MPX => {
            return None
        }
        C::SSE3 => &["pni", "sse3"],
        C::SSSE3 => &["ssse3"],
        C::SSE4_1 => &["sse4_1", "sse4.1"],
        C::SSE4_2 => &["sse4_2", "sse4.2"],
        C::SSE4A => &["sse4a"],
        C::POPCNT => &["popcnt"],
        C::AVX => &["avx"],
        C::AVX2 => &["avx2"],
        C::FMA => &["fma"],
        C::FMA4 => &["fma4"],
        C::F16C => &["f16c"],
        C::BMI1 => &["bmi1"],
        C::BMI2 => &["bmi2"],
        C::LZCNT => &["abm", "lzcnt"],
        C::MOVBE => &["movbe"],
        C::AES => &["aes"],
        C::PCLMULQDQ => &["pclmulqdq"],
        C::SHA => &["sha_ni", "sha"],
        C::ADX => &["adx"],
        C::RDRAND => &["rdrand"],
        C::RDSEED => &["rdseed"],
        C::RDTSCP => &["rdtscp"],
        C::RDPID => &["rdpid"],
        C::XSAVE => &["xsave"],
        C::XSAVEOPT => &["xsaveopt"],
        C::XSAVEC => &["xsavec"],
        C::XSAVES => &["xsaves"],
        C::FSGSBASE => &["fsgsbase"],
        C::CMPXCHG16B => &["cx16"],
        C::CLFLUSHOPT => &["clflushopt"],
        C::CLWB => &["clwb"],
        C::RTM => &["rtm"],
        C::PREFETCHW => &["3dnowprefetch", "prefetchw"],
        C::MONITOR => &["monitor"],
        C::MOVDIRI => &["movdiri"],
        C::MOVDIR64B => &["movdir64b"],
        C::INVPCID => &["invpcid"],
        C::GFNI => &["gfni"],
        C::VAES => &["vaes"],
        C::VPCLMULQDQ => &["vpclmulqdq"],
        C::TBM => &["tbm"],
        C::XOP => &["xop"],
        C::AVX_VNNI => &["avx_vnni"],
        C::AVX512F => &["avx512f"],
        C::AVX512BW => &["avx512bw"],
        C::AVX512CD => &["avx512cd"],
        C::AVX512DQ => &["avx512dq"],
        C::AVX512VL => &["avx512vl"],
        C::AVX512_IFMA => &["avx512ifma"],
        C::AVX512_VBMI => &["avx512vbmi"],
        C::AVX512_VBMI2 => &["avx512_vbmi2"],
        C::AVX512_VNNI => &["avx512_vnni"],
        C::AVX512_BITALG => &["avx512_bitalg"],
        C::AVX512_VPOPCNTDQ => &["avx512_vpopcntdq"],
        C::AVX512_BF16 => &["avx512_bf16"],
        C::AVX512_FP16 => &["avx512_fp16"],
        C::AVX512_VP2INTERSECT => &["avx512_vp2intersect"],
        C::SERIALIZE => &["serialize"],
        C::WAITPKG => &["waitpkg"],
        _ => &[],
    })
}

/// One instruction the target cannot execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Violation {
    pub address: String,
    pub instruction: String,
    pub needs: Vec<String>,
    /// Nearest preceding function symbol, when the binary has a symbol table.
    pub function: Option<String>,
}

/// Result of scanning one file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ScanResult {
    pub file: String,
    pub instructions: u64,
    /// Number of instructions outside the target ISA.
    pub outside: u64,
    /// The first `SCAN_LIST_MAX` of them.
    pub violations: Vec<Violation>,
    /// Instructions outside the target, counted per mnemonic.
    pub by_mnemonic: BTreeMap<String, u64>,
    /// `tzcnt` encodings (F3 0F BC) on a target without BMI1: LLVM emits
    /// `rep bsf` this way for a nonzero input, where both agree. Reported,
    /// not counted as violations (as `swarog/tools/check-isa.sh` does).
    pub tzcnt_on_non_bmi: u64,
    /// Bytes in executable sections that do not decode (data in code).
    pub undecodable: u64,
}

fn rd16(b: &[u8], o: usize, le: bool) -> Option<u16> {
    let s: [u8; 2] = b.get(o..o + 2)?.try_into().ok()?;
    Some(if le { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) })
}
fn rd32(b: &[u8], o: usize, le: bool) -> Option<u32> {
    let s: [u8; 4] = b.get(o..o + 4)?.try_into().ok()?;
    Some(if le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) })
}
fn rd64(b: &[u8], o: usize, le: bool) -> Option<u64> {
    let s: [u8; 8] = b.get(o..o + 8)?.try_into().ok()?;
    Some(if le { u64::from_le_bytes(s) } else { u64::from_be_bytes(s) })
}

struct Section {
    addr: u64,
    off: usize,
    size: usize,
}

/// Executable sections and function symbols of an x86 ELF file. `None` for
/// anything that is not an x86 or x86-64 ELF file.
/// Bitness, executable sections and (address, name) of function symbols.
type ElfInfo = (u32, Vec<Section>, Vec<(u64, String)>);

fn elf_sections(b: &[u8]) -> Option<ElfInfo> {
    if b.len() < 52 || &b[..4] != b"\x7fELF" {
        return None;
    }
    let is64 = match b[4] {
        1 => false,
        2 => true,
        _ => return None,
    };
    let le = b[5] == 1;
    let machine = rd16(b, 18, le)?;
    let bitness = match (machine, is64) {
        (62, true) => 64,
        (3, false) => 32,
        _ => return None,
    };
    let (shoff, shentsize, shnum) = if is64 {
        (rd64(b, 40, le)? as usize, rd16(b, 58, le)? as usize, rd16(b, 60, le)? as usize)
    } else {
        (rd32(b, 32, le)? as usize, rd16(b, 46, le)? as usize, rd16(b, 48, le)? as usize)
    };
    struct Sh {
        typ: u32,
        flags: u64,
        addr: u64,
        off: usize,
        size: usize,
        link: u32,
        entsize: usize,
    }
    let mut shs = Vec::new();
    for i in 0..shnum.min(65535) {
        let o = shoff.checked_add(i.checked_mul(shentsize)?)?;
        let sh = if is64 {
            Sh {
                typ: rd32(b, o + 4, le)?,
                flags: rd64(b, o + 8, le)?,
                addr: rd64(b, o + 16, le)?,
                off: rd64(b, o + 24, le)? as usize,
                size: rd64(b, o + 32, le)? as usize,
                link: rd32(b, o + 40, le)?,
                entsize: rd64(b, o + 56, le)? as usize,
            }
        } else {
            Sh {
                typ: rd32(b, o + 4, le)?,
                flags: rd32(b, o + 8, le)? as u64,
                addr: rd32(b, o + 12, le)? as u64,
                off: rd32(b, o + 16, le)? as usize,
                size: rd32(b, o + 20, le)? as usize,
                link: rd32(b, o + 24, le)?,
                entsize: rd32(b, o + 36, le)? as usize,
            }
        };
        shs.push(sh);
    }
    const SHT_PROGBITS: u32 = 1;
    const SHT_SYMTAB: u32 = 2;
    const SHF_EXECINSTR: u64 = 4;
    let mut secs = Vec::new();
    for s in &shs {
        if s.typ == SHT_PROGBITS && s.flags & SHF_EXECINSTR != 0 && s.off.checked_add(s.size)? <= b.len() {
            secs.push(Section { addr: s.addr, off: s.off, size: s.size });
        }
    }
    let mut syms = Vec::new();
    for s in shs.iter().filter(|s| s.typ == SHT_SYMTAB) {
        let strtab = shs.get(s.link as usize)?;
        let es = if s.entsize == 0 { if is64 { 24 } else { 16 } } else { s.entsize };
        let n = s.size / es;
        for i in 0..n.min(4_000_000) {
            let o = s.off + i * es;
            let (name, info, value) = if is64 {
                (rd32(b, o, le)?, *b.get(o + 4)?, rd64(b, o + 8, le)?)
            } else {
                (rd32(b, o, le)?, *b.get(o + 12)?, rd32(b, o + 4, le)? as u64)
            };
            if info & 0xf != 2 || value == 0 {
                continue; // STT_FUNC only
            }
            let start = strtab.off.checked_add(name as usize)?;
            let end = b.get(start..)?.iter().position(|c| *c == 0).map(|p| start + p)?;
            syms.push((value, String::from_utf8_lossy(&b[start..end]).to_string()));
        }
    }
    syms.sort();
    Some((bitness, secs, syms))
}

/// Scans one file against the target's probe flags. `Ok(None)` when it is
/// not an x86 ELF file (scripts, data).
pub fn scan_elf(path: &Path, profile_flags: &[String]) -> Result<Option<ScanResult>, String> {
    use iced_x86::{Decoder, DecoderOptions, Mnemonic};
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    if !meta.is_file() || meta.len() > SCAN_MAX_FILE_BYTES {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let Some((bitness, secs, syms)) = elf_sections(&bytes) else {
        return Ok(None);
    };
    let has = |names: &[&str]| names.iter().any(|n| profile_flags.iter().any(|f| f == n));
    let has_bmi1 = has(&["bmi1"]);
    let mut r = ScanResult {
        file: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        ..Default::default()
    };
    let mut fmt = iced_x86::FastFormatter::new();
    let mut text = String::new();
    for s in &secs {
        let code = &bytes[s.off..s.off + s.size];
        let mut d = Decoder::with_ip(bitness, code, s.addr, DecoderOptions::NONE);
        let mut ins = iced_x86::Instruction::default();
        while d.can_decode() {
            d.decode_out(&mut ins);
            if ins.is_invalid() {
                r.undecodable += 1;
                continue;
            }
            r.instructions += 1;
            let mut missing: Vec<String> = Vec::new();
            for f in ins.cpuid_features() {
                match feature_flags(*f) {
                    None => {}
                    Some(names) if !names.is_empty() && has(names) => {}
                    Some(_) => missing.push(format!("{:?}", f).to_ascii_lowercase()),
                }
            }
            if missing.is_empty() {
                continue;
            }
            if ins.mnemonic() == Mnemonic::Tzcnt && !has_bmi1 && missing == ["bmi1"] {
                r.tzcnt_on_non_bmi += 1;
                continue;
            }
            r.outside += 1;
            text.clear();
            fmt.format(&ins, &mut text);
            let mn = text.split_whitespace().next().unwrap_or("?").to_string();
            *r.by_mnemonic.entry(mn).or_insert(0) += 1;
            if r.violations.len() < SCAN_LIST_MAX {
                let ip = ins.ip();
                let idx = syms.partition_point(|(a, _)| *a <= ip);
                let function = if idx > 0 { Some(syms[idx - 1].1.clone()) } else { None };
                r.violations.push(Violation { address: format!("{:#x}", ip), instruction: text.clone(), needs: missing, function });
            }
        }
    }
    Ok(Some(r))
}

/// Scans every regular top-level file of the output directory.
pub fn scan_dir(dir: &Path, profile_flags: &[String]) -> Result<Vec<ScanResult>, String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {}", dir.display(), e))?
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    names.sort();
    let mut out = Vec::new();
    for p in names {
        if let Some(r) = scan_elf(&p, profile_flags)? {
            out.push(r);
        }
    }
    Ok(out)
}

/// Short text of the violations for an error message (first 5 per file).
pub fn violations_text(scans: &[ScanResult]) -> String {
    let mut s = String::new();
    for r in scans.iter().filter(|r| r.outside > 0) {
        let mn: Vec<String> = r.by_mnemonic.iter().map(|(k, v)| format!("{} x{}", k, v)).collect();
        s.push_str(&format!("{}: {} of {} instructions outside the target ({})\n", r.file, r.outside, r.instructions, mn.join(", ")));
        for v in r.violations.iter().take(5) {
            s.push_str(&format!(
                "  {} {} needs {} in {}\n",
                v.address,
                v.instruction,
                v.needs.join("+"),
                v.function.as_deref().unwrap_or("?")
            ));
        }
    }
    s
}

// ---------------------------------------------------------------------------
// Reports from the guest (untrusted) and the metadata
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReport {
    schema: u32,
    swarog: String,
    commit: String,
    llvm: String,
    #[allow(dead_code)]
    source: String,
    target_cpu: String,
    target_features: String,
    allow: Vec<String>,
    functions: Vec<RawFunction>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFunction {
    #[allow(dead_code)]
    name: String,
    intrinsics: Vec<RawIntrinsic>,
    dropped_features: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIntrinsic {
    intrinsic: String,
    action: String,
    count: u64,
}

/// Aggregated per-module reports. Guest claims: recorded, never trusted for
/// the verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ReportSummary {
    pub modules: u64,
    /// (intrinsic, action) -> count over all modules and functions.
    pub intrinsics: Vec<IntrinsicCount>,
    /// Functions whose ISA features were reduced to the target's.
    pub functions_with_dropped_features: u64,
    /// Versions the reports name (should be exactly the image's).
    pub reported_swarog: Vec<String>,
    pub reported_llvm: Vec<String>,
    pub reported_target: Vec<String>,
    pub reported_allow: Vec<String>,
    /// Report files that were refused (too large, malformed), counted.
    pub rejected_files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IntrinsicCount {
    pub intrinsic: String,
    pub action: String,
    pub count: u64,
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

/// Reads `<out>/.koval-swarog/*.json` with size and count limits.
pub fn read_reports(out_dir: &Path) -> ReportSummary {
    let dir = out_dir.join(REPORT_SUBDIR);
    let mut sum = ReportSummary::default();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return sum;
    };
    let mut agg: BTreeMap<(String, String), u64> = BTreeMap::new();
    let (mut sw, mut ll, mut tg, mut al) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut total = 0u64;
    for (n, e) in rd.flatten().enumerate() {
        let Ok(m) = e.path().symlink_metadata() else { continue };
        if n >= REPORT_MAX_FILES || !m.is_file() || m.len() > REPORT_MAX_FILE_BYTES || total + m.len() > REPORT_MAX_TOTAL_BYTES {
            sum.rejected_files += 1;
            continue;
        }
        total += m.len();
        let Ok(text) = std::fs::read(e.path()) else {
            sum.rejected_files += 1;
            continue;
        };
        let Ok(r) = serde_json::from_slice::<RawReport>(&text) else {
            sum.rejected_files += 1;
            continue;
        };
        if r.schema != 1 {
            sum.rejected_files += 1;
            continue;
        }
        sum.modules += 1;
        sw.insert(format!("{} ({})", short(&r.swarog), short(&r.commit)));
        ll.insert(short(&r.llvm));
        tg.insert(format!("{} {}", short(&r.target_cpu), short(&r.target_features)));
        for a in r.allow {
            al.insert(short(&a));
        }
        for f in r.functions {
            if !f.dropped_features.is_empty() {
                sum.functions_with_dropped_features += 1;
            }
            for i in f.intrinsics {
                if agg.len() < 10_000 || agg.contains_key(&(i.intrinsic.clone(), i.action.clone())) {
                    *agg.entry((short(&i.intrinsic), short(&i.action))).or_insert(0) += i.count.min(1 << 32);
                }
            }
        }
    }
    sum.intrinsics = agg.into_iter().map(|((intrinsic, action), count)| IntrinsicCount { intrinsic, action, count }).collect();
    sum.reported_swarog = sw.into_iter().collect();
    sum.reported_llvm = ll.into_iter().collect();
    sum.reported_target = tg.into_iter().collect();
    sum.reported_allow = al.into_iter().collect();
    sum
}

/// SWARog part of a job's build metadata (`build_metadata.swarog`).
#[derive(Debug, Clone, Serialize)]
pub struct Metadata {
    pub policy: Policy,
    /// Whether the returned artifact was built with SWARog.
    pub applied: bool,
    /// Why SWARog was (or was not) applied, in words.
    pub decision: String,
    /// Plugin from the image manifest (trusted).
    pub plugin: Option<PluginIdentity>,
    pub target_cpu: String,
    pub target_features: Vec<String>,
    /// Host-side scan of the returned binaries (trusted).
    pub scan: Vec<ScanResult>,
    /// Scan of the first build when it was rebuilt with SWARog (`auto`).
    pub scan_without_swarog: Option<Vec<ScanResult>>,
    /// Reports the pass wrote in the guest (untrusted claims).
    pub guest_report: Option<ReportSummary>,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwdefaults::tests::{profile, HASWELL, IVY};
    use std::collections::HashMap;

    #[test]
    fn policy_defaults_and_values() {
        let p = parse_policy("").unwrap();
        assert_eq!(p, Policy::default());
        assert_eq!(p.on_violation, OnViolation::Error);
        assert_eq!(parse_policy("[swarog]\non_violation = \"warn\"\n").unwrap().on_violation, OnViolation::Warn);
        let p = parse_policy("[swarog]\nenable = true\n").unwrap();
        assert_eq!((p.enable, p.on_violation), (Enable::On, OnViolation::Error));
        let p = parse_policy("[swarog]\nenable = true\non_violation = \"warn\"\n").unwrap();
        assert_eq!(p.on_violation, OnViolation::Warn);
        let p = parse_policy("[swarog]\nenable = \"auto\"\non_violation = \"error\"\nallow = [\"rtm-abort\", \"aes-table\", \"rtm-abort\"]\n").unwrap();
        assert_eq!((p.enable, p.on_violation), (Enable::Auto, OnViolation::Error));
        assert_eq!(p.allow, ["aes-table", "rtm-abort"]);
        assert_eq!(parse_policy("[swarog]\nallow = [\"fma-unfused\"]\n").unwrap().allow, ["fma-unfused"]);
        assert_eq!(parse_policy("[swarog]\nenable = false\n").unwrap().enable, Enable::Off);
        // forge still parses a file with a [swarog] table
        assert!(toml::from_str::<crate::forge::KovalToml>("[swarog]\nenable = true\n").is_ok());
    }

    #[test]
    fn policy_refusals() {
        for bad in [
            "[swarog]\nenable = \"yes\"\n",
            "[swarog]\nenable = 1\n",
            "[swarog]\nallow = [\"lower-all\"]\n",
            "[swarog]\nallow = [\"RTM-ABORT\"]\n",
            "[swarog]\non_violation = \"ignore\"\n",
            "[swarog]\nenable = false\nallow = [\"rtm-abort\"]\n",
            "[swarog]\nlower_all = true\n",
            "[swarog]\ntarget_cpu = \"haswell\"\n",
        ] {
            assert!(parse_policy(bad).is_err(), "{}", bad);
        }
    }

    #[test]
    fn ivy_bridge_target_features_use_llvm_names() {
        let f = target_features(&profile(IVY), Some("x86_64-unknown-linux-gnu"));
        assert_eq!(
            f,
            ["aes", "avx", "crc32", "f16c", "fsgsbase", "pclmul", "popcnt", "rdrnd", "sse3", "sse4.1", "sse4.2", "ssse3", "xsave", "xsaveopt"]
        );
        let env = features_env(&f);
        assert!(env.starts_with("+aes,+avx,") && !env.contains("avx2") && !env.contains("pclmulqdq"), "{}", env);
        // every hwdefaults feature is in the set, in LLVM spelling
        for c in crate::hwdefaults::cpu_features(&profile(IVY), Some("x86_64-unknown-linux-gnu")) {
            assert!(f.contains(&llvm_name(c).to_string()), "{:?}", c);
        }
        let h = target_features(&profile(HASWELL), None);
        for want in ["avx2", "bmi", "bmi2", "fma", "lzcnt", "movbe"] {
            assert!(h.iter().any(|x| x == want), "{} missing: {:?}", want, h);
        }
        assert!(!h.iter().any(|x| x == "bmi1" || x == "pclmulqdq"));
    }

    #[test]
    fn non_x86_targets_get_no_features() {
        assert!(target_features(&profile(HASWELL), Some("aarch64-unknown-linux-gnu")).is_empty());
        assert!(target_features(&profile(&["asimd", "aes"]), None).is_empty());
        // extras need their prerequisites
        let p = profile(&["sse2", "lm", "vaes", "avx512_vnni", "rdrand"]);
        assert_eq!(target_features(&p, None), ["rdrnd"]);
    }

    #[test]
    fn plan_and_cache_string() {
        let plugin = PluginIdentity { swarog_version: "0.5".into(), commit: "abc".into(), llvm_version: "19.1.7".into(), ..Default::default() };
        let env = HashMap::new();
        let p = plan(Policy::default(), &profile(IVY), None, &env, Some(plugin.clone()));
        assert!(p.scan && !p.first_with_swarog && p.can_apply().is_ok());
        let e: HashMap<_, _> = p.guest_env().into_iter().collect();
        assert_eq!(e["CC"], GUEST_CC);
        assert_eq!(e["SWAROG_TARGET_CPU"], "x86-64");
        assert!(e["SWAROG_TARGET_FEATURES"].contains("+avx,") && !e.contains_key("SWAROG_ALLOW"));
        let on = plan(parse_policy("[swarog]\nenable = true\nallow = [\"rtm-abort\"]\n").unwrap(), &profile(IVY), None, &env, Some(plugin.clone()));
        assert!(on.first_with_swarog);
        assert_eq!(on.guest_env().into_iter().find(|(k, _)| k == "SWAROG_ALLOW").unwrap().1, "rtm-abort");
        // every input changes the cache string
        let keys = [
            p.cache_string(),
            on.cache_string(),
            plan(Policy::default(), &profile(HASWELL), None, &env, Some(plugin.clone())).cache_string(),
            plan(Policy::default(), &profile(IVY), None, &env, None).cache_string(),
            plan(Policy::default(), &profile(IVY), None, &env, Some(PluginIdentity { commit: "def".into(), ..plugin.clone() })).cache_string(),
            plan(parse_policy("[swarog]\nenable = false\n").unwrap(), &profile(IVY), None, &env, Some(plugin.clone())).cache_string(),
        ];
        let uniq: BTreeSet<_> = keys.iter().collect();
        assert_eq!(uniq.len(), keys.len(), "{:#?}", keys);
        // off: no scan; a CC override or a missing plugin blocks SWARog
        assert!(!plan(parse_policy("[swarog]\nenable = false\n").unwrap(), &profile(IVY), None, &env, None).scan);
        let cc: HashMap<String, String> = [("CC".to_string(), "gcc".to_string())].into();
        assert!(plan(Policy::default(), &profile(IVY), None, &cc, Some(plugin)).can_apply().unwrap_err().contains("CC"));
        assert!(plan(Policy::default(), &profile(IVY), None, &env, None).can_apply().unwrap_err().contains("plugin"));
    }

    /// Minimal ELF64 x86-64 file with one executable section and one symbol.
    fn elf_with_code(code: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[..4].copy_from_slice(b"\x7fELF");
        b[4] = 2;
        b[5] = 1;
        b[6] = 1;
        b[18] = 62;
        let text_off = 64usize;
        b.extend_from_slice(code);
        let strtab_off = b.len();
        b.extend_from_slice(b"\0kern\0");
        let symtab_off = b.len();
        b.extend_from_slice(&[0u8; 24]);
        let mut sym = [0u8; 24];
        sym[0..4].copy_from_slice(&1u32.to_le_bytes());
        sym[4] = 0x12; // global func
        sym[8..16].copy_from_slice(&0x1000u64.to_le_bytes());
        b.extend_from_slice(&sym);
        let shoff = b.len();
        let sh = |typ: u32, flags: u64, addr: u64, off: usize, size: usize, link: u32, entsize: u64| {
            let mut s = [0u8; 64];
            s[4..8].copy_from_slice(&typ.to_le_bytes());
            s[8..16].copy_from_slice(&flags.to_le_bytes());
            s[16..24].copy_from_slice(&addr.to_le_bytes());
            s[24..32].copy_from_slice(&(off as u64).to_le_bytes());
            s[32..40].copy_from_slice(&(size as u64).to_le_bytes());
            s[40..44].copy_from_slice(&link.to_le_bytes());
            s[56..64].copy_from_slice(&entsize.to_le_bytes());
            s
        };
        b.extend_from_slice(&[0u8; 64]);
        b.extend_from_slice(&sh(1, 6, 0x1000, text_off, code.len(), 0, 0));
        b.extend_from_slice(&sh(3, 0, 0, strtab_off, 6, 0, 0));
        b.extend_from_slice(&sh(2, 0, 0, symtab_off, 48, 2, 24));
        b[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
        b[58..60].copy_from_slice(&64u16.to_le_bytes());
        b[60..62].copy_from_slice(&4u16.to_le_bytes());
        b
    }

    fn scan_bytes(code: &[u8], flags: &[&str]) -> ScanResult {
        let d = std::env::temp_dir().join(format!("koval_scan_{}", uuid::Uuid::new_v4()));
        std::fs::write(&d, elf_with_code(code)).unwrap();
        let f: Vec<String> = flags.iter().map(|s| s.to_string()).collect();
        let r = scan_elf(&d, &f).unwrap().unwrap();
        std::fs::remove_file(&d).ok();
        r
    }

    // vpaddd ymm0, ymm1, ymm2 (AVX2); vaddps ymm0, ymm1, ymm2 (AVX); tzcnt eax, ecx;
    // lzcnt eax, ecx; endbr64; ret
    const VPADDD_YMM: &[u8] = &[0xc5, 0xf5, 0xfe, 0xc2];
    const VADDPS_YMM: &[u8] = &[0xc5, 0xf4, 0x58, 0xc2];
    const TZCNT: &[u8] = &[0xf3, 0x0f, 0xbc, 0xc1];
    const LZCNT: &[u8] = &[0xf3, 0x0f, 0xbd, 0xc1];
    const ENDBR64: &[u8] = &[0xf3, 0x0f, 0x1e, 0xfa];
    const RET: &[u8] = &[0xc3];

    #[test]
    fn scan_finds_avx2_on_ivy_bridge_and_names_the_function() {
        let code = [ENDBR64, VADDPS_YMM, VPADDD_YMM, RET].concat();
        let r = scan_bytes(&code, IVY);
        assert_eq!(r.instructions, 4);
        assert_eq!(r.outside, 1, "{:?}", r);
        assert_eq!(r.violations[0].needs, ["avx2"]);
        assert_eq!(r.violations[0].function.as_deref(), Some("kern"));
        assert_eq!(r.violations[0].address, "0x1008");
        assert_eq!(r.by_mnemonic.get("vpaddd"), Some(&1));
        assert!(violations_text(std::slice::from_ref(&r)).contains("vpaddd"));
        // the same code is clean for Haswell
        assert_eq!(scan_bytes(&code, HASWELL).outside, 0);
        // and AVX itself is outside a baseline x86-64 target
        assert_eq!(scan_bytes(VADDPS_YMM, &["sse2", "lm"]).outside, 1);
    }

    #[test]
    fn scan_tzcnt_is_noted_lzcnt_is_a_violation() {
        let r = scan_bytes(&[TZCNT, LZCNT].concat(), IVY);
        assert_eq!((r.tzcnt_on_non_bmi, r.outside), (1, 1), "{:?}", r);
        let r = scan_bytes(&[TZCNT, LZCNT].concat(), HASWELL);
        assert_eq!((r.tzcnt_on_non_bmi, r.outside), (0, 0));
    }

    #[test]
    fn scan_ignores_non_elf_and_truncated_files() {
        let d = std::env::temp_dir().join(format!("koval_scan_{}", uuid::Uuid::new_v4()));
        std::fs::write(&d, b"#!/bin/sh\necho hi\n").unwrap();
        assert!(scan_elf(&d, &[]).unwrap().is_none());
        let mut e = elf_with_code(VPADDD_YMM);
        e.truncate(80); // section headers gone
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap().is_none());
        let mut e = elf_with_code(VPADDD_YMM);
        e[18] = 183; // aarch64
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap().is_none());
        std::fs::remove_file(&d).ok();
    }

    #[test]
    fn reports_are_aggregated_with_limits() {
        let d = std::env::temp_dir().join(format!("koval_rep_{}", uuid::Uuid::new_v4()));
        let r = d.join(REPORT_SUBDIR);
        std::fs::create_dir_all(&r).unwrap();
        let one = r#"{"schema":1,"swarog":"0.5","commit":"abc","llvm":"19.1.7","source":"k.c","target_cpu":"x86-64","target_features":"+avx","allow":[],"functions":[{"name":"k","intrinsics":[{"intrinsic":"llvm.x86.avx2.permd","action":"lowered","count":2},{"intrinsic":"llvm.x86.avx.vzeroupper","action":"native","count":1}],"dropped_features":["avx2"]}]}"#;
        std::fs::write(r.join("1-0.json"), one).unwrap();
        std::fs::write(r.join("2-0.json"), one).unwrap();
        std::fs::write(r.join("3-0.json"), "{not json").unwrap();
        std::fs::write(r.join("4-0.json"), one.replace("\"schema\":1", "\"schema\":1,\"extra\":1")).unwrap();
        let s = read_reports(&d);
        assert_eq!((s.modules, s.rejected_files, s.functions_with_dropped_features), (2, 2, 2));
        assert_eq!(s.intrinsics[1], IntrinsicCount { intrinsic: "llvm.x86.avx2.permd".into(), action: "lowered".into(), count: 4 });
        assert_eq!(s.reported_llvm, ["19.1.7"]);
        assert_eq!(read_reports(&d.join("none")), ReportSummary::default());
        std::fs::remove_dir_all(&d).ok();
    }
}
