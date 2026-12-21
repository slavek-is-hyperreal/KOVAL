//! The guard analysis as the server runs it: a child process of the server
//! binary that prints one JSON result.

use std::process::Command;

#[test]
fn the_server_binary_analyses_a_file_and_exits() {
    let server = env!("CARGO_BIN_EXE_server");
    // The server binary itself is an x86-64 ELF file to look at.
    let out = Command::new(server).env_clear().args(["__isa-guard", server, "sse4_2,popcnt"]).output().unwrap();
    assert!(out.status.success(), "{:?}", String::from_utf8_lossy(&out.stderr));
    let p: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON only on stdout");
    assert!(p["outside"].is_u64() && p["guarded"].is_object(), "{}", p);

    let out = Command::new(server).env_clear().args(["__isa-guard", "/nonexistent", ""]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

/// The path of a build job: scan, then one child analysis per file, started by
/// the server itself (`prlimit`, `/proc/<pid>/exe`).
#[test]
fn a_scan_proves_a_guard_through_the_child_process() {
    let dir = std::env::temp_dir().join(format!("koval_isaguard_it_{}", std::process::id()));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        dir.join("p.c"),
        "#include <immintrin.h>\n\
         __attribute__((noinline, target(\"avx2\"))) static void twice(int *a) { __m256i v = _mm256_loadu_si256((const __m256i *)a); _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v)); }\n\
         static int a[8]; int main(void) { if (__builtin_cpu_supports(\"avx2\")) twice(a); return a[0]; }\n",
    )
    .unwrap();
    let st = Command::new("cc").args(["-O2", "-o"]).arg(out.join("p")).arg(dir.join("p.c")).status().expect("a C compiler");
    assert!(st.success());
    let o = Command::new(env!("CARGO_BIN_EXE_server")).arg("__isa-judge").arg(&out).arg("sse4_2,popcnt,avx").output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let p: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(p["guarded"][0]["instructions"].as_u64().unwrap_or(0) > 0, "{} {}", p, String::from_utf8_lossy(&o.stderr));
    assert_eq!(p["unproven"], serde_json::json!([]), "{}", p);
    std::fs::remove_dir_all(&dir).ok();
}
