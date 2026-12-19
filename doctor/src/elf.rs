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
    fn cstr(&self, o: usize) -> Option<String> {
        let s = self.b.get(o..)?;
        let end = s.iter().position(|c| *c == 0)?;
        Some(String::from_utf8_lossy(&s[..end]).into_owned())
    }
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

        // Program interpreter from PT_INTERP (works without section headers).
        for i in 0..phnum {
            let o = phoff.checked_add(i.checked_mul(phentsize)?)?;
            if r.u32(o)? == 3 {
                let (off, sz) = if is64 {
                    (r.u64(o + 8)? as usize, r.u64(o + 32)? as usize)
                } else {
                    (r.u32(o + 4)? as usize, r.u32(o + 16)? as usize)
                };
                if let Some(s) = b.get(off..off.saturating_add(sz)) {
                    let end = s.iter().position(|c| *c == 0).unwrap_or(s.len());
                    e.interp = Some(String::from_utf8_lossy(&s[..end]).into_owned());
                }
            }
        }

        for i in 0..shnum {
            let o = shoff.checked_add(i.checked_mul(shentsize)?)?;
            let s = if is64 {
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
            };
            e.sections.push(s);
        }
        // Section names.
        let names_off: Vec<u32> = (0..e.sections.len())
            .map(|i| r.u32(shoff + i * shentsize).unwrap_or(0))
            .collect();
        if let Some(strsec) = e.sections.get(shstrndx).cloned() {
            for (i, s) in e.sections.iter_mut().enumerate() {
                if let Some(n) = strsec
                    .off
                    .checked_add(names_off[i] as usize)
                    .and_then(|o| r.cstr(o))
                {
                    s.name = n;
                }
            }
        }

        // Symbols.
        let secs = e.sections.clone();
        for s in secs
            .iter()
            .filter(|s| s.typ == SHT_SYMTAB || s.typ == SHT_DYNSYM)
        {
            let Some(strtab) = secs.get(s.link as usize) else {
                continue;
            };
            let es = if s.entsize == 0 {
                if is64 {
                    24
                } else {
                    16
                }
            } else {
                s.entsize
            };
            let n = (s.size / es).min(4_000_000);
            let dynamic = s.typ == SHT_DYNSYM;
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
                    let name = r
                        .cstr(strtab.off.checked_add(name as usize)?)
                        .unwrap_or_default();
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
            for i in 0..(s.size / es).min(8_000_000) {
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
                e.relocs.push(Reloc {
                    offset,
                    typ,
                    sym: (symi != 0).then_some(symi),
                    sym_dynamic,
                    addend,
                });
            }
        }

        // Dynamic section.
        if let Some(d) = secs.iter().find(|s| s.name == ".dynamic" || s.typ == 6) {
            let es = if is64 { 16 } else { 8 };
            let mut strtab_addr = None;
            let mut raw: Vec<(u64, u64)> = Vec::new();
            for i in 0..(d.size / es).min(100_000) {
                let o = d.off + i * es;
                let (Some(tag), Some(val)) = (r.word(o, is64), r.word(o + es / 2, is64)) else {
                    break;
                };
                if tag == 0 {
                    break;
                }
                if tag == 5 {
                    strtab_addr = Some(val);
                }
                raw.push((tag, val));
            }
            let stroff = strtab_addr
                .and_then(|a| e.vaddr_to_off(a))
                .or_else(|| secs.get(d.link as usize).map(|s| s.off));
            for (tag, val) in raw {
                let str_at = || {
                    stroff
                        .and_then(|so| so.checked_add(val as usize))
                        .and_then(|o| r.cstr(o))
                };
                match tag {
                    1 => e.needed.extend(str_at()),
                    14 => e.soname = str_at(),
                    15 => e.rpath = str_at(),
                    29 => e.runpath = str_at(),
                    12 | 13 => e.init_fini.push(val),
                    _ => {}
                }
            }
        }
        Some(e)
    }

    /// File offset of a virtual address, through the allocated sections.
    pub fn vaddr_to_off(&self, a: u64) -> Option<usize> {
        self.sections
            .iter()
            .filter(|s| s.flags & SHF_ALLOC != 0 && s.typ != SHT_NOBITS && s.addr != 0)
            .find(|s| a >= s.addr && a < s.addr + s.size as u64)
            .map(|s| s.off + (a - s.addr) as usize)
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

    /// Executable sections with their data.
    pub fn exec_sections<'a>(
        &'a self,
        b: &'a [u8],
    ) -> impl Iterator<Item = (&'a Section, &'a [u8])> + 'a {
        self.sections
            .iter()
            .filter(|s| {
                s.typ == SHT_PROGBITS
                    && s.flags & SHF_EXECINSTR != 0
                    && s.off.checked_add(s.size).is_some_and(|e| e <= b.len())
            })
            .map(move |s| (s, &b[s.off..s.off + s.size]))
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
