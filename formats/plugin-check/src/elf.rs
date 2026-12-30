//! The little of ELF that `check` needs, from hostile bytes: every read is
//! bounds-checked, nothing is taken twice, and where two views of one program
//! disagree, it says so instead of choosing one.

/// Code and where it is loaded.
pub struct Code<'a> {
    pub address: u64,
    pub bytes: &'a [u8],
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
    /// Entries of the section table.
    pub sections: usize,
    /// What the loader makes executable and, read apart, what the sections
    /// call executable. Never more than twice the bytes of the file.
    pub code: Vec<Code<'a>>,
    pub symbols: Vec<Symbol<'a>>,
    /// The string table of the dynamic section: libraries and versions.
    pub dynamic_strings: &'a [u8],
    pub writable_code: bool,
    /// Linked to be started: ET_EXEC, or marked as a program (DF_1_PIE). A
    /// shared library that can also be started, as glibc's, is neither.
    pub program: bool,
    /// Why this program cannot be judged.
    pub unclear: Option<&'static str>,
}

const MAX_ENTRIES: u64 = 1 << 20;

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

struct Segment {
    kind: u64,
    flags: u64,
    offset: u64,
    address: u64,
    size: u64,
}

struct Section {
    kind: u64,
    flags: u64,
    address: u64,
    offset: u64,
    size: u64,
    link: u64,
}

/// `None`: not an ELF file, or one of a form that is not read.
pub fn parse(data: &[u8]) -> Option<Elf<'_>> {
    if !is_elf(data) || data.len() < 52 || !matches!(data[5], 1 | 2) {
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
    // An x86 program that calls itself big-endian, or 64-bit for a 32-bit
    // processor.
    if big && matches!(number(data, 18, 2, false), 3 | 62) || machine == 3 && wide {
        return None;
    }
    let (phoff, shoff) = (word(28, 32), word(32, 40));
    let (phsize, phnum) = (half(42, 54), half(44, 56));
    let (shsize, shnum) = (half(46, 58), half(48, 60));
    let mut elf = Elf { bits: if wide { 64 } else { 32 }, machine, sections: 0, code: Vec::new(), symbols: Vec::new(), dynamic_strings: &[], writable_code: false, program: n(16, 2) == 2, unclear: None };
    let mut segments = Vec::new();
    for i in 0..phnum.min(4096) {
        let at = phoff.saturating_add(i * phsize);
        if bytes(data, at, phsize).is_none() || phsize < if wide { 56 } else { 32 } {
            break;
        }
        segments.push(if wide {
            Segment { kind: n(at, 4), flags: n(at + 4, 4), offset: n(at + 8, 8), address: n(at + 16, 8), size: n(at + 32, 8) }
        } else {
            Segment { kind: n(at, 4), flags: n(at + 24, 4), offset: n(at + 4, 4), address: n(at + 8, 4), size: n(at + 16, 4) }
        });
    }
    let mut sections = Vec::new();
    let min = if wide { 64 } else { 40 };
    for i in 0..shnum {
        let at = shoff.saturating_add(i * shsize);
        if shoff == 0 || shsize < min || bytes(data, at, shsize).is_none() {
            break;
        }
        sections.push(if wide {
            Section { kind: n(at + 4, 4), flags: n(at + 8, 8), address: n(at + 16, 8), offset: n(at + 24, 8), size: n(at + 32, 8), link: n(at + 40, 4) }
        } else {
            Section { kind: n(at + 4, 4), flags: n(at + 8, 4), address: n(at + 12, 4), offset: n(at + 16, 4), size: n(at + 20, 4), link: n(at + 24, 4) }
        });
    }
    elf.sections = sections.len();
    // A program (ET_EXEC, ET_DYN) without anything to load.
    if matches!(n(16, 2), 2 | 3) && !segments.iter().any(|s| s.kind == 1) {
        elf.unclear = Some("format");
    }

    // The loader reads the program headers and no section: what it makes
    // executable is read whole. The executable sections are read a second
    // time on their own, because a straight reading can lose its step in what
    // stands before them; a section can only add to what is seen.
    let loads: Vec<&Segment> = segments.iter().filter(|s| s.kind == 1).collect();
    elf.writable_code = loads.iter().any(|s| s.flags & 3 == 3);
    let headers = phoff.saturating_add(phnum.min(4096) * phsize).max(if wide { 64 } else { 52 });
    let mut loaded = Vec::new();
    for s in loads.iter().filter(|s| s.flags & 1 != 0) {
        // Code among the headers is code too, read apart from the rest.
        let cut = headers.saturating_sub(s.offset).min(s.size);
        loaded.push((s.offset, cut, s.address));
        loaded.push((s.offset.saturating_add(cut), s.size - cut, s.address.saturating_add(cut)));
    }
    // SHF_EXECINSTR, not SHT_NOBITS
    let named: Vec<(u64, u64, u64)> = sections.iter().filter(|s| s.flags & 4 != 0 && s.kind != 8).map(|s| (s.offset, s.size, s.address)).collect();
    for mut reading in [loaded, named] {
        reading.sort_unstable();
        let mut end = 0;
        for (offset, size, address) in reading {
            if size == 0 {
                continue;
            }
            if offset < end {
                elf.unclear = Some("overlap");
                continue;
            }
            match bytes(data, offset, size) {
                Some(b) => elf.code.push(Code { address, bytes: b }),
                None => elf.unclear = Some("overlap"),
            }
            end = offset.saturating_add(size);
        }
    }

    // Where the loader finds what stands at an address.
    let offset_of = |address: u64| loads.iter().find(|s| address >= s.address && address - s.address < s.size).map(|s| s.offset.saturating_add(address - s.address));

    // SHT_DYNSYM, one only.
    let mut tables = sections.iter().filter(|s| s.kind == 11);
    let table = tables.next();
    if tables.next().is_some() {
        elf.unclear = Some("symbols");
    }
    let entry = if wide { 24 } else { 16 };
    let strings = table.and_then(|t| sections.get(usize::try_from(t.link).ok()?));
    let count = table.map_or(0, |t| (t.size / entry).min(MAX_ENTRIES));
    if let Some(t) = table {
        elf.dynamic_strings = strings.and_then(|s| bytes(data, s.offset, s.size)).unwrap_or(&[]);
        for i in 1..count {
            let at = t.offset.saturating_add(i * entry);
            if bytes(data, at, entry).is_none() {
                elf.unclear = Some("symbols");
                break;
            }
            let name = n(at, 4) as usize;
            let section = if wide { n(at + 6, 2) } else { n(at + 14, 2) };
            // Bounded: a name of a function is never this long.
            let name = elf.dynamic_strings.get(name..).map(|s| &s[..s.len().min(256)]).and_then(|s| s.split(|b| *b == 0).next()).and_then(|s| std::str::from_utf8(s).ok());
            if let Some(name) = name.filter(|s| !s.is_empty()) {
                elf.symbols.push(Symbol { name, defined: section != 0 });
            }
        }
    }

    // The loader goes by addresses: what was read by an offset has to be what
    // it finds there.
    if segments.iter().any(|s| s.kind == 2) {
        let astray = |address: u64, offset: u64| offset_of(address) != Some(offset);
        if table.is_some_and(|t| astray(t.address, t.offset)) || strings.is_some_and(|s| astray(s.address, s.offset)) || segments.iter().any(|s| s.kind == 2 && astray(s.address, s.offset)) {
            elf.unclear = Some("symbols");
        }
    }

    // The loader's own table of the symbols has to be the one that was read.
    let mut dynamic = segments.iter().filter(|s| s.kind == 2);
    if let Some(d) = dynamic.next() {
        if dynamic.next().is_some() {
            elf.unclear = Some("symbols");
        }
        let size = if wide { 8 } else { 4 };
        let mut tags = std::collections::BTreeMap::new();
        for i in 0..(d.size / (2 * size)).min(4096) {
            let at = d.offset.saturating_add(i * 2 * size);
            let tag = n(at, size);
            if tag == 0 {
                break;
            }
            tags.insert(tag, n(at + size, size));
        }
        let get = |t: u64| tags.get(&t).copied();
        // DT_FLAGS_1
        elf.program |= get(0x6fff_fffb).is_some_and(|f| f & 0x0800_0000 != 0);
        // DT_SYMTAB and DT_STRTAB
        if get(6).is_some() && (get(6) != table.map(|t| t.address) || get(5) != strings.map(|s| s.address)) {
            elf.unclear = Some("symbols");
        }
        // No relocation may name a symbol behind the end of that table.
        let rela = get(20) == Some(7);
        let pieces = [(get(7), get(8), true), (get(17), get(18), false), (get(23), get(2), rela)];
        let mut left = 4 * MAX_ENTRIES;
        for (address, length, with_addend) in pieces {
            let (Some(address), Some(length)) = (address, length) else { continue };
            let entry = size * if with_addend { 3 } else { 2 };
            let Some(start) = offset_of(address).filter(|o| bytes(data, *o, length).is_some() && length / entry <= left) else {
                elf.unclear = Some("symbols");
                continue;
            };
            left -= length / entry;
            for i in 0..length / entry {
                let info = n(start + i * entry + size, size);
                let symbol = if wide { info >> 32 } else { info >> 8 };
                if symbol != 0 && symbol >= count {
                    elf.unclear = Some("symbols");
                    break;
                }
            }
        }
    }
    Some(elf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many headers that point to one place give its bytes once.
    #[test]
    fn overlapping_headers_are_not_read_again_and_again() {
        let mut v = b"\x7fELF\x02\x01\x01".to_vec();
        v.resize(64, 0);
        v[32..40].copy_from_slice(&64u64.to_le_bytes());
        v[54..56].copy_from_slice(&56u16.to_le_bytes());
        v[56..58].copy_from_slice(&1000u16.to_le_bytes());
        for _ in 0..1000 {
            let mut header = vec![0u8; 56];
            header[0] = 1;
            header[4] = 5;
            header[32..40].copy_from_slice(&4096u64.to_le_bytes());
            v.extend(header);
        }
        let elf = parse(&v).unwrap();
        assert!(elf.code.iter().map(|c| c.bytes.len()).sum::<usize>() <= 2 * v.len());
        assert_eq!(elf.unclear, Some("overlap"));
    }
}
