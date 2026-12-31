//! The program that KOVAL starts in the machine of the scanner plugin:
//! `/koval/plugin scan` (`formats/plugin/PROTOCOL.md`). It reads the files of the
//! request with [`swarog_doctor::scan`], the code of the server's own scan, and
//! writes `findings.json`.
//!
//! Each file is proven in a process of its own (`prove <number>`) with a time
//! limit, as on the server: one file that the analysis cannot stand leaves its
//! instructions unproven, and the other files keep their proofs.

use schema::scan::{Findings, Proof, Scan, Seen, FINDINGS_FILE, MAX_FINDINGS};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use swarog_doctor::scan;

const REQUEST: &str = "/run/ctl/request.json";
/// Limits of the server's own analysis: one file, all files, one answer.
const TIMEOUT: Duration = Duration::from_secs(300);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(900);
const MAX_PROOF: u64 = 1 << 20;

fn request(path: &str) -> Result<Scan, String> {
    let text = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let r: Scan = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
    if r.protocol != 0 || r.command != "scan" {
        return Err("only the command scan of protocol 0 is known".to_string());
    }
    Ok(r)
}

fn prove_in_child(request: &str, number: usize, limit: Duration) -> Result<Proof, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .args(["prove", request, &number.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the analysis: {e}"))?;
    let out = child.stdout.take().ok_or("no output pipe")?;
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.take(MAX_PROOF + 1).read_to_end(&mut v);
        v
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("the analysis did not finish in {} s", limit.as_secs()));
            }
            Err(e) => return Err(format!("the analysis: {e}")),
        }
    };
    let out = reader.join().map_err(|_| "the analysis output was lost".to_string())?;
    if out.len() as u64 > MAX_PROOF {
        return Err("the analysis printed too much".to_string());
    }
    if !status.success() {
        return Err(format!("the analysis failed ({status})"));
    }
    serde_json::from_slice(&out).map_err(|_| "the analysis printed no valid result".to_string())
}

fn scan_all(path: &str, r: &Scan) -> Findings {
    let mut files = Vec::new();
    let start = Instant::now();
    for (n, f) in r.files.iter().enumerate() {
        files.push(match scan::file(Path::new(&f.path), &f.name, &r.features, scan::UNDECODABLE_MAX) {
            Err(why) => Seen::Unreadable { why },
            Ok(None) => Seen::NoCode {},
            Ok(Some(mut scan)) => {
                scan.file = f.name.clone();
                let left = TOTAL_TIMEOUT.saturating_sub(start.elapsed()).min(TIMEOUT);
                let proof = (scan.outside > 0).then(|| match left.is_zero() {
                    true => Err("the time limit for all files was reached".to_string()),
                    false => prove_in_child(path, n, left),
                });
                Seen::Code { origins: scan.violations.iter().map(|v| v.origin).collect(), scan, proof }
            }
        });
    }
    Findings { files }
}

fn answer(r: &Scan, failed: Option<&str>) -> std::io::Result<()> {
    let said = match failed {
        None => serde_json::json!({"protocol": 0, "status": "done"}),
        Some(text) => serde_json::json!({"protocol": 0, "status": "failed", "message": {"text": text, "args": {}}}),
    };
    std::fs::write(Path::new(&r.out).join(".koval-answer.json"), said.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match args.as_slice() {
        ["prove", path, number] => {
            // When memory runs out, this process ends and not the scan.
            std::fs::write("/proc/self/oom_score_adj", "500").ok();
            let proven = request(path).and_then(|r| {
                let f = number.parse::<usize>().ok().and_then(|n| r.files.get(n)).ok_or("no such file")?;
                scan::prove(Path::new(&f.path), &r.features, &r.proofs)
            });
            match proven.and_then(|p| serde_json::to_string(&p).map_err(|e| e.to_string())) {
                Ok(text) => {
                    println!("{text}");
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        // Another request: for the tests.
        ["scan"] | ["scan", _] => {
            let path = args.get(1).copied().unwrap_or(REQUEST);
            match request(path) {
                Err(e) => {
                    eprintln!("koval doctor: the request is not understood: {e}");
                    2
                }
                Ok(r) => {
                    let text = serde_json::to_vec(&scan_all(path, &r)).expect("findings are JSON");
                    let too_long = (text.len() as u64 > MAX_FINDINGS).then_some("the findings of all files together are too long");
                    let written = match too_long {
                        None => std::fs::write(Path::new(&r.out).join(FINDINGS_FILE), text),
                        Some(_) => Ok(()),
                    };
                    match written.and_then(|()| answer(&r, too_long)) {
                        Ok(()) => i32::from(too_long.is_some()),
                        Err(e) => {
                            eprintln!("koval doctor: the findings cannot be written: {e}");
                            3
                        }
                    }
                }
            }
        }
        _ => {
            eprintln!("usage: koval-doctor-plugin scan");
            2
        }
    };
    std::process::exit(code);
}
