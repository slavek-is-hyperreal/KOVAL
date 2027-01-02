//! The second proof, for functions whose address is taken: not where the
//! pointer goes, but where it can come from (`docs/swarog-doctor.md`, "Where
//! an address comes from").
//!
//! Claim: if every direct way into a function happens after a test that proves
//! F, and every place where an address in it can come into being runs only
//! after such a test, then F holds whenever its code runs. Take the first
//! moment an instruction of the function runs. Control came there directly, or
//! through a value; that value was made at one of those places, earlier, and
//! what a CPU can do does not change while a program runs. So it does not
//! matter where the pointer was kept, who read it, or in which thread.
//!
//! The weight lies on "every place". A place that this module cannot see as
//! an instruction of a known function is a refusal, never an assumption: words
//! in data, symbols others can look up, offsets, bytes that are not decoded
//! for certain. What remains assumed is in the documentation.

use super::*;
use crate::elf;
use gimli::{BaseAddresses, CieOrFde, EhFrame, LittleEndian, Pointer, UnwindSection};
use iced_x86::{ConditionCode, InstructionInfo};
use std::collections::HashSet;

/// How far from its base an entry of an offset table is looked for.
const TABLE: u64 = 1 << 14;
/// Pairs of a word and a base that are looked at in one file.
const MAX_PAIRS: u64 = 2_000_000_000;
/// Instructions behind the places where addresses are taken, in one file.
const MAX_STEPS: u64 = 50_000_000;
/// How far outside a function an address still counts as its own (`f - 8`).
const NEAR: u64 = 64;
const SHF_WRITE: u64 = 1;

/// What the sweep notes for this proof, beside what `Collector` keeps.
#[derive(Default)]
pub(super) struct Seen {
    /// Addresses in constant data, or outside every section, that code names.
    /// Here `Take` also stands for an access of unknown place.
    named: Vec<Ref>,
    /// The last instruction that can run on, over padding.
    before: Option<(Instruction, u32)>,
    /// Functions that the code before them runs into: (start, the last
    /// instruction there, its function).
    runs: Vec<(u64, Instruction, u32)>,
    /// A call to the instruction behind it: code that asks where it is.
    pub(super) here: Option<u64>,
}

impl Seen {
    pub(super) fn visit(&mut self, image: &Image, fixed: bool, x: &Instruction, f: Option<usize>, fs: &[Func], aligned: bool) {
        let from = f.map_or(NO_FN, |f| f as u32);
        if aligned {
            self.run(x, f, from, fs);
        } else {
            // Instructions inside others, and then a function, or a part of it.
            let i = fs.partition_point(|f| f.start <= x.ip());
            if let Some(f) = fs.get(i).filter(|f| f.start <= x.next_ip() && !(ends(x) && f.start == x.next_ip())) {
                self.runs.push((f.start, *x, NO_FN));
            }
        }
        let to = x.near_branch_target();
        if x.flow_control() == FlowControl::Call && to == x.next_ip() {
            let i = fs.partition_point(|f| f.start < to);
            if fs.get(i).is_none_or(|f| f.start != to) {
                self.here.get_or_insert(x.ip());
            }
        }
        let mut name = |to: u64, kind: Use, size: u32| {
            if matches!(image.region(to), Region::Const | Region::No) {
                self.named.push(Ref { to, ip: x.ip(), from, kind, size });
            }
        };
        for i in 0..x.op_count() {
            match x.op_kind(i) {
                OpKind::Memory => {
                    let plain = x.memory_base() == Register::None && x.memory_index() == Register::None;
                    let to = match x.is_ip_rel_memory_operand() {
                        true => x.ip_rel_memory_address(),
                        false if fixed => x.memory_displacement64(),
                        false => continue,
                    };
                    let direct = plain || x.is_ip_rel_memory_operand();
                    let size = x.memory_size().size() as u32;
                    if x.mnemonic() == Mnemonic::Lea || !direct || x.is_string_instruction() || size == 0 {
                        name(to, Use::Take, 0);
                    } else {
                        name(to, Use::Access, size);
                    }
                }
                OpKind::Immediate32 | OpKind::Immediate32to64 | OpKind::Immediate64 if fixed => {
                    name(x.immediate(i), Use::Take, 0);
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, x: &Instruction, f: Option<usize>, from: u32, fs: &[Func]) {
        let before = self.before.take();
        let start = f.is_some_and(|f| fs[f].start == x.ip());
        if let (Some((b, g)), true) = (before, start) {
            self.runs.push((x.ip(), b, g));
        }
        self.before = match x.mnemonic() {
            // Padding: what stands before it goes on.
            Mnemonic::Nop if !start => before,
            _ if ends(x) => None,
            _ => Some((*x, from)),
        };
    }

    pub(super) fn sort(&mut self) {
        self.named.sort_by_key(|r| (r.to, r.ip));
        self.runs.sort_by_key(|r| r.0);
    }
}

/// Nothing runs on behind this instruction.
fn ends(x: &Instruction) -> bool {
    matches!(
        x.flow_control(),
        FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch | FlowControl::Exception
    ) || matches!(x.mnemonic(), Mnemonic::Int3 | Mnemonic::Hlt)
}

/// Registers that hold an address in code, whole or with their low bits
/// overwritten: (address, how many bits; `MIXED`: compared by `xor`).
type Held = BTreeMap<Register, (u64, u32)>;
/// `a ^ address`, which compilers only ask whether it is 0.
const MIXED: u32 = 99;

/// What an instruction does with the addresses in `Held`.
#[derive(Default)]
struct Step {
    /// Other addresses that it makes.
    named: Vec<u64>,
    /// It makes something that is not followed, from this address.
    unknown: bool,
    from: Option<u64>,
}

fn reads(a: OpAccess) -> bool {
    matches!(a, OpAccess::Read | OpAccess::CondRead | OpAccess::ReadWrite | OpAccess::ReadCondWrite)
}

fn writes(a: OpAccess) -> bool {
    matches!(a, OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite)
}

/// The register has another value behind this instruction than before.
fn changes(r: Register) -> bool {
    r.is_gpr() && r.full_register() != Register::RSP || r.is_vector_register() || r.is_k() || r.is_mm()
}

/// Copies to a vector register, from where the value is only stored again, as
/// compilers do it (an assumption, see the documentation).
fn to_vector(m: Mnemonic) -> bool {
    use Mnemonic::*;
    matches!(
        m,
        Movq | Movd | Movsd | Movlps | Movlpd | Movhps | Movhpd | Movddup | Pinsrq | Vmovq | Vmovd | Vmovsd | Vmovlps | Vmovlpd
            | Vmovhps | Vmovhpd | Vmovddup | Vpinsrq | Vpbroadcastq
    )
}

/// The instruction that takes the address `to`.
fn taken(x: &Instruction, to: u64, held: &mut Held, info: &InstructionInfo) -> Step {
    use Mnemonic::*;
    let register = x.op0_kind() == OpKind::Register;
    let plain = x.memory_index() == Register::None && matches!(x.memory_base(), Register::None | Register::RIP);
    // Added to what is in memory.
    let memory = (0..x.op_count()).any(|i| x.op_kind(i) == OpKind::Memory && info.op_access(i) == OpAccess::ReadWrite);
    match x.mnemonic() {
        _ if memory => return Step { unknown: true, from: Some(to), ..Step::default() },
        Lea if plain => drop(held.insert(x.op0_register().full_register(), (to, 0))),
        Mov if register => drop(held.insert(x.op0_register().full_register(), (to, 0))),
        m if register && m != Lea && x.condition_code() != ConditionCode::None => {
            held.insert(x.op0_register().full_register(), (to, 0));
        }
        m if to_vector(m) => {}
        // A number that is not used as one: a place in memory.
        m if m != Lea && !plain => {}
        // Compared, pushed, stored, jumped to.
        Mov => {}
        _ if info.used_registers().iter().any(|u| writes(u.access()) && changes(u.register())) => {
            return Step { unknown: true, from: Some(to), ..Step::default() };
        }
        _ => {}
    }
    Step::default()
}

/// One more instruction. Only what is listed here keeps an address as it is,
/// or makes one that is known; every other use of it makes an unknown one.
fn follow(x: &Instruction, held: &mut Held, info: &InstructionInfo, fixed: bool) -> Step {
    use Mnemonic::*;
    let mut step = Step::default();
    let m = x.mnemonic();
    let (base, index) = (x.memory_base().full_register(), x.memory_index().full_register());
    let explicit = |i: u32| x.op_kind(i) == OpKind::Register;
    // `xor r, r` and its like read nothing that matters.
    let same = x.op_count() == 2 && explicit(0) && explicit(1) && x.op0_register() == x.op1_register() && matches!(m, Xor | Sub | Sbb);
    // Registers whose value it uses, not only the memory there.
    let mut input: Vec<Register> = (0..x.op_count()).filter(|i| explicit(*i) && reads(info.op_access(*i))).map(|i| x.op_register(i)).collect();
    let named: Vec<Register> = input.iter().map(|r| r.full_register()).chain([base, index]).collect();
    input.extend(info.used_registers().iter().filter(|u| reads(u.access())).map(|u| u.register()).filter(|r| !named.contains(&r.full_register())));
    if same {
        input.clear();
    }
    let (mut whole, mut part, mut mixed) = (Vec::new(), None, None);
    for r in input {
        let Some((a, low)) = held.get(&r.full_register()).copied() else { continue };
        let size = r.size() as u32 * 8;
        // In a file with fixed addresses the low half is all of it.
        let all = size == 64 || size == 32 && fixed;
        match low {
            0 if all => whole.push((r.full_register(), a)),
            MIXED if all && matches!(m, Or | Test | Cmp) => mixed = Some(a),
            1.. if all => part = Some(a),
            // A piece of an address is no address.
            _ => {}
        }
    }
    let d = x.op0_register().full_register();
    let bits = if explicit(0) { x.op0_register().size() as u32 * 8 } else { 64 };
    let cut = |a: u64| if bits == 32 { a & 0xffff_ffff } else { a };
    let old = held.get(&d).copied();
    let source = (x.op_count() > 1 && explicit(1)).then(|| held.get(&x.op1_register().full_register()).copied()).flatten();
    let number = matches!(
        x.op_kind(1),
        OpKind::Immediate8to64 | OpKind::Immediate32to64 | OpKind::Immediate8to32 | OpKind::Immediate32
    )
    .then(|| x.immediate(1));
    // Addresses in memory operands, and `lea`.
    let mut made: Option<u64> = None;
    let mut unknown = part;
    for (r, other) in [(base, index), (index, base)] {
        let Some((a, low)) = held.get(&r).copied() else { continue };
        let scale = if r == index { x.memory_index_scale() } else { 1 };
        let at = a.wrapping_mul(u64::from(scale)).wrapping_add(x.memory_displacement64());
        if low > 0 {
            unknown = Some(a);
        } else if m == Lea && other == Register::None {
            made = Some(cut(at));
        } else {
            step.named.push(at);
            if m == Lea {
                unknown = Some(a);
            }
        }
    }
    let mut kept: Option<u64> = None;
    if let Some((_, a)) = whole.first().copied() {
        let value = old.filter(|_| whole.iter().any(|w| w.0 == d)).map(|o| o.0);
        let one = whole.iter().all(|w| w.1 == a);
        match m {
            Cmp | Test | Push | Bt => {}
            Mov if explicit(1) => kept = explicit(0).then(|| cut(a)),
            // Nothing is lost when it is a small number.
            Movsxd | Cdqe if a < 1 << 31 => kept = Some(a),
            _ if x.condition_code() != ConditionCode::None && x.op_count() == 2 => {
                match old.filter(|o| o.1 == 0 && source.is_some_and(|s| s.0 != o.0)) {
                    Some(o) => unknown = Some(o.0),
                    None => kept = Some(a),
                }
            }
            Add | Sub | Xor | Or | And if value.is_some() && number.is_some() => {
                let (a, k) = (value.unwrap_or(0), number.unwrap_or(0));
                made = Some(cut(match m {
                    Add => a.wrapping_add(k),
                    Sub => a.wrapping_sub(k),
                    Xor => a ^ k,
                    Or => a | k,
                    _ => a & k,
                }));
            }
            Inc if value.is_some() => made = Some(cut(a.wrapping_add(1))),
            Dec if value.is_some() => made = Some(cut(a.wrapping_sub(1))),
            Xor if explicit(0) && explicit(1) => mixed = Some(a),
            // "This or nothing", without a branch.
            And if explicit(0) && explicit(1) && one => kept = Some(a),
            Xchg => {
                let (r0, r1) = (x.op0_register().full_register(), x.op1_register().full_register());
                let (v0, v1) = (held.remove(&r0), held.remove(&r1));
                held.extend(v1.filter(|_| explicit(0)).map(|v| (r0, v)));
                held.extend(v0.filter(|_| explicit(0)).map(|v| (r1, v)));
                return step;
            }
            Cmpxchg => {}
            _ if to_vector(m) => {}
            Stosq if whole.iter().all(|w| w.0 == Register::RAX) => {}
            _ => {
                let register = info.used_registers().iter().any(|u| writes(u.access()) && changes(u.register()));
                let memory = (0..x.op_count()).any(|i| x.op_kind(i) == OpKind::Memory && info.op_access(i) != OpAccess::Read && m != Mov);
                let jumps = x.flow_control() != FlowControl::Next;
                if (register || memory) && !jumps {
                    unknown = Some(a);
                }
            }
        }
    }
    for u in info.used_registers() {
        let (r, full) = (u.register(), u.register().full_register());
        // Undefined for a zero input, so nothing that is kept.
        let scan = u.access() == OpAccess::CondWrite && matches!(m, Bsf | Bsr);
        if !scan && !matches!(u.access(), OpAccess::Write | OpAccess::ReadWrite) {
            continue;
        }
        if r.size() >= 4 {
            held.remove(&full);
        } else if let Some(h) = held.get_mut(&full) {
            h.1 = r.size() as u32 * 8;
        }
    }
    if let (Some(a), true) = (mixed, explicit(0) && matches!(m, Xor | Or)) {
        held.insert(d, (a, MIXED));
    }
    // Returned as it is. One that is partly overwritten is most often dead: its
    // low byte is a `bool`. So are both at a call, where nothing tells whether
    // the register is an argument.
    if x.flow_control() == FlowControl::Return {
        unknown = unknown.or(held.get(&Register::RAX).filter(|h| h.1 == MIXED).map(|h| h.0));
    }
    if let Some(a) = made {
        step.named.push(a);
    }
    if let Some(a) = made.or(kept) {
        held.insert(if m == Cdqe { Register::RAX } else { d }, (a, 0));
    }
    step.unknown = unknown.is_some();
    step.from = unknown;
    step
}

/// The bytes before a ModRM byte leave open how long the immediate behind the
/// operand is: the opcode has forms with one, and it is not certain that the
/// instruction starts there, or behind a REX prefix.
fn several_lengths(before: &[u8]) -> bool {
    let (Some(op), prefix) = (before.last(), before.len().checked_sub(2).map(|i| before[i])) else {
        return true;
    };
    matches!(op, 0x80 | 0x81 | 0x83 | 0xc0 | 0xc1 | 0xc6 | 0xc7 | 0xf6 | 0xf7) && prefix.is_none_or(|p| matches!(p, 0x66 | 0x0f))
}

/// After these bytes come the 4 of a distance from the instruction's end:
/// `lea r, [rip + d]`, `call`, `jmp`, `jcc` and `xbegin`.
fn operand(before: &[u8]) -> bool {
    match before {
        [.., 0x8d, m] if m & 0xc7 == 0x05 => true,
        [.., 0x0f, c] if c & 0xf0 == 0x80 => true,
        [.., 0xc7, 0xf8] | [.., 0xe8 | 0xe9] => true,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    Direct,
    Named,
    /// The code before it runs into it.
    Runs,
    /// An exception handler that stands in another unit than the throw.
    Pad,
}

/// A way into a unit: what is proven there is what its source unit has at its
/// entry, and what `facts` adds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Edge {
    pub(super) from: usize,
    pub(super) ip: u64,
    pub(super) facts: Facts,
    pub(super) way: Way,
}

/// Why nothing holds at the entry of a unit.
#[derive(Debug, Clone, Copy)]
pub(super) struct Refusal {
    pub(super) why: No,
    pub(super) function: usize,
    pub(super) at: u64,
    /// It may be entered behind its start too: a test of its own may be
    /// skipped, so nothing that it proves itself counts either.
    pub(super) inside: bool,
}

/// The first refusal stands, but one that lets in behind the start wins.
pub(super) fn keep(old: &mut Option<Refusal>, new: Refusal) {
    if old.is_none_or(|o| new.inside && !o.inside) {
        *old = Some(new);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum No {
    Data,
    Outside,
    UnknownCode,
    Hidden,
    Inner,
}

/// Why nothing can be said about the whole file.
#[derive(Debug, Clone, Copy)]
pub(super) enum Incomplete {
    Undecoded,
    Relocation,
    Unwind,
    Computed(u64),
    Flag(u64),
    TooLarge,
}

/// Addresses that the file holds outside of instructions.
#[derive(Clone, Copy)]
pub(super) struct Word {
    to: u64,
    at: u64,
}

/// What the tables for exceptions say.
#[derive(Default)]
pub(super) struct Unwound {
    /// (landing pad, the start of the function whose calls lead there).
    pub(super) pads: Vec<(u64, u64)>,
    /// Personality routines.
    pub(super) entered: Vec<u64>,
}

/// What code computes from addresses in code.
#[derive(Default)]
pub(super) struct Computed {
    /// Results that are addresses in code: (address, where).
    results: Vec<(u64, u64)>,
    /// Results that are addresses in data: named there, if not as an operand.
    named: BTreeSet<u64>,
    /// Entries of the GOT for thread-local data. Their address is given to
    /// the loader (`__tls_get_addr`), and no address of code is in them.
    thread: HashSet<u64>,
    /// Addresses to which something unknown is added. With one of another
    /// function that could give any function, and the file is refused; with one
    /// of the same function it is a jump there, or an offset in the file.
    bases: BTreeSet<u64>,
    /// Where code computes with the address of another function, and the
    /// result is not known.
    pub(super) lost: Option<u64>,
}

/// What the file holds, whatever the flow analysis finds in it. Asked once.
pub(super) struct Holds {
    pub(super) words: Result<Vec<Word>, Incomplete>,
    pub(super) unwound: Result<Unwound, Incomplete>,
    pub(super) computed: Result<Computed, Incomplete>,
}

struct Graph {
    edges: HashMap<usize, Vec<Edge>>,
    refused: HashMap<usize, Refusal>,
    entry: HashMap<usize, Facts>,
}

pub(super) struct Origins {
    graph: Graph,
    incoming: Incoming,
    named: BTreeSet<u64>,
    incomplete: Option<Incomplete>,
}

impl Solver<'_> {
    /// Runs the proof for the units of `wanted`. `unread`: control flow reaches
    /// bytes that do not decode, or not all of it was followed.
    pub(super) fn origins(&self, wanted: &BTreeSet<usize>, unread: bool) -> Origins {
        let mut o = Origins {
            graph: Graph { edges: HashMap::new(), refused: HashMap::new(), entry: HashMap::new() },
            incoming: HashMap::new(),
            named: BTreeSet::new(),
            incomplete: None,
        };
        if let Err(why) = self.find(wanted, unread, &mut o.graph) {
            o.graph.entry.clear();
            o.incomplete = Some(why);
            return o;
        }
        for (u, edges) in &o.graph.edges {
            o.incoming.insert(*u, edges.iter().map(|e| (e.from, e.ip, Some(o.graph.at(e)))).collect());
            o.named.extend(edges.iter().filter(|e| e.way == Way::Named).map(|e| e.ip));
        }
        o
    }

    fn find(&self, wanted: &BTreeSet<usize>, unread: bool, g: &mut Graph) -> Result<(), Incomplete> {
        if unread {
            return Err(Incomplete::Undecoded);
        }
        let holds = self.holds();
        let words = holds.words.as_ref().map_err(|e| *e)?;
        let unwound = holds.unwound.as_ref().map_err(|e| *e)?;
        let computed = holds.computed.as_ref().map_err(|e| *e)?;
        if let Some(at) = self.seen.here.or(computed.lost) {
            return Err(Incomplete::Computed(at));
        }
        if let Some((_, at)) = self.flags_open(words, computed).first() {
            return Err(Incomplete::Flag(*at));
        }
        let outside = self.outside(&unwound.entered);
        let mut todo: Vec<usize> = wanted.iter().copied().collect();
        while let Some(u) = todo.pop() {
            if g.edges.contains_key(&u) {
                continue;
            }
            let (edges, no) = self.ways(u, words, &unwound.pads, computed, &outside);
            todo.extend(edges.iter().map(|e| e.from));
            g.edges.insert(u, edges);
            if let Some(no) = no {
                g.refused.insert(u, no);
            }
        }
        g.solve();
        // The bytes of the whole file, only for what would count: what holds
        // at an entry, and where it was tested.
        let mut used: BTreeSet<usize> = g.entry.iter().filter(|(_, p)| **p != 0).map(|(u, _)| *u).collect();
        let tested = used.iter().flat_map(|u| &g.edges[u]).filter(|e| e.facts != 0).map(|e| e.from);
        let tested: Vec<usize> = tested.collect();
        used.extend(tested);
        if used.is_empty() {
            return Ok(());
        }
        // Every test of a flag is worth what the code that sets it is worth.
        let setters: BTreeSet<usize> = self.setters();
        for &u in &setters {
            if let (_, Some(no)) = self.ways(u, words, &unwound.pads, computed, &outside) {
                if no.inside {
                    return Err(Incomplete::Flag(no.at));
                }
            }
        }
        used.extend(&setters);
        self.hidden(&used, words, computed, &mut g.refused, true)?;
        if let Some(no) = setters.iter().filter_map(|u| g.refused.get(u)).find(|no| no.inside) {
            return Err(Incomplete::Flag(no.at));
        }
        g.solve();
        Ok(())
    }

    /// Units that store to a flag that is followed.
    pub(super) fn setters(&self) -> BTreeSet<usize> {
        let stores = |e: &Events| e.stores.iter().any(|(a, n, _, _)| self.mem.overlapping(*a, *n as u64).next().is_some());
        self.events.iter().filter(|(_, e)| stores(e)).map(|(u, _)| *u).collect()
    }

    /// The first proof follows a flag when nothing else can write it. Here the
    /// file is asked once more: no word holds
    /// its address, wherever it stands (but a slot of the GOT that is only
    /// loaded: the flow analysis follows what comes out), and no hidden
    /// instruction has it as its operand.
    ///
    /// The flags that fail: (start of the object, what could write it).
    pub(super) fn flags_open(&self, words: &[Word], computed: &Computed) -> Vec<(u64, u64)> {
        let f = &self.file;
        let e = f.elf;
        let mut flags: Vec<(u64, u64)> = self.cells.values().map(|(_, o)| (o.lo, o.hi)).collect();
        flags.sort_unstable();
        flags.dedup();
        // Overlapping objects as one.
        flags = flags.into_iter().fold(Vec::new(), |mut v: Vec<(u64, u64)>, (lo, hi)| {
            match v.last_mut().filter(|l| lo < l.1) {
                Some(l) => l.1 = l.1.max(hi),
                None => v.push((lo, hi)),
            }
            v
        });
        let mut open: BTreeMap<u64, u64> = BTreeMap::new();
        let (Some(first), Some(last)) = (flags.first().map(|x| x.0), flags.last().map(|x| x.1)) else {
            return Vec::new();
        };
        let of = |a: u64| (a >= first && a < last).then(|| flags[flags.partition_point(|x| x.0 <= a) - 1]).filter(|x| a < x.1);
        for (lo, hi) in &flags {
            let a = words.partition_point(|w| w.to < *lo);
            for w in words[a..].iter().take_while(|w| w.to < *hi) {
                // One that points to itself says nothing (`__dso_handle`).
                if w.at != w.to && !(self.in_got(w.at) && self.plain_slot(w.at, words, computed)) {
                    open.entry(*lo).or_insert(w.at);
                }
            }
        }
        // What an offset can be added to: its own place, the start of the file,
        // and the GOT, from which code for large files counts in 64 bits.
        let got = e.sections.iter().filter(|s| s.name.starts_with(".got")).map(|s| s.addr);
        let got: Vec<u64> = got.filter(|a| self.named(*a)).collect();
        let bases = self.file_start();
        let takes = [&self.seen.named[..], &self.data[..]].into_iter().flatten().filter(|r| r.kind == Use::Take).map(|r| r.to);
        let mut tables: Vec<u64> = takes.chain(computed.named.iter().copied()).collect();
        tables.sort_unstable();
        for (s, d) in self.contents() {
            let code = s.flags & elf::SHF_EXECINSTR != 0;
            for (i, w) in d.windows(4).enumerate() {
                let (v, at) = (u32::from_le_bytes([w[0], w[1], w[2], w[3]]), s.addr + i as u64);
                let far = v as i32 as i64 as u64;
                // Noted as an operand of an instruction that the analysis saw.
                let noted = |to: u64| range(&self.data, to, to + 1).iter().any(|r| r.ip < at && at < r.ip + 15);
                let mut found = |a: u64| {
                    if let Some((lo, _)) = of(a) {
                        open.entry(lo).or_insert(at);
                    }
                };
                if e.etype == 2 && of(u64::from(v)).is_some() && !(code && noted(u64::from(v))) {
                    found(u64::from(v));
                }
                for base in &bases {
                    found(base.wrapping_add(far));
                }
                // `movabs $flag@GOTOFF, r`
                let wide = code && i > 1 && matches!(d[i - 2..i], [0x48 | 0x49, 0xb8..=0xbf]);
                if wide && d.get(i + 4..i + 8) == Some(&far.to_le_bytes()[4..]) {
                    got.iter().for_each(|base| found(base.wrapping_add(far)));
                }
                // Only in data that nobody writes, also not the loader: elsewhere
                // small numbers stand beside flags.
                let fixed = s.flags & (elf::SHF_EXECINSTR | SHF_WRITE) == 0;
                if fixed && v != 0 && at & 3 == 0 && !self.own_offset(at, far) {
                    found(at.wrapping_add(far));
                    // From the start of its table: the next address below it
                    // that code names. (Every address near it would make a
                    // flag by chance in any large file.)
                    let k = tables.partition_point(|t| *t <= at);
                    if let Some(t) = k.checked_sub(1).map(|k| tables[k]).filter(|t| at - t <= TABLE) {
                        found(t.wrapping_add(far));
                    }
                }
                if code && i > 0 && d[i - 1] & 0xc7 == 0x05 {
                    // An immediate of up to 4 bytes can stand behind it.
                    let end = |more: u64| at.wrapping_add(4 + more).wrapping_add(far);
                    if [0, 1, 2, 4].iter().all(|m| of(end(*m)).is_none()) {
                        continue;
                    }
                    // With another length the same bytes are another operand,
                    // but only for the opcodes that have such a form.
                    let seen = !several_lengths(&d[..i - 1]) && [0, 1, 2, 4].iter().any(|m| noted(end(*m)));
                    for more in [0, 1, 2, 4] {
                        let to = end(more);
                        if of(to).is_some() && !seen && !noted(to) {
                            found(to);
                        }
                    }
                }
            }
        }
        open.into_iter().collect()
    }

    /// Code takes this address in data.
    fn named(&self, a: u64) -> bool {
        [&self.seen.named[..], &self.data[..]].iter().any(|v| range(v, a, a + 1).iter().any(|r| r.kind == Use::Take))
    }

    /// The addresses in the headers of the file that code takes.
    fn file_start(&self) -> Vec<u64> {
        let e = self.file.elf;
        let image = e.segments.iter().filter(|s| s.typ == elf::PT_LOAD).map(|s| s.vaddr).min().unwrap_or(0);
        let headers = e.headers.iter().map(|h| h.1).max().unwrap_or(0);
        let mut v: Vec<u64> = range(&self.seen.named, image, image.saturating_add(headers))
            .iter()
            .filter(|r| r.kind == Use::Take)
            .map(|r| r.to)
            .collect();
        v.dedup();
        v
    }

    /// What the file holds.
    pub(super) fn holds(&self) -> Rc<Holds> {
        self.holds
            .get_or_init(|| {
                let words = self.words();
                let computed = words.as_ref().map_err(|e| *e).and_then(|w| self.computed(w));
                Rc::new(Holds { words, unwound: self.unwinding(), computed })
            })
            .clone()
    }

    /// The facts the flow analysis has at an instruction; nothing where it
    /// did not get, or says that no CPU gets there.
    pub(super) fn facts_at(&self, u: usize, ip: u64) -> Facts {
        match self.results.get(&u) {
            Some(o) if o.fail.is_none() => o.at(ip).filter(|p| !cpu::impossible(*p)).unwrap_or(0),
            _ => 0,
        }
    }

    /// Every way into a unit that is an instruction, and the first reason why
    /// there may be others.
    pub(super) fn ways(
        &self,
        u: usize,
        words: &[Word],
        pads: &[(u64, u64)],
        computed: &Computed,
        outside: &BTreeSet<u64>,
    ) -> (Vec<Edge>, Option<Refusal>) {
        let f = &self.file;
        let mut edges = Vec::new();
        let mut no: Option<Refusal> = None;
        for &m in &f.members[u] {
            let (lo, hi) = (f.fs[m].start, f.fs[m].end);
            // `to`: where it may be entered.
            let mut refuse = |why: No, to: u64, at: u64| {
                // Where the flow analysis does not start either.
                let inside = to != lo || !f.entered[m];
                keep(&mut no, Refusal { why, function: m, at, inside });
            };
            for a in outside.range(lo..hi) {
                refuse(No::Outside, *a, *a);
            }
            for r in range(&self.code, lo.saturating_sub(NEAR), hi.saturating_add(NEAR)) {
                if !(lo..hi).contains(&r.to) {
                    // Beside it: not another function, nor a place that one
                    // takes in itself.
                    let other = f.func_at(r.to).is_some_and(|i| f.fs[i].start == r.to || self.unit_of_ref(r) == Some(f.unit_of[i]));
                    if r.kind == Use::Take && !other {
                        refuse(No::Hidden, r.to, r.ip);
                    }
                    continue;
                }
                if r.to != lo && f.image.import(r.to).is_some() {
                    continue;
                }
                let Some(g) = self.unit_of_ref(r) else {
                    refuse(No::UnknownCode, r.to, r.ip);
                    continue;
                };
                let start = r.to == lo;
                match r.kind {
                    Use::Jump if g == u => {}
                    Use::Take if g == u && start => {}
                    Use::Take if g == u => {
                        // Data between the code is no way in.
                        let reached = self.results.get(&u).is_some_and(|o| o.fail.is_none() && o.at(r.to).is_some());
                        if reached {
                            refuse(No::Inner, r.to, r.ip);
                        }
                    }
                    Use::Call if g == u && start => {}
                    _ if !start => refuse(No::Inner, r.to, r.ip),
                    Use::Take => edges.push(Edge { from: g, ip: r.ip, facts: self.facts_at(g, r.ip), way: Way::Named }),
                    _ => {
                        let taken = self.results.get(&g).filter(|o| o.fail.is_none());
                        let facts = taken.and_then(|o| o.out.get(&(r.ip, r.to)).copied());
                        let facts = facts.filter(|p| !cpu::impossible(*p)).unwrap_or(0);
                        edges.push(Edge { from: g, ip: r.ip, facts, way: Way::Direct });
                    }
                }
            }
            let a = self.seen.runs.partition_point(|r| r.0 < lo);
            for (_, from, g) in self.seen.runs[a..].iter().take_while(|r| r.0 == lo) {
                if from.next_ip() > lo {
                    // Its last bytes are the first ones of the function.
                    refuse(No::Inner, from.next_ip(), from.ip());
                    continue;
                }
                if self.stops(from) {
                    continue;
                }
                match *g {
                    NO_FN => refuse(No::UnknownCode, lo, from.ip()),
                    g => {
                        let g = f.unit_of[g as usize];
                        if !f.entered[m] {
                            refuse(No::Inner, lo, from.ip());
                        } else if g != u {
                            edges.push(Edge { from: g, ip: from.ip(), facts: self.facts_at(g, from.ip()), way: Way::Runs });
                        }
                    }
                }
            }
            // A handler runs after a throw from anywhere in its function.
            let a = pads.partition_point(|p| p.0 < lo);
            for (pad, owner) in pads[a..].iter().take_while(|p| p.0 < hi) {
                match f.func_at(*owner).map(|o| f.unit_of[o]) {
                    Some(g) if g == u => {}
                    Some(g) => edges.push(Edge { from: g, ip: *pad, facts: 0, way: Way::Pad }),
                    None => refuse(No::UnknownCode, *pad, *pad),
                }
            }
            let a = words.partition_point(|w| w.to < lo.saturating_sub(NEAR));
            for w in words[a..].iter().take_while(|w| w.to < hi.saturating_add(NEAR)) {
                if !(lo..hi).contains(&w.to) {
                    // Beside it: another function, or a jump table of one, or
                    // what the loader calls as it stands.
                    let other = f.func_at(w.to).is_some_and(|i| f.fs[i].start == w.to || self.own_table(w.at, f.unit_of[i], computed));
                    if !other && !self.called_as_it_stands(w.at, w.to) {
                        refuse(No::Hidden, w.to, w.at);
                    }
                    continue;
                }
                let fine = if self.in_got(w.at) { self.plain_slot(w.at, words, computed) } else { w.to != lo && self.own_table(w.at, u, computed) && self.leads(u, w.to) };
                if !fine {
                    refuse(No::Data, w.to, w.at);
                }
            }
            let a = computed.results.partition_point(|c| c.0 < lo.saturating_sub(NEAR));
            for (to, ip) in computed.results[a..].iter().take_while(|c| c.0 < hi) {
                if *to >= lo || f.func_at(*to).is_none_or(|i| f.fs[i].start != *to) {
                    refuse(No::Hidden, *to, *ip);
                }
            }
        }
        (edges, no)
    }

    /// The call never comes back, so nothing runs on behind it.
    fn stops(&self, x: &Instruction) -> bool {
        match x.flow_control() {
            FlowControl::Call => self.file.noreturn(x.near_branch_target()),
            FlowControl::IndirectCall => x.is_ip_rel_memory_operand() && self.file.noreturn(x.ip_rel_memory_address()),
            _ => false,
        }
    }

    /// A word of `.init_array` and its like, or a slot of the GOT that still
    /// leads to its stub in the PLT.
    fn called_as_it_stands(&self, at: u64, to: u64) -> bool {
        let stub = |s: &elf::Section| s.name.starts_with(".plt") && s.addr <= to && to - s.addr < s.size as u64;
        if self.in_got(at) && self.file.elf.sections.iter().any(stub) {
            return true;
        }
        let lists = [elf::SHT_INIT_ARRAY, elf::SHT_FINI_ARRAY, elf::SHT_PREINIT_ARRAY];
        self.file.elf.sections.iter().any(|s| lists.contains(&s.typ) && s.addr <= at && at - s.addr < s.size as u64)
    }

    fn in_got(&self, at: u64) -> bool {
        self.file.elf.sections.iter().any(|s| s.addr <= at && at - s.addr < s.size as u64 && s.name.starts_with(".got"))
    }

    /// Every use of a slot of the GOT is a plain load of it, which the
    /// collector notes as a use of the address it holds.
    fn plain_slot(&self, at: u64, words: &[Word], computed: &Computed) -> bool {
        // All its parts as one: the address by which code finds the GOT stands
        // between two of them, and leads to slots on both sides.
        let parts = || self.file.elf.sections.iter().filter(|s| s.name.starts_with(".got") && s.size > 0);
        let (Some(lo), Some(hi)) = (parts().map(|s| s.addr).min(), parts().map(|s| s.addr + s.size as u64).max()) else {
            return false;
        };
        let named = &self.seen.named;
        let reach = u64::from(u8::MAX);
        let uses = range(named, lo.saturating_sub(reach), hi);
        // A slot that nothing is seen to use is used by something unseen.
        uses.iter().any(|r| r.kind == Use::Access && r.to == at) && uses.iter().all(|r| match r.kind {
            Use::Access => r.to == at && r.size == 8 || r.to >= at + 8 || r.to + u64::from(r.size) <= at,
            _ => r.to < lo || computed.thread.contains(&r.to),
        }) && words[words.partition_point(|w| w.to < lo)..].first().is_none_or(|w| w.to >= hi)
            && computed.named.range(lo..hi).next().is_none()
    }

    /// The word belongs to a jump table of the unit: the next address below it
    /// that anything names is named by this unit alone, which has such a jump.
    fn own_table(&self, at: u64, u: usize, computed: &Computed) -> bool {
        let below = |v: &[Ref]| {
            let i = v.partition_point(|r| r.to <= at);
            i.checked_sub(1).map(|i| v[i].to)
        };
        let Some(base) = below(&self.seen.named).max(below(&self.data)) else {
            return false;
        };
        at - base <= TABLE
            && self.file.unit(u).code.iter().any(|x| x.flow_control() == FlowControl::IndirectBranch)
            && computed.named.range(base..=at).next().is_none()
            && [&self.seen.named[..], &self.data[..]]
                .iter()
                .all(|v| range(v, base, base + 1).iter().all(|r| self.unit_of_ref(r) == Some(u)))
    }

    /// The 32-bit word belongs to a relative jump table: the next address below
    /// it that code names, with the word added, is an instruction of the only
    /// unit that names it, which has such a jump, and where the analysis got
    /// through the jump it came there.
    fn own_offset(&self, at: u64, v: u64) -> bool {
        let named = &self.seen.named;
        let Some(base) = named.partition_point(|r| r.to <= at).checked_sub(1).map(|i| named[i].to) else {
            return false;
        };
        let to = base.wrapping_add(v);
        let Some(u) = self.file.func_at(to).map(|f| self.file.unit_of[f]) else {
            return false;
        };
        at - base <= TABLE
            && range(named, base, base + 1).iter().all(|r| r.kind == Use::Take && self.unit_of_ref(r) == Some(u))
            && self.leads(u, to)
            && {
                let unit = self.file.unit(u);
                unit.index(to).is_some() && unit.code.iter().any(|x| x.flow_control() == FlowControl::IndirectBranch)
            }
    }

    /// The flow analysis went through a jump table of the unit to this place.
    /// Where it did not get, no test counts that a way in could skip.
    fn leads(&self, u: usize, to: u64) -> bool {
        self.results.get(&u).is_none_or(|o| o.fail.is_some() || o.tables.contains(&to))
    }

    /// Every word that holds an address in the file, by that address.
    fn words(&self) -> Result<Vec<Word>, Incomplete> {
        let e = self.file.elf;
        let inside = |a: u64| self.file.image.region(a) != Region::No;
        let mut v = Vec::new();
        for r in &e.relocs {
            let to = if e.is_relative(r.typ) {
                r.addend as u64
            } else if e.is_symbol_address(r.typ) {
                // Also where another module's definition can win.
                match e.reloc_symbol(r) {
                    Some(s) if s.defined => s.value.wrapping_add(r.addend as u64),
                    _ => continue,
                }
            } else {
                // None, COPY, the thread-local ones, IRELATIVE. Others that the
                // loader applies can write an address in another form.
                if r.sym_dynamic && !matches!(r.typ, 0 | 5 | 16..=18 | 36 | 37) {
                    return Err(Incomplete::Relocation);
                }
                continue;
            };
            if inside(to) {
                v.push(Word { to, at: r.offset });
            }
        }
        for at in self.packed() {
            let word = e.vaddr_to_off(at).and_then(|o| self.file.bytes.get(o..o + 8));
            if let Some(to) = word.map(|w| u64::from_le_bytes(w.try_into().expect("8 bytes"))).filter(|a| inside(*a)) {
                v.push(Word { to, at });
            }
        }
        // Where nothing says so, an address is a plain word.
        if e.etype == 2 {
            for (s, d) in self.contents().filter(|(s, _)| s.flags & elf::SHF_EXECINSTR == 0) {
                let skew = (s.addr.wrapping_neg() & 7) as usize;
                for (i, c) in d.get(skew..).unwrap_or(&[]).as_chunks::<8>().0.iter().enumerate() {
                    let to = u64::from_le_bytes(*c);
                    if to != 0 && inside(to) {
                        v.push(Word { to, at: s.addr + (skew + i * 8) as u64 });
                    }
                }
            }
        }
        v.sort_by_key(|w| (w.to, w.at));
        Ok(v)
    }

    /// The places of packed relative relocations (`SHT_RELR`): an even entry
    /// is a place, an odd one a bit map of the 63 words behind it.
    fn packed(&self) -> Vec<u64> {
        let f = &self.file;
        let mut v = Vec::new();
        for s in f.elf.sections.iter().filter(|s| s.typ == SHT_RELR) {
            let mut next = 0u64;
            for c in f.elf.data(f.bytes, s).as_chunks::<8>().0 {
                let x = u64::from_le_bytes(*c);
                if x & 1 == 0 {
                    v.push(x);
                    next = x.wrapping_add(8);
                } else {
                    v.extend((0..63).filter(|i| x >> (i + 1) & 1 == 1).map(|i| next.wrapping_add(i * 8)));
                    next = next.wrapping_add(63 * 8);
                }
            }
        }
        v
    }

    /// Sections whose bytes can hold an address that the program uses; not
    /// the tables of the loader and the unwinder.
    fn contents(&self) -> impl Iterator<Item = (&elf::Section, &[u8])> {
        let f = &self.file;
        f.elf
            .sections
            .iter()
            .filter(|s| {
                s.flags & elf::SHF_ALLOC != 0
                    && s.addr != 0
                    && !matches!(s.typ, elf::SHT_NOBITS | elf::SHT_RELA | elf::SHT_REL | elf::SHT_DYNSYM | SHT_RELR | 3 | 5 | 6)
                    && !(0x6fff_fff5..=0x6fff_ffff).contains(&s.typ)
                    && !matches!(s.name.as_str(), ".eh_frame" | ".eh_frame_hdr" | ".gcc_except_table" | ".interp")
            })
            .map(|s| (s, f.elf.data(f.bytes, s)))
    }

    /// Where others come in: names that other modules can look up, whatever
    /// their type, and what the loader and the unwinder call.
    pub(super) fn outside(&self, entered: &[u64]) -> BTreeSet<u64> {
        let e = self.file.elf;
        e.dynsym
            .iter()
            .filter(|s| s.exported())
            .chain(e.symtab.iter().chain(&e.dynsym).filter(|s| s.defined && s.typ == elf::STT_GNU_IFUNC))
            .map(|s| s.value)
            .chain(e.init_fini.iter().copied())
            .chain([e.entry])
            .chain(e.relocs.iter().filter(|r| e.is_irelative(r.typ)).map(|r| r.addend as u64))
            .chain(entered.iter().copied())
            .collect()
    }

    /// Landing pads with the function whose calls lead there, and personality
    /// routines. All of them, or nothing is said about the file.
    fn unwinding(&self) -> Result<Unwound, Incomplete> {
        let (e, b) = (self.file.elf, self.file.bytes);
        let Some(s) = e.section(".eh_frame") else {
            return Ok(Default::default());
        };
        let at = |n: &str| e.section(n).map_or(0, |s| s.addr);
        let mut eh = EhFrame::new(e.data(b, s), LittleEndian);
        eh.set_address_size(8);
        let bases = BaseAddresses::default().set_eh_frame(s.addr).set_text(at(".text")).set_got(at(".got"));
        let mut u = Unwound::default();
        let mut entries = eh.entries(&bases);
        let bad = |_| Incomplete::Unwind;
        while let Some(x) = entries.next().map_err(bad)? {
            let p = match x {
                CieOrFde::Cie(c) => {
                    u.entered.extend(c.personality().and_then(|p| match p {
                        Pointer::Direct(a) => Some(a),
                        // A slot in data: found there.
                        Pointer::Indirect(_) => None,
                    }));
                    continue;
                }
                CieOrFde::Fde(p) => p,
            };
            let f = p.parse(|sec, b, o| sec.cie_from_offset(b, o)).map_err(bad)?;
            let table = match f.lsda() {
                None | Some(Pointer::Direct(0)) => continue,
                Some(Pointer::Direct(a)) => e.vaddr_to_off(a).and_then(|o| b.get(o..)),
                Some(Pointer::Indirect(_)) => None,
            };
            // A base of its own that is a distance is not read.
            let plain = |t: &&[u8]| t.first().is_some_and(|enc| *enc == 0xff || enc & 0x70 == 0);
            let mut of = BTreeMap::new();
            table.filter(plain).and_then(|t| lsda(t, f.initial_address(), &mut of)).ok_or(Incomplete::Unwind)?;
            u.pads.extend(of.into_keys().map(|p| (p, f.initial_address())));
        }
        u.pads.sort_unstable();
        Ok(u)
    }

    /// Code that computes with an address in code. Followed in a straight
    /// line, from where the address is taken to where the register is lost.
    fn computed(&self, words: &[Word]) -> Result<Computed, Incomplete> {
        let f = &self.file;
        let places: HashSet<u64> = words.iter().map(|w| w.at).collect();
        let thread = f.elf.relocs.iter().filter(|r| matches!(r.typ, 16 | 17 | 36)).map(|r| r.offset).collect();
        let mut c = Computed { thread, ..Default::default() };
        let mut info = InstructionInfoFactory::new();
        let mut steps = 0u64;
        for r in self.code.iter().filter(|r| r.kind == Use::Take) {
            let end = match r.from {
                NO_FN => r.ip + 128,
                i => f.fs[i as usize].end,
            };
            let Some(o) = f.elf.vaddr_to_off(r.ip) else { continue };
            let Some(b) = f.bytes.get(o..f.bytes.len().min(o + (end - r.ip) as usize)) else { continue };
            // Another function, and not a place in this one or data in code.
            let foreign = f.func_at(r.to).is_some_and(|i| f.fs[i].start == r.to && self.unit_of_ref(r) != Some(f.unit_of[i]));
            let mut held = Held::new();
            for (i, x) in Decoder::with_ip(64, b, r.ip, DecoderOptions::NONE).iter().enumerate() {
                if x.is_invalid() {
                    break;
                }
                steps += 1;
                if steps > MAX_STEPS {
                    return Err(Incomplete::TooLarge);
                }
                let result = if i == 0 {
                    // A number loaded from constant data that only looks like
                    // an address: no relocation makes it one.
                    let loaded = x.is_ip_rel_memory_operand() && x.mnemonic() != Mnemonic::Lea;
                    if loaded && !places.contains(&x.ip_rel_memory_address()) {
                        break;
                    }
                    taken(&x, r.to, &mut held, info.info(&x))
                } else {
                    follow(&x, &mut held, info.info(&x), f.elf.etype == 2)
                };
                for a in result.named {
                    match f.image.region(a) {
                        Region::Code => c.results.push((a, x.ip())),
                        _ => drop(c.named.insert(a)),
                    }
                }
                if result.unknown {
                    if foreign {
                        c.lost.get_or_insert(x.ip());
                    }
                    c.bases.extend(result.from.into_iter().chain([r.to]));
                }
                // From an address in data on it is an offset from there.
                held.retain(|_, h| f.image.region(h.0) == Region::Code);
                match x.flow_control() {
                    FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch => break,
                    FlowControl::Call | FlowControl::IndirectCall => held.retain(|r, _| {
                        matches!(r, Register::RBX | Register::RBP | Register::R12 | Register::R13 | Register::R14 | Register::R15)
                    }),
                    _ => {}
                }
                if held.is_empty() {
                    break;
                }
            }
        }
        c.results.sort_unstable();
        Ok(c)
    }

    /// Looks through the bytes of the file for what could make an address in
    /// one of the units `used` and is no instruction known to do so. `strict`:
    /// an entry of a relative jump table that is followed is also asked for
    /// what it makes with the address of another table. By chance that is very
    /// often a function, and no linker lets one word mean two things.
    pub(super) fn hidden(
        &self,
        used: &BTreeSet<usize>,
        words: &[Word],
        computed: &Computed,
        refused: &mut HashMap<usize, Refusal>,
        strict: bool,
    ) -> Result<(), Incomplete> {
        let f = &self.file;
        let e = f.elf;
        let fixed = e.etype == 2;
        let mut starts: Vec<(u64, usize)> = used.iter().flat_map(|u| &f.members[*u]).map(|m| (f.fs[*m].start, *m)).collect();
        starts.sort_unstable();
        let (first, last) = (starts[0].0, starts[starts.len() - 1].0);
        let known: HashSet<u64> = starts.iter().map(|s| s.0).collect();
        let mut refuse = |to: u64, why: No, at: u64| {
            if let Some(m) = f.func_at(to) {
                let inside = to != f.fs[m].start || !f.entered[m];
                let no = Refusal { why, function: m, at, inside };
                let mut old = refused.remove(&f.unit_of[m]);
                keep(&mut old, no);
                refused.extend(old.map(|r| (f.unit_of[m], r)));
            }
        };
        let is = |a: u64| a >= first && a <= last && known.contains(&a);
        // Bases that an offset can be added to.
        let takes = |v: &[Ref]| v.iter().filter(|r| r.kind == Use::Take).map(|r| r.to).collect::<Vec<u64>>();
        let mut bases: HashSet<u64> = takes(&self.seen.named).into_iter().chain(takes(&self.data)).collect();
        bases.extend(&computed.named);
        bases.extend(self.pointers.iter().map(|p| p.1).filter(|a| f.image.region(*a) != Region::Code));
        bases.extend(takes(&self.code).iter().filter(|a| f.func_at(**a).is_none_or(|i| f.fs[i].start != **a)));
        let code_bases: HashSet<u64> = takes(&self.code).into_iter().collect();
        let image = e.segments.iter().filter(|s| s.typ == elf::PT_LOAD).map(|s| s.vaddr).min().unwrap_or(0);
        let headers = e.headers.iter().map(|h| h.1).max().unwrap_or(0);
        // Bases for offsets anywhere: the start of the file, the GOT, and what
        // code adds something to.
        let mut far = computed.bases.clone();
        far.extend(bases.iter().copied().filter(|a| *a >= image && *a - image < headers));
        far.extend(
            e.sections
                .iter()
                .filter(|s| s.name.starts_with(".got") || s.name == ".text")
                .map(|s| s.addr)
                .filter(|a| bases.contains(a)),
        );
        // Slots of the GOT that hold an address in one of the units.
        let slots: HashMap<u64, u64> = words
            .iter()
            .filter(|w| f.func_at(w.to).is_some_and(|m| used.contains(&f.unit_of[m])) && self.in_got(w.at))
            .map(|w| (w.at, w.to))
            .collect();
        let mut pairs = 0u64;
        for (s, d) in self.contents() {
            let code = s.flags & elf::SHF_EXECINSTR != 0;
            pairs += (d.len() * far.len()) as u64;
            if pairs > MAX_PAIRS {
                return Err(Incomplete::TooLarge);
            }
            for (i, w) in d.windows(4).enumerate() {
                let at = s.addr + i as u64;
                let v = i32::from_le_bytes([w[0], w[1], w[2], w[3]]) as i64 as u64;
                for base in &far {
                    let to = base.wrapping_add(v);
                    if is(to) {
                        refuse(to, No::Hidden, at);
                    }
                }
                if fixed && is(v) && !(code && self.explained(v, at)) {
                    refuse(v, No::Hidden, at);
                }
                // A word of 8 bytes between the code, or not aligned in data: a
                // way into the middle.
                if fixed && (code || at & 3 != 0) && d.get(i + 4..i + 8) == Some(&[0; 4]) && !self.explained(v, at) {
                    if let Some(m) = f.func_at(v).filter(|m| f.fs[*m].start != v && used.contains(&f.unit_of[*m])) {
                        if !(self.own_table(at, f.unit_of[m], computed) && self.leads(f.unit_of[m], v)) {
                            refuse(v, No::Inner, at);
                        }
                    }
                }
                // Wherever the decoding may have gone wrong: the operand of an
                // instruction that takes an address or goes there.
                if code && operand(&d[..i]) {
                    let to = at.wrapping_add(4).wrapping_add(v);
                    if is(to) && !self.explained(to, at) {
                        refuse(to, No::Hidden, at);
                    }
                }
                // A load from the GOT that is not one of those that were seen.
                if code && i > 0 && d[i - 1] & 0xc7 == 0x05 {
                    let to = at.wrapping_add(4).wrapping_add(v);
                    let noted = || range(&self.seen.named, to, to.saturating_add(1)).iter().any(|r| r.ip < at && at < r.ip + 15);
                    if let Some(w) = slots.get(&to).filter(|_| !noted()) {
                        refuse(*w, No::Hidden, at);
                    }
                }
                // Words of tables are aligned; 0 is the base itself.
                if at & 3 != 0 || v == 0 {
                    continue;
                }
                let high = at.wrapping_add(v);
                if !code && is(high) {
                    refuse(high, No::Hidden, at);
                }
                if high < first || high.saturating_sub(TABLE) > last {
                    continue;
                }
                if !strict && !code && self.own_offset(at, v) {
                    continue;
                }
                let k = starts.partition_point(|s| s.0 < high.saturating_sub(TABLE));
                for (to, m) in starts[k..].iter().take_while(|s| s.0 <= high) {
                    pairs += 1;
                    let base = to.wrapping_sub(v);
                    // A part of a function that only jumps lead to: in a jump
                    // table, if at all, and that has the nearest base.
                    let far = |m: &usize| !f.entered[*m] && f.consts.partition_point(|c| *c <= base) < f.consts.partition_point(|c| *c <= at);
                    if bases.contains(&base) && !far(m) {
                        refuse(*to, No::Hidden, at);
                    }
                }
                if pairs > MAX_PAIRS {
                    return Err(Incomplete::TooLarge);
                }
            }
        }
        // Words that hold an address inside a function, in 32 bits.
        if fixed {
            for (s, d) in self.contents().filter(|(s, _)| s.flags & elf::SHF_EXECINSTR == 0) {
                let skew = (s.addr.wrapping_neg() & 3) as usize;
                for (i, c) in d.get(skew..).unwrap_or(&[]).as_chunks::<4>().0.iter().enumerate() {
                    let (to, at) = (u64::from(u32::from_le_bytes(*c)), s.addr + (skew + i * 4) as u64);
                    let here = f.func_at(to);
                    // Beside the start of one, and in no table of another.
                    let k = starts.partition_point(|s| s.0 <= to);
                    if let Some((s, _)) = starts.get(k).filter(|s| s.0 - to <= NEAR) {
                        let other = here.is_some_and(|i| f.fs[i].start == to || self.own_table(at, f.unit_of[i], computed));
                        if !other && !self.called_as_it_stands(at, to) {
                            refuse(*s, No::Hidden, at);
                        }
                    }
                    let Some(m) = here.filter(|m| used.contains(&f.unit_of[*m])) else { continue };
                    let noted = || words[words.partition_point(|w| (w.to, w.at) < (to, at))..].first().is_some_and(|w| (w.to, w.at) == (to, at));
                    if !(self.own_table(at, f.unit_of[m], computed) && self.leads(f.unit_of[m], to)) && !noted() {
                        refuse(to, No::Inner, at);
                    }
                }
            }
        }
        // Tables of offsets from their own start, as far as they are one; the
        // next address that code names begins another.
        for v in [&self.seen.named[..], &self.data[..], &self.code[..]] {
            for r in v.iter().filter(|r| r.kind == Use::Take) {
                let from = self.unit_of_ref(r);
                if code_bases.contains(&r.to) && f.func_at(r.to).is_some_and(|i| f.fs[i].start == r.to) {
                    continue;
                }
                for k in 0..TABLE / 4 {
                    let at = r.to + k * 4;
                    if k > 0 && f.referenced(at) {
                        break;
                    }
                    let Some(w) = e.vaddr_to_off(at).and_then(|o| f.bytes.get(o..o + 4)) else { break };
                    let to = r.to.wrapping_add(i32::from_le_bytes([w[0], w[1], w[2], w[3]]) as i64 as u64);
                    if f.image.region(to) != Region::Code {
                        break;
                    }
                    pairs += 1;
                    let other = f.func_at(to).map(|m| f.unit_of[m]).filter(|u| Some(*u) != from && used.contains(u));
                    // An entry leads to an instruction, or is none.
                    if other.is_some_and(|u| f.unit(u).index(to).is_some()) {
                        refuse(to, No::Inner, at);
                    }
                }
                if pairs > MAX_PAIRS {
                    return Err(Incomplete::TooLarge);
                }
            }
        }
        Ok(())
    }

    /// The bytes at `at` are the operand of an instruction that is already
    /// counted as a use of `to`.
    fn explained(&self, to: u64, at: u64) -> bool {
        range(&self.code, to, to.saturating_add(1)).iter().any(|r| r.ip < at && at < r.ip + 15)
    }
}

impl Graph {
    /// Whether what the unit proves itself counts.
    fn whole(&self, u: usize) -> bool {
        self.refused.get(&u).is_none_or(|r| !r.inside)
    }

    /// What is proven on a way in.
    fn at(&self, e: &Edge) -> Facts {
        let own = if self.whole(e.from) { e.facts } else { 0 };
        own | self.entry.get(&e.from).copied().unwrap_or(0)
    }

    /// What holds at the entry of every unit: start from "everything", and
    /// weaken. A group that is only reached from itself never runs.
    fn solve(&mut self) {
        self.entry = self
            .edges
            .iter()
            .map(|(u, e)| (*u, if e.is_empty() || self.refused.contains_key(u) { 0 } else { IMPOSSIBLE }))
            .collect();
        loop {
            let mut changed = false;
            for (u, edges) in &self.edges {
                let old = self.entry[u];
                if old == 0 {
                    continue;
                }
                let new = edges.iter().fold(old, |a, e| a & self.at(e));
                if new != old {
                    self.entry.insert(*u, new);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for p in self.entry.values_mut().filter(|p| cpu::impossible(**p)) {
            *p = 0;
        }
    }
}

/// Whether the first proof stopped at a pointer, or at a caller that may have
/// stopped there.
pub(super) fn applies(v: &Verdict) -> bool {
    matches!(v, Verdict::Unproven { reason, .. }
        if matches!(reason.code, "address_taken" | "ifunc_not_followed" | "unguarded_call" | "other_feature_tested"))
}

impl Origins {
    /// The verdict of this proof, or why there is none.
    pub(super) fn verdict(&self, s: &Solver, n: &Need) -> Result<Verdict, Option<Reason>> {
        let (Some(i), Some(need)) = (n.function, n.facts) else {
            return Err(None);
        };
        if let Some(why) = self.incomplete {
            return Err(Some(why.reason()));
        }
        let f = &s.file;
        let u = f.unit_of[i];
        let entry = self.graph.entry.get(&u).copied().unwrap_or(0);
        // What the function tests itself counts only when nothing enters it
        // behind its test.
        let local = if self.graph.whole(u) { s.facts_at(u, n.ip) } else { 0 };
        let p = entry | local;
        if entry == 0 || cpu::closure(p) & need != need {
            return Err(self.why_not(s, u, i, need & !cpu::closure(local)));
        }
        let (selected, open) = (HashMap::new(), HashMap::new());
        let ctx = Context { s, incoming: &self.incoming, selected: &selected, open: &open, entry: &self.graph.entry };
        let mut t = Trace::default();
        ctx.trace(u, Some(n.ip), need, &mut t, 0);
        if t.callers.is_empty() {
            // Only together with a test of its own: name the ways in too.
            ctx.trace(u, None, cpu::closure(entry), &mut t, 0);
        }
        t.branches.sort_unstable();
        t.branches.dedup();
        let (named, callers): (Vec<u64>, Vec<u64>) = t.callers.iter().partition(|ip| self.named.contains(ip));
        let places = |v: &[u64]| v.iter().take(4).map(|a| f.place(*a)).collect::<Vec<_>>();
        Ok(Verdict::Guarded {
            tests: cpu::names(p),
            branches: places(&t.branches),
            callers: places(&callers),
            os_checked: (n.os != 0).then_some(p & n.os == n.os),
            ifunc: None,
            named: Some(places(&named)),
        })
    }

    /// The first way in that lacks the feature, or why there may be others.
    fn why_not(&self, s: &Solver, u: usize, function: usize, need: Facts) -> Option<Reason> {
        let f = &s.file;
        if let Some(r) = self.graph.refused.get(&u) {
            return Some(r.why.reason(&f.name(r.function), r.at, f));
        }
        let lacks = |e: &&Edge| cpu::closure(self.graph.at(e)) & need != need;
        let e = self.graph.edges.get(&u)?.iter().find(lacks)?;
        let (name, place, missing) = (f.name(function), f.place(e.ip), cpu::names(need).join(", "));
        Some(match e.way {
            Way::Named => Reason {
                code: "named_untested",
                text: format!("the address of {name} is taken at {place} without a test of {missing}"),
            },
            _ => Reason {
                code: "called_untested",
                text: format!("{name} is entered from {place} without a test of {missing}"),
            },
        })
    }
}

impl No {
    pub(super) fn reason(self, function: &str, at: u64, f: &File) -> Reason {
        let (code, text) = match self {
            No::Data => ("address_in_data", format!("the address of {function} is stored in data at {at:#x}")),
            No::Outside => ("outside_entry", format!("other modules or the loader can enter {function}")),
            No::UnknownCode => (
                "unknown_code",
                format!("code outside every known function reaches {function} or takes its address at {at:#x}"),
            ),
            No::Hidden => (
                "hidden_address",
                format!("the bytes at {} could make an address of {function} in a way that is not followed", f.place(at)),
            ),
            No::Inner => ("inner_address", format!("{function} can be entered behind its start, through {}", f.place(at))),
        };
        Reason { code, text }
    }
}

impl Incomplete {
    pub(super) fn reason(self) -> Reason {
        let text = match self {
            Incomplete::Undecoded => "the program runs into bytes that do not decode, and they could take any address".into(),
            Incomplete::Relocation => "the loader writes addresses into this file in a way that is not read".into(),
            Incomplete::Unwind => "the tables for exceptions of this file cannot be read".into(),
            Incomplete::Computed(at) => format!("the code at {at:#x} computes with the address of a function"),
            Incomplete::Flag(at) => {
                format!("what is at {at:#x} could write a flag that holds CPU features, in a way that is not followed")
            }
            Incomplete::TooLarge => "this file is too large to look for every address in it".into(),
        };
        Reason { code: "not_complete", text }
    }
}
