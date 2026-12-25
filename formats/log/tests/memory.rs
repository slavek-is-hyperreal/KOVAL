//! Check and reading of a large folder, in bounded memory. By default 16 MiB;
//! `KOVAL_LOG_MIB=2048` for the measurement (in release).

mod common;
use common::*;
use koval_log::check::check;
use koval_log::event::*;
use koval_log::mask::Masker;
use koval_log::read::{query, Filter};
use std::io::Write as _;

/// Most memory this process ever had, in KiB.
fn peak() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap().trim().trim_end_matches(" kB").parse().unwrap()
}

#[test]
fn a_large_folder_is_read_in_little_memory() {
    let mib: u64 = std::env::var("KOVAL_LOG_MIB").ok().and_then(|s| s.parse().ok()).unwrap_or(16);
    let dir = folder("memory");
    let (masker, entry) = (Masker::new(), entry());
    let (mut prev, mut seq, mut bytes) = (koval_log::first_prev(), 0, 0);
    while bytes < mib << 20 {
        let path = dir.join(format!("ordinary-{seq:016}.jsonl"));
        let mut file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        let start = bytes;
        while bytes - start < 4 << 20 {
            seq += 1;
            let at = Place { seq, id: "0123456789abcdef0123456789abcdef", millis: 1_800_000_000_000 + seq as i64, prev: &prev, nonce: "" };
            let line = encode(&masker, &entry, &Event::JobCreated {}, &at);
            writeln!(file, "{line}").unwrap();
            prev = koval_log::digest(line.as_bytes());
            bytes += line.len() as u64 + 1;
        }
    }
    let before = peak();
    let report = check(&dir, &[]).unwrap();
    assert!(report.is_whole(), "{:?}", report.broken);
    let mut seen = 0u64;
    query(&dir, &Filter::default(), |_, _| {
        seen += 1;
        true
    })
    .unwrap();
    assert_eq!(seen, seq);
    let after = peak();
    println!("memory: {mib} MiB of log, {seq} lines, peak {before} KiB before, {after} KiB after");
    assert!(after < before + 32 * 1024);
    std::fs::remove_dir_all(dir).unwrap();
}
