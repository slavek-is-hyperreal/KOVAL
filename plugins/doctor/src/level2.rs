//! Guard detection, level 2: which instructions run only after a successful
//! test of the CPU features they need (see `docs/swarog-doctor.md`).
//!
//! Two fixpoints over the file:
//!
//! 1. Cells. A global that receives a value derived from `cpuid`/`xgetbv` is
//!    followed if every access to it is visible: it is not exported, no
//!    pointer to its object leaves the analysed code, and every function
//!    that touches the object can be analysed. Its value is the join of its
//!    initial value and every store in the file, so the order in which code
//!    runs does not matter.
//! 2. Entry facts. What is proven at a function's entry is what every call
//!    and jump to it proves; a function that can be reached in any other way
//!    (exported, address taken, unknown code) starts with nothing.
//!
//! What stays unproven because of a pointer gets a second, separate proof
//! (`origin`).

use crate::analyze::{demangle, Func};
use crate::cpu::{self, Facts, IMPOSSIBLE};
use crate::elf::Elf;
use crate::flow::{
    conventional, keeps_its_frame, reads_at, reads_return_address, takes_at, unsaved, written, Events, Flow, Memory, Outcome, Region, Unit, World,
};
use crate::image::{noreturn_name, twice_name, Image};
use crate::value::{Loss, V};
use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, Mnemonic, OpAccess,
    OpKind, Register,
};
use serde::Serialize;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::Rc;

mod entries;
mod origin;

/// More functions than this involved in feature tests: give up.
const MAX_UNITS: usize = 20_000;
const MAX_ROUNDS: usize = 40;
/// Instructions evaluated for one file, all functions and rounds together:
/// a file that needs more is `too_complex` (the count, not a clock, so the
/// answer is the same on every machine).
const TOTAL_BUDGET: u64 = 100_000_000;
/// So many functions are looked at, one called by the other, for what happens
/// to the registers.
const MAX_CHAIN: usize = 64;
/// An address in a register that is no argument is followed through so many
/// functions that leave it there.
const TAKEN_DEPTH: u32 = 3;
/// A function of at most this many bytes is followed when it is given a
/// pointer to a feature cell.
const MAX_FOLLOW: u64 = 4096;
/// Widest vector store, and how far a folded index moves a base address.
const SLACK: u64 = 64;
/// A function of at most this many instructions that reads a feature cell is
/// taken for an accessor: the caller chooses the feature.
const SMALL: usize = 150;

/// Kinds of evidence (`GuardEvidence::kind`) that count as a proof: in the
/// totals, for the exit code, in the GitHub Action and in KOVAL's server. This
/// is the one place to change. `ORIGIN`, the second proof, joins it when
/// somebody else has tried to break it; until then the report says what it
/// would prove (`origin_evidence`), and the site stays `unknown`.
pub const PROOFS: [&str; 2] = ["cpuid_branch", "ifunc"];
/// The kind of evidence of the second proof.
pub const ORIGIN: &str = "address_origin";

pub fn counts(kind: &str) -> bool {
    PROOFS.contains(&kind)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Jump,
    Call,
    /// The address is taken.
    Take,
    /// Read or written directly.
    Access,
}

#[derive(Debug, Clone, Copy)]
pub struct Ref {
    pub to: u64,
    pub ip: u64,
    /// Function index; `NO_FN` for code outside every known function.
    pub from: u32,
    pub kind: Use,
    /// Bytes accessed (`Access` only).
    pub size: u32,
}

impl Ref {
    /// Touches `[lo, hi)`: points into it, or accesses bytes of it.
    fn touches(&self, lo: u64, hi: u64) -> bool {
        (lo..hi).contains(&self.to)
            || self.kind == Use::Access && self.to < lo && self.to + self.size as u64 > lo
    }
}

const NO_FN: u32 = u32::MAX;
const SHT_RELR: u32 = 19;

#[derive(Debug, Clone, Copy, Default)]
struct Ends {
    ret: bool,
    indirect: bool,
    cpuid: bool,
}

/// Collects references while the file is decoded once.
pub struct Collector<'a> {
    pub image: &'a Image<'a>,
    fixed: bool,
    code: Vec<Ref>,
    data: Vec<Ref>,
    /// Constant data addresses the code names.
    consts: Vec<u64>,
    /// For the second proof.
    seen: origin::Seen,
    ends: Vec<Ends>,
    info: InstructionInfoFactory,
    /// Where the previous instruction continues, and its function.
    falls: Option<(u64, u64, Option<usize>)>,
}

impl<'a> Collector<'a> {
    pub fn new(image: &'a Image<'a>, e: &Elf, functions: usize) -> Self {
        Collector {
            image,
            fixed: e.etype == 2,
            code: Vec::new(),
            data: Vec::new(),
            consts: Vec::new(),
            seen: origin::Seen::default(),
            ends: vec![Ends::default(); functions],
            info: InstructionInfoFactory::new(),
            falls: None,
        }
    }

    fn add(&mut self, to: u64, ip: u64, from: Option<usize>, kind: Use) {
        self.add_sized(to, ip, from, kind, 0);
    }

    fn add_sized(&mut self, to: u64, ip: u64, from: Option<usize>, kind: Use, size: u32) {
        let r = Ref {
            to,
            ip,
            from: from.map_or(NO_FN, |f| f as u32),
            kind,
            size,
        };
        match self.image.region(to) {
            Region::Code => self.code.push(r),
            Region::Writable => self.data.push(r),
            Region::Const if self.consts.last() != Some(&to) => self.consts.push(to),
            _ => {}
        }
    }

    pub fn visit(&mut self, x: &Instruction, f: Option<usize>, fs: &[Func], aligned: bool) {
        self.seen.visit(self.image, self.fixed, x, f, fs, aligned);
        let ip = x.ip();
        let flow = x.flow_control();
        let falls = if aligned { self.falls.take() } else { None };
        if let Some((next, from, g)) = falls {
            // One function runs into the next.
            if next == ip && g != f && f.is_some_and(|f| fs[f].start == ip) {
                self.add(ip, from, g, Use::Jump);
            }
        }
        let continues = matches!(flow, FlowControl::Next | FlowControl::ConditionalBranch);
        if aligned && continues && !matches!(x.mnemonic(), Mnemonic::Nop | Mnemonic::Int3) {
            self.falls = Some((x.next_ip(), ip, f));
        }
        if let Some(i) = f {
            let e = &mut self.ends[i];
            match flow {
                FlowControl::Return => e.ret = true,
                FlowControl::IndirectBranch => e.indirect = true,
                _ => {}
            }
            if matches!(x.mnemonic(), Mnemonic::Cpuid | Mnemonic::Xgetbv) {
                e.cpuid = true;
            }
        }
        let t = x.near_branch_target();
        if t != 0 {
            let inside = f.is_some_and(|f| t > fs[f].start && t < fs[f].end);
            if !inside {
                let call = flow == FlowControl::Call;
                self.add(t, ip, f, if call { Use::Call } else { Use::Jump });
            }
            return;
        }
        for i in 0..x.op_count() {
            match x.op_kind(i) {
                OpKind::Memory => self.memory(x, f),
                OpKind::Immediate32 | OpKind::Immediate32to64 | OpKind::Immediate64
                    if self.fixed =>
                {
                    self.add(x.immediate(i), ip, f, Use::Take);
                }
                _ => {}
            }
        }
    }

    /// It writes to its memory operand (a `push` writes somewhere else).
    fn writes(&mut self, x: &Instruction) -> bool {
        let info = self.info.info(x);
        (0..x.op_count()).any(|i| {
            x.op_kind(i) == OpKind::Memory
                && matches!(
                    info.op_access(i),
                    OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite
                )
        })
    }

    fn memory(&mut self, x: &Instruction, f: Option<usize>) {
        let ip = x.ip();
        let (b, i) = (x.memory_base(), x.memory_index());
        let a = if x.is_ip_rel_memory_operand() {
            x.ip_rel_memory_address()
        } else if self.fixed && !matches!(x.segment_prefix(), Register::FS | Register::GS) {
            x.memory_displacement64()
        } else {
            return;
        };
        let direct = x.is_ip_rel_memory_operand() || b == Register::None && i == Register::None;
        if x.mnemonic() != Mnemonic::Lea && self.image.region(a) == Region::Const && self.writes(x) {
            self.image.store_to(a);
        }
        if x.mnemonic() == Mnemonic::Lea || !direct {
            self.add(a, ip, f, Use::Take);
            return;
        }
        match self.image.region(a) {
            Region::Writable => {
                // Strings and `rep` stores: any size.
                let size = if x.is_string_instruction() {
                    u32::MAX
                } else {
                    (x.memory_size().size() as u32).max(1)
                };
                self.add_sized(a, ip, f, Use::Access, size)
            }
            Region::Const if x.memory_size().size() == 8 => {
                self.add(a, ip, f, Use::Access);
                // A GOT slot: the use of the address it holds.
                if let Some(t) = self.image.value(a, 8).as_const() {
                    let kind = match x.flow_control() {
                        FlowControl::IndirectCall => Use::Call,
                        FlowControl::IndirectBranch => Use::Jump,
                        _ => Use::Take,
                    };
                    self.add(t, ip, f, kind);
                }
            }
            Region::Code => {
                // Data in code; only a write matters.
                if self.writes(x) {
                    self.add(a, ip, f, Use::Take);
                }
            }
            Region::Const => self.add(a, ip, f, Use::Access),
            _ => {}
        }
    }
}

/// Serialised per file: the globals that hold CPU features.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FeatureFlag {
    pub address: String,
    pub symbol: Option<String>,
    /// `std_detect`, `cpu_model`, or `None` for the project's own.
    pub runtime: Option<&'static str>,
    pub features: Vec<String>,
    /// Why tests of it prove nothing; `None` when it is followed.
    pub not_followed: Option<String>,
}

/// An instruction the target lacks.
#[derive(Debug, Clone, Copy)]
pub struct Need {
    pub ip: u64,
    pub function: Option<usize>,
    /// `None`: no known CPUID bit proves it.
    pub facts: Option<Facts>,
    /// Operating-system state it needs.
    pub os: Facts,
    /// Decoded from the middle of another instruction.
    pub overlap: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Reason {
    /// Stable code, see `docs/swarog-doctor.md`.
    pub code: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Guarded {
        tests: Vec<String>,
        /// The branches that establish it, "0x… in function".
        branches: Vec<String>,
        /// Calls the proof goes through, "0x… in function".
        callers: Vec<String>,
        /// `None`: the instruction needs no operating-system support.
        os_checked: Option<bool>,
        /// The proof goes through the implementation an ifunc resolver
        /// returns: (resolver, implementation), function indices.
        ifunc: Option<(usize, usize)>,
        /// The second proof: where the address of a function on the way is
        /// taken, "0x… in function"; `None`: the first one.
        named: Option<Vec<String>>,
    },
    Unproven {
        /// CPU features proven on every path, not enough for the site.
        tested: Vec<String>,
        reason: Reason,
    },
}

/// The answer of the second proof where it does not count.
#[derive(Debug, Clone)]
pub enum Origin {
    /// It would say that the site is guarded.
    Proven(Rc<Verdict>),
    Not(Rc<Reason>),
}

#[derive(Debug, Default)]
pub struct Result2 {
    /// One per need, shared between sites with the same proof; `None`: level 2
    /// does not apply to this file.
    pub verdicts: Vec<Option<Rc<Verdict>>>,
    /// What the second proof says of a need that the first one left, or why it
    /// says nothing either; `None`: it was not asked, or its word counts and
    /// is in `verdicts`.
    pub origins: Vec<Option<Origin>>,
    pub flags: Vec<FeatureFlag>,
    pub analysed: usize,
    pub not_analysable: usize,
}

impl Result2 {
    fn refuse(&mut self, code: &'static str, text: &str) {
        let v = Rc::new(Verdict::Unproven {
            tested: Vec::new(),
            reason: Reason {
                code,
                text: text.into(),
            },
        });
        self.verdicts.fill(Some(v));
    }
}

struct File<'a> {
    fs: &'a [Func],
    image: &'a Image<'a>,
    bytes: &'a [u8],
    elf: &'a Elf,
    /// Function to unit, unit to functions.
    unit_of: Vec<usize>,
    members: Vec<Vec<usize>>,
    /// Functions entered from outside their unit.
    entered: Vec<bool>,
    pads: BTreeMap<u64, ()>,
    noreturn: BTreeSet<u64>,
    /// Constant data addresses the code names, sorted.
    consts: Vec<u64>,
    inline: BTreeSet<usize>,
    units: RefCell<HashMap<usize, Rc<Unit>>>,
    reads: RefCell<HashMap<u64, u16>>,
    broken: RefCell<HashMap<u64, u16>>,
    takes: RefCell<HashMap<(u64, u32), u16>>,
    /// Addresses that the code takes or finds in the data, sorted, and those
    /// that it computes from them.
    named: Vec<u64>,
    /// Starts of functions that are called, or whose address is taken.
    called: BTreeSet<u64>,
    derived: RefCell<BTreeSet<u64>>,
    changes: RefCell<HashMap<u64, (u16, u16)>>,
    /// The `lea`s of `(de)register_tm_clones`.
    tm_ips: BTreeSet<u64>,
    /// Units of the ifunc resolvers.
    resolvers: BTreeSet<usize>,
}

impl File<'_> {
    fn func_at(&self, a: u64) -> Option<usize> {
        func_at(self.fs, a)
    }

    fn unit(&self, id: usize) -> Rc<Unit> {
        if let Some(u) = self.units.borrow().get(&id) {
            return u.clone();
        }
        let mut code = Vec::new();
        let mut ranges = Vec::new();
        let mut starts = Vec::new();
        let mut pads = Vec::new();
        for &m in &self.members[id] {
            let f = &self.fs[m];
            ranges.push((f.start, f.end));
            if self.entered[m] {
                starts.push(f.start);
            }
            pads.extend(self.pads.range(f.start..f.end).map(|x| *x.0));
            let Some(o) = self.elf.vaddr_to_off(f.start) else {
                continue;
            };
            let b = &self.bytes
                [o.min(self.bytes.len())..(o + (f.end - f.start) as usize).min(self.bytes.len())];
            let mut d = Decoder::with_ip(64, b, f.start, DecoderOptions::NONE);
            code.extend(d.iter());
        }
        let u = Rc::new(Unit {
            ranges,
            code,
            starts,
            pads,
        });
        self.units.borrow_mut().insert(id, u.clone());
        u
    }

    fn name(&self, f: usize) -> String {
        self.fs[f]
            .names
            .first()
            .map(|n| demangle(n))
            .unwrap_or_else(|| format!("function at {:#x}", self.fs[f].start))
    }

    fn place(&self, ip: u64) -> String {
        match self.func_at(ip) {
            Some(f) => format!("{:#x} in {}", ip, self.name(f)),
            None => format!("{:#x}", ip),
        }
    }
}

fn func_at(fs: &[Func], a: u64) -> Option<usize> {
    let i = fs.partition_point(|f| f.start <= a);
    (i > 0 && a < fs[i - 1].end).then(|| i - 1)
}

impl File<'_> {
    /// `World::takes`, through at most `depth` functions.
    fn taken_over(&self, a: u64, depth: u32) -> u16 {
        if depth == 0 || self.image.import(a).is_some() {
            return 0;
        }
        let Some(f) = self.func_at(a).filter(|f| self.fs[*f].start == a) else {
            // Code of no known function may use any of them.
            return !conventional();
        };
        if let Some(r) = self.takes.borrow().get(&(a, depth)) {
            return *r;
        }
        let r = takes_at(&self.unit(self.unit_of[f]), a, &|t| self.taken_over(t, depth - 1));
        self.takes.borrow_mut().insert((a, depth), r);
        r
    }
}

impl World for File<'_> {
    fn region(&self, a: u64) -> Region {
        self.image.region(a)
    }
    fn resolver(&self, u: &Unit) -> bool {
        u.ranges
            .first()
            .and_then(|r| self.func_at(r.0))
            .is_some_and(|f| self.resolvers.contains(&self.unit_of[f]))
    }
    fn constant(&self, a: u64, size: u32) -> V {
        self.image.value(a, size)
    }
    fn callee(&self, a: u64) -> Option<Rc<Unit>> {
        let f = self.func_at(a)?;
        let u = self.unit_of[f];
        (self.fs[f].start == a && self.inline.contains(&u)).then(|| self.unit(u))
    }
    fn reads(&self, a: u64) -> u16 {
        let Some(f) = self.func_at(a).filter(|f| self.fs[*f].start == a) else {
            return !0;
        };
        if let Some(r) = self.reads.borrow().get(&a) {
            return *r;
        }
        let r = reads_at(&self.unit(self.unit_of[f]), a);
        self.reads.borrow_mut().insert(a, r);
        r
    }
    fn breaks(&self, a: u64) -> u16 {
        if let Some(r) = self.broken.borrow().get(&a) {
            return *r;
        }
        // The callee itself and what it calls. Compiled functions save what
        // they write, so only chains of assembly matter, and those are short.
        let mut seen = BTreeSet::new();
        let mut work = vec![a];
        let mut r = 0;
        while let Some(t) = work.pop() {
            if seen.len() > 64 || !seen.insert(t) {
                continue;
            }
            let Some(f) = self.func_at(t).filter(|f| self.fs[*f].start == t) else {
                continue;
            };
            let u = self.unit(self.unit_of[f]);
            r |= unsaved(&u);
            work.extend(
                u.code
                    .iter()
                    .filter(|x| x.flow_control() == FlowControl::Call)
                    .map(|x| x.near_branch_target()),
            );
        }
        self.broken.borrow_mut().insert(a, r);
        r
    }
    fn takes(&self, a: u64) -> u16 {
        self.taken_over(a, TAKEN_DEPTH)
    }
    fn changes(&self, a: u64) -> (u16, u16) {
        if let Some(r) = self.changes.borrow().get(&a) {
            return *r;
        }
        let (mut general, mut vector) = (0u16, 0u16);
        let mut seen = BTreeSet::new();
        let mut work = vec![a];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            let f = self.func_at(t).filter(|f| self.fs[*f].start == t);
            let Some(f) = f.filter(|_| seen.len() <= MAX_CHAIN) else {
                (general, vector) = (!0, !0);
                break;
            };
            let u = self.unit(self.unit_of[f]);
            let (g, v) = written(&u);
            (general, vector) = (general | g, vector | v);
            for (i, x) in u.code.iter().enumerate() {
                let to = x.near_branch_target();
                let on = u.code.get(i + 1).is_some_and(|y| y.ip() == x.next_ip());
                let pad = matches!(x.mnemonic(), Mnemonic::Nop | Mnemonic::Int3);
                match x.flow_control() {
                    FlowControl::Return | FlowControl::Exception => {}
                    FlowControl::Next if on || pad => {}
                    FlowControl::Interrupt if pad => {}
                    FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch if u.contains(to) => {
                        if !on && x.flow_control() == FlowControl::ConditionalBranch {
                            work.push(0);
                        }
                    }
                    FlowControl::Call | FlowControl::UnconditionalBranch => work.push(to),
                    // Any other code may run now.
                    _ => work.push(0),
                }
            }
        }
        let r = (general, vector);
        self.changes.borrow_mut().insert(a, r);
        r
    }
    fn for_others(&self, a: u64) -> bool {
        behind(self.elf, self.bytes, self.fs, a).is_none_or(|f| self.called.contains(&f))
    }
    fn named(&self, a: u64) -> bool {
        self.named.binary_search(&a).is_ok() || self.derived.borrow().contains(&a)
    }
    fn derive(&self, a: u64) {
        self.derived.borrow_mut().insert(a);
    }
    fn twice(&self, a: u64) -> bool {
        if let Some(n) = self.image.import(a) {
            return twice_name(n);
        }
        self.func_at(a).filter(|f| self.fs[*f].start == a).is_some_and(|f| {
            self.fs[f].names.iter().any(|n| twice_name(n)) || reads_return_address(&self.unit(self.unit_of[f]), a)
        })
    }
    fn no_pointer(&self, ip: u64) -> bool {
        self.tm_ips.contains(&ip)
    }
    fn referenced(&self, a: u64) -> bool {
        self.consts.binary_search(&a).is_ok()
    }
    fn noreturn(&self, a: u64) -> bool {
        self.noreturn.contains(&a) || self.image.import(a).is_some_and(noreturn_name)
    }
}

/// `.gcc_except_table` landing pads of every function, from `.eh_frame`.
fn landing_pads(e: &Elf, b: &[u8]) -> BTreeMap<u64, ()> {
    use gimli::{BaseAddresses, CieOrFde, EhFrame, LittleEndian, Pointer, UnwindSection};
    let mut pads = BTreeMap::new();
    let Some(s) = e.section(".eh_frame") else {
        return pads;
    };
    let mut eh = EhFrame::new(e.data(b, s), LittleEndian);
    eh.set_address_size(8);
    let mut bases = BaseAddresses::default().set_eh_frame(s.addr);
    if let Some(t) = e.section(".text") {
        bases = bases.set_text(t.addr);
    }
    if let Some(g) = e.section(".got") {
        bases = bases.set_got(g.addr);
    }
    let mut entries = eh.entries(&bases);
    while let Ok(Some(x)) = entries.next() {
        let CieOrFde::Fde(p) = x else { continue };
        let Ok(f) = p.parse(|sec, b, o| sec.cie_from_offset(b, o)) else {
            continue;
        };
        if let Some(Pointer::Direct(a)) = f.lsda() {
            if a != 0 {
                if let Some(v) = e.vaddr_to_off(a).and_then(|o| b.get(o..)) {
                    lsda(v, f.initial_address(), &mut pads);
                }
            }
        }
    }
    pads
}

/// Itanium C++ ABI exception tables: the landing pads of one function.
fn lsda(mut d: &[u8], function: u64, pads: &mut BTreeMap<u64, ()>) -> Option<()> {
    fn byte(d: &mut &[u8]) -> Option<u8> {
        let (a, r) = d.split_first()?;
        *d = r;
        Some(*a)
    }
    fn uleb(d: &mut &[u8]) -> Option<u64> {
        let (mut v, mut s) = (0u64, 0);
        loop {
            let b = byte(d)?;
            v |= ((b & 0x7f) as u64).checked_shl(s)?;
            s += 7;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
    }
    fn value(d: &mut &[u8], enc: u8) -> Option<u64> {
        let n = match enc & 0xf {
            1 => return uleb(d),
            0 | 4 | 0xc => 8,
            3 | 0xb => 4,
            2 | 0xa => 2,
            _ => return None,
        };
        let (a, r) = (d.get(..n)?, d.get(n..)?);
        let mut x = [0u8; 8];
        x[..n].copy_from_slice(a);
        *d = r;
        Some(u64::from_le_bytes(x))
    }
    let enc = byte(&mut d)?;
    let base = if enc == 0xff {
        function
    } else {
        // A separate landing pad base (gcc's split functions use 0).
        value(&mut d, enc)?
    };
    if byte(&mut d)? != 0xff {
        uleb(&mut d)?;
    }
    let enc = byte(&mut d)?;
    let n = uleb(&mut d)? as usize;
    let mut t = d.get(..n)?;
    while !t.is_empty() {
        value(&mut t, enc)?;
        value(&mut t, enc)?;
        let pad = value(&mut t, enc)?;
        uleb(&mut t)?;
        if pad != 0 {
            pads.insert(base.wrapping_add(pad), ());
        }
    }
    Some(())
}

/// Bits of `__cpu_model.__cpu_features[0]`: `enum processor_features` of
/// libgcc and compiler-rt, an ABI. Used only to recognise the object in
/// files without symbols.
const CPU_MODEL_BITS: &[(u32, &str)] = &[
    (2, "popcnt"),
    (4, "sse2"),
    (5, "sse3"),
    (6, "ssse3"),
    (7, "sse4_1"),
    (8, "sse4_2"),
    (9, "avx"),
    (10, "avx2"),
    (14, "fma"),
    (15, "avx512f"),
    (16, "bmi1"),
    (17, "bmi2"),
    (18, "aes"),
    (19, "pclmulqdq"),
    (20, "avx512vl"),
    (21, "avx512bw"),
    (22, "avx512dq"),
    (23, "avx512cd"),
    (26, "avx512_vbmi"),
    (27, "avx512_ifma"),
    (31, "avx512_vbmi2"),
];

/// The first bits of `std_detect::detect::cache::CACHE` (`enum Feature` of
/// Rust's x86 std_detect); used like `CPU_MODEL_BITS`.
const STD_DETECT_BITS: &[(u32, &str)] = &[
    (0, "aes"),
    (1, "pclmulqdq"),
    (2, "rdrand"),
    (3, "rdseed"),
    (6, "sse"),
    (7, "sse2"),
    (8, "sse3"),
    (9, "ssse3"),
    (10, "sse4_1"),
    (11, "sse4_2"),
    (14, "avx"),
    (15, "avx2"),
];

#[derive(Debug, Clone)]
struct Object {
    lo: u64,
    hi: u64,
    runtime: Option<&'static str>,
}

impl Object {
    /// Where an access that reaches the object can start (a 64-byte store).
    fn below(&self) -> u64 {
        self.lo.saturating_sub(SLACK - 1)
    }

    /// Addresses that can be a pointer into the object. Compilers fold the
    /// offset of `a[i - 1]` into the base and count down from the end, so for
    /// anything indexable the neighbourhood counts too.
    fn pointers(&self) -> std::ops::Range<u64> {
        if self.hi - self.lo > 8 {
            self.below()..self.hi + SLACK
        } else {
            self.lo..self.hi
        }
    }
}

struct Solver<'a> {
    file: File<'a>,
    code: Vec<Ref>,
    data: Vec<Ref>,
    seen: origin::Seen,
    pointers: Vec<(u64, u64, bool)>,
    /// Objects with a size: (start, end, name), sorted.
    symbols: Vec<(u64, u64, String)>,
    exported: Vec<(u64, u64, String)>,
    /// Recognised run-time objects of files without symbols.
    runtime: Vec<Object>,
    interesting: BTreeSet<usize>,
    cells: BTreeMap<u64, (u32, Object)>,
    rejected: BTreeMap<u64, String>,
    /// Objects found not to be private; never followed again.
    banned: Vec<(u64, u64)>,
    /// Functions other modules can call.
    open_to_all: BTreeSet<usize>,
    facts_seen: BTreeMap<u64, Facts>,
    /// Cells that hold function addresses.
    pointer_cells: BTreeSet<u64>,
    results: BTreeMap<usize, Outcome>,
    escapes: BTreeSet<u64>,
    /// (callee, address passed to it) where the call was not followed.
    passed: BTreeSet<(u64, u64)>,
    /// Addresses dropped while joining values in the cells.
    lost: BTreeSet<u64>,
    events: BTreeMap<usize, Events>,
    mem: Memory,
    /// Instructions evaluated so far.
    spent: u64,
    holds: OnceCell<Rc<origin::Holds>>,
    /// Units that can be entered behind their start, where a test of their own
    /// may be skipped, and how: nothing in them is taken for tested.
    inside: BTreeMap<usize, String>,
}

fn range(v: &[Ref], lo: u64, hi: u64) -> &[Ref] {
    let a = v.partition_point(|r| r.to < lo);
    let b = v.partition_point(|r| r.to < hi);
    &v[a..b]
}

/// Proves guards for `needs`. `resolvers`: the functions that are ifunc
/// resolvers (their returned pointers are calls made with what is proven on
/// the path that returns each). `unread`: the program runs into bytes that do
/// not decode, or not all its branches were followed.
pub fn solve(
    c: Collector,
    e: &Elf,
    b: &[u8],
    fs: &[Func],
    needs: &[Need],
    resolvers: &BTreeSet<usize>,
    unread: bool,
) -> Result2 {
    let mut none = Result2 {
        verdicts: needs.iter().map(|_| None).collect(),
        origins: needs.iter().map(|_| None).collect(),
        ..Default::default()
    };
    if e.bitness != 64 || needs.is_empty() {
        return none;
    }
    // Go and Haskell code does not follow the C calling convention.
    let foreign = [".gopclntab", ".go.buildinfo"]
        .iter()
        .any(|n| e.section(n).is_some())
        || e.symtab.iter().any(|s| s.name == "stg_ap_v_info");
    if foreign {
        none.refuse(
            "calling_convention",
            "code with another calling convention (Go, Haskell) is not analysed",
        );
        return none;
    }
    if !c.ends.iter().any(|x| x.cpuid) {
        none.refuse(
            "no_feature_test",
            if resolvers.is_empty() {
                "no known function of this file runs cpuid"
            } else {
                "no known function of this file runs cpuid: its ifunc resolvers test nothing, or take the CPU features from another module (as glibc's do)"
            },
        );
        return none;
    }
    let mut s = Solver::new(c, e, b, fs, resolvers);
    let tm: BTreeSet<u64> = s
        .data
        .iter()
        .filter(|r| r.kind == Use::Take && s.tm_clones(r))
        .map(|r| r.ip)
        .collect();
    s.file.tm_ips = tm;
    // What is found about ways in and writes takes results away, and with them
    // other results.
    let mut entries = None;
    for _ in 0..MAX_ROUNDS {
        if !s.cells() {
            break;
        }
        match s.entries(needs) {
            Ok(e) if !s.doubts(&e) => {
                entries = Some(e);
                break;
            }
            Ok(_) => {}
            Err(why) => {
                let r = why.reason();
                none.refuse(r.code, &r.text);
                return none;
            }
        }
    }
    let Some(entries) = entries else {
        none.refuse(
            "too_complex",
            "the CPU feature tests of this file are too large to analyse",
        );
        return none;
    };
    let mut r = s.verdicts(needs, &entries);
    s.second(needs, unread, &mut r);
    r
}

impl<'a> Solver<'a> {
    fn new(
        c: Collector<'a>,
        e: &'a Elf,
        b: &'a [u8],
        fs: &'a [Func],
        resolvers: &BTreeSet<usize>,
    ) -> Solver<'a> {
        let (mut code, mut data, mut consts, mut seen, image, ends) =
            (c.code, c.data, c.consts, c.seen, c.image, c.ends);
        seen.sort();
        consts.sort_unstable();
        consts.dedup();
        code.sort_by_key(|r| (r.to, r.ip));
        data.sort_by_key(|r| (r.to, r.ip));
        // Units: functions joined by jumps into each other's middle.
        let mut up: Vec<usize> = (0..fs.len()).collect();
        fn root(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        for r in &code {
            // The stubs for other modules can stand in one known function, but
            // a jump to one of them leaves this file.
            if r.kind != Use::Jump || r.from == NO_FN || image.import(r.to).is_some() {
                continue;
            }
            if let Some(t) = func_at(fs, r.to) {
                if fs[t].start != r.to && t != r.from as usize {
                    let (a, b) = (root(&mut up, t), root(&mut up, r.from as usize));
                    up[a.max(b)] = a.min(b);
                }
            }
        }
        let unit_of: Vec<usize> = (0..fs.len()).map(|i| root(&mut up, i)).collect();
        let mut members = vec![Vec::new(); fs.len()];
        for (i, u) in unit_of.iter().enumerate() {
            members[*u].push(i);
        }
        let pointers = image.pointers();
        let pointed: BTreeSet<u64> = pointers.iter().map(|p| p.1).collect();
        let exported: BTreeSet<u64> = e
            .dynsym
            .iter()
            .filter(|s| s.exported())
            .map(|s| s.value)
            .collect();
        // Entered by the loader or through a pointer the loader writes.
        let loader: BTreeSet<u64> = resolvers
            .iter()
            .map(|i| fs[*i].start)
            .chain(e.init_fini.iter().copied())
            .chain([e.entry])
            .collect();
        let entered = (0..fs.len())
            .map(|i| {
                let a = fs[i].start;
                let refs = range(&code, a, a.saturating_add(1));
                members[unit_of[i]].len() == 1
                    || loader.contains(&a)
                    || refs.is_empty()
                    || pointed.contains(&a)
                    || exported.contains(&a)
                    || refs.iter().any(|r| {
                        r.kind != Use::Jump
                            || r.from == NO_FN
                            || unit_of[r.from as usize] != unit_of[i]
                    })
            })
            .collect();
        // Functions that never return: no return, no unknown jump, and every
        // jump out goes to another such function.
        let mut outs: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
        for r in code
            .iter()
            .filter(|r| r.kind == Use::Jump && r.from != NO_FN)
        {
            outs.entry(r.from as usize).or_default().push(r.to);
        }
        let called = code.iter().filter(|r| r.kind != Use::Jump).map(|r| r.to);
        let called: BTreeSet<u64> = called.chain(pointed.iter().copied()).collect();
        let others = |a: u64| behind(e, b, fs, a).is_none_or(|f| called.contains(&f));
        let mut noreturn: BTreeSet<u64> = BTreeSet::new();
        loop {
            let n = noreturn.len();
            for (i, f) in fs.iter().enumerate() {
                let x = &ends[i];
                if x.ret || x.indirect || noreturn.contains(&f.start) {
                    continue;
                }
                let stops =
                    |t: &u64| noreturn.contains(t) || image.import(*t).is_some_and(noreturn_name);
                let jumps = outs.get(&i).map_or(&[][..], |v| v);
                if jumps.iter().all(stops) && ends_for_good(e, b, f, &stops, &others) {
                    noreturn.insert(f.start);
                }
            }
            if noreturn.len() == n {
                break;
            }
        }
        let sized = |v: &[crate::elf::Symbol]| {
            let mut o: Vec<(u64, u64, String)> = v
                .iter()
                .filter(|s| s.typ == 1 && s.defined && s.size > 0)
                .map(|s| (s.value, s.value + s.size, s.name.clone()))
                .collect();
            o.sort();
            o
        };
        let mut symbols = sized(&e.symtab);
        symbols.extend(sized(&e.dynsym));
        symbols.sort();
        symbols.dedup();
        let takes = code.iter().chain(&data).filter(|r| r.kind == Use::Take).map(|r| r.to);
        let words = pointers.iter().map(|p| p.1);
        let mut named: Vec<u64> = takes.chain(words).collect();
        named.sort_unstable();
        named.dedup();
        let resolver_units: BTreeSet<usize> = resolvers.iter().map(|i| unit_of[*i]).collect();
        let interesting = ends
            .iter()
            .enumerate()
            .filter(|(_, x)| x.cpuid)
            .map(|(i, _)| unit_of[i])
            .chain(resolver_units.iter().copied())
            .collect();
        Solver {
            file: File {
                fs,
                image,
                bytes: b,
                elf: e,
                unit_of,
                members,
                entered,
                pads: landing_pads(e, b),
                noreturn,
                consts,
                inline: BTreeSet::new(),
                units: RefCell::new(HashMap::new()),
                reads: RefCell::new(HashMap::new()),
                broken: RefCell::new(HashMap::new()),
                takes: RefCell::new(HashMap::new()),
                named,
                called,
                derived: RefCell::new(BTreeSet::new()),
                changes: RefCell::new(HashMap::new()),
                tm_ips: BTreeSet::new(),
                resolvers: resolver_units,
            },
            code,
            data,
            seen,
            pointers,
            symbols,
            // Found by name, whatever type and size the symbol has.
            exported: e
                .dynsym
                .iter()
                .filter(|s| s.exported() && s.value != 0)
                .map(|s| (s.value, s.value.saturating_add(s.size.max(1)), s.name.clone()))
                .collect(),
            runtime: Vec::new(),
            interesting,
            cells: BTreeMap::new(),
            rejected: BTreeMap::new(),
            banned: Vec::new(),
            open_to_all: e
                .dynsym
                .iter()
                .filter(|s| s.exported() && matches!(s.typ, 2 | 10))
                .filter_map(|s| func_at(fs, s.value))
                .collect(),
            facts_seen: BTreeMap::new(),
            pointer_cells: BTreeSet::new(),
            results: BTreeMap::new(),
            escapes: BTreeSet::new(),
            passed: BTreeSet::new(),
            lost: BTreeSet::new(),
            events: BTreeMap::new(),
            mem: Memory::default(),
            spent: 0,
            holds: OnceCell::new(),
            inside: BTreeMap::new(),
        }
    }

    fn unit_of_ref(&self, r: &Ref) -> Option<usize> {
        (r.from != NO_FN).then(|| self.file.unit_of[r.from as usize])
    }

    /// Finds the feature cells and everything that tests them. False: gave up.
    fn cells(&mut self) -> bool {
        // Functions whose callees are followed from now on; `None`: the cells
        // changed, start over.
        let mut again: Option<BTreeSet<u64>> = None;
        for _ in 0..MAX_ROUNDS {
            if self.interesting.len() > MAX_UNITS {
                return false;
            }
            self.fixpoint(again);
            if self.spent > TOTAL_BUDGET {
                return false;
            }
            let followed = self.file.inline.clone();
            let rejected = self.reject();
            let added = self.candidates();
            self.callers();
            let new: BTreeSet<u64> = self
                .file
                .inline
                .difference(&followed)
                .flat_map(|u| &self.file.members[*u])
                .map(|m| self.file.fs[*m].start)
                .collect();
            if !rejected && !added && new.is_empty() {
                return true;
            }
            again = (!rejected && !added).then_some(new);
        }
        false
    }

    /// Analyses the interesting functions until the cells are stable: all of
    /// them, or only what calls one of `again`.
    fn fixpoint(&mut self, again: Option<BTreeSet<u64>>) {
        let stale: BTreeSet<usize> = match &again {
            None => self.interesting.clone(),
            Some(new) => self
                .interesting
                .iter()
                .filter(|u| {
                    self.results
                        .get(u)
                        .is_none_or(|o| !o.opaque.is_disjoint(new))
                })
                .copied()
                .collect(),
        };
        // A function that stores to a cell may now store something better:
        // the cells only ever get weaker, so start over.
        let restart = again.is_none()
            || stale.iter().any(|u| {
                self.events.get(u).is_some_and(|e| {
                    e.stores
                        .iter()
                        .any(|(a, n, _, _)| self.mem.overlapping(*a, *n as u64).next().is_some())
                })
            });
        let mut work: VecDeque<usize> = if restart {
            self.mem = Memory::default();
            for (a, (size, _)) in &self.cells {
                self.mem
                    .cells
                    .insert(*a, (*size, self.file.image.value(*a, *size)));
            }
            self.results.clear();
            self.events.clear();
            self.lost.clear();
            self.interesting.iter().copied().collect()
        } else {
            stale.into_iter().collect()
        };
        let mut queued: BTreeSet<usize> = work.iter().copied().collect();
        let mut memo = BTreeMap::new();
        while let Some(u) = work.pop_front() {
            queued.remove(&u);
            let unit = self.file.unit(u);
            let mut ev = Events::default();
            let o = match self.inside.get(&u) {
                Some(why) => Outcome {
                    fail: Some(why.clone()),
                    ..Default::default()
                },
                None => Flow::new(&self.file, &self.mem, &mut ev, &mut memo).unit(&unit),
            };
            self.spent = self.spent.saturating_add(o.steps);
            if self.spent > TOTAL_BUDGET {
                // `cells` gives up: nothing of these results is used.
                return;
            }
            let mut lost = Loss::default();
            let mut dirty = BTreeSet::new();
            for (a, size, v, _) in &ev.stores {
                let hit: Vec<u64> = self
                    .mem
                    .overlapping(*a, *size as u64)
                    .map(|x| x.0)
                    .collect();
                if !hit.is_empty() && self.mem.store(*a, *size, v, &mut lost) {
                    dirty.extend(hit);
                }
            }
            self.lost.extend(lost.addrs);
            self.events.insert(u, ev);
            self.results.insert(u, o);
            if !dirty.is_empty() {
                memo.clear();
                for (k, r) in &self.results {
                    if r.reads.iter().any(|c| dirty.contains(c)) && queued.insert(*k) {
                        work.push_back(*k);
                    }
                }
            }
        }
        self.escapes = self.lost.clone();
        self.passed.clear();
        for e in self.events.values() {
            self.escapes.extend(&e.escapes);
            self.passed.extend(&e.passed);
        }
        self.pointer_cells.clear();
        for (a, (_, v)) in &self.mem.cells {
            self.facts_seen.insert(*a, v.all_facts());
            let code = |x: &(u64, Facts)| self.file.image.region(x.0) == Region::Code;
            if v.alts().is_some_and(|l| l.iter().any(code)) {
                self.pointer_cells.insert(*a);
            }
        }
    }

    /// Drops cells that turned out not to be private. True when any did.
    fn reject(&mut self) -> bool {
        // A pointer passed to a small function of this file: follow it there.
        let mut follow = BTreeSet::new();
        for (t, a) in &self.passed {
            if !self.cells.values().any(|(_, o)| o.pointers().contains(a)) {
                continue;
            }
            match self.file.func_at(*t) {
                Some(f)
                    if self.file.fs[f].start == *t
                        && self.file.fs[f].end - t <= MAX_FOLLOW
                        && !self.file.inline.contains(&self.file.unit_of[f]) =>
                {
                    follow.insert(self.file.unit_of[f]);
                }
                _ => {
                    self.escapes.insert(*a);
                }
            }
        }
        let mut bad: Vec<(u64, String)> = Vec::new();
        for (a, (_, o)) in &self.cells {
            // The run-time libraries' own objects are private to their
            // initialiser by construction; a pointer left in a register is
            // not a use.
            let private = o.runtime.is_some();
            let escaped = (!private)
                .then(|| {
                    self.escapes
                        .range(o.pointers())
                        .find(|t| self.reaches(o, **t))
                })
                .flatten();
            let why = if let Some(x) = escaped {
                Some(format!("a pointer to it ({:#x}) is passed on", x))
            } else {
                range(&self.data, o.below(), o.hi).iter().find_map(|r| {
                    if !r.touches(o.lo, o.hi) {
                        return None;
                    }
                    let u = self.unit_of_ref(r)?;
                    let why = self.results.get(&u)?.fail.as_ref()?;
                    if private && !self.runs_cpuid(u) {
                        return None;
                    }
                    Some(format!(
                        "it is used by {}, which cannot be analysed ({})",
                        self.file.name(r.from as usize),
                        why
                    ))
                })
            };
            if let Some(w) = why {
                bad.push((*a, w));
            }
        }
        for (a, w) in &bad {
            if let Some((_, o)) = self.cells.remove(a) {
                self.banned.push((o.lo, o.hi));
            }
            self.rejected.insert(*a, w.clone());
        }
        self.interesting.extend(&follow);
        self.file.inline.extend(&follow);
        !bad.is_empty()
    }

    /// Adds cells for new stores of feature values. True when any was added.
    fn candidates(&mut self) -> bool {
        self.recognise();
        let mut new: BTreeMap<u64, (u32, Facts)> = BTreeMap::new();
        for (a, size, v, says) in self.events.values().flat_map(|e| &e.stores) {
            if *says {
                let e = new.entry(*a).or_insert((*size, 0));
                e.0 = e.0.max(*size);
                e.1 |= v.all_facts();
            }
        }
        let mut changed = false;
        for (a, (size, facts)) in new {
            let f = self.facts_seen.entry(a).or_insert(0);
            *f |= facts;
            let recognised = self.runtime.iter().any(|o| o.lo <= a && a < o.hi);
            if self.banned.iter().any(|(lo, hi)| *lo <= a && a < *hi)
                || self.rejected.contains_key(&a) && !recognised
            {
                continue;
            }
            let covered = self
                .cells
                .range(..=a)
                .next_back()
                .is_some_and(|(c, (s, _))| c + *s as u64 >= a + size as u64);
            if covered {
                continue;
            }
            match self.private(a, size) {
                Ok(o) => {
                    // One cell for overlapping accesses.
                    let (mut lo, mut hi) = (a, a + size as u64);
                    let old: Vec<u64> = self
                        .cells
                        .iter()
                        .filter(|(c, (s, _))| **c < hi && **c + *s as u64 > lo)
                        .map(|(c, _)| *c)
                        .collect();
                    for c in old {
                        let (s, _) = self.cells.remove(&c).expect("just listed");
                        lo = lo.min(c);
                        hi = hi.max(c + s as u64);
                    }
                    if hi - lo > 8 {
                        self.rejected
                            .insert(a, "it is stored in overlapping parts".into());
                        self.banned.push((lo, hi));
                    } else {
                        self.rejected.remove(&a);
                        for r in range(&self.data, o.below(), o.hi + SLACK) {
                            self.interesting.extend(self.unit_of_ref(r));
                        }
                        self.cells.insert(lo, ((hi - lo) as u32, o));
                    }
                    changed = true;
                }
                Err(w) => {
                    self.rejected.insert(a, w);
                }
            }
        }
        changed
    }

    /// A pointer to `t` can be used to reach the object: it points into it,
    /// or near it and not into another object.
    fn reaches(&self, o: &Object, t: u64) -> bool {
        (o.lo..o.hi).contains(&t)
            || o.pointers().contains(&t)
                && !self.symbols.iter().any(|(lo, hi, _)| *lo <= t && t < *hi)
    }

    fn runs_cpuid(&self, u: usize) -> bool {
        self.file
            .unit(u)
            .code
            .iter()
            .any(|x| x.mnemonic() == Mnemonic::Cpuid)
    }

    /// The object a cell belongs to, if every access to it can be seen.
    fn private(&self, a: u64, size: u32) -> Result<Object, String> {
        let hi = a + size as u64;
        if self.file.image.copied(a, hi) {
            return Err("another module's data is copied there".into());
        }
        let covering = self
            .symbols
            .iter()
            .filter(|(lo, h, _)| *lo <= a && hi <= *h)
            .max_by_key(|(lo, h, _)| h - lo);
        let o = match covering {
            Some((lo, h, n)) => Object {
                lo: *lo,
                hi: *h,
                runtime: if n.contains("std_detect") && n.contains("5CACHE") {
                    Some("std_detect")
                } else if matches!(n.as_str(), "__cpu_model" | "__cpu_features2") {
                    Some("cpu_model")
                } else {
                    None
                },
            },
            None => match self.runtime.iter().find(|o| o.lo <= a && hi <= o.hi) {
                Some(o) => o.clone(),
                None => {
                    // No symbol says where the object starts. Accept only
                    // when no address that could be its start is taken.
                    let s = self.file.image.section_start(a).saturating_sub(SLACK);
                    let below = range(&self.data, s, hi + SLACK)
                        .iter()
                        .find(|r| r.kind == Use::Take && !self.tm_clones(r))
                        .map(|r| r.to)
                        .or_else(|| {
                            // __dso_handle points to itself.
                            self.pointers
                                .iter()
                                .find(|(p, t, _)| *t >= s && *t < hi + SLACK && p != t)
                                .map(|x| x.1)
                        });
                    if let Some(x) = below {
                        return Err(format!(
                            "no symbol gives the object's bounds, and a pointer to {:#x} could reach it",
                            x
                        ));
                    }
                    Object {
                        lo: a,
                        hi,
                        runtime: None,
                    }
                }
            },
        };
        // The run-time library's own are written by its own code alone.
        let own = |n: &str| matches!(n, "__cpu_model" | "__cpu_features2");
        if let Some((_, _, n)) = self.exported.iter().find(|(lo, h, n)| *lo < o.hi && o.lo < *h && !own(n)) {
            return Err(format!("{} is exported: other modules can write it", n));
        }
        if let Some((p, _, _)) = self
            .pointers
            .iter()
            .find(|(p, t, _)| self.reaches(&o, *t) && p != t)
        {
            return Err(format!("a pointer to it is stored at {:#x}", p));
        }
        if let Some(r) = range(&self.data, o.below(), o.hi)
            .iter()
            .find(|r| r.from == NO_FN && r.touches(o.lo, o.hi) && !self.tm_clones(r))
        {
            return Err(format!(
                "code outside every known function uses it at {:#x}",
                r.ip
            ));
        }
        Ok(o)
    }

    /// The start-up code's `(de)register_tm_clones`: takes the address of the
    /// end of the data only to compare it with itself (when the table is empty;
    /// the same address twice means the call after it never runs). A function
    /// of at most 64 bytes that does `lea rdi, [X]; lea rax|rsi, [X]; cmp|sub`
    /// or `mov r32, X; cmp|sub r64, X`.
    fn tm_clones(&self, r: &Ref) -> bool {
        // The function, or in a stripped file the code between two known
        // functions.
        let fs = self.file.fs;
        let (lo, hi) = if r.from == NO_FN {
            let i = fs.partition_point(|f| f.start <= r.ip);
            let lo = if i > 0 {
                fs[i - 1].end
            } else {
                r.ip.saturating_sub(64)
            };
            (lo, fs.get(i).map_or(r.ip + 64, |f| f.start))
        } else {
            let f = &fs[r.from as usize];
            (f.start, f.end)
        };
        if hi.saturating_sub(lo) > 512 {
            return false;
        }
        let Some(o) = self.file.elf.vaddr_to_off(lo) else {
            return false;
        };
        let b = self
            .file
            .bytes
            .get(o..o + (hi - lo) as usize)
            .unwrap_or(&[]);
        let x: Vec<Instruction> = Decoder::with_ip(64, b, lo, DecoderOptions::NONE)
            .iter()
            .collect();
        let at = |i: &Instruction| -> Option<u64> {
            if i.is_ip_rel_memory_operand() && i.mnemonic() == Mnemonic::Lea {
                Some(i.ip_rel_memory_address())
            } else {
                (0..i.op_count())
                    .find(|k| {
                        matches!(i.op_kind(*k), OpKind::Immediate32 | OpKind::Immediate32to64)
                    })
                    .map(|k| i.immediate(k))
            }
        };
        x.windows(3).any(|w| {
            if !(w[0].ip()..w[0].ip() + 48).contains(&r.ip) {
                return false;
            }
            let lea = |i: &Instruction| i.mnemonic() == Mnemonic::Lea && at(i) == Some(r.to);
            let cmp = |i: &Instruction| matches!(i.mnemonic(), Mnemonic::Cmp | Mnemonic::Sub);
            let pie = lea(&w[0]) && lea(&w[1]) && cmp(&w[2]) && {
                let regs = [w[2].op0_register(), w[2].op1_register()];
                regs.contains(&w[0].op0_register()) && regs.contains(&w[1].op0_register())
            };
            let fixed = w[0].mnemonic() == Mnemonic::Mov
                && at(&w[0]) == Some(r.to)
                && cmp(&w[1])
                && at(&w[1]) == Some(r.to)
                && w[1].op0_register().full_register() == w[0].op0_register().full_register();
            (pie || fixed) && skips(&x, w[2].ip())
        })
    }

    /// In a file without symbols: Rust's `std_detect` cache and libgcc's
    /// `__cpu_model`, from what their initialisers store.
    fn recognise(&mut self) {
        let mut found = Vec::new();
        for (u, e) in &self.events {
            let stores = &e.stores;
            if !self.runs_cpuid(*u) {
                continue;
            }
            // std_detect: a word with the first features in std's order and
            // the top bit always set ("initialised"), then more such words.
            let words: BTreeMap<u64, &V> = stores
                .iter()
                .filter(|(_, n, v, _)| *n == 8 && v.bit(63).1 == IMPOSSIBLE)
                .map(|(a, _, v, _)| (*a, v))
                .collect();
            for (a, v) in &words {
                let b = v.bits();
                let layout = STD_DETECT_BITS.iter().all(|(k, n)| {
                    let f = b[*k as usize].0;
                    !cpu::impossible(f) && cpu::closure(f) & cpu::named(n) != 0
                });
                if layout {
                    let mut hi = a + 8;
                    while words.contains_key(&hi) {
                        hi += 8;
                    }
                    found.push(Object {
                        lo: *a,
                        hi,
                        runtime: Some("std_detect"),
                    });
                }
            }
            // __cpu_model: single feature bits set in one word at offset 12,
            // at the places the ABI gives them.
            let mut bits: BTreeMap<u64, (BTreeSet<u32>, bool)> = BTreeMap::new();
            for (a, _, v, _) in stores.iter().filter(|s| s.1 == 4) {
                let b = v.bits();
                for (k, name) in CPU_MODEL_BITS {
                    let x = b[*k as usize];
                    if x.1 == IMPOSSIBLE && !cpu::impossible(x.0) {
                        let e = bits.entry(*a).or_default();
                        if cpu::closure(x.0) & cpu::named(name) != 0 {
                            e.0.insert(*k);
                        } else {
                            e.1 = true;
                        }
                    }
                }
            }
            for (a, (good, wrong)) in bits {
                if good.len() < 15 || wrong || a < 12 {
                    continue;
                }
                let all: BTreeSet<u64> = stores.iter().map(|s| s.0).collect();
                found.push(Object {
                    lo: a - 12,
                    hi: a + 4,
                    runtime: Some("cpu_model"),
                });
                // __cpu_features2, wherever it was placed.
                for s in all.iter().filter(|s| **s >= a + 4 || **s < a - 12) {
                    let first = !all.contains(&s.wrapping_sub(4)) || s.wrapping_sub(4) == a;
                    if first {
                        let mut hi = s + 4;
                        while all.contains(&hi) && hi != a - 12 {
                            hi += 4;
                        }
                        found.push(Object {
                            lo: *s,
                            hi,
                            runtime: Some("cpu_model"),
                        });
                    }
                }
            }
        }
        for o in found {
            if !self.runtime.iter().any(|x| x.lo == o.lo && x.hi == o.hi) {
                self.runtime.push(o);
            }
        }
    }

    /// Callers that learn features from a call are analysed too, with the
    /// callee evaluated in their context.
    fn callers(&mut self) {
        let tell: Vec<usize> = self
            .results
            .iter()
            .filter(|(u, o)| {
                let small = || self.file.unit(**u).code.len() <= SMALL;
                // A dispatcher is better analysed on its own: only there are
                // calls through pointers recorded.
                let dispatcher =
                    || o.dispatches || o.reads.iter().any(|c| self.pointer_cells.contains(c));
                // A small cpuid helper whose arguments choose the bit.
                let helper = || {
                    let args = [7, 6, 2, 1, 8, 9].iter().fold(0u16, |m, r| m | 1 << r);
                    small()
                        && self.runs_cpuid(**u)
                        && self.file.members[**u]
                            .iter()
                            .any(|m| self.file.reads(self.file.fs[*m].start) & args != 0)
                };
                (o.informs_caller
                    || o.needs_caller
                    || !o.reads.is_empty() && small() && !dispatcher()
                    || helper())
                    && o.fail.is_none()
                    && !self.file.inline.contains(u)
            })
            .map(|(u, _)| *u)
            .collect();
        for u in &tell {
            self.file.inline.insert(*u);
            for m in self.file.members[*u].clone() {
                let a = self.file.fs[m].start;
                for r in range(&self.code, a, a + 1) {
                    if r.kind != Use::Take {
                        self.interesting.extend(self.unit_of_ref(r));
                    }
                }
            }
        }
    }

    /// Why a unit can be entered with nothing proven; `None`: only by the
    /// calls and jumps in `incoming`.
    fn open(&self, u: usize, taken: &Taken) -> Option<Reason> {
        for &m in &self.file.members[u] {
            let f = &self.file.fs[m];
            if self.open_to_all.contains(&m) {
                return Some(Reason {
                    code: "exported",
                    text: format!("{} is exported: any module can call it", self.file.name(m)),
                });
            }
            if let Some(r) = taken.unfollowed.get(&f.start) {
                return Some(Reason {
                    code: "ifunc_not_followed",
                    text: format!(
                        "the ifunc resolver {} takes the address of {}, but what it returns cannot be followed",
                        self.file.name(*r),
                        self.file.name(m)
                    ),
                });
            }
            if taken.starts.contains(&f.start) {
                return Some(Reason {
                    code: "address_taken",
                    text: format!(
                        "the address of {} is taken: it may be called through a pointer",
                        self.file.name(m)
                    ),
                });
            }
        }
        None
    }

    /// What each resolver returns: (implementation address, facts proven on
    /// the paths that return it).
    fn selections(&self) -> BTreeMap<usize, &Vec<(u64, Facts)>> {
        self.file
            .resolvers
            .iter()
            .filter_map(|u| {
                let o = self.results.get(u).filter(|o| o.fail.is_none())?;
                Some((*u, o.returns.as_ref()?))
            })
            .collect()
    }

    /// Function starts (or any address in a function, when something other
    /// than a jump inside its unit leads to its middle) that can be reached
    /// by something other than visible direct calls.
    fn taken(&self) -> Taken {
        let f = &self.file;
        let selections = self.selections();
        let mut unfollowed = BTreeMap::new();
        let mut t = BTreeSet::new();
        let mut add = |a: u64| {
            if let Some(i) = f.func_at(a) {
                t.insert(f.fs[i].start);
            }
        };
        let e = f.elf;
        add(e.entry);
        e.init_fini.iter().for_each(|a| add(*a));
        for (_, a, _) in &self.pointers {
            add(*a);
        }
        for r in &e.relocs {
            if e.is_irelative(r.typ) {
                add(r.addend as u64);
            }
        }
        for s in e.symtab.iter().chain(&e.dynsym) {
            if s.defined && s.typ == crate::elf::STT_GNU_IFUNC {
                add(s.value);
            }
        }
        for a in self.escapes.iter().chain(self.passed.iter().map(|x| &x.1)) {
            if let Some(i) = f.func_at(*a) {
                if f.fs[i].start == *a {
                    add(*a);
                }
            }
        }
        for r in &self.code {
            let Some(i) = f.func_at(r.to) else { continue };
            let start = f.fs[i].start == r.to;
            let seen = self
                .unit_of_ref(r)
                .and_then(|u| self.results.get(&u))
                .is_some_and(|o| o.fail.is_none() && o.at(r.ip).is_some());
            let resolver = self.unit_of_ref(r).filter(|u| f.resolvers.contains(u));
            match r.kind {
                // A resolver: only what it is seen to return is a selection;
                // anything else it names may go anywhere.
                Use::Take if start && resolver.is_some() => {
                    let u = resolver.expect("checked");
                    let selected = seen
                        && selections.get(&u).is_some_and(|l| {
                            f.unit_of[i] != u && l.iter().any(|x| x.0 == r.to)
                        });
                    if !selected {
                        add(r.to);
                        unfollowed.insert(r.to, r.from as usize);
                    }
                }
                // Followed by the flow analysis: an escape would be listed.
                Use::Take if start && seen => {}
                Use::Take => add(r.to),
                _ if r.from == NO_FN => add(r.to),
                Use::Call if !start => add(r.to),
                _ => {}
            }
        }
        // A returned address inside a function: it can be entered there.
        for (a, _) in selections.values().flat_map(|l| l.iter()) {
            if let Some(i) = f.func_at(*a).filter(|i| f.fs[*i].start != *a) {
                t.insert(f.fs[i].start);
            }
        }
        Taken {
            starts: t,
            unfollowed,
        }
    }

    /// Calls into every unit that the flow analysis and the references show,
    /// and which of them are selections of a resolver.
    fn incoming(&self) -> (Incoming, Selected) {
        let f = &self.file;
        // Calls and jumps between units: target unit to (from unit, ip, facts).
        let mut direct: BTreeSet<(u64, u64)> = BTreeSet::new();
        let mut incoming: Incoming = HashMap::new();
        for r in &self.code {
            let (Some(u), Some(t)) = (self.unit_of_ref(r), f.func_at(r.to)) else {
                continue;
            };
            let tu = f.unit_of[t];
            if r.kind == Use::Take || (r.kind == Use::Jump && tu == u) {
                continue;
            }
            let local = match self.results.get(&u) {
                // Not analysed: nothing is tested there.
                None => Some(0),
                Some(o) if o.fail.is_some() => Some(0),
                Some(o) => o.out.get(&(r.ip, r.to)).copied(),
            };
            direct.insert((r.ip, r.to));
            incoming.entry(tu).or_default().push((u, r.ip, local));
        }
        // Through function pointers the analysis resolved.
        for (u, o) in &self.results {
            for ((ip, t), p) in &o.out {
                if direct.contains(&(*ip, *t)) {
                    continue;
                }
                if let Some(x) = f.func_at(*t) {
                    if f.fs[x].start == *t && f.unit_of[x] != *u {
                        incoming
                            .entry(f.unit_of[x])
                            .or_default()
                            .push((*u, *ip, Some(*p)));
                    }
                }
            }
        }
        // Through the pointers ifunc resolvers return: a call made with what
        // is proven where each is chosen.
        let mut selected: Selected = HashMap::new();
        for (u, list) in self.selections() {
            for (t, p) in list {
                let Some(x) = f.func_at(*t).filter(|x| f.fs[*x].start == *t) else {
                    continue;
                };
                if f.unit_of[x] == u {
                    continue;
                }
                let lea = range(&self.code, *t, t.saturating_add(1))
                    .iter()
                    .find(|r| r.kind == Use::Take && self.unit_of_ref(r) == Some(u));
                // Returned without being named there: still a call with these
                // facts.
                let (ip, from) = lea.map_or((f.fs[x].start, u), |r| (r.ip, r.from as usize));
                incoming
                    .entry(f.unit_of[x])
                    .or_default()
                    .push((u, ip, Some(*p)));
                selected.insert((f.unit_of[x], ip), (from, x));
            }
        }
        (incoming, selected)
    }

    fn verdicts(&self, needs: &[Need], e: &entries::Entries) -> Result2 {
        let f = &self.file;
        let ctx = Context {
            s: self,
            incoming: &e.incoming,
            selected: &e.selected,
            open: &e.open,
            entry: &e.entry,
        };
        // The same facts for the same need in one function: one verdict (its
        // evidence is that of the first site).
        type Key = (Option<usize>, Option<Facts>, Option<Facts>, Facts);
        let mut known: HashMap<Key, Rc<Verdict>> = HashMap::new();
        let verdicts: Vec<Option<Rc<Verdict>>> = needs
            .iter()
            .map(|n| {
                let at = n.function.and_then(|i| ctx.local(f.unit_of[i], n.ip));
                let odd = n.overlap
                    || n.function
                        .is_some_and(|i| f.unit(f.unit_of[i]).index(n.ip).is_none());
                if odd {
                    return Some(Rc::new(ctx.verdict(n)));
                }
                let v = known
                    .entry((n.function, at, n.facts, n.os))
                    .or_insert_with(|| Rc::new(ctx.verdict(n)));
                Some(v.clone())
            })
            .collect();
        Result2 {
            origins: vec![None; verdicts.len()],
            verdicts,
            flags: self.flags(),
            analysed: self.results.len(),
            not_analysable: self.results.values().filter(|o| o.fail.is_some()).count(),
        }
    }

    /// The second proof, for what the first one left because of a pointer.
    fn second(&self, needs: &[Need], unread: bool, r: &mut Result2) {
        let asked = |v: &Option<Rc<Verdict>>| v.as_deref().is_some_and(origin::applies);
        let wanted: BTreeSet<usize> = needs
            .iter()
            .zip(&r.verdicts)
            .filter(|(_, v)| asked(v))
            .filter_map(|(n, _)| n.function.map(|i| self.file.unit_of[i]))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let o = self.origins(&wanted, unread);
        type Key = (Option<usize>, Facts, Option<Facts>, Facts);
        type Said = Result<Rc<Verdict>, Option<Rc<Reason>>>;
        let mut known: HashMap<Key, Said> = HashMap::new();
        for (i, n) in needs.iter().enumerate() {
            if !asked(&r.verdicts[i]) {
                continue;
            }
            let local = n.function.map_or(0, |f| self.facts_at(self.file.unit_of[f], n.ip));
            let said = known
                .entry((n.function, local, n.facts, n.os))
                .or_insert_with(|| o.verdict(self, n).map(Rc::new).map_err(|w| w.map(Rc::new)));
            match said {
                Ok(v) if counts(ORIGIN) => r.verdicts[i] = Some(v.clone()),
                Ok(v) => r.origins[i] = Some(Origin::Proven(v.clone())),
                Err(w) => r.origins[i] = w.clone().map(Origin::Not),
            }
        }
    }

    fn symbol(&self, a: u64) -> Option<String> {
        self.symbols
            .iter()
            .find(|(lo, hi, _)| *lo <= a && a < *hi)
            .map(|(lo, _, n)| {
                if a == *lo {
                    demangle(n)
                } else {
                    format!("{}+{:#x}", demangle(n), a - lo)
                }
            })
    }

    fn flags(&self) -> Vec<FeatureFlag> {
        let mut v: BTreeMap<u64, FeatureFlag> = BTreeMap::new();
        let mut add = |a: u64, runtime, why: Option<String>| {
            let features = cpu::names(cpu::features(self.facts_seen.get(&a).copied().unwrap_or(0)));
            if !features.is_empty() {
                v.insert(
                    a,
                    FeatureFlag {
                        address: format!("{:#x}", a),
                        symbol: self.symbol(a),
                        runtime,
                        features,
                        not_followed: why,
                    },
                );
            }
        };
        for (a, w) in &self.rejected {
            add(*a, None, Some(w.clone()));
        }
        for (a, (_, o)) in &self.cells {
            add(*a, o.runtime, None);
        }
        v.into_values().collect()
    }
}

/// Function starts that can be reached through a pointer the analysis does
/// not follow; `unfollowed`: those an ifunc resolver names (with it).
struct Taken {
    starts: BTreeSet<u64>,
    unfollowed: BTreeMap<u64, usize>,
}

/// (unit, address in the resolver) of an entry that is an ifunc selection:
/// (resolver, implementation).
type Selected = HashMap<(usize, u64), (usize, usize)>;

/// What the backward walk over a proof finds.
#[derive(Default)]
struct Trace {
    branches: Vec<u64>,
    callers: Vec<u64>,
    ifunc: Option<(usize, usize)>,
}

/// Calls into each unit: (calling unit, call address, facts there; `None`:
/// the analysis did not reach the call).
type Incoming = HashMap<usize, Vec<(usize, u64, Option<Facts>)>>;

struct Context<'a, 'b> {
    s: &'a Solver<'b>,
    incoming: &'a Incoming,
    selected: &'a Selected,
    open: &'a HashMap<usize, Option<Reason>>,
    entry: &'a HashMap<usize, Facts>,
}

impl Context<'_, '_> {
    /// What the function itself proves before an instruction; `None`: the
    /// analysis did not get there.
    fn local(&self, u: usize, ip: u64) -> Option<Facts> {
        match self.s.results.get(&u) {
            Some(o) if o.fail.is_none() => o.at(ip),
            _ => Some(0),
        }
    }

    fn verdict(&self, n: &Need) -> Verdict {
        let unproven = |tested: Facts, code, text: String| Verdict::Unproven {
            tested: cpu::names(cpu::features(tested)),
            reason: Reason { code, text },
        };
        let Some(i) = n.function else {
            return unproven(0, "no_function", "code outside every known function".into());
        };
        let f = &self.s.file;
        let u = f.unit_of[i];
        let entry = self.entry.get(&u).copied().unwrap_or(0);
        // What the flow analysis followed has other instructions there.
        if n.overlap || f.unit(u).index(n.ip).is_none() {
            return unproven(
                0,
                "overlapping_instructions",
                "this instruction starts inside another one: a branch leads into the middle of an instruction, or data is decoded as code".into(),
            );
        }
        let Some(local) = self.local(u, n.ip) else {
            return unproven(
                entry,
                "not_reached",
                "the analysis found no path to this code".into(),
            );
        };
        let p = local | entry;
        if cpu::impossible(p) {
            return unproven(
                0,
                "never_true",
                "the condition is never true in this file".into(),
            );
        }
        let all = cpu::closure(p);
        let Some(need) = n.facts else {
            return unproven(
                p,
                "no_cpuid_bit",
                "no CPUID bit is known for this feature".into(),
            );
        };
        if all & need == need {
            let mut t = Trace::default();
            self.trace(u, Some(n.ip), need, &mut t, 0);
            let Trace {
                mut branches,
                callers,
                ifunc,
            } = t;
            branches.sort();
            branches.dedup();
            branches.truncate(4);
            return Verdict::Guarded {
                tests: cpu::names(p),
                branches: branches.iter().map(|a| f.place(*a)).collect(),
                callers: callers.iter().take(4).map(|a| f.place(*a)).collect(),
                os_checked: (n.os != 0).then_some(p & n.os == n.os),
                ifunc,
                named: None,
            };
        }
        let missing = cpu::names(need & !all).join(", ");
        if cpu::features(p) != 0 {
            return unproven(
                p,
                "other_feature_tested",
                format!(
                    "the tests on the way prove {}, not {}",
                    cpu::names(cpu::features(p)).join(", "),
                    missing
                ),
            );
        }
        if let Some(w) = self.s.results.get(&u).and_then(|o| o.fail.as_ref()) {
            return unproven(
                0,
                "not_analysable",
                match self.s.inside.get(&u) {
                    Some(why) => why.clone(),
                    None => format!("{} cannot be analysed: {}", f.name(i), w),
                },
            );
        }
        if let Some(Some(r)) = self.open.get(&u) {
            return Verdict::Unproven {
                tested: Vec::new(),
                reason: r.clone(),
            };
        }
        let calls = self.incoming.get(&u);
        match calls.and_then(|c| {
            c.iter().find(|(g, _, p)| {
                let q = p.unwrap_or(0) | self.entry.get(g).copied().unwrap_or(0);
                cpu::closure(q) & need != need
            })
        }) {
            Some((_, ip, _)) => unproven(
                0,
                "unguarded_call",
                match self.selected.get(&(u, *ip)) {
                    Some((r, _)) => format!(
                        "the ifunc resolver {} returns it without a test of {}",
                        f.name(*r),
                        missing
                    ),
                    None => format!("reached from {} without a test of {}", f.place(*ip), missing),
                },
            ),
            None => unproven(0, "no_caller", "no call to this function was found".into()),
        }
    }

    /// The branches after which `need` holds, backwards from `ip` (from the
    /// callers, when it holds at the entry).
    fn trace(
        &self,
        u: usize,
        ip: Option<u64>,
        need: Facts,
        t: &mut Trace,
        depth: u32,
    ) {
        let entry = self.entry.get(&u).copied().unwrap_or(0);
        if cpu::closure(entry) & need == need {
            let Some(calls) = self.incoming.get(&u) else {
                return;
            };
            if depth < 4 {
                // Selections first: they are the evidence of an ifunc.
                let selection = |c: &&(usize, u64, Option<Facts>)| self.selected.contains_key(&(u, c.1));
                let ordered = calls
                    .iter()
                    .filter(selection)
                    .chain(calls.iter().filter(|c| !selection(c)));
                for (g, at, _) in ordered.take(4) {
                    if *g == u {
                        continue;
                    }
                    match self.selected.get(&(u, *at)) {
                        Some(s) => {
                            t.ifunc.get_or_insert(*s);
                            let local = self.s.results.get(g).and_then(|o| o.at(*at));
                            if local.is_some_and(|p| cpu::closure(p) & need == need) {
                                self.trace(*g, Some(*at), need, t, depth + 1);
                            }
                        }
                        None => {
                            t.callers.push(*at);
                            self.trace(*g, Some(*at), need, t, depth + 1);
                        }
                    }
                }
            }
            return;
        }
        let (Some(ip), Some(o)) = (ip, self.s.results.get(&u)) else {
            return;
        };
        let holds = |p: Facts| cpu::closure(p | entry) & need == need;
        // Conditional call (tail jump): the branch itself is the guard.
        let Some(here) = o.at(ip) else { return };
        if !holds(here) {
            t.branches.push(ip);
            return;
        }
        let mut blocks: BTreeSet<u64> = BTreeSet::new();
        let starts: BTreeSet<u64> = o.edges.keys().flat_map(|(a, b)| [*a, *b]).collect();
        let Some(b) = starts.range(..=ip).next_back() else {
            return;
        };
        let mut work = vec![*b];
        while let Some(b) = work.pop() {
            if !blocks.insert(b) {
                continue;
            }
            for ((from, to), (branch, _)) in &o.edges {
                if *to != b {
                    continue;
                }
                if o.at(*branch).is_some_and(holds) {
                    work.push(*from);
                } else {
                    t.branches.push(*branch);
                }
            }
        }
    }
}

/// The function into which code at `a` runs, over padding; `None` when it comes
/// to a trap or to no code.
fn behind(e: &Elf, b: &[u8], fs: &[Func], a: u64) -> Option<u64> {
    let code = e.vaddr_to_off(a).and_then(|o| b.get(o..b.len().min(o + 256)))?;
    for x in Decoder::with_ip(64, code, a, DecoderOptions::NONE).iter() {
        if x.mnemonic() == Mnemonic::Int3 {
            return None;
        }
        if func_at(fs, x.ip()).is_some() || x.mnemonic() != Mnemonic::Nop {
            return Some(x.ip());
        }
    }
    None
}

/// From the comparison on, and with its result alone, the code comes to a jump
/// that is taken when both sides are the same, and returns there.
fn skips(x: &[Instruction], from: u64) -> bool {
    let at = |a: u64| x.iter().position(|i| i.ip() == a);
    let Some(i) = at(from) else {
        return false;
    };
    let registers = |x: &&Instruction| {
        x.flow_control() == FlowControl::Next && (0..x.op_count()).all(|k| x.op_kind(k) != OpKind::Memory)
    };
    let n = x[i..].iter().take(8).take_while(registers).count();
    let Some(t) = x.get(i + n).filter(|x| matches!(x.mnemonic(), Mnemonic::Je)).and_then(|x| at(x.near_branch_target())) else {
        return false;
    };
    let plain = |x: &&Instruction| matches!(x.mnemonic(), Mnemonic::Pop | Mnemonic::Nop);
    x[t..].iter().find(|x| !plain(x)).is_some_and(|x| x.flow_control() == FlowControl::Return)
}

/// The last instruction of a function without returns and unknown jumps is a
/// trap, an endless loop, or a call to a function that does not return.
/// `stops`: a call there is known not to return. `others`: as in
/// `World::for_others`; with room on the stack that it never gives back, the
/// function cannot return through the code behind it.
fn ends_for_good(
    e: &Elf,
    b: &[u8],
    f: &Func,
    stops: &dyn Fn(&u64) -> bool,
    others: &dyn Fn(u64) -> bool,
) -> bool {
    let Some(o) = e.vaddr_to_off(f.start) else {
        return false;
    };
    let Some(code) = b.get(o..o + (f.end - f.start) as usize) else {
        return false;
    };
    let mut last = None;
    let code: Vec<Instruction> = Decoder::with_ip(64, code, f.start, DecoderOptions::NONE).iter().collect();
    for x in code.iter().copied() {
        if x.is_invalid() {
            return false;
        }
        if !matches!(x.mnemonic(), Mnemonic::Nop | Mnemonic::Int3) {
            last = Some(x);
        }
    }
    let stuck = |x: &Instruction| x.next_ip() >= f.end && keeps_its_frame(&code) && others(f.end);
    last.is_some_and(|x| match x.flow_control() {
        FlowControl::Exception | FlowControl::UnconditionalBranch => true,
        FlowControl::Call => stops(&x.near_branch_target()) || stuck(&x),
        FlowControl::IndirectCall => {
            x.is_ip_rel_memory_operand() && stops(&x.ip_rel_memory_address()) || stuck(&x)
        }
        _ => false,
    })
}
