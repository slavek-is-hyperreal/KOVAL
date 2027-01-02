//! The doctor's report: typed data, serialised as the JSON document and
//! formatted for people from the same data.

use crate::analyze::{self, Classes, FileAnalysis, GuardState, LIST_MAX};
use crate::closure::{self, Node, Role, Unresolved};
use crate::elf::Elf;
use crate::level2::ORIGIN;
use crate::rules::{self, Class};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    /// CPU name, profile path or `native`.
    pub name: String,
    /// `cpu` (LLVM `-march` name), `profile` (KOVAL hardware profile) or
    /// `native` (`/proc/cpuinfo` of this machine).
    pub source: &'static str,
    /// Probe flags the check uses.
    pub flags: Vec<String>,
}

impl Target {
    /// `--target`: a CPU name, `native`, or a path to a hardware profile
    /// (`*.json`).
    pub fn parse(s: &str) -> Result<Target, String> {
        if s.ends_with(".json") || Path::new(s).is_file() {
            let text = std::fs::read_to_string(s).map_err(|e| format!("{}: {}", s, e))?;
            let p: schema::HardwareProfile = serde_json::from_str(&text)
                .map_err(|e| format!("{}: not a hardware profile: {}", s, e))?;
            let mut flags = p.cpu.flags;
            flags.sort();
            flags.dedup();
            return Ok(Target {
                name: s.to_string(),
                source: "profile",
                flags,
            });
        }
        if s == "native" {
            let text = std::fs::read_to_string("/proc/cpuinfo")
                .map_err(|e| format!("/proc/cpuinfo: {}", e))?;
            let line = text
                .lines()
                .find(|l| l.starts_with("flags"))
                .ok_or("/proc/cpuinfo: no flags line")?;
            let mut flags: Vec<String> = line
                .split(':')
                .nth(1)
                .unwrap_or("")
                .split_whitespace()
                .map(String::from)
                .collect();
            flags.sort();
            flags.dedup();
            return Ok(Target {
                name: "native".into(),
                source: "native",
                flags,
            });
        }
        match crate::isa::cpu_flags(s) {
            Some(flags) => Ok(Target { name: s.to_string(), source: "cpu", flags }),
            None => Err(format!(
                "unknown target {:?}: give a CPU name ({}), `native`, or a hardware profile (.json)",
                s,
                crate::isa::CPU_NAMES.join(", ")
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FileReport {
    #[serde(flatten)]
    pub node: Node,
    /// Set when the file could not be analysed (then nothing else is).
    pub error: Option<String>,
    #[serde(flatten)]
    pub analysis: FileAnalysis,
}

impl FileReport {
    pub fn short_name(&self) -> String {
        match self.node.role {
            Role::Root | Role::Interpreter => Path::new(&self.node.path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| self.node.path.clone()),
            Role::Needed => self.node.name.clone(),
        }
    }
    pub fn needs_action(&self) -> u64 {
        self.analysis.counts.unknown + self.analysis.counts.unguarded
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClosureInfo {
    pub files: usize,
    pub unresolved: Vec<Unresolved>,
    pub skipped_entries: Vec<String>,
    pub library_path: Vec<String>,
    pub sysroot: Option<String>,
    /// The search order used (see `closure` module docs).
    pub search_order: &'static str,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub files: usize,
    pub files_with_findings: usize,
    pub instructions: u64,
    pub outside: u64,
    pub guarded: u64,
    pub unguarded: u64,
    pub unknown: u64,
    /// Those of `unknown` that the second proof would call guarded.
    pub unknown_but_origin: u64,
    /// `unguarded + unknown`: what a run on the target may hit.
    pub needs_action: u64,
    /// Needs-action instructions per SWARog class.
    pub needs_action_by_class: BTreeMap<String, u64>,
    pub tzcnt_on_non_bmi: u64,
    pub prefetchw_as_hint: u64,
    pub unresolved_libraries: usize,
    /// Files that could not be analysed, or only in part: finding nothing in
    /// them does not mean there is nothing.
    pub not_analysed: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Advice {
    /// Stable code: `rebuild_with_swarog`, `rebuild_with_opt_in`, `no_fix`,
    /// `investigate`, `fix_guard`, `needs_exception`, `prebuilt_library`,
    /// `resolve_libraries`, `not_analysed`, `none`.
    pub action: &'static str,
    /// File (short name) the advice is for; `None` for the whole closure.
    pub file: Option<String>,
    /// Instructions concerned.
    pub sites: u64,
    /// Missing feature sets concerned.
    pub features: Vec<String>,
    /// Opt-in keys (`[swarog] allow`) for `rebuild_with_opt_in`, optional
    /// faster variants for `rebuild_with_swarog`.
    pub opt_in_keys: Vec<String>,
    pub reasons: Vec<String>,
    pub text: String,
}

/// Something accepted that the reader should still know.
#[derive(Debug, Clone, Serialize)]
pub struct Note {
    /// Stable code: `tzcnt_runs_as_bsf`.
    pub code: &'static str,
    pub count: u64,
    pub text: &'static str,
    /// Where the instructions are defined.
    pub url: &'static str,
}

pub const TZCNT_NOTE: &str = "the target has no BMI1: its processor ignores the F3 prefix of `tzcnt` and runs `bsf`, so the program does not stop, but it can compute something else. CPUID tests are not looked at here: a `tzcnt` that runs only after a test for BMI1 is counted too, and is harmless. For input 0, `tzcnt` gives the operand size (CF=1, ZF=0), `bsf` leaves the destination undefined (ZF=1). For other inputs the value is the same, the flags are not: `tzcnt` sets ZF when bit 0 of the input is set and clears CF; `bsf` clears ZF and leaves CF undefined. Why accepted: LLVM and GCC emit these bytes (`rep bsf`) on purpose where 0 is handled apart, and nobody can tell them from a `tzcnt` somebody meant. It is harmless when 0 never reaches the instruction, or is handled apart, and ZF and CF are not read after it; code built for a processor with BMI1 (for example with -mbmi or -march=haswell) may rely on either. What to do: check that 0 is tested and those flags are not used, or choose a target with BMI1. See the entries of TZCNT and BSF in volume 2 of the Intel 64 and IA-32 Architectures Software Developer's Manual.";

/// Intel's page of the manual.
pub const SDM_URL: &str =
    "https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html";

#[derive(Debug, Clone, Serialize)]
pub struct GuardDetection {
    pub level: u32,
    pub heuristic: bool,
    pub note: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub tool: String,
    pub binary: String,
    pub target: Target,
    pub guard_detection: GuardDetection,
    pub closure: ClosureInfo,
    pub files: Vec<FileReport>,
    /// SWARog classification per missing feature set.
    pub classes: Classes,
    pub summary: Summary,
    pub advice: Vec<Advice>,
    /// Accepted, but worth knowing; empty when there is nothing to say.
    pub notes: Vec<Note>,
}

pub const GUARD_NOTE: &str = "level 2, static and heuristic. `guarded`: every path to the instruction passes a successful CPUID test of the features it needs (evidence: cpuid_branch), for an ifunc implementation on the path of the resolver that returns it (evidence: ifunc). For a function called through pointers a second proof (address_origin) looks at every place that its address can come from: it does not count yet, its sites stay `unknown`, and `origin_evidence` holds what it shows. `unguarded`: the file has no guard mechanism at all (no ifunc, no cpuid/xgetbv, no CPU-feature symbols); a caller in another module (or a dlopen after a check) can still guard it. `unknown`: not proven, see `reason`. `findings` lists tests of the wrong feature. Confirm with a run under Intel SDE emulating the target.";

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub closure: closure::Options,
    /// Analyse only the binary, not its libraries.
    pub no_closure: bool,
}

/// A file's bytes, unless it is not a regular file or too large to analyse.
pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    if meta.len() > crate::MAX_FILE_BYTES {
        return Err(format!(
            "file too large ({} bytes, the limit is {})",
            meta.len(),
            crate::MAX_FILE_BYTES
        ));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

/// The root when its contents cannot be analysed at all: too large, or a
/// static library.
fn unanalysable(binary: &Path) -> Option<String> {
    let meta = std::fs::metadata(binary).ok()?;
    if meta.is_file() && meta.len() > crate::MAX_FILE_BYTES {
        return read_file(binary).err();
    }
    let mut head = [0u8; 8];
    std::io::Read::read_exact(&mut std::fs::File::open(binary).ok()?, &mut head).ok()?;
    matches!(&head, b"!<arch>\n" | b"!<thin>\n")
        .then(|| "a static library is not analysed: check the programs linked with it".into())
}

fn single(binary: &Path, soname: Option<String>) -> closure::Closure {
    closure::Closure {
        nodes: vec![Node {
            path: binary.display().to_string(),
            real_path: std::fs::canonicalize(binary)
                .unwrap_or_else(|_| PathBuf::from(binary))
                .display()
                .to_string(),
            name: binary.display().to_string(),
            soname,
            role: Role::Root,
            found_by: "root".into(),
            needed_by: Vec::new(),
        }],
        ..Default::default()
    }
}

/// Runs the doctor on `binary` for `target`.
pub fn run(binary: &Path, target: Target, opts: &Options) -> Result<Report, String> {
    let rules = rules::builtin();
    let refused = unanalysable(binary);
    let c = if refused.is_some() {
        single(binary, None)
    } else if opts.no_closure {
        let b = read_file(binary).map_err(|e| format!("{}: {}", binary.display(), e))?;
        let e = Elf::parse(&b)
            .ok_or_else(|| format!("{}: not an x86 or x86-64 ELF file", binary.display()))?;
        single(binary, e.soname)
    } else {
        closure::resolve(binary, &opts.closure)?
    };
    let mut classes = Classes::new();
    let mut files = Vec::new();
    for node in c.nodes {
        let mut fr = FileReport {
            node,
            error: None,
            analysis: FileAnalysis::default(),
        };
        match read_file(Path::new(&fr.node.real_path)) {
            _ if refused.is_some() => fr.error = refused.clone(),
            Ok(b) => match Elf::parse(&b) {
                Some(e) => {
                    fr.analysis = analyze::analyze(&b, &e, &target.flags, &rules, &mut classes)
                }
                None => fr.error = Some("not an x86 or x86-64 ELF file".into()),
            },
            Err(e) => fr.error = Some(e),
        }
        files.push(fr);
    }
    let mut s = Summary {
        files: files.len(),
        unresolved_libraries: c.unresolved.len(),
        ..Default::default()
    };
    for f in &files {
        let a = &f.analysis;
        s.instructions += a.instructions;
        s.outside += a.outside;
        s.guarded += a.counts.guarded;
        s.unguarded += a.counts.unguarded;
        s.unknown += a.counts.unknown;
        s.unknown_but_origin += a.counts.unknown_but_origin;
        s.tzcnt_on_non_bmi += a.tzcnt_on_non_bmi;
        s.prefetchw_as_hint += a.prefetchw_as_hint;
        if a.outside > 0 {
            s.files_with_findings += 1;
        }
        if f.error.is_some() || !a.not_analysed.is_empty() {
            s.not_analysed += 1;
        }
        for func in &a.functions {
            for g in func.sites.iter().filter(|g| g.guard != GuardState::Guarded) {
                *s.needs_action_by_class
                    .entry(g.swarog.as_str().to_string())
                    .or_insert(0) += g.count;
            }
        }
    }
    s.needs_action = s.unguarded + s.unknown;
    let advice = advise(&files, &classes, &c.unresolved, &target);
    let notes = (s.tzcnt_on_non_bmi > 0)
        .then_some(Note {
            code: "tzcnt_runs_as_bsf",
            count: s.tzcnt_on_non_bmi,
            text: TZCNT_NOTE,
            url: SDM_URL,
        })
        .into_iter()
        .collect();
    Ok(Report {
        schema: crate::SCHEMA_VERSION,
        kind: "doctor",
        tool: format!("swarog doctor {}", env!("CARGO_PKG_VERSION")),
        binary: binary.display().to_string(),
        target,
        guard_detection: GuardDetection { level: 2, heuristic: true, note: GUARD_NOTE },
        closure: ClosureInfo {
            files: files.len(),
            unresolved: c.unresolved,
            skipped_entries: c.skipped_entries,
            library_path: opts.closure.library_path.clone(),
            sysroot: opts.closure.sysroot.as_ref().map(|p| p.display().to_string()),
            search_order: "rpath (without runpath, inherited), library_path, runpath, ld.so.conf, default dirs",
        },
        files,
        classes,
        summary: s,
        advice,
        notes,
    })
}

/// Found in the system's own library directories (or the interpreter): a
/// library of the distribution, not an output of the build. A proxy, from
/// the search step that found it.
fn is_system(n: &Node) -> bool {
    n.role == Role::Interpreter || matches!(n.found_by.as_str(), "default" | "ld.so.conf")
}

/// The `file` glob of a `[[swarog.exception]]` for this file. The server
/// scans regular files, so a library appears there under its full version
/// (`libx.so.0.1.2`), not under its soname: `libx.so*`.
fn exception_glob(n: &Node) -> String {
    let base = Path::new(&n.real_path)
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| n.name.clone());
    match base.find(".so") {
        Some(i) => format!("{}*", &base[..i + 3]),
        None => base,
    }
}

fn advise(
    files: &[FileReport],
    classes: &Classes,
    unresolved: &[Unresolved],
    target: &Target,
) -> Vec<Advice> {
    let mut out = Vec::new();
    for f in files {
        let why: Vec<String> = f.error.iter().chain(&f.analysis.not_analysed).cloned().collect();
        if !why.is_empty() {
            out.push(Advice {
                action: "not_analysed",
                file: Some(f.short_name()),
                sites: 0,
                features: Vec::new(),
                opt_in_keys: Vec::new(),
                text: format!(
                    "{} was not fully analysed: do not read what is missing here as clean",
                    f.short_name()
                ),
                reasons: why,
            });
        }
        if f.needs_action() == 0 {
            continue;
        }
        let name = f.short_name();
        let system = is_system(&f.node);
        // Needs-action instructions per class and feature set.
        let mut per_class: BTreeMap<Class, BTreeMap<String, u64>> = BTreeMap::new();
        let mut unknown_guard: BTreeMap<String, u64> = BTreeMap::new();
        for func in &f.analysis.functions {
            for g in func.sites.iter().filter(|g| g.guard != GuardState::Guarded) {
                let key = g.features.join("+");
                *per_class
                    .entry(g.swarog)
                    .or_default()
                    .entry(key.clone())
                    .or_insert(0) += g.count;
                if g.guard == GuardState::Unknown {
                    *unknown_guard.entry(key).or_insert(0) += g.count;
                }
            }
        }
        for (class, feats) in per_class {
            // Koval does not build or scan the system's libraries.
            if system && matches!(class, Class::Lowerable | Class::OptIn) {
                continue;
            }
            let sites: u64 = feats.values().sum();
            let features: Vec<String> = feats.keys().cloned().collect();
            let cls: Vec<&rules::Classification> =
                features.iter().filter_map(|k| classes.get(k)).collect();
            let keys: BTreeSet<String> = cls
                .iter()
                .flat_map(|c| c.opt_in_keys.iter().cloned())
                .collect();
            let reasons: BTreeSet<String> =
                cls.iter().flat_map(|c| c.reasons.iter().cloned()).collect();
            let notes: BTreeSet<String> = cls.iter().filter_map(|c| c.note.clone()).collect();
            let (action, text) = match class {
                Class::Lowerable => (
                    "rebuild_with_swarog",
                    format!(
                        "rebuild {} with [swarog] enable = \"auto\" (koval.toml), or through SWARog for {}: SWARog's rules lower every intrinsic of {}, and a build for the target does not emit such instructions itself",
                        name,
                        target.name,
                        features.join(", ")
                    ),
                ),
                Class::OptIn => (
                    "rebuild_with_opt_in",
                    format!(
                        "rebuild {} through SWARog with [swarog] allow = [{}]: each changes behaviour as stated in the reasons",
                        name,
                        keys.iter().map(|k| format!("\"{}\"", k)).collect::<Vec<_>>().join(", ")
                    ),
                ),
                Class::Error | Class::NoLowering => (
                    "no_fix",
                    format!(
                        "no fix by rebuilding {}: SWARog has no software equivalent for {}; the source must avoid it on this target",
                        name,
                        features.join(", ")
                    ),
                ),
                Class::Unknown => (
                    "investigate",
                    format!(
                        "{}: no reliable SWARog class for {} ({}); check where the instructions come from",
                        name,
                        features.join(", "),
                        notes.into_iter().collect::<Vec<_>>().join("; ")
                    ),
                ),
            };
            out.push(Advice {
                action,
                file: Some(name.clone()),
                sites,
                features,
                opt_in_keys: keys.into_iter().collect(),
                reasons: reasons.into_iter().collect(),
                text,
            });
        }
        let wrong: Vec<&analyze::Finding> = f
            .analysis
            .findings
            .iter()
            .filter(|x| x.code == "wrong_feature_test")
            .collect();
        if !wrong.is_empty() {
            let features: BTreeSet<String> = wrong.iter().map(|x| x.needs.join("+")).collect();
            out.push(Advice {
                action: "fix_guard",
                file: Some(name.clone()),
                sites: wrong.iter().map(|x| x.count).sum(),
                features: features.into_iter().collect(),
                opt_in_keys: Vec::new(),
                reasons: wrong
                    .iter()
                    .take(LIST_MAX)
                    .map(|x| {
                        format!("{}: {}", x.function.as_deref().unwrap_or(&x.address), x.text)
                    })
                    .collect(),
                text: format!(
                    "{} tests one CPU feature and uses another: the code before these instructions must test the features they need",
                    name
                ),
            });
        }
        if !system && !unknown_guard.is_empty() {
            let feats: Vec<String> = unknown_guard.keys().cloned().collect();
            out.push(Advice {
                action: "needs_exception",
                file: Some(name.clone()),
                sites: unknown_guard.values().sum(),
                features: feats.clone(),
                opt_in_keys: Vec::new(),
                reasons: Vec::new(),
                text: format!(
                    "Koval's host scan accepts a CPUID guard only when it can be proven, and these in {} are not. If they do run only after a CPUID check, the build needs a [[swarog.exception]] (deprecated; file = \"{}\", features = [{}], reason, until); confirm with a run under Intel SDE emulating {}",
                    name,
                    exception_glob(&f.node),
                    feats.iter().map(|k| format!("\"{}\"", k)).collect::<Vec<_>>().join(", "),
                    target.name
                ),
            });
        }
        if f.node.role != Role::Root {
            out.push(Advice {
                action: "prebuilt_library",
                file: Some(name.clone()),
                sites: f.needs_action(),
                features: f.analysis.needs_action_by_features.keys().cloned().collect(),
                opt_in_keys: Vec::new(),
                reasons: Vec::new(),
                text: if system {
                    format!("{} comes from the system's library directories: its unknown sites are often behind run-time checks this tool does not recognise; confirm with a run under Intel SDE emulating {}, and use a build of the library for that CPU if one executes", name, target.name)
                } else {
                    format!("{} is a library of the closure: rebuild it as above if you build it; if it is prebuilt, ask for or build a variant for {}", name, target.name)
                },
            });
        }
    }
    if !unresolved.is_empty() {
        out.push(Advice {
            action: "resolve_libraries",
            file: None,
            sites: 0,
            features: Vec::new(),
            opt_in_keys: Vec::new(),
            reasons: Vec::new(),
            text: format!(
                "{} librar{} not found ({}): the closure is incomplete; give --library-path or --sysroot",
                unresolved.len(),
                if unresolved.len() == 1 { "y was" } else { "ies were" },
                unresolved.iter().map(|u| u.name.as_str()).collect::<Vec<_>>().join(", ")
            ),
        });
    }
    if out.is_empty() {
        let skipped = files.iter().any(|f| f.analysis.undecodable > 0);
        let tzcnt = files.iter().any(|f| f.analysis.tzcnt_on_non_bmi > 0);
        out.push(Advice {
            action: "none",
            file: None,
            sites: 0,
            features: Vec::new(),
            opt_in_keys: Vec::new(),
            reasons: Vec::new(),
            text: format!(
                "nothing to do: every instruction outside the target is guarded, or there is none{}{}",
                if skipped {
                    " (among those decoded; some bytes do not decode and no direct path reaches them)"
                } else {
                    ""
                },
                if tzcnt {
                    "; but see the note on tzcnt, which would run here as bsf"
                } else {
                    ""
                }
            ),
        });
    }
    out
}

/// 0: nothing to do; 1: findings (unguarded or unknown sites) or an
/// incomplete closure; 3: a file was not analysed, or only in part (whatever
/// else was found).
pub fn exit_code(r: &Report) -> i32 {
    if r.summary.not_analysed > 0 {
        3
    } else if r.summary.needs_action > 0 || r.summary.unresolved_libraries > 0 {
        1
    } else {
        0
    }
}

/// Human text from the same data. `verbose`: every function, including
/// guarded ones.
pub fn human(r: &Report, verbose: bool) -> String {
    const SHOW: usize = 12;
    let mut o = String::new();
    let _ = writeln!(
        o,
        "swarog doctor: {} for {} ({}, {} flags)",
        r.binary,
        r.target.name,
        match r.target.source {
            "cpu" => "LLVM CPU name",
            "profile" => "hardware profile",
            _ => "this machine",
        },
        r.target.flags.len()
    );
    let _ = writeln!(
        o,
        "closure: {} files, {} unresolved",
        r.closure.files,
        r.closure.unresolved.len()
    );
    for u in &r.closure.unresolved {
        let _ = writeln!(o, "  unresolved: {} (needed by {})", u.name, u.needed_by);
    }
    for f in &r.files {
        let a = &f.analysis;
        let _ = writeln!(o);
        let role = match f.node.role {
            Role::Root => "binary".to_string(),
            Role::Needed => format!("needed, {}", f.node.found_by),
            Role::Interpreter => "interpreter".to_string(),
        };
        let _ = writeln!(o, "{}  [{}]  {}", f.short_name(), role, f.node.path);
        if let Some(e) = &f.error {
            let _ = writeln!(o, "  error: {}", e);
            continue;
        }
        let _ = write!(
            o,
            "  {} instructions, {} outside the target",
            a.instructions, a.outside
        );
        if a.outside > 0 {
            let _ = write!(
                o,
                ": {} guarded, {} unknown, {} unguarded",
                a.counts.guarded, a.counts.unknown, a.counts.unguarded
            );
            if a.counts.unknown_but_origin > 0 {
                let _ = write!(o, " ({} of the unknown: a second proof would say guarded, but it does not count yet)", a.counts.unknown_but_origin);
            }
        }
        let _ = writeln!(o);
        if a.tzcnt_on_non_bmi > 0 {
            const FIRST: usize = 3;
            let first: Vec<String> = a
                .tzcnt_functions
                .iter()
                .take(FIRST)
                .map(|f| {
                    let name = f.demangled.as_deref().unwrap_or(if f.address.is_some() {
                        "(function without a name)"
                    } else {
                        "(code outside known functions)"
                    });
                    format!(
                        "{}{} [{}]",
                        name,
                        f.address
                            .as_ref()
                            .map(|a| format!(" {a}"))
                            .unwrap_or_default(),
                        f.count
                    )
                })
                .collect();
            let _ = writeln!(
                o,
                "  note: {} tzcnt encodings would run as bsf on this target (not counted; see the note at the end), first in: {}",
                a.tzcnt_on_non_bmi,
                first.join(", ")
            );
        }
        if a.prefetchw_as_hint > 0 {
            let _ = writeln!(
                o,
                "  note: {} prefetchw instructions (a hint, accepted in 64-bit code, not counted)",
                a.prefetchw_as_hint
            );
        }
        for p in &a.not_analysed {
            let _ = writeln!(o, "  NOT FULLY ANALYSED: {}", p);
        }
        if a.undecodable > a.undecodable_reached && !a.relocatable && !a.walk_cut {
            let _ = writeln!(
                o,
                "  note: {} places in code sections do not decode and no direct path reaches them (data or padding, as far as this shows)",
                a.undecodable - a.undecodable_reached
            );
        }
        if a.outside == 0 {
            continue;
        }
        let m = &a.mechanisms;
        let _ = writeln!(
            o,
            "  symbols: {}, debug info: {}; guard mechanisms: {} ifunc symbols, {} IRELATIVE, {} cpuid functions{}",
            a.symbols,
            a.debug_info,
            m.ifunc_symbols,
            m.irelative_relocations,
            m.cpuid_functions,
            if m.cpu_feature_symbols.is_empty() { String::new() } else { format!(", uses {}", m.cpu_feature_symbols.join(", ")) }
        );
        for x in &a.findings {
            let _ = writeln!(
                o,
                "  finding   {}: {} at {} [{}] {}",
                x.code,
                x.function.as_deref().unwrap_or("(unknown function)"),
                x.address,
                x.count,
                x.text
            );
        }
        for x in a
            .mechanisms
            .feature_flags
            .iter()
            .filter(|x| x.not_followed.is_some())
        {
            let _ = writeln!(
                o,
                "  flag      {} {} holds {} but is not followed: {}",
                x.address,
                x.symbol.as_deref().unwrap_or(""),
                x.features.join(", "),
                x.not_followed.as_deref().unwrap_or("")
            );
        }
        let mut shown = 0usize;
        let mut hidden_guarded = (0usize, 0u64);
        let mut hidden_other = (0usize, 0u64);
        for func in &a.functions {
            if func.guard == GuardState::Guarded && !verbose {
                hidden_guarded.0 += 1;
                hidden_guarded.1 += func.outside;
                continue;
            }
            if shown >= SHOW && !verbose {
                hidden_other.0 += 1;
                hidden_other.1 += func.outside;
                continue;
            }
            shown += 1;
            let name = func
                .demangled
                .clone()
                .unwrap_or_else(|| "(code outside known functions)".into());
            let _ = writeln!(
                o,
                "  {:<9} {} {} [{}]",
                func.guard.as_str(),
                name,
                func.address.as_deref().unwrap_or(""),
                func.outside
            );
            for g in &func.sites {
                if g.guard == GuardState::Guarded && func.guard != GuardState::Guarded && !verbose {
                    continue;
                }
                let loc = g
                    .locations
                    .iter()
                    .map(|l| {
                        format!(
                            "{}:{}",
                            l.file,
                            l.line.map(|x| x.to_string()).unwrap_or_else(|| "?".into())
                        )
                    })
                    .collect::<Vec<_>>();
                let _ = writeln!(
                    o,
                    "            {} x{}  needs {}  swarog: {}{}",
                    if func.guard != GuardState::Guarded && g.guard == GuardState::Guarded {
                        format!("guarded {}", g.mnemonic)
                    } else {
                        g.mnemonic.clone()
                    },
                    g.count,
                    g.features.join("+"),
                    g.swarog.as_str(),
                    if loc.is_empty() {
                        String::new()
                    } else {
                        format!("  at {}", loc.join(", "))
                    }
                );
            }
            if let Some(ev) = &func.evidence {
                let _ = match (&ev.resolver, &ev.dispatched) {
                    (Some(r), Some(d)) => writeln!(
                        o,
                        "            evidence: {} {} selects {} ({})",
                        ev.kind,
                        r,
                        d,
                        ev.via.join(", ")
                    ),
                    _ => writeln!(
                        o,
                        "            evidence: {}: tests {} at {}{}{}{}",
                        ev.kind,
                        ev.tests.join(", "),
                        ev.branches.join(", "),
                        if ev.callers.is_empty() {
                            String::new()
                        } else {
                            format!("; called at {}", ev.callers.join(", "))
                        },
                        if ev.named_at.is_empty() {
                            String::new()
                        } else {
                            format!("; its address is taken only at {}", ev.named_at.join(", "))
                        },
                        if ev.os_support_checked == Some(false) {
                            "; operating-system support not tested"
                        } else {
                            ""
                        }
                    ),
                };
            }
            let reasons: BTreeSet<&str> = func
                .sites
                .iter()
                .filter_map(|g| g.reason.as_ref())
                .map(|r| r.text.as_str())
                .collect();
            for r in reasons {
                let _ = writeln!(o, "            not proven: {}", r);
            }
            let origins: BTreeSet<&str> = func.sites.iter().filter_map(|g| g.origin_reason.as_ref()).map(|r| r.text.as_str()).collect();
            for r in origins {
                let _ = writeln!(o, "            origin: {}", r);
            }
            let seconds: BTreeSet<String> = func
                .sites
                .iter()
                .filter_map(|g| g.origin_evidence.as_ref())
                .map(|e| format!("tests {} at {}; its address is taken only at {}", e.tests.join(", "), e.branches.join(", "), e.named_at.join(", ")))
                .collect();
            for e in seconds {
                let _ = writeln!(o, "            second proof (does not count yet): would say guarded: {}: {}", ORIGIN, e);
            }
            for h in &func.hints {
                let _ = writeln!(o, "            hint: {}", h);
            }
        }
        if hidden_other.0 > 0 {
            let _ = writeln!(
                o,
                "  ... {} more functions with {} instructions (--verbose)",
                hidden_other.0, hidden_other.1
            );
        }
        if hidden_guarded.0 > 0 {
            let _ = writeln!(o, "  guarded: {} instructions in {} functions behind ifunc dispatch or a feature test (--verbose lists them)", hidden_guarded.1, hidden_guarded.0);
        }
    }
    let s = &r.summary;
    let _ = writeln!(o);
    let _ = writeln!(
        o,
        "summary: {} of {} files have instructions outside {}: {} outside, {} guarded, {} unknown, {} unguarded{}{}",
        s.files_with_findings,
        s.files,
        r.target.name,
        s.outside,
        s.guarded,
        s.unknown,
        s.unguarded,
        if s.unknown_but_origin > 0 {
            format!("; {} of the unknown would be guarded by the second proof, which does not count yet", s.unknown_but_origin)
        } else {
            String::new()
        },
        if s.needs_action_by_class.is_empty() {
            String::new()
        } else {
            format!(
                " (not guarded, by SWARog class: {})",
                s.needs_action_by_class.iter().map(|(k, v)| format!("{} {}", k, v)).collect::<Vec<_>>().join(", ")
            )
        }
    );
    if s.not_analysed > 0 {
        let _ = writeln!(
            o,
            "NOT ANALYSED: {} of {} files, fully or in part (exit status 3): this is not a clean result",
            s.not_analysed, s.files
        );
    }
    let _ = writeln!(o, "advice:");
    for a in &r.advice {
        let _ = writeln!(o, "  [{}] {}", a.action, a.text);
        if !a.reasons.is_empty() {
            let _ = writeln!(o, "      reasons: {}", a.reasons.join("; "));
        }
    }
    for n in &r.notes {
        let _ = writeln!(o, "note [{}]: {} {}", n.code, n.text, n.url);
    }
    let _ = writeln!(o, "guard detection: {}", r.guard_detection.note);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: Role, found_by: &str, real: &str) -> Node {
        Node {
            path: real.into(),
            real_path: real.into(),
            name: "libx.so.0".into(),
            soname: None,
            role,
            found_by: found_by.into(),
            needed_by: Vec::new(),
        }
    }

    #[test]
    fn exception_globs_match_the_file_the_server_scans() {
        let lib = node(Role::Needed, "runpath", "/b/libx.so.0.1.2");
        assert_eq!(exception_glob(&lib), "libx.so*");
        assert_eq!(exception_glob(&node(Role::Root, "root", "/b/prog")), "prog");
        assert!(!is_system(&lib));
        assert!(is_system(&node(Role::Needed, "ld.so.conf", "/l/libc.so.6")));
        assert!(is_system(&node(Role::Interpreter, "interp", "/l/ld.so.2")));
    }
}
