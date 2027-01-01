//! The C/C++ backend (x86_64 and i686, see `ctarget`; builds in the microVM only).
//!
//! Supported build systems: CMake, GNU make (a plain `Makefile`), an
//! autotools-style `./configure`, and Meson, which comes with a block because
//! the guest image has none ([`crate::blocks`]). The guest has no network: what a build would
//! download is in the repository, or `[[fetch]]` names it ([`crate::fetched`]).

use crate::said::{said, Said};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use koval_plugin_format::manifest::{BuildOption, Detect, Hook};
use koval_plugin_format::protocol::Build;
use schema::HardwareProfile;
use serde::Deserialize;

use super::{BuildBackend, BuildError, BuildOutput, BuildRequest, Detection, Language};
use crate::sandbox::{Config, GUEST_META, GUEST_OUT, GUEST_SRC};
use crate::forge::{self, KovalToml};
use crate::worker::{add_hardware_json, finish_vm_run, RunError, VmJob, VmRun};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CBuildSystem {
    CMake,
    /// `./configure` run out of tree, then make.
    Autotools,
    Make,
    Meson,
    /// One that only the plugin knows, by a file of its `detect` list.
    Other,
}

impl CBuildSystem {
    /// Name understood by `guest-build-c.sh`.
    pub fn guest_name(self) -> &'static str {
        match self {
            CBuildSystem::CMake => "cmake",
            CBuildSystem::Autotools => "autotools",
            CBuildSystem::Make => "make",
            CBuildSystem::Meson => "meson",
            CBuildSystem::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CDetection {
    pub system: CBuildSystem,
    /// Name of the one installed binary to return (`bin/<name>`); all
    /// installed executables when `None`.
    pub binary: Option<String>,
    /// The file of the language's `detect` list that was found.
    pub file: String,
}

pub struct CBackend;

/// The file of a Meson project, and why a server without the block refuses it.
const MESON_FILE: &str = "meson.build";
const NO_MESON: &str = koval_lang::known!("meson.build found, but this server has no block meson to build it with; its administrator can install one (docs/install.md), or the project can add a CMakeLists.txt");

/// C and C++ on a server with these blocks: without Meson a project that needs
/// it is refused, so that a language asked later may still take it.
pub fn with_blocks(language: &mut Language, installed: &crate::blocks::Installed) {
    if !installed.contains_key(crate::blocks::MESON) {
        for d in language.detect.iter_mut().filter(|d| d.file == MESON_FILE && d.refuse.is_none()) {
            d.refuse = Some(NO_MESON.to_string());
        }
    }
}

/// C and C++ as their plugin's manifest will describe them.
static LANGUAGE: LazyLock<Language> = LazyLock::new(|| {
    let file = |name: &str| Detect { file: name.to_string(), refuse: None };
    let strings = |name: &str| (name.to_string(), BuildOption { kind: "strings".to_string(), max_items: 64 });
    Language {
        detect: vec![
            file("CMakeLists.txt"),
            file(MESON_FILE),
            file("configure"),
            file("Makefile"),
            file("makefile"),
            file("GNUmakefile"),
        ],
        targets: crate::ctarget::C_TARGETS.map(|t| t.triple.to_string()).to_vec(),
        flags: "cflags".to_string(),
        fetch: "none".to_string(),
        pass_default: "auto".to_string(),
        cache_values: Some("defines".to_string()),
        pgo: Some("clang".to_string()),
        hooks: Some(vec![Hook { interface: "llvm-pass".to_string(), llvm: "19".to_string() }]),
        options: Some(["cmake_args", "configure_args", "make_args", "meson_args"].into_iter().map(strings).collect()),
    }
});

/// The build system that a file of the `detect` list means. The core has to know
/// it before a build: some options belong to one build system only.
fn system_of(file: &str) -> CBuildSystem {
    match file {
        "CMakeLists.txt" => CBuildSystem::CMake,
        MESON_FILE => CBuildSystem::Meson,
        "configure" => CBuildSystem::Autotools,
        "Makefile" | "makefile" | "GNUmakefile" => CBuildSystem::Make,
        _ => CBuildSystem::Other,
    }
}

impl BuildBackend for CBackend {
    fn id(&self) -> &'static str {
        "c"
    }

    fn language(&self) -> &'static Language {
        &LANGUAGE
    }

    fn target(&self, requested: Option<&str>, hardware: &HardwareProfile) -> Option<String> {
        crate::ctarget::effective(requested, hardware)
    }

    fn check_environment(&self, target: Option<&str>, in_vm: bool) -> Result<(), Said> {
        if !in_vm {
            return Err(said!("C/C++ builds run only in the Firecracker sandbox, not with KOVAL_SANDBOX=host-unsafe-dev"));
        }
        crate::ctarget::get(target).map(|_| ())
    }

    fn root_image(&self, cfg: &Config) -> Result<Option<PathBuf>, Said> {
        cfg.rootfs_c.clone().map(Some).ok_or_else(|| said!("C/C++ builds need a root filesystem: set KOVAL_FC_ROOTFS_C"))
    }

    fn flags_key_suffix(&self, target: Option<&str>, hardware: &HardwareProfile, own_script: bool) -> Result<String, Said> {
        // The script decides how the flags reach the build; that of a plugin is
        // named by the plugin's digest.
        let mut out = if own_script { format!(";guest={}", crate::sandbox::guest_c_script_sha256()) } else { String::new() };
        let wrapper = self.wrapper_flags(target, hardware)?;
        if !wrapper.is_empty() {
            out.push_str(&format!(";wrapper={}", wrapper.join(" ")));
        }
        Ok(out)
    }

    fn wrapper_flags(&self, target: Option<&str>, hardware: &HardwareProfile) -> Result<Vec<&'static str>, Said> {
        Ok(crate::ctarget::get(target)?.wrapper_flags(hardware))
    }

    fn plain_target(&self, target: Option<&str>) -> bool {
        // A 32-bit CPU with nothing above SSE2 is an ordinary C/C++ target.
        target == Some(crate::ctarget::I686)
    }

    fn link_languages(&self) -> &'static [&'static str] {
        &["c", "c++"]
    }

    fn build_system(&self, detection: &Detection) -> String {
        match detection {
            Detection::C(c) if c.system == CBuildSystem::Other => c.file.clone(),
            _ => detection.system().map(CBuildSystem::guest_name).unwrap_or_default().to_string(),
        }
    }

    fn run_in_vm(
        &self,
        cfg: &Config,
        v: &VmJob,
        fetched: Option<&Path>,
        vm_id: &str,
        with_swarog: bool,
    ) -> Result<VmRun, RunError> {
        // The guest script configures, builds and installs out of tree.
        let c = match v.detection {
            Detection::C(c) => c,
            _ => return Err("C/C++ backend given a non-C detection".to_string().into()),
        };
        run_in_vm(cfg, v, c, fetched, vm_id, with_swarog)
    }

    fn cmake_args(&self, detection: &Detection, raw_toml: &str, request: &[String]) -> Result<Vec<String>, Said> {
        let system = detection.system().ok_or_else(|| said!("C/C++ backend given a non-C detection"))?;
        effective_cmake_args(system, raw_toml, request)
    }

    /// A Rust project is not taken for one of C, in whatever order they are
    /// asked: it may carry a Makefile or CMakeLists.txt, e.g. for a C library.
    fn yields(&self, src: &Path, file: &str) -> bool {
        system_of(file) != CBuildSystem::Other && !super::takes_build_options(src)
    }

    fn detect(&self, _src: &Path, file: &str, binary: Option<&str>, _package: Option<&str>) -> Result<Option<Detection>, Said> {
        if let Some(b) = binary {
            if b.is_empty() || b.contains('/') || b.contains('\0') || b.starts_with('.') {
                return Err(said!("invalid binary name: {b}", b = format!("{:?}", b)));
            }
        }
        Ok(Some(Detection::C(CDetection { system: system_of(file), binary: binary.map(str::to_string), file: file.to_string() })))
    }

    fn tool_versions(&self, _src: &Path) -> String {
        // The toolchain is the guest image; the worker uses its digest.
        "c-guest-image".to_string()
    }

    fn build(&self, _req: &BuildRequest) -> Result<BuildOutput, BuildError> {
        Err(BuildError::Failed(
            said!("C/C++ builds run only in the Firecracker sandbox; host builds are not supported"),
        ))
    }
}

/// Compiler and linker flags of one C/C++ build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CFlags {
    pub cflags: Vec<String>,
    pub cxxflags: Vec<String>,
    pub ldflags: Vec<String>,
}

/// See `CFlags::finalize`.
pub const DEFAULT_OPT: &str = "-O2";

impl CFlags {
    /// Adds an optimisation level when nobody chose one, and the determinism
    /// guard, see `needs_fp_contract_off`. `CFLAGS` from the environment
    /// replace a Makefile's `CFLAGS ?= -O2` and configure's `-g -O2`, so machine
    /// flags alone would give an unoptimised build. (CMake's `Release` level
    /// comes later on the command line and wins.)
    pub fn finalize(&mut self) {
        if !self.cflags.is_empty() && !self.cflags.iter().any(|f| f.starts_with("-O")) {
            self.cflags.push(DEFAULT_OPT.to_string());
        }
        self.fp_guard();
    }

    /// Of [`CFlags::finalize`] only the determinism guard: for a build system
    /// whose own level (Meson's `buildtype`) one in `CFLAGS` would take the
    /// place of.
    pub fn fp_guard(&mut self) {
        for v in [&mut self.cflags, &mut self.cxxflags] {
            if needs_fp_contract_off(v) {
                v.push("-ffp-contract=off".to_string());
            }
        }
    }

    pub fn append(&mut self, other: &CFlags) {
        self.cflags.extend(other.cflags.iter().cloned());
        self.cxxflags.extend(other.cxxflags.iter().cloned());
        self.ldflags.extend(other.ldflags.iter().cloned());
    }

    /// Applies `f` to every flag (used to turn host paths into guest paths).
    pub fn map(&self, f: impl Fn(&str) -> String) -> CFlags {
        let m = |v: &Vec<String>| v.iter().map(|s| f(s)).collect();
        CFlags { cflags: m(&self.cflags), cxxflags: m(&self.cxxflags), ldflags: m(&self.ldflags) }
    }

    /// `KEY=VALUE` pairs for the guest environment. Flags are joined with
    /// single spaces, so a flag that itself contains whitespace is rejected
    /// (the build tools would split it). NUL bytes are rejected too; the guest
    /// reads these values as NUL-separated data and never through a shell.
    pub fn env_pairs(&self) -> Result<Vec<(String, String)>, Said> {
        let mut out = Vec::new();
        // CXXFLAGS contains the C flags first: `cflags` apply to both languages.
        let cxx: Vec<String> = self.cflags.iter().chain(self.cxxflags.iter()).cloned().collect();
        for (key, flags) in [("CFLAGS", &self.cflags), ("CXXFLAGS", &cxx), ("LDFLAGS", &self.ldflags)] {
            for f in flags.iter() {
                if f.is_empty() || f.contains('\0') || f.chars().any(char::is_whitespace) {
                    return Err(said!("invalid {key} entry {file}: flags must be non-empty tokens without whitespace or NUL", key, file = format!("{:?}", f)));
                }
            }
            out.push((key.to_string(), flags.join(" ")));
        }
        Ok(out)
    }

    /// Stable text for the cache key.
    pub fn cache_string(&self) -> String {
        format!("cflags={:?};cxxflags={:?};ldflags={:?}", self.cflags, self.cxxflags, self.ldflags)
    }
}

/// True when the flags enable fused multiply-add (`-mfma`, or any `-march=`
/// / `-mcpu=` that can imply it) and the user did not choose a contraction
/// mode. GNU C defaults to `-ffp-contract=fast`, which fuses `a*b+c` and
/// changes floating-point results between builds with and without FMA.
/// Koval never adds `-ffast-math`.
pub fn needs_fp_contract_off(flags: &[String]) -> bool {
    if flags.iter().any(|f| f.starts_with("-ffp-contract=")) {
        return false;
    }
    flags
        .iter()
        .any(|f| f == "-mfma" || f.starts_with("-march=") || f.starts_with("-mcpu="))
}

/// Canonical CPU feature names (as in the hardware profile) to compiler flags.
/// Order is fixed so the flag list is deterministic. Unknown names are ignored.
const FEATURE_FLAGS: &[(&str, &str)] = &[
    ("sse", "-msse"),
    ("sse2", "-msse2"),
    ("sse3", "-msse3"),
    ("ssse3", "-mssse3"),
    ("sse4.1", "-msse4.1"),
    ("sse4.2", "-msse4.2"),
    ("popcnt", "-mpopcnt"),
    ("avx", "-mavx"),
    ("avx2", "-mavx2"),
    ("fma", "-mfma"),
    ("f16c", "-mf16c"),
    ("bmi1", "-mbmi"),
    ("bmi2", "-mbmi2"),
    ("lzcnt", "-mlzcnt"),
    ("aes", "-maes"),
    ("pclmul", "-mpclmul"),
    ("avx512f", "-mavx512f"),
    ("avx512bw", "-mavx512bw"),
    ("avx512cd", "-mavx512cd"),
    ("avx512dq", "-mavx512dq"),
    ("avx512vl", "-mavx512vl"),
];

fn canonical_feature(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase().replace('_', ".");
    match n.as_str() {
        "sse41" => "sse4.1".into(),
        "sse42" => "sse4.2".into(),
        "bmi" => "bmi1".into(),
        "pclmulqdq" => "pclmul".into(),
        _ => n,
    }
}

/// Maps canonical feature names to GCC/Clang `-m` flags, then `-mtune=generic`,
/// and `-ffp-contract=off` when FMA is among them. Pure, no host probing.
pub fn c_feature_flags(features: &[&str]) -> Vec<String> {
    let wanted: Vec<String> = features.iter().map(|f| canonical_feature(f)).collect();
    let mut out: Vec<String> = FEATURE_FLAGS
        .iter()
        .filter(|(name, _)| wanted.iter().any(|w| w == name))
        .map(|(_, flag)| flag.to_string())
        .collect();
    out.push("-mtune=generic".to_string());
    if needs_fp_contract_off(&out) {
        out.push("-ffp-contract=off".to_string());
    }
    out
}

#[derive(Debug, Deserialize, Default)]
struct CRuleFile {
    #[serde(default)]
    rules: Vec<CRuleFlags>,
}

/// The C-specific output fields of one `[[rules]]` table. The conditions are
/// evaluated by `forge`, so both parsers see the same rule at the same index.
#[derive(Debug, Deserialize, Default)]
struct CRuleFlags {
    cflags: Option<Vec<String>>,
    cxxflags: Option<Vec<String>>,
    ldflags: Option<Vec<String>>,
}

/// Collects `cflags`, `cxxflags` and `ldflags` from the `koval.toml` rules
/// that match the hardware profile. Match logic is `forge::build_config`'s,
/// reused by evaluating each rule alone with a marker flag.
///
/// TODO(merge with default-rules): once `ForgeRule` has `cflags`/`ldflags`
/// and `BuildConfig` carries them, replace this by reading them from
/// `forge::build_config` and delete the second parse of `koval.toml`.
pub fn rule_flags(hardware: &HardwareProfile, parsed: &KovalToml, raw_toml: &str) -> Result<CFlags, Said> {
    let mut flags = CFlags::default();
    for (_, f) in rule_flags_by_rule(hardware, parsed, raw_toml)? {
        flags.append(&f);
    }
    Ok(flags)
}

/// The flags of each matching rule that has any, with the rule's index.
pub fn rule_flags_by_rule(hardware: &HardwareProfile, parsed: &KovalToml, raw_toml: &str) -> Result<Vec<(usize, CFlags)>, Said> {
    let extra: CRuleFile = toml::from_str(raw_toml).map_err(|e| said!("Failed to parse koval.toml: {why}", why = e.message()))?;
    let mut out = Vec::new();
    for (index, (rule, extra)) in parsed.rules.iter().zip(extra.rules.iter()).enumerate() {
        if extra.cflags.is_none() && extra.cxxflags.is_none() && extra.ldflags.is_none() {
            continue;
        }
        if !forge::rule_matches(rule, hardware) {
            continue;
        }
        out.push((
            index,
            CFlags {
                cflags: extra.cflags.clone().unwrap_or_default(),
                cxxflags: extra.cxxflags.clone().unwrap_or_default(),
                ldflags: extra.ldflags.clone().unwrap_or_default(),
            },
        ));
    }
    Ok(out)
}

/// Checks the flags of every rule, whichever CPU it is for.
pub fn check_rule_flags(raw_toml: &str) -> Result<(), Said> {
    let file: CRuleFile = toml::from_str(raw_toml).map_err(|e| said!("Failed to parse koval.toml: {why}", why = e.message()))?;
    for (i, r) in file.rules.into_iter().enumerate() {
        let flags = CFlags { cflags: r.cflags.unwrap_or_default(), cxxflags: r.cxxflags.unwrap_or_default(), ldflags: r.ldflags.unwrap_or_default() };
        flags.env_pairs().map_err(|e| said!("koval.toml [[rules]] #{i}: {why}", i = i + 1, why = e))?;
    }
    Ok(())
}

/// Clang PGO, instrumentation phase: raw profiles are written under `dir`.
/// Both compile and link need the flag.
pub fn pgo_instrument_flags(dir: &Path) -> CFlags {
    let f = format!("-fprofile-instr-generate={}/koval_%m.profraw", dir.display());
    CFlags { cflags: vec![f.clone()], cxxflags: vec![], ldflags: vec![f] }
}

/// Clang PGO, optimization phase. `profdata` must be a profile that clang 19
/// in the guest can read (see docs/plugins.md about the LLVM version gap).
pub fn pgo_optimize_flags(profdata: &Path) -> CFlags {
    let f = format!("-fprofile-instr-use={}", profdata.display());
    CFlags { cflags: vec![f.clone()], cxxflags: vec![], ldflags: vec![f] }
}

/// In a C/C++ build these come from `cflags`, `cxxflags` and `ldflags` alone: a
/// rule's `env` would count or not depending on the CPU, and unchecked.
pub const FLAG_VARIABLES: [&str; 3] = ["CFLAGS", "CXXFLAGS", "LDFLAGS"];

/// Environment for the guest: the generic build-config environment plus the
/// flag variables and the compiler choice (clang for PGO, gcc otherwise,
/// unless the project's `koval.toml` already sets `CC`/`CXX`).
pub fn guest_env(base: &HashMap<String, String>, flags: &CFlags, pgo: bool) -> Result<HashMap<String, String>, Said> {
    let mut env = base.clone();
    for (k, v) in flags.env_pairs()? {
        // A set but empty CFLAGS would take the place of a Makefile's
        // `CFLAGS ?= -O2` and of configure's `-g -O2`: then nothing is
        // optimised. (A profile with nothing above the baseline gives none.)
        if v.is_empty() && k != "LDFLAGS" {
            continue;
        }
        // Flags from the rules win over CFLAGS-style variables set by `env`.
        env.insert(k, v);
    }
    let (cc, cxx) = if pgo { ("clang", "clang++") } else { ("gcc", "g++") };
    env.entry("CC".to_string()).or_insert_with(|| cc.to_string());
    env.entry("CXX".to_string()).or_insert_with(|| cxx.to_string());
    Ok(env)
}

/// Longest accepted `-D` argument and largest number of them.
pub const CMAKE_ARG_MAX_BYTES: usize = 256;
pub const CMAKE_ARGS_MAX: usize = 64;

/// Splits a validated `-DNAME[:TYPE]=VALUE` argument into its variable name,
/// or says what is wrong with it. Hand-rolled, equivalent to
/// `^-D[A-Za-z_][A-Za-z0-9_]*(:(BOOL|STRING|PATH|FILEPATH))?=[A-Za-z0-9._+,/:=@-]*$`.
fn cmake_arg_name(arg: &str) -> Result<&str, Said> {
    let rest = arg.strip_prefix("-D").ok_or_else(|| said!("must start with -D"))?;
    let name_len = rest
        .char_indices()
        .take_while(|(i, c)| c.is_ascii_alphabetic() || *c == '_' || (*i > 0 && c.is_ascii_digit()))
        .count();
    if name_len == 0 {
        return Err(said!("missing or malformed variable name"));
    }
    let name = &rest[..name_len];
    let rest = &rest[name_len..];
    let value = if let Some(typed) = rest.strip_prefix(':') {
        let (ty, value) = typed.split_once('=').ok_or_else(|| said!("missing =VALUE"))?;
        if !matches!(ty, "BOOL" | "STRING" | "PATH" | "FILEPATH") {
            return Err(said!("type must be BOOL, STRING, PATH or FILEPATH, not {ty}", ty = format!("{:?}", ty)));
        }
        value
    } else {
        rest.strip_prefix('=').ok_or_else(|| said!("expected =VALUE after the variable name"))?
    };
    if let Some(bad) = value
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || ".+_,/:=@-".contains(*c)))
    {
        return Err(said!("character {bad} is not allowed in the value (allowed: A-Z a-z 0-9 . _ + , / : = @ -)", bad = format!("{:?}", bad)));
    }
    if name.len() >= 6 && name[..6].eq_ignore_ascii_case("CMAKE_") {
        return Err(said!("variables starting with CMAKE_ are owned by Koval (compilers, flags, toolchain, prefix, build type)"));
    }
    Ok(name)
}

/// Validates extra CMake cache definitions (`-DNAME[:TYPE]=VALUE`) and returns
/// them unchanged. Refuses `CMAKE_*` variables, duplicate variables, anything
/// outside the allowed character set, more than 64 arguments and arguments over
/// 256 bytes. The error names the offending argument.
pub fn validate_cmake_args(args: &[String]) -> Result<Vec<String>, Said> {
    if args.len() > CMAKE_ARGS_MAX {
        return Err(said!("too many cmake_args: {count} (at most {cmake_args_max})", count = args.len(), cmake_args_max = CMAKE_ARGS_MAX));
    }
    let mut seen: Vec<&str> = Vec::new();
    for a in args {
        if a.len() > CMAKE_ARG_MAX_BYTES {
            return Err(said!("invalid cmake arg {shown}: longer than {cmake_arg_max_bytes} bytes", shown = format!("{:?}", truncate_for_error(a)), cmake_arg_max_bytes = CMAKE_ARG_MAX_BYTES));
        }
        let name = cmake_arg_name(a).map_err(|e| said!("invalid cmake arg {a}: {why}", a = format!("{:?}", a), why = e))?;
        if seen.contains(&name) {
            return Err(said!("invalid cmake arg {a}: variable {name} is defined more than once", a = format!("{:?}", a), name));
        }
        seen.push(name);
    }
    Ok(args.to_vec())
}

fn truncate_for_error(s: &str) -> String {
    s.chars().take(40).collect::<String>() + "..."
}

/// `[c] cmake_args` of a `koval.toml` (second parse, like the rule flags;
/// `forge` ignores the `[c]` table).
pub fn toml_cmake_args(raw_toml: &str) -> Result<Vec<String>, Said> {
    Ok(crate::options::c_table(raw_toml)?.cmake_args)
}

/// The CMake arguments a job builds with: `koval.toml` first, then the
/// request's. The two lists are validated as one, so a request argument that
/// redefines a variable of the file is a duplicate and refused.
pub fn merge_cmake_args(from_toml: &[String], from_request: &[String]) -> Result<Vec<String>, Said> {
    validate_cmake_args(from_toml).map_err(|e| said!("koval.toml [c] cmake_args: {why}", why = e))?;
    validate_cmake_args(from_request).map_err(|e| said!("cmake_args of the request: {why}", why = e))?;
    let all: Vec<String> = from_toml.iter().chain(from_request.iter()).cloned().collect();
    validate_cmake_args(&all)
}

/// Effective CMake arguments of a C/C++ job; refused for build systems that
/// have no CMake configure step (before any VM is started).
pub fn effective_cmake_args(system: CBuildSystem, raw_toml: &str, from_request: &[String]) -> Result<Vec<String>, Said> {
    let merged = merge_cmake_args(&toml_cmake_args(raw_toml)?, from_request)?;
    if system != CBuildSystem::CMake && !merged.is_empty() {
        return Err(said!("cmake_args are only supported for CMake projects, but this project builds with {name}", name = system.guest_name()));
    }
    Ok(merged)
}

/// Whether a SWARog build of C/C++ adds `-ffp-contract=off` to these flags
/// (also shown by `POST /plan`).
pub(crate) fn swarog_needs_fp_guard(flags: &crate::backend::c::CFlags) -> bool {
    !flags.cflags.iter().chain(flags.cxxflags.iter()).any(|x| x.starts_with("-ffp-contract="))
}

/// The build in the words of the protocol, for the program of a plugin. `env` is
/// that of the server's own script; what the request says by itself is not
/// repeated in it.
fn request(v: &VmJob, c: &CDetection, fetched: bool, env: &HashMap<String, String>) -> Build {
    let said = ["KOVAL_SOURCE_DIR", crate::fetched::GUEST_ENV];
    let mut cmake = if c.system == CBuildSystem::CMake { crate::fetched::cmake_args(v.fetch) } else { Vec::new() };
    cmake.extend(v.cmake_args.iter().cloned());
    let options = [("cmake_args", cmake), ("configure_args", v.arguments.configure.clone()), ("make_args", v.arguments.make.clone()), ("meson_args", v.arguments.meson.clone())];
    Build {
        protocol: koval_plugin_format::manifest::PROTOCOL,
        command: "build".to_string(),
        src: GUEST_SRC.to_string(),
        source_dir: v.arguments.source_dir.as_ref().map(|d| d.path.clone()),
        detected: c.file.clone(),
        out: GUEST_OUT.to_string(),
        meta: GUEST_META.to_string(),
        fetched: fetched.then(|| crate::fetched::GUEST_DIR.to_string()),
        target: v.job.target.clone(),
        mode: super::mode_of(&v.job.job_type),
        // `select_binaries` joins several names; none holds a comma.
        programs: c.binary.iter().flat_map(|names| names.split(',')).map(str::to_string).collect(),
        options: options.into_iter().filter(|(_, args)| !args.is_empty()).map(|(name, args)| (name.to_string(), args)).collect(),
        env: env.iter().filter(|(k, _)| !said.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
        // What a request of cargo's has besides.
        return_only: None,
        package: None,
        workspace: false,
        features: Vec::new(),
    }
}

/// One C/C++ build in a microVM, with or without SWARog. `vm_id` names the
/// VM's job directories (the job id, or a fresh UUID for a rebuild).
fn run_in_vm(cfg: &Config, v: &VmJob, c: &CDetection, fetched: Option<&Path>, vm_id: &str, with_swarog: bool) -> Result<VmRun, RunError> {
    use crate::sandbox::{Collect, Guest, VmBuild};

    let mut flags = v.c_flags.clone();
    let mut meta_files = Vec::new();
    if let Some(p) = v.pgo_merged {
        let host = p.to_string_lossy().to_string();
        flags = flags.map(|f| f.replace(&host, &format!("{}/merged.profdata", GUEST_META)));
        meta_files.push(("merged.profdata".to_string(), p.to_path_buf()));
    }
    if with_swarog {
        // clang contracts a*b+c into an FMA by default; keep results
        // independent of the target's FMA (unless the project chose).
        // (CXXFLAGS = cflags + cxxflags, so one entry covers both.)
        if swarog_needs_fp_guard(&flags) {
            flags.cflags.push("-ffp-contract=off".to_string());
        }
    }
    if let Some(x) = v.ext_link {
        // The rules' -fno-builtin-* (C and C++) and --wrap with the replacement objects.
        let (c, l) = x.build_flags();
        flags.cflags.extend(c);
        flags.ldflags.extend(l);
    }
    let target = crate::ctarget::get(v.job.target.as_deref())?;
    let mut env = v.build_config.env.clone();
    add_hardware_json(v, &mut env, &mut meta_files).map_err(RunError::infrastructure)?;
    let pgo = v.job.job_type == "pgo_instrument" || v.job.job_type == "pgo_optimize";
    let mut env = guest_env(&env, &flags, pgo)?;
    // A plain Makefile gets Koval's link flags on make's command line.
    env.remove("KOVAL_LDFLAGS");
    if matches!(c.system, CBuildSystem::Make | CBuildSystem::Other) && !flags.ldflags.is_empty() {
        env.insert("KOVAL_LDFLAGS".to_string(), flags.ldflags.join(" "));
    }
    // Where the project is in the checkout; ours to say, not a rule's `env`.
    env.remove("KOVAL_SOURCE_DIR");
    if let Some(dir) = &v.arguments.source_dir {
        env.insert("KOVAL_SOURCE_DIR".to_string(), dir.path.clone());
    }
    env.remove(crate::fetched::GUEST_ENV);
    if fetched.is_some() {
        env.insert(crate::fetched::GUEST_ENV.to_string(), crate::fetched::GUEST_DIR.to_string());
    }
    if with_swarog {
        let plan = v.swarog.ok_or_else(|| "SWARog build without a plan".to_string())?;
        for (k, val) in plan.guest_env() {
            env.insert(k, val);
        }
    }
    env.extend(target.guest_env(&v.job.hardware));
    env.insert("SOURCE_DATE_EPOCH".to_string(), v.source_date_epoch.to_string());
    // `system\0arg1\0arg2...`: the guest passes the arguments to the CMake
    // configure step only, as separate words.
    let mut args = vec![c.system.guest_name().to_string()];
    if c.system == CBuildSystem::CMake {
        args.extend(crate::fetched::cmake_args(v.fetch));
    }
    args.extend(crate::worker::guest_arguments(v.cmake_args, v.arguments));
    let request = cfg.entry.is_some().then(|| request(v, c, fetched.is_some(), &env));
    let collect = match &c.binary {
        Some(n) => Collect::Single(n.clone()),
        None => Collect::Multi,
    };
    let run = crate::sandbox::run_build(
        cfg,
        &VmBuild {
            guest: Guest::C,
            job_id: vm_id,
            src: v.build_dir,
            vendor: None,
            fetched,
            meta_files,
            env: &env,
            cargo_args: &args,
            collect,
            target: None,
            timeout_secs: v.timeout_secs,
            time_travel: v.time_travel,
            ext_link: v.ext_link,
            request,
        },
    );
    let mut run = finish_vm_run(cfg, v, vm_id, with_swarog, run, koval_lang::known!("C/C++ build"))?;
    match crate::ctarget::check_outputs(target, &run.out_dir) {
        Ok(needs) => run.needs = needs,
        Err(e) => {
            run.cleanup();
            return Err(e.into());
        }
    }
    Ok(run)
}

#[cfg(test)]
#[path = "c_guest_tests.rs"]
mod guest_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("koval_c_detect_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        for f in files {
            std::fs::write(d.join(f), "x").unwrap();
        }
        d
    }

    fn sel(files: &[&str]) -> Result<String, Said> {
        let d = tree(files);
        let r = crate::backend::select(&d, None, None).map(|(b, _)| b.id().to_string());
        std::fs::remove_dir_all(&d).ok();
        r
    }

    #[test]
    fn test_detection_priority_cargo_cmake_makefile() {
        let cargo = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n";
        let d = tree(&["CMakeLists.txt", "Makefile"]);
        std::fs::write(d.join("Cargo.toml"), cargo).unwrap();
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/main.rs"), "fn main(){}").unwrap();
        let (b, det) = crate::backend::select(&d, None, None).unwrap();
        assert_eq!(b.id(), "rust");
        assert!(matches!(det, Detection::Rust(_)));
        std::fs::remove_dir_all(&d).ok();

        assert_eq!(sel(&["CMakeLists.txt", "Makefile"]).unwrap(), "c");
        let d = tree(&["CMakeLists.txt", "Makefile", "configure"]);
        let det = CBackend.detect(&d, "CMakeLists.txt", None, None).unwrap().unwrap();
        assert_eq!(det, Detection::C(CDetection { system: CBuildSystem::CMake, binary: None, file: "CMakeLists.txt".into() }));
        std::fs::remove_dir_all(&d).ok();
        let system = |files: &[&str]| {
            let d = tree(files);
            let found = crate::backend::select(&d, None, None).unwrap().1;
            std::fs::remove_dir_all(&d).ok();
            found.system().unwrap()
        };
        assert_eq!(system(&["Makefile", "configure"]), CBuildSystem::Autotools);
        assert_eq!(system(&["Makefile"]), CBuildSystem::Make);
        assert_eq!(system(&["GNUmakefile"]), CBuildSystem::Make);
    }

    #[test]
    fn test_detection_meson_and_empty() {
        assert_eq!(sel(&["meson.build"]).unwrap(), "c");
        // CMake wins over meson.
        assert_eq!(sel(&["meson.build", "CMakeLists.txt"]).unwrap(), "c");
        assert!(sel(&["README"]).unwrap_err().contains("No supported project"));
    }

    #[test]
    fn test_detection_rejects_bad_binary_names() {
        let d = tree(&["Makefile"]);
        assert!(CBackend.detect(&d, "Makefile", Some("../x"), None).is_err());
        assert!(CBackend.detect(&d, "Makefile", Some("a/b"), None).is_err());
        assert!(CBackend.detect(&d, "Makefile", Some("tool"), None).unwrap().is_some());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn test_feature_flag_mapping() {
        let f = c_feature_flags(&["sse4.2", "avx", "avx2", "fma", "f16c", "bmi2", "popcnt"]);
        assert_eq!(
            f,
            ["-msse4.2", "-mpopcnt", "-mavx", "-mavx2", "-mfma", "-mf16c", "-mbmi2", "-mtune=generic", "-ffp-contract=off"]
        );
        assert_eq!(c_feature_flags(&[]), ["-mtune=generic"]);
        // Aliases, case, order and duplicates do not change the result.
        assert_eq!(c_feature_flags(&["AVX", "sse4_2", "avx"]), ["-msse4.2", "-mavx", "-mtune=generic"]);
        assert_eq!(c_feature_flags(&["bogus", "avx"]), ["-mavx", "-mtune=generic"]);
    }

    #[test]
    fn test_default_optimisation_level() {
        let done = |c: &[&str]| {
            let mut f = CFlags { cflags: c.iter().map(|s| s.to_string()).collect(), ..Default::default() };
            f.finalize();
            f.cflags
        };
        assert_eq!(done(&["-mavx", "-mtune=generic"]), ["-mavx", "-mtune=generic", "-O2"]);
        // A level the project chose stays the only one.
        for level in ["-O3", "-Os", "-O0", "-O"] {
            assert_eq!(done(&["-mavx", level]), ["-mavx", level]);
        }
        // No flags of ours: CFLAGS stay unset and the project's own default applies.
        assert!(done(&[]).is_empty());
    }

    #[test]
    fn test_fp_contract_off_rule() {
        let mut f = CFlags { cflags: vec!["-O2".into(), "-mfma".into()], ..Default::default() };
        f.finalize();
        assert!(f.cflags.contains(&"-ffp-contract=off".to_string()));
        assert!(f.cxxflags.is_empty());
        let mut g = CFlags { cflags: vec!["-O2".into(), "-mavx".into()], ..Default::default() };
        g.finalize();
        assert!(!g.cflags.iter().any(|x| x.starts_with("-ffp-contract")));
        let mut h = CFlags { cflags: vec!["-march=haswell".into()], ..Default::default() };
        h.finalize();
        assert!(h.cflags.contains(&"-ffp-contract=off".to_string()));
        // The user's explicit choice is respected, and we never add fast-math.
        let mut u = CFlags { cflags: vec!["-mfma".into(), "-ffp-contract=on".into()], ..Default::default() };
        u.finalize();
        assert_eq!(u.cflags.iter().filter(|x| x.starts_with("-ffp-contract")).count(), 1);
        for flag in c_feature_flags(&["fma", "avx2", "avx512f"]) {
            assert!(!flag.contains("fast-math") && flag != "-Ofast");
        }
    }

    #[test]
    fn test_env_pairs_are_nul_and_whitespace_safe() {
        let ok = CFlags { cflags: vec!["-O2".into(), "-DX=1".into()], cxxflags: vec!["-std=c++17".into()], ldflags: vec!["-lm".into()] };
        let p: HashMap<_, _> = ok.env_pairs().unwrap().into_iter().collect();
        assert_eq!(p["CFLAGS"], "-O2 -DX=1");
        assert_eq!(p["CXXFLAGS"], "-O2 -DX=1 -std=c++17");
        assert_eq!(p["LDFLAGS"], "-lm");
        for bad in ["a\0b", "-D X", "", "-DX=$(id)\n"] {
            let f = CFlags { cflags: vec![bad.to_string()], ..Default::default() };
            assert!(f.env_pairs().is_err(), "{:?}", bad);
        }
        // `$(...)` without whitespace is data: it reaches the guest as bytes.
        let f = CFlags { cflags: vec!["-DX=$(id)".into()], ..Default::default() };
        assert_eq!(f.env_pairs().unwrap()[0].1, "-DX=$(id)");
    }

    #[test]
    fn empty_cflags_leave_the_projects_default() {
        let e = guest_env(&HashMap::new(), &CFlags::default(), false).unwrap();
        assert!(!e.contains_key("CFLAGS") && !e.contains_key("CXXFLAGS"), "{:?}", e);
        let mut base = HashMap::new();
        base.insert("CFLAGS".to_string(), "-O1".to_string());
        assert_eq!(guest_env(&base, &CFlags::default(), false).unwrap()["CFLAGS"], "-O1");
    }

    #[test]
    fn test_guest_env_compiler_choice() {
        let base: HashMap<String, String> = HashMap::new();
        let e = guest_env(&base, &CFlags::default(), false).unwrap();
        assert_eq!((e["CC"].as_str(), e["CXX"].as_str()), ("gcc", "g++"));
        let e = guest_env(&base, &CFlags::default(), true).unwrap();
        assert_eq!((e["CC"].as_str(), e["CXX"].as_str()), ("clang", "clang++"));
        let mut b = HashMap::new();
        b.insert("CC".to_string(), "clang".to_string());
        assert_eq!(guest_env(&b, &CFlags::default(), false).unwrap()["CC"], "clang");
    }

    #[test]
    fn test_rule_flags_follow_forge_matching() {
        let raw = r#"
[[rules]]
cpu_flags = ["avx"]
cflags = ["-mavx"]
ldflags = ["-Wl,-O1"]

[[rules]]
cpu_flags = ["avx512f"]
cflags = ["-mavx512f"]

[[rules]]
min_cores = 1
cxxflags = ["-std=c++17"]
rustflags = ["-C", "x"]
"#;
        let parsed: KovalToml = toml::from_str(raw).unwrap();
        let mut hw = HardwareProfile::default();
        hw.cpu.flags = vec!["avx".to_string()];
        hw.cpu.core_count = 4;
        let f = rule_flags(&hw, &parsed, raw).unwrap();
        assert_eq!(f.cflags, ["-mavx"]);
        assert_eq!(f.cxxflags, ["-std=c++17"]);
        assert_eq!(f.ldflags, ["-Wl,-O1"]);
    }

    fn sv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn test_cmake_args_good() {
        let a = sv(&[
            "-DBUILD_SHARED_LIBS=OFF",
            "-DLLAMA_OPENSSL:BOOL=OFF",
            "-DFOO:STRING=a.b-c_d+e,f/g:h=i@j",
            "-D_x1:PATH=/usr/lib",
            "-DEMPTY=",
            "-DGGML_NATIVE:FILEPATH=x",
        ]);
        assert_eq!(validate_cmake_args(&a).unwrap(), a);
        assert!(validate_cmake_args(&[]).unwrap().is_empty());
        // A name merely containing CMAKE_ is fine.
        assert!(validate_cmake_args(&sv(&["-DMY_CMAKE_THING=1", "-DCMAKEFOO=1"])).is_ok());
    }

    #[test]
    fn test_cmake_args_refused() {
        for bad in [
            "-DCMAKE_C_COMPILER=gcc",
            "-DCMAKE_TOOLCHAIN_FILE=/x",
            "-Dcmake_c_flags=-O0",
            "-DCmake_Build_Type:STRING=Debug",
            "-DA=b c",
            "-DA=b;c",
            "-DA=$HOME",
            "-DA=`id`",
            "-DA=\"x\"",
            "-DA=x\ny",
            "-DA=a\0b",
            "-DA:INTERNAL=1",
            "-DA:BOOL",
            "-D=1",
            "-D1A=1",
            "-D A=1",
            "-DA B=1",
            "-UA",
            "DA=1",
            "-DA=\u{e9}",
            "--build",
        ] {
            let e = validate_cmake_args(&sv(&[bad])).unwrap_err();
            assert!(e.contains("invalid cmake arg"), "{:?}: {:?}", bad, e);
        }
        let e = validate_cmake_args(&sv(&["-DOK=1", "-DCMAKE_CXX_FLAGS=-O0"])).unwrap_err();
        assert!(e.contains("-DCMAKE_CXX_FLAGS=-O0"), "{:?}", e);
    }

    #[test]
    fn test_cmake_args_limits_and_duplicates() {
        let many: Vec<String> = (0..65).map(|i| format!("-DV{}=1", i)).collect();
        assert!(validate_cmake_args(&many[..64]).is_ok());
        assert!(validate_cmake_args(&many).unwrap_err().contains("too many"));
        let long = format!("-DA={}", "x".repeat(CMAKE_ARG_MAX_BYTES - 4));
        assert_eq!(long.len(), CMAKE_ARG_MAX_BYTES);
        assert!(validate_cmake_args(std::slice::from_ref(&long)).is_ok());
        assert!(validate_cmake_args(&[format!("{}x", long)]).unwrap_err().contains("longer"));
        let e = validate_cmake_args(&sv(&["-DA=1", "-DB=1", "-DA:BOOL=OFF"])).unwrap_err();
        assert!(e.contains("-DA:BOOL=OFF") && e.contains("more than once"), "{:?}", e);
        // Names are case-sensitive in CMake, so these are two variables.
        assert!(validate_cmake_args(&sv(&["-DA=1", "-Da=1"])).is_ok());
    }

    #[test]
    fn test_cmake_args_toml_and_request_merge() {
        let raw = "[c]\ncmake_args = [\"-DBUILD_SHARED_LIBS=OFF\", \"-DLLAMA_OPENSSL=OFF\"]\n\n[[rules]]\nmin_cores = 1\n";
        let t = toml_cmake_args(raw).unwrap();
        assert_eq!(t, ["-DBUILD_SHARED_LIBS=OFF", "-DLLAMA_OPENSSL=OFF"]);
        assert!(toml_cmake_args("").unwrap().is_empty());
        assert!(toml_cmake_args("[[rules]]\nmin_cores = 1\n").unwrap().is_empty());
        // forge still parses a file that has a [c] table.
        assert!(toml::from_str::<KovalToml>(raw).is_ok());

        let merged = effective_cmake_args(CBuildSystem::CMake, raw, &sv(&["-DLLAMA_BUILD_TESTS=OFF"])).unwrap();
        assert_eq!(merged, ["-DBUILD_SHARED_LIBS=OFF", "-DLLAMA_OPENSSL=OFF", "-DLLAMA_BUILD_TESTS=OFF"]);
        // The request may not redefine a variable of the file.
        let e = effective_cmake_args(CBuildSystem::CMake, raw, &sv(&["-DBUILD_SHARED_LIBS:BOOL=ON"])).unwrap_err();
        assert!(e.contains("BUILD_SHARED_LIBS"), "{:?}", e);
        // A bad file entry is attributed to the file, a bad request entry to the request.
        let e = effective_cmake_args(CBuildSystem::CMake, "[c]\ncmake_args = [\"-DCMAKE_C_FLAGS=x\"]\n", &[]).unwrap_err();
        assert!(e.contains("koval.toml"), "{:?}", e);
        let e = effective_cmake_args(CBuildSystem::CMake, "", &sv(&["-DX=a b"])).unwrap_err();
        assert!(e.contains("request"), "{:?}", e);
        // The limit of 64 counts both sources together.
        let a: Vec<String> = (0..40).map(|i| format!("-DA{}=1", i)).collect();
        let b: Vec<String> = (0..40).map(|i| format!("-DB{}=1", i)).collect();
        assert!(merge_cmake_args(&a, &b).unwrap_err().contains("too many"));
    }

    #[test]
    fn test_cmake_args_refused_for_autotools_and_make() {
        let args = sv(&["-DA=1"]);
        for sys in [CBuildSystem::Autotools, CBuildSystem::Make] {
            let e = effective_cmake_args(sys, "", &args).unwrap_err();
            assert!(e.contains("only supported for CMake"), "{:?}", e);
            // Also when the arguments come from koval.toml.
            assert!(effective_cmake_args(sys, "[c]\ncmake_args = [\"-DA=1\"]\n", &[]).is_err());
            assert!(effective_cmake_args(sys, "", &[]).unwrap().is_empty());
        }
    }

    #[test]
    fn test_pgo_flags() {
        let i = pgo_instrument_flags(Path::new("/srv/pgo/j1"));
        assert_eq!(i.cflags, ["-fprofile-instr-generate=/srv/pgo/j1/koval_%m.profraw"]);
        assert_eq!(i.ldflags, i.cflags);
        let o = pgo_optimize_flags(Path::new("/m/x.profdata"));
        assert_eq!(o.cflags, ["-fprofile-instr-use=/m/x.profdata"]);

    }
}
