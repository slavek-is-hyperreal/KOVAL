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
