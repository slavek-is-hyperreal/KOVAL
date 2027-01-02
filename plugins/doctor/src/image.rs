//! The file as memory: what is constant, what is writable, which words hold
//! addresses, and which import a slot or PLT stub names.

use crate::elf::{self, Elf};
use crate::flow::Region;
use crate::value::{mask, UNK, V};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

const SHF_WRITE: u64 = 1;
const SHF_TLS: u64 = 0x400;
const SHT_RELR: u32 = 19;
const R_X86_64_COPY: u32 = 5;
const PT_GNU_RELRO: u32 = 0x6474_e552;

enum Word {
    Address(u64),
    Import(String),
    Other,
}

struct Span {
    lo: u64,
    hi: u64,
    region: Region,
    /// Index into the ELF sections.
    section: usize,
}

pub struct Image<'a> {
    bytes: &'a [u8],
    elf: &'a Elf,
    spans: Vec<Span>,
    words: HashMap<u64, Word>,
    /// Filled from another module at start-up.
    copies: Vec<(u64, u64)>,
    /// Sections (index into `spans`) taken for constant that the program's
    /// own code stores to.
    written: RefCell<BTreeSet<usize>>,
}

/// Functions of the C and C++ run time that never return. Only names that a
/// program must not use for functions of its own.
const NORETURN: &[&str] = &[
    "exit",
    "_exit",
    "_Exit",
    "quick_exit",
    "abort",
    "__stack_chk_fail",
    "__stack_chk_fail_local",
    "__fortify_fail",
    "__chk_fail",
    "__assert_fail",
    "__assert_perror_fail",
    "__assert",
    "longjmp",
    "siglongjmp",
    "__longjmp_chk",
    "pthread_exit",
    "__cxa_throw",
    "__cxa_rethrow",
    "__cxa_bad_cast",
    "__cxa_bad_typeid",
    "__cxa_throw_bad_array_new_length",
    "__cxa_call_unexpected",
    "_Unwind_Resume",
    "_ZSt9terminatev",
];

pub fn noreturn_name(n: &str) -> bool {
    NORETURN.contains(&n) || n.starts_with("_ZSt") && n.contains("__throw_")
}

/// Functions that return a second time, after their caller has gone on.
const TWICE: &[&str] = &[
    "setjmp",
    "_setjmp",
    "__setjmp",
    "sigsetjmp",
    "__sigsetjmp",
    "__sigsetjmp_chk",
    "savectx",
    "getcontext",
    "swapcontext",
    "vfork",
    "__vfork",
    "__libc_vfork",
];

pub fn twice_name(n: &str) -> bool {
    TWICE.contains(&n)
}

impl<'a> Image<'a> {
    pub fn new(elf: &'a Elf, bytes: &'a [u8]) -> Image<'a> {
        // What the loader makes read-only when it has written its addresses.
        let relro: Vec<(u64, u64)> = elf
            .segments
            .iter()
            .filter(|p| p.typ == PT_GNU_RELRO)
            .map(|p| (p.vaddr, p.vaddr.saturating_add(p.filesz)))
            .collect();
        let mut spans: Vec<Span> = elf
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.flags & elf::SHF_ALLOC != 0 && s.flags & SHF_TLS == 0 && s.size > 0 && s.addr != 0
            })
            .map(|(i, s)| {
                let end = s.addr.saturating_add(s.size as u64);
                let relro = s.name.starts_with(".got")
                    || relro.iter().any(|(lo, hi)| *lo <= s.addr && end <= *hi);
                let region = if s.flags & elf::SHF_EXECINSTR != 0 {
                    Region::Code
                } else if s.flags & SHF_WRITE == 0 || relro {
                    Region::Const
                } else {
                    Region::Writable
                };
                Span {
                    lo: s.addr,
                    hi: s.addr.saturating_add(s.size as u64),
                    region,
                    section: i,
                }
            })
            .collect();
        spans.sort_by_key(|s| s.lo);
        // Another definition of a default-visibility symbol can win unless
        // this is the executable.
        let executable = elf.etype == 2 || elf.interp.is_some();
        let mut words = HashMap::new();
        let mut copies = Vec::new();
        for r in &elf.relocs {
            let w = if elf.is_relative(r.typ) {
                Word::Address(r.addend as u64)
            } else if elf.is_symbol_address(r.typ) {
                match elf.reloc_symbol(r) {
                    // The slot holds what the resolver returns, not the
                    // symbol's value.
                    Some(s) if s.typ == elf::STT_GNU_IFUNC => Word::Other,
                    Some(s) if s.defined && s.value != 0 && (executable || !s.exported()) => {
                        Word::Address(s.value.wrapping_add(r.addend as u64))
                    }
                    Some(s) if !s.name.is_empty() => Word::Import(s.name.clone()),
                    _ => Word::Other,
                }
            } else {
                if elf.bitness == 64 && r.typ == R_X86_64_COPY {
                    let n = elf.reloc_symbol(r).map_or(0, |s| s.size).max(8);
                    copies.push((r.offset, r.offset.saturating_add(n)));
                }
                Word::Other
            };
            words.insert(r.offset, w);
        }
        Image {
            bytes,
            elf,
            spans,
            words,
            copies,
            written: Default::default(),
        }
    }

    /// The program's code stores to this address, whatever its section says.
    pub fn store_to(&self, a: u64) {
        if let Some(i) = self.spans.partition_point(|s| s.lo <= a).checked_sub(1) {
            if self.elf.sections[self.spans[i].section].flags & SHF_WRITE != 0 {
                self.written.borrow_mut().insert(i);
            }
        }
    }

    fn span(&self, a: u64) -> Option<&Span> {
        let i = self.spans.partition_point(|s| s.lo <= a);
        (i > 0 && a < self.spans[i - 1].hi).then(|| &self.spans[i - 1])
    }

    pub fn region(&self, a: u64) -> Region {
        self.span(a).map_or(Region::No, |s| s.region)
    }

    /// Start of the section an address is in.
    pub fn section_start(&self, a: u64) -> u64 {
        self.span(a).map_or(a, |s| s.lo)
    }

    /// Set by the dynamic linker from another module's data.
    pub fn copied(&self, lo: u64, hi: u64) -> bool {
        self.copies.iter().any(|c| c.0 < hi && lo < c.1)
    }

    /// The value in the file (with relocations) of `size` <= 8 bytes.
    pub fn value(&self, a: u64, size: u32) -> V {
        let w = size * 8;
        let span = self.spans.partition_point(|s| s.lo <= a).wrapping_sub(1);
        if self.written.borrow().contains(&span) {
            return V::unk(w);
        }
        for o in a.saturating_sub(7)..a.saturating_add(size as u64) {
            if let Some(x) = self.words.get(&o) {
                return match x {
                    Word::Address(t) if o == a && size == 8 => V::c(*t),
                    _ => V::unk(w),
                };
            }
        }
        let Some(s) = self.span(a) else { return UNK };
        if a + size as u64 > s.hi || self.copied(a, a + size as u64) {
            return V::unk(w);
        }
        let sec = &self.elf.sections[s.section];
        if sec.typ == elf::SHT_NOBITS {
            return V::c(0);
        }
        let o = sec.off + (a - s.lo) as usize;
        match self.bytes.get(o..o + size as usize) {
            Some(b) => {
                let mut x = [0u8; 8];
                x[..b.len()].copy_from_slice(b);
                V::c(u64::from_le_bytes(x) & mask(w))
            }
            None => V::unk(w),
        }
    }

    /// The import a GOT slot holds, or a PLT stub jumps through.
    pub fn import(&self, a: u64) -> Option<&str> {
        let slot = if self.region(a) == Region::Code {
            let s = self.span(a)?;
            let sec = &self.elf.sections[s.section];
            if !sec.name.starts_with(".plt") {
                return None;
            }
            let o = sec.off + (a - s.lo) as usize;
            let code = self.bytes.get(o..(o + 16).min(self.bytes.len()))?;
            let mut d = Decoder::with_ip(64, code, a, DecoderOptions::NONE);
            let x = d
                .iter()
                .take(3)
                .find(|x| x.mnemonic() == Mnemonic::Jmp && x.op0_kind() == OpKind::Memory)?;
            x.is_ip_rel_memory_operand()
                .then(|| x.ip_rel_memory_address())?
        } else {
            a
        };
        match self.words.get(&slot)? {
            Word::Import(n) => Some(n),
            _ => None,
        }
    }

    /// Addresses stored in data (not in the GOT, whose uses are visible in
    /// the code): (place, address, from a relocation).
    pub fn pointers(&self) -> Vec<(u64, u64, bool)> {
        let got = |a: u64| {
            self.span(a)
                .is_some_and(|s| self.elf.sections[s.section].name.starts_with(".got"))
        };
        let mut v: Vec<(u64, u64, bool)> = self
            .words
            .iter()
            .filter_map(|(o, w)| match w {
                Word::Address(t) if !got(*o) => Some((*o, *t, true)),
                _ => None,
            })
            .collect();
        // Without relocations for them, pointers are plain words.
        let raw = self.elf.etype == 2 || self.elf.sections.iter().any(|s| s.typ == SHT_RELR);
        if raw {
            for s in &self.spans {
                let sec = &self.elf.sections[s.section];
                let skip = sec.name.starts_with(".got")
                    || sec.name.starts_with(".eh_frame")
                    || sec.name.starts_with(".gnu")
                    || sec.name.starts_with(".rel")
                    || sec.name.starts_with(".dyn")
                    || sec.name.starts_with(".note")
                    || sec.name == ".gcc_except_table";
                if s.region == Region::Code || skip {
                    continue;
                }
                let d = self.elf.data(self.bytes, sec);
                let skew = (s.lo.wrapping_neg() & 7) as usize;
                let (words, _) = d.get(skew..).unwrap_or(&[]).as_chunks::<8>();
                for (i, c) in words.iter().enumerate() {
                    let t = u64::from_le_bytes(*c);
                    let at = s.lo + (skew + i * 8) as u64;
                    if t != 0
                        && matches!(self.region(t), Region::Code | Region::Writable)
                        && !self.words.contains_key(&at)
                    {
                        v.push((at, t, false));
                    }
                }
            }
        }
        v
    }
}
