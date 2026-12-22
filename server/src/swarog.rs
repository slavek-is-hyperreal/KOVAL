//! SWARog in C/C++ and Rust builds: policy, target features, guest environment,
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
//! - `enable = "scan"` (default for Rust projects without a `[swarog]` table):
//!   the scan only adds warnings; no rebuild, no failure.
//! - `enable = true`: always build with SWARog (the pass plugin in clang or rustc).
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
/// An invalid or expired `[[swarog.exception]]`.
pub const CODE_EXCEPTION: &str = "KV-B0004";

/// Opt-ins the pass knows (`SWAROG_ALLOW`); anything else is refused. They are the
/// `opt_in` keys of `swarog/rules/*.automagicon` (checked by a test).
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
    /// Scan and warn only: never rebuilds, never fails the job.
    Scan,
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
    /// `[[swarog.exception]]`: findings of the host scan that are accepted
    /// (as warnings) for named files, temporarily and with a reason.
    pub exceptions: Vec<Exception>,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { enable: Enable::Auto, allow: Vec::new(), on_violation: OnViolation::Error, exceptions: Vec::new() }
    }
}

/// One `[[swarog.exception]]`: ISA features accepted in the files matching a
/// glob, for code that sits behind a CPUID check (the scan cannot see that).
/// `reason` and `until` are required: an exception is a documented, temporary
/// allowance, not a setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exception {
    /// Glob (`*`, `?`) against the file name of an output file.
    pub file: String,
    /// Lower-case feature names as the scan reports them (`lzcnt`, `avx2`).
    pub features: Vec<String>,
    pub reason: String,
    /// `YYYY-MM-DD` (expires after that day), or a roadmap item (text that
    /// names the roadmap; never expires by date).
    pub until: String,
}

impl Exception {
    /// The date of `until`, when it is a date.
    pub fn until_date(&self) -> Option<crate::clock::Date> {
        crate::clock::parse_date(&self.until)
    }
}

/// A date `until` may be at most this many days ahead.
pub const EXCEPTION_MAX_DAYS: i64 = 366;
const EXCEPTION_MAX_COUNT: usize = 32;

fn exc_err(msg: String) -> String {
    format!("{}: koval.toml [[swarog.exception]]: {}", CODE_EXCEPTION, msg)
}

/// Refuses an expired date (`until` before `today`). Called by the worker on
/// every job, so an exception stops working on the day after its date.
pub fn check_exceptions_current(policy: &Policy, today: crate::clock::Date) -> Result<(), String> {
    for e in &policy.exceptions {
        if let Some(d) = e.until_date() {
            if d < today {
                return Err(exc_err(format!(
                    "the exception for {:?} expired on {} (reason: {}); fix the cause and remove it, or renew it with a new until",
                    e.file, d, e.reason
                )));
            }
        }
    }
    Ok(())
}

/// Shell-style match of `*` (any run) and `?` (one character).
pub fn glob_match(pat: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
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
    exception: Option<Vec<RawException>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawException {
    file: Option<String>,
    features: Option<Vec<String>>,
    reason: Option<String>,
    until: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawFile {
    swarog: Option<RawTable>,
}

/// Parses `[swarog]` (a second parse of `koval.toml`, like `[c]`). Defaults:
/// `enable = "auto"`, `on_violation = "error"`.
pub fn parse_policy(raw_toml: &str) -> Result<Policy, String> {
    parse_policy_or(raw_toml, Enable::Auto)
}

/// What a project without a `[swarog]` table gets. C/C++: `auto`. Rust: `scan`
/// (owner decision 2026-12-19): most crates with instructions above the target
/// run them only after `is_x86_feature_detected!`, which the scan cannot see,
/// so judging them would break builds that work. To be revisited when the scan
/// recognises CPUID guards.
pub fn default_enable(is_c: bool) -> Enable {
    if is_c { Enable::Auto } else { Enable::Scan }
}

/// `parse_policy` with the mode used when there is no `[swarog]` table at all.
pub fn parse_policy_or(raw_toml: &str, without_table: Enable) -> Result<Policy, String> {
    let f: RawFile = toml::from_str(raw_toml).map_err(|e| format!("koval.toml [swarog]: {}", e.message()))?;
    let no_table = f.swarog.is_none();
    let t = f.swarog.unwrap_or_default();
    let enable = match t.enable {
        None if no_table => without_table,
        None => Enable::Auto,
        Some(RawEnable::Bool(true)) => Enable::On,
        Some(RawEnable::Bool(false)) => Enable::Off,
        Some(RawEnable::Str(s)) if s == "auto" => Enable::Auto,
        Some(RawEnable::Str(s)) if s == "scan" => Enable::Scan,
        Some(RawEnable::Str(s)) => return Err(format!("koval.toml [swarog] enable: expected true, false, \"auto\" or \"scan\", not {:?}", s)),
    };
    let mut allow = t.allow.unwrap_or_default();
    for a in &allow {
        if !OPT_INS.contains(&a.as_str()) {
            return Err(format!("koval.toml [swarog] allow: unknown opt-in {:?} (known: {})", a, OPT_INS.join(", ")));
        }
    }
    allow.sort();
    allow.dedup();
    if enable == Enable::Scan && (!allow.is_empty() || t.on_violation.is_some()) {
        return Err("koval.toml [swarog]: enable = \"scan\" only warns; allow and on_violation need \"auto\" or true".to_string());
    }
    let on_violation = match t.on_violation.as_deref() {
        None if enable == Enable::Scan => OnViolation::Warn,
        None | Some("error") => OnViolation::Error,
        Some("warn") => OnViolation::Warn,
        Some(o) => return Err(format!("koval.toml [swarog] on_violation: expected \"error\" or \"warn\", not {:?}", o)),
    };
    let raw_ex = t.exception.unwrap_or_default();
    if enable == Enable::Off && (!allow.is_empty() || t.on_violation.is_some() || !raw_ex.is_empty()) {
        return Err("koval.toml [swarog]: allow, on_violation and exception need SWARog enabled (enable = false)".to_string());
    }
    let exceptions = parse_exceptions(raw_ex, crate::clock::today())?;
    Ok(Policy { enable, allow, on_violation, exceptions })
}

/// The `swarog` keys of a build request (validated by `options::validate`)
/// over the project's policy. `enable` only ever adds checking.
pub fn apply_request(policy: &mut Policy, request: &schema::SwarogRequest) -> Result<(), String> {
    let enable = match &request.enable {
        None => None,
        Some(schema::SwarogEnable::Bool(true)) => Some(Enable::On),
        // `auto` does not weaken a project's `enable = true`.
        Some(_) if policy.enable == Enable::On => Some(Enable::On),
        Some(_) => Some(Enable::Auto),
    };
    if let Some(e) = enable {
        // Without a check the project had no verdict to give: now there is one.
        if matches!(policy.enable, Enable::Off | Enable::Scan) {
            policy.on_violation = OnViolation::Error;
        }
        policy.enable = e;
    }
    if let Some(allow) = &request.allow {
        if !allow.is_empty() && matches!(policy.enable, Enable::Off | Enable::Scan) {
            return Err("swarog.allow of the request needs SWARog: add swarog.enable = \"auto\" or true".to_string());
        }
        let mut allow = allow.clone();
        allow.sort();
        allow.dedup();
        policy.allow = allow;
    }
    Ok(())
}

fn parse_exceptions(raw: Vec<RawException>, today: crate::clock::Date) -> Result<Vec<Exception>, String> {
    if raw.len() > EXCEPTION_MAX_COUNT {
        return Err(exc_err(format!("at most {} entries", EXCEPTION_MAX_COUNT)));
    }
    let mut out = Vec::new();
    for (n, r) in raw.into_iter().enumerate() {
        let at = |m: &str| exc_err(format!("entry {}: {}", n + 1, m));
        let file = r.file.ok_or_else(|| at("file is required (a file name or glob such as \"libmtmd.so*\")"))?;
        if file.is_empty()
            || file.len() > 128
            || !file.chars().all(|c| c.is_ascii_alphanumeric() || "._+-*?".contains(c))
            || file.chars().all(|c| c == '*' || c == '?')
        {
            return Err(at("file must be a file name or glob of letters, digits and . _ + - * ? (not just wildcards, no '/')"));
        }
        let mut features = r.features.ok_or_else(|| at("features is required (the ISA features allowed in these files)"))?;
        if features.is_empty() || features.len() > 16 {
            return Err(at("features must name 1 to 16 features"));
        }
        for f in features.iter_mut() {
            *f = f.to_ascii_lowercase();
            if f.is_empty() || f.len() > 32 || !f.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                return Err(at(&format!("invalid feature name {:?}", f)));
            }
        }
        features.sort();
        features.dedup();
        let reason = r.reason.map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).ok_or_else(|| at("reason is required (why the code is safe, e.g. \"lzcnt behind a CPUID check\")"))?;
        if reason.len() > 500 || reason.chars().any(|c| c.is_control()) {
            return Err(at("reason is longer than 500 characters or has control characters"));
        }
        let until = r
            .until
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .ok_or_else(|| at("until is required (a date YYYY-MM-DD, or a roadmap item such as \"swarog doctor guard detection - roadmap Binary insight item 1\")"))?;
        if until.len() > 300 || until.chars().any(|c| c.is_control()) {
            return Err(at("until is longer than 300 characters or has control characters"));
        }
        match crate::clock::parse_date(&until) {
            Some(d) => {
                if crate::clock::days_between(today, d) > EXCEPTION_MAX_DAYS {
                    return Err(at(&format!("until {} is more than {} days ahead; use a nearer date or a roadmap item", until, EXCEPTION_MAX_DAYS)));
                }
            }
            None => {
                let looks_like_date = until.len() >= 8 && until.chars().take(4).all(|c| c.is_ascii_digit()) && until.as_bytes().get(4) == Some(&b'-');
                if looks_like_date && !until.to_ascii_lowercase().contains("roadmap") {
                    return Err(at(&format!("until {:?} is not a valid date (YYYY-MM-DD)", until)));
                }
                if !until.to_ascii_lowercase().contains("roadmap") {
                    return Err(at("until must be a date (YYYY-MM-DD) or name a roadmap item (the text must contain \"roadmap\")"));
                }
            }
        }
        out.push(Exception { file, features, reason, until });
    }
    Ok(out)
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

/// `/etc/koval/swarog.json` of a guest image, written by the image build.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginIdentity {
    pub swarog_version: String,
    pub commit: String,
    pub llvm_version: String,
    pub plugin_path: String,
    pub plugin_sha256: String,
    /// The Rust image's `RUSTC_WRAPPER` (empty in the C/C++ image).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wrapper_sha256: String,
    #[serde(default)]
    pub smoke_test: String,
}

impl PluginIdentity {
    pub fn cache_string(&self) -> String {
        let mut s = format!(
            "swarog={};commit={};llvm={};sha256={}",
            self.swarog_version, self.commit, self.llvm_version, self.plugin_sha256
        );
        if !self.wrapper_sha256.is_empty() {
            s.push_str(&format!(";wrapper={}", self.wrapper_sha256));
        }
        s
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
        .ok_or("unsquashfs (squashfs-tools) is needed on the host to read the SWARog manifest of the build image")?;
    let out = std::process::Command::new(tool)
        .arg("-cat")
        .arg(rootfs)
        .arg(IMAGE_MANIFEST)
        .output()
        .map_err(|e| format!("unsquashfs: {}", e))?;
    let v = if out.status.success() && !out.stdout.is_empty() {
        let id: PluginIdentity = serde_json::from_slice(&out.stdout)
            .map_err(|e| format!("build image {}: bad {}: {}", rootfs.display(), IMAGE_MANIFEST, e))?;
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

/// What the worker does for one job.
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
            "enable={:?};allow={:?};on_violation={:?};exceptions={:?};scan={};features={:?};cc_override={:?};guards={};plugin={}",
            self.policy.enable,
            self.policy.allow,
            self.policy.on_violation,
            self.policy.exceptions.iter().map(|e| (&e.file, &e.features)).collect::<Vec<_>>(),
            self.scan,
            self.features,
            self.compiler_overridden,
            crate::isaguard::POLICY_VERSION,
            self.plugin.as_ref().map(|p| p.cache_string()).unwrap_or_else(|| "none".to_string())
        )
    }

    /// True when a SWARog build can run at all in this image.
    pub fn can_apply(&self) -> Result<(), String> {
        if self.plugin.is_none() {
            return Err("the build image has no SWARog plugin (rebuild it with deploy/images/build-c-image.sh or build-rust-image.sh)".to_string());
        }
        if let Some(cc) = &self.compiler_overridden {
            return Err(format!("koval.toml sets {} itself; SWARog needs the image's clang wrapper (remove it or set [swarog] enable = false)", cc));
        }
        if self.features.is_empty() {
            return Err("the target is not x86 or the hardware profile has no x86 features".to_string());
        }
        Ok(())
    }

    /// Guest environment of a C/C++ SWARog build: the pass's settings and the
    /// compiler wrappers. (A Rust build needs only `pass_env`; its guest
    /// script sets `RUSTC_WRAPPER`.)
    pub fn guest_env(&self) -> Vec<(String, String)> {
        let mut e = self.pass_env();
        e.push(("CC".to_string(), GUEST_CC.to_string()));
        e.push(("CXX".to_string(), GUEST_CXX.to_string()));
        e
    }

    /// The pass's settings for the guest (`KOVAL_SWAROG=1` makes the guest
    /// script check the plugin and collect the reports).
    pub fn pass_env(&self) -> Vec<(String, String)> {
        let mut e = vec![
            ("KOVAL_SWAROG".to_string(), "1".to_string()),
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

/// The ISA feature table is shared with `swarog doctor` (crate
/// `swarog-doctor`), so the scan and the doctor agree on what a target lacks.
use swarog_doctor::isa::feature_flags;

/// One instruction the target cannot execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Violation {
    pub address: String,
    pub instruction: String,
    pub needs: Vec<String>,
    /// Nearest preceding function symbol, when the binary has a symbol table.
    pub function: Option<String>,
    /// `unguarded` or `unknown`, and why, once the guard analysis ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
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
    /// The same instructions counted per missing feature set (`"lzcnt"`,
    /// `"avx2+fma"`): complete, unlike `violations`, so that exceptions are
    /// judged on every instruction.
    pub by_needs: BTreeMap<String, u64>,
    /// `tzcnt` encodings (F3 0F BC) on a target without BMI1: LLVM emits
    /// `rep bsf` this way for a nonzero input, where both agree. Reported,
    /// not counted as violations (as `swarog/tools/check-isa.sh` does).
    pub tzcnt_on_non_bmi: u64,
    /// `prefetchw` instructions of 64-bit code on a target without them:
    /// accepted as a hint (`swarog_doctor::isa::is_prefetchw_hint` cites the
    /// manuals), not counted as violations.
    pub prefetchw_as_hint: u64,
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
    // Without a section table nothing says where the code is (the table was
    // removed, the program packed, or there are more sections than the header
    // can count): that is not "no code".
    if shnum == 0 {
        return None;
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

/// An ELF header that says x86 (32-bit) or x86-64.
fn is_x86_elf(b: &[u8]) -> bool {
    b.len() >= 20 && &b[..4] == b"\x7fELF" && matches!((b[4], rd16(b, 18, b[5] == 1)), (2, Some(62)) | (1, Some(3)))
}

/// Adds the instructions of one x86 ELF image (`bytes`) to `r`.
fn scan_image(bytes: &[u8], (bitness, secs, syms): ElfInfo, profile_flags: &[String], member: Option<&str>, r: &mut ScanResult) {
    use iced_x86::{Decoder, DecoderOptions, Mnemonic};
    let has = |names: &[&str]| names.iter().any(|n| profile_flags.iter().any(|f| f == n));
    let has_bmi1 = has(&["bmi1"]);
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
            if ins.mnemonic() == Mnemonic::Prefetchw && missing == ["prefetchw"] && swarog_doctor::isa::is_prefetchw_hint(&ins, &swarog_doctor::isa::missing(&ins, profile_flags)) {
                r.prefetchw_as_hint += 1;
                continue;
            }
            r.outside += 1;
            text.clear();
            fmt.format(&ins, &mut text);
            let mn = text.split_whitespace().next().unwrap_or("?").to_string();
            *r.by_mnemonic.entry(mn).or_insert(0) += 1;
            let mut key = missing.clone();
            key.sort();
            key.dedup();
            *r.by_needs.entry(key.join("+")).or_insert(0) += 1;
            if r.violations.len() < SCAN_LIST_MAX {
                let ip = ins.ip();
                // In a relocatable object every section starts at 0, so an
                // address names no function: the member is named instead.
                let function = match member {
                    Some(m) => Some(m.to_string()),
                    None => {
                        let idx = syms.partition_point(|(a, _)| *a <= ip);
                        (idx > 0).then(|| syms[idx - 1].1.clone())
                    }
                };
                r.violations.push(Violation { address: format!("{:#x}", ip), instruction: text.clone(), needs: missing, function, guard: None, reason: None });
            }
        }
    }
}

const AR_MAGIC: &[u8] = b"!<arch>\n";
const THIN_MAGIC: &[u8] = b"!<thin>\n";

/// The object members of a `.a` file as (name, data). Every member except the
/// symbol and name tables is returned; anything unexpected is an error.
fn archive_members(b: &[u8]) -> Result<Vec<(String, &[u8])>, &'static str> {
    let mut out = Vec::new();
    let mut names: &[u8] = &[];
    let mut at = AR_MAGIC.len();
    while at < b.len() {
        let h = b.get(at..at + 60).ok_or("a member header is cut off")?;
        if &h[58..60] != b"`\n" {
            return Err("a member header is damaged");
        }
        let size: usize = std::str::from_utf8(&h[48..58]).ok().and_then(|s| s.trim_end().parse().ok()).ok_or("a member size is not a number")?;
        let end = (at + 60).checked_add(size).ok_or("a member size is too large")?;
        let mut data = b.get(at + 60..end).ok_or("a member is cut off")?;
        at = end + (size & 1);
        let raw = std::str::from_utf8(&h[..16]).map_err(|_| "a member name is not text")?.trim_end();
        let name = if raw == "/" || raw == "/SYM64/" || raw == "__.SYMDEF" {
            continue;
        } else if raw == "//" {
            names = data;
            continue;
        } else if let Some(len) = raw.strip_prefix("#1/") {
            let len: usize = len.parse().map_err(|_| "a member name length is not a number")?;
            let name = data.get(..len).ok_or("a member name is cut off")?;
            data = &data[len..];
            String::from_utf8_lossy(name).trim_end_matches('\0').to_string()
        } else if let Some(offset) = raw.strip_prefix('/') {
            let offset: usize = offset.parse().map_err(|_| "a member name offset is not a number")?;
            let rest = names.get(offset..).ok_or("a member name offset is out of range")?;
            let len = rest.iter().position(|c| *c == b'\n').unwrap_or(rest.len());
            String::from_utf8_lossy(&rest[..len]).trim_end_matches('/').to_string()
        } else {
            raw.trim_end_matches('/').to_string()
        };
        out.push((name.chars().filter(|c| !c.is_control()).take(200).collect(), data));
    }
    Ok(out)
}

/// Disassembles one returned file against the profile: an x86 ELF file, or a
/// static library of x86 objects. `None` for other files (scripts, headers,
/// data).
pub fn scan_elf(path: &Path, profile_flags: &[String]) -> Result<Option<ScanResult>, String> {
    use std::io::Read;
    let cannot = |why: &str| format!("{}: {}", path.display(), why);
    let io = |e: std::io::Error| format!("{}: {}", path.display(), e);
    let meta = std::fs::symlink_metadata(path).map_err(io)?;
    if !meta.is_file() {
        return Ok(None);
    }
    let mut head = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(64).read_to_end(&mut head)).map_err(io)?;
    let archive = head.starts_with(AR_MAGIC);
    if head.starts_with(THIN_MAGIC) {
        return Err(cannot("a thin archive only names files outside itself and cannot be scanned"));
    }
    if !archive && !head.starts_with(b"\x7fELF") {
        return Ok(None);
    }
    if meta.len() > SCAN_MAX_FILE_BYTES {
        return Err(cannot("too large to be scanned"));
    }
    let bytes = std::fs::read(path).map_err(io)?;
    let mut r = ScanResult {
        file: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        ..Default::default()
    };
    if !archive {
        let Some(info) = elf_sections(&bytes) else {
            // An x86 ELF file that cannot be read must not pass as "not code".
            if is_x86_elf(&bytes) {
                return Err(cannot("a malformed x86 ELF file cannot be scanned"));
            }
            return Ok(None);
        };
        scan_image(&bytes, info, profile_flags, None, &mut r);
        return Ok(Some(r));
    }
    for (name, data) in archive_members(&bytes).map_err(cannot)? {
        if data.is_empty() {
            continue;
        }
        // Bitcode and slim LTO objects hold no machine code yet: whatever they
        // become is not known here, so they are not "clean".
        let lto = || cannot(&format!("member {} holds link-time-optimisation code, which cannot be scanned (build without LTO)", name));
        if data.starts_with(b"BC\xc0\xde") || data.starts_with(&[0xde, 0xc0, 0x17, 0x0b]) {
            return Err(lto());
        }
        let Some(info) = elf_sections(data) else {
            return Err(cannot(&format!("member {} is not an x86 object file that can be scanned", name)));
        };
        let before = r.instructions;
        scan_image(data, info, profile_flags, Some(&name), &mut r);
        if r.instructions == before && data.windows(9).any(|w| w == b".gnu.lto_") {
            return Err(lto());
        }
    }
    Ok(Some(r))
}

/// Scans every file of the output directory that the artifact may hold (see
/// `outputs::files`); `file` is the path relative to `dir`.
pub fn scan_dir(dir: &Path, profile_flags: &[String]) -> Result<Vec<ScanResult>, String> {
    let mut out = Vec::new();
    for name in crate::outputs::files(dir)? {
        if let Some(mut r) = scan_elf(&dir.join(&name), profile_flags)? {
            r.file = name;
            out.push(r);
        }
    }
    Ok(out)
}

/// Whether an exception's glob names this scanned file: by its path in the
/// artifact or by its file name.
fn exception_names(pattern: &str, file: &str) -> bool {
    glob_match(pattern, file) || glob_match(pattern, file.rsplit('/').next().unwrap_or(file))
}

/// A finding accepted by an exception (recorded in the job metadata).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedException {
    /// The scanned file.
    pub file: String,
    /// The exception's glob.
    pub pattern: String,
    pub features: Vec<String>,
    /// Instructions of this file the exception covers.
    pub instructions: u64,
    pub reason: String,
    pub until: String,
}

fn needs_covered(key: &str, allowed: &BTreeSet<&str>) -> bool {
    !key.is_empty() && key.split('+').all(|f| allowed.contains(f))
}

/// The scan results with the findings covered by `exceptions` removed: what
/// stays (`outside > 0`) is still a violation. A finding is covered when its
/// file matches an exception's glob and every feature it needs is named by
/// the matching exceptions. Only the counts and listed violations are
/// reduced; `by_mnemonic` is cleared only when nothing remains.
pub fn uncovered(scans: &[ScanResult], exceptions: &[Exception]) -> Vec<ScanResult> {
    scans
        .iter()
        .map(|r| {
            let mut r = r.clone();
            if r.outside == 0 || exceptions.is_empty() {
                return r;
            }
            let allowed: BTreeSet<&str> = exceptions
                .iter()
                .filter(|e| exception_names(&e.file, &r.file))
                .flat_map(|e| e.features.iter().map(|f| f.as_str()))
                .collect();
            if allowed.is_empty() {
                return r;
            }
            let covered: u64 = r.by_needs.iter().filter(|(k, _)| needs_covered(k, &allowed)).map(|(_, v)| *v).sum();
            r.by_needs.retain(|k, _| !needs_covered(k, &allowed));
            r.outside = r.outside.saturating_sub(covered);
            r.violations.retain(|v| !(needs_covered(&v.needs.join("+"), &allowed)));
            if r.outside == 0 {
                r.by_mnemonic.clear();
                r.violations.clear();
            }
            r
        })
        .collect()
}

/// The findings of `scans` that `exceptions` cover, per file and exception
/// (each covered finding is attributed to the first matching exception that
/// names one of its features).
pub fn applied_exceptions(scans: &[ScanResult], exceptions: &[Exception]) -> Vec<AppliedException> {
    let mut out: Vec<AppliedException> = Vec::new();
    for r in scans.iter().filter(|r| r.outside > 0) {
        let matching: Vec<&Exception> = exceptions.iter().filter(|e| exception_names(&e.file, &r.file)).collect();
        let allowed: BTreeSet<&str> = matching.iter().flat_map(|e| e.features.iter().map(|f| f.as_str())).collect();
        for (key, n) in &r.by_needs {
            if !needs_covered(key, &allowed) {
                continue;
            }
            let Some(e) = matching.iter().find(|e| key.split('+').any(|f| e.features.iter().any(|x| x == f))) else { continue };
            match out.iter_mut().find(|a| a.file == r.file && a.pattern == e.file && a.features == e.features) {
                Some(a) => a.instructions += n,
                None => out.push(AppliedException {
                    file: r.file.clone(),
                    pattern: e.file.clone(),
                    features: e.features.clone(),
                    instructions: *n,
                    reason: e.reason.clone(),
                    until: e.until.clone(),
                }),
            }
        }
    }
    out
}

/// Whether `e` takes part in accepting anything in `scans`: a finding of a file
/// it matches, covered by all matching entries together, needs one of its
/// features. (Not read from `applied_exceptions`, which credits each finding to
/// one entry only.)
fn exception_used(e: &Exception, exceptions: &[Exception], scans: &[ScanResult]) -> bool {
    scans.iter().filter(|r| exception_names(&e.file, &r.file)).any(|r| {
        let allowed: BTreeSet<&str> = exceptions
            .iter()
            .filter(|x| exception_names(&x.file, &r.file))
            .flat_map(|x| x.features.iter().map(|f| f.as_str()))
            .collect();
        r.by_needs.keys().any(|k| needs_covered(k, &allowed) && k.split('+').any(|f| e.features.iter().any(|x| x == f)))
    })
}

/// Warnings about `[[swarog.exception]]` itself: it is deprecated (CPUID
/// guards are proven now), and an entry that accepts nothing here is named.
/// `scans`: the findings that are left after the guard proofs.
pub fn exception_warnings(exceptions: &[Exception], scans: &[ScanResult]) -> Vec<String> {
    if exceptions.is_empty() {
        return Vec::new();
    }
    let mut w = vec![format!(
        "[[swarog.exception]] is deprecated and will be removed in a later release: code proven to run only after a CPUID test \
         is accepted without it. It is still honoured for code that cannot be proven; {} of {} entries accepted something in this build.",
        exceptions.iter().filter(|e| exception_used(e, exceptions, scans)).count(),
        exceptions.len()
    )];
    for e in exceptions.iter().filter(|e| !exception_used(e, exceptions, scans)) {
        w.push(format!(
            "[[swarog.exception]] {:?} (features {}) is not needed for this target and build; remove it if no other target needs it",
            e.file,
            e.features.join("+")
        ));
    }
    w
}

/// Short text of the violations for an error message (first 5 per file).
pub fn violations_text(scans: &[ScanResult]) -> String {
    let mut s = String::new();
    for r in scans.iter().filter(|r| r.outside > 0) {
        let mn: Vec<String> = r.by_mnemonic.iter().map(|(k, v)| format!("{} x{}", k, v)).collect();
        s.push_str(&format!("{}: {} of {} instructions outside the target ({})\n", r.file, r.outside, r.instructions, mn.join(", ")));
        for v in r.violations.iter().take(5) {
            s.push_str(&format!(
                "  {} {} needs {} in {}",
                v.address,
                v.instruction,
                v.needs.join("+"),
                v.function.as_deref().unwrap_or("?")
            ));
            match (v.guard.as_deref(), v.reason.as_deref()) {
                (Some("unguarded"), Some(why)) => s.push_str(&format!(": UNGUARDED ({})\n", why)),
                (Some(state), Some(why)) => s.push_str(&format!(": guard {} ({})\n", state.to_ascii_uppercase(), why)),
                _ => s.push('\n'),
            }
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
    /// Findings of the scan accepted by `[[swarog.exception]]`, with the
    /// exception's reason and until.
    pub exceptions: Vec<AppliedException>,
    /// Instructions of the scan accepted because every path to them passes a
    /// CPUID test of the features they need (`isaguard`).
    pub guarded: Vec<crate::isaguard::GuardedFile>,
    /// Instructions not proven guarded, per file (before exceptions).
    pub unproven: Vec<crate::isaguard::UnprovenFile>,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwdefaults::tests::{profile, HASWELL, IVY};
    use std::collections::HashMap;

    #[test]
    fn opt_ins_are_those_of_the_rule_files() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut keys = BTreeSet::new();
        for entry in std::fs::read_dir(repo.join("swarog/rules")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "automagicon") {
                let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                for rule in file["rules"].as_array().unwrap() {
                    if let Some(opt_in) = rule.get("opt_in") {
                        keys.insert(opt_in["key"].as_str().unwrap().to_string());
                    }
                }
            }
        }
        assert_eq!(keys, OPT_INS.iter().map(|k| k.to_string()).collect::<BTreeSet<_>>());
        let doc = std::fs::read_to_string(repo.join("docs/koval-toml.md")).unwrap();
        for k in keys {
            assert!(doc.contains(&format!("\"{k}\"")), "docs/koval-toml.md does not list {k}");
        }
    }

    #[test]
    fn a_request_only_adds_checking() {
        let request = |enable: Option<schema::SwarogEnable>, allow: &[&str]| schema::SwarogRequest {
            enable,
            allow: (!allow.is_empty()).then(|| allow.iter().map(|s| s.to_string()).collect()),
        };
        let auto = || Some(schema::SwarogEnable::Mode("auto".to_string()));
        for toml in ["[swarog]\nenable = false\n", "[swarog]\nenable = \"scan\"\n"] {
            let mut p = parse_policy(toml).unwrap();
            apply_request(&mut p, &request(auto(), &[])).unwrap();
            assert_eq!((p.enable, p.on_violation), (Enable::Auto, OnViolation::Error), "{}", toml);
            let mut p = parse_policy(toml).unwrap();
            assert!(apply_request(&mut p, &request(None, &["fma-unfused"])).unwrap_err().contains("needs SWARog"));
        }
        let mut p = parse_policy("[swarog]\nenable = true\n").unwrap();
        apply_request(&mut p, &request(auto(), &["fma-unfused", "fma-unfused"])).unwrap();
        assert_eq!((p.enable, p.allow), (Enable::On, vec!["fma-unfused".to_string()]));
        // The project's own `warn` stays.
        let mut p = parse_policy("[swarog]\non_violation = \"warn\"\n").unwrap();
        apply_request(&mut p, &request(Some(schema::SwarogEnable::Bool(true)), &[])).unwrap();
        assert_eq!((p.enable, p.on_violation), (Enable::On, OnViolation::Warn));
    }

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
        // "scan" warns only; it is also what Rust projects without a table get.
        let p = parse_policy("[swarog]\nenable = \"scan\"\n").unwrap();
        assert_eq!((p.enable, p.on_violation), (Enable::Scan, OnViolation::Warn));
        assert_eq!(parse_policy_or("", default_enable(false)).unwrap(), p);
        assert_eq!(parse_policy_or("", default_enable(true)).unwrap(), Policy::default());
        for t in ["[swarog]\n", "[swarog]\non_violation = \"warn\"\n", "[swarog]\nallow = [\"aes-table\"]\n"] {
            assert_eq!(parse_policy_or(t, Enable::Scan).unwrap().enable, Enable::Auto, "{t}: a table without enable means auto");
        }
        for t in ["on_violation = \"error\"", "on_violation = \"warn\"", "allow = [\"aes-table\"]"] {
            assert!(parse_policy(&format!("[swarog]\nenable = \"scan\"\n{t}\n")).unwrap_err().contains("only warns"), "{t}");
        }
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
            plan(Policy::default(), &profile(IVY), None, &env, Some(PluginIdentity { wrapper_sha256: "w".into(), ..plugin.clone() })).cache_string(),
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
    fn scan_prefetchw_is_a_hint_in_64_bit_code_only() {
        // prefetchw [rax]; the same bytes are prefetchw [eax] in 32-bit code.
        const PREFETCHW: &[u8] = &[0x0f, 0x0d, 0x08];
        let r = scan_bytes(PREFETCHW, IVY);
        assert_eq!((r.prefetchw_as_hint, r.outside), (1, 0), "{:?}", r);
        // Nothing else is let through with it.
        let r = scan_bytes(&[PREFETCHW, LZCNT].concat(), IVY);
        assert_eq!((r.prefetchw_as_hint, r.outside), (1, 1), "{:?}", r);
        // prefetchwt1 [rax] stays a violation.
        let r = scan_bytes(&[0x0f, 0x0d, 0x10], IVY);
        assert_eq!((r.prefetchw_as_hint, r.outside), (0, 1), "{:?}", r);
        // 32-bit code: a violation.
        let d = std::env::temp_dir().join(format!("koval_scan32_{}", uuid::Uuid::new_v4()));
        std::fs::write(&d, elf32_with_code(PREFETCHW)).unwrap();
        let flags: Vec<String> = IVY.iter().map(|s| s.to_string()).collect();
        let r = scan_elf(&d, &flags).unwrap().unwrap();
        std::fs::remove_file(&d).ok();
        assert_eq!((r.instructions, r.prefetchw_as_hint, r.outside), (1, 0, 1), "{:?}", r);
    }

    /// Minimal ELF32 i386 file with one executable section.
    fn elf32_with_code(code: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 52];
        b[..4].copy_from_slice(b"\x7fELF");
        (b[4], b[5], b[6]) = (1, 1, 1);
        b[16] = 2; // ET_EXEC
        b[18] = 3; // EM_386
        let shoff = 52 + code.len();
        b[32..36].copy_from_slice(&(shoff as u32).to_le_bytes());
        b[46] = 40; // e_shentsize
        b[48] = 2; // e_shnum: the null section and .text
        b.extend_from_slice(code);
        let mut sh = [0u8; 80];
        sh[44] = 1; // SHT_PROGBITS
        sh[48] = 6; // SHF_ALLOC | SHF_EXECINSTR
        sh[56..60].copy_from_slice(&52u32.to_le_bytes());
        sh[60..64].copy_from_slice(&(code.len() as u32).to_le_bytes());
        b.extend_from_slice(&sh);
        b
    }

    #[test]
    fn scan_tzcnt_is_noted_lzcnt_is_a_violation() {
        let r = scan_bytes(&[TZCNT, LZCNT].concat(), IVY);
        assert_eq!((r.tzcnt_on_non_bmi, r.outside), (1, 1), "{:?}", r);
        let r = scan_bytes(&[TZCNT, LZCNT].concat(), HASWELL);
        assert_eq!((r.tzcnt_on_non_bmi, r.outside), (0, 0));
    }

    #[test]
    fn scan_ignores_non_elf_files_and_refuses_broken_x86_ones() {
        let d = std::env::temp_dir().join(format!("koval_scan_{}", uuid::Uuid::new_v4()));
        std::fs::write(&d, b"#!/bin/sh\necho hi\n").unwrap();
        assert!(scan_elf(&d, &[]).unwrap().is_none());
        let mut e = elf_with_code(VPADDD_YMM);
        e.truncate(80); // section headers gone: must not pass as "not code"
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap_err().contains("malformed"));
        let mut e = elf_with_code(VPADDD_YMM);
        e[60] = 0; // no section table (e_shnum)
        e[61] = 0;
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap_err().contains("malformed"));
        let mut e = elf_with_code(VPADDD_YMM);
        e[18] = 183; // aarch64
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap().is_none());
        std::fs::remove_file(&d).ok();
    }

    #[test]
    fn stale_exceptions_are_named_and_used_ones_are_not() {
        let entry = |features: &[&str]| Exception {
            file: "p*".to_string(),
            features: features.iter().map(|f| f.to_string()).collect(),
            reason: "r".to_string(),
            until: "roadmap".to_string(),
        };
        let scan = |needs: &[&str]| {
            vec![ScanResult {
                file: "prog".to_string(),
                outside: needs.len() as u64,
                by_needs: needs.iter().map(|k| (k.to_string(), 1)).collect(),
                ..Default::default()
            }]
        };
        let stale = |e: &[Exception], s: &[ScanResult]| -> Vec<String> {
            exception_warnings(e, s).into_iter().filter(|w| w.contains("not needed")).collect()
        };
        let two = [entry(&["lzcnt"]), entry(&["avx2"])];
        // Same glob, both used: nothing to remove, and each gets its record.
        assert!(stale(&two, &scan(&["lzcnt", "avx2"])).is_empty());
        assert_eq!(applied_exceptions(&scan(&["lzcnt", "avx2"]), &two).len(), 2);
        // One used: only the other is named.
        let w = stale(&two, &scan(&["avx2"]));
        assert!(w.len() == 1 && w[0].contains("lzcnt"), "{:?}", w);
        // One finding that needs both entries together.
        assert!(stale(&[entry(&["avx2"]), entry(&["fma"])], &scan(&["avx2+fma"])).is_empty());
        // Half a cover accepts nothing.
        assert_eq!(stale(&[entry(&["avx2"])], &scan(&["avx2+fma"])).len(), 1);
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

    // ---- [[swarog.exception]] ----

    fn ex(extra: &str) -> String {
        format!("[swarog]\nenable = true\n[[swarog.exception]]\n{}", extra)
    }

    const GOOD_EX: &str = "file = \"libmtmd.so*\"\nfeatures = [\"lzcnt\"]\nreason = \"lzcnt behind a CPUID check in miniaudio\"\nuntil = \"swarog doctor guard detection - roadmap Binary insight item 1\"\n";

    #[test]
    fn exception_parses_and_defaults_stay() {
        assert!(parse_policy("[swarog]\nenable = true\n").unwrap().exceptions.is_empty());
        let p = parse_policy(&ex(GOOD_EX)).unwrap();
        assert_eq!(p.on_violation, OnViolation::Error, "an exception does not change on_violation");
        assert_eq!(p.exceptions.len(), 1);
        assert_eq!(p.exceptions[0].features, ["lzcnt"]);
        assert!(p.exceptions[0].until_date().is_none());
        let soon = crate::clock::add_days(crate::clock::today(), 30).to_string();
        let p = parse_policy(&ex(&format!("file = \"a\"\nfeatures = [\"AVX2\", \"avx2\"]\nreason = \"r\"\nuntil = \"{}\"\n", soon))).unwrap();
        assert_eq!(p.exceptions[0].features, ["avx2"]);
        assert!(p.exceptions[0].until_date().is_some());
        // forge still parses
        assert!(toml::from_str::<crate::forge::KovalToml>(&ex(GOOD_EX)).is_ok());
    }

    #[test]
    fn exception_requires_reason_and_until() {
        let all = |skip: &str| {
            let mut s = String::new();
            for (k, v) in [
                ("file", "\"libx.so\""),
                ("features", "[\"lzcnt\"]"),
                ("reason", "\"guarded\""),
                ("until", "\"roadmap item 1\""),
            ] {
                if k != skip {
                    s.push_str(&format!("{} = {}\n", k, v));
                }
            }
            s
        };
        assert!(parse_policy(&ex(&all(""))).is_ok());
        for missing in ["file", "features", "reason", "until"] {
            let e = parse_policy(&ex(&all(missing))).expect_err(missing);
            assert!(e.starts_with(CODE_EXCEPTION) && e.contains(missing), "{}", e);
        }
        for bad in [
            "reason = \"\"",
            "reason = \"   \"",
            "until = \"\"",
            "until = \"soon\"",
            "until = \"2026-13-45\"",
            "until = \"2026-1-5\"",
            "until = \"2099-01-01\"",
            "until = \"someday\"",
            "features = []",
            "features = [\"avx 2\"]",
            "features = [\"\"]",
            "file = \"\"",
            "file = \"*\"",
            "file = \"a/b\"",
            "file = \"../x\"",
            "reason = \"a\\nb\"",
            "colour = \"red\"",
        ] {
            let key = bad.split(' ').next().unwrap();
            let body: String = all(key) + bad + "\n";
            assert!(parse_policy(&ex(&body)).is_err(), "must be refused: {}", bad);
        }
        // exceptions need SWARog enabled
        assert!(parse_policy(&format!("[swarog]\nenable = false\n[[swarog.exception]]\n{}", GOOD_EX)).is_err());
    }

    #[test]
    fn exception_expiry_is_an_error_with_a_code() {
        let today = crate::clock::parse_date("2026-12-18").unwrap();
        let mk = |until: &str| Policy {
            exceptions: vec![Exception { file: "a".into(), features: vec!["lzcnt".into()], reason: "r".into(), until: until.into() }],
            ..Policy::default()
        };
        assert!(check_exceptions_current(&mk("2026-12-18"), today).is_ok(), "valid through the day itself");
        assert!(check_exceptions_current(&mk("2027-01-01"), today).is_ok());
        assert!(check_exceptions_current(&mk("roadmap item"), today).is_ok());
        let e = check_exceptions_current(&mk("2026-12-17"), today).unwrap_err();
        assert!(e.starts_with(CODE_EXCEPTION) && e.contains("expired"), "{}", e);
    }

    #[test]
    fn glob() {
        assert!(glob_match("libmtmd.so*", "libmtmd.so"));
        assert!(glob_match("libmtmd.so*", "libmtmd.so.1.2"));
        assert!(glob_match("*.so", "libx.so"));
        assert!(glob_match("lib?.so", "libx.so"));
        assert!(glob_match("a*b*c", "aXbYc"));
        assert!(!glob_match("libmtmd.so*", "libmtmd.a"));
        assert!(!glob_match("lib?.so", "libxy.so"));
        assert!(!glob_match("libmtmd.so", "libmtmd.so.1"));
        assert!(!glob_match("a*b", "a"));
    }

    fn lz_scan(file: &str) -> ScanResult {
        let mut r = scan_bytes(&[LZCNT, VPADDD_YMM, RET].concat(), IVY);
        r.file = file.to_string();
        r
    }

    fn lz_exc(file: &str, feats: &[&str]) -> Exception {
        Exception { file: file.into(), features: feats.iter().map(|s| s.to_string()).collect(), reason: "guarded".into(), until: "roadmap x".into() }
    }

    #[test]
    fn exception_covers_only_named_file_and_features() {
        let r = lz_scan("libmtmd.so");
        assert_eq!(r.outside, 2, "{:?}", r);
        assert_eq!(r.by_needs.get("lzcnt"), Some(&1));
        assert_eq!(r.by_needs.get("avx2"), Some(&1));
        let scans = vec![r.clone(), lz_scan("llama-cli")];
        // lzcnt only: the avx2 finding stays an error
        let left = uncovered(&scans, &[lz_exc("libmtmd.so*", &["lzcnt"])]);
        assert_eq!((left[0].outside, left[1].outside), (1, 2));
        assert_eq!(left[0].violations.len(), 1);
        assert_eq!(left[0].violations[0].needs, ["avx2"]);
        // both features: libmtmd is clean, the other file is untouched
        let left = uncovered(&scans, &[lz_exc("libmtmd.so*", &["lzcnt", "avx2"])]);
        assert_eq!((left[0].outside, left[1].outside), (0, 2));
        assert!(left[0].by_mnemonic.is_empty());
        // a different file pattern covers nothing
        assert_eq!(uncovered(&scans, &[lz_exc("libother*", &["lzcnt", "avx2"])]), scans);
        // no exceptions: unchanged
        assert_eq!(uncovered(&scans, &[]), scans);
        // two exceptions on the same file add up
        let left = uncovered(&scans, &[lz_exc("libmtmd.so", &["lzcnt"]), lz_exc("*.so", &["avx2"])]);
        assert_eq!(left[0].outside, 0);
    }

    #[test]
    fn exception_is_judged_on_all_instructions_not_the_listed_ones() {
        // more findings than SCAN_LIST_MAX: the covered feature is listed first,
        // the uncovered one only shows in by_needs.
        let mut r = ScanResult { file: "lib.so".into(), outside: 0, ..Default::default() };
        for i in 0..(SCAN_LIST_MAX as u64 + 5) {
            r.outside += 1;
            *r.by_needs.entry("lzcnt".into()).or_insert(0) += 1;
            if r.violations.len() < SCAN_LIST_MAX {
                r.violations.push(Violation { address: format!("{:#x}", i), instruction: "lzcnt".into(), needs: vec!["lzcnt".into()], function: None, guard: None, reason: None });
            }
        }
        r.outside += 1;
        r.by_needs.insert("avx2".into(), 1);
        let left = uncovered(std::slice::from_ref(&r), &[lz_exc("lib.so", &["lzcnt"])]);
        assert_eq!(left[0].outside, 1, "the hidden avx2 finding must stay an error");
    }

    #[test]
    fn applied_exceptions_record_reason_and_until() {
        let scans = vec![lz_scan("libmtmd.so"), lz_scan("llama-cli")];
        let a = applied_exceptions(&scans, &[lz_exc("libmtmd.so*", &["lzcnt"])]);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].file.as_str(), a[0].instructions, a[0].reason.as_str(), a[0].until.as_str()), ("libmtmd.so", 1, "guarded", "roadmap x"));
        assert!(applied_exceptions(&scans, &[]).is_empty());
    }

    #[test]
    fn exceptions_are_part_of_the_cache_string() {
        let env = HashMap::new();
        let mk = |p: Policy| plan(p, &profile(IVY), None, &env, None).cache_string();
        let base = Policy { enable: Enable::On, ..Policy::default() };
        let mut with = base.clone();
        with.exceptions.push(lz_exc("libmtmd.so*", &["lzcnt"]));
        assert_ne!(mk(base), mk(with));
    }
}
