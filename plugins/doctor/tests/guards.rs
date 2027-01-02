//! Guard detection level 2 on programs compiled here: C with every compiler
//! found (gcc, clang) at -O0 and -O2, as PIE and as a stripped fixed-address
//! file, and Rust. Programs whose guard is right also run, whatever this CPU
//! has: a wrong `guarded` would be a SIGILL on a CPU without the feature.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("swarog-guards-{}-{}", name, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(cmd: &mut Command) -> Option<std::process::Output> {
    match cmd.output() {
        Ok(o) => Some(o),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("{cmd:?}: {e}"),
    }
}

fn doctor(bin: &Path, target: &str) -> Value {
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args(["doctor", "--target", target, "--json", "--no-closure"])
        .arg(bin)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stderr)));
    assert_eq!(v["guard_detection"]["level"], 2);
    let f = v["files"][0].clone();
    // The counts are the sums over the sites, and a function is guarded
    // exactly when all its sites are.
    let mut guarded = 0;
    for x in f["functions"].as_array().unwrap() {
        let sites = x["sites"].as_array().unwrap();
        let all = sites.iter().all(|s| s["guard"] == "guarded");
        assert_eq!(x["guard"] == "guarded", all, "{x}");
        for s in sites.iter().filter(|s| s["guard"] == "guarded") {
            guarded += s["count"].as_u64().unwrap();
            assert!(s["evidence"].is_object() && s["reason"].is_null(), "{s}");
        }
        for s in sites.iter().filter(|s| s["guard"] == "unknown") {
            assert!(s["evidence"].is_null() && s["reason"].is_object(), "{s}");
        }
    }
    assert_eq!(f["counts"]["guarded"], guarded);
    f
}

const PRELUDE: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <cpuid.h>
#include <immintrin.h>
#define NI __attribute__((noinline))
int n = 8;
NI __attribute__((target("avx2"))) static void avx2(int *a) {
    __m256i v = _mm256_loadu_si256((const __m256i *)a);
    _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));
}
NI static void base(int *a) { for (int i = 0; i < n; i++) a[i] += a[i]; }
__attribute__((unused)) static unsigned cpuid_bit(unsigned leaf, char reg, int bit) {
    unsigned a, b, c, d;
    if (leaf == 1) { __cpuid(1, a, b, c, d); }
    else if (leaf == 7) { __cpuid_count(7, 0, a, b, c, d); }
    else { __cpuid(0x80000001, a, b, c, d); }
    return ((reg == 'b' ? b : reg == 'c' ? c : d) >> bit) & 1;
}
__attribute__((unused)) static int os_ymm(void) {
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    if ((c & (3u << 27)) != (3u << 27)) return 0;
    __asm__ volatile("xgetbv" : "=a"(a), "=d"(d) : "c"(0));
    return (a & 6) == 6;
}
__attribute__((unused)) static int has_avx2(void) {
    unsigned a, b, c, d;
    if (!os_ymm()) return 0;
    __cpuid_count(7, 0, a, b, c, d);
    return (b >> 5) & 1;
}
__attribute__((unused)) static int has_sse42(void) {
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    return (c >> 20) & 1;
}
"#;

const ARRAY: &str = "int a[8]; for (int i = 0; i < 8; i++) a[i] = i + argc;";

struct Built {
    label: String,
    file: Value,
}

/// Builds `PRELUDE` + `src` in every variant and runs the doctor on each.
/// `runs`: the program must also exit with 0 here.
fn build(name: &str, src: &str, opts: &[&str], runs: bool) -> Vec<Built> {
    let d = work_dir(name);
    let text = format!("{PRELUDE}\n{}", src.replace("ARRAY", ARRAY));
    std::fs::write(d.join("t.c"), text).unwrap();
    let mut out = Vec::new();
    for cc in ["gcc", "clang"] {
        for opt in opts {
            for (kind, flags) in [
                ("pie", &["-fPIE", "-pie"][..]),
                ("fixed-stripped", &["-fno-pie", "-no-pie", "-s"][..]),
                ("pie-stripped", &["-fPIE", "-pie", "-s"][..]),
            ] {
                let bin = d.join(format!("{cc}{opt}-{kind}"));
                let mut c = Command::new(cc);
                c.current_dir(&d)
                    .arg(opt)
                    .args(flags)
                    .args(["t.c", "-o"])
                    .arg(&bin);
                let Some(o) = run(&mut c) else {
                    eprintln!("{cc} not found: skipped");
                    break;
                };
                assert!(
                    o.status.success(),
                    "{c:?}: {}",
                    String::from_utf8_lossy(&o.stderr)
                );
                if runs {
                    let o = Command::new(&bin).output().unwrap();
                    assert!(o.status.success(), "{bin:?} {}", o.status);
                }
                out.push(Built {
                    label: format!("{name}: {cc} {opt} {kind}"),
                    file: doctor(&bin, "ivybridge"),
                });
            }
        }
    }
    assert!(!out.is_empty(), "no C compiler found");
    out
}

const ALL: &[&str] = &["-O0", "-O2"];

/// Builds that may stay `unknown`, with why: (label part, text in the
/// report). Every other build must be `guarded`.
type Misses<'a> = &'a [(&'a str, &'a str)];

/// A stripped fixed-address file has no unwind entries for the start-up code
/// and libgcc's `__cpu_indicator_init`: the flag is used by code outside every
/// known function, or its bounds are unknown. Or numbers in that code are by
/// chance the distance to the function that is looked at, which depends on
/// where the linker and its version put both.
const STRIPPED_FIXED: Misses = &[
    ("fixed-stripped", "could make an address of"),
    ("fixed-stripped", "outside every known function"),
    ("fixed-stripped", "no symbol gives the object's bounds"),
];

fn guarded(name: &str, src: &str, opts: &[&str]) -> Vec<Built> {
    guarded_but(name, src, opts, STRIPPED_FIXED)
}

/// `guarded`, with known misses of level 2 besides `STRIPPED_FIXED`: builds
/// (label parts) that may stay `unknown`. Each is listed in
/// `docs/swarog-doctor.md`; an `unknown` is a miss, never a wrong answer.
fn guarded_except(name: &str, src: &str, opts: &[&str], builds: &[&str]) -> Vec<Built> {
    let mut m: Vec<(&str, &str)> = STRIPPED_FIXED.to_vec();
    m.extend(builds.iter().map(|b| (*b, "")));
    guarded_but(name, src, opts, &m)
}

fn guarded_but(name: &str, src: &str, opts: &[&str], misses: Misses) -> Vec<Built> {
    let v = build(name, src, opts, true);
    let mut bad = Vec::new();
    for b in &v {
        let c = &b.file["counts"];
        let text = b.file.to_string();
        let allowed = misses
            .iter()
            .any(|(l, r)| b.label.contains(l) && text.contains(r));
        if c["unknown"] != 0 && !allowed {
            bad.push(format!("{}: {}", b.label, &text[..text.len().min(1500)]));
        }
        if c["unknown"] == 0 {
            assert!(
                c["guarded"].as_u64().unwrap() > 0,
                "{}: {}",
                b.label,
                b.file
            );
            let f = b.file["findings"].as_array().unwrap();
            assert!(f.is_empty(), "{}: {f:?}", b.label);
        }
    }
    assert!(
        bad.is_empty(),
        "{} builds not proven:\n{}",
        bad.len(),
        bad.join("\n")
    );
    v.into_iter()
        .filter(|b| b.file["counts"]["unknown"] == 0)
        .collect()
}

/// No site may be `guarded`; `code` is the reason of every one, when given.
fn unknown(name: &str, src: &str, opts: &[&str], code: Option<&str>) -> Vec<Built> {
    let v = build(name, src, opts, false);
    for b in &v {
        let c = &b.file["counts"];
        assert_eq!(c["guarded"], 0, "{}: {}", b.label, b.file);
        assert!(
            c["unknown"].as_u64().unwrap() > 0,
            "{}: {}",
            b.label,
            b.file
        );
        if let Some(code) = code {
            for f in b.file["functions"].as_array().unwrap() {
                for s in f["sites"].as_array().unwrap() {
                    assert_eq!(s["reason"]["code"], code, "{}: {}", b.label, f);
                }
            }
        }
    }
    v
}

// ---- ifunc resolvers: proven only for what they test ----

/// `add` is an ifunc whose resolver is `body`.
fn ifunc(body: &str, extra: &str) -> String {
    format!(
        r#"typedef void fn(int *);
        NI static fn *resolve(void) {{ __builtin_cpu_init(); {body} }}
        void add(int *) __attribute__((ifunc("resolve")));
        {extra}
        int main(int argc, char **argv) {{ ARRAY
            add(a); printf("%d\n", a[3]); return 0; }}"#
    )
}

#[test]
fn ifunc_resolver_that_tests_the_feature() {
    for (name, body) in [
        (
            "ifunc-builtin",
            r#"return __builtin_cpu_supports("avx2") ? avx2 : base;"#,
        ),
        ("ifunc-cpuid", "if (has_avx2()) return avx2; return base;"),
        ("ifunc-cmov", "fn *f = base; if (has_avx2()) f = avx2; return f;"),
        // Several levels: GCC selects with `cmov` through rdx.
        (
            "ifunc-levels",
            r#"if (__builtin_cpu_supports("avx512f")) return base;
               if (__builtin_cpu_supports("bmi2")) return base + 0;
               return __builtin_cpu_supports("avx2") ? avx2 : base;"#,
        ),
    ] {
        for b in guarded(name, &ifunc(body, ""), ALL) {
            let f = &b.file["functions"][0];
            assert_eq!(f["evidence"]["kind"], "ifunc", "{}: {f}", b.label);
            assert!(f["evidence"]["resolver"].is_string(), "{}: {f}", b.label);
            let tests = f["evidence"]["tests"].to_string();
            assert!(tests.contains("\"avx2\""), "{}: {tests}", b.label);
        }
    }
}

#[test]
fn ifunc_resolver_that_tests_another_feature() {
    for b in unknown(
        "ifunc-wrong",
        &ifunc(
            r#"return __builtin_cpu_supports("sse4.2") ? avx2 : base;"#,
            "",
        ),
        ALL,
        None,
    ) {
        // A stripped fixed-address file cannot follow libgcc's flag at all.
        if b.label.contains("fixed-stripped") {
            continue;
        }
        let f = b.file["findings"].as_array().unwrap();
        assert!(
            f.iter().any(|x| x["code"] == "wrong_feature_test"),
            "{}: {}",
            b.label,
            b.file
        );
    }
}

#[test]
fn ifunc_resolver_that_does_not_prove_it() {
    for (name, body) in [
        ("ifunc-always", "return avx2;"),
        (
            "ifunc-two-paths",
            "if (has_avx2()) return avx2; if (has_sse42()) return avx2; return base;",
        ),
        (
            "ifunc-or",
            "if (has_sse42() || has_avx2()) return avx2; return base;",
        ),
        (
            "ifunc-inverted",
            "if (!has_avx2()) return avx2; return base;",
        ),
        (
            "ifunc-stores",
            "static fn *volatile keep; keep = avx2; return has_avx2() ? keep : base;",
        ),
    ] {
        unknown(name, &ifunc(body, ""), ALL, None);
    }
}

/// The resolver's result goes through arithmetic the analysis does not
/// follow. The other, guarded, call must not stand for what the resolver
/// returns.
#[test]
fn ifunc_result_that_cannot_be_followed() {
    let src = ifunc(
        "return (fn *)((long)avx2 + zero);",
        "static volatile long zero;",
    )
    .replace("typedef void fn(int *);", "typedef void fn(int *);\nextern volatile long zero_;")
    .replace("extern volatile long zero_;", "static volatile long zero;")
    .replace("static volatile long zero;\n        int main", "\n        int main")
    .replace("add(a); printf", "add(a); if (has_avx2()) avx2(a); printf");
    for b in unknown("ifunc-arithmetic", &src, ALL, None) {
        let fs = b.file["functions"].to_string();
        assert!(fs.contains("unknown"), "{}: {fs}", b.label);
    }
}

/// The resolver names the implementation but the analysis does not see it
/// returned: whatever becomes of the address, the other, guarded, call does
/// not stand for it.
#[test]
fn ifunc_address_named_and_not_returned() {
    let src = ifunc(
        r#"__asm__ volatile("lea avx2(%%rip), %%r11" ::: "r11"); return base;"#,
        "",
    )
    .replace("add(a); printf", "add(a); if (has_avx2()) avx2(a); printf");
    unknown("ifunc-named", &src, ALL, Some("ifunc_not_followed"));
}

#[test]
fn ifunc_implementation_reachable_another_way() {
    let body = "return has_avx2() ? avx2 : base;";
    for (name, extra) in [
        (
            "ifunc-called",
            "NI void direct(int *a) { if (n > 100) avx2(a); }",
        ),
        ("ifunc-stored", "fn *volatile elsewhere = avx2;"),
        (
            "ifunc-taken",
            "NI void take(void (**p)(int *)) { *p = avx2; }",
        ),
    ] {
        // `direct` and `take` must be called: unused code proves nothing.
        let mut src = ifunc(body, extra);
        if name == "ifunc-called" {
            src = src.replace("add(a); printf", "add(a); direct(a); printf");
        }
        if name == "ifunc-taken" {
            src = src.replace(
                "add(a); printf",
                "add(a); { fn *q; take(&q); if (n > 100) q(a); } printf",
            );
        }
        unknown(name, &src, ALL, None);
    }
}

/// An implementation that other modules can call by name is not reached
/// through the resolver only.
#[test]
fn ifunc_implementation_exported_from_a_library() {
    let src = format!(
        r#"{PRELUDE}
        typedef void fn(int *);
        NI __attribute__((target("avx2"))) void impl(int *a) {{ avx2(a); }}
        static fn *resolve(void) {{ return has_avx2() ? impl : base; }}
        void add(int *) __attribute__((ifunc("resolve")));"#
    );
    let d = work_dir("ifunc-exported");
    std::fs::write(d.join("l.c"), src).unwrap();
    for cc in ["gcc", "clang"] {
        for opt in ALL {
            let lib = d.join(format!("lib{cc}{opt}.so"));
            let mut c = Command::new(cc);
            c.current_dir(&d)
                .args([opt, "-fPIC", "-shared", "l.c", "-o"])
                .arg(&lib);
            let Some(o) = run(&mut c) else {
                eprintln!("{cc} not found: skipped");
                break;
            };
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let f = doctor(&lib, "ivybridge");
            // The site is in `avx2`, reached through `impl`, which any
            // module can call.
            assert_eq!(f["counts"]["guarded"], 0, "{cc} {opt}: {f}");
            assert!(f["counts"]["unknown"].as_u64() > Some(0), "{cc} {opt}: {f}");
        }
    }
}

/// A resolver that another function jumps to, and into: what the jumping
/// code tested does not hold when the loader calls the resolver.
#[test]
fn ifunc_resolver_also_jumped_to() {
    let src = r#"
    __attribute__((used)) int have;
    __attribute__((used)) NI static void impl(int *a) { avx2(a); }
    __asm__(".text\n"
            ".type resolve,@function\n"
            "resolve: lea impl(%rip),%rax\n"
            "ret\n"
            // Entered only by `hop` when its test fails: no return.
            "1: ud2\n"
            ".size resolve,.-resolve\n"
            ".type hop,@function\n"
            "hop: cmpl $0,have(%rip)\n"
            " je 2f\n"
            " jmp resolve\n"
            "2: jmp 1b\n"
            ".size hop,.-hop\n"
            ".globl add\n"
            ".hidden add\n"
            ".type add,@gnu_indirect_function\n"
            ".set add,resolve\n");
    void add(int *);
    void *hop(void);
    int main(int argc, char **argv) { ARRAY
        have = has_avx2();
        add(a); if (argc > 100) hop(); printf("%d\n", a[3]); return 0; }"#;
    unknown("ifunc-jumped", src, ALL, None);
}

/// A constructor in `.init_array` runs before any test, whatever guarded
/// calls it also has.
#[test]
fn constructor_is_not_guarded_by_a_guarded_call() {
    unknown(
        "constructor",
        r#"static int w[8];
        // Read at run time: clang would else run the constructor itself.
        static volatile int seed;
        NI __attribute__((constructor)) static void early(void) { w[0] = seed; avx2(w); }
        int main(int argc, char **argv) { ARRAY
            if (has_avx2()) early(); printf("%d\n", a[3]); return 0; }"#,
        ALL,
        None,
    );
}

/// Code a branch reaches in the middle of an instruction.
#[test]
fn instruction_inside_another() {
    // `jmp` over one byte that the linear decoding takes for the start of a
    // `movabs`, which then swallows the AVX2 instruction.
    let src = r#"
    NI static void hidden(int *a) {
        __asm__ volatile(".byte 0xeb,0x02,0x48,0xb8\n"
                         "vpaddd %%ymm0,%%ymm0,%%ymm0\n"
                         ".byte 0x90,0x90,0x90,0x90,0x90,0x90\n" ::: "xmm0");
    }
    int main(int argc, char **argv) { ARRAY
        if (has_avx2()) hidden(a); printf("%d\n", a[3]); return 0; }"#;
    for b in build("overlap", src, ALL, false) {
        let text = b.file["functions"].to_string();
        assert!(
            text.contains("overlapping_instructions"),
            "{}: {text}",
            b.label
        );
    }
}

#[test]
fn ifunc_resolver_without_the_operating_system_test() {
    let v = build(
        "ifunc-no-os",
        &ifunc(
            "if (cpuid_bit(7, 'b', 5)) return avx2; return base;",
            "",
        ),
        ALL,
        false,
    );
    for b in v {
        assert_eq!(b.file["counts"]["unknown"], 0, "{}: {}", b.label, b.file);
        let f = b.file["findings"].as_array().unwrap();
        assert!(
            f.iter().any(|x| x["code"] == "missing_os_check"),
            "{}: {f:?}",
            b.label
        );
    }
}

#[test]
fn target_clones_of_gcc_and_clang() {
    let v = guarded(
        "clones",
        r#"typedef int v8 __attribute__((vector_size(32)));
        typedef float f8 __attribute__((vector_size(32)));
        __attribute__((target_clones("avx512f", "avx2", "avx", "default"))) static void half(float *a) {
            f8 x; memcpy(&x, a, 32); x *= 0.5f; memcpy(a, &x, 32); }
        __attribute__((target_clones("avx2", "default"))) static void twice(int *a) {
            v8 x; memcpy(&x, a, 32); x += x; memcpy(a, &x, 32); }
        int main(int argc, char **argv) { ARRAY
            twice(a); float g[8] = {(float)argc}; half(g); a[0] += (int)g[0];
            if (has_avx2()) avx2(a); printf("%d\n", a[3]); return 0; }"#,
        ALL,
    );
    for b in &v {
        let fs = b.file["functions"].as_array().unwrap();
        assert!(
            fs.iter().any(|f| f["evidence"]["kind"] == "ifunc"),
            "{}: {}",
            b.label,
            b.file
        );
    }
    assert!(v.iter().any(|b| b.label.contains("pie-stripped")));
}

// ---- guards that must be proven ----

#[test]
fn builtin_cpu_supports() {
    let v = guarded(
        "supports",
        r#"int main(int argc, char **argv) { ARRAY
            __builtin_cpu_init();
            if (__builtin_cpu_supports("avx2")) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
    );
    for b in v {
        let e = &b.file["functions"][0]["evidence"];
        assert_eq!(e["kind"], "cpuid_branch", "{}", b.label);
        let tests: Vec<&str> = e["tests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect();
        assert!(tests.contains(&"avx2"), "{}: {tests:?}", b.label);
        // libgcc checks XGETBV before it reports AVX2.
        assert_eq!(e["os_support_checked"], true, "{}", b.label);
        assert!(!e["branches"].as_array().unwrap().is_empty(), "{}", b.label);
        assert!(!e["callers"].as_array().unwrap().is_empty(), "{}", b.label);
        let flags = b.file["mechanisms"]["feature_flags"].as_array().unwrap();
        assert!(
            flags.iter().any(|f| f["runtime"] == "cpu_model"),
            "{}: {flags:?}",
            b.label
        );
    }
}

#[test]
fn own_flag_from_handwritten_cpuid() {
    guarded(
        "flag",
        r#"static int have;
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            if (have) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
    );
}

#[test]
fn lazily_initialised_tristate_flag() {
    // As RustCrypto's cpufeatures: 0xff until the first use. Known miss,
    // not analysed yet: clang -O0.
    guarded_except(
        "tristate",
        r#"static unsigned char state = 0xff;
        NI static int get(void) {
            unsigned char s = state;
            if (s == 0xff) { s = has_avx2(); state = s; }
            return s == 1;
        }
        int main(int argc, char **argv) { ARRAY
            if (get()) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        &["clang -O0"],
    );
}

#[test]
fn guard_outside_and_inside_a_loop() {
    guarded(
        "loop",
        r#"static int have;
        NI static void inside(int *a, int k) { for (int i = 0; i < k; i++) { if (have) avx2(a); else base(a); } }
        NI static void outside(int *a, int k) {
            if (have) { for (int i = 0; i < k; i++) avx2(a); } else { for (int i = 0; i < k; i++) base(a); } }
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            inside(a, argc + 2); outside(a, argc + 1);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
    );
}

#[test]
fn tail_calls_and_guarded_callees() {
    // At -O2 `dispatch` jumps to avx2 or a wrapper of it; the wrapper's only
    // callers are guarded.
    guarded(
        "tail",
        r#"static int have;
        NI static void wrapper(int *a) { a[0]++; avx2(a); }
        NI static void dispatch(int *a) { if (have) { wrapper(a); return; } base(a); }
        NI static void direct(int *a) { if (have) avx2(a); else base(a); }
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            dispatch(a); direct(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
    );
}

#[test]
fn early_return_and_exit() {
    guarded(
        "early",
        r#"static int have;
        NI static int f(int *a) { if (!have) return 0; avx2(a); return 1; }
        NI static void need(void) { if (!have) exit(0); }
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            if (!f(a)) base(a);
            need();
            avx2(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
    );
}

#[test]
fn levels_and_combined_masks() {
    // Known miss, not analysed yet: gcc -O2.
    guarded_except(
        "levels",
        r#"static int level; static unsigned caps;
        int main(int argc, char **argv) { ARRAY
            level = has_avx2() ? 2 : has_sse42() ? 1 : 0;
            caps = (has_sse42() ? 4 : 0) | (has_avx2() ? 16 : 0);
            if (level >= 2) avx2(a);
            if (level > 1 && argc > 1) avx2(a);
            if ((caps & 20) == 20) avx2(a);
            if (caps & 16) avx2(a);
            base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        &["gcc -O2"],
    );
}

#[test]
fn switch_on_a_level() {
    guarded(
        "switch",
        r#"static int level;
        int main(int argc, char **argv) { ARRAY
            level = has_avx2() ? 5 : has_sse42() ? 1 : 0;
            switch (level) {
            case 0: base(a); break;
            case 1: a[1] = 4; base(a); break;
            case 2: a[2]++; break;
            case 3: a[3] += 7; break;
            case 4: a[4] = a[5]; break;
            case 5: avx2(a); break;
            }
            printf("%d\n", a[3]); return 0; }"#,
        &["-O2"],
    );
}

#[test]
fn function_pointer_set_by_the_test() {
    // Known miss, not analysed yet: gcc -O2 (clang -O2 is proven).
    guarded_except(
        "pointer",
        r#"typedef void fn(int *);
        static fn *impl;
        int main(int argc, char **argv) { ARRAY
            impl = has_avx2() ? avx2 : base;
            impl(a);
            printf("%d\n", a[3]); return 0; }"#,
        &["-O2"],
        &["gcc -O2"],
    );
}

#[test]
fn mixed_function_reports_each_site() {
    // One lzcnt behind its flag (as in miniaudio), one not.
    let src = r#"static int have;
        NI static long f(unsigned long x, int k) {
            long r = 0;
            if (have) { unsigned long y; __asm__("lzcnt %1, %0" : "=r"(y) : "r"(x)); r = y; }
            if (k > 5) { unsigned long y; __asm__("lzcnt %1, %0" : "=r"(y) : "r"(x + 1)); r += y; }
            return r;
        }
        int main(int argc, char **argv) {
            have = cpuid_bit(0x80000001, 'c', 5);
            printf("%ld\n", f(argc, argc)); return 0; }"#;
    for b in build("mixed", src, ALL, false) {
        // Only f's lzcnt sites (gcc -O0 keeps the unused avx2 too).
        let mut sites: Vec<(u64, String)> = Vec::new();
        for x in b.file["functions"].as_array().unwrap() {
            for g in x["sites"].as_array().unwrap() {
                if g["mnemonic"] == "lzcnt" {
                    for a in g["addresses"].as_array().unwrap() {
                        let a = u64::from_str_radix(&a.as_str().unwrap()[2..], 16).unwrap();
                        sites.push((a, g["guard"].as_str().unwrap().to_string()));
                    }
                }
            }
        }
        sites.sort();
        let states: Vec<&str> = sites.iter().map(|x| x.1.as_str()).collect();
        // The first is behind the flag, the second is not.
        assert_eq!(states, ["guarded", "unknown"], "{}: {}", b.label, b.file);
    }
}

#[test]
fn guard_reached_through_a_helper_that_fills_a_struct() {
    guarded(
        "struct",
        r#"struct cpu { int sse42, avx2; };
        static struct cpu cpu;
        NI static void detect(struct cpu *c) { c->sse42 = has_sse42(); c->avx2 = has_avx2(); }
        int main(int argc, char **argv) { ARRAY
            detect(&cpu);
            if (cpu.avx2) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        &["-O2"],
    )
    .iter()
    .for_each(|b| {
        assert!(
            b.file["counts"]["guarded"].as_u64() > Some(0),
            "{}",
            b.label
        )
    });
}

// ---- must not be guarded ----

#[test]
fn wrong_feature_is_a_finding() {
    for (name, test, tested, passes) in [
        ("wrong-sse42", "has_sse42()", "sse4_2", true),
        ("wrong-sse2", "cpuid_bit(1, 'd', 26)", "sse2", true),
        // Bit 5 of ecx instead of ebx.
        ("wrong-reg", "cpuid_bit(7, 'c', 5)", "waitpkg", false),
        ("wrong-bmi2", "cpuid_bit(7, 'b', 8)", "bmi2", false),
        (
            "wrong-fma",
            "(os_ymm() && cpuid_bit(1, 'c', 12))",
            "fma",
            false,
        ),
    ] {
        let src = format!(
            r#"static int have;
            int main(int argc, char **argv) {{ ARRAY
                have = {test};
                if (have) avx2(a); else base(a);
                printf("%d\n", a[3]); return 0; }}"#
        );
        for b in unknown(name, &src, &["-O2"], Some("other_feature_tested")) {
            let f = b.file["findings"].as_array().unwrap();
            assert!(!f.is_empty(), "{}: {}", b.label, b.file);
            for x in f {
                assert_eq!(x["code"], "wrong_feature_test", "{}: {x}", b.label);
                assert!(
                    x["tested"].as_array().unwrap().iter().any(|t| t == tested),
                    "{}: {x}",
                    b.label
                );
                assert_eq!(x["target_passes"], passes, "{}: {x}", b.label);
                assert_eq!(x["needs"], serde_json::json!(["avx2"]), "{}: {x}", b.label);
            }
        }
    }
}

#[test]
fn builtin_test_of_another_feature() {
    let v = unknown(
        "builtin-wrong",
        r#"int main(int argc, char **argv) { ARRAY
            __builtin_cpu_init();
            if (__builtin_cpu_supports("sse4.2")) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        Some("other_feature_tested"),
    );
    for b in v {
        assert_eq!(
            b.file["findings"][0]["code"], "wrong_feature_test",
            "{}",
            b.label
        );
    }
}

#[test]
fn missing_os_check_is_a_finding() {
    let src = r#"static int have;
        int main(int argc, char **argv) { ARRAY
            have = cpuid_bit(7, 'b', 5);
            if (have) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#;
    for b in build("no-os", src, &["-O2"], false) {
        assert_eq!(b.file["counts"]["unknown"], 0, "{}: {}", b.label, b.file);
        assert_eq!(
            b.file["findings"][0]["code"], "missing_os_check",
            "{}",
            b.label
        );
        assert_eq!(
            b.file["functions"][0]["evidence"]["os_support_checked"], false,
            "{}",
            b.label
        );
    }
}

#[test]
fn guard_on_one_of_two_paths() {
    for (name, body) in [
        (
            "two-calls",
            "if (have) avx2(a); else base(a); if (argc > 3) avx2(a);",
        ),
        ("or", "if (have || argc > 3) avx2(a); else base(a);"),
        ("inverted", "if (!have) avx2(a); else base(a);"),
        (
            "goto",
            "if (argc > 3) goto go; if (!have) return 0; a[0]++; go: avx2(a);",
        ),
        (
            "loop-entry",
            "int i = 0; do { avx2(a); if (!have) break; } while (i++ < argc);",
        ),
        ("before", "avx2(a); if (have) base(a);"),
    ] {
        let src = format!(
            r#"static int have;
            int main(int argc, char **argv) {{ ARRAY
                have = has_avx2();
                {body}
                printf("%d\n", a[3]); return 0; }}"#
        );
        unknown(name, &src, ALL, None);
    }
}

#[test]
fn one_unguarded_caller_is_enough() {
    unknown(
        "callers",
        r#"static int have;
        NI static void wrapper(int *a) { a[0]++; avx2(a); }
        NI static void good(int *a) { if (have) wrapper(a); else base(a); }
        NI static void bad(int *a) { a[1]++; wrapper(a); a[2]++; }
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            good(a); if (argc > 3) bad(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        Some("unguarded_call"),
    );
}

#[test]
fn a_flag_that_anything_else_can_set() {
    for (name, decl, set) in [
        (
            "argv",
            "static int have;",
            "have = has_avx2(); if (argc > 3) have = 1;",
        ),
        (
            "atoi",
            "static int have;",
            "have = has_avx2(); if (argc > 3) have = atoi(argv[1]);",
        ),
        (
            "initial",
            "static int have = 1;",
            "if (argc > 1) have = has_avx2();",
        ),
        (
            "scanf",
            "static int have;",
            "have = has_avx2(); if (argc > 3) sscanf(argv[1], \"%d\", &have);",
        ),
        (
            "memset",
            "static int have;",
            "have = has_avx2(); if (argc > 3) memset(&have, argc, 4);",
        ),
        (
            "index",
            "static int flags[4];\n#define have flags[2]",
            "have = has_avx2(); if (argc > 1) flags[argc] = 1;",
        ),
        (
            "index-biased",
            "static int flags[4]; static int other;\n#define have flags[2]",
            "have = has_avx2(); for (int i = 1; i < argc; i++) flags[i - 1] = other = i;",
        ),
        (
            "count-down",
            "static int flags[4];\n#define have flags[2]",
            "have = has_avx2(); for (int *p = flags + 4; argc > 5 && p != flags; ) *--p = argc;",
        ),
        (
            "wide-store",
            "static struct { char s[60]; int f; } g;\n#define have g.f",
            "have = has_avx2(); if (argc > 1) memset(g.s + argc, argc, 60);",
        ),
        (
            "pointer-table",
            "static int have; int *volatile where = &have;",
            "have = has_avx2(); if (argc > 3) *where = 1;",
        ),
        (
            "env",
            "static unsigned have;",
            "have = has_avx2(); { char *e = getenv(\"CAPS\"); if (e) have |= strtoul(e, 0, 0); }",
        ),
    ] {
        let src = format!(
            r#"{decl}
            int main(int argc, char **argv) {{ ARRAY
                {set}
                if (have) avx2(a); else base(a);
                printf("%d\n", a[3]); return 0; }}"#
        );
        unknown(name, &src, ALL, None);
    }
}

#[test]
fn a_local_copy_whose_address_is_passed_on() {
    unknown(
        "local",
        r#"static int have;
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            int ok = have;
            if (argc > 3) sscanf(argv[1], "%d", &ok);
            if (ok) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        None,
    );
}

#[test]
fn off_by_one_level() {
    unknown(
        "level-off",
        r#"static int level;
        int main(int argc, char **argv) { ARRAY
            level = has_avx2() ? 2 : has_sse42() ? 1 : 0;
            if (level >= 1) avx2(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        None,
    );
}

#[test]
fn address_taken_and_uncalled_functions() {
    unknown(
        "table",
        r#"typedef void fn(int *);
        static fn *const table[2] = { base, avx2 };
        static int have;
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            if (have) avx2(a);
            table[argc > 1](a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        Some("address_taken"),
    );
    // A pointer that both an AVX2 test and the command line can select.
    unknown(
        "pointer-mixed",
        r#"typedef void fn(int *);
        static fn *impl = base;
        int main(int argc, char **argv) { ARRAY
            if (has_avx2()) impl = avx2;
            if (argc > 4) impl = avx2;
            impl(a);
            printf("%d\n", a[3]); return 0; }"#,
        ALL,
        None,
    );
    // Only called by itself and a function nothing calls.
    unknown(
        "uncalled",
        r#"NI __attribute__((used)) static void dead(int *a, int k) { avx2(a); if (k) dead(a, k - 1); }
        int main(int argc, char **argv) { ARRAY
            printf("%d\n", a[3] + has_avx2()); return 0; }"#,
        ALL,
        None,
    );
}

/// A flag and a function other modules can reach.
#[test]
fn exported_flag_and_function() {
    let d = work_dir("exported");
    let body = r#"int have;
        __attribute__((constructor)) static void init(void) { have = has_avx2(); }
        void work(int *a) { if (have) avx2(a); else base(a); }"#;
    for (name, body, guarded) in [
        ("flag", body.to_string(), false),
        (
            "hidden",
            body.replacen(
                "int have",
                "__attribute__((visibility(\"hidden\"))) int have",
                1,
            ),
            true,
        ),
        (
            "function",
            body.replacen("int have", "static int have", 1)
                + "\n__attribute__((target(\"avx2\"))) void direct(int *a) { avx2(a); }",
            false,
        ),
    ] {
        std::fs::write(d.join("l.c"), format!("{PRELUDE}{body}")).unwrap();
        for cc in ["gcc", "clang"] {
            let so = d.join(format!("{cc}-{name}.so"));
            let mut c = Command::new(cc);
            c.current_dir(&d)
                .args(["-O2", "-fPIC", "-shared", "l.c", "-o"])
                .arg(&so);
            let Some(o) = run(&mut c) else { continue };
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let f = doctor(&so, "ivybridge");
            assert_eq!(
                f["counts"]["guarded"].as_u64() > Some(0),
                guarded,
                "{cc} {name}: {f}"
            );
            assert_eq!(
                f["counts"]["unknown"].as_u64() == Some(0),
                guarded,
                "{cc} {name}: {f}"
            );
        }
    }
    // An executable that exports its flag (-rdynamic): a library it loads
    // can write it, although every access in this file is direct.
    let exe = r#"int have;
        NI static void work(int *a) { if (have) avx2(a); else base(a); }
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            work(a);
            printf("%d\n", a[3]); return 0; }"#;
    std::fs::write(
        d.join("e.c"),
        format!("{PRELUDE}{}", exe.replace("ARRAY", ARRAY)),
    )
    .unwrap();
    for cc in ["gcc", "clang"] {
        let bin = d.join(format!("{cc}-rdynamic"));
        let mut c = Command::new(cc);
        c.current_dir(&d)
            .args(["-O2", "-rdynamic", "e.c", "-o"])
            .arg(&bin);
        let Some(o) = run(&mut c) else { continue };
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let f = doctor(&bin, "ivybridge");
        assert_eq!(f["counts"]["guarded"], 0, "{cc} rdynamic: {f}");
        assert!(f.to_string().contains("is exported"), "{cc} rdynamic: {f}");
    }
}

/// An exception handler runs after a throw from anywhere in the try block,
/// not only from its guarded part.
#[test]
fn exception_handlers_start_with_nothing_proven() {
    let d = work_dir("eh");
    let src = r#"
        NI static void may_throw(int k) { if (k > n) throw k; }
        static int have;
        NI static int f(int *a, int k) {
            try { may_throw(k + 1); if (have) { may_throw(k); a[1]++; may_throw(k + 2); } }
            catch (int x) { avx2(a); return x; }
            return 0;
        }
        int main(int argc, char **argv) { ARRAY
            have = has_avx2();
            printf("%d\n", f(a, argc)); return 0; }"#;
    std::fs::write(
        d.join("t.cc"),
        format!("{PRELUDE}{}", src.replace("ARRAY", ARRAY)),
    )
    .unwrap();
    for cc in ["g++", "clang++"] {
        for opt in ALL {
            let bin = d.join(format!("{cc}{opt}"));
            let mut c = Command::new(cc);
            c.current_dir(&d).args([opt, "t.cc", "-o"]).arg(&bin);
            let Some(o) = run(&mut c) else { continue };
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let f = doctor(&bin, "ivybridge");
            assert_eq!(f["counts"]["guarded"], 0, "{cc} {opt}: {f}");
        }
    }
}

/// AVX-512 needs more operating-system support than AVX.
#[test]
fn avx512_needs_its_own_test_and_state() {
    let work = r#"
        NI __attribute__((target("avx512f"))) static void avx512(int *a) {
            __m512i v = _mm512_set1_epi32(a[0]);
            _mm512_storeu_si512(a, _mm512_add_epi32(v, v)); }
        static int os_zmm(void) { unsigned a, d;
            if (!os_ymm()) return 0;
            __asm__ volatile("xgetbv" : "=a"(a), "=d"(d) : "c"(0));
            return (a & 0xe6) == 0xe6; }
        static int have;
        int main(int argc, char **argv) { int a[16]; for (int i = 0; i < 16; i++) a[i] = i + argc;
            have = TEST;
            if (have) avx512(a); else base(a);
            printf("%d\n", a[3]); return 0; }"#;
    for b in unknown(
        "avx512-avx2",
        &work.replace("TEST", "has_avx2() && os_zmm()"),
        &["-O2"],
        None,
    ) {
        assert_eq!(
            b.file["findings"][0]["code"], "wrong_feature_test",
            "{}",
            b.label
        );
    }
    guarded(
        "avx512",
        &work.replace("TEST", "os_zmm() && cpuid_bit(7, 'b', 16)"),
        &["-O2"],
    );
    let ymm_only = work.replace("TEST", "os_ymm() && cpuid_bit(7, 'b', 16)");
    for b in build("avx512-ymm", &ymm_only, &["-O2"], false) {
        assert_eq!(b.file["counts"]["unknown"], 0, "{}", b.label);
        assert_eq!(
            b.file["findings"][0]["code"], "missing_os_check",
            "{}",
            b.label
        );
    }
}

// ---- Rust ----

const RUST: &str = r#"
use std::arch::x86_64::*;
#[target_feature(enable = "avx2")]
#[inline(never)]
unsafe fn avx2(a: &mut [i32; 8]) {
    let v = _mm256_loadu_si256(a.as_ptr() as *const __m256i);
    _mm256_storeu_si256(a.as_mut_ptr() as *mut __m256i, _mm256_add_epi32(v, v));
}
#[inline(never)]
fn base(a: &mut [i32; 8]) { for x in a.iter_mut() { *x = x.wrapping_add(*x); } }

// The scheme of RustCrypto's cpufeatures.
#[allow(dead_code)]
mod flag {
    use std::arch::x86_64::*;
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static STORAGE: AtomicU8 = AtomicU8::new(u8::MAX);
    #[allow(unused_unsafe)]
    #[inline(never)]
    fn detect() -> bool {
        unsafe {
            let c1 = __cpuid(1);
            let c7 = __cpuid_count(7, 0);
            let os = c1.ecx >> 27 & 1 == 1 && c1.ecx >> 28 & 1 == 1 && {
                let (lo, _hi): (u32, u32);
                std::arch::asm!("xgetbv", in("ecx") 0, out("eax") lo, out("edx") _hi);
                lo & 6 == 6
            };
            os && c7.ebx >> 5 & 1 == 1
        }
    }
    pub fn get() -> bool {
        match STORAGE.load(Relaxed) {
            u8::MAX => { let r = detect(); STORAGE.store(r as u8, Relaxed); r }
            x => x == 1,
        }
    }
}
#[inline(never)]
fn work(a: &mut [i32; 8]) { if TEST { unsafe { avx2(a) } } else { base(a) } }
fn main() {
    let mut a = [std::env::args().count() as i32; 8];
    work(&mut a);
    println!("{:?}", a);
}
"#;

#[test]
fn rust_feature_detection() {
    let d = work_dir("rust");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    for (name, test, proven) in [
        ("std", "std::is_x86_feature_detected!(\"avx2\")", true),
        ("flag", "flag::get()", true),
        ("wrong", "std::is_x86_feature_detected!(\"sse4.2\")", false),
        (
            "either",
            "(std::is_x86_feature_detected!(\"avx2\") || a[0] > 5)",
            false,
        ),
    ] {
        let src = d.join(format!("{name}.rs"));
        std::fs::write(&src, RUST.replace("TEST", test)).unwrap();
        for (kind, flags) in [
            ("O0", &["-Copt-level=0"][..]),
            ("O3", &["-Copt-level=3"][..]),
            ("O3-stripped", &["-Copt-level=3", "-Cstrip=symbols"][..]),
        ] {
            let bin = d.join(format!("{name}-{kind}"));
            let mut c = Command::new(&rustc);
            c.current_dir(&d)
                .args(["--edition=2021", "-o"])
                .arg(&bin)
                .args(flags)
                .arg(&src);
            let Some(o) = run(&mut c) else {
                eprintln!("rustc not found: skipped");
                return;
            };
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let f = doctor(&bin, "ivybridge");
            let label = format!("{name} {kind}");
            if proven {
                // The program is right, so it must run on this CPU.
                assert!(
                    Command::new(&bin).output().unwrap().status.success(),
                    "{label}"
                );
                // std's own flag is recognised without symbols; a project's
                // flag among std's data is not.
                // Known miss: at -O0 the atomic is read through calls to
                // `core::sync::atomic` that get its address.
                if name == "flag" && (kind == "O3-stripped" || kind == "O0") {
                    assert_eq!(f["counts"]["guarded"], 0, "{label}: {f}");
                    continue;
                }
                assert_eq!(f["counts"]["unknown"], 0, "{label}: {f}");
                assert!(f["counts"]["guarded"].as_u64() > Some(0), "{label}: {f}");
                let e = &f["functions"][0]["evidence"];
                assert_eq!(e["os_support_checked"], true, "{label}: {e}");
            } else {
                assert_eq!(f["counts"]["guarded"], 0, "{label}: {f}");
                let wrong = f["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x["code"] == "wrong_feature_test");
                assert_eq!(wrong, name == "wrong", "{label}: {f}");
            }
        }
    }
}
