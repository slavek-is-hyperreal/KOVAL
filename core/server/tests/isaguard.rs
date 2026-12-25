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

/// The server itself reads no returned program: a large one stays in a child.
#[test]
fn a_large_file_is_not_read_by_the_server_process() {
    let dir = std::env::temp_dir().join(format!("koval_isaguard_mem_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // An x86-64 header and nothing behind it: too odd to scan.
    let mut head = b"\x7fELF\x02\x01\x01".to_vec();
    head.resize(64, 0);
    (head[16], head[18]) = (2, 62);
    std::fs::write(dir.join("p"), &head).unwrap();
    std::fs::OpenOptions::new().write(true).open(dir.join("p")).unwrap().set_len(400 << 20).unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_server"))
        .arg("__isa-judge")
        .arg(&dir)
        .arg("sse4_2")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut peak = 0;
    while server.try_wait().unwrap().is_none() {
        let status = std::fs::read_to_string(format!("/proc/{}/status", server.id())).unwrap_or_default();
        let kib = status.lines().find_map(|l| l.strip_prefix("VmHWM:")?.split_whitespace().next()?.parse::<u64>().ok());
        peak = peak.max(kib.unwrap_or(0));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let said = server.wait_with_output().unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let text = String::from_utf8_lossy(&said.stderr).into_owned();
    assert!(!said.status.success() && text.contains("cannot be scanned"), "{text}");
    assert!(peak > 0 && peak < 200 << 10, "the server process held {peak} KiB");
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

/// Every question through the real child, and a child that runs out of memory.
#[test]
fn a_question_about_returned_files_is_answered_by_a_child() {
    let dir = std::env::temp_dir().join(format!("koval_isaguard_ask_{}", std::process::id()));
    std::fs::create_dir_all(dir.join(".koval-swarog")).unwrap();
    std::fs::copy("/proc/self/exe", dir.join("p")).unwrap();
    // As `room::core_limit`: no more than what is allowed here.
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let core = limits.lines().find(|l| l.starts_with("Max core")).unwrap().split_whitespace().nth(5).unwrap().to_string();
    let core = if core == "0" { "--core=0" } else { "--core=1:1" };
    // `timeout`: a child that never ends fails the test (124).
    let ask = |limit: &str, question: &str| {
        Command::new("timeout")
            .args(["60", "/usr/bin/prlimit", limit, core, "--", env!("CARGO_BIN_EXE_server"), "__isa-guard", "--outputs"])
            .env("TOKIO_WORKER_THREADS", "1")
            .arg(&dir)
            .arg(question)
            .output()
            .unwrap()
    };
    let plenty = "--data=4294967296";
    for (question, want) in [
        (r#"{"scan":{"flags":["sse4_2"]}}"#, "/Ok/files/0/0/instructions"),
        (r#""reports""#, "/Ok/modules"),
        (r#"{"needs":{"target":"i686-unknown-linux-gnu"}}"#, "/Err"),
        (r#"{"link":{"checks":[{"rule":0,"symbol":"memcmp","compare":"sign"}],"symbols":["memcmp"]}}"#, "/Ok/oracles/0/verdict"),
    ] {
        let o = ask(plenty, question);
        assert!(o.status.success(), "{question}: {}", String::from_utf8_lossy(&o.stderr));
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("JSON only on stdout");
        assert!(v.pointer(want).is_some(), "{question}: {want} in {v}");
    }
    // A small file that takes much memory once it is read.
    let many = format!(r#"{{"schema":1,"swarog":"","commit":"","llvm":"","source":"","target_cpu":"","target_features":"","allow":[{}""],"functions":[]}}"#, "\"\",".repeat(1_300_000));
    std::fs::write(dir.join(".koval-swarog/1.json"), many).unwrap();
    assert!(ask(plenty, r#""reports""#).status.success());
    let o = ask("--data=33554432", r#""reports""#);
    assert!(!o.status.success() && o.status.code() != Some(124) && o.stdout.is_empty(), "{:?}", o.status);
    assert!(String::from_utf8_lossy(&o.stderr).contains("memory allocation"), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(ask(plenty, "nonsense").status.code(), Some(1));
    std::fs::remove_dir_all(&dir).ok();
}

/// The analysis starts no runtime: under its memory limit the threads of one
/// may not come up. With this setting a runtime ends the program with a panic.
#[test]
fn the_analysis_runs_without_the_servers_runtime() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_server")).args(args).env("TOKIO_WORKER_THREADS", "0").output().unwrap();
    for command in ["__isa-guard", "__isa-judge"] {
        let o = run(&[command]);
        assert_eq!(o.status.code(), Some(2), "{command}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(String::from_utf8_lossy(&o.stderr).contains("usage"));
    }
    assert_eq!(run(&["admin"]).status.code(), Some(101), "the setting still tells the two apart");
}
