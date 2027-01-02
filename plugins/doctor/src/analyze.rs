//! Analysis of one ELF file: decode every executable section, find the
//! instructions the target lacks, attribute them to functions, build the
//! reference graph for guard detection, and locate sites through DWARF.

pub use crate::code::{functions, Func};
use crate::code;
use crate::cpu;
use crate::elf::{self, Elf};
use crate::image::Image;
use crate::isa;
use crate::level2::{self, FeatureFlag, Need, Origin, Reason, Verdict, ORIGIN};
use crate::rules::{self, Class, Classification, Rule};
use iced_x86::{EncodingKind, Instruction, Mnemonic, OpKind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// At most this many addresses and source locations per site group.
pub const LIST_MAX: usize = 8;

/// Symbols whose use shows that a module checks CPU features itself
/// (`__builtin_cpu_supports`, Rust's `is_x86_feature_detected!`, glibc's
/// `<sys/platform/x86.h>`).
const CPU_MODEL_SYMBOLS: &[&str] = &[
    "__cpu_model",
    "__cpu_features2",
    "__cpu_indicator_init",
    "__x86_get_cpu_features",
    "__x86_get_cpuid_feature_leaf",
    "_dl_x86_get_cpu_features",
];

fn is_cpu_model_symbol(n: &str) -> bool {
    CPU_MODEL_SYMBOLS.contains(&n) || n.contains("std_detect")
}

/// Demangles C++ (Itanium) and Rust names; others are returned unchanged.
pub fn demangle(n: &str) -> String {
    if let Ok(d) = rustc_demangle::try_demangle(n) {
        return format!("{:#}", d);
    }
    if n.starts_with("_Z") {
        if let Ok(s) = cpp_demangle::Symbol::new(n) {
            if let Ok(d) = s.demangle() {
                return d;
            }
        }
    }
    n.to_string()
}

/// Missing feature names, count and first addresses of one site group.
type GroupAcc = (Vec<String>, u64, Vec<u64>, Option<Rc<Verdict>>, Option<Origin>);
/// Mnemonic, missing feature set, state, reason code, and whether the second
/// proof holds, so that its sites are never counted together with others.
type GroupKey = (String, String, GuardState, &'static str, bool);
/// Code, function, needed features, tested features.
type FindingKey = (&'static str, Option<usize>, Vec<String>, Vec<String>);

fn func_at(fs: &[Func], a: u64) -> Option<usize> {
    let i = fs.partition_point(|f| f.start <= a);
    (i > 0 && a < fs[i - 1].end).then(|| i - 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardState {
    Guarded,
    Unguarded,
    Unknown,
}

impl GuardState {
    pub fn as_str(self) -> &'static str {
        match self {
            GuardState::Guarded => "guarded",
            GuardState::Unguarded => "unguarded",
            GuardState::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GuardEvidence {
    /// `cpuid_branch`: every path to the instruction passes a
    /// successful test of the features it needs. `ifunc`: the same proof,
    /// through the implementation an ifunc resolver returns.
    /// `address_origin`: the second proof (`origin_evidence`), every place that an address of the
    /// function can come from runs only after the test.
    pub kind: &'static str,
    /// `ifunc` only.
    pub resolver: Option<String>,
    /// The implementation the resolver selects (this function, or the one
    /// it is reached from); `ifunc` only.
    pub dispatched: Option<String>,
    /// `STT_GNU_IFUNC symbol` and/or `IRELATIVE relocation`.
    pub via: Vec<&'static str>,
    /// `cpuid_branch`: CPU features (and `os_*`, `osxsave`) proven on every
    /// path.
    pub tests: Vec<String>,
    /// The branches that prove it, at most 4: "0x10cd in main".
    pub branches: Vec<String>,
    /// Calls the proof goes through, at most 4.
    pub callers: Vec<String>,
    /// `address_origin`: where the address of the function, or of one it is
    /// reached from, is taken, at most 4.
    pub named_at: Vec<String>,
    /// Whether operating-system support for the AVX or AVX-512 registers is
    /// tested too; `null`: not needed.
    pub os_support_checked: Option<bool>,
}

/// A defect in a feature test, separate from the guard states.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// `wrong_feature_test`: the code tests CPU features, but not the one it
    /// uses. `missing_os_check`: a guard for AVX or AVX-512 code that does
    /// not test operating-system support.
    pub code: &'static str,
    pub function: Option<String>,
    /// First instruction concerned.
    pub address: String,
    /// Instructions concerned.
    pub count: u64,
    pub needs: Vec<String>,
    pub tested: Vec<String>,
    /// The target passes the tests that are there, so the instruction can
    /// run on it.
    pub target_passes: bool,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Location {
    pub file: String,
    pub line: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SiteGroup {
    pub mnemonic: String,
    /// Missing features (iced names, as in the server's scan and
    /// `[[swarog.exception]]`).
    pub features: Vec<String>,
    /// SWARog class of the missing feature set (`classes` in the report).
    pub swarog: Class,
    pub count: u64,
    pub guard: GuardState,
    pub evidence: Option<GuardEvidence>,
    /// Why the group is not `guarded`.
    pub reason: Option<Reason>,
    /// Why the second proof (`address_origin`) says nothing either; `null`
    /// where it does not apply.
    pub origin_reason: Option<Reason>,
    /// What the second proof shows for a group that is `unknown` all the same,
    /// because that proof does not count yet (`level2::PROOFS`).
    pub origin_evidence: Option<GuardEvidence>,
    /// First addresses (file virtual addresses).
    pub addresses: Vec<String>,
    /// Distinct DWARF locations of the listed addresses.
    pub locations: Vec<Location>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionReport {
    /// Primary symbol name; `None` for an extent known only from
    /// `.eh_frame`, or code outside every known function.
    pub name: Option<String>,
    pub demangled: Option<String>,
    /// Start address; `None` for code outside every known function.
    pub address: Option<String>,
    /// `guarded` only when every site of the function is.
    pub guard: GuardState,
    pub evidence: Option<GuardEvidence>,
    /// Observations that do not change `guard` (heuristic hints).
    pub hints: Vec<String>,
    pub outside: u64,
    pub sites: Vec<SiteGroup>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Mechanisms {
    pub ifunc_symbols: usize,
    pub irelative_relocations: usize,
    /// Functions that execute `cpuid` or `xgetbv`.
    pub cpuid_functions: usize,
    /// Symbols of CPU-feature libraries the file defines or imports.
    pub cpu_feature_symbols: Vec<String>,
    /// Globals that hold CPU features, with the features they were seen to
    /// hold (level 2).
    pub feature_flags: Vec<FeatureFlag>,
    /// Functions that take part in feature tests (level 2), and how many of
    /// them could not be analysed.
    pub functions_analysed: usize,
    pub functions_not_analysable: usize,
}

impl Mechanisms {
    /// No guard mechanism at all in this file.
    pub fn none(&self) -> bool {
        self.ifunc_symbols == 0
            && self.irelative_relocations == 0
            && self.cpuid_functions == 0
            && self.cpu_feature_symbols.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GuardCounts {
    pub guarded: u64,
    pub unguarded: u64,
    pub unknown: u64,
    /// Those of `unknown` that the second proof would call guarded.
    pub unknown_but_origin: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FileAnalysis {
    /// Why the file is not fully analysed (then nothing in it is `guarded`,
    /// and finding nothing does not mean there is nothing); empty otherwise.
    /// Bytes that do not decode are the exception: the other sites keep
    /// their guard state.
    pub not_analysed: Vec<String>,
    pub instructions: u64,
    pub outside: u64,
    /// `tzcnt` encodings on a target without BMI1 (`rep bsf`): a note, not
    /// counted in `outside` (as in the server's scan).
    pub tzcnt_on_non_bmi: u64,
    /// The first functions that hold them, by address, code outside every
    /// known function last (at most `LIST_MAX`; the total is beside it).
    pub tzcnt_functions: Vec<TzcntFunction>,
    pub tzcnt_functions_total: usize,
    /// `prefetchw` in 64-bit code on a target without it: a hint that runs
    /// there, not counted in `outside` (see `isa::is_prefetchw_hint`).
    pub prefetchw_as_hint: u64,
    /// Places that are not an instruction the decoder knows: data or padding
    /// in code sections, or instructions newer than its tables.
    pub undecodable: u64,
    /// Those that control flow reaches, or may reach through a jump table
    /// (`code::reached_unknown`). The file is
    /// then listed in `not_analysed`; the guard states of its other sites
    /// stand.
    pub undecodable_reached: u64,
    /// The walk for them gave up (`code::WALK_MAX`): the file is then listed
    /// in `not_analysed`.
    #[serde(skip)]
    pub walk_cut: bool,
    /// An object file: there is nothing to walk from, so none of its
    /// undecodable bytes can be taken for data.
    #[serde(skip)]
    pub relocatable: bool,
    /// `symtab`, `dynsym` (stripped) or `none`.
    pub symbols: &'static str,
    /// Functions known (symbols and `.eh_frame`).
    pub functions_known: usize,
    pub debug_info: &'static str,
    pub mechanisms: Mechanisms,
    pub counts: GuardCounts,
    /// Outside instructions per SWARog class (all guard states).
    pub by_class: BTreeMap<String, u64>,
    /// Outside instructions per missing feature set, not `guarded`.
    pub needs_action_by_features: BTreeMap<String, u64>,
    pub functions: Vec<FunctionReport>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TzcntFunction {
    /// `None`, as `address`, for code outside every known function or in a
    /// function known only from `.eh_frame` (then `address` is set).
    pub name: Option<String>,
    pub demangled: Option<String>,
    pub address: Option<String>,
    pub count: u64,
}

/// Classifications, keyed by missing feature set (`avx2`, `avx512f+avx512vl`).
pub type Classes = BTreeMap<String, Classification>;

struct Dwarf {
    ctx: addr2line::Context<gimli::EndianSlice<'static, gimli::RunTimeEndian>>,
}

fn load_dwarf(e: &Elf, b: &[u8]) -> (Option<Dwarf>, &'static str) {
    let Some(info) = e.section(".debug_info") else {
        return (
            None,
            if e.section(".gnu_debuglink").is_some() {
                "separate (.gnu_debuglink, not read)"
            } else {
                "none"
            },
        );
    };
    if info.flags & elf::SHF_COMPRESSED != 0 {
        return (None, "compressed (not read)");
    }
    // The context borrows the data for 'static: leak one copy of the debug
    // sections per file (the process is short-lived).
    let mut secs: BTreeMap<String, &'static [u8]> = BTreeMap::new();
    for s in e.sections.iter().filter(|s| s.name.starts_with(".debug_")) {
        let d: &'static [u8] = Box::leak(e.data(b, s).to_vec().into_boxed_slice());
        secs.insert(s.name.clone(), d);
    }
    let endian = gimli::RunTimeEndian::Little;
    let dwarf = gimli::Dwarf::load(|id: gimli::SectionId| -> Result<_, gimli::Error> {
        Ok(gimli::EndianSlice::new(
            secs.get(id.name()).copied().unwrap_or(&[]),
            endian,
        ))
    });
    match dwarf.and_then(addr2line::Context::from_dwarf) {
        Ok(ctx) => (Some(Dwarf { ctx }), "dwarf"),
        Err(_) => (None, "unreadable"),
    }
}

struct Site {
    ip: u64,
    mnemonic: String,
    key: String,
    names: Vec<String>,
    need: Need,
}

/// What proves that `ins` can run: its missing CPU features and, for vector
/// instructions, the register state the operating system must save.
fn need(ins: &Instruction, f: Option<usize>, miss: &[isa::Missing]) -> Need {
    let vector = (0..ins.op_count()).any(|i| {
        let r = ins.op_register(i);
        ins.op_kind(i) == OpKind::Register && (r.is_vector_register() || r.is_k())
    }) || matches!(ins.mnemonic(), Mnemonic::Vzeroupper | Mnemonic::Vzeroall);
    Need {
        ip: ins.ip(),
        function: f,
        facts: miss
            .iter()
            .try_fold(0, |a, m| Some(a | cpu::of(m.feature)?)),
        overlap: false,
        os: match ins.encoding() {
            EncodingKind::EVEX => cpu::os_need(true),
            EncodingKind::VEX | EncodingKind::XOP if vector => cpu::os_need(false),
            _ => 0,
        },
    }
}

/// Analyses one file. `classes` collects the classification of every
/// missing feature set seen.
pub fn analyze(
    b: &[u8],
    e: &Elf,
    flags: &[String],
    rules: &[Rule],
    classes: &mut Classes,
) -> FileAnalysis {
    let view = code::view(e, b);
    let fs = functions(e, b, &view.ranges);
    let mut a = FileAnalysis {
        symbols: if e.symtab.iter().any(|s| s.typ == elf::STT_FUNC) {
            "symtab"
        } else if e.dynsym.iter().any(|s| s.typ == elf::STT_FUNC && s.defined) {
            "dynsym"
        } else {
            "none"
        },
        functions_known: fs.len(),
        not_analysed: view.problems.clone(),
        ..Default::default()
    };
    let mut cpuid_fns: BTreeSet<usize> = BTreeSet::new();
    let mut writes: Vec<(Option<usize>, u64)> = Vec::new();
    let mut reads: Vec<(Option<usize>, u64)> = Vec::new();
    let mut sites: Vec<(Option<usize>, Site)> = Vec::new();
    let image = Image::new(e, b);
    // Why nothing of this file can be proven, when it cannot.
    let unprovable: Option<(&'static str, &str)> = if view.relocatable {
        Some((
            "relocatable_object",
            "an object file is not linked: its branches lead nowhere yet",
        ))
    } else if !view.problems.is_empty() {
        Some((
            "not_fully_analysed",
            "parts of this file could not be read, so no proof covers all of it",
        ))
    } else if e.bitness != 64 {
        Some(("not_x86_64", "CPUID tests are proven for x86-64 code only"))
    } else {
        None
    };
    let mut refs = unprovable
        .is_none()
        .then(|| level2::Collector::new(&image, e, fs.len()));
    let starts: Vec<u64> = fs.iter().map(|f| f.start).collect();
    // A branch of a known function into executable bytes nothing describes.
    let mut stray: Option<u64> = None;
    let mut invalid: Vec<u64> = Vec::new();
    let mut tzcnt: BTreeMap<Option<usize>, u64> = BTreeMap::new();
    code::sweep(e.bitness, b, &view.ranges, &starts, |ins, aligned| {
        if ins.is_invalid() {
            a.undecodable += 1;
            invalid.push(ins.ip());
            return;
        }
        a.instructions += 1;
        let ip = ins.ip();
        let fi = func_at(&fs, ip);
        if aligned && fi.is_some() {
            stray = stray.or_else(|| view.stray(ins));
        }
        if let Some(r) = &mut refs {
            // Code entered in the middle of an instruction calls and takes
            // addresses as code of no known function.
            r.visit(ins, fi.filter(|_| aligned), &fs, aligned);
        }
        if ins.is_ip_rel_memory_operand() && ins.mnemonic() != Mnemonic::Lea {
            let m = ins.ip_rel_memory_address();
            if ins.op_count() > 0 && ins.op0_kind() == OpKind::Memory {
                writes.push((fi, m));
            } else {
                reads.push((fi, m));
            }
        }
        if matches!(ins.mnemonic(), Mnemonic::Cpuid | Mnemonic::Xgetbv) {
            if let Some(f) = fi {
                cpuid_fns.insert(f);
            } else {
                a.mechanisms.cpuid_functions += 1;
            }
        }
        let miss = isa::missing(ins, flags);
        if miss.is_empty() {
            return;
        }
        if isa::is_tzcnt_on_non_bmi(ins, &miss, flags) {
            a.tzcnt_on_non_bmi += 1;
            *tzcnt.entry(fi).or_default() += 1;
            return;
        }
        if isa::is_prefetchw_hint(ins, &miss, flags) {
            a.prefetchw_as_hint += 1;
            return;
        }
        a.outside += 1;
        let mut names: Vec<String> = miss.iter().map(|m| m.name.clone()).collect();
        names.sort();
        names.dedup();
        let key = names.join("+");
        if !classes.contains_key(&key) {
            let llvm: Vec<Option<&str>> = miss.iter().map(|m| m.llvm).collect();
            let mut ll = llvm.clone();
            ll.sort();
            ll.dedup();
            classes.insert(key.clone(), rules::classify(rules, &ll));
        }
        let mut need = need(ins, fi, &miss);
        need.overlap = !aligned;
        sites.push((
            fi,
            Site {
                ip,
                mnemonic: format!("{:?}", ins.mnemonic()).to_ascii_lowercase(),
                key,
                names,
                need,
            },
        ));
    });
    a.tzcnt_functions_total = tzcnt.keys().flatten().count();
    let outside_functions = tzcnt.remove(&None);
    a.tzcnt_functions = tzcnt
        .into_iter()
        .chain(outside_functions.map(|n| (None, n)))
        .take(LIST_MAX)
        .map(|(f, count)| {
            let name = f.and_then(|f| fs[f].names.first().cloned());
            TzcntFunction {
                demangled: name.as_deref().map(demangle),
                name,
                address: f.map(|f| format!("{:#x}", fs[f].start)),
                count,
            }
        })
        .collect();
    let unknown = code::reached_unknown(e, b, &view.ranges, &fs, &invalid);
    a.walk_cut = unknown.cut;
    let unknown = unknown.at;
    a.undecodable_reached = unknown.len() as u64;
    // The sweep does not count what a branch into an instruction reaches.
    a.undecodable = a.undecodable.max(a.undecodable_reached);
    a.mechanisms.cpuid_functions += cpuid_fns.len();
    let mut unprovable = unprovable;
    if let Some(t) = stray {
        a.not_analysed.push(format!(
            "code branches to {t:#x}, in an area not marked executable"
        ));
        refs = None;
        unprovable = Some((
            "not_fully_analysed",
            "parts of this file could not be read, so no proof covers all of it",
        ));
    }

    // Listed after `unprovable` is decided: an unknown instruction makes the
    // file incomplete, not every proof in it (the proof gives up on the
    // function that holds it).
    if !unknown.is_empty() {
        let first: Vec<String> = unknown.iter().take(3).map(|x| format!("{x:#x}")).collect();
        a.not_analysed.push(format!(
            "bytes that the program runs into cannot be decoded ({}: {}): newer instructions than the decoder knows, or data taken for code; what they need is not checked",
            unknown.len(),
            first.join(", ")
        ));
    }

    if a.walk_cut {
        a.not_analysed.push(
            "too many branches to follow all of them: whether the program runs into bytes that cannot be decoded is not checked"
                .to_string(),
        );
    }

    a.relocatable = view.relocatable;
    if view.relocatable && a.undecodable > 0 {
        a.not_analysed.push(format!(
            "bytes of this object file cannot be decoded ({}): newer instructions than the decoder knows, or data; it is not linked, so no path tells which",
            a.undecodable
        ));
    }

    // Ifunc resolvers, and the CPU-feature symbols.
    let mut resolvers: BTreeMap<usize, BTreeSet<&'static str>> = BTreeMap::new();
    let resolver_at = |x: u64| func_at(&fs, x).filter(|f| fs[*f].start == x);
    let mut got_names: BTreeMap<u64, String> = BTreeMap::new();
    for r in &e.relocs {
        if e.is_irelative(r.typ) {
            a.mechanisms.irelative_relocations += 1;
            if let Some(f) = resolver_at(r.addend as u64) {
                resolvers
                    .entry(f)
                    .or_default()
                    .insert("IRELATIVE relocation");
            }
        } else if e.is_symbol_address(r.typ) {
            if let Some(s) = e.reloc_symbol(r).filter(|s| !s.name.is_empty()) {
                got_names.insert(r.offset, s.name.clone());
            }
        }
    }
    let mut ifuncs = BTreeSet::new();
    for s in e.symtab.iter().chain(e.dynsym.iter()) {
        if s.defined && s.typ == elf::STT_GNU_IFUNC {
            ifuncs.insert(s.value);
            if let Some(f) = resolver_at(s.value) {
                resolvers
                    .entry(f)
                    .or_default()
                    .insert("STT_GNU_IFUNC symbol");
            }
        }
        if is_cpu_model_symbol(&s.name) && !a.mechanisms.cpu_feature_symbols.contains(&s.name) {
            a.mechanisms.cpu_feature_symbols.push(s.name.clone());
        }
    }
    a.mechanisms.ifunc_symbols = ifuncs.len();
    a.mechanisms.cpu_feature_symbols.sort();
    let no_mechanism = a.mechanisms.none();

    let needs: Vec<Need> = sites.iter().map(|(_, s)| s.need).collect();
    let proof = match refs {
        Some(r) => {
            let unread = !unknown.is_empty() || a.walk_cut;
            level2::solve(r, e, b, &fs, &needs, &resolvers.keys().copied().collect(), unread)
        }
        None => level2::Result2::default(),
    };
    let mut verdicts = proof.verdicts.into_iter();
    let mut origins = proof.origins.into_iter();
    a.mechanisms.feature_flags = proof.flags;
    a.mechanisms.functions_analysed = proof.analysed;
    a.mechanisms.functions_not_analysable = proof.not_analysable;

    // Hints: functions that execute cpuid, read a location a cpuid function
    // writes, or reference a CPU-feature symbol.
    let cpuid_writes: BTreeMap<u64, usize> = writes
        .iter()
        .filter_map(|(f, m)| f.filter(|f| cpuid_fns.contains(f)).map(|f| (*m, f)))
        .collect();
    let mut sym_at: BTreeMap<u64, String> = got_names;
    for s in e.symtab.iter().chain(e.dynsym.iter()) {
        if s.defined && s.value != 0 && is_cpu_model_symbol(&s.name) {
            sym_at.insert(s.value, s.name.clone());
        }
    }
    let fname = |f: usize| -> String {
        fs[f]
            .names
            .first()
            .map(|n| demangle(n))
            .unwrap_or_else(|| format!("function at {:#x}", fs[f].start))
    };
    let mut hints: BTreeMap<Option<usize>, BTreeSet<String>> = BTreeMap::new();
    let site_fns: BTreeSet<Option<usize>> = sites.iter().map(|(f, _)| *f).collect();
    for f in site_fns.iter().flatten() {
        if cpuid_fns.contains(f) {
            hints
                .entry(Some(*f))
                .or_default()
                .insert("executes cpuid or xgetbv itself".into());
        }
    }
    for (f, m) in reads.iter().chain(writes.iter()) {
        if !site_fns.contains(f) {
            continue;
        }
        if let Some(w) = cpuid_writes.get(m) {
            if Some(*w) != *f {
                hints.entry(*f).or_default().insert(format!(
                    "reads {:#x}, which {} writes after executing cpuid",
                    m,
                    fname(*w)
                ));
            }
        }
        if let Some(n) = sym_at.get(m).filter(|n| is_cpu_model_symbol(n)) {
            hints.entry(*f).or_default().insert(format!("uses {}", n));
        }
    }

    // DWARF.
    let (dw, dinfo) = load_dwarf(e, b);
    a.debug_info = dinfo;

    // Group the sites per function, mnemonic, feature set and guard.
    let mut per_fn: BTreeMap<Option<usize>, BTreeMap<GroupKey, GroupAcc>> = BTreeMap::new();
    let mut findings: BTreeMap<FindingKey, (u64, u64)> = BTreeMap::new();
    let unproven = |(code, text): (&'static str, &str)| {
        Rc::new(Verdict::Unproven {
            tested: Vec::new(),
            reason: Reason {
                code,
                text: text.to_string(),
            },
        })
    };
    let fallback = unproven(unprovable.unwrap_or(("not_analysable", "no proof was made")));
    for (f, s) in sites {
        let origin = origins.next().flatten();
        let verdict = Some(verdicts.next().flatten().unwrap_or_else(|| fallback.clone()));
        let (state, code) = match verdict.as_deref() {
            Some(Verdict::Guarded { .. }) => (GuardState::Guarded, ""),
            _ if no_mechanism => (GuardState::Unguarded, ""),
            Some(Verdict::Unproven { reason, .. }) => (GuardState::Unknown, reason.code),
            None => (GuardState::Unknown, ""),
        };
        let finding = match verdict.as_deref() {
            Some(Verdict::Guarded {
                tests,
                os_checked: Some(false),
                ..
            }) => Some(("missing_os_check", tests)),
            Some(Verdict::Unproven { tested, reason }) if reason.code == "other_feature_tested" => {
                Some(("wrong_feature_test", tested))
            }
            _ => None,
        };
        if let Some((code, tested)) = finding {
            let e = findings
                .entry((code, f, s.names.clone(), tested.clone()))
                .or_insert((s.ip, 0));
            e.1 += 1;
        }
        let second = matches!(origin, Some(Origin::Proven(_)))
            || matches!(verdict.as_deref(), Some(Verdict::Guarded { named: Some(_), .. }));
        let ent = per_fn
            .entry(f)
            .or_default()
            .entry((s.mnemonic, s.key, state, code, second))
            .or_insert((s.names, 0, Vec::new(), verdict, origin));
        ent.1 += 1;
        if ent.2.len() < LIST_MAX {
            ent.2.push(s.ip);
        }
    }
    let evidence_of = |v: &Verdict| match v.clone() {
        Verdict::Guarded { tests, branches, callers, os_checked, ifunc, named } => Some(GuardEvidence {
            kind: if named.is_some() {
                ORIGIN
            } else if ifunc.is_some() {
                "ifunc"
            } else {
                "cpuid_branch"
            },
            resolver: ifunc.map(|x| fname(x.0)),
            dispatched: ifunc.map(|x| fname(x.1)),
            via: ifunc
                .and_then(|x| resolvers.get(&x.0))
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default(),
            tests,
            branches,
            callers,
            named_at: named.unwrap_or_default(),
            os_support_checked: os_checked,
        }),
        Verdict::Unproven { .. } => None,
    };
    for (f, groups) in per_fn {
        let mut fr = FunctionReport {
            name: f.and_then(|f| fs[f].names.first().cloned()),
            demangled: f.and_then(|f| fs[f].names.first().map(|n| demangle(n))),
            address: f.map(|f| format!("{:#x}", fs[f].start)),
            guard: GuardState::Guarded,
            evidence: None,
            hints: hints
                .remove(&f)
                .map(|h| h.into_iter().collect())
                .unwrap_or_default(),
            outside: 0,
            sites: Vec::new(),
        };
        for ((mnemonic, key, state, _, _), (names, count, ips, verdict, origin)) in groups {
            let class = classes.get(&key).map(|c| c.class).unwrap_or(Class::Unknown);
            let mut locations: Vec<Location> = Vec::new();
            if let Some(dw) = &dw {
                for ip in &ips {
                    if let Ok(Some(l)) = dw.ctx.find_location(*ip) {
                        if let Some(file) = l.file {
                            let loc = Location {
                                file: file.to_string(),
                                line: l.line,
                            };
                            if !locations.contains(&loc) {
                                locations.push(loc);
                            }
                        }
                    }
                }
            }
            fr.outside += count;
            *a.by_class.entry(class.as_str().to_string()).or_insert(0) += count;
            match state {
                GuardState::Guarded => a.counts.guarded += count,
                GuardState::Unguarded => a.counts.unguarded += count,
                GuardState::Unknown => a.counts.unknown += count,
            }
            if state != GuardState::Guarded {
                *a.needs_action_by_features.entry(key.clone()).or_insert(0) += count;
                fr.guard = state;
            }
            let (origin_reason, origin_evidence) = match origin.filter(|_| state == GuardState::Unknown) {
                Some(Origin::Not(r)) => (Some(Reason::clone(&r)), None),
                Some(Origin::Proven(v)) => (None, evidence_of(&v)),
                None => (None, None),
            };
            if origin_evidence.is_some() {
                a.counts.unknown_but_origin += count;
            }
            let evidence = verdict.as_deref().and_then(evidence_of);
            let reason = match verdict.as_deref() {
                Some(Verdict::Unproven { reason, .. }) if state == GuardState::Unknown => Some(reason.clone()),
                _ => None,
            };
            fr.sites.push(SiteGroup {
                mnemonic,
                features: names,
                swarog: class,
                count,
                guard: state,
                evidence,
                reason,
                origin_reason,
                origin_evidence,
                addresses: ips.iter().map(|x| format!("{:#x}", x)).collect(),
                locations,
            });
        }
        fr.sites.sort_by(|x, y| {
            (x.guard == GuardState::Guarded)
                .cmp(&(y.guard == GuardState::Guarded))
                .then(y.count.cmp(&x.count))
                .then(x.mnemonic.cmp(&y.mnemonic))
        });
        if fr.guard == GuardState::Guarded {
            fr.evidence = fr.sites.iter().find_map(|s| s.evidence.clone());
        }
        a.functions.push(fr);
    }
    a.findings = findings
        .into_iter()
        .map(|((code, f, needs, tested), (ip, count))| {
            let target_passes = tested
                .iter()
                .filter_map(|t| isa::flags_of(t))
                .all(|p| p.iter().any(|n| flags.iter().any(|x| x == n)));
            let cpu: Vec<&str> = tested
                .iter()
                .map(|s| s.as_str())
                .filter(|s| !s.starts_with("os"))
                .collect();
            let text = if code == "wrong_feature_test" {
                format!(
                    "runs {} instructions after a test of {}{}",
                    needs.join("+"),
                    cpu.join(", "),
                    if target_passes {
                        ", which this target passes"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "the guard of {} code does not test that the operating system saves the registers (OSXSAVE and XGETBV)",
                    needs.join("+")
                )
            };
            Finding {
                code,
                function: f.map(fname),
                address: format!("{:#x}", ip),
                count,
                needs,
                tested,
                target_passes,
                text,
            }
        })
        .collect();
    // Needs action first, then by size.
    a.functions.sort_by(|x, y| {
        (x.guard == GuardState::Guarded)
            .cmp(&(y.guard == GuardState::Guarded))
            .then(y.outside.cmp(&x.outside))
            .then(x.address.cmp(&y.address))
    });
    a
}
