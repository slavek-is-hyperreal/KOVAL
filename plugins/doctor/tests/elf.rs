//! Hostile and unusual ELF files: whatever cannot be read must be listed (and
//! nothing there called `guarded` or clean), and damage must never panic.

use std::path::{Path, PathBuf};
use std::process::Command;
use swarog_doctor::analyze::{analyze, FileAnalysis};
use swarog_doctor::elf::Elf;

const PROGRAM: &str = r#"
#include <immintrin.h>
__attribute__((noinline, target("avx2"))) static void avx2(int *a) {
    __m256i v = _mm256_loadu_si256((const __m256i *)a);
    _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));
}
static int a[8];
int main(void) { if (__builtin_cpu_supports("avx2")) avx2(a); return a[0]; }
"#;

/// An ifunc: in a static file, an `IRELATIVE` relocation.
const IFUNC: &str = r#"
#include <immintrin.h>
__attribute__((noinline, target("avx2"))) static void avx2(int *a) {
    __m256i v = _mm256_loadu_si256((const __m256i *)a);
    _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));
}
static void base(int *a) { a[0]++; }
static void (*resolve(void))(int *) {
    __builtin_cpu_init();
    return __builtin_cpu_supports("avx2") ? avx2 : base;
}
void add(int *) __attribute__((ifunc("resolve")));
static int a[8];
int main(void) { add(a); return a[0]; }
"#;

fn compile(name: &str, args: &[&str]) -> (PathBuf, Vec<u8>) {
    compile_source(name, PROGRAM, args)
}

fn compile_source(name: &str, source: &str, args: &[&str]) -> (PathBuf, Vec<u8>) {
    let d = std::env::temp_dir().join(format!("swarog-elf-{}-{}", name, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("t.c"), source).unwrap();
    let out = d.join(name);
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let st = Command::new(cc)
        .current_dir(&d)
        .arg("-O2")
        .args(args)
        .args(["t.c", "-o"])
        .arg(&out)
        .status()
        .expect("a C compiler");
    assert!(st.success(), "compile {name}");
    let b = std::fs::read(&out).unwrap();
    (out, b)
}

fn flags() -> Vec<String> {
    swarog_doctor::isa::cpu_flags("ivybridge").unwrap()
}

fn analysis(b: &[u8]) -> Option<FileAnalysis> {
    let e = Elf::parse(b)?;
    let rules = swarog_doctor::rules::builtin();
    Some(analyze(b, &e, &flags(), &rules, &mut Default::default()))
}

fn exit_of(path: &Path, b: &[u8]) -> i32 {
    std::fs::write(path, b).unwrap();
    Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args(["doctor", "--target", "ivybridge", "--no-closure"])
        .arg(path)
        .output()
        .unwrap()
        .status
        .code()
        .expect("no signal")
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn u16_at(b: &[u8], o: usize) -> usize {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) as usize
}
fn put(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// File offset of the header of the section called `name`.
fn section_header(b: &[u8], name: &str) -> usize {
    let e = Elf::parse(b).unwrap();
    let i = e.sections.iter().position(|s| s.name == name).unwrap();
    u64_at(b, 40) as usize + i * 64
}

/// The good file: one proven site, fully analysed, exit 0.
fn good(name: &str) -> (PathBuf, Vec<u8>) {
    let (p, b) = compile(name, &[]);
    let a = analysis(&b).unwrap();
    assert!(a.not_analysed.is_empty(), "{:?}", a.not_analysed);
    assert!(a.counts.guarded > 0 && a.counts.unknown == 0, "{:?}", a.counts);
    assert_eq!(exit_of(&p, &b), 0);
    (p, b)
}

/// Damaged so that something cannot be read: said so, nothing proven, the
/// AVX2 code still found, exit 3.
fn not_clean(p: &Path, b: &[u8], why: &str) {
    let a = analysis(b).unwrap();
    assert!(
        a.not_analysed.iter().any(|x| x.contains(why)),
        "{why}: {:?}",
        a.not_analysed
    );
    assert_eq!(a.counts.guarded, 0, "{why}: {:?}", a.counts);
    assert!(a.outside > 0, "{why}: the AVX2 code is still there");
    assert_eq!(exit_of(p, b), 3, "{why}");
}

#[test]
fn without_section_headers_the_segments_are_read() {
    let (p, mut b) = good("nosections");
    put(&mut b, 40, 0);
    b[60..64].fill(0);
    not_clean(&p, &b, "no section headers");
}

#[test]
fn a_section_past_the_end_of_the_file() {
    let (p, mut b) = good("pasteof");
    let h = section_header(&b, ".text");
    put(&mut b, h + 32, 1 << 30);
    not_clean(&p, &b, "past the end of the file");
}

#[test]
fn sections_that_disagree_with_the_program_headers() {
    // The header shows other bytes than the loader maps at that address.
    let (p, mut b) = good("mismatch");
    let h = section_header(&b, ".text");
    let off = u64_at(&b, h + 24);
    // The section before reaches up to it, whatever the linker's padding:
    // what no section covers then starts where the wrong section does, the
    // case in which the wrong bytes could be taken for the loaded ones.
    let addr = u64_at(&b, h + 16);
    let before = Elf::parse(&b)
        .unwrap()
        .sections
        .iter()
        .filter(|s| s.flags & 2 != 0 && s.size > 0 && s.addr < addr)
        .max_by_key(|s| s.addr)
        .unwrap()
        .clone();
    let hb = section_header(&b, &before.name);
    put(&mut b, hb + 32, addr - before.addr);
    // Where the sites are in the undamaged file: what is loaded is read, so
    // they stay there whatever the section header shows.
    let sites = |b: &[u8]| -> std::collections::BTreeSet<String> {
        let a = analysis(b).unwrap();
        a.functions
            .iter()
            .flat_map(|f| &f.sites)
            .flat_map(|s| s.addresses.clone())
            .collect()
    };
    let good = sites(&b);
    for shift in [1, 16, 64] {
        put(&mut b, h + 24, off - shift);
        not_clean(&p, &b, "not where the program headers load it");
        let found = sites(&b);
        assert!(good.is_subset(&found), "shift {shift}: {good:?} {found:?}");
    }
}

#[test]
fn executable_bytes_in_no_section() {
    // `.text` claims to be shorter: the rest, the AVX2 function among it,
    // is still loaded and executable.
    let (p, mut b) = good("gap");
    let h = section_header(&b, ".text");
    put(&mut b, h + 32, 16);
    not_clean(&p, &b, "belong to no section");
}

#[test]
fn a_section_marked_as_data_that_holds_code() {
    let (p, mut b) = good("notexec");
    let h = section_header(&b, ".text");
    put(&mut b, h + 8, 2); // SHF_ALLOC alone
    let a = analysis(&b).unwrap();
    assert!(
        a.not_analysed.iter().any(|x| x.contains("not marked executable")),
        "{:?}",
        a.not_analysed
    );
    assert_eq!(exit_of(&p, &b), 3);
}

#[test]
fn an_executable_section_of_another_type() {
    let (_, mut b) = good("odd-type");
    let before = analysis(&b).unwrap().outside;
    let h = section_header(&b, ".text");
    b[h + 4..h + 8].copy_from_slice(&0x6000_0000u32.to_le_bytes());
    assert_eq!(analysis(&b).unwrap().outside, before);
}

/// A table that cannot be read in full may hide a reference, so nothing is
/// proven.
#[test]
fn truncated_tables() {
    for name in [".symtab", ".rela.dyn"] {
        let (p, mut b) = good(&format!("truncated{name}"));
        let h = section_header(&b, name);
        put(&mut b, h + 32, 24 << 32);
        not_clean(&p, &b, "truncated or too large");
    }
}

#[test]
fn an_object_file_is_listed_and_never_guarded() {
    let (p, b) = compile("object.o", &["-c"]);
    let a = analysis(&b).unwrap();
    assert!(a.outside > 0);
    assert_eq!(a.counts.guarded, 0, "{:?}", a.counts);
    let reason = a.functions[0].sites[0].reason.as_ref().unwrap();
    assert_eq!(reason.code, "relocatable_object");
    assert_eq!(exit_of(&p, &b), 1);
}

#[test]
fn a_static_library_is_not_analysed() {
    let (p, _) = good("archive");
    assert_eq!(exit_of(&p, b"!<arch>\nsomething"), 3);
}

#[test]
fn a_32_bit_or_foreign_machine_is_not_proven() {
    // x32: x86 code this reader does not decode.
    let (p, mut b) = good("x32");
    b[4] = 1;
    assert_ne!(exit_of(&p, &b), 0);
}

/// Random damage to the headers and the tables, and truncations: no panic.
fn damage(name: &str, whole: &[u8], rounds: usize) {
    let shoff = u64_at(whole, 40) as usize;
    let shnum = u16_at(whole, 60);
    let e = Elf::parse(whole).unwrap();
    // The regions the reader trusts most.
    let mut hot: Vec<(usize, usize)> = vec![(16, 64), (64, 64 * 16)];
    hot.push((shoff, shoff + shnum * 64));
    for s in &e.sections {
        let table = matches!(s.typ, 2 | 4 | 6 | 9 | 11)
            || matches!(s.name.as_str(), ".eh_frame" | ".gcc_except_table");
        if table && s.size > 0 {
            hot.push((s.off, s.off + s.size));
        }
    }
    hot.retain(|r| r.0 < r.1.min(whole.len()));
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..rounds {
        let mut x = whole.to_vec();
        for _ in 0..1 + rnd() % 8 {
            let (lo, hi) = hot[rnd() as usize % hot.len()];
            let at = lo + rnd() as usize % (hi.min(x.len()) - lo);
            match rnd() % 4 {
                0 => x[at] ^= 1 << (rnd() % 8),
                1 => x[at] = rnd() as u8,
                _ => {
                    let v = [0, 1, u64::MAX, i64::MAX as u64, 1 << 32, x.len() as u64 - 1]
                        [rnd() as usize % 6];
                    let at = (at & !7).min(x.len() - 8);
                    put(&mut x, at, v);
                }
            }
        }
        if i % 17 == 0 {
            x.truncate(64 + rnd() as usize % (x.len() - 64));
        }
        eprintln_on_panic(name, i, || {
            let _ = analysis(&x);
        });
    }
}

/// Says which round of which file panicked.
fn eprintln_on_panic(name: &str, round: usize, f: impl FnOnce()) {
    struct Say<'a>(&'a str, usize);
    impl Drop for Say<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("{}, round {}", self.0, self.1);
            }
        }
    }
    let _say = Say(name, round);
    f();
}

/// Small files of the kinds the reader treats differently.
#[test]
fn damaged_files_never_panic() {
    // A static file without the C library: fixed addresses.
    let small = &["-static", "-nostartfiles", "-Wl,-e,main"][..];
    for (name, source, args) in [
        ("fuzz-pie", PROGRAM, &[][..]),
        ("fuzz-ifunc", IFUNC, &[][..]),
        ("fuzz-static-small", IFUNC, small),
        ("fuzz-object", PROGRAM, &["-c"][..]),
    ] {
        let t = std::time::Instant::now();
        damage(name, &compile_source(name, source, args).1, 60);
        eprintln!("{name}: {:?}", t.elapsed());
    }
}

/// The same with more rounds, and a whole static C library. Slow in a debug
/// build: run with `cargo test --release -p swarog-doctor --test elf -- --ignored`.
#[test]
#[ignore]
fn damaged_files_never_panic_long() {
    for (name, source, args, rounds) in [
        ("long-pie", PROGRAM, &[][..], 1000),
        ("long-ifunc", IFUNC, &[][..], 1000),
        ("long-object", PROGRAM, &["-c"][..], 1000),
        ("long-static", PROGRAM, &["-static"][..], 20),
        ("long-static-ifunc", IFUNC, &["-static"][..], 20),
    ] {
        damage(name, &compile_source(name, source, args).1, rounds);
    }
}

/// Far more symbols and sections than a linker writes: refused or analysed,
/// in reasonable time.
#[test]
fn many_sections_and_segments() {
    let (p, b) = good("many");
    // 200,000 copies of `.text`'s header, appended as the section table.
    let shoff = u64_at(&b, 40) as usize;
    let n = u16_at(&b, 60);
    let text = section_header(&b, ".text");
    let mut x = b.clone();
    let table = x.len();
    x.extend_from_slice(&b[shoff..shoff + n * 64]);
    for _ in 0..200_000 {
        x.extend_from_slice(&b[text..text + 64]);
    }
    put(&mut x, 40, table as u64);
    // Extended numbering: the count is in section 0.
    x[60..62].fill(0);
    put(&mut x, table + 32, (n + 200_000) as u64);
    let start = std::time::Instant::now();
    not_clean(&p, &x, "too many segments or sections");
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

/// A direct branch into executable bytes declared as data.
#[test]
fn branch_into_data_of_an_executable_segment() {
    let source = r#"
    __asm__(".section .rodata\nhidden: .byte 0xc5,0xfd,0xfe,0xc0,0xc3\n.text\n");
    int main(void) { __asm__ volatile("call hidden"); return 0; }
    "#;
    let (_, b) = compile_source(
        "stray",
        source,
        &["-Wl,-z,noseparate-code", "-no-pie"],
    );
    let a = analysis(&b).unwrap();
    assert!(
        a.not_analysed.iter().any(|x| x.contains("branches to")),
        "{:?}",
        a.not_analysed
    );
}

/// Without the C library: a debug build takes minutes to analyse a whole one.
const STATIC_PIE: &[&str] = &["-fPIE", "-static-pie", "-nostartfiles", "-Wl,-e,main"];

/// Code from address 0 (the ELF header in the executable segment): no
/// instruction that is not a branch may count as a branch to it.
#[test]
fn an_executable_segment_at_address_zero() {
    for (name, args) in [
        ("zero-pie", &["-fPIE", "-pie", "-Wl,-z,noseparate-code"][..]),
        (
            "zero-so",
            &["-fPIC", "-shared", "-Wl,-z,noseparate-code"][..],
        ),
        ("static-pie", STATIC_PIE),
    ] {
        let (_, b) = compile(name, args);
        let a = analysis(&b).unwrap();
        assert!(a.not_analysed.is_empty(), "{name}: {:?}", a.not_analysed);
    }
    let (_, b) = compile_source("static-pie-ifunc", IFUNC, STATIC_PIE);
    let a = analysis(&b).unwrap();
    assert!(a.not_analysed.is_empty(), "{:?}", a.not_analysed);
}

/// Random damage to the code and the data it works on: the decoder and the
/// flow analysis see instructions no compiler writes. No panic.
fn damage_code(name: &str, whole: &[u8], rounds: usize, seed: u64) {
    let e = Elf::parse(whole).unwrap();
    let regions: Vec<(usize, usize)> = e
        .sections
        .iter()
        .filter(|s| {
            s.flags & 4 != 0
                || matches!(s.name.as_str(), ".rodata" | ".data" | ".data.rel.ro" | ".got")
        })
        .filter(|s| s.typ != 8 && s.size > 0 && s.off + s.size <= whole.len())
        .map(|s| (s.off, s.off + s.size))
        .collect();
    let code: Vec<(usize, usize)> = e
        .sections
        .iter()
        .filter(|s| s.name == ".text" && s.off + s.size <= whole.len())
        .map(|s| (s.off, s.off + s.size))
        .collect();
    let mut seed = seed | 1;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..rounds {
        let mut x = whole.to_vec();
        for _ in 0..1 + rnd() % 12 {
            let list = if rnd() % 3 == 0 { &regions } else { &code };
            let (lo, hi) = list[rnd() as usize % list.len()];
            let at = lo + rnd() as usize % (hi - lo);
            match rnd() % 5 {
                0 => x[at] ^= 1 << (rnd() % 8),
                1 => x[at] = rnd() as u8,
                // A jump, call or branch to somewhere near.
                2 => {
                    let ops = [0xe8, 0xe9, 0xeb, 0x74, 0x75, 0xff, 0xc3, 0x0f];
                    x[at] = ops[rnd() as usize % ops.len()];
                }
                // Copy a run of code elsewhere.
                3 => {
                    let n = 1 + rnd() as usize % 16;
                    let from = lo + rnd() as usize % (hi - lo);
                    let n = n.min(hi - from).min(hi - at);
                    x.copy_within(from..from + n, at);
                }
                _ => {
                    for byte in &mut x[at..(at + 4).min(hi)] {
                        *byte = rnd() as u8;
                    }
                }
            }
        }
        eprintln_on_panic(name, i, || {
            let _ = analysis(&x);
        });
    }
}

#[test]
fn damaged_code_never_panics() {
    for (name, source, args) in [
        ("code-pie", PROGRAM, &[][..]),
        ("code-ifunc", IFUNC, &[][..]),
    ] {
        damage_code(name, &compile_source(name, source, args).1, 40, 7);
    }
}

#[test]
#[ignore]
fn damaged_code_never_panics_long() {
    for (name, source, args, rounds) in [
        ("lcode-pie", PROGRAM, &[][..], 3000),
        ("lcode-ifunc", IFUNC, &[][..], 3000),
        ("lcode-O0", IFUNC, &["-O0"][..], 2000),
        (
            "lcode-small",
            IFUNC,
            &["-static", "-nostartfiles", "-Wl,-e,main"][..],
            2000,
        ),
        ("lcode-static", PROGRAM, &["-static"][..], 30),
    ] {
        let b = compile_source(name, source, args).1;
        damage_code(name, &b, rounds, 0x9e37_79b9_7f4a_7c15);
    }
}

/// Exit status, text and JSON of the doctor on an assembly-only program.
fn asm_report(name: &str, asm: &str) -> (i32, String, serde_json::Value) {
    let source = format!("__asm__(\".text\\n.globl _start\\n\" {asm:?});\n");
    let (p, _) = compile_source(name, &source, &["-nostdlib", "-static", "-no-pie"]);
    report_of(&p)
}

fn report_of(p: &Path) -> (i32, String, serde_json::Value) {
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_swarog"))
            .args(["doctor", "--target", "ivybridge", "--no-closure"])
            .args(extra)
            .arg(p)
            .output()
            .unwrap()
    };
    let text = run(&[]);
    let json = serde_json::from_slice(&run(&["--json"]).stdout).unwrap();
    (text.status.code().unwrap(), String::from_utf8(text.stdout).unwrap(), json)
}

/// Bytes the decoder does not know, where the program runs into them: what
/// they need was not checked, so the answer is not "nothing to do".
#[test]
fn unknown_instructions_on_a_path_are_incomplete() {
    let cases = [
        // `ud0`, then `06`, which is no instruction in 64-bit code.
        ("row", "_start: .byte 0x0f,0xff,0xff,0x06,0xc3\n"),
        // APX `mov %rax,%r16`, after a call that returns.
        ("apx", "_start: ret\n.type f,@function\nf: call g\n.byte 0xd5,0x18,0x89,0xc0\nret\n.size f,.-f\n.type g,@function\ng: ret\n.size g,.-g\n"),
        // Reached by a branch only.
        ("branch", "_start: jz 1f\nret\n1: .byte 0x06\n"),
    ];
    for (name, asm) in cases {
        let (code, text, json) = asm_report(name, asm);
        assert_eq!(code, 3, "{name}: {text}");
        assert!(text.contains("cannot be decoded"), "{name}: {text}");
        assert!(!text.contains("nothing to do"), "{name}: {text}");
        assert_eq!(json["files"][0]["undecodable_reached"], 1, "{name}");
        assert_eq!(json["summary"]["not_analysed"], 1, "{name}");
        assert_eq!(json["advice"][0]["action"], "not_analysed", "{name}");
    }
}

/// A file made of branches: each `je +0` leaves one more target waiting. The
/// walk keeps a limited number (1 << 20), and what it dropped is not clean.
#[test]
fn a_file_with_more_branches_than_the_walk_keeps_is_incomplete() {
    let (code, text, json) = asm_report("branches", "_start: .rept 1048600\n.byte 0x74,0x00\n.endr\nret\n");
    assert_eq!(code, 3, "{text}");
    assert!(text.contains("too many branches"), "{text}");
    assert_eq!(json["summary"]["not_analysed"], 1);
}

/// Data in a code section, as hand-written assembly and Go have it: between
/// functions, jumped over, after a return, or after a call that never returns.
#[test]
fn undecodable_data_no_path_reaches_is_a_note() {
    let (code, text, json) = asm_report(
        "data",
        "_start: ret\n.byte 0x06,0x06\n.type f,@function\nf: jmp 1f\n.byte 0x06\n1: ret\n.byte 0x06\n.size f,.-f\n.type g,@function\ng: call f\n.size g,.-g\n.byte 0x06\n.type h,@function\nh: hlt\n.byte 0x06\n.size h,.-h\n",
    );
    assert_eq!(code, 0, "{text}");
    assert!(json["files"][0]["undecodable"].as_u64().unwrap() > 0);
    assert_eq!(json["files"][0]["undecodable_reached"], 0, "{text}");
    assert!(text.contains("do not decode"), "{text}");
    let advice = json["advice"][0]["text"].as_str().unwrap();
    assert!(advice.contains("do not decode"), "{advice}");
}

/// The file is incomplete; what was proven elsewhere in it stays proven (the
/// server reads these states).
#[test]
fn unknown_instructions_do_not_change_the_guard_states() {
    let extra = "__asm__(\".text\\n.type odd,@function\\nodd: .byte 0x06\\nret\\n.size odd,.-odd\");\n";
    let (p, _) = compile("guard-plain", &[]);
    let (q, _) = compile_source("guard-odd", &format!("{PROGRAM}{extra}"), &[]);
    let (before, after) = (report_of(&p), report_of(&q));
    assert_eq!(before.0, 0, "{}", before.1);
    assert_eq!(after.0, 3, "{}", after.1);
    assert!(before.2["summary"]["guarded"].as_u64().unwrap() > 0);
    assert_eq!(before.2["summary"]["guarded"], after.2["summary"]["guarded"]);
    assert_eq!(after.2["summary"]["needs_action"], 0);
}

/// An object file has no known starts to walk from: its undecodable bytes
/// cannot be told apart from data, so it is not clean.
#[test]
fn unknown_bytes_in_an_object_file_are_incomplete() {
    let source = "__asm__(\".text\\nf: .byte 0x06\\nret\");\n";
    let (p, _) = compile_source("object", source, &["-c"]);
    let (code, text, json) = report_of(&p);
    assert_eq!(code, 3, "{text}");
    assert!(text.contains("object file"), "{text}");
    assert!(!text.contains("direct path"), "{text}");
    assert_eq!(json["summary"]["not_analysed"], 1);
}

/// A `switch` case behind a jump table is not walked: in a function with an
/// indirect jump, its undecodable bytes are not taken for data.
#[test]
fn unknown_instructions_behind_a_jump_table_are_incomplete() {
    let (code, text, json) = asm_report(
        "table",
        "_start: ret\n.type f,@function\nf: and $1,%edi\njmp *.Ltab(,%rdi,8)\n.Lzero: ret\n.Lone: .byte 0x06\nret\n.size f,.-f\n.section .rodata\n.Ltab: .quad .Lzero,.Lone\n.text\n",
    );
    assert_eq!(code, 3, "{text}");
    assert!(!text.contains("nothing to do"), "{text}");
    assert_eq!(json["summary"]["not_analysed"], 1, "{text}");
}
