//! The little of ELF that `check` needs, from hostile bytes: every read is
//! bounds-checked, and what does not fit is simply not there.

/// Code and where it is loaded.
pub struct Code<'a> {
    pub address: u64,
    pub bytes: &'a [u8],
    /// Named by a section; else only the loader's table makes it executable.
    pub section: bool,
}

pub struct Symbol<'a> {
    pub name: &'a str,
    pub defined: bool,
}

pub struct Elf<'a> {
    /// 32 or 64.
    pub bits: u32,
    /// `EM_386` = 3, `EM_X86_64` = 62.
    pub machine: u16,
    /// No section table: symbols and code cannot be told apart.
    pub sections: usize,
    pub code: Vec<Code<'a>>,
    pub symbols: Vec<Symbol<'a>>,
    /// The string table of the dynamic section: libraries and versions.
    pub dynamic_strings: &'a [u8],
    pub writable_code: bool,
}

const MAX_ENTRIES: usize = 1 << 20;

fn bytes(data: &[u8], at: u64, len: u64) -> Option<&[u8]> {
    let at = usize::try_from(at).ok()?;
    data.get(at..at.checked_add(usize::try_from(len).ok()?)?)
}

fn number(data: &[u8], at: u64, len: u64, big: bool) -> u64 {
    let Some(b) = bytes(data, at, len) else { return 0 };
    let fold = |v: u64, b: &u8| v << 8 | u64::from(*b);
    if big {
        b.iter().fold(0, fold)
    } else {
        b.iter().rev().fold(0, fold)
    }
}

pub fn is_elf(data: &[u8]) -> bool {
    data.starts_with(b"\x7fELF")
}

pub fn parse(data: &[u8]) -> Option<Elf<'_>> {
    if !is_elf(data) || data.len() < 52 {
        return None;
    }
    let wide = match data[4] {
        1 => false,
        2 => true,
        _ => return None,
    };
    let big = data[5] == 2;
    let n = |at: u64, len: u64| number(data, at, len, big);
    let word = |at32: u64, at64: u64| if wide { n(at64, 8) } else { n(at32, 4) };
    let half = |at32: u64, at64: u64| if wide { n(at64, 2) } else { n(at32, 2) };
    let machine = n(18, 2) as u16;
    let (phoff, shoff) = (word(28, 32), word(32, 40));
    let (phsize, phnum) = (half(42, 54), half(44, 56));
    let (shsize, shnum) = (half(46, 58), half(48, 60));
    let mut elf = Elf { bits: if wide { 64 } else { 32 }, machine, sections: 0, code: Vec::new(), symbols: Vec::new(), dynamic_strings: &[], writable_code: false };
    let mut segments = Vec::new();
    for i in 0..phnum.min(4096) {
        let at = phoff.saturating_add(i * phsize);
        if bytes(data, at, phsize).is_none() || phsize < 32 {
            break;
        }
        let kind = n(at, 4);
        let (flags, offset, address, size) = if wide {
            (n(at + 4, 4), n(at + 8, 8), n(at + 16, 8), n(at + 32, 8))
        } else {
            (n(at + 24, 4), n(at + 4, 4), n(at + 8, 4), n(at + 16, 4))
        };
        // PT_LOAD with PF_X
        if kind == 1 && flags & 1 != 0 {
            elf.writable_code |= flags & 2 != 0;
            if let Some(b) = bytes(data, offset, size) {
                segments.push(Code { address, bytes: b, section: false });
            }
        }
    }
    // (type, flags, address, offset, size, link)
    let mut sections = Vec::new();
    let min = if wide { 64 } else { 40 };
    for i in 0..shnum {
        let at = shoff.saturating_add(i * shsize);
        if shoff == 0 || shsize < min || bytes(data, at, shsize).is_none() {
            break;
        }
        sections.push(if wide {
            (n(at + 4, 4), n(at + 8, 8), n(at + 16, 8), n(at + 24, 8), n(at + 32, 8), n(at + 40, 4))
        } else {
            (n(at + 4, 4), n(at + 8, 4), n(at + 12, 4), n(at + 16, 4), n(at + 20, 4), n(at + 24, 4))
        });
    }
    elf.sections = sections.len();
    let strings = |link: u64| sections.get(link as usize).and_then(|s| bytes(data, s.3, s.4)).unwrap_or(&[]);
    for &(kind, flags, address, offset, size, link) in &sections {
        // SHF_EXECINSTR, not SHT_NOBITS
        if flags & 4 != 0 && kind != 8 {
            if let Some(b) = bytes(data, offset, size) {
                elf.code.push(Code { address, bytes: b, section: true });
            }
        }
        // SHT_DYNSYM
        if kind == 11 {
            elf.dynamic_strings = strings(link);
            let entry = if wide { 24 } else { 16 };
            for i in 1..(size / entry).min(MAX_ENTRIES as u64) {
                let at = offset.saturating_add(i * entry);
                let name = n(at, 4) as usize;
                let section = if wide { n(at + 6, 2) } else { n(at + 14, 2) };
                let name = elf.dynamic_strings.get(name..).and_then(|s| s.split(|b| *b == 0).next()).and_then(|s| std::str::from_utf8(s).ok());
                if let Some(name) = name.filter(|s| !s.is_empty()) {
                    elf.symbols.push(Symbol { name, defined: section != 0 });
                }
            }
        }
    }
    // The loader reads the segments and nothing else, so what a segment makes
    // executable is read too where no executable section speaks of it.
    for segment in segments {
        for (address, bytes) in uncovered(&segment, &elf.code) {
            elf.code.push(Code { address, bytes, section: false });
        }
    }
    Some(elf)
}

/// The parts of `segment` that no executable section covers.
fn uncovered<'a>(segment: &Code<'a>, sections: &[Code<'a>]) -> Vec<(u64, &'a [u8])> {
    let start = segment.address;
    let end = start.saturating_add(segment.bytes.len() as u64);
    let mut covered: Vec<(u64, u64)> = sections.iter().filter(|c| c.section).map(|c| (c.address, c.address.saturating_add(c.bytes.len() as u64))).collect();
    covered.sort_unstable();
    covered.push((end, end));
    let mut at = start;
    let mut out = Vec::new();
    for (from, to) in covered {
        let until = from.min(end);
        // Padding between sections is shorter than a call with its number.
        if until.saturating_sub(at) >= 7 {
            out.push((at, &segment.bytes[(at - start) as usize..(until - start) as usize]));
        }
        at = at.max(to.min(end));
    }
    out
}
