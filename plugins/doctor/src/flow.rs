//! Guard detection, level 2: forward data flow over one function. For every
//! instruction it computes the CPU facts proven on *every* path from the
//! function's entry (the meet over all paths, so a guard on one of two paths
//! proves nothing), and follows values derived from `cpuid`/`xgetbv` through
//! registers, stack slots, flags and the tracked global cells.
//!
//! Anything not modelled makes its results unknown; addresses that leave the
//! model are reported as escaped. Assumes compiled code that keeps the
//! System V ABI: callees preserve rbx, rbp, r12-r15 and do not write into a
//! caller's frame without having its address. `World::breaks` names the
//! functions of the file that do not keep it.

use crate::cpu::{self, Facts, Reg, IMPOSSIBLE};
use crate::value::{mask, BitFacts, Loss, UNK, V};
use iced_x86::{
    ConditionCode, FlowControl, Instruction, InstructionInfoFactory, Mnemonic as M, OpAccess,
    OpKind, Register,
};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const RAX: usize = 0;
const RCX: usize = 1;
const RDX: usize = 2;
const RBX: usize = 3;
const RSP: usize = 4;
const RBP: usize = 5;
/// Registers an unknown callee may take addresses from (the arguments and
/// r10: static chain).
const CALL_READS: [usize; 7] = [7, 6, RDX, RCX, 8, 9, 10];
const ARGS: [usize; 7] = [7, 6, RDX, RCX, 8, 9, RAX];
const CALL_KEEPS: [usize; 6] = [RBX, RBP, 12, 13, 14, 15];
const MAX_DEPTH: u32 = 16;
/// A callee larger than this is not evaluated in its callers' context.
const MAX_INLINE: usize = 3000;
/// Instructions evaluated per function analysis, callees included.
const BUDGET: u64 = 1_000_000;
const MAX_TABLE: u64 = 4096;
/// Longest gap between two arguments on the stack (the largest alignment).
const ARGUMENTS: i64 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Code,
    /// Constant after loading: read-only or relocation-read-only data.
    Const,
    Writable,
    /// Not in the file's address space.
    No,
}

/// What the analysis needs to know about the file.
pub trait World {
    fn region(&self, a: u64) -> Region;
    /// The unit is an ifunc resolver.
    fn resolver(&self, u: &Unit) -> bool;
    /// Value in constant memory, `size` bytes (<= 8).
    fn constant(&self, a: u64, size: u32) -> V;
    /// The unit starting at this address, when calls to it are to be
    /// evaluated in the caller's context.
    fn callee(&self, a: u64) -> Option<Rc<Unit>>;
    /// Registers (bit per number) the function starting here may read; all of
    /// them when that is not known.
    fn reads(&self, a: u64) -> u16;
    /// Registers the calling convention preserves, but the function starting
    /// here does not (hand-written assembly with its own convention).
    fn breaks(&self, a: u64) -> u16;
    /// Registers outside the convention's arguments that the function starting
    /// here uses as it finds them (hand-written assembly, and the compilers'
    /// thunks for jumps through a register).
    fn takes(&self, a: u64) -> u16;
    /// Registers (general, vector) that a call to the function starting here
    /// may change; all that the convention lets it, when that is not known.
    /// Compilers keep values in the others over a call (`-fipa-ra`).
    fn changes(&self, a: u64) -> (u16, u16);
    /// May return a second time, after more of the caller has run (`setjmp`,
    /// `vfork`).
    fn twice(&self, a: u64) -> bool;
    /// What runs on here, over padding, comes to a trap, to no code, or into a
    /// function that others call.
    fn for_others(&self, a: u64) -> bool;
    /// Code takes this address, or data holds it, or `derive` was told of it.
    /// Any other number is no address, whatever it looks like.
    fn named(&self, a: u64) -> bool;
    /// Code computes this address from another one.
    fn derive(&self, a: u64);
    /// An instruction here yields an address only compared, never used (the
    /// start-up code's `__TMC_END__`).
    fn no_pointer(&self, ip: u64) -> bool;
    /// The file refers to this constant address directly.
    fn referenced(&self, a: u64) -> bool;
    /// Never returns (a function start, or a PLT stub or import slot).
    fn noreturn(&self, a: u64) -> bool;
}

/// Functions connected by jumps into each other's middle (a function and its
/// `.cold` part), analysed as one.
pub struct Unit {
    pub ranges: Vec<(u64, u64)>,
    /// Decoded instructions in address order.
    pub code: Vec<Instruction>,
    /// Addresses entered from outside: the member functions' starts.
    pub starts: Vec<u64>,
    /// Exception landing pads.
    pub pads: Vec<u64>,
}

impl Unit {
    pub fn contains(&self, a: u64) -> bool {
        self.ranges.iter().any(|(s, e)| a >= *s && a < *e)
    }
    pub(crate) fn index(&self, a: u64) -> Option<usize> {
        self.code.binary_search_by_key(&a, |i| i.ip()).ok()
    }
}

/// The tracked global cells: address to (size, every value it may hold).
#[derive(Debug, Default, Clone)]
pub struct Memory {
    pub cells: BTreeMap<u64, (u32, V)>,
}

impl Memory {
    pub fn overlapping(&self, a: u64, size: u64) -> impl Iterator<Item = (u64, u32, &V)> {
        self.cells
            .range(a.saturating_sub(7)..a.saturating_add(size))
            .filter(move |(c, (s, _))| c.saturating_add(*s as u64) > a)
            .map(|(c, (s, v))| (*c, *s, v))
    }
    /// Adds a possible value; true when the cell changed.
    pub fn store(&mut self, a: u64, size: u32, v: &V, l: &mut Loss) -> bool {
        let hit: Vec<(u64, u32, V)> = self
            .overlapping(a, size as u64)
            .map(|(c, s, o)| (c, s, o.clone()))
            .collect();
        let mut changed = false;
        for (c, s, old) in hit {
            let (cell_end, end) = (c.saturating_add(s as u64), a.saturating_add(size as u64));
            let new = if c >= a && cell_end <= end {
                v.extract((c - a) as u32 * 8, s * 8)
            } else if a >= c && end <= cell_end {
                old.insert((a - c) as u32 * 8, size * 8, v)
            } else {
                l.lose(v);
                V::unk(s * 8)
            };
            let j = old.join(0, &new, 0, l);
            if j != old {
                self.cells.insert(c, (s, j));
                changed = true;
            }
        }
        changed
    }
}

/// What an analysis observed besides its results.
#[derive(Debug, Default)]
pub struct Events {
    /// Stores to constant addresses in writable data: (address, size, value,
    /// the value or the path says something about the CPU).
    pub stores: Vec<(u64, u32, V, bool)>,
    /// Code and data addresses that left the model.
    pub escapes: BTreeSet<u64>,
    /// Addresses passed as arguments to a call that was not followed:
    /// (callee, address).
    pub passed: BTreeSet<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
enum Fl {
    Unk,
    /// `cmp a, b` on `w` bits (`test r, r` is `cmp r, 0`). `reg`: the
    /// register `a` came from, while it still holds it.
    Cmp {
        a: V,
        b: V,
        w: u32,
        reg: Option<usize>,
    },
    /// Result of an operation: zero and sign are known; `cf` if known; a
    /// logic operation clears overflow.
    Res {
        v: V,
        w: u32,
        cf: BitFacts,
        logic: bool,
    },
    /// Only the carry flag.
    Carry(BitFacts),
}

#[derive(Debug, Clone)]
struct State {
    r: [V; 16],
    x: [[V; 2]; 16],
    /// Stack slots by (frame base, offset): size and value.
    slots: BTreeMap<(u64, i64), (u32, V)>,
    fl: Fl,
    /// CPU facts proven on every path to here.
    p: Facts,
    /// The address of something in the frame may be known elsewhere.
    leaked: bool,
}

impl State {
    fn entry() -> State {
        let mut s = State {
            r: std::array::from_fn(|_| UNK),
            x: std::array::from_fn(|_| [UNK, UNK]),
            slots: BTreeMap::new(),
            fl: Fl::Unk,
            p: 0,
            leaked: false,
        };
        s.r[RSP] = V::Frame { base: 0, off: 0 };
        s
    }

    fn join(&self, o: &State, l: &mut Loss) -> State {
        let (pa, pb) = (self.p, o.p);
        let r = std::array::from_fn(|i| self.r[i].join(pa, &o.r[i], pb, l));
        let x = std::array::from_fn(|i| {
            std::array::from_fn(|k| self.x[i][k].join(pa, &o.x[i][k], pb, l))
        });
        let mut slots = BTreeMap::new();
        for (k, (s, v)) in &self.slots {
            match o.slots.get(k) {
                Some((t, w)) if t == s => {
                    slots.insert(*k, (*s, v.join(pa, w, pb, l)));
                }
                _ => l.lose(v),
            }
        }
        for (k, (_, v)) in &o.slots {
            if !slots.contains_key(k) {
                l.lose(v);
            }
        }
        State {
            r,
            x,
            slots,
            fl: if self.fl == o.fl {
                self.fl.clone()
            } else {
                Fl::Unk
            },
            p: pa & pb,
            leaked: self.leaked || o.leaked || l.frame,
        }
    }

    fn same(&self, o: &State) -> bool {
        self.p == o.p
            && self.leaked == o.leaked
            && self.r == o.r
            && self.x == o.x
            && self.slots == o.slots
            && self.fl == o.fl
    }
}

/// Where a memory operand points.
enum Addr {
    /// One of these addresses.
    Abs(Vec<u64>),
    /// Somewhere from one of these addresses on (an unknown index).
    Indexed(Vec<u64>),
    Frame(u64, i64),
    /// Somewhere in the frame.
    FrameAny,
    Unknown,
}

/// A conditional branch that proves something: (block it ends, target,
/// address of the branch, facts proven by taking this side).
pub type Edge = (u64, u64, u64, Facts);

#[derive(Debug, Default, Clone)]
pub struct Outcome {
    /// Why the function could not be analysed.
    pub fail: Option<String>,
    /// Facts from this address up to the end address (exclusive).
    pub segments: BTreeMap<u64, (u64, Facts)>,
    /// Control leaving to another function: (instruction, target) to facts.
    pub out: BTreeMap<(u64, u64), Facts>,
    /// Control flow between blocks: (from block, to block, branch, facts
    /// gained on this edge).
    pub edges: BTreeMap<(u64, u64), (u64, Facts)>,
    /// What a caller learns: the return value or the fact that it returned.
    pub informs_caller: bool,
    /// `cpuid` or `xgetbv` with a leaf that the caller chooses.
    pub needs_caller: bool,
    /// Tracked cells read (their start addresses).
    pub reads: BTreeSet<u64>,
    /// Where the jump tables lead that were followed.
    pub tables: BTreeSet<u64>,
    /// Functions called but not followed, also from followed callees.
    pub opaque: BTreeSet<u64>,
    /// Instructions evaluated.
    pub steps: u64,
    /// Calls one of several known functions through a pointer.
    pub dispatches: bool,
    /// An ifunc resolver: every value it can return, with the facts proven
    /// on the paths that return it; `None` when not known.
    pub returns: Option<Vec<(u64, Facts)>>,
}

impl Outcome {
    /// Facts at an instruction; `None` when the analysis never reached it.
    pub fn at(&self, ip: u64) -> Option<Facts> {
        let (_, (end, f)) = self.segments.range(..=ip).next_back()?;
        (ip < *end).then_some(*f)
    }
}

/// What a call returns to its caller.
#[derive(Clone)]
pub struct Exit {
    rax: V,
    rdx: V,
    slots: BTreeMap<(u64, i64), (u32, V)>,
    p: Facts,
    leaked: bool,
}

/// One remembered call: arguments, result (`None`: does not return), what it
/// depended on (cells read, functions called but not followed).
pub type Call = (Vec<V>, Option<Exit>, BTreeSet<u64>);

pub struct Flow<'a, W: World> {
    pub world: &'a W,
    pub mem: &'a Memory,
    pub events: &'a mut Events,
    /// Calls already evaluated with the current memory, by callee start.
    pub memo: &'a mut BTreeMap<u64, Vec<Call>>,
    factory: InstructionInfoFactory,
    reads: BTreeSet<u64>,
    needs_caller: bool,
    param_store: bool,
    dispatches: bool,
    steps: u64,
    depth: u32,
    /// The depth limit was met: the result holds, but a shallower call could
    /// learn more.
    cut: bool,
    /// The unit is one ifunc resolver: it returns a pointer in rax, and rdx
    /// is a scratch register (no caller of such a function reads it).
    one_result: bool,
}

struct Run {
    out: Outcome,
    exit: Option<Exit>,
}

fn gpr(r: Register) -> Option<usize> {
    r.is_gpr().then(|| r.full_register().number())
}

fn width(r: Register) -> u32 {
    r.size() as u32 * 8
}

fn is_high8(r: Register) -> bool {
    matches!(r, Register::AH | Register::BH | Register::CH | Register::DH)
}

fn xmm(r: Register) -> Option<usize> {
    (r.is_xmm() && r.number() < 16).then(|| r.number())
}

impl<'a, W: World> Flow<'a, W> {
    pub fn new(
        world: &'a W,
        mem: &'a Memory,
        events: &'a mut Events,
        memo: &'a mut BTreeMap<u64, Vec<Call>>,
    ) -> Self {
        Flow {
            world,
            mem,
            events,
            memo,
            factory: InstructionInfoFactory::new(),
            reads: BTreeSet::new(),
            needs_caller: false,
            param_store: false,
            dispatches: false,
            steps: 0,
            depth: 0,
            cut: false,
            one_result: false,
        }
    }

    /// Analyses a unit entered from anywhere, with nothing known.
    pub fn unit(mut self, u: &Unit) -> Outcome {
        let starts = u.starts.iter().map(|s| (*s, State::entry())).collect();
        let r = self.run(u, starts);
        let mut o = r.out;
        if let Some(x) = &r.exit {
            let resolver = self.world.resolver(u);
            o.returns = resolver.then(|| x.rax.alts()).flatten().map(|l| {
                l.into_iter()
                    .map(|(a, f)| (a, f | x.p))
                    .filter(|(_, f)| !cpu::impossible(*f))
                    .collect()
            });
            // What a resolver returns is followed as a selection; the loader
            // reads nothing else.
            if o.returns.is_none() {
                self.escape(&x.rax);
            }
            if o.returns.is_none() {
                self.escape(&x.rdx);
            }
            o.informs_caller = x.rax.informative() || x.rdx.informative() || cpu::informative(x.p);
        }
        o.informs_caller |= self.param_store;
        o.needs_caller = self.needs_caller;
        o.dispatches = self.dispatches;
        o.steps = self.steps;
        (o.opaque, o.reads) = self
            .reads
            .iter()
            .partition(|a| self.world.region(**a) == Region::Code);
        o
    }

    fn run(&mut self, u: &Unit, starts: Vec<(u64, State)>) -> Run {
        let outer = self.one_result;
        self.one_result = u.ranges.len() == 1 && self.world.resolver(u);
        let mut leaders = static_leaders(u);
        let mut tables: BTreeSet<u64> = BTreeSet::new();
        loop {
            match self.pass(u, &starts, &leaders, &mut tables) {
                Ok(r) => {
                    self.one_result = outer;
                    return r;
                }
                Err(new) => leaders.extend(new),
            }
        }
    }

    /// One fixpoint with the given block starts; `Err`: a jump table led to
    /// new ones.
    fn pass(
        &mut self,
        u: &Unit,
        starts: &[(u64, State)],
        leaders: &BTreeSet<u64>,
        tables: &mut BTreeSet<u64>,
    ) -> Result<Run, BTreeSet<u64>> {
        let mut ins: BTreeMap<u64, State> = BTreeMap::new();
        // In address order, which is close to execution order.
        let mut work: BTreeSet<u64> = BTreeSet::new();
        let mut out = Outcome::default();
        let mut exit: Option<Exit> = None;
        let unknown = || State {
            r: std::array::from_fn(|_| UNK),
            leaked: true,
            ..State::entry()
        };
        // An entry that is not an instruction (a damaged file: no bytes for a
        // function, or a landing pad inside an instruction): code runs from
        // there that is not seen, so nothing here is analysed.
        let entries = starts.iter().map(|s| s.0).chain(u.pads.iter().copied());
        for a in entries {
            if u.index(a).is_none() {
                return Ok(Run {
                    out: Outcome {
                        fail: Some(format!("no instruction starts at the entry {a:#x}")),
                        ..Default::default()
                    },
                    exit: None,
                });
            }
        }
        for (a, s) in starts {
            ins.insert(*a, s.clone());
            work.insert(*a);
        }
        for a in &u.pads {
            ins.insert(*a, unknown());
            work.insert(*a);
        }
        let targets = static_targets(u);
        let world = self.world;
        let live = live_in(u, leaders, self.one_result, &|t| world.takes(t));
        let mut orphans_done = false;
        loop {
            let Some(b) = work.pop_first() else {
                if orphans_done {
                    break;
                }
                orphans_done = true;
                // Blocks nothing visible leads to: entered in a way this
                // analysis does not see.
                for a in leaders {
                    if !ins.contains_key(a) && !targets.contains(a) && !tables.contains(a) {
                        let i = u.index(*a).expect("leaders are instructions");
                        if !matches!(u.code[i].mnemonic(), M::Nop | M::Int3 | M::INVALID) {
                            ins.insert(*a, unknown());
                            work.insert(*a);
                        }
                    }
                }
                continue;
            };
            let mut s = ins[&b].clone();
            let mut i = u.index(b).expect("blocks start at instructions");
            let mut seg = b;
            let fail = |why: String| {
                Ok(Run {
                    out: Outcome {
                        fail: Some(why),
                        ..Default::default()
                    },
                    exit: None,
                })
            };
            let mut next: Vec<(u64, State, u64, Facts)> = Vec::new();
            loop {
                let x = u.code[i];
                let ip = x.ip();
                self.steps += 1;
                if self.steps > BUDGET {
                    return fail("too complex to analyse".into());
                }
                if x.is_invalid() {
                    return fail(format!("undecodable bytes at {:#x}", ip));
                }
                let p0 = s.p;
                let mut falls = true;
                match x.flow_control() {
                    FlowControl::Next => self.step(&x, &mut s),
                    FlowControl::ConditionalBranch => {
                        let t = x.near_branch_target();
                        let (yes, no) = if x.is_jcc_short_or_near() {
                            self.condition(&s, x.condition_code())
                        } else {
                            (0, 0) // loop, jrcxz
                        };
                        if !x.is_jcc_short_or_near() {
                            s.r[RCX] = UNK;
                        }
                        let cc = x.condition_code();
                        if yes != IMPOSSIBLE {
                            let mut a = s.clone();
                            a.p |= yes;
                            self.refine(&mut a, cc, true);
                            if u.contains(t) {
                                next.push((t, a, ip, yes));
                            } else {
                                out.out.insert((ip, t), a.p);
                                self.tail(t, a, &mut exit);
                            }
                        }
                        if no != IMPOSSIBLE {
                            s.p |= no;
                            self.refine(&mut s, cc, false);
                            next.push((x.next_ip(), s.clone(), ip, no));
                        }
                        falls = false;
                    }
                    FlowControl::UnconditionalBranch => {
                        let t = x.near_branch_target();
                        if u.contains(t) {
                            next.push((t, s.clone(), ip, 0));
                        } else {
                            out.out.insert((ip, t), s.p);
                            self.tail(t, s.clone(), &mut exit);
                        }
                        falls = false;
                    }
                    FlowControl::IndirectBranch => {
                        falls = false;
                        match self.indirect(&x, &mut s, Some(u)) {
                            Some(ts) => {
                                for (t, f) in ts {
                                    let mut a = s.clone();
                                    a.p |= f;
                                    if u.contains(t) {
                                        next.push((t, a, ip, f));
                                    } else {
                                        out.out.insert((ip, t), a.p);
                                        self.tail(t, a, &mut exit);
                                    }
                                }
                            }
                            None => match self.table_targets(&x, &s, u) {
                                Some(Ok(ts)) => {
                                    for t in ts {
                                        tables.insert(t);
                                        next.push((t, s.clone(), ip, 0));
                                    }
                                }
                                Some(Err(())) => {
                                    return fail(format!("indirect jump at {:#x}", ip))
                                }
                                // A value the analysis lost: a jump to
                                // another function, or through any jump
                                // table this function has.
                                None => match self.all_tables(u) {
                                    Ok(ts) => {
                                        for t in ts {
                                            tables.insert(t);
                                            next.push((t, s.clone(), ip, 0));
                                        }
                                        let mut a = s.clone();
                                        self.opaque(&mut a, None);
                                        self.leave(&a, &mut exit);
                                    }
                                    Err(()) => return fail(format!("indirect jump at {:#x}", ip)),
                                },
                            },
                        }
                    }
                    FlowControl::Return => {
                        self.leave(&s, &mut exit);
                        falls = false;
                    }
                    FlowControl::Call if own_call(u, starts, &x) => {
                        // It may do anything with what it finds, and the code
                        // behind the call goes on with that.
                        self.forget(&mut s);
                        next.push((x.near_branch_target(), s.clone(), ip, 0));
                    }
                    FlowControl::Call | FlowControl::IndirectCall => {
                        falls = self.call(&x, &mut s, &mut out);
                    }
                    FlowControl::Interrupt if x.mnemonic() == M::Int3 => falls = false,
                    FlowControl::Exception => falls = false,
                    _ => {
                        if x.mnemonic() == M::Xbegin {
                            let mut a = s.clone();
                            a.r[RAX] = UNK;
                            next.push((x.near_branch_target(), a, ip, 0));
                        }
                        self.step(&x, &mut s)
                    }
                }
                if s.p != p0 && falls {
                    out.segments.insert(seg, (x.next_ip(), p0));
                    seg = x.next_ip();
                }
                let n = x.next_ip();
                let stop = !falls || leaders.contains(&n);
                let last = u.code.get(i + 1).is_none_or(|y| y.ip() != n);
                if stop || last {
                    let seg_p = if falls { s.p } else { p0 };
                    if seg < n {
                        out.segments.insert(seg, (n, seg_p));
                    }
                }
                if falls && last {
                    // The end of the function: code runs into what follows,
                    // also behind a call that is not known never to return.
                    // Most often the compiler knew that it does not. It is so
                    // when the stack pointer is not where it was at the entry
                    // and the code behind works for others that call it: from
                    // here that code could not return.
                    let call = matches!(x.flow_control(), FlowControl::Call | FlowControl::IndirectCall);
                    let moved = matches!(s.r[RSP], V::Frame { .. }) && starts.iter().all(|e| e.1.r[RSP] != s.r[RSP]);
                    if !call {
                        out.out.insert((ip, n), s.p);
                    }
                    if !(call && moved && self.world.for_others(n)) {
                        self.tail(n, s.clone(), &mut exit);
                    }
                    break;
                }
                if !falls {
                    break;
                }
                if stop {
                    next.push((n, s.clone(), ip, 0));
                    break;
                }
                i += 1;
            }
            let mut unseen: BTreeSet<u64> = BTreeSet::new();
            for (t, mut st, branch, gain) in next {
                if u.index(t).is_none() {
                    return fail(format!(
                        "jump into the middle of an instruction at {:#x}",
                        branch
                    ));
                }
                if !leaders.contains(&t) {
                    unseen.insert(t);
                    continue;
                }
                let live = live.get(&t).copied().unwrap_or(!0);
                for (k, r) in st.r.iter_mut().enumerate() {
                    if live >> k & 1 == 0 {
                        *r = UNK;
                    }
                }
                let e = out.edges.entry((b, t)).or_insert((branch, gain));
                if e.0 != branch {
                    e.1 &= gain; // two branches to one block
                } else {
                    *e = (branch, gain);
                }
                match ins.get(&t) {
                    None => {
                        ins.insert(t, st);
                        work.insert(t);
                    }
                    Some(old) => {
                        let mut l = Loss::default();
                        self.steps += old.slots.len() as u64 / 4;
                        let j = old.join(&st, &mut l);
                        self.lost(l);
                        if !j.same(old) {
                            ins.insert(t, j);
                            work.insert(t);
                        }
                    }
                }
            }
            if !unseen.is_empty() {
                return Err(unseen);
            }
        }
        out.tables = tables.clone();
        Ok(Run { out, exit })
    }

    /// Nothing is known any more but the facts; what the registers and the
    /// frame held may be used anywhere.
    fn forget(&mut self, s: &mut State) {
        let held: Vec<V> = s.r.iter().chain(s.x.iter().flatten()).cloned().collect();
        for v in held {
            self.escape(&v);
        }
        self.drop_slots(s);
        *s = State {
            r: std::array::from_fn(|_| UNK),
            leaked: true,
            p: s.p,
            ..State::entry()
        };
    }

    fn lost(&mut self, l: Loss) {
        for a in l.addrs {
            if matches!(self.world.region(a), Region::Code | Region::Writable) {
                self.events.escapes.insert(a);
            }
        }
    }

    /// The value goes where it cannot be followed.
    fn escape(&mut self, v: &V) {
        let mut l = Loss::default();
        l.lose(v);
        self.lost(l);
    }

    fn lose(&mut self, s: &mut State, v: &V) {
        if let V::Frame { .. } = v {
            s.leaked = true;
        }
        self.escape(v);
    }

    fn leave(&mut self, s: &State, exit: &mut Option<Exit>) {
        // It goes on at what stands on top of the stack.
        let top: Vec<V> = match s.r[RSP] {
            V::Frame { base, off } => s
                .slots
                .iter()
                .filter(|((b, o), (n, _))| {
                    *b == base && *o < off.saturating_add(8) && o.saturating_add(*n as i64) > off
                })
                .map(|(_, (_, v))| v.clone())
                .collect(),
            _ => s.slots.values().map(|x| x.1.clone()).collect(),
        };
        // Results in vector registers are not followed to the caller.
        for v in top.iter().chain(s.x[..2].iter().flatten()) {
            self.escape(v);
        }
        let e = Exit {
            rax: s.r[RAX].clone(),
            rdx: if self.one_result {
                UNK
            } else {
                s.r[RDX].clone()
            },
            slots: s.slots.clone(),
            p: s.p,
            leaked: s.leaked,
        };
        self.join_exit(e, exit);
    }

    fn join_exit(&mut self, e: Exit, exit: &mut Option<Exit>) {
        *exit = Some(match exit.take() {
            None => e,
            Some(o) => {
                let mut l = Loss::default();
                let mut slots = BTreeMap::new();
                for (k, (n, v)) in &o.slots {
                    match e.slots.get(k) {
                        Some((m, w)) if m == n => {
                            slots.insert(*k, (*n, v.join(o.p, w, e.p, &mut l)));
                        }
                        _ => l.lose(v),
                    }
                }
                let r = Exit {
                    rax: o.rax.join(o.p, &e.rax, e.p, &mut l),
                    rdx: o.rdx.join(o.p, &e.rdx, e.p, &mut l),
                    slots,
                    p: o.p & e.p,
                    leaked: o.leaked || e.leaked || l.frame,
                };
                self.lost(l);
                r
            }
        });
    }

    /// A jump to another function: its return is this function's return.
    fn tail(&mut self, t: u64, mut s: State, exit: &mut Option<Exit>) {
        // At a tail jump the stack pointer is where a call would put it.
        if self.invoke(t, &mut s, true) {
            self.leave(&s, exit);
        }
    }

    /// Runs the call; false when it does not return.
    fn call(&mut self, x: &Instruction, s: &mut State, out: &mut Outcome) -> bool {
        if x.flow_control() == FlowControl::Call {
            let t = x.near_branch_target();
            out.out.insert((x.ip(), t), s.p);
            return self.invoke(t, s, false);
        }
        if x.op0_kind() == OpKind::Memory {
            if let Addr::Abs(v) = self.address(x, s) {
                if v.len() == 1 && self.world.noreturn(v[0]) {
                    return false;
                }
                if v.iter().any(|a| self.world.twice(*a)) {
                    self.opaque(s, None);
                    self.forget(s);
                    return true;
                }
            }
        }
        match self.indirect(x, s, None) {
            Some(ts) => {
                let single = ts.len() == 1;
                for (t, f) in &ts {
                    out.out.insert((x.ip(), *t), s.p | f);
                }
                if single {
                    return self.invoke(ts[0].0, s, false);
                }
                // Registers no target reads are not arguments (the register
                // that held the target, for one).
                let read = ts.iter().fold(0u16, |m, (t, _)| m | self.world.reads(*t));
                for i in CALL_READS {
                    if read >> i & 1 == 0 {
                        s.r[i] = UNK;
                    }
                }
                let taken = ts.iter().fold(0u16, |m, (t, _)| m | self.world.takes(*t));
                for i in (0..16).filter(|i| *i != RSP && taken >> i & 1 == 1) {
                    let v = s.r[i].clone();
                    self.lose(s, &v);
                }
                self.opaque(s, None);
            }
            None => self.opaque(s, None),
        }
        true
    }

    /// Functions an indirect call or jump goes to, with what selecting each
    /// one proves; `None` when not known. `own`: the unit in which a jump is
    /// followed.
    fn indirect(
        &mut self,
        x: &Instruction,
        s: &mut State,
        own: Option<&Unit>,
    ) -> Option<Vec<(u64, Facts)>> {
        let v = self.read(x, 0, s);
        let a = v.alts()?;
        if !a.iter().all(|(c, _)| self.world.region(*c) == Region::Code) {
            return None;
        }
        if self.depth > 0 {
            // Only the outermost function's calls are recorded.
            for (t, _) in a.iter().filter(|(t, _)| own.is_none_or(|u| !u.contains(*t))) {
                self.escape(&V::c(*t));
            }
        }
        self.dispatches |= a.len() > 1;
        Some(a)
    }

    /// Targets of a jump through a jump table: `None` when the jumped-to value
    /// is not known to come from one, `Err` when the table cannot be read.
    fn table_targets(
        &mut self,
        x: &Instruction,
        s: &State,
        u: &Unit,
    ) -> Option<Result<Vec<u64>, ()>> {
        let (t, relative) = match x.op0_kind() {
            OpKind::Memory => match self.address(x, s) {
                Addr::Indexed(a) if a.len() == 1 && self.world.region(a[0]) == Region::Const => {
                    (a[0], false)
                }
                _ => return None,
            },
            _ => match &s.r[gpr(x.op0_register())?] {
                V::Target(t) => (*t, true),
                V::Table(t, 8) => (*t, false),
                _ => return None,
            },
        };
        let v = self.table(t, relative, u);
        Some(v.and_then(|v| if v.is_empty() { Err(()) } else { Ok(v) }))
    }

    /// The targets of a jump table. Its length is not in the code (the bound
    /// check is not used), so entries are read to the next thing the file
    /// refers to, or to something that is not a code address. Empty: not a
    /// table of this function. `Err`: some entries lead out of the function
    /// where no end is certain.
    fn table(&self, t: u64, relative: bool, u: &Unit) -> Result<Vec<u64>, ()> {
        let size = if relative { 4 } else { 8 };
        let mut v = BTreeSet::new();
        let mut outside = false;
        for k in 0..=MAX_TABLE {
            let a = t + k * size;
            if self.world.region(a) != Region::Const || k > 0 && self.world.referenced(a) {
                break;
            }
            let Some(e) = self.world.constant(a, size as u32).as_const() else {
                break;
            };
            let target = if relative {
                t.wrapping_add(e as u32 as i32 as i64 as u64)
            } else {
                e
            };
            if self.world.region(target) != Region::Code {
                break;
            }
            if u.contains(target) && u.index(target).is_some() {
                v.insert(target);
            } else {
                outside = true;
            }
            if k == MAX_TABLE {
                outside = true;
            }
        }
        if outside && !v.is_empty() {
            return Err(());
        }
        Ok(v.into_iter().collect())
    }

    /// Every target of every jump table the function refers to: where a jump
    /// through a value that was lost can go inside the function.
    fn all_tables(&self, u: &Unit) -> Result<Vec<u64>, ()> {
        let mut seen = BTreeSet::new();
        let mut v = BTreeSet::new();
        for x in &u.code {
            if !(0..x.op_count()).any(|i| x.op_kind(i) == OpKind::Memory) {
                continue;
            }
            let a = if x.is_ip_rel_memory_operand() {
                x.ip_rel_memory_address()
            } else {
                x.memory_displacement64()
            };
            if self.world.region(a) == Region::Const && seen.insert(a) {
                v.extend(self.table(a, true, u)?);
                v.extend(self.table(a, false, u)?);
            }
        }
        Ok(v.into_iter().collect())
    }

    /// Calls (or tail-jumps to) `t`; false when it does not return.
    fn invoke(&mut self, t: u64, s: &mut State, tail: bool) -> bool {
        if self.world.noreturn(t) {
            self.opaque(s, Some(t));
            return false;
        }
        // Not as an argument: no callee is followed with these.
        let taken = self.world.takes(t);
        for i in (0..16).filter(|i| *i != RSP && taken >> i & 1 == 1) {
            let v = s.r[i].clone();
            self.lose(s, &v);
        }
        if self.world.twice(t) {
            self.opaque(s, Some(t));
            self.forget(s);
            return true;
        }
        let callee = self.world.callee(t).filter(|u| u.code.len() <= MAX_INLINE);
        if callee.is_none() {
            self.reads.insert(t);
        }
        let (Some(u), V::Frame { base, off }) = (callee, s.r[RSP].clone()) else {
            self.opaque(s, Some(t));
            return true;
        };
        if self.depth >= MAX_DEPTH {
            self.cut = true;
            self.opaque(s, Some(t));
            return true;
        }
        let shares_frame = s.leaked || ARGS.iter().any(|i| matches!(s.r[*i], V::Frame { .. }));
        let mut c = State::entry();
        for i in ARGS {
            c.r[i] = s.r[i].clone();
        }
        c.r[RSP] = V::Frame {
            base,
            off: if tail { off } else { off.wrapping_sub(8) },
        };
        c.leaked = s.leaked;
        if shares_frame {
            c.slots = s.slots.clone();
        }
        let args: Vec<V> = ARGS.iter().map(|i| c.r[*i].clone()).collect();
        let known = (!shares_frame)
            .then(|| self.memo.get(&t))
            .flatten()
            .and_then(|m| m.iter().find(|k| k.0 == args))
            .map(|k| (k.1.clone(), k.2.clone()));
        let exit = match known {
            Some((e, r)) => {
                self.reads.extend(r);
                e
            }
            None => {
                let outer = std::mem::take(&mut self.reads);
                let outer_cut = std::mem::take(&mut self.cut);
                self.depth += 1;
                let r = self.run(&u, vec![(t, c)]);
                self.depth -= 1;
                let inner = std::mem::replace(&mut self.reads, outer);
                let cut = self.cut;
                self.cut |= outer_cut;
                self.reads.extend(inner.iter().copied());
                if r.out.fail.is_some() {
                    self.opaque(s, Some(t));
                    return true;
                }
                if !shares_frame && !cut {
                    self.memo
                        .entry(t)
                        .or_default()
                        .push((args, r.exit.clone(), inner));
                }
                r.exit
            }
        };
        let Some(e) = exit else {
            return false;
        };
        self.clobber_call(s, Some(t));
        s.r[RAX] = e.rax;
        s.r[RDX] = e.rdx;
        s.p |= e.p;
        s.leaked |= e.leaked;
        if shares_frame {
            s.slots = e
                .slots
                .into_iter()
                .filter(|((b, o), _)| *b != base || *o >= off)
                .collect();
        }
        true
    }

    fn clobber_call(&mut self, s: &mut State, callee: Option<u64>) {
        let broken = callee.map_or(0, |t| self.world.breaks(t));
        let (general, vector) = callee.map_or((!0, !0), |t| self.world.changes(t));
        for (i, r) in s.r.iter_mut().enumerate() {
            let changed = if CALL_KEEPS.contains(&i) { broken } else { general };
            if i != RSP && *r != UNK && changed >> i & 1 == 1 {
                *r = UNK;
            }
        }
        for (i, x) in s.x.iter_mut().enumerate() {
            if vector >> i & 1 == 1 {
                *x = [UNK, UNK];
            }
        }
        s.fl = Fl::Unk;
    }

    /// A call to code that is not followed.
    fn opaque(&mut self, s: &mut State, callee: Option<u64>) {
        for i in CALL_READS {
            let v = s.r[i].clone();
            match (callee, v.alts()) {
                (Some(t), Some(a)) => {
                    for (c, _) in a {
                        // Not left over from before: the callee reads it.
                        if matches!(self.world.region(c), Region::Code | Region::Writable)
                            && self.world.reads(t) >> i & 1 == 1
                        {
                            self.events.passed.insert((t, c));
                        }
                    }
                }
                _ => self.lose(s, &v),
            }
        }
        for v in s.x[..8].iter().flatten().cloned().collect::<Vec<V>>() {
            self.lose(s, &v);
        }
        let top = match s.r[RSP] {
            V::Frame { base, off } => Some((base, off)),
            _ => None,
        };
        // Outgoing stack arguments, which a structure passed by value can make
        // as large as it likes: they end where nothing was stored for a while.
        // With a leaked frame, every slot.
        let end = top.map_or(0, |(b, o)| {
            s.slots.range((b, o)..).take_while(|((sb, _), _)| *sb == b).fold(
                o.saturating_add(ARGUMENTS),
                |end, ((_, so), (n, _))| match *so < end {
                    true => end.max(so.saturating_add(*n as i64).saturating_add(ARGUMENTS)),
                    false => end,
                },
            )
        });
        let passed: Vec<V> = s
            .slots
            .iter()
            .filter(|((b, o), _)| {
                s.leaked || top.is_none_or(|(tb, to)| *b != tb || (*o >= to && *o < end))
            })
            .map(|(_, (_, v))| v.clone())
            .collect();
        for v in passed {
            self.lose(s, &v);
        }
        if s.leaked || top.is_none() {
            self.drop_slots(s);
        } else if let Some((b, o)) = top {
            s.slots.retain(|(sb, so), _| *sb != b || *so >= o);
        }
        self.clobber_call(s, callee);
    }

    fn drop_slots(&mut self, s: &mut State) {
        for (_, (_, v)) in std::mem::take(&mut s.slots) {
            self.lose(s, &v);
        }
    }

    // ---- operands ----

    fn reg(&self, s: &State, r: Register) -> V {
        if let Some(i) = gpr(r) {
            if is_high8(r) {
                s.r[i].extract(8, 8)
            } else {
                s.r[i].trunc(width(r))
            }
        } else if let Some(i) = xmm(r) {
            s.x[i][0].clone()
        } else {
            UNK
        }
    }

    fn set(&mut self, s: &mut State, r: Register, v: V) {
        let Some(i) = gpr(r) else {
            return;
        };
        if let Fl::Cmp { reg, .. } = &mut s.fl {
            if *reg == Some(i) {
                *reg = None;
            }
        }
        s.r[i] = match width(r) {
            64 => v,
            32 => v.trunc(32),
            w => {
                let old = s.r[i].clone();
                old.insert(if is_high8(r) { 8 } else { 0 }, w, &v)
            }
        };
    }

    fn address(&self, x: &Instruction, s: &State) -> Addr {
        if matches!(x.segment_prefix(), Register::FS | Register::GS) {
            return Addr::Unknown;
        }
        if x.is_ip_rel_memory_operand() {
            return Addr::Abs(vec![x.ip_rel_memory_address()]);
        }
        let disp = x.memory_displacement64();
        let get = |r: Register, scale: u64| -> V {
            if r == Register::None {
                return V::c(0);
            }
            let v = self.reg(s, r);
            match v.alts() {
                _ if scale == 1 => v,
                Some(a) => V::from_alts(
                    a.into_iter()
                        .map(|(c, f)| (c.wrapping_mul(scale), f))
                        .collect(),
                ),
                None => UNK,
            }
        };
        let b = get(x.memory_base(), 1);
        let i = get(x.memory_index(), x.memory_index_scale() as u64);
        let consts = |v: &V| -> Option<Vec<u64>> {
            v.alts()
                .map(|a| a.iter().map(|(c, _)| c.wrapping_add(disp)).collect())
        };
        if let (V::Frame { base, off }, k) | (k, V::Frame { base, off }) = (&b, &i) {
            return match k.as_const() {
                Some(c) => Addr::Frame(*base, off.wrapping_add(c.wrapping_add(disp) as i64)),
                None => Addr::FrameAny,
            };
        }
        if let Some(a) = consts(&b.add(&i, 64)) {
            return Addr::Abs(a);
        }
        for v in [&b, &i] {
            if let Some(a) = consts(v) {
                if a.iter().all(|c| self.world.region(*c) != Region::No) {
                    return Addr::Indexed(a);
                }
            }
        }
        if self.world.region(disp) != Region::No {
            return Addr::Indexed(vec![disp]);
        }
        Addr::Unknown
    }

    fn load(&mut self, a: Addr, size: u32, s: &mut State) -> V {
        let w = size * 8;
        if size == 0 || size > 8 {
            self.touch_pointers(&a, s);
            return UNK;
        }
        match a {
            Addr::Abs(v) => {
                let mut r: Option<V> = None;
                let mut l = Loss::default();
                for c in v {
                    let x = self.load_abs(c, size);
                    r = Some(match r {
                        None => x,
                        Some(o) => o.join(0, &x, 0, &mut l),
                    });
                }
                self.lost(l);
                r.unwrap_or(V::unk(w))
            }
            Addr::Indexed(v) => {
                if v.len() == 1 && size >= 4 && self.world.region(v[0]) == Region::Const {
                    return V::Table(v[0], size as u8);
                }
                self.touch_pointers(&Addr::Indexed(v), s);
                V::unk(w)
            }
            Addr::Frame(b, o) => {
                for ((sb, so), (n, v)) in s.slots.range(..=(b, o)).rev().take(1) {
                    if *sb == b
                        && *so <= o
                        && o.saturating_add(size as i64) <= so.saturating_add(*n as i64)
                    {
                        return if *so == o && *n == size {
                            v.clone()
                        } else {
                            v.extract((o - so) as u32 * 8, w)
                        };
                    }
                }
                V::unk(w)
            }
            _ => V::unk(w),
        }
    }

    /// An access that cannot be followed cell by cell: pointers stored there
    /// may be used from now on.
    fn touch_pointers(&mut self, a: &Addr, s: &mut State) {
        match a {
            Addr::Abs(v) | Addr::Indexed(v) => {
                for c in v {
                    if self.world.region(*c) == Region::Writable {
                        self.events.escapes.insert(*c);
                    }
                }
            }
            Addr::Frame(..) | Addr::FrameAny => {
                let v: Vec<V> = s.slots.values().map(|x| x.1.clone()).collect();
                for x in v {
                    self.lose(s, &x);
                }
            }
            Addr::Unknown => {}
        }
    }

    fn load_abs(&mut self, a: u64, size: u32) -> V {
        let w = size * 8;
        match self.world.region(a) {
            Region::Const => self.world.constant(a, size),
            Region::Writable => {
                let hits: Vec<(u64, u32, V)> = self
                    .mem
                    .overlapping(a, size as u64)
                    .map(|(c, s, v)| (c, s, v.clone()))
                    .collect();
                let mut r = V::unk(w);
                for (c, n, v) in hits {
                    self.reads.insert(c);
                    let (cell_end, end) = (c.saturating_add(n as u64), a.saturating_add(size as u64));
                    if c <= a && end <= cell_end {
                        r = v.extract((a - c) as u32 * 8, w);
                    } else if c >= a && cell_end <= end {
                        self.escape(&v);
                        r = r.insert((c - a) as u32 * 8, n * 8, &v);
                    } else {
                        self.escape(&v);
                    }
                }
                r
            }
            _ => V::unk(w),
        }
    }

    fn store(&mut self, a: Addr, size: u32, v: &V, s: &mut State) {
        let short;
        let v = if (1..8).contains(&size) {
            if let V::Frame { .. } = v {
                s.leaked = true;
            }
            short = v.trunc(size * 8);
            &short
        } else {
            v
        };
        match a {
            Addr::Abs(list) => {
                for c in list {
                    if self.world.region(c) != Region::Writable {
                        self.lose(s, v);
                        continue;
                    }
                    if size == 0 || size > 8 {
                        // Every cell it may cover becomes unknown.
                        self.events.escapes.insert(c);
                        self.lose(s, v);
                        continue;
                    }
                    let tracked = self.mem.overlapping(c, size as u64).next().is_some();
                    let says = says(v, s.p);
                    if tracked || says {
                        self.events.stores.push((c, size, v.strengthen(s.p), says));
                    }
                    if !tracked {
                        self.lose(s, v);
                    } else if let V::Frame { .. } = v {
                        s.leaked = true;
                    }
                }
            }
            Addr::Indexed(list) => {
                for c in list {
                    if self.world.region(c) == Region::Writable {
                        self.events.escapes.insert(c);
                    }
                }
                self.lose(s, v);
            }
            Addr::Frame(b, o) => {
                if b != 0 && o.saturating_add(size as i64) > 0 {
                    // Above the aligned base lies the rest of the frame.
                    self.drop_slots(s);
                    self.lose(s, v);
                    return;
                }
                let other_base = s.slots.keys().any(|k| k.0 != b);
                if other_base {
                    let gone: Vec<(u64, i64)> =
                        s.slots.keys().filter(|k| k.0 != b).copied().collect();
                    for k in gone {
                        if let Some((_, v)) = s.slots.remove(&k) {
                            self.lose(s, &v);
                        }
                    }
                }
                let end = o.saturating_add(size.max(1) as i64);
                let hit: Vec<(u64, i64)> = s
                    .slots
                    .iter()
                    .filter(|((sb, so), (n, _))| {
                        *sb == b && *so < end && so.saturating_add(*n as i64) > o
                    })
                    .map(|(k, _)| *k)
                    .collect();
                for k in hit {
                    let (n, old) = s.slots.remove(&k).expect("just found");
                    if k.1 <= o && end <= k.1.saturating_add(n as i64) && n <= 8 && n > size {
                        // Part of a slot.
                        let nv = old.insert((o - k.1) as u32 * 8, size * 8, v);
                        self.lose(s, &old);
                        s.slots.insert(k, (n, nv));
                        return;
                    }
                }
                if size > 0 && size <= 8 {
                    s.slots.insert((b, o), (size, v.clone()));
                } else {
                    if size == 0 {
                        self.drop_slots(s);
                    }
                    self.lose(s, v);
                }
            }
            Addr::FrameAny => {
                self.drop_slots(s);
                self.lose(s, v);
            }
            Addr::Unknown => {
                self.param_store |= says(v, s.p);
                self.lose(s, v);
                if s.leaked {
                    self.drop_slots(s);
                }
            }
        }
    }

    fn op_width(&self, x: &Instruction, n: u32) -> u32 {
        match x.op_kind(n) {
            OpKind::Register => width(x.op_register(n)),
            OpKind::Memory => x.memory_size().size() as u32 * 8,
            _ if n > 0 => self.op_width(x, 0),
            _ => 64,
        }
    }

    fn read(&mut self, x: &Instruction, n: u32, s: &mut State) -> V {
        match x.op_kind(n) {
            OpKind::Register => self.reg(s, x.op_register(n)),
            OpKind::Memory => {
                let a = self.address(x, s);
                self.load(a, x.memory_size().size() as u32, s)
            }
            OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64 => UNK,
            _ if self.world.no_pointer(x.ip()) => UNK,
            _ => V::c(x.immediate(n)),
        }
    }

    /// Arithmetic with an address: what comes out is followed as far as it is
    /// an address again. Else the address went into something (a number with
    /// other bits, a distance) from which it can be made again.
    fn turned(&mut self, s: &mut State, from: &[&V], to: &V) {
        let place = |a: u64| matches!(self.world.region(a), Region::Code | Region::Writable);
        let gone: Vec<V> = from
            .iter()
            .filter(|v| v.alts().is_some_and(|l| l.iter().any(|x| place(x.0) && self.world.named(x.0))))
            .map(|v| (*v).clone())
            .collect();
        if gone.is_empty() {
            return;
        }
        let to = to.alts().unwrap_or_default();
        to.iter().filter(|x| place(x.0)).for_each(|x| self.world.derive(x.0));
        if to.is_empty() || to.iter().any(|x| !place(x.0)) {
            for v in gone {
                self.lose(s, &v);
            }
        }
    }

    fn write(&mut self, x: &Instruction, n: u32, v: V, s: &mut State) {
        match x.op_kind(n) {
            OpKind::Register => self.set(s, x.op_register(n), v),
            _ => {
                let a = self.address(x, s);
                self.store(a, x.memory_size().size() as u32, &v, s);
            }
        }
    }

    // ---- flags ----

    /// Facts when the condition holds, and when it does not.
    fn condition(&self, s: &State, cc: ConditionCode) -> BitFacts {
        use ConditionCode as Cc;
        let swap = |(a, b): BitFacts| (b, a);
        let nothing = (0, 0);
        if !modelled(cc) {
            return nothing;
        }
        let (z, sg, c, zero_of): (BitFacts, BitFacts, BitFacts, bool) = match &s.fl {
            Fl::Unk => return nothing,
            Fl::Carry(c) => (nothing, nothing, *c, false),
            Fl::Res { v, w, cf, logic } => (v.eq(0, *w), v.bit(w - 1), *cf, *logic),
            Fl::Cmp { a, b, w, .. } => {
                if let (Some(x), Some(y)) = (a.alts(), b.alts()) {
                    let mut r = (IMPOSSIBLE, IMPOSSIBLE);
                    for (p, f) in &x {
                        for (q, g) in &y {
                            if holds(cc, *p, *q, *w) {
                                r.0 &= f | g;
                            } else {
                                r.1 &= f | g;
                            }
                        }
                    }
                    return r;
                }
                if let Some(k) = b.as_const() {
                    let small = a.bit(w - 1).0 == IMPOSSIBLE && k >> (w - 1) & 1 == 0;
                    let below = a.below(k, *w);
                    let eq = a.eq(k, *w);
                    if small && k != 0 {
                        // Both non-negative: signed order is unsigned order.
                        match cc {
                            Cc::l => return below,
                            Cc::ge => return swap(below),
                            Cc::le => return (below.0 & eq.0, below.1 | eq.1),
                            Cc::g => return (below.1 | eq.1, below.0 & eq.0),
                            _ => {}
                        }
                    }
                    let sign = if k == 0 { a.bit(w - 1) } else { nothing };
                    (eq, sign, below, k == 0)
                } else if let Some(k) = a.as_const() {
                    // k < b is "not b < k + 1".
                    let c = if k == mask(*w) {
                        (IMPOSSIBLE, 0)
                    } else {
                        swap(b.below(k + 1, *w))
                    };
                    (b.eq(k, *w), nothing, c, false)
                } else {
                    return nothing;
                }
            }
        };
        // Less (signed) is the sign when overflow is clear.
        let less = if zero_of { sg } else { nothing };
        match cc {
            Cc::e => z,
            Cc::ne => swap(z),
            Cc::b => c,
            Cc::ae => swap(c),
            Cc::be => (c.0 & z.0, c.1 | z.1),
            Cc::a => (c.1 | z.1, c.0 & z.0),
            Cc::s => sg,
            Cc::ns => swap(sg),
            Cc::l => less,
            Cc::ge => swap(less),
            Cc::le => (less.0 & z.0, less.1 | z.1),
            Cc::g => (less.1 | z.1, less.0 & z.0),
            _ => nothing,
        }
    }

    /// Narrows the compared register on one side of a branch.
    fn refine(&self, s: &mut State, cc: ConditionCode, taken: bool) {
        if let Fl::Cmp {
            a: _,
            b,
            w,
            reg: Some(r),
        } = &s.fl
        {
            if let Some(k) = b.as_const() {
                if modelled(cc) {
                    s.r[*r] = s.r[*r].filter(*w, taken, |x| holds(cc, x, k, *w));
                }
            }
        }
    }

    fn compare(&mut self, x: &Instruction, s: &mut State) {
        let w = self.op_width(x, 0);
        let same = x.op0_kind() == OpKind::Register
            && x.op1_kind() == OpKind::Register
            && x.op0_register() == x.op1_register();
        let a = self.read(x, 0, s);
        let mut b = self.read(x, 1, s);
        if x.mnemonic() == M::Test {
            if same {
                b = V::c(0);
            } else {
                let v = a.and(&b.trunc(w));
                s.fl = Fl::Res {
                    v,
                    w,
                    cf: (IMPOSSIBLE, 0),
                    logic: true,
                };
                return;
            }
        } else if same {
            s.fl = Fl::Unk;
            return;
        }
        let r0 = x.op0_register();
        let reg = (x.op0_kind() == OpKind::Register && !is_high8(r0))
            .then(|| gpr(r0))
            .flatten();
        s.fl = Fl::Cmp {
            a,
            b: b.trunc(w),
            w,
            reg,
        };
    }

    // ---- instructions ----

    fn step(&mut self, x: &Instruction, s: &mut State) {
        let w = if x.op_count() > 0 {
            self.op_width(x, 0)
        } else {
            64
        };
        match x.mnemonic() {
            M::Nop | M::Endbr64 | M::Endbr32 | M::Pause | M::Mfence | M::Lfence | M::Sfence => {}
            M::Mov | M::Movzx if self.scalar(x) => {
                let v = self.read(x, 1, s);
                self.write(x, 0, v, s);
            }
            M::Movsx | M::Movsxd => {
                let from = self.op_width(x, 1);
                let v = self.read(x, 1, s).sext(from, w);
                self.write(x, 0, v, s);
            }
            M::Lea => {
                let v = self.lea(x, s);
                self.set(s, x.op0_register(), v);
            }
            M::And if self.aligns_stack(x, s) => {
                self.drop_slots(s);
                s.r[RSP] = V::Frame {
                    base: x.ip(),
                    off: 0,
                };
                s.fl = Fl::Unk;
            }
            M::And | M::Or | M::Xor => {
                let same = x.op1_kind() == OpKind::Register
                    && x.op0_kind() == OpKind::Register
                    && x.op0_register() == x.op1_register();
                let a = self.read(x, 0, s);
                let b = self.read(x, 1, s).trunc(w);
                let v = match x.mnemonic() {
                    M::Xor if same => V::c(0),
                    _ if same => a.clone(),
                    M::And => self.logic(s, &a, &b, V::and),
                    M::Or => self.logic(s, &a, &b, V::or),
                    _ => self.logic(s, &a, &b, V::xor),
                };
                if !same {
                    self.turned(s, &[&a, &b], &v);
                }
                self.write(x, 0, v.clone(), s);
                s.fl = Fl::Res {
                    v,
                    w,
                    cf: (IMPOSSIBLE, 0),
                    logic: true,
                };
            }
            M::Not => {
                let a = self.read(x, 0, s);
                let v = a.not(w);
                self.turned(s, &[&a], &v);
                self.write(x, 0, v, s);
            }
            M::Test | M::Cmp => self.compare(x, s),
            M::Add | M::Sub | M::Inc | M::Dec => {
                let a = self.read(x, 0, s);
                let one = matches!(x.mnemonic(), M::Inc | M::Dec);
                let b = if one {
                    V::c(1)
                } else {
                    self.read(x, 1, s).trunc(w)
                };
                let adds = matches!(x.mnemonic(), M::Add | M::Inc);
                let same = !one
                    && x.op1_kind() == OpKind::Register
                    && x.op0_kind() == OpKind::Register
                    && x.op0_register() == x.op1_register();
                let v = if same && !adds {
                    V::c(0)
                } else if adds {
                    a.add(&b, w)
                } else {
                    a.sub(&b, w)
                };
                if v == UNK || v == V::unk(w) {
                    self.lose(s, &a);
                    self.lose(s, &b);
                } else if !same {
                    self.turned(s, &[&a, &b], &v);
                }
                self.write(x, 0, v.clone(), s);
                s.fl = match x.mnemonic() {
                    M::Sub if !same => Fl::Cmp { a, b, w, reg: None },
                    _ => Fl::Res {
                        v,
                        w,
                        cf: (0, 0),
                        logic: false,
                    },
                };
            }
            M::Neg => {
                let a = self.read(x, 0, s);
                let z = a.eq(0, w);
                let v = match a.alts() {
                    Some(l) => V::from_alts(
                        l.into_iter()
                            .map(|(c, f)| (c.wrapping_neg() & mask(w), f))
                            .collect(),
                    ),
                    None if a.shr(1, w) == V::c(0) => V::spread(a.bit(0), w),
                    None => V::unk(w),
                };
                self.turned(s, &[&a], &v);
                self.write(x, 0, v.clone(), s);
                s.fl = Fl::Res {
                    v,
                    w,
                    cf: (z.1, z.0),
                    logic: false,
                };
            }
            M::Shl | M::Sal | M::Shr | M::Sar => {
                let a = self.read(x, 0, s);
                let n = self
                    .read(x, 1, s)
                    .trunc(8)
                    .as_const()
                    .map(|c| c as u32 & if w == 64 { 63 } else { 31 });
                match n {
                    Some(0) => {}
                    Some(n) if n < w => {
                        let (v, out) = match x.mnemonic() {
                            M::Shr => (a.shr(n, w), a.bit(n - 1)),
                            M::Sar => (a.sar(n, w), a.bit(n - 1)),
                            _ => (a.shl(n, w), a.bit(w - n)),
                        };
                        self.turned(s, &[&a], &v);
                        self.write(x, 0, v.clone(), s);
                        s.fl = Fl::Res {
                            v,
                            w,
                            cf: out,
                            logic: false,
                        };
                    }
                    _ => {
                        self.lose(s, &a);
                        self.write(x, 0, V::unk(w), s);
                        s.fl = Fl::Unk;
                    }
                }
            }
            M::Shld | M::Shrd => {
                let a = self.read(x, 0, s);
                let b = self.read(x, 1, s);
                let n = self
                    .read(x, 2, s)
                    .trunc(8)
                    .as_const()
                    .map(|c| c as u32 & if w == 64 { 63 } else { 31 });
                let v = match n {
                    Some(0) => return,
                    Some(n) if n < w => {
                        if x.mnemonic() == M::Shrd {
                            a.shr(n, w).or(&b.shl(w - n, w))
                        } else {
                            a.shl(n, w).or(&b.shr(w - n, w))
                        }
                    }
                    _ => V::unk(w),
                };
                self.turned(s, &[&a, &b], &v);
                self.write(x, 0, v, s);
                s.fl = Fl::Unk;
            }
            M::Bt | M::Bts | M::Btr | M::Btc
                if x.op0_kind() == OpKind::Register || x.op1_kind() != OpKind::Register =>
            {
                let a = self.read(x, 0, s);
                let k = self.read(x, 1, s).as_const().map(|c| c as u32 & (w - 1));
                let bit = k.map(|k| 1u64 << k);
                s.fl = Fl::Carry(k.map_or((0, 0), |k| a.bit(k)));
                if x.mnemonic() != M::Bt {
                    let v = match (x.mnemonic(), bit) {
                        (_, None) => V::unk(w),
                        (M::Bts, Some(b)) => a.or(&V::c(b)),
                        (M::Btr, Some(b)) => a.and(&V::c(!b)),
                        (_, Some(b)) => a.xor(&V::c(b)),
                    };
                    self.turned(s, &[&a], &v);
                    self.write(x, 0, v, s);
                }
            }
            M::Sbb
                if x.op1_kind() == OpKind::Register
                    && x.op0_kind() == OpKind::Register
                    && x.op0_register() == x.op1_register() =>
            {
                let cf = self.condition(s, ConditionCode::b);
                let v = V::spread(cf, w);
                self.write(x, 0, v.clone(), s);
                s.fl = Fl::Res {
                    v,
                    w,
                    cf,
                    logic: false,
                };
            }
            M::Push => {
                let v = self.read(x, 0, s);
                if let V::Frame { base, off } = s.r[RSP] {
                    let off = off.wrapping_sub(8);
                    s.r[RSP] = V::Frame { base, off };
                    self.store(Addr::Frame(base, off), 8, &v, s);
                } else {
                    self.lose(s, &v);
                }
            }
            M::Pop if x.op0_kind() == OpKind::Register && width(x.op0_register()) == 64 => {
                if let V::Frame { base, off } = s.r[RSP] {
                    let v = self.load(Addr::Frame(base, off), 8, s);
                    s.r[RSP] = V::Frame {
                        base,
                        off: off.wrapping_add(8),
                    };
                    self.set(s, x.op0_register(), v);
                } else {
                    self.set(s, x.op0_register(), UNK);
                }
            }
            M::Leave => {
                s.r[RSP] = s.r[RBP].clone();
                if let V::Frame { base, off } = s.r[RSP] {
                    s.r[RBP] = self.load(Addr::Frame(base, off), 8, s);
                    s.r[RSP] = V::Frame {
                        base,
                        off: off.wrapping_add(8),
                    };
                } else {
                    s.r[RBP] = UNK;
                    s.r[RSP] = UNK;
                }
            }
            M::Xchg => {
                let a = self.read(x, 0, s);
                let b = self.read(x, 1, s);
                self.write(x, 0, b, s);
                self.write(x, 1, a, s);
            }
            M::Cmpxchg => {
                let old = self.read(x, 0, s);
                let new = self.read(x, 1, s);
                let acc = match w {
                    64 => Register::RAX,
                    32 => Register::EAX,
                    16 => Register::AX,
                    _ => Register::AL,
                };
                // The cell keeps its value or gets the new one.
                if x.op0_kind() == OpKind::Memory {
                    let a = self.address(x, s);
                    self.store(a, w / 8, &new, s);
                } else {
                    self.lose(s, &new);
                    self.write(x, 0, V::unk(w), s);
                }
                let mut l = Loss::default();
                let v = self.reg(s, acc).join(0, &old, 0, &mut l);
                self.lost(l);
                self.set(s, acc, v);
                s.fl = Fl::Unk;
            }
            M::Cdqe => s.r[RAX] = s.r[RAX].sext(32, 64),
            M::Cwde => {
                let v = s.r[RAX].sext(16, 32);
                self.set(s, Register::EAX, v);
            }
            M::Cpuid => self.cpuid(s),
            M::Xgetbv => {
                let known = s.r[RCX].trunc(32).as_const();
                if known.is_none() {
                    self.needs_caller = true;
                }
                let mut b = V::unk(32).bits();
                if known == Some(0) {
                    for (i, x) in b.iter_mut().enumerate().take(32) {
                        x.0 = cpu::xcr0_bit(i as u32);
                    }
                }
                self.set(s, Register::RAX, V::from_bits(&b));
                self.set(s, Register::RDX, V::unk(32));
            }
            // setcc
            _ if x.condition_code() != ConditionCode::None && x.op_count() == 1 => {
                let (t, f) = self.condition(s, x.condition_code());
                self.write(x, 0, V::flag(t, f), s);
            }
            // cmovcc
            _ if x.condition_code() != ConditionCode::None && x.op_count() == 2 => {
                let (t, f) = self.condition(s, x.condition_code());
                let old = self.read(x, 0, s);
                let new = self.read(x, 1, s);
                let mut l = Loss::default();
                let v = if t == IMPOSSIBLE {
                    old
                } else if f == IMPOSSIBLE {
                    new
                } else {
                    old.join(f, &new, t, &mut l)
                };
                s.leaked |= l.frame;
                self.lost(l);
                self.set(s, x.op0_register(), v);
            }
            _ if self.vector(x, s) => {}
            _ => self.other(x, s),
        }
    }

    fn scalar(&self, x: &Instruction) -> bool {
        // Not segment, control or debug registers.
        (0..2).all(|i| x.op_kind(i) != OpKind::Register || x.op_register(i).is_gpr())
    }

    fn logic(&mut self, s: &mut State, a: &V, b: &V, f: impl Fn(&V, &V) -> V) -> V {
        let r = f(a, b);
        if a.alts().is_none() || b.alts().is_none() {
            self.lose(s, a);
            self.lose(s, b);
        }
        r
    }

    fn aligns_stack(&self, x: &Instruction, s: &State) -> bool {
        x.op0_kind() == OpKind::Register
            && x.op0_register() == Register::RSP
            && x.op1_kind() != OpKind::Register
            && x.op1_kind() != OpKind::Memory
            && matches!(s.r[RSP], V::Frame { .. })
    }

    fn lea(&mut self, x: &Instruction, s: &mut State) -> V {
        if x.is_ip_rel_memory_operand() {
            if self.world.no_pointer(x.ip()) {
                return V::unk(width(x.op0_register()));
            }
            return V::c(x.ip_rel_memory_address());
        }
        let part = |r: Register, n: u32| -> V {
            if r == Register::None {
                V::c(0)
            } else {
                let v = self.reg(s, r);
                if n == 1 {
                    v
                } else {
                    v.shl(n.trailing_zeros(), 64)
                }
            }
        };
        let b = part(x.memory_base(), 1);
        let i = part(x.memory_index(), x.memory_index_scale());
        let d = V::c(x.memory_displacement64());
        let w = width(x.op0_register());
        let v = b.add(&i, 64).add(&d, 64).trunc(w);
        if v == UNK || v == V::unk(w) {
            let raw = [
                self.reg(s, x.memory_base()),
                self.reg(s, x.memory_index()),
                d,
            ];
            for r in raw {
                self.lose(s, &r);
            }
        } else if x.memory_index() != Register::None || x.memory_displacement64() != 0 {
            let (b, i) = (self.reg(s, x.memory_base()), self.reg(s, x.memory_index()));
            self.turned(s, &[&b, &i, &d], &v);
        }
        v
    }

    fn cpuid(&mut self, s: &mut State) {
        let leaf = s.r[RAX].trunc(32).as_const().map(|c| c as u32);
        let sub = s.r[RCX].trunc(32).as_const().map(|c| c as u32);
        if leaf.is_none() || (sub.is_none() && matches!(leaf, Some(7 | 0xd))) {
            self.needs_caller = true;
        }
        for (r, i) in [
            (Reg::Eax, RAX),
            (Reg::Ebx, RBX),
            (Reg::Ecx, RCX),
            (Reg::Edx, RDX),
        ] {
            let mut b = V::unk(32).bits();
            if let Some(l) = leaf {
                for (k, x) in b.iter_mut().enumerate().take(32) {
                    x.0 = cpu::cpuid_bit(l, sub, r, k as u32);
                }
            }
            if let Fl::Cmp { reg, .. } = &mut s.fl {
                if *reg == Some(i) {
                    *reg = None;
                }
            }
            s.r[i] = V::from_bits(&b);
        }
    }

    /// The few SSE instructions compilers use to move and mask feature bits
    /// (Rust's std_detect). False when not modelled.
    fn vector(&mut self, x: &Instruction, s: &mut State) -> bool {
        let m = x.mnemonic();
        let full = matches!(
            m,
            M::Movdqa | M::Movaps | M::Movapd | M::Movdqu | M::Movups | M::Movupd
        );
        let logic = matches!(
            m,
            M::Pand | M::Por | M::Pxor | M::Pandn | M::Andps | M::Orps | M::Xorps | M::Andnps
        );
        if !(full || logic || matches!(m, M::Movd | M::Movq | M::Pshufd | M::Punpcklqdq)) {
            return false;
        }
        for i in 0..x.op_count().min(2) {
            if x.op_kind(i) == OpKind::Register {
                let r = x.op_register(i);
                if xmm(r).is_none() && gpr(r).is_none() {
                    return false;
                }
            }
        }
        let low_only = matches!(m, M::Movd | M::Movq);
        let src: [V; 2] = if low_only {
            [self.read(x, 1, s), V::c(0)]
        } else if x.op1_kind() == OpKind::Memory {
            let off = |a: &Addr| match a {
                Addr::Abs(v) => Some(Addr::Abs(v.iter().map(|c| c.wrapping_add(8)).collect())),
                Addr::Frame(b, o) => Some(Addr::Frame(*b, o.wrapping_add(8))),
                _ => None,
            };
            let a = self.address(x, s);
            match off(&a) {
                Some(hi) => [self.load(a, 8, s), self.load(hi, 8, s)],
                None => {
                    self.touch_pointers(&a, s);
                    [UNK, UNK]
                }
            }
        } else {
            match xmm(x.op1_register()) {
                Some(i) => s.x[i].clone(),
                None => return false,
            }
        };
        if x.op0_kind() == OpKind::Memory {
            let a = self.address(x, s);
            if low_only {
                self.store(a, x.memory_size().size() as u32, &src[0], s);
                return true;
            }
            match a {
                Addr::Abs(v) => {
                    self.store(Addr::Abs(v.clone()), 8, &src[0], s);
                    let high = v.iter().map(|c| c.wrapping_add(8)).collect();
                    self.store(Addr::Abs(high), 8, &src[1], s);
                }
                Addr::Frame(b, o) => {
                    self.store(Addr::Frame(b, o), 8, &src[0], s);
                    self.store(Addr::Frame(b, o.wrapping_add(8)), 8, &src[1], s);
                }
                a => {
                    self.store(a, 16, &src[0], s);
                    self.lose(s, &src[1]);
                }
            }
            return true;
        }
        let d = x.op0_register();
        if gpr(d).is_some() {
            self.set(s, d, src[0].clone());
            return true;
        }
        let Some(d) = xmm(d) else {
            return false;
        };
        let old = s.x[d].clone();
        s.x[d] = match m {
            M::Movd => [src[0].trunc(32), V::c(0)],
            M::Pshufd => {
                let imm = x.immediate(2) as u32;
                let lane = |k: u32| {
                    let n = imm >> (2 * k) & 3;
                    src[n as usize / 2].extract((n % 2) * 32, 32)
                };
                [
                    lane(0).or(&lane(1).shl(32, 64)),
                    lane(2).or(&lane(3).shl(32, 64)),
                ]
            }
            M::Punpcklqdq => [old[0].clone(), src[0].clone()],
            M::Pand | M::Andps => [old[0].and(&src[0]), old[1].and(&src[1])],
            M::Por | M::Orps => [old[0].or(&src[0]), old[1].or(&src[1])],
            M::Pandn | M::Andnps => [old[0].not(64).and(&src[0]), old[1].not(64).and(&src[1])],
            M::Pxor | M::Xorps
                if x.op1_kind() == OpKind::Register && x.op0_register() == x.op1_register() =>
            {
                [V::c(0), V::c(0)]
            }
            M::Pxor | M::Xorps => [old[0].xor(&src[0]), old[1].xor(&src[1])],
            _ => src,
        };
        if logic {
            for v in old {
                self.lose(s, &v);
            }
        }
        true
    }

    /// Any other instruction: what it writes becomes unknown, what it reads
    /// is out of sight.
    fn other(&mut self, x: &Instruction, s: &mut State) {
        let info = self.factory.info(x).clone();
        let string = x.is_string_instruction();
        let leaked = s.leaked;
        let operand = |r: Register| {
            (0..x.op_count())
                .any(|i| x.op_kind(i) == OpKind::Register && x.op_register(i).full_register() == r)
        };
        let reads = |a: OpAccess| {
            !matches!(
                a,
                OpAccess::None | OpAccess::Write | OpAccess::CondWrite | OpAccess::NoMemAccess
            )
        };
        let writes = |a: OpAccess| {
            matches!(
                a,
                OpAccess::Write
                    | OpAccess::CondWrite
                    | OpAccess::ReadWrite
                    | OpAccess::ReadCondWrite
            )
        };
        let address = [
            x.memory_base().full_register(),
            x.memory_index().full_register(),
        ];
        for u in info.used_registers() {
            let full = u.register().full_register();
            if !reads(u.access()) {
                continue;
            }
            if let Some(i) = gpr(full) {
                let only_address = !string && address.contains(&full) && !operand(full);
                if i != RSP && !only_address {
                    let v = s.r[i].clone();
                    self.lose(s, &v);
                }
            } else if full.is_vector_register() && full.number() < 16 {
                for v in s.x[full.number()].clone() {
                    self.lose(s, &v);
                }
            }
        }
        if matches!(x.mnemonic(), M::Syscall | M::Sysenter | M::Int) {
            self.opaque(s, None);
            return;
        }
        if string {
            // rdi and rsi escaped above; with a frame address the slots go.
            if s.leaked {
                self.drop_slots(s);
            }
            s.leaked = leaked;
        } else if x.op_count() > 0 {
            let w = info.used_memory().iter().any(|m| writes(m.access()));
            let r = info.used_memory().iter().any(|m| reads(m.access()));
            if (0..x.op_count()).any(|i| x.op_kind(i) == OpKind::Memory) {
                let size = x.memory_size().size() as u32;
                if r {
                    let a = self.address(x, s);
                    let v = self.load(a, size, s);
                    self.lose(s, &v);
                }
                if w {
                    let a = self.address(x, s);
                    let v = if size > 0 && size <= 8 {
                        V::unk(size * 8)
                    } else {
                        UNK
                    };
                    match a {
                        Addr::Frame(b, o) if size > 8 => {
                            for k in 0..size.div_ceil(8) as i64 {
                                self.store(Addr::Frame(b, o.wrapping_add(8 * k)), 8, &UNK, s);
                            }
                        }
                        Addr::Abs(l) if size > 8 => {
                            for k in 0..size.div_ceil(8) as u64 {
                                let l = l.iter().map(|c| c.wrapping_add(8 * k)).collect();
                                self.store(Addr::Abs(l), 8, &UNK, s);
                            }
                        }
                        a => self.store(a, size, &v, s),
                    }
                }
            }
        }
        for u in info.used_registers() {
            if !writes(u.access()) {
                continue;
            }
            let r = u.register();
            if let Some(i) = gpr(r) {
                if i == RSP {
                    s.r[RSP] = UNK;
                } else {
                    let w = width(r);
                    self.set(s, r, if w >= 32 { V::unk(w) } else { UNK });
                }
            } else if r.is_vector_register() && r.number() < 16 {
                s.x[r.number()] = [UNK, UNK];
            }
        }
        if x.rflags_modified() != 0 {
            s.fl = Fl::Unk;
        }
    }
}

/// Storing `v` where `p` is proven records something about the CPU.
fn says(v: &V, p: Facts) -> bool {
    let constant = match v {
        V::Known { o, .. } => *o != 0 || v.as_const().is_some(),
        _ => v.alts().is_some(),
    };
    v.informative() || constant && cpu::features(p) != 0
}

/// Conditions `holds` decides (not overflow and parity).
fn modelled(cc: ConditionCode) -> bool {
    use ConditionCode as Cc;
    !matches!(cc, Cc::None | Cc::o | Cc::no | Cc::p | Cc::np)
}

/// Whether `a cc b` holds on `w` bits, for the modelled conditions.
fn holds(cc: ConditionCode, a: u64, b: u64, w: u32) -> bool {
    use ConditionCode as Cc;
    let (a, b) = (a & mask(w), b & mask(w));
    let sh = 64 - w;
    let (x, y) = ((a << sh) as i64 >> sh, (b << sh) as i64 >> sh);
    let diff = a.wrapping_sub(b) & mask(w);
    match cc {
        Cc::e => a == b,
        Cc::ne => a != b,
        Cc::b => a < b,
        Cc::ae => a >= b,
        Cc::be => a <= b,
        Cc::a => a > b,
        Cc::l => x < y,
        Cc::ge => x >= y,
        Cc::le => x <= y,
        Cc::g => x > y,
        Cc::s => diff >> (w - 1) & 1 == 1,
        Cc::ns => diff >> (w - 1) & 1 == 0,
        _ => false,
    }
}

/// A call to code of the same unit that is not a function's start.
fn own_call(u: &Unit, starts: &[(u64, State)], x: &Instruction) -> bool {
    let t = x.near_branch_target();
    u.contains(t) && !u.starts.contains(&t) && !starts.iter().any(|s| s.0 == t)
}

/// Direct branch targets and fallthroughs inside the unit.
fn static_targets(u: &Unit) -> BTreeSet<u64> {
    let mut t = BTreeSet::new();
    for x in &u.code {
        match x.flow_control() {
            FlowControl::ConditionalBranch => {
                t.insert(x.near_branch_target());
                t.insert(x.next_ip());
            }
            FlowControl::UnconditionalBranch => {
                t.insert(x.near_branch_target());
            }
            // Code of its own that it calls.
            FlowControl::Call => {
                t.insert(x.near_branch_target());
            }
            _ if x.mnemonic() == M::Xbegin => {
                t.insert(x.near_branch_target());
            }
            _ => {}
        }
    }
    t
}

/// Block starts known without running the code: entries, branch targets and
/// whatever follows a jump or return.
fn static_leaders(u: &Unit) -> BTreeSet<u64> {
    let mut l: BTreeSet<u64> = static_targets(u);
    for x in &u.code {
        if matches!(
            x.flow_control(),
            FlowControl::UnconditionalBranch
                | FlowControl::IndirectBranch
                | FlowControl::Return
                | FlowControl::Exception
        ) {
            l.insert(x.next_ip());
        }
    }
    l.extend(u.starts.iter().chain(&u.pads));
    l.retain(|a| u.index(*a).is_some());
    l
}

/// Registers (bit per number) that may be read before they are written,
/// at each block start. A dead register's value must not count as used.
fn live_in(
    u: &Unit,
    leaders: &BTreeSet<u64>,
    one_result: bool,
    takes: &dyn Fn(u64) -> u16,
) -> BTreeMap<u64, u16> {
    // Per block: (read before written, written), successors.
    struct B {
        uses: u16,
        defs: u16,
        next: Vec<u64>,
        open: bool,
    }
    let mut blocks: BTreeMap<u64, B> = BTreeMap::new();
    let mut at = None;
    let mut factory = InstructionInfoFactory::new();
    for (i, x) in u.code.iter().enumerate() {
        if leaders.contains(&x.ip()) || at.is_none() {
            at = Some(x.ip());
            blocks.insert(
                x.ip(),
                B {
                    uses: 0,
                    defs: 0,
                    next: Vec::new(),
                    open: false,
                },
            );
        }
        let b = blocks
            .get_mut(&at.expect("set above"))
            .expect("inserted above");
        let flow = x.flow_control();
        let mut uses = 0u16;
        let mut defs = 0u16;
        for r in factory.info(x).used_registers() {
            let Some(n) = gpr(r.register()) else { continue };
            match r.access() {
                OpAccess::Write if width(r.register()) >= 32 => defs |= 1 << n,
                // Undefined for a zero input, so never meant to be read.
                _ if matches!(x.mnemonic(), M::Bsf | M::Bsr)
                    && gpr(x.op0_register()) == Some(n)
                    && (x.op1_kind() != OpKind::Register || gpr(x.op1_register()) != Some(n))
                    && ![x.memory_base(), x.memory_index()]
                        .iter()
                        .any(|m| gpr(*m) == Some(n)) =>
                {
                    defs |= 1 << n
                }
                _ => uses |= 1 << n,
            }
        }
        if flow == FlowControl::Return {
            uses |= CALL_KEEPS
                .iter()
                .fold(
                    1 << RAX | u16::from(!one_result) << RDX,
                    |m, r| m | 1 << r,
                );
        }
        if matches!(flow, FlowControl::Call | FlowControl::IndirectCall) {
            uses |= CALL_READS.iter().fold(1 << RAX, |m, r| m | 1 << r);
        }
        if flow == FlowControl::Call {
            uses |= takes(x.near_branch_target());
        }
        b.uses |= uses & !b.defs;
        b.defs |= defs & !uses;
        match flow {
            FlowControl::IndirectBranch => b.open = true,
            FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch => {
                b.next.push(x.near_branch_target());
                b.open |= !u.contains(x.near_branch_target());
            }
            FlowControl::Call if u.contains(x.near_branch_target()) => {
                b.next.push(x.near_branch_target())
            }
            _ if x.mnemonic() == M::Xbegin => b.next.push(x.near_branch_target()),
            _ => {}
        }
        let falls = !matches!(
            flow,
            FlowControl::Return
                | FlowControl::IndirectBranch
                | FlowControl::UnconditionalBranch
                | FlowControl::Exception
        );
        if falls {
            match u.code.get(i + 1) {
                Some(y) if y.ip() == x.next_ip() => {
                    if leaders.contains(&y.ip()) {
                        b.next.push(y.ip());
                    }
                }
                _ => b.open = true,
            }
        }
    }
    let mut live: BTreeMap<u64, u16> = blocks.iter().map(|(a, b)| (*a, b.uses)).collect();
    loop {
        let mut changed = false;
        for (a, b) in blocks.iter().rev() {
            let out = if b.open {
                !0
            } else {
                b.next
                    .iter()
                    .fold(0, |m, t| m | live.get(t).copied().unwrap_or(!0))
            };
            let n = b.uses | (out & !b.defs);
            if live[a] != n {
                live.insert(*a, n);
                changed = true;
            }
        }
        if !changed {
            return live;
        }
    }
}

/// Registers the function at `start` may read before it writes them.
pub fn reads_at(u: &Unit, start: u64) -> u16 {
    live_in(u, &static_leaders(u), false, &|_| 0)
        .get(&start)
        .copied()
        .unwrap_or(!0)
}

/// The registers in which a callee finds something by convention.
pub fn conventional() -> u16 {
    CALL_READS.iter().fold(1 << RSP, |m, r| m | 1 << r)
}

/// Registers besides the convention's arguments that the code at `start` uses
/// before it writes them, but not only to save them: pushed, or stored in the
/// frame, except where the next instruction returns there. `of`: the same for
/// the functions it calls and jumps to.
pub fn takes_at(u: &Unit, start: u64, of: &dyn Fn(u64) -> u16) -> u16 {
    let mut factory = InstructionInfoFactory::new();
    let steps: Vec<(u16, u16, [Option<usize>; 2])> = u
        .code
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let flow = x.flow_control();
            let next = u.code.get(i + 1).filter(|y| y.ip() == x.next_ip());
            let frame = |r: Register| matches!(r.full_register(), Register::RSP | Register::RBP);
            let save = match x.mnemonic() {
                M::Push => x.op0_kind() == OpKind::Register,
                M::Mov => x.op0_kind() == OpKind::Memory && frame(x.memory_base()),
                _ => false,
            } && next.is_none_or(|y| y.flow_control() != FlowControl::Return);
            let same = x.op_count() == 2
                && x.op0_kind() == OpKind::Register
                && x.op1_kind() == OpKind::Register
                && x.op0_register() == x.op1_register()
                && matches!(x.mnemonic(), M::Xor | M::Sub | M::Sbb);
            let (mut uses, mut defs) = (0u16, 0u16);
            for r in factory.info(x).used_registers() {
                let Some(n) = gpr(r.register()) else { continue };
                match r.access() {
                    OpAccess::Write if width(r.register()) >= 32 => defs |= 1 << n,
                    _ if same => defs |= 1 << n,
                    // A new low part of a register uses nothing of the old one.
                    OpAccess::Write | OpAccess::CondWrite | OpAccess::None => {}
                    _ if save => {}
                    _ => uses |= 1 << n,
                }
            }
            let t = x.near_branch_target();
            let (mut to, mut on) = (None, next.map(|_| i + 1));
            match flow {
                FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch | FlowControl::Call => {
                    match u.index(t).filter(|_| u.contains(t)) {
                        Some(k) => to = Some(k),
                        None => uses |= of(t),
                    }
                    if flow == FlowControl::UnconditionalBranch {
                        on = None;
                    }
                }
                FlowControl::Return | FlowControl::IndirectBranch | FlowControl::Exception => on = None,
                _ => {}
            }
            (uses, defs & !uses, [to, on])
        })
        .collect();
    let mut live = vec![0u16; steps.len()];
    loop {
        let mut changed = false;
        for (i, (uses, defs, next)) in steps.iter().enumerate().rev() {
            let out = next.iter().flatten().fold(0, |m, k| m | live[*k]);
            let n = uses | out & !defs;
            changed |= n != live[i];
            live[i] = n;
        }
        if !changed {
            break;
        }
    }
    u.index(start).map_or(0, |i| live[i]) & !conventional()
}

/// Registers (general, vector) that the unit's own code writes.
pub fn written(u: &Unit) -> (u16, u16) {
    let mut factory = InstructionInfoFactory::new();
    let (mut general, mut vector) = (0u16, 0u16);
    for x in &u.code {
        for r in factory.info(x).used_registers() {
            if matches!(r.access(), OpAccess::None | OpAccess::Read | OpAccess::CondRead | OpAccess::NoMemAccess) {
                continue;
            }
            let r = r.register();
            if let Some(n) = gpr(r) {
                general |= 1 << n;
            } else if r.is_vector_register() && r.number() < 16 {
                vector |= 1 << r.number();
            }
        }
        if matches!(x.mnemonic(), M::Vzeroall | M::Vzeroupper | M::Fxrstor | M::Fxrstor64 | M::Xrstor | M::Xrstor64 | M::Xrstors | M::Xrstors64) {
            vector = !0;
        }
    }
    (general, vector)
}

/// The function reads, or takes off the stack, the address that it returns to,
/// as every function does that can return there again later.
pub fn reads_return_address(u: &Unit, start: u64) -> bool {
    let Some(i) = u.index(start) else {
        return false;
    };
    // How far the stack pointer is below its place at the entry.
    let mut depth = 0i64;
    let mut factory = InstructionInfoFactory::new();
    for x in u.code[i..].iter().take(64) {
        if !matches!(x.flow_control(), FlowControl::Next | FlowControl::ConditionalBranch) {
            break;
        }
        let stack = x.memory_base() == Register::RSP && x.memory_index() == Register::None;
        let reads = x.mnemonic() != M::Lea
            && factory
                .info(x)
                .used_memory()
                .iter()
                .any(|m| matches!(m.access(), OpAccess::Read | OpAccess::CondRead | OpAccess::ReadWrite | OpAccess::ReadCondWrite));
        if stack && reads && x.memory_displacement64() as i64 == depth {
            return true;
        }
        let number = |x: &Instruction| {
            (x.op0_kind() == OpKind::Register
                && x.op0_register() == Register::RSP
                && !matches!(x.op1_kind(), OpKind::Register | OpKind::Memory))
            .then(|| x.immediate(1) as i64)
        };
        match x.mnemonic() {
            M::Push => depth = depth.wrapping_add(8),
            M::Pop if depth == 0 => return true,
            M::Pop => depth = depth.wrapping_sub(8),
            M::Sub => depth = depth.wrapping_add(number(x).unwrap_or(0)),
            M::Add => depth = depth.wrapping_sub(number(x).unwrap_or(0)),
            _ => {}
        }
    }
    false
}

/// The function takes room on the stack and never gives it back.
pub fn keeps_its_frame(code: &[Instruction]) -> bool {
    let stack = |x: &Instruction| x.op0_kind() == OpKind::Register && x.op0_register() == Register::RSP;
    let takes = |x: &Instruction| x.mnemonic() == M::Push || x.mnemonic() == M::Sub && stack(x);
    let gives = |x: &Instruction| {
        matches!(x.mnemonic(), M::Pop | M::Leave) || matches!(x.mnemonic(), M::Add | M::Lea | M::Mov) && stack(x)
    };
    code.iter().any(takes) && !code.iter().any(gives)
}

/// Callee-saved registers a function writes and never stores first.
pub fn unsaved(u: &Unit) -> u16 {
    let keeps = CALL_KEEPS.iter().fold(0u16, |m, r| m | 1 << r);
    let mut factory = InstructionInfoFactory::new();
    let (mut written, mut saved) = (0u16, 0u16);
    for x in &u.code {
        let stores =
            x.mnemonic() == M::Push || x.mnemonic() == M::Mov && x.op0_kind() == OpKind::Memory;
        if stores {
            let r = x.op_register(x.op_count() - 1);
            let r = if x.mnemonic() == M::Push {
                x.op0_register()
            } else {
                r
            };
            if let Some(n) = gpr(r) {
                saved |= 1 << n;
            }
        }
        if x.mnemonic() == M::Enter {
            saved |= 1 << RBP;
        }
        if matches!(x.mnemonic(), M::Cpuid | M::Xchg) {
            // Compiler output saves rbx around cpuid in another register.
            continue;
        }
        for r in factory.info(x).used_registers() {
            let writes = !matches!(
                r.access(),
                OpAccess::None | OpAccess::Read | OpAccess::CondRead | OpAccess::NoMemAccess
            );
            if let (Some(n), true) = (gpr(r.register()), writes) {
                written |= 1 << n;
            }
        }
    }
    written & keeps & !saved
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::{Decoder, DecoderOptions};

    struct Nothing;
    impl World for Nothing {
        fn region(&self, _: u64) -> Region {
            Region::No
        }
        fn resolver(&self, _: &Unit) -> bool {
            false
        }
        fn constant(&self, _: u64, size: u32) -> V {
            V::unk(size * 8)
        }
        fn callee(&self, _: u64) -> Option<Rc<Unit>> {
            None
        }
        fn reads(&self, _: u64) -> u16 {
            !0
        }
        fn breaks(&self, _: u64) -> u16 {
            0
        }
        fn takes(&self, _: u64) -> u16 {
            0
        }
        fn for_others(&self, _: u64) -> bool {
            false
        }
        fn named(&self, _: u64) -> bool {
            true
        }
        fn derive(&self, _: u64) {}
        fn changes(&self, _: u64) -> (u16, u16) {
            (!0, !0)
        }
        fn twice(&self, _: u64) -> bool {
            false
        }
        fn no_pointer(&self, _: u64) -> bool {
            false
        }
        fn referenced(&self, _: u64) -> bool {
            false
        }
        fn noreturn(&self, _: u64) -> bool {
            false
        }
    }

    /// Entries a damaged file can name: a function without bytes, a landing
    /// pad inside an instruction.
    #[test]
    fn an_entry_that_is_no_instruction_fails_the_function() {
        // mov eax, 1; ret
        let bytes = [0xb8, 1, 0, 0, 0, 0xc3];
        let code: Vec<Instruction> = Decoder::with_ip(64, &bytes, 0x10, DecoderOptions::NONE)
            .iter()
            .collect();
        let unit = |code: Vec<Instruction>, pads: Vec<u64>| Unit {
            ranges: vec![(0x10, 0x16)],
            code,
            starts: vec![0x10],
            pads,
        };
        for (u, fails) in [
            (unit(code.clone(), Vec::new()), false),
            (unit(code, vec![0x12]), true),
            (unit(Vec::new(), Vec::new()), true),
        ] {
            let (mem, mut events, mut memo) = Default::default();
            let o = Flow::new(&Nothing, &mem, &mut events, &mut memo).unit(&u);
            assert_eq!(o.fail.is_some(), fails);
        }
    }

    /// Frame offsets and addresses are whatever the code computes: stores at
    /// the ends of the number range must wrap, not panic.
    #[test]
    fn offsets_at_the_ends_of_the_range_do_not_overflow() {
        for base in [0x7fff_ffff_ffff_fff8u64, 0x8000_0000_0000_0000, !7] {
            for from_stack in [true, false] {
                let mut bytes = vec![0x48, 0xb8];
                bytes.extend(base.to_le_bytes()); // mov rax, base
                if from_stack {
                    bytes.extend([0x48, 0x01, 0xe0]); // add rax, rsp
                }
                bytes.extend([0x0f, 0x11, 0x00]); // movups [rax], xmm0
                bytes.extend([0x0f, 0x10, 0x00]); // movups xmm0, [rax]
                bytes.extend([0x0f, 0xae, 0x00]); // fxsave [rax]
                bytes.extend([0x48, 0x89, 0xc4]); // mov rsp, rax
                bytes.extend([0x50, 0x58, 0x58, 0xc9, 0xc3]); // push, pop, pop, leave, ret
                let code: Vec<Instruction> =
                    Decoder::with_ip(64, &bytes, 0x10, DecoderOptions::NONE)
                        .iter()
                        .collect();
                let u = Unit {
                    ranges: vec![(0x10, 0x10 + bytes.len() as u64)],
                    code,
                    starts: vec![0x10],
                    pads: Vec::new(),
                };
                let (mem, mut events, mut memo) = Default::default();
                Flow::new(&Nothing, &mem, &mut events, &mut memo).unit(&u);
            }
        }
    }
}
