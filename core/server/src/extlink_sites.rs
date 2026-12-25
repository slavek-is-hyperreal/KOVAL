//! Call sites of named functions in an x86-64 ELF file, for the link layer
//! of SWARog Ext (`extlink`). For each symbol `s` it finds the calls that
//! reach the replacement (`__wrap_s`, linked with `--wrap=s`) and the calls
//! that still reach the original: through its PLT entry, through its GOT
//! slot (`-fno-plt`) or directly, when the file defines `s` itself (`--wrap`
//! does not redirect references inside the object file that defines the
//! symbol). Tail calls (`jmp`) count as calls. Runs on the host (in the
//! child process of `isaguard`), on the returned binaries.
//!
//! What it cannot say: without a symbol table (a stripped file) the
//! replacement cannot be found by name, so `stripped` is set and only the
//! original's calls are listed; a file with `problems` was not read in full,
//! so its list may lack calls. Calls through a pointer are never listed.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use swarog_doctor::{analyze, elf};

/// Sites listed per symbol and kind (all are counted).
pub const SITES_MAX: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub address: String,
    /// The function that contains the call, when the file names it.
    pub function: Option<String>,
    /// `direct`, `plt` or `got`.
    pub via: Cow<'static, str>,
}

/// What is known about the code of a replacement in one returned file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplacementCode {
    /// Byte for byte the code in the oracle's driver, as the build VM
    /// returned that driver.
    SameAsDriver,
    /// The symbol table names no replacement (its name may have been removed).
    NotNamed,
    /// No symbol table, or the file cannot be read in full: nobody knows
    /// whether the replacement is there.
    NotCompared,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolSites {
    pub symbol: String,
    /// Calls of `__wrap_<symbol>`.
    pub redirected: usize,
    pub redirected_sites: Vec<Site>,
    /// Calls that still reach the original.
    pub original: usize,
    pub original_sites: Vec<Site>,
    /// The symbol is undefined in `.dynsym` (taken from a shared library).
    pub imported: bool,
    /// The file defines the symbol itself.
    pub defined: bool,
    /// The file defines `__wrap_<symbol>` (in `.symtab`).
    pub wrapper_defined: bool,
    /// Of a `replace` rule only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement_code: Option<ReplacementCode>,
}

impl SymbolSites {
    /// Whether the file has to do with the symbol, as far as is known.
    pub fn used(&self) -> bool {
        self.redirected + self.original > 0 || self.imported || self.defined
    }
}

/// Machine code of a function: its size and SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Code {
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileSites {
    /// No `.symtab`.
    pub stripped: bool,
    pub symbols: Vec<SymbolSites>,
    /// Code of the functions named `__wrap_<symbol>`, by symbol: one, unless
    /// the file has two that differ (no more are kept). Size 0: not readable.
    pub wrapper_code: BTreeMap<String, BTreeSet<Code>>,
    /// Why the file is not read in full (`swarog_doctor::code::view`).
    pub problems: Vec<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    Wrapper,
    Original,
}

/// The sites in the x86-64 program or library `e`, parsed from `b`.
pub fn analyze_elf(e: &elf::Elf, b: &[u8], symbols: &[&str]) -> FileSites {
    let view = swarog_doctor::code::view(e, b);
    let mut out = FileSites {
        stripped: e.symtab.is_empty(),
        problems: view.problems.clone(),
        symbols: symbols.iter().map(|s| SymbolSites { symbol: s.to_string(), ..Default::default() }).collect(),
        ..Default::default()
    };
    let index: HashMap<&str, usize> = symbols.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    let is_func = |s: &elf::Symbol| s.defined && s.value != 0 && (s.typ == elf::STT_FUNC || s.typ == elf::STT_GNU_IFUNC);
    // Addresses that are a symbol's replacement or its definition here.
    let mut targets: HashMap<u64, (usize, Kind)> = HashMap::new();
    for s in e.symtab.iter().chain(e.dynsym.iter()) {
        if let Some(&k) = index.get(s.name.as_str()) {
            if is_func(s) {
                out.symbols[k].defined = true;
                targets.insert(s.value, (k, Kind::Original));
            } else if s.dynamic && !s.defined {
                out.symbols[k].imported = true;
            }
        } else if let Some(&k) = s.name.strip_prefix("__wrap_").and_then(|n| index.get(n)) {
            if is_func(s) && !s.dynamic {
                out.symbols[k].wrapper_defined = true;
                targets.insert(s.value, (k, Kind::Wrapper));
                let code = e.vaddr_to_off(s.value).and_then(|o| b.get(o..o.checked_add(s.size as usize)?));
                let code = code.unwrap_or_default();
                let codes = out.wrapper_code.entry(symbols[k].to_string()).or_default();
                if codes.len() < 2 {
                    codes.insert(Code { size: code.len() as u64, sha256: format!("{:x}", Sha256::digest(code)) });
                }
            }
        }
    }
    // GOT slots of the symbols (JUMP_SLOT for PLT calls, GLOB_DAT for -fno-plt).
    let mut got: HashMap<u64, usize> = HashMap::new();
    for r in &e.relocs {
        if !matches!(r.typ, elf::R_X86_64_JUMP_SLOT | elf::R_X86_64_GLOB_DAT) {
            continue;
        }
        if let Some(&k) = e.reloc_symbol(r).and_then(|s| index.get(s.name.as_str())) {
            got.insert(r.offset, k);
        }
    }
    let is_plt = |name: &str| name.starts_with(".plt");
    let mut ins = Instruction::default();
    // PLT entries: the jump through a GOT slot inside the entry (16 bytes;
    // an IBT entry starts with endbr64, a lazy one is followed by push/jmp).
    let mut plt_jumps: Vec<(u64, usize)> = Vec::new();
    let mut plt_ranges: Vec<(u64, u64)> = Vec::new();
    for (s, code) in e.exec_sections(b).filter(|(s, _)| is_plt(&s.name)) {
        plt_ranges.push((s.addr, s.addr + s.size as u64));
        let mut d = Decoder::with_ip(64, code, s.addr, DecoderOptions::NONE);
        while d.can_decode() {
            d.decode_out(&mut ins);
            if ins.flow_control() == FlowControl::IndirectBranch && ins.is_ip_rel_memory_operand() {
                if let Some(&k) = got.get(&ins.ip_rel_memory_address()) {
                    plt_jumps.push((ins.ip(), k));
                }
            }
        }
    }
    plt_jumps.sort();
    let plt_entry = |t: u64| -> Option<usize> {
        if !plt_ranges.iter().any(|(a, z)| t >= *a && t < *z) {
            return None;
        }
        let i = plt_jumps.partition_point(|(ip, _)| *ip < t);
        plt_jumps.get(i).filter(|(ip, _)| ip - t < 16).map(|(_, k)| *k)
    };
    let funcs = analyze::functions(e, b, &view.ranges);
    let name_at = |a: u64| -> Option<String> {
        let i = funcs.partition_point(|f| f.start <= a);
        (i > 0 && a < funcs[i - 1].end).then(|| funcs[i - 1].names.first().map(|n| analyze::demangle(n))).flatten()
    };
    for (s, code) in e.exec_sections(b).filter(|(s, _)| !is_plt(&s.name)) {
        let mut d = Decoder::with_ip(64, code, s.addr, DecoderOptions::NONE);
        while d.can_decode() {
            d.decode_out(&mut ins);
            let fc = ins.flow_control();
            let hit = match fc {
                FlowControl::Call | FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch
                    if matches!(ins.op0_kind(), OpKind::NearBranch32 | OpKind::NearBranch64) =>
                {
                    let t = ins.near_branch_target();
                    match targets.get(&t) {
                        Some(&(k, kind)) => Some((k, kind, "direct")),
                        None => plt_entry(t).map(|k| (k, Kind::Original, "plt")),
                    }
                }
                FlowControl::IndirectCall | FlowControl::IndirectBranch if ins.is_ip_rel_memory_operand() => {
                    got.get(&ins.ip_rel_memory_address()).map(|&k| (k, Kind::Original, "got"))
                }
                _ => None,
            };
            let Some((k, kind, via)) = hit else { continue };
            // A jump inside the function itself (a loop in the definition) is no call.
            if via == "direct" && matches!(fc, FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch) && name_at(ins.ip()) == name_at(ins.near_branch_target()) {
                continue;
            }
            let site = || Site { address: format!("{:#x}", ins.ip()), function: name_at(ins.ip()), via: via.into() };
            let r = &mut out.symbols[k];
            let (n, list) = match kind {
                Kind::Wrapper => (&mut r.redirected, &mut r.redirected_sites),
                Kind::Original => (&mut r.original, &mut r.original_sites),
            };
            *n += 1;
            if list.len() < SITES_MAX {
                list.push(site());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_elf(b: &[u8], symbols: &[&str]) -> Option<FileSites> {
        elf::Elf::parse(b).map(|e| super::analyze_elf(&e, b, symbols))
    }

    /// A program compiled on this machine with cc, when there is one: calls
    /// of memcmp through the PLT, of a local function, and with --wrap.
    fn build(dir: &std::path::Path, name: &str, files: &[(&str, &str)], flags: &[&str]) -> Option<Vec<u8>> {
        let mut args: Vec<String> = Vec::new();
        for (n, text) in files {
            std::fs::write(dir.join(n), text).unwrap();
            args.push(dir.join(n).to_string_lossy().to_string());
        }
        let out = dir.join(name);
        let st = std::process::Command::new("cc")
            .args(["-O1", "-fno-builtin", "-fno-inline"])
            .args(flags)
            .args(&args)
            .arg("-o")
            .arg(&out)
            .status()
            .ok()?;
        st.success().then(|| std::fs::read(&out).unwrap())
    }

    const MAIN: &str = "int memcmp(const void *, const void *, unsigned long);\n\
        int use(const char *a, const char *b) { return memcmp(a, b, 3); }\n\
        int main(int c, char **v) { return use(v[0], v[0] + c) + memcmp(v[0], \"x\", 1); }\n";
    const WRAP: &str = "__attribute__((visibility(\"hidden\"))) int __wrap_memcmp(const void *a, const void *b, unsigned long n) { return n == 99 ? *(const char *)a : 0; }\n";
    const OWN: &str = "int bcmp(const void *a, const void *b, unsigned long n) { const char *x = a, *y = b; while (n--) if (*x++ != *y++) return 1; return 0; }\n\
        int same_object(const char *a) { return bcmp(a, \"y\", 1); }\n";

    #[test]
    fn test_sites_in_a_compiled_program() {
        let dir = std::env::temp_dir().join(format!("koval_xl_sites_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let Some(plain) = build(&dir, "plain", &[("m.c", MAIN)], &[]) else {
            eprintln!("skipped: no working cc");
            return;
        };
        let syms = ["memcmp", "bcmp"];
        let p = analyze_elf(&plain, &syms).expect("x86-64 ELF");
        let m = &p.symbols[0];
        assert!(m.imported && !m.defined && !m.wrapper_defined, "{:?}", m);
        assert_eq!((m.original, m.redirected), (2, 0), "{:?}", m);
        assert!(m.original_sites.iter().all(|s| s.via == "plt" || s.via == "got"), "{:?}", m);
        assert!(m.original_sites.iter().any(|s| s.function.as_deref() == Some("use")), "{:?}", m);
        assert!(p.wrapper_code.is_empty());

        let wrapped = build(&dir, "wrapped", &[("m.c", MAIN), ("w.c", WRAP), ("o.c", OWN)], &["-Wl,--wrap=memcmp", "-Wl,--wrap=bcmp"]).unwrap();
        let w = analyze_elf(&wrapped, &syms).unwrap();
        let (m, b) = (&w.symbols[0], &w.symbols[1]);
        assert!(!m.imported && m.wrapper_defined, "{:?}", m);
        assert_eq!((m.original, m.redirected), (0, 2), "{:?}", m);
        assert!(m.redirected_sites.iter().all(|s| s.via == "direct"));
        assert!(w.wrapper_code["memcmp"].iter().all(|c| c.size > 0), "{:?}", w.wrapper_code);
        assert!(w.problems.is_empty(), "{:?}", w.problems);
        // bcmp is defined in o.c and called there: --wrap cannot reach that call.
        assert!(b.defined && !b.wrapper_defined, "{:?}", b);
        assert_eq!((b.original, b.redirected), (1, 0), "{:?}", b);
        assert_eq!(b.original_sites[0].function.as_deref(), Some("same_object"));

        // -fno-plt: the call goes through the GOT slot.
        let noplt = build(&dir, "noplt", &[("m.c", MAIN)], &["-fno-plt"]).unwrap();
        let n = analyze_elf(&noplt, &syms).unwrap();
        assert_eq!(n.symbols[0].original, 2, "{:?}", n.symbols[0]);
        assert!(n.symbols[0].original_sites.iter().all(|s| s.via == "got"), "{:?}", n.symbols[0]);

        // Stripped: no wrapper by name, the imported calls still show.
        let st = std::process::Command::new("strip").arg(dir.join("plain")).status();
        if st.is_ok_and(|s| s.success()) {
            let s = analyze_elf(&std::fs::read(dir.join("plain")).unwrap(), &syms).unwrap();
            assert!(s.stripped && s.problems.is_empty(), "{:?}", s.problems);
            assert_eq!(s.symbols[0].original, 2, "{:?}", s.symbols[0]);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_not_elf() {
        assert!(analyze_elf(b"#!/bin/sh\necho hi\n", &["memcmp"]).is_none());
        assert!(analyze_elf(&[0x7f, b'E', b'L', b'F'], &["memcmp"]).is_none());
    }
}
