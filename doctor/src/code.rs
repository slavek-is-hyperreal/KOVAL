//! Which bytes of an x86 ELF file the processor can execute, what could not
//! be read, the known functions, and the one instruction sweep that the
//! server's scan and the doctor share (so both count the same instructions).
//!
//! The program headers are what the loader follows; the section headers are
//! only a description of the file. Where the two disagree, or a part is
//! missing, the file is listed as not fully analysed (`problems`) and no
//! instruction of it is proven guarded.

use crate::elf::{self, Elf, PF_X, PT_LOAD};
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind};
use std::collections::{BTreeMap, BTreeSet};

/// More loadable segments or sections than any linker writes; more would
/// make the checks below slow.
const MAX_LOADS: usize = 512;
const MAX_SECTIONS: usize = 100_000;

/// Executable bytes: `size` bytes at file offset `off`, mapped at `addr`.
/// A relocatable file has no addresses: `addr` is the file offset there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub addr: u64,
    pub off: usize,
    pub size: usize,
}

impl Range {
    pub fn bounds(&self) -> (u64, u64) {
        (self.addr, self.addr.saturating_add(self.size as u64))
    }
}

#[derive(Debug, Clone, Default)]
pub struct CodeView {
    /// Sorted by address, not overlapping.
    pub ranges: Vec<Range>,
    /// Why the file is not fully analysed; empty when it is.
    pub problems: Vec<String>,
    /// An object file: branches are not relocated, nothing can be proven.
    pub relocatable: bool,
    /// Address ranges of the executable segments.
    exec: Vec<(u64, u64)>,
}

impl CodeView {
    fn problem(&mut self, what: String) {
        if self.problems.len() < 16 && !self.problems.contains(&what) {
            self.problems.push(what);
        }
    }

    /// The target of a direct branch or call that the processor can execute
    /// but that is in no range: code that was not decoded.
    pub fn stray(&self, x: &Instruction) -> Option<u64> {
        let a = near(x).then(|| x.near_branch_target())?;
        (self.exec.iter().any(|(s, e)| a >= *s && a < *e) && !self.contains(a)).then_some(a)
    }

    pub fn contains(&self, a: u64) -> bool {
        let i = self.ranges.partition_point(|r| r.addr <= a);
        i > 0 && a < self.ranges[i - 1].bounds().1
    }
}

/// Zero bytes, `int3` and `nop`s: what linkers pad with.
fn filler(d: &[u8]) -> bool {
    let start = d.iter().position(|c| *c != 0).unwrap_or(d.len());
    let end = d.iter().rposition(|c| *c != 0).map_or(start, |e| e + 1);
    Decoder::new(64, &d[start..end], DecoderOptions::NONE)
        .iter()
        .all(|x| {
            matches!(
                x.mnemonic(),
                iced_x86::Mnemonic::Nop | iced_x86::Mnemonic::Int3
            )
        })
}

/// Whether the program headers load the whole section where its header says.
/// A section that is not loaded so neither stands for the bytes there nor
/// covers them.
fn loaded_as_said(loads: &[elf::Segment], s: &elf::Section) -> bool {
    loads.iter().any(|p| {
        s.addr >= p.vaddr
            && s.addr - p.vaddr < p.filesz
            && s.size as u64 <= p.filesz - (s.addr - p.vaddr)
            && p.off.checked_add(s.addr - p.vaddr) == Some(s.off as u64)
    })
}

/// The executable bytes of a parsed file.
pub fn view(e: &Elf, b: &[u8]) -> CodeView {
    let mut v = CodeView {
        problems: e.problems.clone(),
        relocatable: e.etype == elf::ET_REL,
        ..Default::default()
    };
    let len = b.len() as u64;
    let mut loads: Vec<_> = e
        .segments
        .iter()
        .filter(|s| s.typ == PT_LOAD && !v.relocatable)
        .copied()
        .collect();
    if !v.relocatable && loads.is_empty() {
        v.problem("no loadable segment".into());
    }
    if loads.len() > MAX_LOADS || e.sections.len() > MAX_SECTIONS {
        v.problem("too many segments or sections".into());
        loads.truncate(MAX_LOADS);
    }
    let sections = &e.sections[..e.sections.len().min(MAX_SECTIONS)];
    v.exec = loads
        .iter()
        .filter(|p| p.flags & PF_X != 0)
        .map(|p| (p.vaddr, p.vaddr.saturating_add(p.filesz)))
        .collect();
    let mut ranges: Vec<Range> = Vec::new();
    for s in sections {
        if s.flags & elf::SHF_EXECINSTR == 0 || s.size == 0 || s.typ == 0 {
            continue;
        }
        let name: String = s.name.chars().filter(|c| !c.is_control()).take(40).collect();
        if s.typ == elf::SHT_NOBITS {
            v.problem(format!("executable section {name} has no contents in the file"));
            continue;
        }
        let (off, mut size) = (s.off as u64, s.size as u64);
        if off.saturating_add(size) > len {
            v.problem(format!("executable section {name} extends past the end of the file"));
            size = len.saturating_sub(off);
        }
        // Where the header is wrong about what is loaded at its address, the
        // loaded bytes are read (below), not the ones it shows.
        let mut replaced = false;
        if s.flags & elf::SHF_ALLOC != 0 && !loads.is_empty() && !loaded_as_said(&loads, s) {
            v.problem(format!("section {name} is not where the program headers load it"));
            replaced = v.exec.iter().any(|(a, z)| s.addr >= *a && s.addr < *z);
        }
        if size > 0 && !replaced {
            let addr = if v.relocatable { off } else { s.addr };
            ranges.push(Range {
                addr,
                off: s.off,
                size: size as usize,
            });
        }
    }
    // Executable segments: every byte belongs to a section, or is padding.
    let described: Vec<(u64, u64)> = {
        let mut d: Vec<(u64, u64)> = sections
            .iter()
            .filter(|s| s.flags & elf::SHF_ALLOC != 0 && s.typ != elf::SHT_NOBITS && s.size > 0)
            .filter(|s| loaded_as_said(&loads, s))
            .map(|s| (s.off as u64, (s.off as u64).saturating_add(s.size as u64)))
            .chain(e.headers)
            .collect();
        d.sort_unstable();
        d
    };
    let mut uncovered = 0usize;
    for p in loads.iter().filter(|p| p.flags & PF_X != 0) {
        let mut end = p.off.saturating_add(p.filesz);
        if end > len {
            v.problem("an executable segment extends past the end of the file".into());
            end = len;
        }
        let mut at = p.off;
        let mut gap = |from: u64, to: u64, v: &mut CodeView| {
            if from >= to || filler(&b[from as usize..to as usize]) {
                return;
            }
            uncovered += 1;
            if uncovered > 4096 {
                v.problem("too many executable areas without a section".into());
                return;
            }
            ranges.push(Range {
                addr: p.vaddr.saturating_add(from - p.off),
                off: from as usize,
                size: (to - from) as usize,
            });
            if !e.sections.is_empty() {
                v.problem("executable bytes that belong to no section".into());
            }
        };
        // Sorted by start: one walk, from the first that can reach `at`.
        for (lo, hi) in &described {
            if *hi <= at || *lo >= end {
                continue;
            }
            gap(at, (*lo).min(end), &mut v);
            at = at.max(*hi);
        }
        gap(at, end, &mut v);
    }
    // One decoding per address, and no more work than the file is large.
    ranges.sort_by_key(|r| (r.addr, r.off, r.size));
    let mut total = 0u64;
    for mut r in ranges {
        if let Some(last) = v.ranges.last() {
            let (_, end) = last.bounds();
            if r.addr < end {
                let same = r.addr - last.addr == (r.off as u64).wrapping_sub(last.off as u64);
                if !same {
                    v.problem("executable areas overlap".into());
                }
                let cut = (end - r.addr).min(r.size as u64);
                r = Range {
                    addr: r.addr.saturating_add(cut),
                    off: r.off.saturating_add(cut as usize),
                    size: r.size - cut as usize,
                };
            }
        }
        if r.size == 0 {
            continue;
        }
        total = total.saturating_add(r.size as u64);
        if total > len {
            v.problem("the executable areas are larger than the file".into());
            break;
        }
        v.ranges.push(r);
    }
    // Code expected where the headers show data.
    if !v.relocatable {
        let exec_load = |a: u64| {
            loads
                .iter()
                .any(|p| p.flags & PF_X != 0 && a >= p.vaddr && a - p.vaddr < p.filesz)
        };
        let starts = e
            .symtab
            .iter()
            .chain(&e.dynsym)
            .filter(|s| s.defined && matches!(s.typ, elf::STT_FUNC | elf::STT_GNU_IFUNC))
            .map(|s| s.value)
            .chain(e.init_fini.iter().copied())
            .chain((e.entry != 0).then_some(e.entry))
            .chain(fde_ranges(e, b).into_iter().map(|x| x.0));
        for a in starts {
            // Address 0 is "no address", not the ELF header.
            if a != 0 && exec_load(a) && !v.contains(a) {
                v.problem(format!(
                    "code is expected at {a:#x}, in an area not marked executable"
                ));
                break;
            }
        }
    }
    v
}

/// Calls `f` with every instruction of the executable bytes. The decoding is
/// linear and starts again at every address in `starts` (known functions, in
/// order), so data in code cannot hide the function after it. A branch into
/// the middle of a decoded instruction is decoded from there too: those
/// instructions are passed with `false`.
pub fn sweep(
    bitness: u32,
    b: &[u8],
    ranges: &[Range],
    starts: &[u64],
    mut f: impl FnMut(&Instruction, bool),
) {
    let mut seen: Vec<Vec<u64>> = ranges.iter().map(|r| vec![0; r.size / 64 + 1]).collect();
    // Branch targets, one bit per executable byte: a file made of branches
    // must not make this (it runs inside the server) grow with their number.
    let mut targets: Vec<Vec<u64>> = seen.clone();
    let range_of = |a: u64| {
        let i = ranges.partition_point(|r| r.addr <= a).checked_sub(1)?;
        (a < ranges[i].bounds().1).then(|| (i, (a - ranges[i].addr) as usize))
    };
    let mut ins = Instruction::default();
    let code = |r: &Range| b.get(r.off..r.off.saturating_add(r.size)).unwrap_or(&[]);
    for (r, seen) in ranges.iter().zip(&mut seen) {
        let mut d = Decoder::with_ip(bitness, code(r), r.addr, DecoderOptions::NONE);
        let mut next_start = starts.partition_point(|s| *s <= r.addr);
        while d.can_decode() {
            let at = d.position();
            d.decode_out(&mut ins);
            seen[at / 64] |= 1 << (at % 64);
            if !ins.is_invalid() && near(&ins) {
                if let Some((i, at)) = range_of(ins.near_branch_target()) {
                    targets[i][at / 64] |= 1 << (at % 64);
                }
            }
            f(&ins, true);
            let end = at as u64 + ins.len() as u64;
            while starts.get(next_start).is_some_and(|s| *s - r.addr <= at as u64) {
                next_start += 1;
            }
            if let Some(s) = starts.get(next_start) {
                let s = *s - r.addr;
                if s < end && d.set_position(s as usize).is_ok() {
                    d.set_ip(r.addr + s);
                }
            }
        }
    }
    for ((r, seen), targets) in ranges.iter().zip(&mut seen).zip(&targets) {
        let mut d = Decoder::with_ip(bitness, code(r), r.addr, DecoderOptions::NONE);
        for (word, bits) in targets.iter().enumerate() {
            // Targets that the pass above did not decode at.
            let mut left = bits & !seen[word];
            while left != 0 {
                let from = word * 64 + left.trailing_zeros() as usize;
                left &= left - 1;
                if d.set_position(from).is_err() {
                    continue;
                }
                d.set_ip(r.addr + from as u64);
                while d.can_decode() {
                    let at = d.position();
                    if seen[at / 64] >> (at % 64) & 1 == 1 {
                        break;
                    }
                    d.decode_out(&mut ins);
                    seen[at / 64] |= 1 << (at % 64);
                    if ins.is_invalid() {
                        break;
                    }
                    f(&ins, false);
                }
            }
        }
    }
}

/// Branch targets that wait to be walked, and places found, that one call of
/// `reached_unknown` keeps: far more than a real program needs, and a limit for
/// a file made of branches (the walk also runs inside the server).
pub const WALK_MAX: usize = 1 << 20;

/// What `reached_unknown` found.
#[derive(Debug, Clone, Default)]
pub struct Reached {
    /// The places, in order.
    pub at: Vec<u64>,
    /// `WALK_MAX` was hit: not everything was followed, so `at` may lack
    /// places and the file is not fully checked.
    pub cut: bool,
}

/// The places, in order, where control flow reaches bytes that are not an
/// instruction the decoder knows: a newer instruction, as far as anybody can
/// tell. Other undecodable bytes are data or padding in code sections
/// (tables of hand-written assembly, Go's marker functions), which ordinary
/// programs and libraries have by the thousand.
///
/// The walk starts at every known function, the entry point and the init
/// functions and follows fall-through and direct branches. `ret`, `jmp`,
/// `ud2`, `int3` and `hlt` end a path (not `ud0`/`ud1`: in doubt, go on). A
/// call falls through only inside the same known function: after a call that
/// never returns, what follows a function need not be code. Indirect branches
/// are not followed, so in a known function that has an indirect jump (a
/// jump table) every place of `invalid`, those the sweep found, counts.
pub fn reached_unknown(
    e: &Elf,
    b: &[u8],
    ranges: &[Range],
    functions: &[Func],
    invalid: &[u64],
) -> Reached {
    let range_of = |a: u64| {
        let i = ranges.partition_point(|r| r.addr <= a).checked_sub(1)?;
        (a < ranges[i].bounds().1).then(|| (i, (a - ranges[i].addr) as usize))
    };
    let function_of = |a: u64| {
        let i = functions.partition_point(|f| f.start <= a).checked_sub(1)?;
        (a < functions[i].end).then_some(i)
    };
    // One bit per executable byte, as in `sweep`.
    let mut seen: Vec<Vec<u64>> = ranges.iter().map(|r| vec![0; r.size / 64 + 1]).collect();
    // The targets that wait in `todo`, so that none waits twice.
    let mut queued = seen.clone();
    let mut todo: Vec<u64> = Vec::new();
    // Taken one at a time, when no branch target waits.
    let mut roots = functions
        .iter()
        .map(|f| f.start)
        .chain(e.init_fini.iter().copied())
        .chain([e.entry])
        .filter(|a| *a != 0);
    let mut cut = false;
    let mut found = Vec::new();
    let mut jumps = BTreeSet::new();
    let mut ins = Instruction::default();
    while let Some(from) = todo.pop().or_else(|| roots.next()) {
        let Some((i, mut at)) = range_of(from) else {
            continue;
        };
        let r = &ranges[i];
        let code = b.get(r.off..r.off.saturating_add(r.size)).unwrap_or(&[]);
        let mut d = Decoder::with_ip(e.bitness, code, r.addr, DecoderOptions::NONE);
        if d.set_position(at).is_err() {
            continue;
        }
        d.set_ip(from);
        while d.can_decode() && seen[i][at / 64] >> (at % 64) & 1 == 0 {
            seen[i][at / 64] |= 1 << (at % 64);
            d.decode_out(&mut ins);
            if ins.is_invalid() {
                if found.len() < WALK_MAX {
                    found.push(ins.ip());
                } else {
                    cut = true;
                }
                break;
            }
            if ins.flow_control() == FlowControl::IndirectBranch {
                jumps.extend(function_of(ins.ip()));
            }
            if near(&ins) {
                let target = ins.near_branch_target();
                if let Some((j, k)) = range_of(target) {
                    let (word, bit) = (k / 64, 1u64 << (k % 64));
                    if (seen[j][word] | queued[j][word]) & bit == 0 {
                        if todo.len() < WALK_MAX {
                            queued[j][word] |= bit;
                            todo.push(target);
                        } else {
                            cut = true;
                        }
                    }
                }
            }
            let stops = matches!(
                ins.flow_control(),
                FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch
            ) || matches!(ins.mnemonic(), Mnemonic::Ud2 | Mnemonic::Int3 | Mnemonic::Hlt)
                || (ins.mnemonic() == Mnemonic::Call
                    && function_of(ins.ip()).is_none_or(|f| ins.next_ip() >= functions[f].end));
            if stops {
                break;
            }
            at = d.position();
        }
    }
    found.extend(
        invalid
            .iter()
            .filter(|a| function_of(**a).is_some_and(|f| jumps.contains(&f))),
    );
    found.sort_unstable();
    found.dedup();
    Reached { at: found, cut }
}

fn near(x: &Instruction) -> bool {
    matches!(
        x.op0_kind(),
        OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64
    )
}

/// A member of a static library: name and contents.
pub type Member<'a> = (String, &'a [u8]);

/// The members of an `ar` archive; `None` when `b` is not one.
pub fn archive(b: &[u8]) -> Option<Result<Vec<Member<'_>>, &'static str>> {
    if b.starts_with(b"!<thin>\n") {
        return Some(Err("a thin archive holds no contents"));
    }
    let mut rest = b.strip_prefix(b"!<arch>\n")?;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let member = (|| {
            let h = rest.get(..60)?;
            if &h[58..] != b"`\n" || out.len() >= 100_000 {
                return None;
            }
            let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
            let data = rest.get(60..60usize.checked_add(size)?)?;
            let name = String::from_utf8_lossy(&h[..16]).trim_end().to_string();
            Some((name, data, size))
        })();
        let Some((name, data, size)) = member else {
            return Some(Err("a malformed archive"));
        };
        out.push((name, data));
        rest = rest.get(60 + size + (size & 1)..).unwrap_or(&[]);
    }
    Some(Ok(out))
}

#[derive(Debug, Clone)]
pub struct Func {
    pub start: u64,
    pub end: u64,
    /// Raw names (all symbols at `start`), global first.
    pub names: Vec<String>,
}

/// End (when known) and (is global, name) of the symbols at one start address.
type StartInfo = (Option<u64>, Vec<(bool, String)>);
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
                if fde.len() > 0 && fde.initial_address() < elf::MAX_ADDR {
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
pub fn functions(e: &Elf, b: &[u8], ranges: &[Range]) -> Vec<Func> {
    // Symbol values of a relocatable file are section offsets, not addresses.
    if e.etype == elf::ET_REL {
        return Vec::new();
    }
    let exec: Vec<(u64, u64)> = ranges.iter().map(Range::bounds).collect();
    // Sorted and disjoint (`view`).
    let end_of = |a: u64| {
        let i = exec.partition_point(|r| r.0 <= a);
        (i > 0 && a < exec[i - 1].1).then(|| exec[i - 1].1)
    };
    let in_exec = |a: u64| end_of(a).is_some();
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
            ent.0 = Some(ent.0.unwrap_or(0).max(s.value.saturating_add(s.size)));
        }
        // A few aliases are enough to name it.
        if !s.name.is_empty() && ent.1.len() < 16 && !ent.1.iter().any(|(_, n)| *n == s.name) {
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
        let sec_end = end_of(*a).unwrap_or(a.saturating_add(1));
        let next = keys.get(i + 1).copied().unwrap_or(u64::MAX);
        let end = end.unwrap_or(next).min(next).min(sec_end).max(a.saturating_add(1));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every instruction once, also among millions of branches, and the ones
    /// a branch reaches in the middle of another.
    #[test]
    fn a_file_of_branches() {
        const N: usize = 2_000_000;
        // `jmp` to the next instruction, many times.
        let mut b = [0xeb, 0x00].repeat(N);
        // `jmp` into the middle of a `mov eax, imm32`: ret, nop, nop, nop.
        b.extend([0xeb, 0x01, 0xb8, 0xc3, 0x90, 0x90, 0x90]);
        // A branch out of the range.
        b.extend([0xeb, 0x7f]);
        let ranges = [Range {
            addr: 0x1000,
            off: 0,
            size: b.len(),
        }];
        let (mut aligned, mut inside) = (0, Vec::new());
        sweep(64, &b, &ranges, &[], |x, linear| {
            if linear {
                aligned += 1;
            } else {
                inside.push(x.ip() - 0x1000 - 2 * N as u64);
            }
        });
        assert_eq!(aligned, N + 3);
        assert_eq!(inside, [3, 4, 5, 6]);
    }
}
