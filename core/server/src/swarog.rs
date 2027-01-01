//! SWARog in C/C++ and Rust builds: policy, target features, guest environment,
//! the host-side ISA scan of returned binaries, and the build metadata.
//!
//! Design: `plugins/swarog/docs/koval-integration.md`. In short:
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
//! The target decides whether there is a scan, never what the profile names
//! above the baseline. A job that was not scanned says so, and why, in
//! `build_metadata.isa_scan`.
//!
//! The guest is untrusted: the verdict on a binary comes from the host scan
//! (`scan_elf`), never from anything the guest reports. The per-module
//! reports the pass writes in the guest are recorded as guest claims.

use crate::said::{said, Said};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use schema::HardwareProfile;
use serde::{Deserialize, Serialize};

use crate::hwdefaults::{self, CpuFeature, Family};

/// Paths inside the C/C++ guest image (`plugins/c/build-c-image.sh`).
pub const GUEST_CC: &str = "/usr/lib/koval/swarog/bin/cc";
pub const GUEST_CXX: &str = "/usr/lib/koval/swarog/bin/c++";
/// Image manifest of the plugin, read on the host from the trusted image.
pub const IMAGE_MANIFEST: &str = "etc/koval/swarog.json";
/// Subdirectory of the guest's output directory that carries the reports.
/// It never reaches the artifact archive.
pub const REPORT_SUBDIR: &str = ".koval-swarog";

/// Error codes at the start of a failed job's message (catalogue:
/// `clients/client/src/error.rs`).
pub const CODE_ISA: &str = "KV-B0002";
pub const CODE_FAILED: &str = "KV-B0003";
/// An invalid or expired `[[swarog.exception]]`.
pub const CODE_EXCEPTION: &str = "KV-B0004";

/// Opt-ins the pass knows (`SWAROG_ALLOW`); anything else is refused. They are the
/// `opt_in` keys of `plugins/swarog/rules/*.automagicon` (checked by a test).
pub const OPT_INS: &[&str] = &["rtm-abort", "clflush-nop", "rdtscp-lfence", "rdseed-getrandom", "aes-table", "fma-unfused"];

/// Limits on the guest-written reports (untrusted input).
const REPORT_MAX_FILES: usize = 20_000;
const REPORT_MAX_FILE_BYTES: u64 = 4 << 20;
const REPORT_MAX_TOTAL_BYTES: u64 = 64 << 20;
/// Different versions, targets and opt-ins kept of all reports together, of each kind.
const REPORT_MAX_VALUES: usize = 64;
/// Places in assembly files kept from the reports.
const REPORT_MAX_SITES: usize = 2000;
/// Bytes of their texts: the record goes into the database and the signed statement.
const REPORT_MAX_SITE_TEXT: usize = 512 << 10;
/// Largest file the scanner reads.
pub(crate) const SCAN_MAX_FILE_BYTES: u64 = swarog_doctor::MAX_FILE_BYTES;
/// `swarog_doctor::scan::UNDECODABLE_MAX`; a test reaches a small one.
const SCAN_UNDECODABLE_MAX: usize = if cfg!(test) { 4 } else { swarog_doctor::scan::UNDECODABLE_MAX };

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

/// Floating-point mode on 32-bit x87 targets without SSE/SSE2 (`SWAROG_X87`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum X87 {
    /// Keep 80-bit x87 intermediates and warn (default).
    #[default]
    Fast,
    /// Round each `float` result through a 32-bit store/load; `double` still warns.
    Exact,
}

/// `[swarog]` of a `koval.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Policy {
    pub enable: Enable,
    /// Opt-ins, sorted and deduplicated; only from `koval.toml`.
    pub allow: Vec<String>,
    pub on_violation: OnViolation,
    /// `x87 = "fast" | "exact"` (`SWAROG_X87`).
    pub x87: X87,
    /// `[[swarog.exception]]`: findings of the host scan that are accepted
    /// (as warnings) for named files, temporarily and with a reason.
    pub exceptions: Vec<Exception>,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { enable: Enable::Auto, allow: Vec::new(), on_violation: OnViolation::Error, x87: X87::Fast, exceptions: Vec::new() }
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

fn exc_err(msg: Said) -> Said {
    said!("{code}: koval.toml [[swarog.exception]]: {msg}", code = CODE_EXCEPTION, msg)
}

/// Refuses an expired date (`until` before `today`). Called by the worker on
/// every job, so an exception stops working on the day after its date.
pub fn check_exceptions_current(policy: &Policy, today: crate::clock::Date) -> Result<(), Said> {
    for e in &policy.exceptions {
        if let Some(d) = e.until_date() {
            if d < today {
                return Err(exc_err(said!("the exception for {file} expired on {d} (reason: {reason}); fix the cause and remove it, or renew it with a new until", file = format!("{:?}", e.file), d, reason = e.reason)));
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
    x87: Option<String>,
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
pub fn parse_policy(raw_toml: &str) -> Result<Policy, Said> {
    parse_policy_or(raw_toml, Enable::Auto)
}

/// What a project without a `[swarog]` table gets: the language's
/// `pass_default`. C/C++: `auto`. Rust: `scan`
/// (owner decision 2026-12-19): most crates with instructions above the target
/// run them only after `is_x86_feature_detected!`, which the scan cannot see,
/// so judging them would break builds that work. To be revisited when the scan
/// recognises CPUID guards.
pub fn enable_of(pass_default: &str) -> Enable {
    match pass_default {
        "on" => Enable::On,
        "auto" => Enable::Auto,
        "off" => Enable::Off,
        _ => Enable::Scan,
    }
}

/// [`enable_of`] the built-in C/C++ (`true`) or Rust description, for tests.
#[cfg(test)]
pub fn default_enable(c: bool) -> Enable {
    enable_of(&crate::backend::by_id(if c { "c" } else { "rust" }).expect("built in").language().pass_default)
}

/// `parse_policy` with the mode used when there is no `[swarog]` table at all.
pub fn parse_policy_or(raw_toml: &str, without_table: Enable) -> Result<Policy, Said> {
    let f: RawFile = toml::from_str(raw_toml).map_err(|e| said!("koval.toml [swarog]: {why}", why = e.message()))?;
    let no_table = f.swarog.is_none();
    let t = f.swarog.unwrap_or_default();
    let enable = match t.enable {
        None if no_table => without_table,
        None => Enable::Auto,
        Some(RawEnable::Bool(true)) => Enable::On,
        Some(RawEnable::Bool(false)) => Enable::Off,
        Some(RawEnable::Str(s)) if s == "auto" => Enable::Auto,
        Some(RawEnable::Str(s)) if s == "scan" => Enable::Scan,
        Some(RawEnable::Str(s)) => return Err(said!("koval.toml [swarog] enable: expected true, false, \"auto\" or \"scan\", not {text}", text = format!("{:?}", s))),
    };
    let mut allow = t.allow.unwrap_or_default();
    for a in &allow {
        if !OPT_INS.contains(&a.as_str()) {
            return Err(said!("koval.toml [swarog] allow: unknown opt-in {a} (known: {opt_ins})", a = format!("{:?}", a), opt_ins = OPT_INS.join(", ")));
        }
    }
    allow.sort();
    allow.dedup();
    if enable == Enable::Scan && (!allow.is_empty() || t.on_violation.is_some() || t.x87.is_some()) {
        return Err(said!("koval.toml [swarog]: enable = \"scan\" only warns; allow, on_violation and x87 need \"auto\" or true"));
    }
    let on_violation = match t.on_violation.as_deref() {
        None if enable == Enable::Scan => OnViolation::Warn,
        None | Some("error") => OnViolation::Error,
        Some("warn") => OnViolation::Warn,
        Some(o) => return Err(said!("koval.toml [swarog] on_violation: expected \"error\" or \"warn\", not {other}", other = format!("{:?}", o))),
    };
    let x87 = match t.x87.as_deref() {
        None | Some("fast") => X87::Fast,
        Some("exact") => X87::Exact,
        Some(o) => return Err(said!("koval.toml [swarog] x87: expected \"fast\" or \"exact\", not {other}", other = format!("{:?}", o))),
    };
    let raw_ex = t.exception.unwrap_or_default();
    if enable == Enable::Off && (!allow.is_empty() || t.on_violation.is_some() || t.x87.is_some() || !raw_ex.is_empty()) {
        return Err(said!("koval.toml [swarog]: allow, on_violation, x87 and exception need SWARog enabled (enable = false)"));
    }
    let exceptions = parse_exceptions(raw_ex, crate::clock::today())?;
    Ok(Policy { enable, allow, on_violation, x87, exceptions })
}

/// The `swarog` keys of a build request (validated by `options::validate`)
/// over the project's policy. `enable` only ever adds checking.
pub fn apply_request(policy: &mut Policy, request: &schema::SwarogRequest) -> Result<(), Said> {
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
            return Err(said!("swarog.allow of the request needs SWARog: add swarog.enable = \"auto\" or true"));
        }
        let mut allow = allow.clone();
        allow.sort();
        allow.dedup();
        policy.allow = allow;
    }
    Ok(())
}

fn parse_exceptions(raw: Vec<RawException>, today: crate::clock::Date) -> Result<Vec<Exception>, Said> {
    if raw.len() > EXCEPTION_MAX_COUNT {
        return Err(exc_err(said!("at most {exception_max_count} entries", exception_max_count = EXCEPTION_MAX_COUNT)));
    }
    let mut out = Vec::new();
    for (n, r) in raw.into_iter().enumerate() {
        let at = |m: Said| exc_err(said!("entry {count}: {what}", count = n + 1, what = m));
        let file = r.file.ok_or_else(|| at(said!("file is required (a file name or glob such as \"libmtmd.so*\")")))?;
        if file.is_empty()
            || file.len() > 128
            || !file.chars().all(|c| c.is_ascii_alphanumeric() || "._+-*?".contains(c))
            || file.chars().all(|c| c == '*' || c == '?')
        {
            return Err(at(said!("file must be a file name or glob of letters, digits and . _ + - * ? (not just wildcards, no '/')")));
        }
        let mut features = r.features.ok_or_else(|| at(said!("features is required (the ISA features allowed in these files)")))?;
        if features.is_empty() || features.len() > 16 {
            return Err(at(said!("features must name 1 to 16 features")));
        }
        for f in features.iter_mut() {
            *f = f.to_ascii_lowercase();
            if f.is_empty() || f.len() > 32 || !f.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                return Err(at(said!("invalid feature name {file}", file = format!("{:?}", f))));
            }
        }
        features.sort();
        features.dedup();
        let reason = r.reason.map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).ok_or_else(|| at(said!("reason is required (why the code is safe, e.g. \"lzcnt behind a CPUID check\")")))?;
        if reason.len() > 500 || reason.chars().any(|c| c.is_control()) {
            return Err(at(said!("reason is longer than 500 characters or has control characters")));
        }
        let until = r
            .until
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .ok_or_else(|| at(said!("until is required (a date YYYY-MM-DD, or a roadmap item such as \"swarog doctor guard detection - roadmap Binary insight item 1\")")))?;
        if until.len() > 300 || until.chars().any(|c| c.is_control()) {
            return Err(at(said!("until is longer than 300 characters or has control characters")));
        }
        match crate::clock::parse_date(&until) {
            Some(d) => {
                if crate::clock::days_between(today, d) > EXCEPTION_MAX_DAYS {
                    return Err(at(said!("until {until} is more than {exception_max_days} days ahead; use a nearer date or a roadmap item", until, exception_max_days = EXCEPTION_MAX_DAYS)));
                }
            }
            None => {
                let looks_like_date = until.len() >= 8 && until.chars().take(4).all(|c| c.is_ascii_digit()) && until.as_bytes().get(4) == Some(&b'-');
                if looks_like_date && !until.to_ascii_lowercase().contains("roadmap") {
                    return Err(at(said!("until {until} is not a valid date (YYYY-MM-DD)", until = format!("{:?}", until))));
                }
                if !until.to_ascii_lowercase().contains("roadmap") {
                    return Err(at(said!("until must be a date (YYYY-MM-DD) or name a roadmap item (the text must contain \"roadmap\")")));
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
    // without these SWARog would compute the tiles in software on a processor that has them
    ("amx_tile", "amx-tile", &[]),
    ("amx_int8", "amx-int8", &["amx-tile"]),
    ("amx_bf16", "amx-bf16", &["amx-tile"]),
    ("amx_fp16", "amx-fp16", &["amx-tile"]),
    ("amx_complex", "amx-complex", &["amx-tile"]),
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
/// `x86-64`. Empty when the target or profile is not x86, and for a profile
/// that names nothing above that baseline; it says nothing about the scan.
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
    /// `swarog-as` and its compiler wrapper (empty in an image without them).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub assembler_sha256: String,
    #[serde(default)]
    pub smoke_test: String,
}

impl PluginIdentity {
    /// Of an image that a publisher made: short plain words and digests, as they
    /// go into the plan and the signed statement. The name of what is not.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        let plain = |s: &str| s.len() <= 500 && koval_plugin_format::text::is_plain_line(s);
        let digest = |s: &str| s.is_empty() || (s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        let fields = [
            ("swarog_version", plain(&self.swarog_version)),
            ("commit", plain(&self.commit)),
            ("llvm_version", plain(&self.llvm_version)),
            ("plugin_path", plain(&self.plugin_path)),
            ("smoke_test", plain(&self.smoke_test)),
            ("plugin_sha256", digest(&self.plugin_sha256)),
            ("wrapper_sha256", digest(&self.wrapper_sha256)),
            ("assembler_sha256", digest(&self.assembler_sha256)),
        ];
        fields.into_iter().find(|(_, good)| !good).map_or(Ok(()), |(name, _)| Err(name))
    }

    pub fn cache_string(&self) -> String {
        let mut s = format!(
            "swarog={};commit={};llvm={};sha256={}",
            self.swarog_version, self.commit, self.llvm_version, self.plugin_sha256
        );
        if !self.wrapper_sha256.is_empty() {
            s.push_str(&format!(";wrapper={}", self.wrapper_sha256));
        }
        if !self.assembler_sha256.is_empty() {
            s.push_str(&format!(";assembler={}", self.assembler_sha256));
        }
        s
    }
}

/// The longest file of the image of a plugin that is read.
const MAX_IMAGE_MANIFEST: u64 = 1 << 20;

/// Reads SWARog's manifest out of the root image. `Ok(None)` when the image has
/// no SWARog, or its compilers load no passes.
pub fn plugin_identity<'a>(image: impl Into<crate::sandbox::Image<'a>>) -> Result<Option<PluginIdentity>, Said> {
    let image = image.into();
    if !image.passes {
        return Ok(None);
    }
    #[cfg(test)]
    if let Some(id) = test_images::get(image.path) {
        return Ok(id);
    }
    let Some(text) = image_file(image, IMAGE_MANIFEST)? else { return Ok(None) };
    let id: PluginIdentity = serde_json::from_slice(&text).map_err(|e| said!("build image {path}: bad {image_manifest}: {why}", path = image.path.display(), image_manifest = IMAGE_MANIFEST, why = e))?;
    if image.of_plugin.is_some() {
        id.check().map_err(|what| said!("the image of a plugin: its {image_manifest} has no plain {what}", image_manifest = IMAGE_MANIFEST, what))?;
    }
    Ok(Some(id))
}

/// The compiler that loads a pass: a pass fits exactly this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Compiler {
    Rust {
        /// All of `rustc -vV`: it names the commit and LLVM's version.
        rustc: String,
        /// The pass's wrapper starts no other.
        rustc_path: String,
    },
    Clang {
        /// `19.1.7`
        llvm: String,
    },
}

impl std::fmt::Display for Compiler {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let text = match self {
            Compiler::Clang { llvm } => format!("LLVM {llvm}"),
            Compiler::Rust { rustc, .. } => {
                let of = |start: &str| rustc.lines().find_map(|l| l.strip_prefix(start)).unwrap_or("?");
                format!("{} with LLVM {}", rustc.lines().next().unwrap_or("rustc ?"), of("LLVM version: "))
            }
        };
        f.write_str(&koval_plugin_format::text::clean_line(&text, 160))
    }
}

/// The compiler of a root image, as its records in `/etc/koval` say: `llvm` is
/// the number of the language's hook. `None`: they do not.
pub fn image_compiler(image: crate::sandbox::Image, llvm: &str) -> Result<Option<Compiler>, Said> {
    #[derive(Deserialize)]
    struct Toolchain {
        rustc: String,
        rustc_path: String,
    }
    #[cfg(test)]
    if let Some(c) = test_images::compiler(image.path) {
        return c.map(Some).map_err(Said::from);
    }
    if let Some(text) = image_file(image, "etc/koval/plugin.json")? {
        if let Ok(t) = serde_json::from_slice::<Toolchain>(&text) {
            return Ok(Some(Compiler::Rust { rustc: t.rustc, rustc_path: t.rustc_path }));
        }
    }
    let Some(text) = image_file(image, "etc/koval/packages.txt")? else { return Ok(None) };
    Ok(llvm_package(&String::from_utf8_lossy(&text), llvm).map(|llvm| Compiler::Clang { llvm }))
}

/// The version of `libllvm<llvm>` in a list of Debian packages, without epoch
/// and revision: `libllvm19:amd64\t1:19.1.7-3+b1` gives `19.1.7`.
fn llvm_package(list: &str, llvm: &str) -> Option<String> {
    let version = list.lines().filter_map(|l| l.split_once('\t')).find(|(name, _)| name.split(':').next() == Some(&format!("libllvm{llvm}")))?.1;
    let version = version.split_once(':').map_or(version, |(_, v)| v);
    Some(version.rsplit_once('-').map_or(version, |(v, _)| v).to_string())
}

/// A small file of a root image, read with `unsquashfs` (nothing from the guest
/// is used). The image of the server's settings is trusted; one that came with a
/// plugin is read in a sandbox, after it was compared with the plugin's
/// manifest. Cached per (path, size, mtime), and that of a plugin per digest: the
/// first look hashes the whole image.
pub(crate) fn image_file(image: crate::sandbox::Image, name: &str) -> Result<Option<Vec<u8>>, Said> {
    use std::sync::{Mutex, OnceLock};
    let crate::sandbox::Image { path: rootfs, of_plugin, .. } = image;
    #[cfg(test)]
    if let Some(text) = test_images::file(rootfs, name) {
        return Ok(Some(text));
    }
    type Key = (std::path::PathBuf, u64, std::time::SystemTime);
    type Entries = BTreeMap<(String, String), (Key, Option<Vec<u8>>)>;
    static CACHE: OnceLock<Mutex<Entries>> = OnceLock::new();
    let (ks, key): (String, Key) = match of_plugin {
        Some(sha384) => (format!("sha384:{sha384}"), (Default::default(), 0, std::time::UNIX_EPOCH)),
        None => {
            let m = std::fs::metadata(rootfs).map_err(|e| said!("{rootfs}: {why}", rootfs = rootfs.display(), why = e))?;
            (rootfs.to_string_lossy().to_string(), (rootfs.to_path_buf(), m.len(), m.modified().map_err(|e| e.to_string())?))
        }
    };
    let ks = (ks, name.to_string());
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Some((k, v)) = cache.lock().unwrap().get(&ks) {
        if *k == key {
            return Ok(v.clone());
        }
    }
    let tool = ["/usr/bin/unsquashfs", "/usr/sbin/unsquashfs", "/bin/unsquashfs"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .ok_or("unsquashfs (squashfs-tools) is needed on the host to read what a build image or a block says of itself")?;
    let found = if let Some(sha384) = of_plugin {
        crate::plugins::store::file_of_image(tool, rootfs, sha384, name, MAX_IMAGE_MANIFEST).map_err(|e| match e {
            crate::plugins::Refused::Modified => Said::from(crate::plugins::build::Stop::from(e)),
            e => said!("the image of a plugin: {said}", said = e.said().en),
        })?
    } else {
        let out = std::process::Command::new(tool).arg("-cat").arg(rootfs).arg(name).output().map_err(|e| said!("unsquashfs: {why}", why = e))?;
        Some(out.stdout).filter(|o| out.status.success() && !o.is_empty())
    };
    cache.lock().unwrap().insert(ks, (key, found.clone()));
    Ok(found)
}

/// Test builds only: lets a test say that a stand-in image has the plugin, so
/// that it needs no squashfs tools.
#[cfg(test)]
pub(crate) mod test_images {
    use super::PluginIdentity;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    static IMAGES: Mutex<Vec<(PathBuf, Option<PluginIdentity>)>> = Mutex::new(Vec::new());

    pub fn serve(rootfs: &Path, id: PluginIdentity) {
        IMAGES.lock().unwrap_or_else(|e| e.into_inner()).push((rootfs.to_path_buf(), Some(id)));
    }

    static FILES: Mutex<Vec<(PathBuf, String, Vec<u8>)>> = Mutex::new(Vec::new());

    /// This file, which is no squashfs, answers so for the file `name` in it.
    pub fn holds(image: &Path, name: &str, text: &str) {
        FILES.lock().unwrap_or_else(|e| e.into_inner()).push((image.to_path_buf(), name.to_string(), text.into()));
    }

    pub(super) fn file(image: &Path, name: &str) -> Option<Vec<u8>> {
        let files = FILES.lock().unwrap_or_else(|e| e.into_inner());
        files.iter().rev().find(|(p, n, _)| p == image && n == name).map(|(_, _, text)| text.clone())
    }

    /// This one holds no SWARog.
    pub fn plain(rootfs: &Path) {
        IMAGES.lock().unwrap_or_else(|e| e.into_inner()).push((rootfs.to_path_buf(), None));
    }

    /// What was said last. `None`: nothing.
    pub(super) fn get(rootfs: &Path) -> Option<Option<PluginIdentity>> {
        let images = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
        images.iter().rev().find(|(p, _)| p == rootfs).map(|(_, id)| id.clone())
    }

    /// Who the SWARog of a VM test is.
    pub fn identity(cfg: &crate::sandbox::Config) -> PluginIdentity {
        super::plugin_identity(&cfg.rootfs).expect("unsquashfs").expect("the image has no SWARog manifest")
    }

    /// From here on this image, which holds none, answers with the pass of
    /// KOVAL_TEST_PASS in `folder`, which its builds get.
    pub fn by_pass(rootfs: &Path, folder: &str) {
        let disk = std::env::var("KOVAL_TEST_PASS").expect("KOVAL_TEST_PASS");
        assert_eq!(super::image_file(rootfs.into(), super::IMAGE_MANIFEST), Ok(None), "an image without SWARog");
        let all: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var("KOVAL_TEST_PASSES").expect("KOVAL_TEST_PASSES")).unwrap()).unwrap();
        eprintln!("SWARog from {disk}, {folder}");
        serve(rootfs, serde_json::from_value(all[folder.trim_start_matches("llvm-")]["pass"].clone()).unwrap());
    }

    static COMPILERS: Mutex<Vec<(PathBuf, Result<super::Compiler, String>)>> = Mutex::new(Vec::new());

    pub fn compiled_by(rootfs: &Path, compiler: super::Compiler) {
        COMPILERS.lock().unwrap_or_else(|e| e.into_inner()).push((rootfs.to_path_buf(), Ok(compiler)));
    }

    /// Its records cannot be read.
    pub fn silent(rootfs: &Path) {
        COMPILERS.lock().unwrap_or_else(|e| e.into_inner()).push((rootfs.to_path_buf(), Err("no image".into())));
    }

    pub(super) fn compiler(rootfs: &Path) -> Option<Result<super::Compiler, String>> {
        let all = COMPILERS.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().rev().find(|(p, _)| p == rootfs).map(|(_, c)| c.clone())
    }
}

// ---------------------------------------------------------------------------
// Plan of one job
// ---------------------------------------------------------------------------

/// Where the SWARog of a build comes from, as `plugins::build::Passing` found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PassOrigin {
    #[default]
    Image,
    Plugin(crate::plugins::scan::ScannedBy),
    /// Nowhere, and why.
    Stopped(Said),
}

impl PassOrigin {
    pub fn stopped(&self) -> Option<&Said> {
        match self {
            PassOrigin::Stopped(why) => Some(why),
            _ => None,
        }
    }
}

/// What the worker does for one job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub policy: Policy,
    /// Scan the returned binaries on the host (x86 targets, SWARog not off).
    pub scan: bool,
    /// Why this job's result cannot be scanned, whatever the policy says.
    pub unscannable: Option<Said>,
    /// Build with SWARog from the start (`enable = true`).
    pub first_with_swarog: bool,
    /// Target features in LLVM spelling (scan and pass).
    pub features: Vec<String>,
    /// The project sets `CC`/`CXX` itself; SWARog cannot be applied.
    pub compiler_overridden: Option<String>,
    pub plugin: Option<PluginIdentity>,
    pub origin: PassOrigin,
    /// `-mcpu` of the pass, and the guest's compiler wrappers (`ctarget`).
    pub target_cpu: &'static str,
    pub compilers: (&'static str, &'static str),
}

impl Plan {
    /// Text for the cache key: everything that decides what this job builds.
    pub fn cache_string(&self) -> String {
        let mut s = format!(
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
        );
        // Keep the default `fast` string unchanged so pinned cache keys remain stable.
        if self.policy.x87 == X87::Exact {
            s.push_str(";x87=exact");
        }
        // Nothing for the SWARog of the image, so those keys stay too. A scanned
        // result only says whether there is one.
        match (&self.origin, self.policy.enable) {
            (PassOrigin::Image, _) | (_, Enable::Off) => {}
            (PassOrigin::Plugin(_), Enable::Scan) => s.push_str(";pass=plugin"),
            (PassOrigin::Plugin(p), _) => s.push_str(&format!(";pass=plugin:{}={}", p.id, p.digest)),
            (PassOrigin::Stopped(_), _) => s.push_str(";pass=stopped"),
        }
        s
    }

    /// Why the result is not scanned; `None` when it is.
    pub fn not_scanned(&self) -> Option<Said> {
        if self.policy.enable == Enable::Off {
            Some(said!("[swarog] enable = false: SWARog and the scan are off"))
        } else {
            self.unscannable.clone()
        }
    }

    /// True when a SWARog build can run at all in this image.
    pub fn can_apply(&self) -> Result<(), Said> {
        if let Some(why) = self.origin.stopped() {
            return Err(why.clone());
        }
        if self.plugin.is_none() {
            return Err(said!("this server has no SWARog for this build: no authorized plugin swarog is for this language, and the build image holds none"));
        }
        if let Some(cc) = &self.compiler_overridden {
            return Err(said!("[[rules]] env sets {cc} itself; SWARog needs the image's clang wrapper (remove it or set [swarog] enable = false)", cc));
        }
        if let Some(why) = &self.unscannable {
            return Err(why.clone());
        }
        Ok(())
    }

    /// Whether a build in this image could have SWARog, for advice.
    pub fn has_swarog(&self, image: crate::sandbox::Image) -> Result<bool, Said> {
        match &self.origin {
            PassOrigin::Image => plugin_identity(image).map(|p| p.is_some()),
            PassOrigin::Plugin(_) => Ok(true),
            PassOrigin::Stopped(_) => Ok(false),
        }
    }

    /// Guest environment of a C/C++ SWARog build: the pass's settings and the
    /// compiler wrappers. (A Rust build needs only `pass_env`; its guest
    /// script sets `RUSTC_WRAPPER`.)
    pub fn guest_env(&self) -> Vec<(String, String)> {
        let mut e = self.pass_env();
        e.push(("CC".to_string(), self.compilers.0.to_string()));
        e.push(("CXX".to_string(), self.compilers.1.to_string()));
        e
    }

    /// The pass's settings for the guest (`KOVAL_SWAROG=1` makes the guest
    /// script check the plugin and collect the reports).
    pub fn pass_env(&self) -> Vec<(String, String)> {
        // The Rust wrapper refuses an empty list; for a CPU with nothing above
        // its baseline the list only repeats what the CPU name already says.
        let features = match (self.features.is_empty(), self.target_cpu) {
            (false, _) => features_env(&self.features),
            (true, "i686") => "-sse2".to_string(),
            (true, _) => "+sse2".to_string(),
        };
        let mut e = vec![
            ("KOVAL_SWAROG".to_string(), "1".to_string()),
            ("SWAROG_TARGET_CPU".to_string(), self.target_cpu.to_string()),
            ("SWAROG_TARGET_FEATURES".to_string(), features),
        ];
        if !self.policy.allow.is_empty() {
            e.push(("SWAROG_ALLOW".to_string(), self.policy.allow.join(",")));
        }
        if self.policy.x87 == X87::Exact {
            e.push(("SWAROG_X87".to_string(), "exact".to_string()));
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
    // Every 32-bit x86 triple, also the Rust musl one: the C table only says which CPU name and wrappers go
    // with 32 bits.
    let is_32_bit = target.is_some_and(|t| t.starts_with("i686-") || t.starts_with("i586-"));
    let ct = &crate::ctarget::C_TARGETS[usize::from(is_32_bit)];
    // A job without a target is compiled for the build host.
    let family = match target {
        Some(t) => hwdefaults::family_of_triple(t),
        None => hwdefaults::build_host_family(),
    };
    let unscannable = (family != Some(Family::X86)).then(|| {
        said!("the scan reads x86 code only, and the target is {target}", target = target.map_or_else(|| said!("the build host's own architecture, which is not x86"), Said::from))
    });
    Plan {
        target_cpu: ct.swarog_cpu(profile),
        compilers: ct.swarog_compilers(),
        scan: policy.enable != Enable::Off && unscannable.is_none(),
        unscannable,
        first_with_swarog: policy.enable == Enable::On,
        features,
        compiler_overridden,
        plugin,
        origin: PassOrigin::Image,
        policy,
    }
}

// ---------------------------------------------------------------------------
// Host-side ISA scan
// ---------------------------------------------------------------------------

// The scan is the doctor's (crate `swarog-doctor`), so the server, its scanner
// plugin and `swarog doctor` agree on what a target lacks.
pub use schema::scan::{ScanResult, Violation};

/// Scans one file; `Ok(None)`: it holds no x86 code (`swarog_doctor::scan::file`).
pub fn scan_elf(path: &Path, profile_flags: &[String]) -> Result<Option<ScanResult>, String> {
    swarog_doctor::scan::file(path, &path.display().to_string(), profile_flags, SCAN_UNDECODABLE_MAX)
}

/// Scans every file of the output directory that the artifact may hold (see
/// `outputs::files`); `file` is the path relative to `dir`.
pub fn scan_dir(dir: &Path, profile_flags: &[String]) -> Result<Vec<ScanResult>, Said> {
    let (out, unreadable) = scan_outputs(dir, profile_flags)?;
    match unreadable.into_iter().next() {
        Some((_, e)) => Err(e),
        None => Ok(out),
    }
}

/// The scan results and, apart from them, the static libraries that could not
/// be scanned (file, reason): a build may go on without those (`leftout`).
pub type Scanned = (Vec<ScanResult>, Vec<(String, Said)>);

/// [`scan_dir`] for a build: any other file that cannot be scanned is an
/// error. The files are read in a child process (`isaguard::ask`).
pub fn scan_outputs(dir: &Path, profile_flags: &[String]) -> Result<Scanned, crate::isaguard::Failure> {
    let refused = |message: Said| crate::isaguard::Failure { message, broken: false };
    let question = crate::isaguard::Question::Scan { flags: profile_flags.to_vec() };
    let answer: ScanAnswer = crate::isaguard::ask(dir, &question)?;
    // An answer about a file that is not there is no answer.
    let have: BTreeSet<String> = crate::outputs::files(dir).map_err(refused)?.into_iter().collect();
    let mut named = BTreeSet::new();
    let all = answer.files.iter().map(|(r, _)| &r.file).chain(answer.unreadable.iter().map(|(f, _)| f));
    if !all.into_iter().all(|f| have.contains(f) && named.insert(f.clone())) {
        return Err(crate::isaguard::Failure { message: said!("the ISA scan named a file the build did not return"), broken: true });
    }
    let files = answer.files.into_iter().map(|(mut r, origins)| {
        for (v, origin) in r.violations.iter_mut().zip(origins) {
            (v.origin, v.count) = (origin, 1);
        }
        r
    });
    Ok((files.collect(), answer.unreadable.into_iter().map(|(f, why)| (f, crate::tool_words::said(&why))).collect()))
}

/// What the child answers to `Question::Scan`. The metadata leaves the origin
/// of a finding out, so it stands beside the result.
#[derive(Serialize, Deserialize)]
pub struct ScanAnswer {
    files: Vec<(ScanResult, Vec<schema::scan::Origin>)>,
    unreadable: Vec<(String, String)>,
}

/// The scan itself (runs in the child process).
pub fn scan_files(dir: &Path, profile_flags: &[String]) -> Result<ScanAnswer, String> {
    let mut out = ScanAnswer { files: Vec::new(), unreadable: Vec::new() };
    for name in crate::outputs::files(dir)? {
        match scan_elf(&dir.join(&name), profile_flags) {
            Ok(Some(mut r)) => {
                r.file = name;
                let origins = r.violations.iter().map(|v| v.origin).collect();
                out.files.push((r, origins));
            }
            Ok(None) => {}
            // The message names the file by its host path.
            Err(e) if name.ends_with(".a") => out.unreadable.push((name, e.replace(&format!("{}/", dir.display()), ""))),
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Whether an exception's glob names this scanned file: by its path in the
/// artifact or by its file name.
pub(crate) fn exception_names(pattern: &str, file: &str) -> bool {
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
pub fn exception_warnings(exceptions: &[Exception], scans: &[ScanResult]) -> Vec<Said> {
    if exceptions.is_empty() {
        return Vec::new();
    }
    let mut w = vec![said!("[[swarog.exception]] is deprecated and will be removed in a later release: code proven to run only after a CPUID test \
         is accepted without it. It is still honoured for code that cannot be proven; {count} of {count2} entries accepted something in this build.", count = exceptions.iter().filter(|e| exception_used(e, exceptions, scans)).count(), count2 = exceptions.len())];
    for e in exceptions.iter().filter(|e| !exception_used(e, exceptions, scans)) {
        w.push(said!("[[swarog.exception]] {file} (features {features}) is not needed for this target and build; remove it if no other target needs it", file = format!("{:?}", e.file), features = e.features.join("+")));
    }
    w
}

/// One sentence per file that was not fully checked: its control flow reaches
/// bytes that do not decode, or could not be followed to the end. Proofs and
/// exceptions do not clear this.
pub fn not_fully_checked(scans: &[ScanResult]) -> Vec<Said> {
    scans
        .iter()
        .filter(|r| r.not_fully_checked())
        .map(|r| {
            if r.undecodable_reached == 0 {
                return said!("{file}: not fully checked: too many branches to follow all of them, so it is not known whether the code \
                     runs into bytes that cannot be decoded", file = r.file);
            }
            let at = if r.undecodable_reached_at.is_empty() { String::new() } else { format!(": {}", r.undecodable_reached_at.join(", ")) };
            said!("{file}: not fully checked: the code runs into bytes that cannot be decoded ({count}{at}): newer instructions than the \
                 decoder knows, or data taken for code; what they need was not checked against the target CPU", file = r.file, count = r.undecodable_reached, at)
        })
        .collect()
}

/// Short text of the violations for an error message (first 5 per file).
pub fn violations_text(scans: &[ScanResult]) -> Said {
    let mut s = Said::default();
    for r in scans.iter().filter(|r| r.outside > 0) {
        let mn: Vec<String> = r.by_mnemonic.iter().map(|(k, v)| format!("{} x{}", k, v)).collect();
        s.push(said!("{file}: {outside} of {instructions} instructions outside the target ({names})\n", file = r.file, outside = r.outside, instructions = r.instructions, names = mn.join(", ")));
        for v in r.violations.iter().take(5) {
            s.push(said!("  {address} {instruction} needs {needs} in {function}", address = v.address, instruction = v.instruction, needs = v.needs.join("+"), function = v.function.as_deref().unwrap_or("?")));
            match (v.guard.as_deref(), v.reason.as_deref()) {
                (Some("unguarded"), Some(why)) => s.push(said!(": UNGUARDED ({why})\n", why = crate::tool_words::said(why))),
                (Some("unknown"), Some(why)) => s.push(said!(": guard UNKNOWN ({why})\n", why = crate::tool_words::said(why))),
                (Some(state), Some(why)) => s.push(said!(": guard {state} ({why})\n", state = state.to_ascii_uppercase(), why)),
                _ => s.push("\n"),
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
    /// Only in the reports of `swarog-as`, one per assembly file.
    #[serde(default)]
    assembly: Option<RawAssembly>,
    /// Only in the reports of the pass, for a module with inline assembly.
    #[serde(default)]
    inline_assembly: Option<RawInline>,
    /// Present when x87 extended precision affected the module or `SWAROG_X87=exact` ran.
    #[serde(default)]
    x87: Option<RawX87>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInline {
    /// Blocks with nothing the target lacks.
    kept: u64,
    sites_total: u64,
    sites: Vec<RawInlineSite>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInlineSite {
    function: String,
    file: String,
    /// 0: not known, the module has no debug information.
    line: u64,
    text: String,
    instruction: String,
    action: String,
    #[serde(default)]
    rule: String,
    #[serde(default)]
    test: String,
    #[serde(default)]
    constant_time: Option<bool>,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawX87 {
    mode: String,
    #[serde(default)]
    types: Vec<String>,
    #[serde(default)]
    float_exact: bool,
    #[serde(default)]
    #[allow(dead_code)]
    double_exact: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAssembly {
    status: String,
    #[serde(default)]
    reason: String,
    sites_total: u64,
    sites: Vec<RawSite>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSite {
    file: String,
    line: u64,
    instruction: String,
    action: String,
    #[serde(default)]
    rule: String,
    #[serde(default)]
    test: String,
    #[serde(default)]
    reason: String,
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The reports name more values than are kept: a list above is not whole.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Why the reports were not read at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_read: Option<String>,
    /// What `swarog-as` did with assembly files; absent when it had nothing to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly: Option<AssemblySummary>,
    /// What the pass did with blocks of inline assembly (`asm` in C and C++, `asm!` in Rust);
    /// absent when there were none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_assembly: Option<InlineSummary>,
    /// x87 extended-precision report across modules (guest claims); absent when none reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x87: Option<X87Summary>,
}

/// Blocks of inline assembly (guest claims).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineSummary {
    /// Blocks in which nothing was found that the target lacks.
    pub kept: u64,
    pub replaced: u64,
    /// Instructions the target lacks that stay.
    pub refused: u64,
    /// Every place, replaced or refused, at most `REPORT_MAX_SITES`.
    pub sites: Vec<InlineSite>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InlineSite {
    pub file: String,
    /// 0: not known, the program was built without debug information.
    pub line: u64,
    /// Empty: outside every function (`global_asm!`).
    pub function: String,
    /// The first 200 bytes of the block, with `$0` for its operands.
    pub text: String,
    pub instruction: String,
    /// `replaced` or `refused`.
    pub action: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test: String,
    /// Of a replacement: whether no branch and no address in it depends on the data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constant_time: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub count: u64,
}

impl InlineSummary {
    /// What was left in inline assembly, for the error of a failed build. Empty: nothing.
    pub fn left_text(&self) -> Said {
        const SHOWN: usize = 10;
        let refused: Vec<_> = self.sites.iter().filter(|s| s.action != "replaced" && s.instruction != "rep bsf").collect();
        let mut t = Said::default();
        if !refused.is_empty() {
            t.push(said!("left in inline assembly, as the build reports:\n"));
            for s in refused.iter().take(SHOWN) {
                let line = if s.line > 0 { format!(":{}", s.line) } else { String::new() };
                let function = if s.function.is_empty() { Said::default() } else { said!(" in {function}", function = s.function) };
                let instruction = if s.instruction.is_empty() { String::new() } else { format!(" {}", s.instruction) };
                t.push(said!("  {file}{line}{function}{instruction}: {reason}\n", file = s.file, line, function, instruction, reason = crate::tool_words::said(&s.reason)));
            }
            if refused.len() > SHOWN {
                t.push("  ...\n");
            }
        }
        t
    }

    /// As for assembly files: the scan accepts `tzcnt` on a CPU without it.
    pub fn warnings(&self) -> Vec<Said> {
        let left: Vec<String> =
            (self.sites.iter()).filter(|s| s.action != "replaced" && s.instruction.starts_with("tzcnt")).map(|s| format!("{} ({})", s.function, s.file)).collect();
        let mut w = Vec::new();
        if !left.is_empty() {
            w.push(said!("the build reports: tzcnt written in inline assembly was not replaced; it gives another result for 0 on the target CPU: {left}{count}", left = left.iter().take(5).cloned().collect::<Vec<_>>().join(", "), count = if left.len() > 5 { ", ..." } else { "" }));
        }
        let unread: Vec<_> = self.sites.iter().filter(|s| s.action != "replaced" && s.reason.starts_with("not read: ")).collect();
        if let Some(s) = unread.first() {
            w.push(said!("the build reports: {count} place(s) in inline assembly were not understood by SWARog, the first is in {place} ({file}): {reason}", count = unread.len(), place = if s.function.is_empty() { said!("code outside functions") } else { s.function.as_str().into() }, file = s.file, reason = crate::tool_words::said(&s.reason)));
        }
        w
    }
}

/// Aggregated x87 extended-precision claims across modules (guest claims).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct X87Summary {
    /// Modules reporting unrounded x87 arithmetic (`types` non-empty).
    pub modules: u64,
    /// Types whose low bits may differ from SSE/AVX (`"float"`, `"double"`).
    pub types: Vec<String>,
    /// Modules where `SWAROG_X87=exact` rounded `float` operations.
    #[serde(default)]
    pub float_exact_modules: u64,
    /// True when any module reported `x87.mode == "exact"`.
    #[serde(default)]
    pub exact_mode: bool,
}

impl X87Summary {
    /// Human-readable warning for job metadata and logs; empty when no module
    /// reported unrounded x87 arithmetic.
    pub fn warnings(&self) -> Vec<Said> {
        if self.types.is_empty() {
            return Vec::new();
        }
        let kinds = match self.types.len() {
            2 => said!("{one} and {other}", one = self.types[0], other = self.types[1]),
            _ => self.types.join(" and ").into(),
        };
        let tail = if self.exact_mode {
            said!("double is not exact yet")
        } else if self.types.iter().any(|t| t == "float") {
            said!("set [swarog] x87 = \"exact\" (or SWAROG_X87=exact) for exact float rounding; double is not exact yet")
        } else {
            said!("set [swarog] x87 = \"exact\" (or SWAROG_X87=exact) once double is supported; double is not exact yet")
        };
        vec![said!("the build reports: {modules} module(s) run {kinds} arithmetic on x87 (80-bit intermediates); low bits may differ from SSE/AVX ({tail})", modules = self.modules, kinds, tail)]
    }
}

/// Instructions in assembly files that the target lacks (guest claims).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblySummary {
    /// Files with at least one replaced instruction.
    pub files_rewritten: u64,
    pub replaced: u64,
    pub refused: u64,
    /// Every place, replaced or refused, at most `REPORT_MAX_SITES`.
    pub sites: Vec<AssemblySite>,
    /// Files `swarog-as` could not read: the ordinary assembler made them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files_not_read: Vec<AssemblyFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AssemblySite {
    pub file: String,
    pub line: u64,
    pub instruction: String,
    /// `replaced` or `refused`.
    pub action: String,
    /// The rule that replaced it, and the test that compares it with the real instruction.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test: String,
    /// Why it was left as it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// More than 1 when a macro has it several times on this line, or the file was assembled again.
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AssemblyFile {
    pub file: String,
    pub reason: String,
}

impl AssemblySummary {
    /// What was left in assembly files, for the error of a failed build. Empty: nothing.
    pub fn left_text(&self) -> Said {
        const SHOWN: usize = 10;
        let mut t = Said::default();
        // `rep bsf` is no violation: it is written for processors with and without tzcnt.
        let refused: Vec<_> = self.sites.iter().filter(|s| s.action != "replaced" && s.instruction != "rep bsf").collect();
        if !refused.is_empty() {
            t.push(said!("left in assembly files, as the build reports:\n"));
            for s in refused.iter().take(SHOWN) {
                t.push(said!("  {file}:{line} {instruction}: {reason}\n", file = s.file, line = s.line, instruction = s.instruction, reason = crate::tool_words::said(&s.reason)));
            }
            if refused.len() > SHOWN {
                t.push("  ...\n");
            }
        }
        for f in self.files_not_read.iter().take(SHOWN) {
            t.push(said!("assembly file {file} was not looked at: {reason}\n", file = f.file, reason = crate::tool_words::said(&f.reason)));
        }
        t
    }

    /// The scan accepts `tzcnt` on a CPU without it, because compilers write it as `rep bsf`.
    /// One written by hand is only known here.
    pub fn warnings(&self) -> Vec<Said> {
        let mut w = Vec::new();
        let left: Vec<String> = (self.sites.iter())
            .filter(|s| s.action != "replaced" && s.instruction == "tzcnt")
            .map(|s| format!("{}:{}", s.file, s.line))
            .collect();
        if !left.is_empty() {
            w.push(said!("the build reports: tzcnt written in assembly was not replaced; it gives another result for 0 on the target CPU: {left}{count}", left = left.iter().take(5).cloned().collect::<Vec<_>>().join(", "), count = if left.len() > 5 { ", ..." } else { "" }));
        }
        if let Some(f) = self.files_not_read.first() {
            w.push(said!("the build reports: {count} assembly file(s) were not looked at by SWARog, the first is {file}: {reason}", count = self.files_not_read.len(), file = f.file, reason = crate::tool_words::said(&f.reason)));
        }
        w
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntrinsicCount {
    pub intrinsic: String,
    pub action: String,
    pub count: u64,
}

/// At most `max` bytes, cut between characters.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn short(s: &str) -> String {
    cut(s, 200).to_string()
}

/// The same for text that goes into messages for people.
fn printable(s: &str) -> String {
    cut(&s.chars().filter(|c| !c.is_control()).collect::<String>(), 300).to_string()
}

/// The pass's reports in `<out>/.koval-swarog/`, read in a child process.
pub fn read_reports(out_dir: &Path) -> ReportSummary {
    crate::isaguard::ask(out_dir, &crate::isaguard::Question::Reports)
        .unwrap_or_else(|e| ReportSummary { not_read: Some(e.message.into()), ..Default::default() })
}

/// Adds a value to a list of at most `REPORT_MAX_VALUES`; `false`: no room.
fn keep(set: &mut BTreeSet<String>, value: String) -> bool {
    set.contains(&value) || (set.len() < REPORT_MAX_VALUES && set.insert(value))
}

/// Reads `<out>/.koval-swarog/*.json` with size and count limits (runs in the
/// child process).
pub fn read_report_files(out_dir: &Path) -> ReportSummary {
    let dir = out_dir.join(REPORT_SUBDIR);
    let mut sum = ReportSummary::default();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return sum;
    };
    let mut agg: BTreeMap<(String, String), u64> = BTreeMap::new();
    let (mut sw, mut ll, mut tg, mut al) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut asm = AssemblySummary::default();
    let mut sites: BTreeMap<AssemblySite, u64> = BTreeMap::new();
    let mut not_read = BTreeSet::new();
    let mut inline: Option<InlineSummary> = None;
    let mut blocks: BTreeMap<InlineSite, u64> = BTreeMap::new();
    let mut x87 = X87Summary::default();
    let mut x87_types = BTreeSet::new();
    let mut room = REPORT_MAX_SITE_TEXT;
    let mut fits = |texts: &[&String]| {
        let need: usize = texts.iter().map(|t| t.len()).sum();
        let ok = need <= room;
        room -= if ok { need } else { 0 };
        ok
    };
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
        if r.schema != 1 || r.x87.as_ref().is_some_and(|x| x.mode != "fast" && x.mode != "exact") {
            sum.rejected_files += 1;
            continue;
        }
        if r.assembly.is_none() {
            sum.modules += 1;
        }
        if let Some(x) = &r.x87 {
            let mut has_unrounded = false;
            for t in &x.types {
                if t == "float" || t == "double" {
                    x87_types.insert(t.clone());
                    has_unrounded = true;
                }
            }
            if has_unrounded {
                x87.modules += 1;
            }
            if x.float_exact {
                x87.float_exact_modules += 1;
            }
            if x.mode == "exact" {
                x87.exact_mode = true;
            }
        }
        let mut kept = keep(&mut sw, format!("{} ({})", short(&r.swarog), short(&r.commit)));
        kept &= keep(&mut ll, short(&r.llvm));
        kept &= keep(&mut tg, format!("{} {}", short(&r.target_cpu), short(&r.target_features)));
        for a in r.allow {
            kept &= keep(&mut al, short(&a));
        }
        if let Some(a) = r.assembly {
            asm.files_rewritten += u64::from(a.status == "rewritten");
            if a.status == "not_read" {
                let f = AssemblyFile { file: printable(&r.source), reason: printable(&a.reason) };
                kept &= not_read.contains(&f) || (not_read.len() < REPORT_MAX_SITES && fits(&[&f.file, &f.reason]) && not_read.insert(f));
            }
            kept &= a.sites_total <= a.sites.len() as u64;
            for s in a.sites {
                let replaced = a.status == "rewritten" && s.action == "replaced";
                *(if replaced { &mut asm.replaced } else { &mut asm.refused }) += 1;
                let key = AssemblySite {
                    file: printable(&s.file),
                    line: s.line.min(u32::MAX.into()),
                    instruction: printable(&s.instruction),
                    action: if replaced { "replaced" } else { "refused" }.to_string(),
                    rule: printable(&s.rule),
                    test: printable(&s.test),
                    reason: printable(&s.reason),
                    count: 0,
                };
                if sites.contains_key(&key)
                    || (sites.len() < REPORT_MAX_SITES && fits(&[&key.file, &key.instruction, &key.rule, &key.test, &key.reason]))
                {
                    *sites.entry(key).or_insert(0) += 1;
                } else {
                    kept = false;
                }
            }
        }
        if let Some(a) = r.inline_assembly {
            let all = inline.get_or_insert_with(InlineSummary::default);
            all.kept = all.kept.saturating_add(a.kept.min(1 << 32));
            kept &= a.sites_total <= a.sites.len() as u64;
            for s in a.sites {
                let replaced = s.action == "replaced";
                *(if replaced { &mut all.replaced } else { &mut all.refused }) += 1;
                let key = InlineSite {
                    file: printable(&s.file),
                    line: s.line.min(u32::MAX.into()),
                    function: printable(&s.function),
                    text: printable(&s.text),
                    instruction: printable(&s.instruction),
                    action: if replaced { "replaced" } else { "refused" }.to_string(),
                    rule: printable(&s.rule),
                    test: printable(&s.test),
                    constant_time: s.constant_time.filter(|_| replaced),
                    reason: printable(&s.reason),
                    count: 0,
                };
                if blocks.contains_key(&key)
                    || (blocks.len() < REPORT_MAX_SITES
                        && fits(&[&key.file, &key.function, &key.text, &key.instruction, &key.rule, &key.test, &key.reason]))
                {
                    *blocks.entry(key).or_insert(0) += 1;
                } else {
                    kept = false;
                }
            }
        }
        sum.cut |= !kept;
        for f in r.functions {
            if !f.dropped_features.is_empty() {
                sum.functions_with_dropped_features += 1;
            }
            for i in f.intrinsics {
                let key = (short(&i.intrinsic), short(&i.action));
                if agg.len() < 10_000 || agg.contains_key(&key) {
                    *agg.entry(key).or_insert(0) += i.count.min(1 << 32);
                } else {
                    sum.cut = true;
                }
            }
        }
    }
    sum.intrinsics = agg.into_iter().map(|((intrinsic, action), count)| IntrinsicCount { intrinsic, action, count }).collect();
    sum.reported_swarog = sw.into_iter().collect();
    sum.reported_llvm = ll.into_iter().collect();
    sum.reported_target = tg.into_iter().collect();
    sum.reported_allow = al.into_iter().collect();
    asm.sites = sites.into_iter().map(|(s, count)| AssemblySite { count, ..s }).collect();
    asm.files_not_read = not_read.into_iter().collect();
    if asm != AssemblySummary::default() {
        sum.assembly = Some(asm);
    }
    sum.inline_assembly = inline.map(|i| InlineSummary { sites: blocks.into_iter().map(|(s, count)| InlineSite { count, ..s }).collect(), ..i });
    x87.types = x87_types.into_iter().collect();
    if x87 != X87Summary::default() {
        sum.x87 = Some(x87);
    }
    sum
}

/// SWARog part of a job's build metadata (`build_metadata.swarog`).
#[derive(Debug, Clone, Serialize)]
pub struct Metadata {
    pub policy: Policy,
    /// Whether the returned artifact was built with SWARog.
    pub applied: bool,
    /// Why SWARog was (or was not) applied, in words.
    pub decision: Said,
    /// Who the pass is: from the image's manifest, or from the plugin `package`.
    pub plugin: Option<PluginIdentity>,
    /// The plugin whose files were used; absent: those of the image, or none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<crate::plugins::scan::ScannedBy>,
    pub target_cpu: String,
    pub target_features: Vec<String>,
    /// The scan of the returned binaries, by the server itself or by `scanned_by`.
    pub scan: Vec<ScanResult>,
    /// The scanner plugin that read them; absent: the server itself did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scanned_by: Option<crate::plugins::scan::ScannedBy>,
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
    /// Rust, scan only: whether SWARog can help with what is left, and how to
    /// switch it on (`swarog_hint`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<crate::swarog_hint::Hint>,
    /// Static libraries that are not in the result (`leftout`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<crate::leftout::LeftOut>,
    /// Why the rebuild of `auto` did not happen, when that build did not
    /// finish (time limit, VM or server error). Such a result is not cached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebuild_failed: Option<Said>,
    pub warnings: Vec<Said>,
    /// Returned files the scan did not read.
    pub unread: crate::unread::Unread,
    /// The scan did not finish, which says nothing about the files.
    #[serde(skip)]
    pub scan_broken: bool,
    /// Why the scan looked at no instruction; goes to `build_metadata.isa_scan`.
    #[serde(skip)]
    pub not_checked: Option<Said>,
}

impl Metadata {
    /// Every sentence in it that a person is shown.
    pub fn sentences(&self) -> Vec<Said> {
        let mut all = vec![self.decision.clone()];
        all.extend(self.rebuild_failed.clone());
        all.extend(self.warnings.iter().cloned());
        all.extend(self.hint.iter().filter_map(|h| h.plugin_stopped.clone()));
        all.extend(self.left_out.iter().map(|l| l.reason.clone()));
        all.extend(self.unread.files.iter().map(|f| f.reason.clone()));
        if let Some(r) = &self.guest_report {
            all.extend(r.not_read.as_deref().map(crate::tool_words::said));
            let files = r.assembly.iter().flat_map(|a| a.sites.iter().map(|s| &s.reason).chain(a.files_not_read.iter().map(|f| &f.reason)));
            let blocks = r.inline_assembly.iter().flat_map(|a| a.sites.iter().map(|s| &s.reason));
            let reasons: BTreeSet<&String> = files.chain(blocks).collect();
            all.extend(reasons.into_iter().map(|r| crate::tool_words::said(r)));
        }
        all
    }

    /// Whether a part of the work did not finish for a reason that is not the
    /// project's: the next attempt may do better, so this one is not cached.
    pub fn unfinished(&self) -> bool {
        self.rebuild_failed.is_some() || self.scan_broken || self.guest_report.as_ref().is_some_and(|r| r.not_read.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwdefaults::tests::{profile, HASWELL, IVY};
    use std::collections::HashMap;

    #[test]
    fn opt_ins_are_those_of_the_rule_files() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut keys = BTreeSet::new();
        for entry in std::fs::read_dir(repo.join("plugins/swarog/rules")).unwrap() {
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
        // a processor with AMX keeps its tile instructions; without the tiles the products mean nothing
        assert_eq!(target_features(&profile(&["sse2", "lm", "amx_tile", "amx_int8", "amx_bf16"]), None), ["amx-bf16", "amx-int8", "amx-tile"]);
        assert!(target_features(&profile(&["sse2", "lm", "amx_int8"]), None).is_empty());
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

    /// A CPU with nothing above SSE2: a 32-bit build is still scanned, also for Rust's musl target.
    #[test]
    fn a_32_bit_build_for_a_baseline_cpu_is_scanned_in_both_languages() {
        let celeron = profile(&["fpu", "mmx", "sse", "sse2", "cmov"]);
        for target in ["i686-unknown-linux-gnu", "i686-unknown-linux-musl"] {
            let p = plan(parse_policy("").unwrap(), &celeron, Some(target), &Default::default(), None);
            assert!(p.scan, "{}", target);
            assert_eq!(p.target_cpu, "pentium-m", "{}", target);
        }
        let p = plan(parse_policy("").unwrap(), &celeron, Some("x86_64-unknown-linux-gnu"), &Default::default(), None);
        assert_eq!(p.target_cpu, "x86-64");
    }

    /// The target decides whether the result is scanned, never what the profile names above it.
    #[test]
    fn every_x86_target_is_scanned_whatever_the_profile_names() {
        let profiles: [&[&str]; 5] = [&[], &["native"], &["fpu", "sse", "sse2", "lm"], &["no_such_flag"], &["asimd", "aes"]];
        for flags in profiles {
            let p = profile(flags);
            for target in [None, Some("x86_64-unknown-linux-gnu"), Some("x86_64-unknown-linux-musl"), Some("i686-unknown-linux-gnu"), Some("i686-unknown-linux-musl")] {
                let scan = plan(Policy::default(), &p, target, &Default::default(), None).scan;
                // The tests run on x86; a job without a target is compiled for the build host.
                assert_eq!(scan, target.is_some() || cfg!(any(target_arch = "x86_64", target_arch = "x86")), "{flags:?} {target:?}");
            }
            for target in ["aarch64-unknown-linux-gnu", "armv7-unknown-linux-gnueabihf", "arm-unknown-linux-gnueabihf", "wasm32-unknown-unknown"] {
                assert!(!plan(Policy::default(), &p, Some(target), &Default::default(), None).scan, "{flags:?} {target}");
            }
        }
        let plugin = PluginIdentity::default();
        let p = plan(Policy::default(), &profile(&[]), None, &Default::default(), Some(plugin));
        assert_eq!(p.can_apply(), Ok(()));
        assert!(p.pass_env().contains(&("SWAROG_TARGET_FEATURES".to_string(), "+sse2".to_string())), "{:?}", p.pass_env());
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
        // One executable PT_LOAD that maps the section where it says it is.
        let phoff = b.len() as u64;
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&1u32.to_le_bytes());
        ph[4..8].copy_from_slice(&5u32.to_le_bytes());
        ph[8..16].copy_from_slice(&(text_off as u64).to_le_bytes());
        ph[16..24].copy_from_slice(&0x1000u64.to_le_bytes());
        ph[32..40].copy_from_slice(&(code.len() as u64).to_le_bytes());
        ph[40..48].copy_from_slice(&(code.len() as u64).to_le_bytes());
        b.extend_from_slice(&ph);
        b[32..40].copy_from_slice(&phoff.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&1u16.to_le_bytes());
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

    /// [`elf_with_code`] with its symbol defined in the code section, so that
    /// it is a known function of `size` bytes (0: to the end of the section).
    fn elf_with_function(code: &[u8], size: u8) -> Vec<u8> {
        let mut file = elf_with_code(code);
        let sym: &[u8] = &[1, 0, 0, 0, 0x12, 0, 0, 0, 0, 0x10];
        let at = file.windows(sym.len()).position(|w| w == sym).unwrap();
        file[at + 6] = 1;
        file[at + 16] = size;
        file
    }

    fn scan_file(file: &[u8]) -> ScanResult {
        let d = std::env::temp_dir().join(format!("koval_scan_{}", uuid::Uuid::new_v4()));
        std::fs::write(&d, file).unwrap();
        let flags: Vec<String> = IVY.iter().map(|s| s.to_string()).collect();
        let r = scan_elf(&d, &flags).unwrap().unwrap();
        std::fs::remove_file(&d).ok();
        r
    }

    #[test]
    fn an_object_file_reaches_nothing_and_a_program_does() {
        // `ud0`, then `06`, which is no instruction in 64-bit code; `ret`.
        let code = [&[0x0f, 0xff, 0xff, 0x06][..], RET].concat();
        let mut file = elf_with_function(&code, 0);
        let program = scan_file(&file);
        assert_eq!((program.undecodable_reached, program.undecodable_reached_at.len()), (1, 1), "{program:?}");
        file[16] = 1; // ET_REL: not linked, no path leads anywhere
        let r = scan_file(&file);
        assert_eq!((r.undecodable, r.undecodable_reached), (1, 0), "{r:?}");
    }

    #[test]
    fn data_outside_the_known_functions_is_not_reached_however_much_there_is() {
        // `ret`, the whole function; then more undecodable places than the
        // scan keeps.
        let r = scan_file(&elf_with_function(&[RET, &[0x06; 64]].concat(), 1));
        assert!(r.undecodable > SCAN_UNDECODABLE_MAX as u64, "{r:?}");
        assert_eq!(r.undecodable_reached, 0, "{r:?}");
    }

    #[test]
    fn a_file_with_more_branches_than_the_walk_keeps_is_not_fully_checked() {
        // `je +0` leaves one more target waiting each time; the limit is 1 << 20.
        let mut code = [0x74, 0x00].repeat((1 << 20) + 10);
        code.extend_from_slice(RET);
        let r = scan_file(&elf_with_function(&code, 0));
        let said = not_fully_checked(std::slice::from_ref(&r));
        assert!(said.len() == 1 && said[0].contains("too many branches"), "{said:?}");
    }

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
    fn scan_prefetchw_is_a_hint_only_on_targets_known_to_run_it() {
        // prefetchw [rax]; the same bytes are prefetchw [eax] in 32-bit code.
        const PREFETCHW: &[u8] = &[0x0f, 0x0d, 0x08];
        const CORE2: &[&str] = &["sse", "sse2", "pni", "ssse3", "lm"];
        const K8: &[&str] = &["sse", "sse2", "3dnow", "3dnowext", "lm"];
        const BASELINE: &[&str] = &["sse", "sse2", "lm"];
        // Core 2 or newer, and AMD's processors before it.
        for target in [CORE2, K8, IVY] {
            let r = scan_bytes(PREFETCHW, target);
            assert_eq!((r.prefetchw_as_hint, r.outside), (1, 0), "{:?} {:?}", target, r);
        }
        // A plain x86-64 target: nothing proves it for the first Intel 64.
        let r = scan_bytes(PREFETCHW, BASELINE);
        assert_eq!((r.prefetchw_as_hint, r.outside), (0, 1), "{:?}", r);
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

    /// Minimal ELF32 i386 file: one executable section, loaded by one segment.
    fn elf32_with_code(code: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 52];
        b[..4].copy_from_slice(b"\x7fELF");
        (b[4], b[5], b[6]) = (1, 1, 1);
        b[16] = 2; // ET_EXEC
        b[18] = 3; // EM_386
        b.extend_from_slice(code);
        let phoff = b.len() as u32;
        let size = code.len() as u32;
        // PT_LOAD, offset, vaddr, paddr, filesz, memsz, R+X, align
        for word in [1u32, 52, 0x1000, 0x1000, size, size, 5, 1] {
            b.extend_from_slice(&word.to_le_bytes());
        }
        let shoff = b.len() as u32;
        let mut sh = [0u8; 80];
        // The null section, then .text: PROGBITS, ALLOC|EXECINSTR, address.
        for (at, word) in [(44, 1u32), (48, 6), (52, 0x1000), (56, 52), (60, size)] {
            sh[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
        b.extend_from_slice(&sh);
        b[28..32].copy_from_slice(&phoff.to_le_bytes());
        b[32..36].copy_from_slice(&shoff.to_le_bytes());
        b[42] = 32; // e_phentsize
        b[44] = 1; // e_phnum
        b[46] = 40; // e_shentsize
        b[48] = 2; // e_shnum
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
        assert!(scan_elf(&d, &[]).unwrap_err().contains("cannot be scanned"));
        // An x32 file is x86 code the scan cannot read, not data.
        let mut e = elf_with_code(VPADDD_YMM);
        e[4] = 1;
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap_err().contains("malformed"));
        // Without section headers the bytes are decoded by nobody's rule:
        // refused, not clean.
        let mut e = elf_with_code(VPADDD_YMM);
        e[40..48].fill(0);
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap_err().contains("no section headers"));
        let mut e = elf_with_code(VPADDD_YMM);
        e[60] = 0; // no section table (e_shnum)
        e[61] = 0;
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap_err().contains("cannot be scanned"));
        let mut e = elf_with_code(VPADDD_YMM);
        e[18] = 183; // aarch64
        std::fs::write(&d, &e).unwrap();
        assert!(scan_elf(&d, &[]).unwrap().is_none());
        std::fs::remove_file(&d).ok();
    }

    #[test]
    fn scan_reads_the_members_of_a_static_library() {
        let mut a = b"!<arch>\n".to_vec();
        let member = elf_with_code(VPADDD_YMM);
        a.extend_from_slice(format!("{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", "k.o/", 0, 0, 0, 644, member.len()).as_bytes());
        a.extend_from_slice(&member);
        let d = std::env::temp_dir().join(format!("koval_ar_{}", uuid::Uuid::new_v4()));
        std::fs::write(&d, &a).unwrap();
        let r = scan_elf(&d, &["avx".to_string()]).unwrap().unwrap();
        assert_eq!(r.outside, 1, "{:?}", r);
        std::fs::write(&d, &a[..a.len() - 7]).unwrap();
        assert!(scan_elf(&d, &[]).unwrap_err().contains("archive"));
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
        let stale = |e: &[Exception], s: &[ScanResult]| -> Vec<Said> {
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
        assert_eq!(s.assembly, None);
        assert_eq!(read_reports(&d.join("none")), ReportSummary::default());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn every_place_in_assembly_is_in_the_record() {
        let d = std::env::temp_dir().join(format!("koval_rep_asm_{}", uuid::Uuid::new_v4()));
        let r = d.join(REPORT_SUBDIR);
        std::fs::create_dir_all(&r).unwrap();
        let file = |source: &str, assembly: &str| {
            format!(r#"{{"schema":1,"swarog":"0.5","commit":"abc","llvm":"19.1.7","source":"{source}","target_cpu":"x86-64","target_features":"","allow":[],"functions":[],"assembly":{assembly}}}"#)
        };
        let shlx = r#"{"file":"a.S","line":7,"instruction":"shlx","action":"replaced","rule":"asm.shlx","test":"asm/gpr"}"#;
        let tzcnt = r#"{"file":"a.S","line":9,"instruction":"tzcnt","action":"refused","reason":"it writes\u001b the stack pointer"}"#;
        std::fs::write(r.join("asm-1-0.json"), file("a.S", &format!(r#"{{"status":"rewritten","sites_total":3,"sites":[{shlx},{shlx},{tzcnt}]}}"#))).unwrap();
        std::fs::write(r.join("asm-2-0.json"), file("b.S", r#"{"status":"not_read","reason":"line 3: unknown","sites_total":0,"sites":[]}"#)).unwrap();
        // Unchanged as a whole: nothing in it counts as replaced, whatever it says.
        std::fs::write(r.join("asm-3-0.json"), file("c.S", &format!(r#"{{"status":"unchanged","sites_total":1,"sites":[{shlx}]}}"#))).unwrap();
        let s = read_reports(&d);
        assert_eq!((s.modules, s.rejected_files, s.cut), (0, 0, false));
        let a = s.assembly.clone().unwrap();
        assert_eq!((a.files_rewritten, a.replaced, a.refused, a.sites.len()), (1, 2, 2, 3));
        let j = serde_json::to_value(&a).unwrap();
        assert_eq!(j["sites"][1], serde_json::json!({"file": "a.S", "line": 7, "instruction": "shlx", "action": "replaced", "rule": "asm.shlx", "test": "asm/gpr", "count": 2}));
        assert_eq!(a.files_not_read, [AssemblyFile { file: "b.S".into(), reason: "line 3: unknown".into() }]);
        let w = a.warnings();
        assert!(w.len() == 2 && w[0].contains("a.S:9") && w[1].contains("b.S"), "{w:?}");
        let t = a.left_text();
        assert!(t.contains("a.S:9 tzcnt: it writes the stack pointer") && t.contains("b.S was not looked at"), "{t:?}");
        // More places than are kept: said, and the numbers stay whole.
        let many: Vec<String> = (0..3000).map(|i| shlx.replace("7", &i.to_string())).collect();
        std::fs::write(r.join("asm-4-0.json"), file("d.S", &format!(r#"{{"status":"rewritten","sites_total":3000,"sites":[{}]}}"#, many.join(",")))).unwrap();
        let s = read_reports(&d);
        std::fs::remove_dir_all(&d).ok();
        let a = s.assembly.unwrap();
        assert!(s.cut && a.sites.len() == REPORT_MAX_SITES && a.replaced == 3002, "{} {}", a.sites.len(), a.replaced);
    }

    #[test]
    fn every_block_of_inline_assembly_is_in_the_record() {
        let d = std::env::temp_dir().join(format!("koval_inline_{}", uuid::Uuid::new_v4()));
        let r = d.join(REPORT_SUBDIR);
        std::fs::create_dir_all(&r).unwrap();
        let module = |inline: &str| {
            format!(r#"{{"schema":1,"swarog":"0.5","commit":"abc","llvm":"19.1.7","source":"m.c","target_cpu":"x86-64","target_features":"","allow":[],"functions":[],"inline_assembly":{inline}}}"#)
        };
        let site = |function: &str, line: u64, name: &str, rest: &str| {
            format!(r#"{{"function":"{function}","file":"a.c","line":{line},"text":"{name} $1, $0","instruction":"{name}",{rest}}}"#)
        };
        let done = r#""action":"replaced","rule":"inline.lzcnt","test":"inline/equal","constant_time":true"#;
        let no = r#""action":"refused","reason":"it needs avx2""#;
        std::fs::write(r.join("1.json"), module(&format!(r#"{{"kept":2,"sites_total":2,"sites":[{},{}]}}"#, site("f", 7, "lzcnt", done), site("g", 0, "vpaddd", no)))).unwrap();
        std::fs::write(r.join("2.json"), module(&format!(r#"{{"kept":1,"sites_total":3,"sites":[{},{}]}}"#, site("f", 7, "lzcnt", done), site("", 0, "tzcnt", no)))).unwrap();
        let s = read_report_files(&d);
        let i = s.inline_assembly.clone().unwrap();
        assert_eq!((s.modules, s.rejected_files, s.cut), (2, 0, true), "one report names more places than it lists");
        assert_eq!((i.kept, i.replaced, i.refused, i.sites.len()), (3, 2, 2, 3));
        let f = i.sites.iter().find(|s| s.function == "f").unwrap();
        assert_eq!((f.count, f.line, f.constant_time, f.rule.as_str()), (2, 7, Some(true), "inline.lzcnt"));
        assert_eq!(i.left_text(), "left in inline assembly, as the build reports:\n  a.c tzcnt: it needs avx2\n  a.c in g vpaddd: it needs avx2\n");
        assert!(i.warnings()[0].contains("tzcnt written in inline assembly"), "{:?}", i.warnings());
        // a place the pass could not read is a warning, too: the scan may not see what it does
        let raw = r#""action":"refused","reason":"not read: raw bytes in the code (.long)""#;
        std::fs::write(r.join("1.json"), module("null")).unwrap();
        std::fs::write(r.join("2.json"), module(&format!(r#"{{"kept":0,"sites_total":1,"sites":[{}]}}"#, site("h", 0, "", raw)))).unwrap();
        let i = read_report_files(&d).inline_assembly.unwrap();
        assert!(i.left_text().contains("  a.c in h: not read: raw bytes"), "{:?}", i.left_text());
        assert_eq!(i.warnings(), ["the build reports: 1 place(s) in inline assembly were not understood by SWARog, the first is in h (a.c): not read: raw bytes in the code (.long)"]);
        // a report without the member, and one with an unknown field
        std::fs::write(r.join("1.json"), module("null")).unwrap();
        std::fs::write(r.join("2.json"), module(r#"{"kept":1,"sites_total":0,"sites":[],"x":1}"#)).unwrap();
        let s = read_report_files(&d);
        assert_eq!((s.inline_assembly, s.rejected_files), (None, 1));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn what_a_build_says_about_assembly_is_bounded() {
        let d = std::env::temp_dir().join(format!("koval_rep_big_{}", uuid::Uuid::new_v4()));
        let r = d.join(REPORT_SUBDIR);
        std::fs::create_dir_all(&r).unwrap();
        let long = "\u{1f528}".repeat(1000);
        for f in 0..20 {
            let sites: Vec<String> = (0..500)
                .map(|i| format!(r#"{{"file":"{f}-{i}{long}","line":{},"instruction":"rep bsf","action":"refused","reason":"{long}"}}"#, u64::MAX))
                .collect();
            let text = format!(
                r#"{{"schema":1,"swarog":"0.5","commit":"a","llvm":"19","source":"{f}{long}","target_cpu":"","target_features":"","allow":[],"functions":[],"assembly":{{"status":"unchanged","reason":"","sites_total":500,"sites":[{}]}}}}"#,
                sites[..250].join(",")
            );
            std::fs::write(r.join(format!("{f}.json")), text).unwrap();
        }
        let s = read_reports(&d);
        std::fs::remove_dir_all(&d).ok();
        let a = s.assembly.clone().unwrap();
        assert!(s.cut && s.rejected_files == 0 && !a.sites.is_empty(), "{} {}", s.rejected_files, a.sites.len());
        assert!(a.sites.iter().all(|x| x.line == u64::from(u32::MAX) && x.file.len() <= 300));
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.len() < 1 << 20, "{}", json.len());
        // Not an instruction the target lacks: no error names it.
        assert_eq!(a.left_text(), "");
        assert!(a.warnings().is_empty());
    }

    #[test]
    fn reports_name_a_bounded_number_of_values() {
        let d = std::env::temp_dir().join(format!("koval_rep_many_{}", uuid::Uuid::new_v4()));
        let r = d.join(REPORT_SUBDIR);
        std::fs::create_dir_all(&r).unwrap();
        let allow: Vec<String> = (0..100_000).map(|i| format!("\"value-{i}\"")).collect();
        let one = |cpu: usize, allow: &str| {
            format!(r#"{{"schema":1,"swarog":"0.5","commit":"{cpu}","llvm":"{cpu}","source":"k.c","target_cpu":"{cpu}","target_features":"","allow":[{allow}],"functions":[]}}"#)
        };
        std::fs::write(r.join("a.json"), one(0, &allow.join(","))).unwrap();
        for i in 1..200 {
            std::fs::write(r.join(format!("{i}.json")), one(i, "")).unwrap();
        }
        let s = read_reports(&d);
        std::fs::remove_dir_all(&d).ok();
        assert_eq!(s.modules, 200);
        for list in [&s.reported_allow, &s.reported_swarog, &s.reported_llvm, &s.reported_target] {
            assert_eq!(list.len(), 64);
        }
        // Said in the record, not cut in silence.
        assert_eq!(serde_json::to_value(&s).unwrap()["cut"], true);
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
            assert!(e.starts_with(CODE_EXCEPTION) && e.contains(missing), "{:?}", e);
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
        assert!(e.starts_with(CODE_EXCEPTION) && e.contains("expired"), "{:?}", e);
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
        // more findings than schema::scan::LIST_MAX: the covered feature is listed first,
        // the uncovered one only shows in by_needs.
        let mut r = ScanResult { file: "lib.so".into(), outside: 0, ..Default::default() };
        for i in 0..(schema::scan::LIST_MAX as u64 + 5) {
            r.outside += 1;
            *r.by_needs.entry("lzcnt".into()).or_insert(0) += 1;
            if r.violations.len() < schema::scan::LIST_MAX {
                r.violations.push(Violation { address: format!("{:#x}", i), instruction: "lzcnt".into(), needs: vec!["lzcnt".into()], function: None, guard: None, reason: None, origin: Default::default(), count: 1 });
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

    #[test]
    fn x87_policy_cache_and_env() {
        assert_eq!(parse_policy("").unwrap().x87, X87::Fast);
        assert_eq!(parse_policy("[swarog]\nx87 = \"fast\"\n").unwrap().x87, X87::Fast);
        assert_eq!(parse_policy("[swarog]\nx87 = \"exact\"\n").unwrap().x87, X87::Exact);
        for bad in [
            "[swarog]\nx87 = \"strict\"\n",
            "[swarog]\nenable = false\nx87 = \"exact\"\n",
            "[swarog]\nenable = \"scan\"\nx87 = \"exact\"\n",
        ] {
            assert!(parse_policy(bad).is_err(), "{bad}");
        }
        let env = HashMap::new();
        let fast = plan(parse_policy("[swarog]\nenable = true\n").unwrap(), &profile(IVY), None, &env, None);
        let exact = plan(parse_policy("[swarog]\nenable = true\nx87 = \"exact\"\n").unwrap(), &profile(IVY), None, &env, None);
        assert_ne!(fast.cache_string(), exact.cache_string());
        assert!(!fast.pass_env().iter().any(|(k, _)| k == "SWAROG_X87"));
        assert!(exact.pass_env().contains(&("SWAROG_X87".to_string(), "exact".to_string())));
    }

    #[test]
    fn reports_with_x87_are_aggregated_and_sanitized() {
        let d = std::env::temp_dir().join(format!("koval_rep_x87_{}", uuid::Uuid::new_v4()));
        let r = d.join(REPORT_SUBDIR);
        std::fs::create_dir_all(&r).unwrap();
        let m1 = r#"{"schema":1,"swarog":"0.5","commit":"abc","llvm":"19.1.7","source":"a.c","target_cpu":"pentium2","target_features":"","allow":[],"functions":[],"x87":{"mode":"fast","types":["float","bogus"],"float_exact":false,"double_exact":false}}"#;
        let m2 = r#"{"schema":1,"swarog":"0.5","commit":"abc","llvm":"19.1.7","source":"b.c","target_cpu":"pentium2","target_features":"","allow":[],"functions":[],"x87":{"mode":"exact","types":["double"],"float_exact":true,"double_exact":false}}"#;
        let bad = r#"{"schema":1,"swarog":"0.5","commit":"abc","llvm":"19.1.7","source":"c.c","target_cpu":"pentium2","target_features":"","allow":[],"functions":[],"x87":{"mode":"nope","types":[],"float_exact":false,"double_exact":false}}"#;
        std::fs::write(r.join("1-0.json"), m1).unwrap();
        std::fs::write(r.join("2-0.json"), m2).unwrap();
        std::fs::write(r.join("3-0.json"), bad).unwrap();
        let s = read_reports(&d);
        std::fs::remove_dir_all(&d).ok();
        assert_eq!((s.modules, s.rejected_files), (2, 1));
        let x = s.x87.unwrap();
        assert_eq!(x.modules, 2);
        assert_eq!(x.types, ["double", "float"]);
        assert_eq!(x.float_exact_modules, 1);
        assert!(x.exact_mode);
        let w = x.warnings();
        assert!(w.len() == 1 && w[0].contains("double and float") && w[0].contains("double is not exact yet"), "{w:?}");
        let ok = X87Summary { modules: 0, types: Vec::new(), float_exact_modules: 1, exact_mode: true };
        assert!(ok.warnings().is_empty());
    }

    #[test]
    fn the_compiler_of_an_image_is_read_from_its_lists() {
        let list = "libc6:amd64\t2.41-12\nlibllvm18:amd64\t1:18.1.8-1\nlibllvm19:amd64\t1:19.1.7-3+b1\nllvm-19\t1:19.1.9-1\n";
        assert_eq!(llvm_package(list, "19").as_deref(), Some("19.1.7"));
        assert_eq!(llvm_package("libllvm19\t20.1-rc1-2\n", "19").as_deref(), Some("20.1-rc1"));
        assert_eq!(llvm_package(list, "23"), None);
        let of = |json: &str| serde_json::from_str::<Compiler>(json);
        assert_eq!(of(r#"{"llvm":"19.1.7"}"#).unwrap().to_string(), "LLVM 19.1.7");
        assert_eq!(of(r#"{"rustc":"rustc 1.101.0 (abc)\nLLVM version: 23.1.8","rustc_path":"/r"}"#).unwrap().to_string(), "rustc 1.101.0 (abc) with LLVM 23.1.8");
        assert!(of(r#"{"llvm":"19","more":1}"#).is_err());
    }
}
