//! A small, defensive ELF reader for x86 and x86-64 files: sections,
//! symbols, relocations, the dynamic section and the program interpreter.
//! Malformed input yields `None` or partial data, never a panic.

/// One section header.
#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub typ: u32,
    pub flags: u64,
    pub addr: u64,
    pub off: usize,
    pub size: usize,
    pub link: u32,
    pub entsize: usize,
}

pub const SHT_PROGBITS: u32 = 1;
pub const SHT_SYMTAB: u32 = 2;
pub const SHT_RELA: u32 = 4;
pub const SHT_NOBITS: u32 = 8;
pub const SHT_REL: u32 = 9;
pub const SHT_DYNSYM: u32 = 11;
pub const SHT_INIT_ARRAY: u32 = 14;
pub const SHT_FINI_ARRAY: u32 = 15;
pub const SHT_PREINIT_ARRAY: u32 = 16;
pub const SHF_ALLOC: u64 = 2;
pub const SHF_EXECINSTR: u64 = 4;
pub const SHF_COMPRESSED: u64 = 0x800;
const SHT_NULL: u32 = 0;
const SHT_RELR: u32 = 19;

pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_INTERP: u32 = 3;
pub const PF_X: u32 = 1;
pub const ET_REL: u16 = 1;

/// Limits on what one file's tables may make the reader allocate. A file that
/// reaches one is reported in `problems`: references it holds would be lost.
const MAX_SYMBOLS: usize = 4_000_000;
const MAX_RELOCS: usize = 8_000_000;
const MAX_NAME: usize = 4096;
const MAX_NAME_BYTES: usize = 256 << 20;
/// No x86 address reaches this; values above are not addresses, and keeping
/// them out makes every later `address + size` safe.
pub const MAX_ADDR: u64 = 1 << 56;

/// One program header.
#[derive(Debug, Clone, Copy)]
pub struct Segment {
    pub typ: u32,
    pub flags: u32,
    pub off: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
}

pub const STT_FUNC: u8 = 2;
pub const STT_GNU_IFUNC: u8 = 10;

/// One symbol of `.symtab` or `.dynsym`.
#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub value: u64,
    pub size: u64,
    pub typ: u8,
    pub bind: u8,
    pub visibility: u8,
    pub defined: bool,
    pub dynamic: bool,
}

impl Symbol {
    /// Defined in `.dynsym` with global or weak binding and default or
    /// protected visibility: other modules can call it.
    pub fn exported(&self) -> bool {
        self.dynamic
            && self.defined
            && matches!(self.bind, 1 | 2 | 10)
            && matches!(self.visibility, 0 | 3)
    }
}

/// One relocation (REL or RELA).
#[derive(Debug, Clone)]
pub struct Reloc {
    pub offset: u64,
    pub typ: u32,
    /// Index into `.dynsym` when the relocation section links to it, else
    /// into `.symtab` (`None` for index 0).
    pub sym: Option<usize>,
    pub sym_dynamic: bool,
    /// The explicit addend (RELA) or the value stored at `offset` (REL).
    pub addend: i64,
}

/// Parsed file.
#[derive(Debug, Clone, Default)]
pub struct Elf {
    pub segments: Vec<Segment>,
    /// End of the ELF header and of the program header table.
    pub headers: [(u64, u64); 2],
    /// What could not be read. Not empty: the file is not fully analysed.
    pub problems: Vec<String>,
    pub bitness: u32,
    /// `ET_EXEC` (2) or `ET_DYN` (3), ...
    pub etype: u16,
    pub entry: u64,
    pub sections: Vec<Section>,
    pub symtab: Vec<Symbol>,
    pub dynsym: Vec<Symbol>,
    pub relocs: Vec<Reloc>,
    pub needed: Vec<String>,
    pub soname: Option<String>,
    pub rpath: Option<String>,
    pub runpath: Option<String>,
    pub interp: Option<String>,
    /// DT_INIT and DT_FINI.
    pub init_fini: Vec<u64>,
}

pub const EM_386: u16 = 3;
pub const EM_X86_64: u16 = 62;

pub const R_X86_64_64: u32 = 1;
pub const R_X86_64_GLOB_DAT: u32 = 6;
pub const R_X86_64_JUMP_SLOT: u32 = 7;
pub const R_X86_64_RELATIVE: u32 = 8;
pub const R_X86_64_IRELATIVE: u32 = 37;
pub const R_386_32: u32 = 1;
pub const R_386_GLOB_DAT: u32 = 6;
pub const R_386_JMP_SLOT: u32 = 7;
pub const R_386_RELATIVE: u32 = 8;
pub const R_386_IRELATIVE: u32 = 42;

struct Rd<'a> {
    b: &'a [u8],
    le: bool,
}

impl Rd<'_> {
    fn u8(&self, o: usize) -> Option<u8> {
        self.b.get(o).copied()
    }
    fn u16(&self, o: usize) -> Option<u16> {
        let s: [u8; 2] = self.b.get(o..o.checked_add(2)?)?.try_into().ok()?;
        Some(if self.le {
            u16::from_le_bytes(s)
        } else {
            u16::from_be_bytes(s)
        })
    }
    fn u32(&self, o: usize) -> Option<u32> {
        let s: [u8; 4] = self.b.get(o..o.checked_add(4)?)?.try_into().ok()?;
        Some(if self.le {
            u32::from_le_bytes(s)
        } else {
            u32::from_be_bytes(s)
        })
    }
    fn u64(&self, o: usize) -> Option<u64> {
        let s: [u8; 8] = self.b.get(o..o.checked_add(8)?)?.try_into().ok()?;
        Some(if self.le {
            u64::from_le_bytes(s)
        } else {
            u64::from_be_bytes(s)
        })
    }
    fn word(&self, o: usize, is64: bool) -> Option<u64> {
        if is64 {
            self.u64(o)
        } else {
            self.u32(o).map(u64::from)
        }
    }
    /// At most `MAX_NAME` bytes of a NUL-terminated string.
    fn cstr(&self, o: usize) -> Option<String> {
        let s = self.b.get(o..)?;
        let end = match s.iter().take(MAX_NAME).position(|c| *c == 0) {
            Some(e) => e,
            None if s.len() >= MAX_NAME => MAX_NAME,
            None => return None,
        };
        Some(String::from_utf8_lossy(&s[..end]).into_owned())
    }
}

fn file_range(b: &[u8], off: u64, size: u64) -> Option<&[u8]> {
    b.get(usize::try_from(off).ok()?..usize::try_from(off.checked_add(size)?).ok()?)
}

/// The machine (`EM_*`) and class of an ELF file, without parsing more.
pub fn ident(b: &[u8]) -> Option<(u16, bool)> {
    if b.len() < 52 || &b[..4] != b"\x7fELF" {
        return None;
    }
    let is64 = match b[4] {
        1 => false,
        2 => true,
        _ => return None,
    };
    let r = Rd { b, le: b[5] == 1 };
    Some((r.u16(18)?, is64))
}

impl Elf {
    /// Parses an x86 (32-bit) or x86-64 ELF file; `None` for anything else.
    pub fn parse(b: &[u8]) -> Option<Elf> {
        let (machine, is64) = ident(b)?;
        let bitness = match (machine, is64) {
            (EM_X86_64, true) => 64,
            (EM_386, false) => 32,
            _ => return None,
        };
        let r = Rd { b, le: b[5] == 1 };
        let etype = r.u16(16)?;
        let entry = r.word(24, is64)?;
        let entry = if entry < MAX_ADDR { entry } else { 0 };
        let (phoff, phentsize, phnum, shoff, shentsize, shnum, shstrndx) = if is64 {
            (
                r.u64(32)? as usize,
                r.u16(54)? as usize,
                r.u16(56)? as usize,
                r.u64(40)? as usize,
                r.u16(58)? as usize,
                r.u16(60)? as usize,
                r.u16(62)? as usize,
            )
        } else {
            (
                r.u32(28)? as usize,
                r.u16(42)? as usize,
                r.u16(44)? as usize,
                r.u32(32)? as usize,
                r.u16(46)? as usize,
                r.u16(48)? as usize,
                r.u16(50)? as usize,
            )
        };
        let mut e = Elf {
            bitness,
            etype,
            entry,
            ..Default::default()
        };

        let ehsize = if is64 { 64 } else { 52 };
        e.headers[0] = (0, ehsize);
        // Sections first: extended numbering lives in section 0.
        let sh0 = |o64: usize, o32: usize| r.word(shoff.checked_add(if is64 { o64 } else { o32 })?, is64);
        let shnum = if shnum == 0 && shoff != 0 {
            sh0(32, 20).unwrap_or(0).min(u32::MAX as u64) as usize
        } else {
            shnum
        };
        let phnum = if phnum == 0xffff && shoff != 0 {
            r.u32(shoff.saturating_add(if is64 { 44 } else { 28 }))
                .unwrap_or(0xffff) as usize
        } else {
            phnum
        };
        let shstrndx = if shstrndx == 0xffff && shoff != 0 {
            r.u32(shoff.saturating_add(if is64 { 40 } else { 24 }))
                .unwrap_or(0) as usize
        } else {
            shstrndx
        };
        e.read_segments(&r, is64, phoff, phentsize, phnum);
        e.read_sections(&r, is64, shoff, shentsize, shnum, shstrndx);

        // Program interpreter from PT_INTERP (works without section headers).
        for s in e.segments.iter().filter(|s| s.typ == PT_INTERP) {
            if let Some(d) = file_range(b, s.off, s.filesz) {
                let end = d.iter().take(MAX_NAME).position(|c| *c == 0);
                let d = &d[..end.unwrap_or(d.len().min(MAX_NAME))];
                e.interp = Some(String::from_utf8_lossy(d).into_owned());
            }
        }

        // Symbols.
        let secs = e.sections.clone();
        let mut name_bytes = 0usize;
        for (typ, dynamic) in [(SHT_SYMTAB, false), (SHT_DYNSYM, true)] {
            let mut tables = secs.iter().filter(|s| s.typ == typ);
            let Some(s) = tables.next() else { continue };
            if tables.next().is_some() {
                e.problem("more than one symbol table of one kind");
            }
            let Some(strtab) = secs.get(s.link as usize) else {
                e.problem("a symbol table has no string table");
                continue;
            };
            let es = if is64 { 24 } else { 16 };
            if s.entsize != 0 && s.entsize != es {
                e.problem("a symbol table has an unexpected entry size");
                continue;
            }
            let fits = file_range(b, s.off as u64, s.size as u64).is_some();
            if !fits || s.size / es > MAX_SYMBOLS {
                e.problem("a symbol table is truncated or too large to read");
            }
            let n = (s.size / es)
                .min(MAX_SYMBOLS)
                .min(b.len().saturating_sub(s.off) / es);
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let o = s.off + i * es;
                let parsed = (|| {
                    let (name, info, other, shndx, value, size) = if is64 {
                        (
                            r.u32(o)?,
                            r.u8(o + 4)?,
                            r.u8(o + 5)?,
                            r.u16(o + 6)?,
                            r.u64(o + 8)?,
                            r.u64(o + 16)?,
                        )
                    } else {
                        (
                            r.u32(o)?,
                            r.u8(o + 12)?,
                            r.u8(o + 13)?,
                            r.u16(o + 14)?,
                            r.u32(o + 4)? as u64,
                            r.u32(o + 8)? as u64,
                        )
                    };
                    let name = if name_bytes < MAX_NAME_BYTES {
                        r.cstr(strtab.off.checked_add(name as usize)?)
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    name_bytes += name.len();
                    // Not an address: keep the entry, drop the place. The
                    // loader ignores sizes, so a mad size alone keeps it.
                    let mut value = value;
                    let mut size = size;
                    if value >= MAX_ADDR {
                        if matches!(info & 0xf, 1 | STT_FUNC | STT_GNU_IFUNC) {
                            e.problem("a symbol's address is impossible");
                        }
                        value = 0;
                    }
                    if value.saturating_add(size) >= MAX_ADDR {
                        size = 0;
                    }
                    Some(Symbol {
                        name,
                        value,
                        size,
                        typ: info & 0xf,
                        bind: info >> 4,
                        visibility: other & 3,
                        defined: shndx != 0,
                        dynamic,
                    })
                })();
                // Keep indices aligned with the table even for bad entries.
                out.push(parsed.unwrap_or(Symbol {
                    name: String::new(),
                    value: 0,
                    size: 0,
                    typ: 0,
                    bind: 0,
                    visibility: 0,
                    defined: false,
                    dynamic,
                }));
            }
            if dynamic {
                e.dynsym = out;
            } else {
                e.symtab = out;
            }
        }
        if name_bytes >= MAX_NAME_BYTES {
            e.problem("the symbol names are too large to read");
        }

        // Relocations (every REL/RELA section, dynamic or not).
        for s in secs
            .iter()
            .filter(|s| s.typ == SHT_RELA || s.typ == SHT_REL)
        {
            let rela = s.typ == SHT_RELA;
            let es = if s.entsize != 0 {
                s.entsize
            } else {
                match (is64, rela) {
                    (true, true) => 24,
                    (true, false) => 16,
                    (false, true) => 12,
                    (false, false) => 8,
                }
            };
            let sym_dynamic = secs
                .get(s.link as usize)
                .map(|l| l.typ == SHT_DYNSYM)
                .unwrap_or(false);
            if es < if is64 { 16 } else { 8 } {
                e.problem("a relocation table has an unexpected entry size");
                continue;
            }
            let room = MAX_RELOCS.saturating_sub(e.relocs.len());
            if file_range(b, s.off as u64, s.size as u64).is_none() || s.size / es > room {
                e.problem("a relocation table is truncated or too large to read");
            }
            let n = (s.size / es).min(room).min(b.len().saturating_sub(s.off) / es);
            for i in 0..n {
                let o = s.off + i * es;
                let Some((offset, info)) = (if is64 {
                    r.u64(o).zip(r.u64(o + 8))
                } else {
                    r.u32(o).map(u64::from).zip(r.u32(o + 4).map(u64::from))
                }) else {
                    break;
                };
                let (typ, symi) = if is64 {
                    ((info & 0xffff_ffff) as u32, (info >> 32) as usize)
                } else {
                    ((info & 0xff) as u32, (info >> 8) as usize)
                };
                let addend = if rela {
                    if is64 {
                        r.u64(o + 16).map(|v| v as i64)
                    } else {
                        r.u32(o + 8).map(|v| v as i32 as i64)
                    }
                } else {
                    // REL: the addend is stored at the relocated place.
                    e.vaddr_to_off(offset)
                        .and_then(|fo| r.word(fo, is64))
                        .map(|v| {
                            if is64 {
                                v as i64
                            } else {
                                v as u32 as i32 as i64
                            }
                        })
                }
                .unwrap_or(0);
                if offset >= MAX_ADDR {
                    e.problem("a relocation's address is impossible");
                    continue;
                }
                e.relocs.push(Reloc {
                    offset,
                    typ,
                    sym: (symi != 0).then_some(symi),
                    sym_dynamic,
                    addend,
                });
            }
        }

        e.read_dynamic(&r, is64);
        Some(e)
    }

    pub fn problem(&mut self, what: &str) {
        if self.problems.len() < 16 && !self.problems.iter().any(|p| p == what) {
            self.problems.push(what.to_string());
        }
    }

    fn read_segments(&mut self, r: &Rd, is64: bool, off: usize, es: usize, n: usize) {
        if off == 0 || n == 0 {
            return;
        }
        let want = if is64 { 56 } else { 32 };
        if es != want || n > 0xffff {
            self.problem("unexpected program header table");
            return;
        }
        self.headers[1] = (off as u64, (off as u64).saturating_add((n * es) as u64));
        for i in 0..n {
            let s = (|| {
                let o = off.checked_add(i * es)?;
                Some(if is64 {
                    Segment {
                        typ: r.u32(o)?,
                        flags: r.u32(o.checked_add(4)?)?,
                        off: r.u64(o.checked_add(8)?)?,
                        vaddr: r.u64(o.checked_add(16)?)?,
                        filesz: r.u64(o.checked_add(32)?)?,
                        memsz: r.u64(o.checked_add(40)?)?,
                    }
                } else {
                    Segment {
                        typ: r.u32(o)?,
                        off: r.u32(o.checked_add(4)?)? as u64,
                        vaddr: r.u32(o.checked_add(8)?)? as u64,
                        filesz: r.u32(o.checked_add(16)?)? as u64,
                        memsz: r.u32(o.checked_add(20)?)? as u64,
                        flags: r.u32(o.checked_add(24)?)?,
                    }
                })
            })();
            match s {
                Some(s)
                    if s.vaddr.saturating_add(s.memsz.max(s.filesz)) >= MAX_ADDR
                        || s.off.saturating_add(s.filesz) >= MAX_ADDR =>
                {
                    self.problem("a program header's address range is impossible")
                }
                Some(s) => self.segments.push(s),
                None => {
                    self.problem("the program header table is truncated");
                    break;
                }
            }
        }
    }

    fn read_sections(&mut self, r: &Rd, is64: bool, off: usize, es: usize, n: usize, names: usize) {
        if off == 0 || n == 0 {
            self.problem("no section headers");
            return;
        }
        let want = if is64 { 64 } else { 40 };
        let fits = n
            .checked_mul(es)
            .and_then(|x| x.checked_add(off))
            .is_some_and(|x| x <= r.b.len());
        if es != want || !fits || n > 1 << 20 {
            self.problem("the section headers are truncated or malformed");
            return;
        }
        let mut name_off = Vec::with_capacity(n);
        for i in 0..n {
            let o = off + i * es;
            let s = (|| {
                Some(if is64 {
                    Section {
                        name: String::new(),
                        typ: r.u32(o + 4)?,
                        flags: r.u64(o + 8)?,
                        addr: r.u64(o + 16)?,
                        off: r.u64(o + 24)? as usize,
                        size: r.u64(o + 32)? as usize,
                        link: r.u32(o + 40)?,
                        entsize: r.u64(o + 56)? as usize,
                    }
                } else {
                    Section {
                        name: String::new(),
                        typ: r.u32(o + 4)?,
                        flags: r.u32(o + 8)? as u64,
                        addr: r.u32(o + 12)? as u64,
                        off: r.u32(o + 16)? as usize,
                        size: r.u32(o + 20)? as usize,
                        link: r.u32(o + 24)?,
                        entsize: r.u32(o + 36)? as usize,
                    }
                })
            })();
            let Some(s) = s else { break };
            // An address range that wraps is nonsense; it would also make
            // every later `addr + size` unsafe.
            if s.addr.saturating_add(s.size as u64) >= MAX_ADDR || s.off as u64 >= MAX_ADDR {
                self.problem("a section's address range is impossible");
                name_off.push(0);
                self.sections.push(Section { addr: 0, size: 0, typ: SHT_NULL, ..s });
                continue;
            }
            name_off.push(r.u32(o).unwrap_or(0));
            self.sections.push(s);
        }
        if let Some(strsec) = self.sections.get(names).map(|s| s.off) {
            let mut total = 0usize;
            for (s, n) in self.sections.iter_mut().zip(name_off) {
                if total >= MAX_NAME_BYTES {
                    break;
                }
                if let Some(n) = strsec.checked_add(n as usize).and_then(|o| r.cstr(o)) {
                    total += n.len();
                    s.name = n;
                }
            }
        }
    }

    /// Needed libraries, search paths and init functions. The loader reads
    /// them through `PT_DYNAMIC`; so does this, and it reports a dynamic
    /// table that the section headers do not show.
    fn read_dynamic(&mut self, r: &Rd, is64: bool) {
        let seg = self.segments.iter().find(|s| s.typ == PT_DYNAMIC);
        let sec = self
            .sections
            .iter()
            .find(|s| s.typ == 6 || s.name == ".dynamic");
        let (off, size, link) = match (seg, sec) {
            (Some(p), s) => (p.off as usize, p.filesz as usize, s.map(|s| s.link)),
            (None, Some(s)) if s.typ != SHT_NOBITS => (s.off, s.size, Some(s.link)),
            _ => return,
        };
        let es = if is64 { 16 } else { 8 };
        let mut raw: Vec<(u64, u64)> = Vec::new();
        for i in 0..(size / es).min(100_001) {
            let Some(o) = off.checked_add(i * es) else { break };
            let (Some(tag), Some(val)) = (r.word(o, is64), r.word(o.saturating_add(es / 2), is64))
            else {
                self.problem("the dynamic section is truncated");
                break;
            };
            if tag == 0 {
                break;
            }
            raw.push((tag, val));
        }
        if raw.len() > 100_000 {
            self.problem("the dynamic section is too large to read");
        }
        let find = |t: u64| raw.iter().find(|x| x.0 == t).map(|x| x.1);
        // Tables the loader uses must be the ones the section headers name.
        if !self.sections.is_empty() {
            // (table, its size tag, section types); an empty table needs none.
            for (tag, size, types) in [
                (6u64, None, &[SHT_DYNSYM][..]),
                (7, Some(8), &[SHT_RELA][..]),
                (17, Some(18), &[SHT_REL][..]),
                (23, Some(2), &[SHT_RELA, SHT_REL][..]),
                (36, Some(35), &[SHT_RELR][..]),
            ] {
                if let Some(a) = find(tag).filter(|_| size.and_then(find) != Some(0)) {
                    let shown = self.sections.iter().any(|s| {
                        types.contains(&s.typ)
                            && a >= s.addr
                            && a < s.addr.saturating_add((s.size as u64).max(1))
                    });
                    if !shown {
                        self.problem("a dynamic table has no section header");
                    }
                }
            }
        }
        let stroff = find(5)
            .and_then(|a| self.load_offset(a).or_else(|| self.vaddr_to_off(a)))
            .or_else(|| self.sections.get(link? as usize).map(|s| s.off));
        let mut total = 0usize;
        for (tag, val) in &raw {
            let mut str_at = || {
                if total >= MAX_NAME_BYTES {
                    return None;
                }
                let s = stroff
                    .and_then(|so| so.checked_add(*val as usize))
                    .and_then(|o| r.cstr(o))?;
                total += s.len();
                Some(s)
            };
            match tag {
                1 => self.needed.extend(str_at()),
                14 => self.soname = str_at(),
                15 => self.rpath = str_at(),
                29 => self.runpath = str_at(),
                12 | 13 => self.init_fini.push(*val),
                _ => {}
            }
        }
        if self.needed.len() > 10_000 {
            self.needed.truncate(10_000);
            self.problem("too many needed libraries");
        }
    }

    /// File offset of a virtual address as the loader maps it.
    pub fn load_offset(&self, a: u64) -> Option<usize> {
        self.segments
            .iter()
            .filter(|s| s.typ == PT_LOAD)
            .find(|s| a >= s.vaddr && a - s.vaddr < s.filesz)
            .and_then(|s| s.off.checked_add(a - s.vaddr))
            .map(|o| o as usize)
    }

    /// File offset of a virtual address, through the allocated sections.
    pub fn vaddr_to_off(&self, a: u64) -> Option<usize> {
        self.sections
            .iter()
            .filter(|s| s.flags & SHF_ALLOC != 0 && s.typ != SHT_NOBITS && s.addr != 0)
            .find(|s| a >= s.addr && a - s.addr < s.size as u64)
            .and_then(|s| s.off.checked_add((a - s.addr) as usize))
    }

    /// Data of a section, or empty when out of bounds or `NOBITS`.
    pub fn data<'a>(&self, b: &'a [u8], s: &Section) -> &'a [u8] {
        if s.typ == SHT_NOBITS {
            return &[];
        }
        b.get(s.off..s.off.saturating_add(s.size)).unwrap_or(&[])
    }

    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name == name)
    }

    /// Executable sections that lie inside the file, with their data.
    pub fn exec_sections<'a>(
        &'a self,
        b: &'a [u8],
    ) -> impl Iterator<Item = (&'a Section, &'a [u8])> + 'a {
        self.sections
            .iter()
            .filter(|s| s.typ == SHT_PROGBITS && s.flags & SHF_EXECINSTR != 0)
            .filter_map(move |s| Some((s, b.get(s.off..s.off.checked_add(s.size)?)?)))
    }

    /// The symbol a relocation names, if any.
    pub fn reloc_symbol(&self, r: &Reloc) -> Option<&Symbol> {
        let i = r.sym?;
        if r.sym_dynamic {
            self.dynsym.get(i)
        } else {
            self.symtab.get(i)
        }
    }

    pub fn is_irelative(&self, typ: u32) -> bool {
        if self.bitness == 64 {
            typ == R_X86_64_IRELATIVE
        } else {
            typ == R_386_IRELATIVE
        }
    }

    pub fn is_relative(&self, typ: u32) -> bool {
        if self.bitness == 64 {
            typ == R_X86_64_RELATIVE
        } else {
            typ == R_386_RELATIVE
        }
    }

    /// Relocation types whose value is the address of a symbol (data
    /// pointers, GOT entries, PLT slots).
    pub fn is_symbol_address(&self, typ: u32) -> bool {
        if self.bitness == 64 {
            matches!(typ, R_X86_64_64 | R_X86_64_GLOB_DAT | R_X86_64_JUMP_SLOT)
        } else {
            matches!(typ, R_386_32 | R_386_GLOB_DAT | R_386_JMP_SLOT)
        }
    }
}
