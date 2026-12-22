//! Analysis of one ELF file: decode every executable section, find the
//! instructions the target lacks, attribute them to functions, build the
//! reference graph for guard detection, and locate sites through DWARF.

use crate::cpu;
use crate::elf::{self, Elf};
use crate::guard::{self, Edge, Graph, RefKind};
use crate::image::Image;
use crate::isa;
use crate::level2::{self, FeatureFlag, Need, Reason, Verdict};
use crate::rules::{self, Class, Classification, Rule};
use iced_x86::{Decoder, DecoderOptions, EncodingKind, Instruction, Mnemonic, OpKind};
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

/// Functions known in glibc to take the address of every ifunc variant
/// without calling it: `__libc_ifunc_impl_list` (GLIBC_PRIVATE) fills a
/// table for glibc's own tests, each entry with the CPU condition under
/// which it may be used. Its address-takes are not counted as references.
/// Only in `libc.so.6` itself (by soname). A named exception, listed in the report when used.
pub const IMPL_LIST_FUNCTIONS: &[&str] = &["__libc_ifunc_impl_list"];

#[derive(Debug, Clone)]
pub struct Func {
    pub start: u64,
    pub end: u64,
    /// Raw names (all symbols at `start`), global first.
    pub names: Vec<String>,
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

/// FDE ranges from `.eh_frame` (function extents in stripped files).
fn fde_ranges(e: &Elf, b: &[u8]) -> Vec<(u64, u64)> {
    use gimli::{BaseAddresses, CieOrFde, EhFrame, LittleEndian, UnwindSection};
    let Some(s) = e.section(".eh_frame") else {
        return Vec::new();
    };
    let data = e.data(b, s);
    let mut eh = EhFrame::new(data, LittleEndian);
    eh.set_address_size(if e.bitness == 64 { 8 } else { 4 });
    let mut bases = BaseAddresses::default().set_eh_frame(s.addr);
    if let Some(t) = e.section(".text") {
        bases = bases.set_text(t.addr);
    }
    if let Some(g) = e.section(".got") {
        bases = bases.set_got(g.addr);
    }
    let mut out = Vec::new();
    let mut entries = eh.entries(&bases);
    let mut n = 0usize;
    while let Ok(Some(entry)) = entries.next() {
        n += 1;
        if n > 2_000_000 {
            break;
        }
        if let CieOrFde::Fde(p) = entry {
            if let Ok(fde) = p.parse(|sec, b, o| sec.cie_from_offset(b, o)) {
                if fde.len() > 0 {
                    out.push((
                        fde.initial_address(),
                        fde.initial_address().saturating_add(fde.len()),
                    ));
                }
            }
        }
    }
    out
}

/// Function extents from `.symtab`, `.dynsym` and `.eh_frame`.
pub fn functions(e: &Elf, b: &[u8]) -> Vec<Func> {
    let exec: Vec<(u64, u64)> = e
        .exec_sections(b)
        .map(|(s, _)| (s.addr, s.addr + s.size as u64))
        .collect();
    let in_exec = |a: u64| exec.iter().any(|(s, t)| a >= *s && a < *t);
    let mut starts: BTreeMap<u64, StartInfo> = BTreeMap::new();
    for s in e.symtab.iter().chain(e.dynsym.iter()) {
        if !(s.typ == elf::STT_FUNC || s.typ == elf::STT_GNU_IFUNC)
            || !s.defined
            || s.value == 0
            || !in_exec(s.value)
        {
            continue;
        }
        let ent = starts.entry(s.value).or_insert((None, Vec::new()));
        if s.size > 0 {
            ent.0 = Some(ent.0.unwrap_or(0).max(s.value + s.size));
        }
        if !s.name.is_empty() && !ent.1.iter().any(|(_, n)| *n == s.name) {
            ent.1.push((s.bind != 0, s.name.clone()));
        }
    }
    for (a, z) in fde_ranges(e, b) {
        if !in_exec(a) {
            continue;
        }
        let ent = starts.entry(a).or_insert((None, Vec::new()));
        if ent.0.is_none() {
            ent.0 = Some(z);
        }
    }
    let keys: Vec<u64> = starts.keys().copied().collect();
    let mut out = Vec::with_capacity(keys.len());
    for (i, a) in keys.iter().enumerate() {
        let (end, names) = &starts[a];
        let sec_end = exec
            .iter()
            .find(|(s, t)| a >= s && a < t)
            .map(|(_, t)| *t)
            .unwrap_or(*a + 1);
        let next = keys.get(i + 1).copied().unwrap_or(u64::MAX);
        let end = end.unwrap_or(next).min(next).min(sec_end).max(a + 1);
        let mut names = names.clone();
        names.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
        out.push(Func {
            start: *a,
            end,
            names: names.into_iter().map(|(_, n)| n).collect(),
        });
    }
    out
}

/// End (when known) and (is global, name) of the symbols at one start address.
type StartInfo = (Option<u64>, Vec<(bool, String)>);
/// Missing feature names, count and first addresses of one site group.
type GroupAcc = (Vec<String>, u64, Vec<u64>, Option<Rc<Verdict>>);
/// Mnemonic, missing feature set, state, reason code.
type GroupKey = (String, String, GuardState, &'static str);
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
    /// `ifunc`: the function is an ifunc implementation, or reached only
    /// from one. `cpuid_branch`: every path to the instruction passes a
    /// successful test of the features it needs.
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
    /// Whether operating-system support for the AVX or AVX-512 registers is
    /// tested too; `null`: not needed, or not checked (`ifunc`).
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
    /// Named exceptions applied (`IMPL_LIST_FUNCTIONS`).
    pub ignored_address_takers: Vec<String>,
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
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FileAnalysis {
    pub instructions: u64,
    pub outside: u64,
    /// `tzcnt` encodings on a target without BMI1 (`rep bsf`): a note, not
    /// counted in `outside` (as in the server's scan).
    pub tzcnt_on_non_bmi: u64,
    /// `prefetchw` in 64-bit code on a target without it: a hint that runs
    /// there, not counted in `outside` (see `isa::is_prefetchw_hint`).
    pub prefetchw_as_hint: u64,
    pub undecodable: u64,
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
    let fs = functions(e, b);
    let mut a = FileAnalysis {
        symbols: if e.symtab.iter().any(|s| s.typ == elf::STT_FUNC) {
            "symtab"
        } else if e.dynsym.iter().any(|s| s.typ == elf::STT_FUNC && s.defined) {
            "dynsym"
        } else {
            "none"
        },
        functions_known: fs.len(),
        ..Default::default()
    };
    let exec: Vec<(u64, u64)> = e
        .exec_sections(b)
        .map(|(s, _)| (s.addr, s.addr + s.size as u64))
        .collect();
    let in_exec = |x: u64| exec.iter().any(|(s, t)| x >= *s && x < *t);

    let mut g = Graph {
        functions: fs.len(),
        ..Default::default()
    };
    let mut cpuid_fns: BTreeSet<usize> = BTreeSet::new();
    let mut writes: Vec<(Option<usize>, u64)> = Vec::new();
    let mut reads: Vec<(Option<usize>, u64)> = Vec::new();
    let mut sites: Vec<(Option<usize>, Site)> = Vec::new();
    let is_libc = e.soname.as_deref() == Some("libc.so.6");
    let impl_list: BTreeSet<usize> = (0..if is_libc { fs.len() } else { 0 })
        .filter(|i| {
            fs[*i]
                .names
                .iter()
                .any(|n| IMPL_LIST_FUNCTIONS.contains(&n.as_str()))
        })
        .collect();
    let image = Image::new(e, b);
    let mut refs = (e.bitness == 64).then(|| level2::Collector::new(&image, e, fs.len()));
    let mut ins = Instruction::default();
    for (s, code) in e.exec_sections(b) {
        let mut d = Decoder::with_ip(e.bitness, code, s.addr, DecoderOptions::NONE);
        while d.can_decode() {
            d.decode_out(&mut ins);
            if ins.is_invalid() {
                a.undecodable += 1;
                continue;
            }
            a.instructions += 1;
            let ip = ins.ip();
            let fi = func_at(&fs, ip);
            if let Some(r) = &mut refs {
                r.visit(&ins, fi, &fs);
            }
            let mut add_ref = |t: u64, kind: RefKind| {
                if let Some(to) = func_at(&fs, t) {
                    g.edges.push(Edge {
                        from: fi,
                        to,
                        kind,
                        to_start: fs[to].start == t,
                    });
                }
            };
            let t = ins.near_branch_target();
            if t != 0
                && matches!(
                    ins.op0_kind(),
                    OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64
                )
            {
                add_ref(t, RefKind::Branch);
            }
            if ins.is_ip_rel_memory_operand() {
                let m = ins.ip_rel_memory_address();
                if ins.mnemonic() == Mnemonic::Lea {
                    if !fi.is_some_and(|f| impl_list.contains(&f)) {
                        add_ref(m, RefKind::AddrOf);
                    }
                } else {
                    add_ref(m, RefKind::Memory);
                    if ins.op_count() > 0 && ins.op0_kind() == OpKind::Memory {
                        writes.push((fi, m));
                    } else {
                        reads.push((fi, m));
                    }
                }
            }
            for i in 0..ins.op_count() {
                if matches!(
                    ins.op_kind(i),
                    OpKind::Immediate32 | OpKind::Immediate32to64 | OpKind::Immediate64
                ) {
                    let v = ins.immediate(i);
                    if v != 0 && in_exec(v) {
                        add_ref(v, RefKind::AddrOf);
                    }
                }
            }
            if matches!(ins.mnemonic(), Mnemonic::Cpuid | Mnemonic::Xgetbv) {
                if let Some(f) = fi {
                    cpuid_fns.insert(f);
                } else {
                    a.mechanisms.cpuid_functions += 1;
                }
            }
            let miss = isa::missing(&ins, flags);
            if miss.is_empty() {
                continue;
            }
            if isa::is_tzcnt_on_non_bmi(&ins, &miss, flags) {
                a.tzcnt_on_non_bmi += 1;
                continue;
            }
            if isa::is_prefetchw_hint(&ins, &miss) {
                a.prefetchw_as_hint += 1;
                continue;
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
            sites.push((
                fi,
                Site {
                    ip,
                    mnemonic: format!("{:?}", ins.mnemonic()).to_ascii_lowercase(),
                    key,
                    names,
                    need: need(&ins, fi, &miss),
                },
            ));
        }
    }
    a.mechanisms.cpuid_functions += cpuid_fns.len();
    if !impl_list.is_empty() {
        a.mechanisms.ignored_address_takers =
            impl_list.iter().map(|i| fs[*i].names[0].clone()).collect();
    }

    // References from outside the code.
    let mut ext = |x: u64| {
        if let Some(f) = func_at(&fs, x) {
            g.external.insert(f);
        }
    };
    if e.entry != 0 {
        ext(e.entry);
    }
    for x in &e.init_fini {
        ext(*x);
    }
    let mut irelative: BTreeMap<usize, BTreeSet<&'static str>> = BTreeMap::new();
    let mut got_names: BTreeMap<u64, String> = BTreeMap::new();
    for r in &e.relocs {
        if e.is_irelative(r.typ) {
            a.mechanisms.irelative_relocations += 1;
            if let Some(f) = func_at(&fs, r.addend as u64) {
                irelative
                    .entry(f)
                    .or_default()
                    .insert("IRELATIVE relocation");
            }
        } else if e.is_relative(r.typ) {
            ext(r.addend as u64);
        } else if e.is_symbol_address(r.typ) {
            if let Some(s) = e.reloc_symbol(r) {
                if s.defined && s.typ == elf::STT_FUNC {
                    ext(s.value.wrapping_add(r.addend as u64));
                }
                if !s.name.is_empty() {
                    got_names.insert(r.offset, s.name.clone());
                }
            }
        }
    }
    // Pointers in data sections (also catches non-PIC tables without relocations).
    let word = if e.bitness == 64 { 8 } else { 4 };
    for s in &e.sections {
        let data_like = matches!(
            s.typ,
            elf::SHT_PROGBITS
                | elf::SHT_INIT_ARRAY
                | elf::SHT_FINI_ARRAY
                | elf::SHT_PREINIT_ARRAY
                | 6
        );
        if !data_like || s.flags & elf::SHF_ALLOC == 0 || s.flags & elf::SHF_EXECINSTR != 0 {
            continue;
        }
        if s.name.starts_with(".eh_frame")
            || s.name == ".gcc_except_table"
            || s.name == ".interp"
            || s.name.starts_with(".note")
        {
            continue;
        }
        let d = e.data(b, s);
        let skew = (word - (s.addr as usize % word)) % word;
        let mut o = skew;
        while o + word <= d.len() {
            let v = if word == 8 {
                u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
            } else {
                u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as u64
            };
            if v != 0 && in_exec(v) {
                ext(v);
            }
            o += word;
        }
    }
    for s in e.symtab.iter().chain(e.dynsym.iter()) {
        if s.defined && s.typ == elf::STT_GNU_IFUNC {
            a.mechanisms.ifunc_symbols += 1;
            if let Some(f) = func_at(&fs, s.value) {
                irelative
                    .entry(f)
                    .or_default()
                    .insert("STT_GNU_IFUNC symbol");
            }
        }
        if s.exported() && (s.typ == elf::STT_FUNC || s.typ == elf::STT_GNU_IFUNC) {
            if let Some(f) = func_at(&fs, s.value) {
                g.exported.insert(f);
            }
        }
        if is_cpu_model_symbol(&s.name) && !a.mechanisms.cpu_feature_symbols.contains(&s.name) {
            a.mechanisms.cpu_feature_symbols.push(s.name.clone());
        }
    }
    // The ifunc symbol of a dynsym is counted once even when also in symtab.
    a.mechanisms.ifunc_symbols = {
        let mut v: Vec<u64> = e
            .symtab
            .iter()
            .chain(e.dynsym.iter())
            .filter(|s| s.defined && s.typ == elf::STT_GNU_IFUNC)
            .map(|s| s.value)
            .collect();
        v.sort();
        v.dedup();
        v.len()
    };
    a.mechanisms.cpu_feature_symbols.sort();
    g.resolvers = irelative.keys().copied().collect();
    let guarded = guard::guarded(&g);
    let no_mechanism = a.mechanisms.none();

    // Level 2 for what level 1 leaves open.
    let level1 = |f: &Option<usize>| f.is_some_and(|f| guarded.contains_key(&f));
    let needs: Vec<Need> = sites
        .iter()
        .filter(|(f, _)| !level1(f))
        .map(|(_, s)| s.need)
        .collect();
    let proof = match refs {
        Some(r) => level2::solve(r, e, b, &fs, &needs),
        None => level2::Result2::default(),
    };
    let mut verdicts = proof.verdicts.into_iter();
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
    for (f, s) in sites {
        let verdict = if level1(&f) {
            None
        } else {
            verdicts.next().flatten()
        };
        let (state, code) = match verdict.as_deref() {
            _ if level1(&f) => (GuardState::Guarded, ""),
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
        let ent = per_fn
            .entry(f)
            .or_default()
            .entry((s.mnemonic, s.key, state, code))
            .or_insert((s.names, 0, Vec::new(), verdict));
        ent.1 += 1;
        if ent.2.len() < LIST_MAX {
            ent.2.push(s.ip);
        }
    }
    for (f, groups) in per_fn {
        let ifunc = f.and_then(|f| guarded.get(&f)).map(|ev| GuardEvidence {
            kind: "ifunc",
            resolver: Some(fname(ev.resolver)),
            dispatched: Some(fname(ev.dispatched)),
            via: irelative
                .get(&ev.resolver)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default(),
            ..Default::default()
        });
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
        for ((mnemonic, key, state, _), (names, count, ips, verdict)) in groups {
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
            let (evidence, reason) = match verdict.as_deref().cloned() {
                Some(Verdict::Guarded {
                    tests,
                    branches,
                    callers,
                    os_checked,
                }) => (
                    Some(GuardEvidence {
                        kind: "cpuid_branch",
                        tests,
                        branches,
                        callers,
                        os_support_checked: os_checked,
                        ..Default::default()
                    }),
                    None,
                ),
                Some(Verdict::Unproven { reason, .. }) if state == GuardState::Unknown => {
                    (None, Some(reason))
                }
                _ => (ifunc.clone(), None),
            };
            fr.sites.push(SiteGroup {
                mnemonic,
                features: names,
                swarog: class,
                count,
                guard: state,
                evidence,
                reason,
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
                function: f.map(&fname),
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
