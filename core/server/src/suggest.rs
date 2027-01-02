//! Options that may make a C or C++ build pass, worked out from facts of the
//! job: the files of the checkout, the features the scan missed, the hardware
//! profile and the log. Nothing here knows a project by its name.
//!
//! A suggestion is data about the request of another job. It is never applied,
//! and it is not proven before a build with it passes. The checkout is the
//! project's own text: it is only read (within [`Limits`], no links), and what
//! is taken from it is a name that must pass the checks of a request.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

use schema::BuildOptions;
use serde::{Deserialize, Serialize};

use crate::queue::Job;
use crate::said::{said, Said};
use crate::swarog::ScanResult;

/// Start of the paragraph added to a failed job's `error_msg`; `koval` leaves
/// it out and says it itself (`clients/cli/src/render.rs`).
pub const PREFIX: &str = "Koval suggests";
/// What the server writes about the build for this module, beside the other
/// files of a job (never in the checkout).
const NOTE: &str = "suggest.json";
const MAX_ITEMS: usize = 24;
const NAME_MAX: usize = 64;
/// Different names of switches that are looked at in one project.
const MAX_SWITCHES: usize = 2000;
const MAX_REFUSED: usize = 8;

/// What is read of one checkout.
struct Limits {
    entries: usize,
    file_bytes: u64,
    total_bytes: u64,
    depth: usize,
    line: usize,
    time: Duration,
}

const LIMITS: Limits = Limits { entries: 40_000, file_bytes: 1 << 20, total_bytes: 64 << 20, depth: 8, line: 4096, time: Duration::from_secs(20) };

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// The member of a build request: `cmake_args`, `configure_args`,
    /// `make_args`, `meson_args`, `source_dir` or `submodules`.
    pub field: String,
    pub value: String,
    /// `feature_switch`, `dispatch_switch`, `cpu_variable`, `wrong_cpu`
    /// (takes the place of the request's own value), `configuration_name`, `build_file_below_root`, `library_not_returned`,
    /// `assembly_switch`, `submodules_not_fetched`.
    pub reason: String,
    /// The file and line of the checkout the name was read from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// What a request has to hold for the next build: the job's own options and
/// the suggested ones.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Request {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cmake_args: Vec<String>,
    #[serde(flatten)]
    pub options: BuildOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// Something the scan refused, as evidence. The names come from the build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub file: String,
    pub function: String,
    pub needs: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestions {
    /// Always `false`: only a build with the request proves it.
    pub proven: bool,
    pub project: String,
    pub git_ref: String,
    pub items: Vec<Item>,
    pub request: Request,
    /// The recipe the job had, which `request` only adds to. Its text is not
    /// repeated here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe: Option<schema::RecipeUsed>,
    /// The tables of a recipe that asks for the same (`recipe::tables_for`).
    pub tables: serde_json::Value,
    /// Some of the code the scan refused in the plain build.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<Refused>,
    /// Sources that the build wanted to download and `[[fetch]]` does not name.
    /// The complete ones are in `tables.fetch`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<Download>,
    /// Sources of `[[fetch]]` that have git submodules, which were not fetched:
    /// a likely reason why this build failed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub without_submodules: Vec<String>,
    /// The search stopped at a limit: there may be more.
    pub incomplete: bool,
}

/// What the server saw of the build.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Note {
    /// The scan refused something, and these features were missing.
    #[serde(default)]
    needs: BTreeSet<String>,
    #[serde(default)]
    refused: Vec<Refused>,
    /// `(program, library)`: needed, not returned, not of the C toolchain.
    #[serde(default)]
    missing: Vec<(String, String)>,
    /// What a failed build wanted to download.
    #[serde(default)]
    downloads: Vec<Download>,
    /// Sources of `[[fetch]]` whose git submodules were not fetched.
    #[serde(default)]
    bare: Vec<String>,
    /// The first build ran and ended with an error of its own: not the scan, a
    /// limit or the server.
    #[serde(default)]
    failed: bool,
    /// The build with SWARog says that it left something in assembly files, or
    /// did not read one.
    #[serde(default)]
    left_in_assembly: bool,
}

/// A source that the project's build downloads, in the project's own words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    pub name: String,
    pub url: String,
    pub git: bool,
    /// As in `[[fetch]]` (`sha256:...`, `gitCommit:...`), when the project
    /// names one that is strong enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The tag or branch the project names instead of a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// Why no complete entry can be written: `no_digest`, `no_commit` (the
    /// person's computer can work these out), `address`, `zip`,
    /// `no_extract` (a single file, `DOWNLOAD_NO_EXTRACT`),
    /// `external_project` (`ExternalProject_Add`, or `FetchContent_Populate`
    /// with an address: the build would not look where Koval puts it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The project changes this source after the download (`PATCH_COMMAND`),
    /// which CMake leaves out for a source given from outside.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub patched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

// ---------------------------------------------------------------------------
// CPU features and the names projects give to processors
// ---------------------------------------------------------------------------

/// One spelling for the names of a feature (profile, scan, project).
fn norm(f: &str) -> String {
    let n: String = f.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    match n.as_str() {
        "pni" => "sse3".into(),
        "abm" => "lzcnt".into(),
        "bmi" => "bmi1".into(),
        "pclmul" => "pclmulqdq".into(),
        "avx512" => "avx512f".into(),
        "amx" => "amxtile".into(),
        _ => n,
    }
}

/// Features a build switch may be named after.
const FEATURES: &[&str] = &[
    "sse3", "ssse3", "sse41", "sse42", "sse4a", "popcnt", "avx", "f16c", "fma", "fma4", "xop", "avx2", "bmi1", "bmi2", "lzcnt",
    "avxvnni", "avxifma", "avxneconvert", "avx512f", "avx512cd", "avx512bw", "avx512dq", "avx512vl", "avx512vnni", "avx512bf16",
    "avx512fp16", "avx512vbmi", "avx512vbmi2", "avx512ifma", "avx512bitalg", "avx512vpopcntdq", "gfni", "vaes", "vpclmulqdq",
    "amxtile", "amxint8", "amxbf16",
];

/// The parts of a name such as `GGML_AVX512_VNNI` or `DYNAMIC_BMI2`.
fn parts(name: &str) -> Vec<String> {
    name.split(['_', '-']).filter(|p| !p.is_empty()).map(str::to_ascii_uppercase).collect()
}

/// The feature a name is about: whole parts only (`SHARED` is not `SHA`), two
/// parts read together first (`SSE4_1`, `AVX512_VNNI`).
fn feature_of(name: &str) -> Option<String> {
    let p = parts(name);
    let known = |s: String| {
        let n = norm(&s);
        FEATURES.contains(&n.as_str()).then_some(n)
    };
    p.windows(2).find_map(|w| known(w.concat())).or_else(|| p.iter().find_map(|w| known(w.clone())))
}

fn has_part(name: &str, any: &[&str]) -> bool {
    parts(name).iter().any(|p| any.contains(&p.as_str()))
}

/// Whether a switch leaves something out when it is on (`NO_AVX2`). Every kind
/// of switch asks this one function: the wrong answer turns code on.
fn says_no(name: &str) -> bool {
    has_part(name, &["NO", "NOT", "DISABLE", "DISABLED", "WITHOUT", "DEACTIVATE", "SKIP", "EXCLUDE", "OMIT"])
}

/// Whether a switch chooses code for the processor while the program runs. The
/// name must be about processors (`X_DYNAMIC_LINK` is not).
fn chooses_at_run_time(name: &str) -> bool {
    has_part(name, &["DYNAMIC", "DISPATCH", "RUNTIME", "MULTIVERSION"])
        && (feature_of(name).is_some() || has_part(name, &["CPU", "ARCH", "SIMD", "ISA", "DETECT", "DETECTION"]))
}

fn falsy(value: &str) -> bool {
    ["", "0", "off", "no", "n", "false"].contains(&value.trim().to_ascii_lowercase().as_str())
}

fn truthy(value: &str) -> bool {
    ["1", "on", "yes", "y", "true"].contains(&value.trim().to_ascii_lowercase().as_str())
}

/// Processor names of build systems, oldest first within a vendor, with what
/// each adds to the one it builds on (what `gcc -march=NAME -dM -E` of GCC 13.3 defines).
/// `(names, base, features)`.
const CPUS: &[(&[&str], &str, &[&str])] = &[
    (&["prescott", "nocona"], "", &["sse3"]),
    (&["core2"], "prescott", &["ssse3"]),
    (&["penryn", "dunnington"], "core2", &["sse41"]),
    (&["nehalem", "corei7"], "penryn", &["sse42", "popcnt"]),
    (&["westmere"], "nehalem", &["pclmulqdq"]),
    (&["sandybridge", "corei7-avx"], "westmere", &["avx"]),
    (&["ivybridge"], "sandybridge", &["f16c"]),
    (&["haswell"], "ivybridge", &["avx2", "fma", "bmi1", "bmi2", "lzcnt", "movbe"]),
    (&["broadwell"], "haswell", &["adx"]),
    (&["skylake"], "broadwell", &["xsavec"]),
    (&["skylakex", "skx", "skylake-avx512", "skylake_avx512"], "skylake", &["avx512f", "avx512cd", "avx512bw", "avx512dq", "avx512vl", "clwb"]),
    (&["cooperlake"], "skylakex", &["avx512vnni", "avx512bf16"]),
    (&["icelake", "icelakeserver", "icelake-server"], "skylakex", &["avx512vnni", "avx512vbmi", "vaes", "vpclmulqdq"]),
    (&["sapphirerapids"], "icelake", &["avx512bf16", "avx512fp16", "amxtile"]),
    (&["barcelona"], "prescott", &["sse4a", "popcnt", "lzcnt"]),
    (&["bulldozer"], "barcelona", &["ssse3", "sse41", "sse42", "pclmulqdq", "avx", "fma4", "xop"]),
    (&["piledriver", "steamroller"], "bulldozer", &["fma", "f16c", "bmi1"]),
    (&["excavator"], "piledriver", &["avx2", "bmi2", "movbe"]),
    (&["zen", "znver1"], "haswell", &["sse4a", "adx", "xsavec"]),
    (&["zen2", "znver2"], "zen", &["clwb"]),
    (&["zen3", "znver3"], "zen2", &["vaes", "vpclmulqdq"]),
    (&["zen4", "znver4"], "zen3", &["avx512f", "avx512cd", "avx512bw", "avx512dq", "avx512vl", "avx512vnni", "avx512bf16", "avx512vbmi"]),
];

fn cpu(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    CPUS.iter().position(|c| c.0.contains(&n.as_str()))
}

fn requirements(index: usize) -> BTreeSet<&'static str> {
    let (_, base, adds) = CPUS[index];
    let mut set = if base.is_empty() { BTreeSet::new() } else { requirements(cpu(base).expect("a base names a row")) };
    set.extend(adds.iter().copied());
    set
}

/// The row of the most capable known processor whose features are all in `have`.
fn kind(have: &BTreeSet<String>) -> Option<usize> {
    let names: Vec<String> = CPUS.iter().map(|c| c.0[0].to_string()).collect();
    best_cpu(names.iter(), have).and_then(|n| cpu(n))
}

/// The most capable of `offered` that a CPU with `have` can run.
fn best_cpu<'a>(offered: impl Iterator<Item = &'a String>, have: &BTreeSet<String>) -> Option<&'a String> {
    offered
        .filter_map(|n| {
            let need = requirements(cpu(n)?);
            need.iter().all(|f| have.contains(*f)).then_some((need.len(), cpu(n)?, n))
        })
        .max_by_key(|(count, row, _)| (*count, usize::MAX - *row))
        .map(|(_, _, n)| n)
}

// ---------------------------------------------------------------------------
// The checkout
// ---------------------------------------------------------------------------

struct Source {
    /// Path below the root of the search, `/`-separated.
    path: String,
    depth: usize,
    text: String,
}

fn is_cmake(path: &str) -> bool {
    path.rsplit('/').next() == Some("CMakeLists.txt") || path.ends_with(".cmake")
}

fn is_make(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("Makefile") || name.starts_with("makefile") || name == "GNUmakefile" || name.ends_with(".mk")
}

fn is_code(path: &str) -> bool {
    [".c", ".h", ".cc", ".cpp", ".hpp", ".cxx"].iter().any(|e| path.ends_with(e))
}

/// Sources of an assembler with a language of its own (NASM, YASM), which
/// never pass through SWARog.
fn is_nasm(path: &str) -> bool {
    path.ends_with(".asm")
}

/// Sources of the GNU assembler, which SWARog's assembler reads.
fn is_gas(path: &str) -> bool {
    path.ends_with(".S") || path.ends_with(".s")
}

/// The files of a tree that are worth reading.
struct Walk {
    /// `(not a build file, path, depth, full path, bytes)`
    found: Vec<(bool, String, usize, std::path::PathBuf, u64)>,
    /// A limit was reached.
    cut: bool,
    /// Directories that were opened; the tests look at it.
    #[cfg_attr(not(test), allow(dead_code))]
    opened: usize,
}

/// Breadth first, names sorted; `.git` and links are passed by. A reached limit
/// ends all of it; what was found until then stays.
fn walk(root: &Path, limits: &Limits, start: Instant, source: fn(&str) -> bool) -> Walk {
    let mut opened = 0;
    let mut queue = VecDeque::from([(root.to_path_buf(), String::new(), 0)]);
    let (mut entries, mut cut) = (0usize, false);
    let mut found: Vec<(bool, String, usize, std::path::PathBuf, u64)> = Vec::new();
    let mut last = false;
    'walk: while let Some((dir, prefix, depth)) = queue.pop_front() {
        opened += 1;
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        let mut names = Vec::new();
        for e in list.flatten() {
            entries += 1;
            if entries > limits.entries || start.elapsed() > limits.time {
                cut = true;
                last = true;
                break;
            }
            names.push(e.file_name());
        }
        names.sort();
        for name in names {
            if start.elapsed() > limits.time {
                cut = true;
                break 'walk;
            }
            let Some(name) = name.to_str() else { continue };
            let full = dir.join(name);
            let Ok(m) = std::fs::symlink_metadata(&full) else { continue };
            let path = format!("{prefix}{name}");
            if m.is_dir() && name != ".git" {
                if depth < limits.depth {
                    queue.push_back((full, format!("{path}/"), depth + 1));
                } else {
                    cut = true;
                }
            } else if m.is_file() {
                let build = is_cmake(&path) || is_make(&path) || path == "configure" || path.ends_with("/configure") || (depth == 0 && !is_code(&path));
                if build || source(&path) {
                    found.push((!build, path, depth, full, m.len()));
                }
            }
        }
        if last {
            break;
        }
    }
    Walk { found, cut, opened }
}

/// `true`: a limit was reached. Build files first, so that a huge source tree
/// cannot use up the room before they are read.
fn read_tree(root: &Path, limits: &Limits) -> (Vec<Source>, bool) {
    let start = Instant::now();
    read_found(walk(root, limits, start, is_code), limits, start)
}

/// The assembly sources of a tree alone.
fn read_assembly(root: &Path, limits: &Limits) -> (Vec<Source>, bool) {
    let start = Instant::now();
    let mut w = walk(root, limits, start, |p| is_nasm(p) || is_gas(p));
    w.found.retain(|f| is_nasm(&f.1) || is_gas(&f.1));
    read_found(w, limits, start)
}

fn read_found(w: Walk, limits: &Limits, start: Instant) -> (Vec<Source>, bool) {
    let Walk { mut found, mut cut, .. } = w;
    found.sort_by_key(|f| (f.0, f.2));
    let mut out = Vec::new();
    let mut total = 0u64;
    for (_, path, depth, full, len) in found {
        if start.elapsed() > limits.time {
            cut = true;
            break;
        }
        if len > limits.file_bytes || total + len > limits.total_bytes {
            cut = true;
            continue;
        }
        let Ok(bytes) = std::fs::read(&full) else { continue };
        total += len;
        let text = String::from_utf8_lossy(&bytes).lines().map(|l| if l.len() > limits.line { "" } else { l }).collect::<Vec<_>>().join("\n");
        out.push(Source { path, depth, text });
    }
    (out, cut)
}

/// A name that may go into a request.
fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= NAME_MAX && !n.starts_with(|c: char| c.is_ascii_digit()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A file name as shown: a project chooses it.
fn shown(path: &str) -> String {
    path.chars().take(200).map(|c| if c.is_ascii_graphic() || c == ' ' || (c.is_alphanumeric()) { c } else { '?' }).collect()
}

fn lines(s: &Source) -> impl Iterator<Item = (u32, &str)> {
    s.text.lines().enumerate().map(|(i, l)| (i as u32 + 1, l))
}

fn item(field: &str, value: String, reason: &str, at: Option<(&str, u32)>) -> Item {
    Item { field: field.into(), value, reason: reason.into(), file: at.map(|a| shown(a.0)), line: at.map(|a| a.1) }
}

/// A switch of the project, with the value that leaves its code out.
struct Switch {
    name: String,
    value: String,
    file: String,
    line: u32,
}

/// Switches a CMake project declares: `option()`, `cmake_dependent_option()`,
/// wrappers named `*_option()` and `set(X ON CACHE BOOL ...)`. Those that
/// already leave their code out by default are not returned.
fn cmake_switches(files: &[Source]) -> Vec<Switch> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for f in files.iter().filter(|f| is_cmake(&f.path)) {
        let all: Vec<&str> = f.text.lines().collect();
        for (n, line) in lines(f) {
            let Some((command, args)) = line.trim_start().split_once('(') else { continue };
            let command = command.trim_end().to_ascii_lowercase();
            if command != "set" && !command.ends_with("option") {
                continue;
            }
            // The arguments may go on for some lines.
            let mut args = args.to_string();
            for next in all.iter().skip(n as usize).take(4) {
                if args.contains(')') {
                    break;
                }
                args.push('\n');
                args.push_str(next);
            }
            let words = cmake_words(&args);
            let word = |i: usize| words.get(i).map(String::as_str);
            let default = match command.as_str() {
                "set" if word(2) == Some("CACHE") && word(3) == Some("BOOL") => word(1).unwrap_or(""),
                "set" => continue,
                _ => word(2).unwrap_or("OFF"),
            };
            let Some(name) = words.first().filter(|n| name_ok(n)) else { continue };
            // A default that is worked out counts as unfavourable.
            let (left_out, value) = if says_no(name) { (truthy(default), "ON") } else { (falsy(default), "OFF") };
            if !left_out && out.len() < MAX_SWITCHES && seen.insert(name.clone()) {
                out.push(Switch { name: name.clone(), value: value.into(), file: f.path.clone(), line: n });
            }
        }
    }
    out
}

/// The words of a call `option(...)` in Meson's language: strings without their
/// quotes, names, and each of `( ) [ ] , :` alone. `true`: it is a string.
fn meson_words(text: &str) -> Vec<(String, bool, u32)> {
    let c: Vec<char> = text.chars().collect();
    let (mut i, mut line) = (0, 1u32);
    let mut out = Vec::new();
    while i < c.len() {
        let at = line;
        match c[i] {
            '#' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '\'' => {
                let long = c[i..].starts_with(&['\'', '\'', '\'']);
                i += if long { 3 } else { 1 };
                let mut word = String::new();
                while i < c.len() {
                    if if long { c[i..].starts_with(&['\'', '\'', '\'']) } else { c[i] == '\'' } {
                        break;
                    }
                    if c[i] == '\\' && !long && i + 1 < c.len() {
                        word.push(c[i]);
                        i += 1;
                    }
                    line += u32::from(c[i] == '\n');
                    word.push(c[i]);
                    i += 1;
                }
                i += if long { 3 } else { 1 };
                out.push((word, true, at));
            }
            x if x.is_ascii_alphanumeric() || x == '_' => {
                let mut word = String::new();
                while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_') {
                    word.push(c[i]);
                    i += 1;
                }
                out.push((word, false, at));
            }
            x => {
                line += u32::from(x == '\n');
                if !x.is_whitespace() {
                    out.push((x.to_string(), false, at));
                }
                i += 1;
            }
        }
    }
    out
}

/// Switches a Meson project declares: options of the type `boolean` and
/// `feature`, in `meson.options` or, for a Meson before 1.1, `meson_options.txt`
/// (<https://mesonbuild.com/Build-options.html>). Those that already leave
/// their code out by default, and those marked as deprecated, are not returned.
/// A list or a table there (`deprecated : ['x']`) is about some values only.
fn meson_switches(files: &[Source]) -> Vec<Switch> {
    let Some(f) = ["meson.options", "meson_options.txt"].iter().find_map(|n| files.iter().find(|f| f.path == *n)) else { return Vec::new() };
    let words = meson_words(&f.text);
    let is = |i: usize, w: &str| words.get(i).is_some_and(|x| !x.1 && x.0 == w);
    let mut out: Vec<Switch> = Vec::new();
    let mut seen = BTreeSet::new();
    for start in (0..words.len()).filter(|i| is(*i, "option") && is(i + 1, "(")) {
        let Some((name, true, line)) = words.get(start + 2) else { continue };
        let (mut kind, mut default, mut deprecated) = ("", "", false);
        let mut depth = 1;
        let mut i = start + 3;
        while depth > 0 && i < words.len() {
            match words[i].0.as_str() {
                "(" | "[" | "{" if !words[i].1 => depth += 1,
                ")" | "]" | "}" if !words[i].1 => depth -= 1,
                key if depth == 1 && !words[i].1 && is(i + 1, ":") => {
                    let value = words.get(i + 2).map_or("", |w| w.0.as_str());
                    match key {
                        "type" => kind = value,
                        "value" => default = value,
                        "deprecated" => deprecated = !["false", "[", "{"].contains(&value),
                        _ => {}
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let (on, off) = match kind {
            "boolean" => ("true", "false"),
            "feature" => ("enabled", "disabled"),
            _ => continue,
        };
        // Without a default a boolean is true and a feature `auto`.
        let (left_out, value) = if says_no(name) { (default == on || (kind == "boolean" && default.is_empty()), on) } else { (default == off, off) };
        if !deprecated && !left_out && name_ok(&name.replace('-', "_")) && out.len() < MAX_SWITCHES && seen.insert(name.clone()) {
            out.push(Switch { name: name.clone(), value: value.into(), file: f.path.clone(), line: *line });
        }
    }
    out
}

/// Whether a switch is about the project's assembly as a whole, and not about
/// a test of it.
fn about_assembly(name: &str) -> bool {
    has_part(name, &["ASM", "ASSEMBLY", "ASSEMBLER", "NASM", "YASM"])
        && feature_of(name).is_none()
        && !has_part(name, &["TEST", "TESTS", "TESTING", "CHECK", "BENCH", "BENCHMARK", "DEBUG", "DOC", "DOCS", "INLINE"])
}

/// A name that an assembly source gives to a function.
struct AsmName {
    /// The name, cut where a parameter of a macro (`%1`) stands for some of it.
    pieces: Vec<String>,
    /// Said by a macro that may add a prefix of the project and the name of
    /// the processor: `cglobal add` is `lib_add_avx2` in the program.
    by_macro: bool,
    gas: bool,
}

/// The names that assembly sources give to functions: `global x`, `.globl x`,
/// and macros whose name ends with `global`, as `cglobal` of the widely copied
/// `x86inc.asm`.
fn assembly_names(files: &[Source]) -> Vec<AsmName> {
    let mut out = Vec::new();
    for f in files {
        let gas = is_gas(&f.path);
        for line in f.text.lines() {
            let mut words = line.split(|c: char| c.is_whitespace() || c == ',' || c == ':').filter(|w| !w.is_empty());
            let Some(command) = words.next().map(str::to_ascii_lowercase) else { continue };
            let by_macro = !gas && command.ends_with("global") && command != "global";
            if !by_macro && !(if gas { [".globl", ".global"].contains(&command.as_str()) } else { command == "global" }) {
                continue;
            }
            let Some(name) = words.next().filter(|n| n.len() <= 200) else { continue };
            // `%1` and `%{1}`.
            let mut pieces = vec![String::new()];
            let mut rest = name;
            while let Some((before, after)) = rest.split_once('%') {
                pieces.last_mut().expect("one at least").push_str(before);
                pieces.push(String::new());
                rest = after.trim_start_matches(|c: char| c == '{' || c == '}' || c.is_ascii_digit());
            }
            pieces.last_mut().expect("one at least").push_str(rest);
            let said: usize = pieces.iter().map(String::len).sum();
            // Too little of it is written down to tell it from another one.
            let least = if pieces.len() > 1 { 8 } else { 4 };
            let plain = pieces.iter().all(|p| p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            if plain && said >= least && out.len() < 100_000 {
                out.push(AsmName { pieces, by_macro, gas });
            }
        }
    }
    out
}

impl AsmName {
    fn fits(&self, name: &str) -> bool {
        let Some((first, more)) = self.pieces.split_first() else { return false };
        let Some(mut rest) = name.strip_prefix(first.as_str()) else { return false };
        let Some((last, between)) = more.split_last() else { return rest.is_empty() };
        for p in between {
            let Some((_, after)) = rest.split_once(p.as_str()) else { return false };
            rest = after;
        }
        rest.ends_with(last.as_str())
    }

    /// Whether the function of a program has this name.
    fn is(&self, function: &str) -> bool {
        if self.fits(function) {
            return true;
        }
        if !self.by_macro {
            return false;
        }
        // Without the last part, the processor's, and without some of the first ones.
        let Some((without, _)) = function.rsplit_once('_') else { return false };
        [function, without].iter().any(|f| self.fits(f) || f.match_indices('_').any(|(i, _)| self.fits(&f[i + 1..])))
    }
}

/// Whether code that the scan refused comes from assembly that SWARog cannot
/// change: any of NASM, and of the GNU assembler when the build with SWARog
/// said that it left something there.
fn refused_in_assembly(root: &Path, note: &Note, limits: &Limits) -> bool {
    if note.refused.is_empty() {
        return false;
    }
    let names = assembly_names(&read_assembly(root, limits).0);
    names.iter().filter(|n| !n.gas || note.left_in_assembly).any(|n| note.refused.iter().any(|r| n.is(&r.function)))
}

/// Feature switches of `./configure`, read from its text (it is not run here).
/// `needs`: features the scan missed.
fn configure_switches(files: &[Source], have: &BTreeSet<String>, needs: &BTreeSet<String>) -> Vec<Switch> {
    let Some(script) = files.iter().find(|s| s.path == "configure") else { return Vec::new() };
    // autoconf's scripts take the opposite of every name they know.
    let any_name = script.text.contains("--disable-*)");
    let mut found: BTreeMap<String, (bool, u32)> = BTreeMap::new();
    let mut order = Vec::new();
    for (n, line) in lines(script) {
        for (prefix, off) in [("--disable-", true), ("--enable-", false)] {
            for part in line.split(prefix).skip(1) {
                let name = part.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).next().unwrap_or("").trim_end_matches('-');
                if found.len() >= MAX_SWITCHES || !name_ok(&name.replace('-', "_")) || says_no(name) || feature_of(name).is_none_or(|f| have.contains(&f)) {
                    continue;
                }
                let e = found.entry(name.to_string()).or_insert_with(|| {
                    order.push(name.to_string());
                    (false, n)
                });
                e.0 |= off;
            }
        }
    }
    // `--disable-x` in a help text means that x is on. `--enable-x` does not
    // say what the default is: only for what the scan missed.
    order.retain(|name| found[name].0 || (any_name && feature_of(name).is_some_and(|f| needs.contains(&f))));
    order.into_iter().map(|name| Switch { value: String::new(), file: script.path.clone(), line: found[&name].1, name }).collect()
}

/// Feature switches that are make variables. The value that leaves the code
/// out is the one the Makefile's own test asks for; two tests that ask for
/// different values, or none that can be read, give no switch.
fn make_switches(files: &[Source], have: &BTreeSet<String>) -> Vec<Switch> {
    struct Seen {
        /// Set to something that is not "off" (or worked out by the build).
        on: bool,
        values: BTreeSet<&'static str>,
        unclear: bool,
        file: String,
        line: u32,
    }
    let mut seen: BTreeMap<String, Seen> = BTreeMap::new();
    for f in files.iter().filter(|f| is_make(&f.path)) {
        for (n, line) in lines(f) {
            let l = line.trim();
            let l = l.strip_prefix("else ").unwrap_or(l).trim_start();
            // (variable, value it is set to) or (variable, value that leaves out).
            let mut note = |name: &str, set: Option<&str>, value: Option<&'static str>| {
                if !name_ok(name) || feature_of(name).is_none_or(|x| have.contains(&x)) || (seen.len() >= MAX_SWITCHES && !seen.contains_key(name)) {
                    return;
                }
                let e = seen.entry(name.to_string()).or_insert_with(|| Seen { on: false, values: BTreeSet::new(), unclear: false, file: f.path.clone(), line: n });
                match (set, value) {
                    (Some(v), _) => e.on |= !falsy(v),
                    (None, Some(v)) => {
                        e.values.insert(v);
                    }
                    (None, None) => e.unclear = true,
                }
            };
            if let Some((test, rest)) = l.split_once(' ').filter(|(t, _)| t.starts_with("if")) {
                let rest = rest.trim();
                let no = |name: &str| says_no(name);
                match test {
                    "ifdef" => note(rest, None, Some(if no(rest) { "1" } else { "" })),
                    "ifndef" if no(rest) => note(rest, None, Some("1")),
                    "ifeq" | "ifneq" => {
                        let Some((left, right)) = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')).and_then(|r| r.rsplit_once(',')) else { continue };
                        let Some(name) = left.trim().strip_prefix("$(").and_then(|v| v.strip_suffix(')')) else { continue };
                        note(name, None, value_against(right.trim(), no(name)));
                    }
                    _ => {}
                }
            } else if let Some(name) = assigned(line) {
                let value = line.split_once('=').map_or("", |x| x.1).split('#').next().unwrap_or("");
                note(name, Some(value), None);
            }
        }
    }
    seen.into_iter()
        .filter(|(name, s)| s.on != says_no(name) && !s.unclear && s.values.len() == 1)
        .map(|(name, s)| Switch { value: s.values.first().unwrap_or(&"").to_string(), name, file: s.file, line: s.line })
        .collect()
}

/// The word that leaves the code out, in the language of the word a Makefile
/// compares with: `1` and `0`, `yes` and `no`. `None`: not a plain switch.
fn value_against(word: &str, says_no: bool) -> Option<&'static str> {
    const PAIRS: &[(&str, &str)] = &[("1", "0"), ("yes", "no"), ("y", "n"), ("on", "off"), ("ON", "OFF"), ("true", "false")];
    if word.is_empty() {
        return Some(if says_no { "1" } else { "" });
    }
    PAIRS.iter().find(|p| p.0 == word || p.1 == word).map(|p| if says_no { p.0 } else { p.1 })
}

/// The first words of a CMake command's arguments; a quoted string is one.
fn cmake_words(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut chars = args.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' if quoted => {
                quoted = false;
                out.push(std::mem::take(&mut word));
            }
            '"' => quoted = true,
            ')' | '#' if !quoted => break,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
        if out.len() >= 4 {
            return out;
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// A switch in the sources a build may set.
struct MacroSwitch {
    name: String,
    /// The value that leaves the code out.
    value: u8,
    uses: usize,
    file: String,
    line: u32,
}

/// Names declared with `#ifndef X`, tested with `#if X` and about a feature
/// the CPU lacks. The best first: a feature the scan missed, then the most used.
fn macro_switches(files: &[Source], have: &BTreeSet<String>, needs: &BTreeSet<String>) -> Vec<MacroSwitch> {
    let directive = |line: &str| line.trim_start().strip_prefix('#').map(|l| l.trim().to_string());
    let mut declared: BTreeMap<String, MacroSwitch> = BTreeMap::new();
    for f in files.iter().filter(|f| is_code(&f.path)) {
        for (n, line) in lines(f) {
            let Some(d) = directive(line) else { continue };
            let Some(name) = d.strip_prefix("ifndef ").or_else(|| d.strip_prefix("if !defined(").map(|r| r.split(')').next().unwrap_or(""))) else { continue };
            let name = name.split_whitespace().next().unwrap_or("");
            if declared.len() >= MAX_SWITCHES || !name_ok(name) || feature_of(name).is_none_or(|feature| have.contains(&feature)) {
                continue;
            }
            let value = if says_no(name) {
                1
            } else if chooses_at_run_time(name) || has_part(name, &["ENABLE", "USE", "HAVE", "WITH"]) {
                0
            } else {
                continue;
            };
            declared.entry(name.to_string()).or_insert_with(|| MacroSwitch { name: name.to_string(), value, uses: 0, file: f.path.clone(), line: n });
        }
    }
    if declared.is_empty() {
        return Vec::new();
    }
    // One pass over the sources, however many names there are.
    for line in files.iter().filter(|f| is_code(&f.path)).flat_map(|f| f.text.lines()) {
        let Some(d) = directive(line).filter(|d| d.starts_with("if ") || d.starts_with("elif ")) else { continue };
        let words: BTreeSet<&str> = d.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).collect();
        for w in words {
            if let Some(m) = declared.get_mut(w) {
                m.uses += 1;
            }
        }
    }
    let mut out: Vec<MacroSwitch> = declared.into_values().filter(|m| m.uses > 0).collect();
    out.sort_by_key(|m| {
        let missed = feature_of(&m.name).is_some_and(|f| needs.contains(&f));
        (!missed, usize::MAX - m.uses, m.name.clone())
    });
    out
}

/// `VAR op ...` at the start of a line that is no recipe.
fn assigned(line: &str) -> Option<&str> {
    if line.starts_with('\t') {
        return None;
    }
    let l = line.trim_start();
    let l = l.strip_prefix("override ").or_else(|| l.strip_prefix("export ")).unwrap_or(l);
    let end = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    let rest = l[end..].trim_start();
    (end > 0 && ["=", ":=", "::=", "+=", "?="].iter().any(|op| rest.starts_with(op))).then(|| &l[..end])
}

/// A make variable that reaches the compiler's flags and that no Makefile sets
/// (a value on the command line would replace theirs).
fn flag_variable(files: &[Source]) -> Option<String> {
    let makefiles: Vec<&Source> = files.iter().filter(|f| is_make(&f.path)).collect();
    let set: BTreeSet<&str> = makefiles.iter().flat_map(|f| f.text.lines()).filter_map(assigned).collect();
    let mut used = BTreeSet::new();
    for line in makefiles.iter().flat_map(|f| f.text.lines()) {
        if assigned(line).is_some_and(|v| v.ends_with("CFLAGS") || v.ends_with("CPPFLAGS") || v == "FLAGS") {
            for part in line.split("$(").skip(1) {
                let Some((name, _)) = part.split_once(')') else { continue };
                if name_ok(name) && name.ends_with("FLAGS") && !set.contains(name) && !["CFLAGS", "CPPFLAGS", "CXXFLAGS", "LDFLAGS", "ASFLAGS"].contains(&name) {
                    used.insert(name.to_string());
                }
            }
        }
    }
    used.into_iter().next()
}

/// A variable a build is told the processor with.
struct CpuVariable {
    name: String,
    /// Names in the project's own spelling.
    offered: BTreeSet<String>,
    file: String,
    line: u32,
}

/// The variable that is compared with three or more processor names and that
/// the project expects from outside (`DEFINED X`, `ifdef X`, `X ?=`).
fn cpu_variable(files: &[Source], cmake: bool) -> Option<CpuVariable> {
    let ours: Vec<&Source> = files.iter().filter(|f| if cmake { is_cmake(&f.path) } else { is_make(&f.path) }).collect();
    let clean = |w: &str| w.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).to_string();
    let mut found: BTreeMap<String, CpuVariable> = BTreeMap::new();
    let mut from_outside = BTreeSet::new();
    for f in &ours {
        for (n, line) in lines(f) {
            let words: Vec<&str> = line.split_whitespace().collect();
            for w in words.windows(2) {
                if w[0].ends_with("DEFINED") || ["ifdef", "ifndef"].contains(&w[0]) {
                    from_outside.insert(clean(w[1]));
                }
            }
            if line.contains("?=") {
                from_outside.extend(assigned(line).map(str::to_string));
            }
            let mut pairs: Vec<(String, String)> = Vec::new();
            if cmake {
                for w in words.windows(3) {
                    if w[1] == "STREQUAL" {
                        pairs.push((clean(w[0]), clean(w[2])));
                    }
                }
            } else {
                for part in line.split("ifeq ($(").skip(1) {
                    if let Some((var, rest)) = part.split_once(')') {
                        pairs.push((var.to_string(), clean(rest.split(')').next().unwrap_or(""))));
                    }
                }
            }
            for (var, value) in pairs {
                if name_ok(&var) && cpu(&value).is_some() {
                    let e = found.entry(var.clone()).or_insert_with(|| CpuVariable { name: var, offered: BTreeSet::new(), file: f.path.clone(), line: n });
                    e.offered.insert(value);
                }
            }
        }
    }
    found
        .into_values()
        .filter(|v| v.offered.iter().filter_map(|n| cpu(n)).collect::<BTreeSet<_>>().len() >= 3 && from_outside.contains(&v.name))
        .max_by_key(|v| v.offered.len())
}

/// The directory below the root that holds the project, when the root holds
/// none: the shallowest `CMakeLists.txt` with `project()`, else `configure` or
/// a Makefile.
fn project_below_root(files: &[Source]) -> Option<(String, String, u32)> {
    const NOT_THE_PROJECT: &[&str] = &["test", "tests", "example", "examples", "doc", "docs", "third_party", "3rdparty", "extern", "external", "vendor", "deps", "contrib", "tools", "bench", "benchmark"];
    let candidate = |f: &&Source, kind: u8| -> Option<(u8, usize, bool, String, String, u32)> {
        let (dir, name) = f.path.rsplit_once('/')?;
        if dir.split('/').any(|p| NOT_THE_PROJECT.contains(&p.to_ascii_lowercase().as_str())) {
            return None;
        }
        let line = match kind {
            0 if name == "CMakeLists.txt" => lines(f).find(|(_, l)| l.trim_start().to_ascii_lowercase().replace(' ', "").starts_with("project("))?.0,
            1 if name == "configure" || name == "Makefile" => 1,
            _ => return None,
        };
        let usual = !["source", "src"].contains(&dir.rsplit('/').next().unwrap_or(dir));
        Some((kind, f.depth, usual, dir.to_string(), f.path.clone(), line))
    };
    for kind in [0, 1] {
        let mut all: Vec<_> = files.iter().filter_map(|f| candidate(&f, kind)).collect();
        all.sort();
        all.dedup_by(|a, b| a.3 == b.3);
        let Some(first) = all.first() else { continue };
        // Two directories of one rank: no way to choose.
        if all.get(1).is_some_and(|b| (b.1, b.2) == (first.1, first.2)) {
            return None;
        }
        return Some((first.3.clone(), first.4.clone(), first.5));
    }
    None
}

/// The configuration names a failed `./configure` asked to choose from.
fn configuration_names(log: &str) -> BTreeSet<String> {
    let asks = log.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("configuration") && (l.contains("no configuration") || l.contains("specify"))
    });
    if !asks {
        return BTreeSet::new();
    }
    log.lines()
        .filter(|l| l.len() < 512)
        .flat_map(|l| l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')))
        .filter(|w| cpu(w).is_some())
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------------------
// Downloads, from CMake's trace
// ---------------------------------------------------------------------------

/// The file `guest-build-c.sh` leaves when a CMake build fails.
const DOWNLOADS: &str = ".koval-downloads";
const DOWNLOADS_MAX_BYTES: u64 = 4 << 20;

/// Keywords of `FetchContent_Declare` and `ExternalProject_Add` that end the
/// list of addresses after `URL`.
fn keyword(word: &str) -> bool {
    word.len() > 2 && word.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// One traced command (`cmake --trace-format=json-v1`).
#[derive(Deserialize)]
struct Traced {
    cmd: String,
    args: Vec<String>,
    file: String,
    line: u32,
}

fn download_of(t: &Traced, external_project: bool) -> Option<Download> {
    let name = t.args.first()?.clone();
    let after = |key: &str| t.args.iter().position(|a| a == key).and_then(|i| t.args.get(i + 1)).filter(|v| !v.is_empty());
    let plain = |s: &str| s.len() <= 200 && !s.is_empty() && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-/".contains(&b));
    let (url, git, digest, git_ref) = if let Some(url) = after("GIT_REPOSITORY") {
        let tag = after("GIT_TAG").map(String::as_str);
        let commit = tag.and_then(|t| crate::fetched::digest_of("gitCommit", t));
        // Without GIT_TAG CMake takes `master`.
        let git_ref = if commit.is_some() { None } else { Some(tag.unwrap_or("master").to_string()).filter(|t| plain(t)) };
        (url.clone(), true, commit, git_ref)
    } else {
        let at = t.args.iter().position(|a| a == "URL")?;
        let urls: Vec<&String> = t.args[at + 1..].iter().take_while(|a| !keyword(a)).collect();
        // A file or directory of the project is no download.
        let url = urls.iter().find(|u| crate::fetched::check_address(u).is_ok()).or_else(|| urls.iter().find(|u| u.contains("://")))?;
        let digest = after("URL_HASH").and_then(|h| h.split_once('=')).and_then(|(a, d)| crate::fetched::digest_of(&a.to_ascii_lowercase(), d));
        (url.to_string(), false, digest, None)
    };
    let no_extract = after("DOWNLOAD_NO_EXTRACT").is_some_and(|v| truthy(v));
    let problem = if external_project {
        Some("external_project")
    } else if no_extract {
        Some("no_extract")
    } else if crate::fetched::check_address(&url).is_err() {
        Some("address")
    } else if !git && url.to_ascii_lowercase().ends_with(".zip") {
        Some("zip")
    } else if digest.is_none() {
        Some(if git { "no_commit" } else { "no_digest" })
    } else {
        None
    };
    // The name has to pass as one of the table; the address is only shown when it cannot.
    let entry = serde_json::json!({ "fetch": [{ "name": name, "git": "https://example.com/x", "commit": "0".repeat(40) }] });
    crate::fetched::parse(&toml::to_string(&entry).ok()?).ok()?;
    let file = t.file.split_once("/in/src/").map(|(_, f)| shown(f));
    Some(Download {
        name,
        // An address that can stand in the table is kept to the letter; another one is only shown.
        url: if crate::fetched::check_address(&url).is_ok() { url.clone() } else { shown(&koval_provenance::statement::without_credentials(url.split(['?', '#']).next().unwrap_or(""))) },
        git,
        digest,
        git_ref,
        problem: problem.map(str::to_string),
        patched: t.args.iter().any(|a| a == "PATCH_COMMAND"),
        line: file.is_some().then_some(t.line),
        file,
    })
}

/// What CMake would have downloaded: every declared content that was then asked
/// for, by its first declaration (the one CMake takes), and external projects.
fn downloads_of(trace: &str) -> Vec<Download> {
    let all: Vec<Traced> = trace.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let is = |t: &Traced, name: &str| t.cmd.trim_start_matches('_').eq_ignore_ascii_case(name);
    let asked: BTreeSet<String> = all.iter().filter(|t| is(t, "FetchContent_Populate")).filter_map(|t| t.args.first()).map(|n| n.to_ascii_lowercase()).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for t in &all {
        // With the details in the call itself CMake looks at no setting from outside
        // (3.31, FetchContent.cmake, `__FetchContent_Populate`: `if(ARGN)`).
        let direct = is(t, "FetchContent_Populate") && t.args.iter().any(|a| a == "URL" || a == "GIT_REPOSITORY");
        let external = direct || is(t, "ExternalProject_Add");
        let Some(name) = t.args.first().map(|n| n.to_ascii_lowercase()) else { continue };
        if !(external || (is(t, "FetchContent_Declare") && asked.contains(&name))) || !seen.insert(name) {
            continue;
        }
        if let Some(d) = download_of(t, external).filter(|_| out.len() < crate::fetched::MAX_ENTRIES) {
            out.push(d);
        }
    }
    out
}

/// Keeps what a failed build in the VM wanted to download.
pub fn note_downloads(meta_dir: &Path, out_dir: &Path) {
    use std::io::Read;
    let path = out_dir.join(DOWNLOADS);
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return;
    }
    let mut text = Vec::new();
    if std::fs::File::open(&path).and_then(|f| f.take(DOWNLOADS_MAX_BYTES).read_to_end(&mut text)).is_ok() {
        let mut note = read_note(meta_dir);
        note.downloads = downloads_of(&String::from_utf8_lossy(&text));
        write_note(meta_dir, &note);
    }
}

/// Keeps the names of fetched git sources whose submodules were left out.
pub fn note_bare(meta_dir: &Path, names: Vec<String>) {
    if !names.is_empty() {
        let mut note = read_note(meta_dir);
        note.bare = names;
        write_note(meta_dir, &note);
    }
}

// ---------------------------------------------------------------------------
// From facts to suggestions
// ---------------------------------------------------------------------------

struct Facts<'a> {
    job: &'a Job,
    /// The checkout, or the directory in it that is built.
    root: &'a Path,
    note: Note,
    /// The log of a failed build; `None` for a finished one.
    failed: Option<(&'a str, &'a str)>,
    /// Features of the CPU the build VM runs on.
    builder: BTreeSet<String>,
    limits: &'a Limits,
}

fn work_out(f: &Facts) -> Option<Suggestions> {
    look(f, &mut false)
}

/// [`work_out`]; `foreign_cpu` becomes true when the processor the project
/// builds for came from the build machine or does not fit the target, also
/// when nothing can be suggested against it.
fn look(f: &Facts, foreign_cpu: &mut bool) -> Option<Suggestions> {
    let config = crate::recipe::Files::new(read_toml(f.root), f.job.options.recipe.as_deref()).unwrap_or_default();
    let raw = config.text("c");
    let c = crate::options::c_table(raw).unwrap_or_default();
    let have: BTreeSet<String> = f.job.hardware.cpu.flags.iter().map(|x| norm(x)).collect();
    let source_dir = crate::options::source_dir(raw, &f.job.options).ok().flatten();
    let root = match &source_dir {
        Some(d) => d.in_checkout(f.root).ok()?,
        None => f.root.to_path_buf(),
    };
    let (files, mut incomplete) = read_tree(&root, f.limits);
    let mut items = Vec::new();

    let error = f.failed.map(|(e, _)| e);
    if error.is_some_and(|e| e.starts_with("No supported project found")) && source_dir.is_none() {
        if let Some((dir, file, line)) = project_below_root(&files) {
            items.push(item("source_dir", dir, "build_file_below_root", Some((&file, line))));
        }
    }
    let cmake = files.iter().any(|s| s.depth == 0 && s.path == "CMakeLists.txt");
    // In the order in which a build looks for them (`detect` of the C plugin).
    let meson = !cmake && files.iter().any(|s| s.depth == 0 && s.path == "meson.build");
    let configure = !cmake && !meson && files.iter().any(|s| s.depth == 0 && s.path == "configure");

    // The processor: a name the build machine would choose must not go silently.
    let mut cpu_named = false;
    if let Some(v) = cpu_variable(&files, cmake).filter(|_| !meson) {
        let cmake_prefix = format!("-D{}=", v.name);
        let make_prefix = format!("{}=", v.name);
        let chosen = f.job.cmake_args.iter().flatten().chain(&c.cmake_args).find_map(|a| a.strip_prefix(&cmake_prefix).map(str::to_string))
            .or_else(|| f.job.options.make_args.iter().chain(&c.make_args).find_map(|a| a.strip_prefix(&make_prefix).map(str::to_string)));
        let runs = |n: &str| cpu(n).is_none_or(|i| requirements(i).iter().all(|r| have.contains(*r)));
        let wrong = match &chosen {
            Some(name) => !runs(name),
            None => !f.builder.is_empty() && best_cpu(v.offered.iter(), &f.builder) != best_cpu(v.offered.iter(), &have),
        };
        *foreign_cpu |= wrong;
        if wrong {
            if let Some(best) = best_cpu(v.offered.iter(), &have) {
                let at = Some((v.file.as_str(), v.line));
                let reason = if chosen.is_some() { "wrong_cpu" } else { "cpu_variable" };
                items.push(match cmake {
                    true => item("cmake_args", format!("-D{}={best}", v.name), reason, at),
                    false => item("make_args", format!("{}={best}", v.name), reason, at),
                });
                cpu_named = true;
            }
        }
    }

    // What the scan refused.
    if error.is_some() && !f.note.needs.is_empty() && !cpu_named {
        if cmake || meson {
            let (field, switches) = if cmake { ("cmake_args", cmake_switches(&files)) } else { ("meson_args", meson_switches(&files)) };
            incomplete |= switches.len() >= MAX_SWITCHES;
            let of_features: Vec<_> = switches.iter().filter(|o| feature_of(&o.name).is_some_and(|x| !have.contains(&x))).collect();
            if !of_features.is_empty() {
                let choosing = switches.iter().filter(|o| feature_of(&o.name).is_none() && chooses_at_run_time(&o.name)).map(|o| ("dispatch_switch", o));
                for (reason, o) in choosing.chain(of_features.into_iter().map(|o| ("feature_switch", o))) {
                    items.push(item(field, format!("-D{}={}", o.name, o.value), reason, Some((&o.file, o.line))));
                }
            }
            // No switch is about what the scan missed: one for all the assembly.
            let answered = switches.iter().any(|o| feature_of(&o.name).is_some_and(|x| f.note.needs.contains(&x)));
            let of_assembly: Vec<_> = switches.iter().filter(|o| meson && about_assembly(&o.name)).collect();
            if !answered && !of_assembly.is_empty() && refused_in_assembly(&root, &f.note, f.limits) {
                items.extend(of_assembly.into_iter().map(|o| item(field, format!("-D{}={}", o.name, o.value), "assembly_switch", Some((&o.file, o.line)))));
            }
        } else {
            let mut answered = BTreeSet::new();
            if configure {
                for o in configure_switches(&files, &have, &f.note.needs) {
                    answered.extend(feature_of(&o.name));
                    items.push(item("configure_args", format!("--disable-{}", o.name), "feature_switch", Some((&o.file, o.line))));
                }
            } else {
                for o in make_switches(&files, &have) {
                    answered.extend(feature_of(&o.name));
                    items.push(item("make_args", format!("{}={}", o.name, o.value), "feature_switch", Some((&o.file, o.line))));
                }
            }
            // No switch of the build is about what the scan missed: one in the
            // sources, through a variable for flags (which carries one
            // definition: a value has no spaces).
            if answered.is_disjoint(&f.note.needs) {
                if let (Some(m), Some(variable)) = (macro_switches(&files, &have, &f.note.needs).first(), flag_variable(&files)) {
                    items.push(item("make_args", format!("{variable}=-D{}={}", m.name, m.value), "feature_switch", Some((&m.file, m.line))));
                }
            }
        }
    }

    // ./configure wants to be told what to build, or was told wrong.
    if configure {
        let word = f.job.options.configure_args.iter().chain(&c.configure_args).find(|a| !a.starts_with('-'));
        let wrong = word.is_some_and(|w| match cpu(w) {
            Some(i) => !requirements(i).iter().all(|r| have.contains(*r)),
            // The word by which build systems ask the build machine.
            None => w == "auto" && !f.builder.is_empty() && kind(&f.builder) != kind(&have),
        });
        *foreign_cpu |= wrong;
        // The names are those that ./configure itself printed; without them
        // there is nothing to suggest.
        let names = f.failed.filter(|_| wrong || word.is_none()).map(|(_, log)| configuration_names(log)).unwrap_or_default();
        let reason = if wrong { "wrong_cpu" } else { "configuration_name" };
        if names.len() >= 3 {
            if let Some(best) = best_cpu(names.iter(), &have) {
                items.retain(|i| i.reason != "feature_switch");
                items.push(item("configure_args", best.clone(), reason, None));
            }
        }
    }

    // A program without its own library: build the library into it.
    if let Some((_, library)) = f.note.missing.first() {
        let stem = library.strip_prefix("lib").and_then(|l| l.split(".so").next()).unwrap_or("");
        let builds_it = !stem.is_empty()
            && files.iter().filter(|s| is_cmake(&s.path)).flat_map(|s| s.text.lines()).any(|l| {
                let w = cmake_words(l.split_once('(').map_or("", |x| x.1));
                let command = l.trim_start().to_ascii_lowercase();
                (["project", "add_library"].iter().any(|c| command.starts_with(c)) && w.first().is_some_and(|n| n == stem))
                    || w.windows(2).any(|p| p[0] == "OUTPUT_NAME" && p[1] == stem)
                    || (command.contains("output_name") && l.split_whitespace().any(|x| x.trim_end_matches(')') == stem))
            });
        if builds_it {
            for o in cmake_switches(&files).iter().filter(|o| has_part(&o.name, &["SHARED"])) {
                items.push(item("cmake_args", format!("-D{}={}", o.name, o.value), "library_not_returned", Some((&o.file, o.line))));
            }
        }
    }

    // Evidence below a source_dir is named from the repository's root.
    if let Some(d) = &source_dir {
        for i in &mut items {
            i.file = i.file.take().map(|p| format!("{}/{p}", d.path));
        }
    }
    // The project's own submodules, named from the root in any case.
    items.extend(submodules_item(f, &config));
    incomplete |= items.len() > MAX_ITEMS;
    // What the job's own table names already is not suggested again.
    let mut named = crate::fetched::parse(config.text("fetch")).unwrap_or_default();
    let mut downloads = if error.is_some() { f.note.downloads.clone() } else { Vec::new() };
    downloads.retain(|d| !named.iter().any(|n| n.name.eq_ignore_ascii_case(&d.name)));
    let bare = if error.is_some() { f.note.bare.clone() } else { Vec::new() };
    let to_say = !downloads.is_empty() || !bare.is_empty();
    if items.is_empty() && !to_say {
        return None;
    }
    let (items, request) = match request_with(f.job, &c, items) {
        Some(found) => found,
        None if !to_say => return None,
        None => (Vec::new(), own_request(f.job)),
    };
    let mut tables = crate::recipe::tables_for(&config, &request.cmake_args, &request.options);
    if !downloads.is_empty() {
        // The recipe's table takes the place of the whole one: with what is there.
        named.extend(downloads.iter().filter(|d| d.problem.is_none()).filter_map(|d| {
            Some(schema::plan::FetchedSource { name: d.name.clone(), url: d.url.clone(), digest: d.digest.clone()?, subdir: None })
        }));
        // Without tables no recipe may be written (`recipe::tables_for`).
        if !named.is_empty() && tables.is_object() {
            tables["fetch"] = named.iter().map(crate::fetched::as_table).collect();
        }
    }
    Some(Suggestions {
        proven: false,
        project: f.job.project.clone(),
        git_ref: f.job.git_ref.clone(),
        items,
        recipe: crate::recipe::used(&f.job.options),
        tables,
        downloads,
        without_submodules: bare,
        request,
        refused: f.note.refused.clone(),
        incomplete,
    })
}

/// The option that fetches the project's submodules, when its build failed and
/// one of their directories was empty.
fn submodules_item(f: &Facts, config: &crate::recipe::Files) -> Option<Item> {
    if !f.note.failed || f.failed.is_none() || submodules_asked(f.job, config) {
        return None;
    }
    let (_, line) = crate::submodules::not_fetched(f.root).into_iter().next()?;
    Some(item("submodules", "true".into(), "submodules_not_fetched", Some((".gitmodules", line))))
}

/// For a project of another language than C: submodules are fetched for every
/// one; the other options here are those of C and C++.
fn only_submodules(f: &Facts) -> Option<Suggestions> {
    let config = crate::recipe::Files::new(read_toml(f.root), f.job.options.recipe.as_deref()).ok()?;
    let (items, request) = request_with(f.job, &Default::default(), vec![submodules_item(f, &config)?])?;
    let mut tables = crate::recipe::tables_for(&config, &[], &request.options);
    if let Some(t) = tables.as_object_mut() {
        t.remove("c");
    }
    Some(Suggestions {
        proven: false,
        project: f.job.project.clone(),
        git_ref: f.job.git_ref.clone(),
        items,
        recipe: crate::recipe::used(&f.job.options),
        tables,
        downloads: Vec::new(),
        without_submodules: Vec::new(),
        request,
        refused: Vec::new(),
        incomplete: false,
    })
}

/// Whether the job said something about submodules, or the file that decides it
/// asks for them.
fn submodules_asked(job: &Job, config: &crate::recipe::Files) -> bool {
    job.options.submodules.is_some() || crate::submodules::parse_source_cfg(config.text("source"), crate::submodules::max_depth()).is_ok_and(|c| c.submodules)
}

fn read_toml(root: &Path) -> String {
    crate::worker::read_project_file(&root.join("koval.toml")).ok().flatten().unwrap_or_default()
}

/// The name a `-DNAME=`, `VAR=` or bare argument is about.
fn name_of(arg: &str) -> &str {
    arg.trim_start_matches("-D").split(['=', ':']).next().unwrap_or(arg)
}

/// What the job itself asked for.
fn own_request(job: &Job) -> Request {
    Request { cmake_args: job.cmake_args.clone().unwrap_or_default(), options: BuildOptions { recipe: None, ..job.options.clone() }, binary: job.binary.clone(), target: job.target.clone() }
}

/// The job's request with the items that pass the checks of a request; an item
/// about a name the person or `koval.toml` already gave is dropped.
fn request_with(job: &Job, c: &crate::options::CTable, items: Vec<Item>) -> Option<(Vec<Item>, Request)> {
    let mut request = own_request(job);
    let mut kept = Vec::new();
    for i in items {
        if kept.len() >= MAX_ITEMS {
            break;
        }
        let mut next = request.clone();
        if i.reason == "wrong_cpu" {
            // In the place of the person's own value. One of koval.toml stays:
            // a request cannot change it.
            let same = |a: &String| name_of(a) == name_of(&i.value) || (i.field == "configure_args" && (cpu(a).is_some() || a == "auto"));
            next.cmake_args.retain(|a| i.field != "cmake_args" || !same(a));
            next.options.make_args.retain(|a| i.field != "make_args" || !same(a));
            next.options.configure_args.retain(|a| i.field != "configure_args" || !same(a));
        }
        // `--enable-x` and `--disable-x` are about one x.
        let feature = |a: &str| ["--enable-", "--disable-"].iter().find_map(|p| a.strip_prefix(p)).map(|n| n.split('=').next().unwrap_or(n).to_string());
        let taken = |a: &[String], b: &[String]| a.iter().chain(b).any(|x| name_of(x) == name_of(&i.value));
        let ok = match i.field.as_str() {
            "cmake_args" if !taken(&next.cmake_args, &c.cmake_args) => {
                next.cmake_args.push(i.value.clone());
                crate::backend::c::validate_cmake_args(&next.cmake_args).is_ok()
            }
            "make_args" if !taken(&next.options.make_args, &c.make_args) => {
                next.options.make_args.push(i.value.clone());
                true
            }
            "configure_args"
                if match feature(&i.value) {
                    Some(x) => next.options.configure_args.iter().chain(&c.configure_args).all(|a| feature(a).as_ref() != Some(&x)),
                    None => c.configure_args.iter().all(|a| a.starts_with('-')),
                } =>
            {
                next.options.configure_args.push(i.value.clone());
                true
            }
            "meson_args" if !taken(&next.options.meson_args, &c.meson_args) => {
                next.options.meson_args.push(i.value.clone());
                true
            }
            "submodules" if next.options.submodules.is_none() => {
                next.options.submodules = Some(true);
                true
            }
            "source_dir" if next.options.source_dir.is_none() => {
                next.options.source_dir = Some(i.value.clone());
                true
            }
            _ => false,
        };
        // Never anything about the check itself.
        if ok && crate::options::validate(&next.options, next.binary.as_deref()).is_ok() {
            request = next;
            kept.push(i);
        }
    }
    (!kept.is_empty()).then_some((kept, request))
}

impl Suggestions {
    /// The English paragraph for `error_msg`. `koval` says the same from the
    /// fields, in the person's language.
    pub fn text(&self) -> String {
        let mut t = match self.items.is_empty() {
            true if self.downloads.is_empty() => format!("{PREFIX} to look at a source of [[fetch]]:"),
            true => format!("{PREFIX} to name what the build downloads (the build machine has no network):"),
            false => format!("{PREFIX} to build again with these options (not proven until such a build passes):"),
        };
        for d in &self.downloads {
            t.push_str(&format!("\n  [[fetch]] {} {}  # {}", d.name, d.url, d.digest.as_deref().filter(|_| d.problem.is_none()).or(d.problem.as_deref()).unwrap_or("")));
        }
        for name in &self.without_submodules {
            t.push_str(&format!("\n  {name} has git submodules, which are not fetched: their directories were empty"));
        }
        for i in &self.items {
            t.push_str(&format!("\n  {} {}  # {}", i.field, i.value, i.reason));
            if let (Some(f), Some(n)) = (&i.file, i.line) {
                t.push_str(&format!(", {f}:{n}"));
            }
        }
        t
    }
}

// ---------------------------------------------------------------------------
// What the worker calls
// ---------------------------------------------------------------------------

fn read_note(meta_dir: &Path) -> Note {
    std::fs::read(meta_dir.join(NOTE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_note(meta_dir: &Path, note: &Note) {
    if std::fs::create_dir_all(meta_dir).is_ok() {
        if let Ok(text) = serde_json::to_vec(note) {
            std::fs::write(meta_dir.join(NOTE), text).ok();
        }
    }
}

/// Keeps that the first build of a job ended with an error of its own.
pub fn note_failed(meta_dir: &Path) {
    let mut note = read_note(meta_dir);
    note.failed = true;
    write_note(meta_dir, &note);
}

/// Keeps that the build with SWARog left something in assembly files.
pub fn note_left_in_assembly(meta_dir: &Path) {
    let mut note = read_note(meta_dir);
    note.left_in_assembly = true;
    write_note(meta_dir, &note);
}

/// Keeps what the first scan found and nothing accepted.
pub fn note_scan(meta_dir: &Path, remaining: &[ScanResult]) {
    let mut note = read_note(meta_dir);
    let bad = || remaining.iter().filter(|r| r.outside > 0);
    note.needs = bad().flat_map(|r| r.by_needs.keys()).flat_map(|k| k.split('+')).map(norm).collect();
    note.refused.clear();
    for (r, v) in bad().flat_map(|r| r.violations.iter().map(move |v| (r, v))) {
        let one = Refused { file: shown(&r.file), function: shown(v.function.as_deref().unwrap_or("?")), needs: v.needs.join("+") };
        if note.refused.len() < MAX_REFUSED && !note.refused.contains(&one) {
            note.refused.push(one);
        }
    }
    write_note(meta_dir, &note);
}

/// The suggestions after the refused first build, as lines for the log of a
/// job that goes on with a rebuild (which can take long and may still pass).
pub fn before_rebuild(job: &Job, checkout: &Path, meta_dir: &Path) -> Vec<Said> {
    if !crate::backend::takes_build_options(checkout) {
        return Vec::new();
    }
    let facts = Facts { job, root: checkout, note: read_note(meta_dir), failed: Some(("", "")), builder: builder_features(), limits: &LIMITS };
    let Some(s) = work_out(&facts) else { return Vec::new() };
    let mut lines: Vec<Said> = vec!["the plain build has instructions the target CPU cannot execute; Koval now builds again with SWARog. If that does not pass, these options may help (not proven until a build with them passes)".into()];
    lines.extend(s.items.iter().map(|i| format!("  {} {}", i.field, i.value).into()));
    lines
}

/// The metadata as it is signed: without the suggestions, which are unproven
/// advice and not a fact about the build, and without the translations, which
/// say nothing that the English does not.
pub fn for_signing(metadata: &str) -> Option<serde_json::Value> {
    let mut doc: serde_json::Value = serde_json::from_str(metadata).ok()?;
    if let Some(members) = doc.as_object_mut() {
        members.remove("suggestions");
        members.remove("texts");
    }
    Some(doc)
}

/// The metadata of a cached build for another job: the request to repeat is
/// this job's (its address and ref may be written otherwise).
pub fn for_job(metadata: Option<String>, job: &Job) -> Option<String> {
    let metadata = metadata?;
    let Ok(mut doc) = serde_json::from_str::<serde_json::Value>(&metadata) else { return Some(metadata) };
    if !doc["suggestions"].is_object() {
        return Some(metadata);
    }
    // The other job said with a recipe what this one says with options, or the
    // other way round: its request is no advice for this one.
    let recipe = crate::recipe::used(&job.options).map_or(serde_json::Value::Null, |r| serde_json::json!(r));
    if doc["suggestions"]["recipe"] != recipe {
        doc.as_object_mut()?.remove("suggestions");
        return Some(doc.to_string());
    }
    doc["suggestions"]["project"] = job.project.as_str().into();
    doc["suggestions"]["git_ref"] = job.git_ref.as_str().into();
    Some(doc.to_string())
}

/// The C toolchain's own run-time libraries, which every Linux system with a
/// compiler's programs has.
fn of_the_toolchain(library: &str) -> bool {
    const SYSTEM: &[&str] = &["libc.so", "libm.so", "libmvec.so", "libanl.so", "libpthread.so", "libdl.so", "librt.so", "libutil.so", "libresolv.so", "libcrypt.so", "libgcc_s.so", "libstdc++.so", "libgomp.so", "libatomic.so", "ld-linux"];
    SYSTEM.iter().any(|s| library.starts_with(s))
}

/// `(file, soname, needed)` of one ELF file.
type Dynamic = (String, Option<String>, Vec<String>);

/// Libraries the returned files need and the result does not hold.
fn missing_libraries(dynamic: &[Dynamic]) -> Vec<(String, String)> {
    let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
    let held: BTreeSet<String> = dynamic.iter().flat_map(|(f, soname, _)| [Some(base(f)), soname.clone()]).flatten().collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for (file, _, needed) in dynamic {
        for l in needed {
            if out.len() < 16 && !of_the_toolchain(l) && !held.contains(l) && !out.iter().any(|o| &o.1 == l) {
                out.push((shown(file), shown(l)));
            }
        }
    }
    out
}

/// Looks at the returned files (in the child process, as the scan does).
pub fn note_outputs(meta_dir: &Path, out_dir: &Path) {
    let question = crate::isaguard::Question::Dynamic;
    match crate::isaguard::ask::<Vec<Dynamic>>(out_dir, &question) {
        Ok(dynamic) => {
            let mut note = read_note(meta_dir);
            note.missing = missing_libraries(&dynamic);
            write_note(meta_dir, &note);
        }
        Err(e) => tracing::warn!("libraries of the returned files not looked at: {e}"),
    }
}

/// What every returned x86 ELF file links with (runs in the child
/// process).
pub fn dynamic_of(dir: &Path) -> Result<Vec<Dynamic>, String> {
    let mut out = Vec::new();
    for name in crate::outputs::files(dir)? {
        let path = dir.join(&name);
        let small = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= crate::swarog::SCAN_MAX_FILE_BYTES);
        if !small {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if let Some(e) = swarog_doctor::elf::Elf::parse(&bytes) {
            out.push((name, e.soname, e.needed.into_iter().take(64).collect()));
        }
    }
    Ok(out)
}

/// The features of this machine's CPU, which the build VM shows its programs.
fn builder_features() -> BTreeSet<String> {
    let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    text.lines().find(|l| l.starts_with("flags")).and_then(|l| l.split_once(':')).map(|(_, f)| f.split_whitespace().map(norm).collect()).unwrap_or_default()
}

/// For a failed job: the suggestions, if there are any.
pub fn after_failure(job: &Job, checkout: &Path, meta_dir: &Path, artifacts_dir: &Path, error: &str) -> Option<Suggestions> {
    // Refused by KOVAL Guard: nothing was built, and no option changes that.
    if error.starts_with("KV-G") {
        return None;
    }
    if !checkout.is_dir() {
        return None;
    }
    let log = std::fs::read(crate::worker::job_log_path(artifacts_dir, &job.id)).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let facts = Facts { job, root: checkout, note: read_note(meta_dir), failed: Some((error, &log)), builder: builder_features(), limits: &LIMITS };
    if crate::backend::takes_build_options(checkout) { work_out(&facts) } else { only_submodules(&facts) }
}

/// For a finished job: warnings and suggestions added to its build metadata.
pub fn after_success(metadata: Option<String>, job: &Job, checkout: &Path, meta_dir: &Path) -> Option<String> {
    if !crate::backend::takes_build_options(checkout) {
        return metadata;
    }
    finished(metadata, job, checkout, read_note(meta_dir), builder_features())
}

fn finished(metadata: Option<String>, job: &Job, checkout: &Path, note: Note, builder: BTreeSet<String>) -> Option<String> {
    let (missing, bare) = (note.missing.clone(), note.bare.clone());
    let mut foreign_cpu = false;
    let found = look(&Facts { job, root: checkout, note, failed: None, builder, limits: &LIMITS }, &mut foreign_cpu);
    if missing.is_empty() && bare.is_empty() && found.is_none() && !foreign_cpu {
        return metadata;
    }
    let mut doc: serde_json::Value = metadata.as_deref().and_then(|m| serde_json::from_str(m).ok()).unwrap_or_else(|| serde_json::json!({ "schema": 1 }));
    let mut warnings: Vec<Said> = missing
        .iter()
        .map(|(file, library)| said!("Result note: {file} needs {library}, which is not in the result: it runs only where that library is installed", file, library))
        .collect();
    let mut notes: Vec<serde_json::Value> =
        missing.iter().map(|(file, library)| serde_json::json!({ "kind": "library_not_returned", "file": file, "library": library })).collect();
    for name in &bare {
        notes.push(serde_json::json!({ "kind": "submodules_not_fetched", "name": name }));
        warnings.push(said!("Result note: the source {name} of [[fetch]] has git submodules, which are not fetched: their directories were empty", name));
    }
    if foreign_cpu {
        notes.push(serde_json::json!({ "kind": "cpu_of_build_machine" }));
        warnings.push(said!("Result note: the project chooses its code by processor name, and the name was left to the build machine, whose CPU is of another kind than the target's, or does not fit the target"));
    }
    if !notes.is_empty() {
        doc["notes"] = notes.into();
    }
    if let Some(list) = doc["swarog"]["warnings"].as_array_mut() {
        list.extend(warnings.iter().map(|w| serde_json::json!(w)));
    } else {
        doc["warnings"] = serde_json::json!(warnings);
    }
    crate::said::add_texts(&mut doc, &warnings);
    if let Some(s) = found {
        doc["suggestions"] = serde_json::to_value(s).ok()?;
    }
    Some(doc.to_string())
}

#[cfg(test)]
#[path = "suggest_tests.rs"]
mod tests;
