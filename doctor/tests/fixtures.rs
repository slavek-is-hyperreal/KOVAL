//! End-to-end tests of `swarog doctor` on fixtures compiled here with the
//! system C compiler (`CC`, default `cc`; GCC for `target_clones`/`ifunc`).

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "swarog-doctor-test-{}-{}",
        name,
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cc(dir: &Path, args: &[&str]) {
    let compiler = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let o = Command::new(&compiler)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run the C compiler");
    assert!(
        o.status.success(),
        "{} {:?}: {}",
        compiler,
        args,
        String::from_utf8_lossy(&o.stderr)
    );
}

fn doctor(bin: &Path, extra: &[&str]) -> (i32, Value) {
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .arg("doctor")
        .arg(bin)
        .args(["--target", "ivybridge", "--json"])
        .args(extra)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stdout)));
    (o.status.code().unwrap(), v)
}

fn file<'a>(r: &'a Value, short: &str) -> &'a Value {
    r["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"].as_str().unwrap().ends_with(short))
        .unwrap_or_else(|| panic!("{short} not in the closure: {}", r["files"]))
}

/// Functions with sites, by (raw) name prefix.
fn funcs<'a>(f: &'a Value, prefix: &str) -> Vec<&'a Value> {
    f["functions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["name"].as_str().is_some_and(|n| n.starts_with(prefix)))
        .collect()
}

const ADD: &str = r#"
void add(int *restrict a, const int *restrict b) {
    for (int i = 0; i < 64; i++)
        a[i] += b[i]; /* ADD-LINE */
}
"#;

const MAIN_CALLS_ADD: &str = r#"
#include <stdio.h>
void add(int *restrict a, const int *restrict b);
int main(void) {
    int a[64], b[64];
    for (int i = 0; i < 64; i++) { a[i] = i; b[i] = 2 * i; }
    add(a, b);
    printf("%d\n", a[63]);
    return 0;
}
"#;

#[test]
fn avx2_without_dispatch_is_found_located_and_not_guarded() {
    let d = work_dir("plain");
    std::fs::write(
        d.join("plain.c"),
        format!(
            "{}\n__attribute__((noinline)) {}",
            MAIN_CALLS_ADD,
            ADD.trim_start()
        ),
    )
    .unwrap();
    cc(
        &d,
        &[
            "-O3",
            "-mavx2",
            "-g",
            "-fno-inline",
            "plain.c",
            "-o",
            "plain",
        ],
    );
    let (code, r) = doctor(&d.join("plain"), &[]);
    assert_eq!(code, 1, "{r}");
    assert_eq!(r["schema"], 2);
    assert_eq!(r["type"], "doctor");
    let f = file(&r, "plain");
    let add = funcs(f, "add");
    assert_eq!(add.len(), 1, "{}", f["functions"]);
    assert_ne!(add[0]["guard"], "guarded");
    // No ifunc, cpuid or CPU-feature symbol in this file.
    assert_eq!(add[0]["guard"], "unguarded");
    let sites = add[0]["sites"].as_array().unwrap();
    assert!(
        sites
            .iter()
            .any(|s| s["features"] == serde_json::json!(["avx2"]) && s["swarog"] == "lowerable"),
        "{sites:?}"
    );
    // DWARF location: the loop body line.
    let src = std::fs::read_to_string(d.join("plain.c")).unwrap();
    let line = src.lines().position(|l| l.contains("ADD-LINE")).unwrap() as u64 + 1;
    let locs: Vec<(String, u64)> = sites
        .iter()
        .flat_map(|s| s["locations"].as_array().unwrap().iter())
        .map(|l| {
            (
                l["file"].as_str().unwrap().to_string(),
                l["line"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    assert!(
        locs.iter()
            .any(|(f, l)| f.ends_with("plain.c") && *l == line),
        "{locs:?} (want plain.c:{line})"
    );
    assert_eq!(f["debug_info"], "dwarf");
    assert!(r["advice"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["action"] == "rebuild_with_swarog"));
    assert_eq!(r["classes"]["avx2"]["class"], "lowerable");
    // The same binary is clean for Haswell.
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args(["doctor", "--target", "haswell", "--json", "--no-closure"])
        .arg(d.join("plain"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0));
}

#[test]
fn target_clones_are_guarded() {
    let d = work_dir("clones");
    std::fs::write(
        d.join("clones.c"),
        format!(
            "{}\n__attribute__((noinline, target_clones(\"avx2\", \"default\"))) {}",
            MAIN_CALLS_ADD,
            ADD.trim_start()
        ),
    )
    .unwrap();
    cc(&d, &["-O3", "clones.c", "-o", "clones"]);
    let (code, r) = doctor(&d.join("clones"), &["--no-closure"]);
    let f = file(&r, "clones");
    let fns = f["functions"].as_array().unwrap();
    assert!(!fns.is_empty(), "{r}");
    for x in fns {
        assert_eq!(x["guard"], "guarded", "{x}");
        assert_eq!(x["evidence"]["kind"], "ifunc");
    }
    assert_eq!(code, 0, "{}", r["advice"]);
    assert!(f["outside"].as_u64().unwrap() > 0);
    assert_eq!(r["advice"][0]["action"], "none");

    // Without symbols: extents from .eh_frame, resolver from IRELATIVE.
    cc(&d, &["-O3", "-s", "clones.c", "-o", "clones-stripped"]);
    let (code, r) = doctor(&d.join("clones-stripped"), &["--no-closure"]);
    let f = file(&r, "clones-stripped");
    assert_ne!(f["symbols"], "symtab");
    let fns = f["functions"].as_array().unwrap();
    assert!(!fns.is_empty());
    assert!(fns.iter().all(|x| x["guard"] == "guarded"), "{fns:?}");
    assert_eq!(code, 0);
}

const IFUNC: &str = r#"
#include <stdio.h>
typedef void add_fn(int *restrict, const int *restrict);
__attribute__((noinline, target("avx2"))) static void add_avx2(int *restrict a, const int *restrict b) {
    for (int i = 0; i < 64; i++) a[i] += b[i];
}
__attribute__((noinline)) static void add_base(int *restrict a, const int *restrict b) {
    for (int i = 0; i < 64; i++) a[i] += b[i];
}
static add_fn *resolve_add(void) {
    __builtin_cpu_init();
    return __builtin_cpu_supports("avx2") ? add_avx2 : add_base;
}
void add(int *restrict a, const int *restrict b) __attribute__((ifunc("resolve_add")));
volatile int direct = 0;
int main(void) {
    int a[64], b[64];
    for (int i = 0; i < 64; i++) { a[i] = i; b[i] = 2 * i; }
    add(a, b);
#ifdef DIRECT
    if (direct) add_avx2(a, b);
#endif
    printf("%d\n", a[63]);
    return 0;
}
"#;

#[test]
fn ifunc_implementation_is_guarded() {
    let d = work_dir("ifunc");
    std::fs::write(d.join("ifunc.c"), IFUNC).unwrap();
    cc(&d, &["-O3", "ifunc.c", "-o", "ifunc"]);
    let (code, r) = doctor(&d.join("ifunc"), &["--no-closure"]);
    let f = file(&r, "ifunc");
    let avx = funcs(f, "add_avx2");
    assert_eq!(avx.len(), 1, "{}", f["functions"]);
    assert_eq!(avx[0]["guard"], "guarded");
    // The resolver's address carries both the ifunc symbol and the resolver.
    let res = avx[0]["evidence"]["resolver"].as_str().unwrap();
    assert!(res == "add" || res == "resolve_add", "{res}");
    assert!(avx[0]["evidence"]["via"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "STT_GNU_IFUNC symbol"));
    assert_eq!(code, 0);
}

/// The same ifunc, but `main` also calls the AVX2 implementation directly:
/// that call is not behind the resolver, so the site must not be `guarded`.
#[test]
fn ifunc_implementation_also_called_directly_is_not_guarded() {
    let d = work_dir("ifunc-direct");
    std::fs::write(d.join("ifunc.c"), IFUNC).unwrap();
    cc(&d, &["-O3", "-DDIRECT", "ifunc.c", "-o", "ifunc-direct"]);
    let (code, r) = doctor(&d.join("ifunc-direct"), &["--no-closure"]);
    let f = file(&r, "ifunc-direct");
    let avx = funcs(f, "add_avx2");
    assert_eq!(avx.len(), 1, "{}", f["functions"]);
    assert_eq!(avx[0]["guard"], "unknown", "{}", avx[0]);
    assert!(avx[0]["evidence"].is_null());
    assert_eq!(code, 1);
    assert!(r["advice"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["action"] == "needs_exception"));
}

#[test]
fn library_with_avx2_is_found_through_the_closure() {
    let d = work_dir("closure");
    std::fs::write(d.join("libavx.c"), ADD).unwrap();
    std::fs::write(d.join("main.c"), MAIN_CALLS_ADD).unwrap();
    std::fs::create_dir_all(d.join("lib")).unwrap();
    cc(
        &d,
        &[
            "-O3",
            "-mavx2",
            "-fPIC",
            "-shared",
            "libavx.c",
            "-Wl,-soname,libavx.so.1",
            "-o",
            "lib/libavx.so.1",
        ],
    );
    std::fs::copy(d.join("lib/libavx.so.1"), d.join("lib/libavx.so")).unwrap();
    // RUNPATH ($ORIGIN-relative) and old-style RPATH.
    cc(
        &d,
        &[
            "-O2",
            "main.c",
            "-Llib",
            "-lavx",
            "-Wl,--enable-new-dtags,-rpath,$ORIGIN/lib",
            "-o",
            "main-runpath",
        ],
    );
    cc(
        &d,
        &[
            "-O2",
            "main.c",
            "-Llib",
            "-lavx",
            "-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib",
            "-o",
            "main-rpath",
        ],
    );
    for (bin, how) in [("main-runpath", "runpath"), ("main-rpath", "rpath")] {
        let (code, r) = doctor(&d.join(bin), &[]);
        assert_eq!(code, 1);
        assert_eq!(file(&r, bin)["outside"], 0, "the main binary is clean");
        let lib = file(&r, "libavx.so.1");
        assert_eq!(lib["role"], "needed");
        assert_eq!(lib["found_by"], how);
        assert!(lib["outside"].as_u64().unwrap() > 0);
        let add = funcs(lib, "add");
        assert_eq!(add.len(), 1);
        assert_ne!(add[0]["guard"], "guarded");
        assert!(
            r["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["name"].as_str().unwrap().starts_with("libc.so")),
            "libc is in the closure"
        );
        // System libraries get no advice that Koval's build would apply.
        for x in r["advice"].as_array().unwrap() {
            if x["file"].as_str().is_some_and(|n| n.starts_with("libc.so")) {
                let action = x["action"].as_str().unwrap();
                assert!(
                    !action.starts_with("rebuild_") && action != "needs_exception",
                    "{x}"
                );
            }
        }
        assert!(r["advice"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["action"] == "prebuilt_library" && a["file"] == "libavx.so.1"));
    }
    // Without the rpath the library is reported unresolved, never guessed.
    cc(
        &d,
        &["-O2", "main.c", "-Llib", "-lavx", "-o", "main-norpath"],
    );
    let (code, r) = doctor(&d.join("main-norpath"), &[]);
    assert_eq!(code, 1);
    assert_eq!(r["closure"]["unresolved"][0]["name"], "libavx.so.1");
    assert!(r["advice"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["action"] == "resolve_libraries"));
    // --library-path finds it.
    let lp = d.join("lib");
    let (_, r) = doctor(
        &d.join("main-norpath"),
        &["--library-path", lp.to_str().unwrap()],
    );
    assert_eq!(file(&r, "libavx.so.1")["found_by"], "library_path");
    assert!(r["closure"]["unresolved"].as_array().unwrap().is_empty());
}

/// `tzcnt` on a target without BMI1 runs as `bsf`: accepted, but always said.
#[test]
fn tzcnt_without_bmi1_is_accepted_and_explained() {
    let d = work_dir("trailing");
    std::fs::write(
        d.join("tz.c"),
        r#"
__attribute__((noinline)) unsigned low_bit(unsigned x) {
    unsigned r;
    /* tzcnt eax, ecx, as bytes: no BMI1 needed to assemble it */
    __asm__(".byte 0xf3,0x0f,0xbc,0xc1" : "=a"(r) : "c"(x) : "cc");
    return r;
}
int main(int argc, char **argv) { (void)argv; return (int)low_bit((unsigned)argc) & 0; }
"#,
    )
    .unwrap();
    cc(&d, &["-O2", "-fcf-protection=none", "tz.c", "-o", "tz"]);
    let bin = d.join("tz");
    let (code, r) = doctor(&bin, &["--no-closure"]);
    assert_eq!(code, 0, "{r}");
    let f = file(&r, "tz");
    assert_eq!(f["outside"], 0);
    let n = f["tzcnt_on_non_bmi"].as_u64().unwrap();
    assert!(n >= 1, "{f}");
    assert_eq!(r["summary"]["tzcnt_on_non_bmi"], n);
    assert!(f["tzcnt_functions"]
        .as_array()
        .is_some_and(|l| l.iter().any(|x| x["name"] == "low_bit")));
    assert!(f["tzcnt_functions_total"].as_u64().unwrap() >= 1);
    let note = &r["notes"][0];
    assert_eq!(note["code"], "tzcnt_runs_as_bsf", "{r}");
    assert_eq!(note["count"], n);
    assert!(note["url"].as_str().unwrap().contains("intel.com"));
    for word in ["bsf", "input 0", "ZF", "CF"] {
        assert!(note["text"].as_str().unwrap().contains(word), "{word}");
    }

    let text = |target: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
            .args(["doctor", "--target", target, "--no-closure"])
            .arg(&bin)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0));
        String::from_utf8(o.stdout).unwrap()
    };
    let t = text("ivybridge");
    assert!(t.contains("low_bit"), "{t}");
    assert_eq!(t.matches("intel.com").count(), 1, "{t}");
    // A target with BMI1 runs it as written: nothing to say.
    let t = text("haswell");
    assert!(!t.contains("tzcnt"), "{t}");
}

#[test]
fn usage_errors_are_json_with_exit_2() {
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args(["doctor", "/nonexistent/x", "--target", "pentium9", "--json"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        (v["type"].as_str(), v["code"].as_str()),
        (Some("error"), Some("KV-U0001"))
    );
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args([
            "doctor",
            "/nonexistent/x",
            "--target",
            "ivybridge",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["code"], "KV-U0005");
}

/// An absolute symbolic link inside a sysroot stays inside it.
#[test]
fn absolute_links_stay_in_the_sysroot() {
    let d = work_dir("sysroot");
    let root = d.join("root");
    std::fs::create_dir_all(root.join("usr/lib")).unwrap();
    std::fs::create_dir_all(root.join("opt/real")).unwrap();
    std::fs::write(d.join("libavx.c"), ADD).unwrap();
    std::fs::write(d.join("main.c"), MAIN_CALLS_ADD).unwrap();
    cc(
        &d,
        &[
            "-O3",
            "-mavx2",
            "-fPIC",
            "-shared",
            "libavx.c",
            "-Wl,-soname,libavx.so.1",
            "-o",
            "root/opt/real/libavx.so",
        ],
    );
    cc(
        &d,
        &["-O2", "main.c", "root/opt/real/libavx.so", "-o", "main"],
    );
    let link = root.join("usr/lib/libavx.so.1");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink("/opt/real/libavx.so", &link).unwrap();
    let (_, r) = doctor(&d.join("main"), &["--sysroot", root.to_str().unwrap()]);
    let lib = file(&r, "libavx.so.1");
    assert!(lib["real_path"]
        .as_str()
        .unwrap()
        .ends_with("root/opt/real/libavx.so"));
    assert!(lib["outside"].as_u64().unwrap() > 0);
    // libc is not in this sysroot: unresolved, not taken from the host.
    let un = r["closure"]["unresolved"].as_array().unwrap();
    assert!(
        un.iter()
            .any(|u| u["name"].as_str().unwrap().starts_with("libc.so")),
        "{un:?}"
    );
}
