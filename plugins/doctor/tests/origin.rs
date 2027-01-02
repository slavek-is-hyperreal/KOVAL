//! The second proof, for functions whose address is taken: every place where
//! the address can come from runs only after the test (`level2/origin.rs`).
//! Each sound program has unsound twins beside it: the twins are the point.
//! With `SDE` set to Intel SDE's `sde64`, every program that is called proven
//! also runs there as an Ivy Bridge, which has no AVX2.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const PRELUDE: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <cpuid.h>
#include <immintrin.h>
#define NI __attribute__((noinline))
#define KEEP __attribute__((used, noinline))
#define BRANCH __asm__ volatile("")
typedef void fn(int *);
struct ops { int pad[6]; fn *f, *g; };
KEEP __attribute__((target("avx2"))) static void avx2(int *a) {
    __m256i v = _mm256_loadu_si256((const __m256i *)a);
    _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));
}
KEEP static void base(int *a) { for (int i = 0; i < 8; i++) a[i] += a[i]; }
NI static int has_avx2(void) {
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    if ((c & (3u << 27)) != (3u << 27)) return 0;
    __asm__ volatile("xgetbv" : "=a"(a), "=d"(d) : "c"(0));
    if ((a & 6) != 6) return 0;
    __cpuid_count(7, 0, a, b, c, d);
    return (b >> 5) & 1;
}
__attribute__((unused)) NI static int has_sse42(void) {
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    return (c >> 20) & 1;
}
"#;

/// Fills an object on the heap after the test, and calls through it.
const INIT: &str = r#"
NI static void init(struct ops *o) { o->f = base; if (has_avx2()) { BRANCH; o->f = avx2; } }
"#;
const MAIN: &str = r#"
int main(int argc, char **argv) {
    int a[8]; for (int i = 0; i < 8; i++) a[i] = i + argc;
    struct ops *o = malloc(sizeof *o);
    init(o); EXTRA
    o->f(a); printf("%d\n", a[3]); return 0; }
"#;

fn main_with(extra: &str) -> String {
    MAIN.replace("EXTRA", extra)
}

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("swarog-origin-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// The report as the doctor writes it, with its exit code.
fn report(bin: &Path) -> (Value, Option<i32>) {
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args(["doctor", "--target", "ivybridge", "--json", "--no-closure"])
        .arg(bin)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stderr)));
    (v, o.status.code())
}

/// The file as it would be reported if the second proof counted
/// (`level2::PROOFS`), which is another question than whether it is right.
fn doctor(bin: &Path) -> Value {
    let mut f = report(bin).0["files"][0].take();
    let held = f["counts"]["unknown_but_origin"].as_u64().unwrap();
    let mut seen = 0;
    for x in f["functions"].as_array_mut().unwrap() {
        for s in x["sites"].as_array_mut().unwrap() {
            if !s["origin_evidence"].is_null() {
                assert_eq!(s["guard"], "unknown", "{s}");
                assert!(s["evidence"].is_null() && s["reason"].is_object() && s["origin_reason"].is_null(), "{s}");
                seen += s["count"].as_u64().unwrap();
                s["guard"] = "guarded".into();
                s["evidence"] = s["origin_evidence"].take();
            }
        }
        if x["sites"].as_array().unwrap().iter().all(|s| s["guard"] == "guarded") {
            x["guard"] = "guarded".into();
        }
    }
    assert_eq!(seen, held);
    for (k, n) in [("guarded", held as i64), ("unknown", -(held as i64))] {
        f["counts"][k] = (f["counts"][k].as_i64().unwrap() + n).into();
    }
    f
}

const PIE: &[&str] = &["-fPIE", "-pie"];
const STRIPPED: &[&str] = &["-fPIE", "-pie", "-s"];
const FIXED: &[&str] = &["-fno-pie", "-no-pie"];

/// (label, report) for every compiler, `-O0` and `-O2`, and each way to link.
fn build(name: &str, src: &str, cpp: bool, ways: &[&[&str]], runs: bool) -> Vec<(String, Value)> {
    let d = dir(name);
    let file = if cpp { "t.cc" } else { "t.c" };
    std::fs::write(d.0.join(file), format!("{PRELUDE}{src}")).unwrap();
    let mut out = Vec::new();
    for cc in if cpp { ["g++", "clang++"] } else { ["gcc", "clang"] } {
        for opt in ["-O0", "-O2"] {
            for (i, way) in ways.iter().enumerate() {
                let bin = d.0.join(format!("{cc}{opt}-{i}"));
                let o = Command::new(cc)
                    .current_dir(&d.0)
                    .args([opt, "-w"])
                    .args(*way)
                    .args([file, "-o"])
                    .arg(&bin)
                    .output();
                let o = match o {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        eprintln!("{cc} not found: skipped");
                        break;
                    }
                    o => o.unwrap(),
                };
                let label = format!("{name}: {cc} {opt} {}", way.join(" "));
                assert!(o.status.success(), "{label}: {}", String::from_utf8_lossy(&o.stderr));
                if runs {
                    assert!(Command::new(&bin).output().unwrap().status.success(), "{label}");
                    if let Ok(sde) = std::env::var("SDE") {
                        let o = Command::new(sde).args(["-ivb", "--"]).arg(&bin).output().unwrap();
                        assert!(o.status.success(), "{label} under SDE: {o:?}");
                    }
                }
                out.push((label, doctor(&bin)));
            }
        }
    }
    assert!(!out.is_empty(), "no compiler found");
    out
}

/// The site groups of the functions with AVX2 code.
fn sites(f: &Value) -> Vec<&Value> {
    f["functions"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|x| x["sites"].as_array().unwrap())
        .collect()
}

/// Proven by the second mechanism in every build, and it runs.
fn proven(name: &str, src: &str) -> Vec<(String, Value)> {
    proven_in(name, src, &[PIE, STRIPPED, FIXED])
}

fn proven_in(name: &str, src: &str, ways: &[&[&str]]) -> Vec<(String, Value)> {
    let v = build(name, src, false, ways, true);
    for (label, f) in &v {
        assert_eq!(f["counts"]["unknown"], 0, "{label}: {f}");
        for s in sites(f) {
            let e = &s["evidence"];
            assert_eq!(e["kind"], "address_origin", "{label}: {s}");
            assert!(e["tests"].to_string().contains("\"avx2\""), "{label}: {s}");
            assert!(!e["named_at"].as_array().unwrap().is_empty(), "{label}: {s}");
            assert!(!e["branches"].as_array().unwrap().is_empty(), "{label}: {s}");
            assert_eq!(e["os_support_checked"], true, "{label}: {s}");
            assert!(s["origin_reason"].is_null(), "{label}: {s}");
        }
        assert!(f["findings"].as_array().unwrap().is_empty(), "{label}: {f}");
    }
    v
}

/// Nothing is proven, and the second mechanism says `code` (one of them).
fn refused(name: &str, src: &str, codes: &[&str]) {
    refused_in(name, src, codes, false, &[PIE, FIXED]);
}

fn refused_in(name: &str, src: &str, codes: &[&str], cpp: bool, ways: &[&[&str]]) {
    for (label, f) in build(name, src, cpp, ways, false) {
        assert_eq!(f["counts"]["guarded"], 0, "{label}: {f}");
        assert!(f["counts"]["unknown"].as_u64() > Some(0), "{label}: {f}");
        for s in sites(&f) {
            // The first proof refuses some files as a whole for the same reason.
            let said = if s["reason"]["code"] == "not_complete" { "reason" } else { "origin_reason" };
            let c = s[said]["code"].as_str().unwrap_or("none");
            assert!(codes.contains(&c), "{label}: {c}: {s}");
            assert!(s["evidence"].is_null(), "{label}: {s}");
        }
    }
}

// ---- where the address is named ----

#[test]
fn named_only_after_the_test() {
    proven("after", &(INIT.to_string() + &main_with("")));
}

#[test]
fn named_before_the_test() {
    refused(
        "before",
        &("NI static void init(struct ops *o) { o->f = avx2; if (!has_avx2()) { BRANCH; o->f = base; } }".to_string()
            + &main_with("")),
        &["named_untested"],
    );
}

#[test]
fn named_at_a_second_place_without_a_test() {
    let other = "NI static void other(struct ops *o) { o->g = avx2; }";
    refused(
        "twice",
        &(INIT.to_string() + other + &main_with("if (argc > 3) { other(o); o->g(a); }")),
        &["named_untested"],
    );
    // The same function is fine when it is only called after the test.
    proven(
        "twice-tested",
        &(INIT.to_string() + other + &main_with("if (has_avx2()) { BRANCH; other(o); o->g(a); }")),
    );
}

/// "This or nothing" without a branch: a mask, no new address.
#[test]
fn chosen_by_a_mask() {
    proven_in(
        "mask",
        &(r#"NI static void init(struct ops *o) { o->f = base;
            if (has_avx2()) { BRANCH; long p; __asm__("lea avx2(%%rip),%0\n neg %1\n and %1,%0" : "=&r"(p), "+r"((long){1}) : : "cc"); if (p) o->f = (fn *)p; } }"#
            .to_string()
            + &main_with("")),
        &[PIE],
    );
}

#[test]
fn compared_without_a_test() {
    refused(
        "compared",
        &(INIT.to_string() + &main_with("if (o->f == avx2) puts(\"fast\");")),
        &["named_untested"],
    );
}

#[test]
fn named_after_a_test_of_something_else() {
    for (name, test) in [("sse42", "has_sse42()"), ("either", "(has_sse42() || has_avx2())"), ("not", "!has_avx2()")] {
        refused(
            name,
            &(INIT.replace("has_avx2()", test) + &main_with("")),
            &["named_untested"],
        );
    }
}

/// A flag that the environment can only take away from, and one it can add to.
#[test]
fn a_flag_the_user_can_change() {
    let with = |set: &str| {
        format!(
            r#"static unsigned flags;
            NI static void detect(void) {{ flags = has_avx2() ? 4 : 0; char *e = getenv("CAPS"); if (e) {set}; }}
            NI static void init(struct ops *o) {{ detect(); o->f = base; if (flags & 4) {{ BRANCH; o->f = avx2; }} }}"#
        ) + &main_with("")
    };
    proven("env-and", &with("flags &= strtoul(e, 0, 0)"));
    for (name, set) in [("env-or", "flags |= strtoul(e, 0, 0)"), ("env-set", "flags = strtoul(e, 0, 0)")] {
        refused(name, &with(set), &["named_untested"]);
    }
}

/// The test reads a flag. What can write the flag without being seen makes
/// every test of it worthless.
#[test]
fn a_flag_that_something_unseen_can_set() {
    let with = |decl: &str, extra: &str| {
        format!(
            r#"{HAVE}{decl}
            NI static void detect(void) {{ if (has_avx2()) have = 1; }}
            NI static void init(struct ops *o) {{ detect(); o->f = base; if (have) {{ BRANCH; o->f = avx2; }} }}"#
        ) + &main_with("").replace("init(o);", &format!("{extra} init(o);"))
    };
    proven_in("flag-own", &with("", ""), &[PIE, FIXED]);
    // Stores with an immediate beside each other: read with a wrong length,
    // one looks like a store to its neighbour.
    let row = "__asm__(\".bss\\n.balign 4\\n.globl fa,fb,fc\\n.type fa,@object\\n.type fb,@object\\n.type fc,@object\\n.hidden fa,fb,fc\\nfa: .zero 4\\n.size fa,4\\nfb: .zero 4\\n.size fb,4\\nfc: .zero 4\\n.size fc,4\\n.text\\n\"); extern int fa, fb, fc;";
    let set = "if (has_avx2()) { fa = 1; fb = 1; fc = 1; } if (argc > 3) { fa = 0; fb = 0; fc = 0; } if (fa && fb && fc) { struct ops q; init(&q); }";
    proven_in("flag-row", &with(row, set), &[PIE, FIXED]);
    let hidden = "__asm__(\".text\\n.type before,@function\\nbefore: ret\\n.size before,.-before\\nret\\n.byte 0x48,0xb8\\nset: .byte 0xc7,0x05\\n.long have-.-8\\n.long 1\\nret\\n.byte 0,0,0,0,0,0\\n.fill 80,1,0xcc\\n\"); void set(void);";
    let setter = known("set", "push %rbx\\ncall has_avx2\\ntest %eax,%eax\\nje 1f\\nset_in: movl $1,have(%rip)\\n1: pop %rbx\\nret")
        + &known("other", "push %rbx\\ncall set_in\\nret");
    let slot = known("set", "lea have@GOTPCREL(%rip),%rcx\\nmov (%rcx),%rcx\\nmovl $1,(%rcx)\\nret");
    for (name, decl, extra, way) in [
        ("flag-packed", "struct __attribute__((packed)) { char c[3]; int *volatile p; } keep = { {1}, &have };", "if (argc > 3) *keep.p = 1;", FIXED),
        ("flag-thread", "static __thread int *volatile keep = &have;", "if (argc > 3) *keep = 1;", FIXED),
        ("flag-half", "__asm__(\".data\\n.byte 1\\n.globl keep\\nkeep: .long have\\n.text\\n\"); extern unsigned keep;", "if (argc > 3) *(int *)(long)keep = 1;", FIXED),
        ("flag-hidden", hidden, "void (*volatile go)(void) = set; if (argc > 3) go();", PIE),
        ("flag-setter", &setter, "set(); if (argc > 3) other();", PIE),
        // Through its slot in the GOT, by the slot's address.
        ("flag-slot", &slot, "if (argc > 3) set();", PIE),
    ] {
        refused_in(name, &with(decl, extra), &["not_complete", "named_untested"], false, &[way]);
    }
}

#[test]
fn without_the_operating_systems_state() {
    let src = INIT.replace("has_avx2()", "has_avx2_only()");
    let only = "NI static int has_avx2_only(void) { unsigned a, b, c, d; __cpuid_count(7, 0, a, b, c, d); return (b >> 5) & 1; }";
    for (label, f) in build("no-os", &(only.to_string() + &src + &main_with("")), false, &[PIE], false) {
        assert_eq!(f["counts"]["unknown"], 0, "{label}: {f}");
        assert_eq!(sites(&f)[0]["evidence"]["os_support_checked"], false, "{label}");
    }
}

/// The address goes to other code, comes back and is called by it.
#[test]
fn the_way_of_the_pointer_does_not_matter() {
    proven(
        "ways",
        &(r#"#include <pthread.h>
        KEEP __attribute__((target("avx2"))) static int order(const void *x, const void *y) {
            __m128i v = _mm_sllv_epi32(_mm_loadu_si32(x), _mm_setzero_si128());
            return _mm_cvtsi128_si32(v) - *(const int *)y; }
        KEEP __attribute__((target("avx2"))) static void *worker(void *a) { avx2(a); return a; }
        NI static void init(struct ops *o) { o->f = base;
            if (has_avx2()) { BRANCH; int a[8] = {3, 1, 2}; qsort(a, 8, 4, order);
                pthread_t t; if (!pthread_create(&t, 0, worker, a)) pthread_join(t, 0);
                fn *copy = avx2; memcpy(&o->f, &copy, sizeof copy); } }"#
            .to_string()
            + &main_with("")),
    );
}

/// Only reached from itself: nothing ever makes the first address.
#[test]
fn a_ring_of_functions_proves_nothing() {
    refused(
        "ring",
        &(r#"static fn *volatile next;
        KEEP static void again(int *a);
        KEEP __attribute__((target("avx2"))) static void ring(int *a) { avx2(a); again(a); }
        KEEP static void again(int *a) { next = ring; next(a); }
        NI static void init(struct ops *o) { o->f = base; if (has_avx2()) o->pad[0] = 1; }"#
            .to_string()
            + &main_with("")),
        &["none", "called_untested"],
    );
}

// ---- the address in data ----

#[test]
fn stored_in_data() {
    for (name, decl, ways) in [
        ("variable", "fn *volatile keep = avx2;", &[PIE, FIXED][..]),
        ("table", "static fn *const table[2] = { base, avx2 }; fn *const *volatile keep = table;", &[PIE, FIXED]),
        ("thread", "__thread fn *volatile keep = avx2;", &[PIE, FIXED]),
        ("packed", "struct __attribute__((packed)) { char c; fn *f; } keep = { 1, avx2 };", &[PIE, FIXED]),
        ("relr", "fn *volatile keep = avx2;", &[&["-fPIE", "-pie", "-Wl,-z,pack-relative-relocs"]]),
        // A place of its own in the packed table, not a bit beside another.
        ("relr-far", "struct { char gap[4096]; fn *volatile f; } keep = { {1}, avx2 };", &[&["-fPIE", "-pie", "-Wl,-z,pack-relative-relocs"]]),
        // Something is added to it later.
        ("beside", "__asm__(\".data\\n.balign 8\\n.globl keep\\nkeep: .quad avx2-8\\n.text\\n\");", &[PIE, FIXED]),
        // 32 bits are enough for an address in a fixed-address file.
        ("half", r#"__asm__(".data\n.byte 1\n.globl keep\nkeep: .long avx2\n.text\n");"#, &[FIXED]),
        ("constructor", "__attribute__((section(\".init_array\"), used)) static void *keep = (void *)avx2;", &[PIE, FIXED]),
        ("text", r#"__asm__(".text\n.byte 0xc3\n.balign 8\nkeep: .quad avx2\n.fill 16,1,0xcc\n");"#, &[FIXED]),
    ] {
        refused_in(name, &(INIT.to_string() + decl + &main_with("")), &["address_in_data", "hidden_address"], false, ways);
    }
}

/// 32-bit differences: what makes the address is a base and this word.
#[test]
fn stored_as_an_offset() {
    let data = |s: &str| format!("__asm__(\".section .rodata\\n.balign 4\\n{s}\\n.text\\n\");");
    let fetch = |code: &str| format!("__asm__(\".type fetch,@function\\nfetch: {code}\\nret\\n.size fetch,.-fetch\\n\"); void *fetch(void);");
    for (name, asm) in [
        ("self", data("keep: .long avx2-.") + &fetch("lea keep(%rip),%rcx\\nmovslq (%rcx),%rax\\nadd %rcx,%rax")),
        ("self-far", data("keep: .fill 20000,1,1\\n.long avx2-.") + &fetch("lea keep(%rip),%rcx\\nadd $20000,%rcx\\nmovslq (%rcx),%rax\\nadd %rcx,%rax")),
        ("from-table", data("keep: .long base-keep, 0, avx2-keep") + &fetch("lea keep(%rip),%rcx\\nmovslq 8(%rcx),%rax\\nadd %rcx,%rax")),
        ("inside", data("keep: .long avx2+4-keep, avx2+5-keep") + &fetch("lea keep(%rip),%rcx\\nmovslq 4(%rcx),%rax\\nadd %rcx,%rax")),
        ("from-got", fetch("lea _GLOBAL_OFFSET_TABLE_(%rip),%rcx\\nmovabs $avx2@GOTOFF,%rax\\nadd %rcx,%rax")),
    ] {
        refused_in(
            name,
            &(INIT.to_string() + &asm + &main_with("if (argc > 3) ((fn *)fetch())(a);")),
            &["hidden_address", "inner_address"],
            false,
            &[PIE],
        );
    }
}

/// The same with the start of the file as the base. No assembler writes this
/// difference, so the word is put into the finished file.
#[test]
fn stored_as_an_offset_from_the_start_of_the_file() {
    let d = dir("start");
    let asm = r#"__asm__(".section .rodata\n.balign 4\n.fill 20000,1,1\nkeep: .long 0x5aa5c33c\n.text\n"
        ".type fetch,@function\nfetch: mov keep(%rip),%eax\nlea __ehdr_start(%rip),%rcx\nadd %rcx,%rax\nret\n.size fetch,.-fetch\n");
        void *fetch(void);"#;
    let src = format!("{PRELUDE}{INIT}{asm}{}", main_with("if (argc > 3) ((fn *)fetch())(a);"));
    std::fs::write(d.0.join("t.c"), src).unwrap();
    let bin = d.0.join("t");
    assert!(Command::new("gcc").current_dir(&d.0).args(["-O2", "-w", "-fPIE", "-pie", "t.c", "-o", "t"]).status().unwrap().success());
    let f = doctor(&bin);
    assert_eq!(f["counts"]["unknown"], 0, "{f}");
    let at = f["functions"].as_array().unwrap().iter().find(|x| x["name"] == "avx2").unwrap()["address"].as_str().unwrap().to_string();
    let at = u32::from_str_radix(&at[2..], 16).unwrap();
    let mut b = std::fs::read(&bin).unwrap();
    let i = b.windows(4).position(|w| w == 0x5aa5c33cu32.to_le_bytes()).unwrap();
    b[i..i + 4].copy_from_slice(&at.to_le_bytes());
    std::fs::write(&bin, b).unwrap();
    let f = doctor(&bin);
    assert_eq!(f["counts"]["guarded"], 0, "{f}");
    assert_eq!(sites(&f)[0]["origin_reason"]["code"], "hidden_address", "{f}");
}

// ---- code that is not compiled ----

/// `body` is assembly with its type and size: a known function, and nothing
/// else near it.
fn known(name: &str, body: &str) -> String {
    format!("__asm__(\".text\\n.type {name},@function\\n{name}: {body}\\n.size {name},.-{name}\\n.fill 80,1,0xcc\\n\"); void *{name}(void);\n")
}

const HAVE: &str = "__attribute__((used)) static int have;\n";

fn with_have(asm: &str, use_: &str) -> String {
    // `have` holds the answer of the test, and nothing else writes it.
    format!("{HAVE}{asm}{INIT}{}", main_with(&format!("have = has_avx2(); {use_}")))
}

#[test]
fn assembly_that_names_it() {
    // Sound: after the test, in assembly.
    proven_in(
        "asm-after",
        &with_have(
            &known("fetch", "xor %eax,%eax\\ncmpl $0,have(%rip)\\nje 1f\\nlea avx2(%rip),%rax\\n1: ret"),
            "fn *p = (fn *)fetch(); if (p) p(a);",
        ),
        &[PIE],
    );
    let call = "if (argc > 3) ((fn *)fetch())(a);";
    for (name, asm, codes) in [
        ("asm-before", known("fetch", "lea avx2(%rip),%rax\\ncmpl $0,have(%rip)\\nret"), &["named_untested"][..]),
        // No type and no size: code of no known function.
        ("nameless", "__asm__(\".text\\nfetch: lea avx2(%rip),%rax\\nret\\n\"); void *fetch(void);\n".to_string(), &["unknown_code", "named_untested"]),
        // The neighbour's address and the distance.
        ("neighbour", known("fetch", "lea base(%rip),%rax\\nadd $(avx2-base),%rax\\nret"), &["hidden_address"]),
        ("neighbour-lea", known("fetch", "lea base(%rip),%rcx\\nlea (avx2-base)(%rcx),%rax\\nret"), &["hidden_address"]),
        ("neighbour-index", known("fetch", "mov $(avx2-base),%ecx\\nlea base(%rip),%rax\\nmovslq %ecx,%rcx\\nadd %rcx,%rax\\nret"), &["not_complete"]),
        // A slot of the GOT, and a table, found from an address in code.
        ("got-from-code", known("fetch", "mov avx2@GOTPCREL(%rip),%rax\\nlea fetch(%rip),%rcx\\nlea _GLOBAL_OFFSET_TABLE_-fetch(%rcx),%rcx\\nmov (%rcx),%rax\\nret").replace("mov avx2@GOTPCREL(%rip),%rax", "test %rax,avx2@GOTPCREL(%rip)"), &["address_in_data"]),
        // Arithmetic of any other kind, also on a part of the register.
        ("invert", known("fetch", "lea base(%rip),%rax\\nnot %rax\\nret"), &["not_complete"]),
        ("rol", known("fetch", "lea base(%rip),%rax\\nrol $8,%rax\\nret"), &["not_complete"]),
        ("flip", known("fetch", "lea base(%rip),%rax\\nbtc $6,%rax\\nret"), &["not_complete"]),
        ("low-byte", known("fetch", "lea base(%rip),%rax\\nmov $0x40,%al\\nmov %rax,%rdx\\nmov %rdx,%rax\\nret"), &["not_complete"]),
        ("xor-register", known("fetch", "mov $(avx2-base),%ecx\\nlea base(%rip),%rax\\nxor %rcx,%rax\\nret"), &["not_complete"]),
        ("xor-used", known("fetch", "mov $(avx2-base),%ecx\\nlea base(%rip),%rax\\nxor %rcx,%rax\\nadd %rcx,%rax\\nret"), &["not_complete"]),
        ("in-memory", known("fetch", "lea base(%rip),%rax\\nmovq $(avx2-base),-8(%rsp)\\nadd %rax,-8(%rsp)\\nmov -8(%rsp),%rax\\nret"), &["not_complete"]),
        ("moved", known("fetch", "lea base(%rip),%rcx\\nxor %eax,%eax\\ntest %rcx,%rcx\\ncmovne %rcx,%rax\\nadd $(avx2-base),%rax\\nret"), &["hidden_address"]),
        // Where am I, and the distance from there.
        ("where", known("fetch", "call 1f\\n1: pop %rax\\nadd $(avx2-1b),%rax\\nret"), &["not_complete"]),
        ("own-label", known("fetch", "lea keep(%rip),%rcx\\nmovslq (%rcx),%rax\\n1: lea 1b(%rip),%rcx\\nadd %rcx,%rax\\nret\\n.section .rodata\\n.balign 4\\n.fill 20000,1,1\\nkeep: .long avx2-1b\\n.text"), &["hidden_address"]),
        // The slot of the GOT, and a read of it that is not plain.
        ("got-slot", known("fetch", "lea avx2@GOTPCREL(%rip),%rcx\\nmov (%rcx),%rax\\nret"), &["address_in_data"]),
        // The same slot beside a plain use of it, after the test.
        (
            "got-slot-too",
            known("fetch", "lea avx2@GOTPCREL(%rip),%rcx\\nmov (%rcx),%rax\\nret")
                + &known("user", "xor %eax,%eax\\ncmpl $0,have(%rip)\\nje 1f\\npushq avx2@GOTPCREL(%rip)\\npop %rax\\n1: ret"),
            &["address_in_data"],
        ),
        ("got-wide", known("fetch", "movdqu avx2@GOTPCREL(%rip),%xmm0\\nmovq %xmm0,%rax\\nret"), &["address_in_data"]),
        // Before it, or behind its first instruction.
        ("biased", known("fetch", "lea avx2-8(%rip),%rax\\nret"), &["hidden_address", "inner_address"]),
        ("behind", known("fetch", "lea avx2+4(%rip),%rax\\nret"), &["inner_address"]),
    ] {
        // `lea x@GOTPCREL` keeps the linker from removing the slot.
        // What is added to it later is out of sight.
        let add = if name == "biased" { "if (argc > 3) ((fn *)((char *)fetch() + 8))(a);" } else { call };
        // With lazy binding the GOT has two parts.
        let lazy: &[&str] = &["-fPIE", "-pie", "-Wl,-z,lazy"];
        refused_in(name, &with_have(&asm, add), codes, false, &[PIE, lazy]);
    }
}

/// In a file with fixed addresses an address is a number like any other.
#[test]
fn an_address_as_a_number() {
    let call = "if (argc > 3) ((fn *)fetch())(a);";
    proven_in(
        "number-after",
        &with_have(
            &known("fetch", "xor %eax,%eax\\ncmpl $0,have(%rip)\\nje 1f\\nmov $avx2,%eax\\n1: ret"),
            "fn *p = (fn *)fetch(); if (p) p(a);",
        ),
        &[FIXED],
    );
    for (name, body, code) in [
        ("number", "mov $avx2,%eax\\nret", "named_untested"),
        ("number-pushed", "pushq $avx2\\npop %rax\\nret", "named_untested"),
        ("number-stored", "movq $avx2,-8(%rsp)\\nmov -8(%rsp),%rax\\nret", "named_untested"),
        ("number-added", "mov $16,%eax\\nadd $base,%rax\\nret", "not_complete"),
        // 32 bits are a whole address here.
        ("number-byte", "mov $base,%eax\\nmov $0x40,%al\\nmov %eax,%edx\\nmov %edx,%eax\\nret", "not_complete"),
        ("number-xor", "mov $(avx2-base),%ecx\\nmov $base,%eax\\nxor %ecx,%eax\\nadd %ecx,%eax\\nret", "not_complete"),
        ("number-in-memory", "movq $(avx2-base),-8(%rsp)\\naddq $base,-8(%rsp)\\nmov -8(%rsp),%rax\\nret", "not_complete"),
        ("number-indexed", "mov $2,%eax\\nlea base(,%rax,8),%rax\\nret", "not_complete"),
    ] {
        refused_in(name, &with_have(&known("fetch", body), call), &[code], false, &[FIXED]);
    }
}

/// What compilers do with the address of a function that is no arithmetic.
#[test]
fn harmless_uses_of_a_neighbour() {
    for (name, body) in [
        // `a == f && b == g` without a branch.
        ("use-xor", "lea base(%rip),%rcx\\nxor %rdi,%rcx\\nlea base(%rip),%rdx\\nxor %rsi,%rdx\\nor %rcx,%rdx\\nsete %al\\nmovzbl %al,%eax\\nret"),
        // The register is dead, and its low byte is a `bool`.
        ("use-bool", "lea base(%rip),%rax\\nmov %rax,-8(%rsp)\\nmov $1,%al\\nret"),
        ("use-spill", "lea base(%rip),%rax\\nmov %rax,-8(%rsp)\\nmov $1,%al\\nmov %eax,-16(%rsp)\\nret"),
        // Two pointers stored at once.
        ("use-vector", "movsd base@GOTPCREL(%rip),%xmm0\\nmovhpd base@GOTPCREL(%rip),%xmm0\\nmovupd %xmm0,-16(%rsp)\\nret"),
    ] {
        proven_in(name, &with_have(&known("fetch", body), "if (argc > 3) puts(fetch() ? \"a\" : \"b\");"), &[PIE]);
    }
}

/// One bit away from a neighbour: numbers that are known are computed.
#[test]
fn a_neighbour_with_another_bit() {
    let src = |fetch: &str| {
        format!(
            "{HAVE}__asm__(\".text\\n.balign 256\\n.type near,@function\\nnear: ret\\n.size near,.-near\\n.balign 128,0xcc\\n.type target,@function\\ntarget: vpaddd %ymm0,%ymm0,%ymm0\\nret\\n.size target,.-target\\n.type fetch,@function\\nfetch: lea near(%rip),%rax\\n{fetch}\\nret\\n.size fetch,.-fetch\\n\"); void *fetch(void); void target(void);\n"
        ) + "NI static void init(struct ops *o) { o->f = base; have = has_avx2(); if (have) { BRANCH; o->g = (fn *)target; o->f = avx2; } }"
            + &main_with("if (argc > 3) ((fn *)fetch())(a); if (have) o->g(a);")
    };
    for (name, fetch, guard) in [
        ("bit-none", "test %rax,%rax", "guarded"),
        ("bit-away", "and $-2,%rax", "guarded"),
        ("bit-xor", "xor $128,%rax", "unknown"),
        ("bit-or", "or $128,%rax", "unknown"),
        ("bit-add", "sub $-128,%rax", "unknown"),
    ] {
        for (label, f) in build(name, &src(fetch), false, &[PIE], false) {
            let t = f["functions"].as_array().unwrap().iter().find(|x| x["name"] == "target").unwrap();
            assert_eq!(t["guard"], guard, "{label}: {t}");
        }
    }
}

/// The bytes are there, and the decoding runs past them.
#[test]
fn an_instruction_that_is_not_decoded() {
    // `movabs` swallows the `lea`: entered at the label through a pointer.
    let asm = "\\nret\\n.byte 0x48,0xb8\\nfetch: .byte 0x48,0x8d,0x05\\n.long avx2-.-4\\nret\\n.byte 0,0,0,0,0,0\\n.fill 80,1,0xcc\\n\"); void *fetch(void);\n";
    let slot = asm.replace("0x48,0x8d,0x05\\n.long avx2-.-4", "0x48,0x8b,0x05\\n.long avx2@GOTPCREL-4");
    assert_ne!(asm, slot);
    for (name, before, asm) in [
        // Behind the end of a function, and in one that nothing gives an end.
        ("swallowed", "__asm__(\".text\\n.type before,@function\\nbefore: ret\\n.size before,.-before", asm),
        ("swallowed-in", "__asm__(\".text\\n.type before,@function\\nbefore: ret", asm),
        // The same with a load from the slot of the GOT.
        ("swallowed-slot", "__asm__(\".text\\n.type before,@function\\nbefore: ret\\n.size before,.-before", &slot),
    ] {
        refused_in(
            name,
            &with_have(&format!("{before}{asm}"), "void *(*volatile go)(void) = fetch; if (argc > 3) ((fn *)go())(a);"),
            &["hidden_address"],
            false,
            &[PIE],
        );
    }
}

/// The function that names it can be entered behind its test.
#[test]
fn the_naming_function_is_entered_in_the_middle() {
    let fetch = known("fetch", "xor %eax,%eax\\ncmpl $0,have(%rip)\\nje 1f\\nfetch_in: lea avx2(%rip),%rax\\n1: ret");
    let data = |s: &str| format!("__asm__(\".data\\n.balign 8\\n.globl other\\nother: {s}\\n.text\\n\"); extern void *(*volatile other)(void);\n");
    let offset = "__asm__(\".section .rodata\\n.balign 4\\nkeep: .long fetch_in-keep\\n.text\\n\");".to_string();
    let call = "if (argc > 3) ((fn *)other())(a);";
    for (name, other, call, way) in [
        ("middle-call", known("other", "call fetch_in\\nret"), call, PIE),
        ("middle-taken", known("other", "lea fetch_in(%rip),%rax\\nret"), "if (argc > 3) ((fn *)((void *(*)(void))other())())(a);", PIE),
        ("middle-data", data(".quad fetch_in"), call, PIE),
        ("middle-half", data(".long fetch_in, 0"), call, FIXED),
        (
            "middle-text",
            "__asm__(\".text\\n.fill 80,1,0xcc\\n.balign 8\\nother: .quad fetch_in\\n.fill 80,1,0xcc\\n\"); extern void *(*volatile other)(void);\n".to_string(),
            call,
            FIXED,
        ),
        ("middle-offset", offset + &known("other", "lea keep(%rip),%rcx\\nmovslq (%rcx),%rax\\nadd %rcx,%rax\\njmp *%rax"), call, PIE),
    ] {
        let src = with_have(&(fetch.clone() + &other), &format!("fn *p = (fn *)fetch(); if (p) p(a); {call}"));
        refused_in(name, &src, &["inner_address", "named_untested", "address_in_data"], false, &[way]);
    }
}

/// Code before the function runs into it.
#[test]
fn run_into_from_the_code_before() {
    // `target` holds the instruction, and is named only after the test.
    let target = ".type target,@function\\ntarget: vpaddd %ymm0,%ymm0,%ymm0\\nret\\n.size target,.-target";
    let src = |before: &str| {
        format!("{HAVE}__asm__(\".text\\n.type before,@function\\n{before}\\n{target}\\n\"); void before(void); void target(void);\n")
            + "static void helper(void);\n__attribute__((used)) static void helper(void) { static volatile int n; n++; }\n"
            + r#"NI static void init(struct ops *o) { o->f = base; have = has_avx2(); if (have) { BRANCH; o->g = (fn *)target; o->f = avx2; } }"#
            + &main_with("if (argc > 3) before(); if (have) o->g(a);")
    };
    proven_in("before-ret", &src("before: ret\\n.size before,.-before"), &[PIE]);
    for (name, before) in [
        ("before-none", "before: cmpl $0,have(%rip)\\n.size before,.-before"),
        ("before-padding", "before: cmpl $0,have(%rip)\\n.size before,.-before\\n.balign 64"),
        ("before-call", "before: push %rbx\\ncall helper\\npop %rbx\\ncall helper\\n.size before,.-before"),
        ("before-call-padding", "before: call helper\\n.size before,.-before\\n.balign 64"),
    ] {
        for (label, f) in build(name, &src(before), false, &[PIE], false) {
            let t = f["functions"].as_array().unwrap().iter().find(|x| x["name"] == "target").unwrap();
            assert_eq!(t["guard"], "unknown", "{label}: {t}");
            assert_eq!(t["sites"][0]["origin_reason"]["code"], "called_untested", "{label}: {t}");
        }
    }
}

/// The bytes before the function, read from the middle of an instruction,
/// run into it, or over its start.
#[test]
fn run_into_from_inside_an_instruction() {
    // `ret $0x9090`: its last two bytes are `nop`s. `ret $0xb890`: a `nop`, and
    // a `mov` that takes the first four bytes of the function with it.
    for (name, last) in [("inside-before", "0x90"), ("inside-over", "0xb8")] {
        let src = format!(
            "{HAVE}__asm__(\".text\\n.type before,@function\\nbefore: jmp 1f+1\\n.size before,.-before\\nret\\n1: .byte 0xc2,0x90,{last}\\n.type target,@function\\ntarget: vpaddd %ymm0,%ymm0,%ymm0\\nvpaddd %ymm1,%ymm1,%ymm1\\nret\\n.size target,.-target\\n\"); void before(void); void target(void);\n"
        ) + "NI static void init(struct ops *o) { o->f = base; have = has_avx2(); if (have) { BRANCH; o->g = (fn *)target; o->f = avx2; } }"
            + &main_with("if (argc > 3) before(); if (have) o->g(a);");
        for (label, f) in build(name, &src, false, &[PIE], false) {
            let t = f["functions"].as_array().unwrap().iter().find(|x| x["name"] == "target").unwrap();
            assert_eq!(t["guard"], "unknown", "{label}: {t}");
        }
    }
}

/// The same, and it takes the test of the function with it.
#[test]
fn run_past_the_test_from_inside_an_instruction() {
    // `ret $0x84c7`; from its second byte on a store that ends behind the `je`.
    let asm = r#"__asm__(".text\n.type before,@function\nbefore: jmp 1f+1\n.size before,.-before\nret\n1: .byte 0xc2,0xc7,0x84\n"
        ".type fetch,@function\nfetch: cmpl $0,have(%rip)\nje 2f\nlea avx2(%rip),%rax\nret\n2: xor %eax,%eax\nret\n.size fetch,.-fetch\n.fill 80,1,0xcc\n");
        void before(void); void *fetch(void);
        "#;
    let use_ = "fn *p = (fn *)fetch(); if (p) p(a);";
    proven_in("past-none", &with_have(&asm.replace("jmp 1f+1", "ret"), use_), &[PIE]);
    refused_in("past", &with_have(asm, &format!("{use_} if (argc > 3) before();")), &["named_untested"], false, &[PIE]);
}

/// A landing pad in another part of the function that throws: the handler
/// runs without the jump that leads to that part.
#[test]
fn a_landing_pad_in_a_part_reached_after_the_test() {
    let src = r#"
    extern "C" { __attribute__((used)) int have; void split(struct ops *o); __attribute__((used, noinline)) void thrower(void) { if (!have) throw 1; }
    __attribute__((used)) fn *const unused_base = base; }
    extern void *const catch_all_types;
    __asm__(".text\n.type split,@function\n.globl split\n"
        "split: .cfi_startproc\n.cfi_personality 0x9b,DW.ref.my_personality\n.cfi_lsda 0x1b,.Lmy_lsda\n"
        "push %rbx\n.cfi_def_cfa_offset 16\n.cfi_offset 3,-16\nmov %rdi,%rbx\n"
        "1: call thrower\n2: cmpl $0,have(%rip)\nje 3f\njmp split_cold\n3: pop %rbx\nret\n.cfi_endproc\n.size split,.-split\n"
        ".balign 64\n.type split_cold,@function\n"
        "split_cold: .cfi_startproc\n.cfi_def_cfa_offset 16\n.cfi_offset 3,-16\n"
        "nop\n.Lpad: lea _ZL4avx2Pi(%rip),%rax\nmov %rax,24(%rbx)\npop %rbx\nret\n.cfi_endproc\n.size split_cold,.-split_cold\n"
        ".section .gcc_except_table,\"a\",@progbits\n.balign 4\n.Lmy_lsda: .byte 0xff,0xff,1\n.uleb128 5f-4f\n4:\n"
        ".uleb128 1b-split\n.uleb128 2b-1b\n.uleb128 .Lpad-split\n.uleb128 0\n5:\n.text\n"
        ".section .data.rel.local.DW.ref.my_personality,\"aw\",@progbits\n.balign 8\n.hidden DW.ref.my_personality\n.globl DW.ref.my_personality\nDW.ref.my_personality: .quad __gxx_personality_v0\n.text\n");
    int main(int argc, char **argv) { int a[8] = {argc};
        struct ops *o = (struct ops *)malloc(sizeof *o); o->f = base;
        have = has_avx2(); split(o); o->f(a); printf("%d\n", a[3]); return 0; }"#;
    refused_in("pad", src, &["named_untested"], true, &[PIE]);
    // The same table with its base as a distance: not read, so nothing is said.
    let far = src.replace(".byte 0xff,0xff,1\\n", ".byte 0x1b\\n.long split-.\\n.byte 0xff,1\\n");
    assert_ne!(far, src);
    for (label, f) in build("pad-base", &far, true, &[PIE], false) {
        assert_eq!(sites(&f)[0]["reason"]["code"], "not_complete", "{label}: {f}");
    }
}

// ---- other ways in ----

#[test]
fn a_library_lets_others_in() {
    let lib: &[&str] = &["-fPIC", "-shared"];
    let src = |extra: &str| format!("{INIT}{extra}\nstruct ops *make(void) {{ struct ops *o = malloc(sizeof *o); init(o); return o; }}");
    for (label, f) in build("lib", &src(""), false, &[lib], false) {
        assert_eq!(f["counts"]["unknown"], 0, "{label}: {f}");
        assert_eq!(sites(&f)[0]["evidence"]["kind"], "address_origin", "{label}: {f}");
    }
    // Names without the type of a function: dlsym finds them all the same.
    for (name, extra, code) in [
        ("lib-alias", "__asm__(\".globl also\\n.set also,avx2\\n\");", "outside_entry"),
        ("lib-notype", "__asm__(\".globl also\\n.type also,@notype\\nalso = avx2\\n\");", "outside_entry"),
        ("lib-inner", "__asm__(\".globl also\\n.type also,@notype\\nalso = avx2+4\\n\");", "outside_entry"),
    ] {
        refused_in(name, &src(extra), &[code, "none"], false, &[lib]);
    }
}

/// What the loader calls is entered before any test.
#[test]
fn the_loader_comes_in() {
    let global = "__asm__(\".globl go\\n.set go,avx2\\n\");";
    for (name, how) in [("entry", "-Wl,-e,go"), ("init", "-Wl,-init,go"), ("fini", "-Wl,-fini,go")] {
        let ways: &[&[&str]] = &[&["-fPIE", "-pie", how]];
        refused_in(name, &(INIT.to_string() + global + &main_with("")), &["outside_entry"], false, ways);
    }
}

/// The same for the flag: another module that finds its name can set it.
#[test]
fn a_library_shows_its_flag() {
    let lib: &[&[&str]] = &[&["-fPIC", "-shared"]];
    // `also` stands where `have` does. (An alias would get its type and size.)
    let src = |also: &str| {
        format!("__asm__(\".bss\\n.balign 4\\n{also}.type have,@object\\n.size have,4\\nhave: .zero 4\\n.text\\n\"); extern int have __attribute__((visibility(\"hidden\")));\nNI static void detect(void) {{ if (has_avx2()) have = 1; }}\n{}", INIT.replace("has_avx2()", "have"))
            + "struct ops *make(void) { struct ops *o = malloc(sizeof *o); detect(); init(o); return o; }"
    };
    for (label, f) in build("lib-flag", &src(""), false, lib, false) {
        assert_eq!(f["counts"]["unknown"], 0, "{label}: {f}");
    }
    for (name, extra) in [("lib-flag-notype", ".globl also\\nalso:\\n"), ("lib-flag-nosize", ".globl also\\n.type also,@object\\nalso:\\n")] {
        refused_in(name, &src(extra), &["not_complete", "named_untested"], false, lib);
    }
}

/// One function with a test of its own and a site that only its callers
/// guard: the two proofs are counted apart, because whoever reads the report
/// may accept one of them only.
#[test]
fn the_kinds_are_counted_apart() {
    let src = r#"static int have;
    KEEP __attribute__((target("avx2"))) static void both(int *a) {
        __asm__ volatile("vpaddd %%ymm1,%%ymm1,%%ymm1" ::: "xmm1");
        if (have) { __asm__ volatile("vpaddd %%ymm2,%%ymm2,%%ymm2" ::: "xmm2"); a[0]++; } }
    NI static void init(struct ops *o) { o->f = base; have = has_avx2(); if (have) { BRANCH; o->f = both; } }"#;
    for (label, f) in build("apart", &(src.to_string() + &main_with("")), false, &[PIE], true) {
        let of = |kind: &str| -> u64 {
            f["functions"].as_array().unwrap().iter().filter(|x| x["name"] == "both")
                .flat_map(|x| x["sites"].as_array().unwrap())
                .filter(|s| s["evidence"]["kind"] == kind && s["mnemonic"] == "vpaddd")
                .map(|s| s["count"].as_u64().unwrap()).sum()
        };
        assert_eq!((of("cpuid_branch"), of("address_origin")), (1, 1), "{label}: {f}");
    }
}

/// The second proof is reported, and counts only when it is in the one list.
#[test]
fn what_it_proves_counts_only_when_it_is_told_to() {
    use swarog_doctor::level2::{counts, ORIGIN};
    let d = dir("counts");
    std::fs::write(d.0.join("t.c"), format!("{PRELUDE}{INIT}{}", main_with(""))).unwrap();
    assert!(Command::new("gcc").current_dir(&d.0).args(["-O2", "-w", "t.c", "-o", "t"]).status().unwrap().success());
    let (v, exit) = report(&d.0.join("t"));
    let (sum, f) = (&v["summary"], &v["files"][0]);
    let outside = sum["outside"].as_u64().unwrap();
    assert!(outside > 0);
    let (guarded, held) = if counts(ORIGIN) { (outside, 0) } else { (0, outside) };
    assert_eq!(exit, Some(i32::from(held > 0)), "{v}");
    for c in [sum, &f["counts"]] {
        assert_eq!((c["guarded"].as_u64(), c["unknown"].as_u64(), c["unknown_but_origin"].as_u64()), (Some(guarded), Some(held), Some(held)), "{v}");
    }
    assert_eq!(sum["needs_action"], held);
    for s in sites(f).into_iter().filter(|_| held > 0) {
        assert_eq!((&s["guard"], &s["reason"]["code"]), (&"unknown".into(), &"address_taken".into()), "{s}");
        assert_eq!(s["origin_evidence"]["kind"], ORIGIN, "{s}");
    }
}

/// The human text says what was shown, and why not.
#[test]
fn the_text_for_people() {
    let d = dir("text");
    for (name, extra, want) in [
        ("yes", "", "address_origin: tests "),
        ("no", "fn *volatile keep = avx2;", "origin: the address of avx2 is stored in data at 0x"),
    ] {
        std::fs::write(d.0.join("t.c"), format!("{PRELUDE}{INIT}{extra}{}", main_with(""))).unwrap();
        let bin = d.0.join(name);
        assert!(Command::new("gcc").current_dir(&d.0).args(["-O2", "-w", "t.c", "-o"]).arg(&bin).status().unwrap().success());
        let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
            .args(["doctor", "--target", "ivybridge", "--no-closure", "--verbose"]).arg(&bin).output().unwrap();
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(text.contains(want), "{name}: {text}");
        assert_eq!(text.contains("its address is taken only at "), name == "yes", "{text}");
    }
}
