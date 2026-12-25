//! CPUID guard proofs for the host ISA scan: `swarog doctor` level 2 applied
//! to the files the scan found instructions outside the target in.
//!
//! Policy: the scan is the authority; a proof can only remove findings. An
//! instruction is accepted when the doctor's data-flow proof says every path
//! to it passes a CPUID test of the features it needs (`cpuid_branch`), for an
//! ifunc implementation on the path of the resolver that returns it
//! (`ifunc`). Any other kind of evidence is refused. Everything else is
//! `unguarded` (the file has no feature test at all) or `unknown` (with a
//! reason) and fails as before.
//!
//! The analysis of an untrusted binary runs in a child process of the server
//! (`server __isa-guard`) with a time limit, an address-space and CPU limit and
//! a cap on its output: a crash, a hang or a malformed answer means "nothing
//! proven", never "clean".
//!
//! The same child reads everything else the server wants to know of a returned
//! directory ([`Question`]): the scan, the versions a 32-bit build needs, the
//! pass's reports, the call sites of link rules. It gets a directory and a
//! question and prints one JSON answer; what follows from the answer is
//! decided in the server. No answer is a [`Failure`], never an empty result.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::swarog::{ScanResult, Violation};

/// Part of the cache key: bump when what is accepted changes, or what a cached
/// job's metadata says about the check.
pub const POLICY_VERSION: u32 = 5;
/// Kinds of evidence that are a proof (`swarog_doctor::analyze::GuardEvidence`).
const PROOFS: &[&str] = &["cpuid_branch", "ifunc"];
/// First argument of the server binary that runs one analysis.
pub const SUBCOMMAND: &str = "__isa-guard";

/// Limits of one analysis.
const TIMEOUT: Duration = Duration::from_secs(300);
/// All analyses of one scan together.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(900);
const MAX_OUTPUT: u64 = 1 << 20;
const ADDRESS_SPACE: u64 = 8 << 30;
const CPU_SECONDS: u64 = 600;
/// Largest answer to a [`Question`]; also the limit of what one build can put
/// into its record through the scan and the call sites.
const MAX_ANSWER: u64 = 32 << 20;
/// First argument after [`SUBCOMMAND`] when a [`Question`] follows.
const OUTPUTS: &str = "--outputs";
/// Unproven sites, warnings and listed tests per file.
const LIST_MAX: usize = 20;
const TEXT_MAX: usize = 200;

/// Instruction counts per missing feature set (the scan's `by_needs` keys).
pub type Counts = BTreeMap<String, u64>;

/// One group of instructions that was not proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub function: Option<String>,
    pub address: String,
    pub mnemonic: String,
    pub needs: Vec<String>,
    pub count: u64,
    /// `unguarded` or `unknown`.
    pub state: String,
    pub code: String,
    pub text: String,
    #[serde(default)]
    pub origin: crate::swarog_hint::Origin,
}

/// The answer of the analysis of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub outside: u64,
    pub guarded: Counts,
    pub unguarded: Counts,
    pub unknown: Counts,
    /// Unproven instructions per reason code.
    pub reasons: BTreeMap<String, u64>,
    /// Unproven instructions per mnemonic.
    pub mnemonics: BTreeMap<String, u64>,
    /// CPU features the accepted instructions' tests prove.
    pub tests: Vec<String>,
    /// The first unproven groups.
    pub sites: Vec<Site>,
    /// Defects in the tests (`missing_os_check`, `wrong_feature_test`).
    pub findings: Vec<String>,
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect()
}

/// The analysis itself (runs in the child process).
pub fn analyze_file(path: &Path, flags: &[String]) -> Result<Proof, String> {
    use swarog_doctor::analyze::{analyze, Classes, GuardState};
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > swarog_doctor::MAX_FILE_BYTES {
        return Err("not a file the analysis reads".to_string());
    }
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    if swarog_doctor::code::archive(&b).is_some() {
        return archive_proof(path, flags);
    }
    let elf = swarog_doctor::elf::Elf::parse(&b).ok_or("not an x86 ELF file the analysis can read")?;
    let rules = swarog_doctor::rules::builtin();
    let a = analyze(&b, &elf, flags, &rules, &mut Classes::new());
    let mut p = Proof { outside: a.outside, ..Default::default() };
    let mut tests = BTreeSet::new();
    let mut sites: Vec<Site> = Vec::new();
    for f in &a.functions {
        for g in &f.sites {
            let key = g.features.join("+");
            let kind = g.evidence.as_ref().map(|e| e.kind);
            if g.guard == GuardState::Guarded && kind.is_some_and(|k| PROOFS.contains(&k)) {
                *p.guarded.entry(key).or_insert(0) += g.count;
                tests.extend(g.evidence.iter().flat_map(|e| e.tests.iter().cloned()));
                continue;
            }
            let (state, code, text) = match (g.guard, &g.reason) {
                (GuardState::Unguarded, _) => ("unguarded", "no_guard", "this file has no CPU feature test at all".to_string()),
                (GuardState::Guarded, _) => (
                    "unknown",
                    "unknown_evidence",
                    "the analysis calls this guarded on evidence the server does not accept".to_string(),
                ),
                (GuardState::Unknown, Some(r)) => ("unknown", r.code, r.text.clone()),
                (GuardState::Unknown, None) => ("unknown", "no_proof", "no proof was made".to_string()),
            };
            let counts = if state == "unguarded" { &mut p.unguarded } else { &mut p.unknown };
            *counts.entry(key).or_insert(0) += g.count;
            *p.reasons.entry(code.to_string()).or_insert(0) += g.count;
            *p.mnemonics.entry(g.mnemonic.clone()).or_insert(0) += g.count;
            sites.push(Site {
                function: f.demangled.as_deref().map(clean),
                origin: crate::swarog_hint::origin(f.name.as_deref()),
                address: g.addresses.first().cloned().unwrap_or_default(),
                mnemonic: g.mnemonic.clone(),
                needs: g.features.clone(),
                count: g.count,
                state: state.to_string(),
                code: code.to_string(),
                text: clean(&text),
            });
        }
    }
    // Unguarded first; the report's order otherwise.
    sites.sort_by_key(|s| s.state != "unguarded");
    sites.truncate(LIST_MAX);
    p.sites = sites;
    p.tests = tests.into_iter().take(64).collect();
    p.findings = a
        .findings
        .iter()
        .take(LIST_MAX)
        .map(|f| clean(&format!("{} in {}: {}", f.code, f.function.as_deref().unwrap_or("?"), f.text)))
        .collect();
    Ok(p)
}

/// A static library is not linked, so nothing in it can be proven: every
/// instruction the scan counts stays unknown.
fn archive_proof(path: &Path, flags: &[String]) -> Result<Proof, String> {
    let r = crate::swarog::scan_elf(path, flags)?.ok_or("no x86 code")?;
    Ok(Proof {
        outside: r.outside,
        unknown: r.by_needs.clone(),
        reasons: [("relocatable_object".to_string(), r.outside)].into(),
        mnemonics: r.by_mnemonic.clone(),
        sites: r
            .violations
            .iter()
            .take(LIST_MAX)
            .map(|v| Site {
                function: v.function.as_deref().map(clean),
                origin: v.origin,
                address: v.address.clone(),
                mnemonic: clean(&v.instruction),
                needs: v.needs.clone(),
                count: 1,
                state: "unknown".to_string(),
                code: "relocatable_object".to_string(),
                text: "an object file is not linked: its branches lead nowhere yet".to_string(),
            })
            .collect(),
        ..Default::default()
    })
}

/// What the server asks about a directory of returned files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Question {
    /// `swarog::scan_files`.
    Scan { flags: Vec<String> },
    /// `ctarget::check_files`.
    Needs { target: String },
    /// `swarog::read_report_files`.
    Reports,
    /// `suggest::dynamic_of`.
    Dynamic,
    /// `extlink::examine`.
    Link(crate::extlink::Question),
}

/// Why a question has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    /// The reader itself did not finish (time, memory, answer too large). The
    /// files were not checked; `false`: they were, and refused.
    pub broken: bool,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<Failure> for String {
    fn from(f: Failure) -> String {
        f.message
    }
}

impl Failure {
    fn broken(why: String) -> Failure {
        Failure { message: format!("the returned files could not be checked: {why}"), broken: true }
    }
}

/// The child's side: the JSON of `Result<answer, reason>`.
fn answer(dir: &Path, question: Question) -> Result<String, String> {
    fn json<T: Serialize>(r: Result<T, String>) -> Result<String, String> {
        serde_json::to_string(&r).map_err(|e| e.to_string())
    }
    match question {
        Question::Scan { flags } => json(crate::swarog::scan_files(dir, &flags)),
        Question::Needs { target } => json(crate::ctarget::check_files(&target, dir)),
        Question::Reports => json(Ok(crate::swarog::read_report_files(dir))),
        Question::Dynamic => json(crate::suggest::dynamic_of(dir)),
        Question::Link(q) => json(crate::extlink::examine(dir, &q)),
    }
}

/// Asks the child process about the files in `dir`. (Unit tests have no server
/// binary to start: there the answer takes the same way through JSON.)
pub fn ask<T: DeserializeOwned>(dir: &Path, question: &Question) -> Result<T, Failure> {
    #[cfg(test)]
    if fixtures::NO_ANSWER.get() {
        return Err(Failure::broken("the analysis failed".to_string()));
    }
    let text = serde_json::to_string(question).map_err(|e| Failure::broken(e.to_string()))?;
    let answered: Result<Result<T, String>, String> = if cfg!(test) {
        let asked = serde_json::from_str(&text).map_err(|e| e.to_string());
        asked.and_then(|q| answer(dir, q)).and_then(|a| serde_json::from_str(&a).map_err(|e| e.to_string()))
    } else {
        let args = [OUTPUTS.to_string(), dir.to_string_lossy().to_string(), text];
        run_child(&child_command(&args, Memory::Data), TOTAL_TIMEOUT, MAX_ANSWER)
    };
    answered.map_err(Failure::broken)?.map_err(|message| Failure { message, broken: false })
}

/// `server __isa-guard <file> <flag,flag,...>`: prints the proof as JSON.
/// `server __isa-guard --outputs <dir> <question>`: prints the answer.
pub fn child_main(args: &[String]) -> i32 {
    // When memory runs out, this process ends and not the server.
    std::fs::write("/proc/self/oom_score_adj", "500").ok();
    if let [first, dir, question] = args {
        if first == OUTPUTS {
            let question = serde_json::from_str(question).map_err(|e| e.to_string());
            return match question.and_then(|q| answer(Path::new(dir), q)) {
                Ok(j) => {
                    println!("{}", j);
                    0
                }
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            };
        }
    }
    let [path, flags] = args else {
        eprintln!("usage: {} <file> <flags>", SUBCOMMAND);
        return 2;
    };
    let flags: Vec<String> = flags.split(',').filter(|f| !f.is_empty()).map(String::from).collect();
    match analyze_file(Path::new(path), &flags).and_then(|p| serde_json::to_string(&p).map_err(|e| e.to_string())) {
        Ok(j) => {
            println!("{}", j);
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

/// `server __isa-judge <dir> <flag,flag,...>`: scans a directory and proves
/// what it can, as a build job does (the analyses in child processes).
pub fn judge_main(args: &[String]) -> i32 {
    let [dir, flags] = args else {
        eprintln!("usage: __isa-judge <dir> <flags>");
        return 2;
    };
    let flags: Vec<String> = flags.split(',').filter(|f| !f.is_empty()).map(String::from).collect();
    let scans = match crate::swarog::scan_dir(Path::new(dir), &flags) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    let mut j = judge(&scans, Path::new(dir), &flags, &default_prover);
    j.warnings.extend(crate::swarog::not_fully_checked(&scans));
    println!("{}", serde_json::json!({ "guarded": j.guarded, "unproven": j.unproven, "warnings": j.warnings }));
    0
}

/// Runs `command` (program and arguments) and reads a `Proof` from it. A
/// time-out, a failing status, too much output or anything that does not
/// parse is an error.
pub fn run_command(command: &[String], timeout: Duration) -> Result<Proof, String> {
    run_child(command, timeout, MAX_OUTPUT)
}

/// [`run_command`] for any answer of at most `max` bytes. A cancelled job ends
/// the child too.
fn run_child<T: DeserializeOwned>(command: &[String], timeout: Duration, max: u64) -> Result<T, String> {
    let (program, args) = command.split_first().ok_or("empty command")?;
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        // The child works in one thread.
        .env("TOKIO_WORKER_THREADS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start the analysis: {}", e))?;
    let out = child.stdout.take().ok_or("no output pipe")?;
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.take(max + 1).read_to_end(&mut v);
        v
    });
    let cancel = crate::live::current().map(|l| l.cancel_flag());
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if cancel.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the job was cancelled".to_string());
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("the analysis did not finish in {} s", timeout.as_secs()));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("the analysis: {}", e));
            }
        }
    };
    let out = reader.join().map_err(|_| "the analysis output was lost".to_string())?;
    if out.len() as u64 > max {
        return Err("the analysis printed too much".to_string());
    }
    if !status.success() {
        return Err(format!("the analysis failed ({})", status));
    }
    serde_json::from_slice(&out).map_err(|_| "the analysis printed no valid result".to_string())
}

/// The command of a child analysis: this server's own binary (still found
/// after an upgrade replaced the file), under `prlimit` where there is one.
fn child_command(args: &[String], memory: Memory) -> Vec<String> {
    let mut c = Vec::new();
    let [prlimit, _, data, core, end] = crate::room::prlimit(&crate::room::Limits { bytes: 0, files: 0, reserve: 0 });
    if Path::new(&prlimit).is_file() {
        let (memory, cpu) = match memory {
            Memory::Data => (data, TOTAL_TIMEOUT.as_secs()),
            Memory::AddressSpace => (format!("--as={}", ADDRESS_SPACE), CPU_SECONDS),
        };
        c.extend([prlimit, memory, format!("--cpu={}", cpu), core, end]);
    }
    c.push(format!("/proc/{}/exe", std::process::id()));
    c.push(SUBCOMMAND.to_string());
    c.extend(args.iter().cloned());
    c
}

/// The memory limit of a child.
enum Memory {
    /// `room::MEMORY`.
    Data,
    /// [`ADDRESS_SPACE`]: a proof keeps more than the scan does.
    AddressSpace,
}

/// How one file is analysed.
pub type Prover<'a> = dyn Fn(&Path, &[String], Duration) -> Result<Proof, String> + 'a;

/// The server's prover: a child process. (Unit tests have no server binary to
/// start and call the analysis directly; `tests/isaguard.rs` runs the child.)
pub fn default_prover(path: &Path, flags: &[String], timeout: Duration) -> Result<Proof, String> {
    if cfg!(test) {
        analyze_file(path, flags)
    } else {
        run_command(&child_command(&[path.to_string_lossy().to_string(), flags.join(",")], Memory::AddressSpace), timeout)
    }
}

/// Accepted instructions of one file (recorded in the job metadata).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuardedFile {
    pub file: String,
    pub instructions: u64,
    pub by_needs: Counts,
    /// CPU features the tests on the way prove.
    pub tests: Vec<String>,
}

/// Instructions of one file that are not proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnprovenFile {
    pub file: String,
    pub unguarded: Counts,
    pub unknown: Counts,
    /// Instructions per reason code.
    pub reasons: BTreeMap<String, u64>,
}

/// The scan after the proofs.
#[derive(Debug, Clone, Default)]
pub struct Judged {
    /// The scan results with the accepted instructions removed.
    pub remaining: Vec<ScanResult>,
    pub guarded: Vec<GuardedFile>,
    pub unproven: Vec<UnprovenFile>,
    pub warnings: Vec<String>,
}

fn total(c: &Counts) -> u64 {
    c.values().fold(0, |a, b| a.saturating_add(*b))
}

/// The proof must account for exactly the instructions the scan found.
fn consistent(r: &ScanResult, p: &Proof) -> bool {
    let mut sum = Counts::new();
    for c in [&p.guarded, &p.unguarded, &p.unknown] {
        for (k, v) in c {
            let e = sum.entry(k.clone()).or_insert(0);
            *e = e.saturating_add(*v);
        }
    }
    p.outside == r.outside && sum == r.by_needs
}

/// Everything in `r` is unproven, for one reason.
fn not_proven(r: &ScanResult, code: &str, why: &str) -> (ScanResult, UnprovenFile) {
    let mut out = r.clone();
    for v in &mut out.violations {
        v.guard = Some("unknown".to_string());
        v.reason = Some(clean(&format!("{}: {}", code, why)));
    }
    let u = UnprovenFile {
        file: r.file.clone(),
        unguarded: Counts::new(),
        unknown: r.by_needs.clone(),
        reasons: [(code.to_string(), r.outside)].into(),
    };
    (out, u)
}

/// Proves what it can in the files of `scans` (found in `dir`) that have
/// instructions outside the target.
pub fn judge(scans: &[ScanResult], dir: &Path, flags: &[String], prover: &Prover) -> Judged {
    let mut j = Judged::default();
    let start = Instant::now();
    let mut room = MAX_ANSWER as usize;
    for r in scans {
        if r.outside == 0 {
            j.remaining.push(r.clone());
            continue;
        }
        let left = TOTAL_TIMEOUT.saturating_sub(start.elapsed()).min(TIMEOUT);
        let proof = if left.is_zero() {
            Err("the time limit for all files was reached".to_string())
        } else {
            prover(&dir.join(&r.file), flags, left).and_then(|p| {
                let size = serde_json::to_vec(&p).map_or(usize::MAX, |v| v.len());
                if !consistent(r, &p) {
                    Err("the analysis and the scan disagree".to_string())
                } else if size > room {
                    Err("the findings of all files together are too long".to_string())
                } else {
                    room -= size;
                    Ok(p)
                }
            })
        };
        let p = match proof {
            Ok(p) => p,
            Err(e) => {
                eprintln!("ISA guard analysis of {}: {}", r.file, e);
                let (out, u) = not_proven(r, "analysis_failed", &e);
                j.remaining.push(out);
                j.unproven.push(u);
                continue;
            }
        };
        for f in &p.findings {
            j.warnings.push(format!("{}: {}", r.file, clean(f)));
        }
        let accepted = total(&p.guarded);
        if accepted > 0 {
            j.guarded.push(GuardedFile { file: r.file.clone(), instructions: accepted, by_needs: p.guarded.clone(), tests: p.tests.clone() });
        }
        let mut out = r.clone();
        out.outside = r.outside.saturating_sub(accepted);
        for (k, v) in &p.guarded {
            let e = out.by_needs.entry(k.clone()).or_insert(0);
            *e = e.saturating_sub(*v);
        }
        out.by_needs.retain(|_, v| *v > 0);
        out.by_mnemonic = p.mnemonics.clone();
        // The scan lists only the first instructions, which may all be
        // accepted ones: list the unproven groups instead.
        out.violations = p
            .sites
            .iter()
            .map(|s| Violation {
                address: s.address.clone(),
                instruction: s.mnemonic.clone(),
                needs: s.needs.clone(),
                function: s.function.clone(),
                guard: Some(s.state.clone()),
                reason: Some(format!("{}: {}", s.code, s.text)),
                origin: s.origin,
                count: s.count,
            })
            .collect();
        if out.outside > 0 {
            j.unproven.push(UnprovenFile { file: r.file.clone(), unguarded: p.unguarded.clone(), unknown: p.unknown.clone(), reasons: p.reasons.clone() });
        }
        j.remaining.push(out);
    }
    j
}

/// Small C programs for the guard tests (the host's C compiler).
#[cfg(test)]
pub(crate) mod fixtures {
    use std::path::{Path, PathBuf};

    thread_local! {
        /// Every question of this thread stays without an answer.
        pub(crate) static NO_ANSWER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub(crate) fn without_answers<T>(f: impl FnOnce() -> T) -> T {
        NO_ANSWER.set(true);
        let r = f();
        NO_ANSWER.set(false);
        r
    }

    const AVX2: &str = r#"#include <immintrin.h>
__attribute__((noinline, target("avx2"))) static void add_avx2(int *a) {
    __m256i v = _mm256_loadu_si256((const __m256i *)a);
    _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));
}
__attribute__((noinline)) static void add_base(int *a) { for (int i = 0; i < 8; i++) a[i] += a[i]; }
"#;

    /// Programs running AVX2 code: behind the right CPUID test, without any,
    /// behind a test of SSE4.2, and behind an ifunc resolver that tests SSE4.2
    /// (`IFUNC_WRONG`).
    pub(crate) const GUARDED: &str = "static int a[8]; int main(void) { if (__builtin_cpu_supports(\"avx2\")) add_avx2(a); else add_base(a); return a[0]; }";
    pub(crate) const UNGUARDED: &str = "static int a[8]; int main(void) { add_avx2(a); return a[0]; }";
    pub(crate) const WRONG: &str = "static int a[8]; int main(void) { if (__builtin_cpu_supports(\"sse4.2\")) add_avx2(a); else add_base(a); return a[0]; }";
    pub(crate) const IFUNC_WRONG: &str = "static void (*resolve(void))(int *) { __builtin_cpu_init(); return __builtin_cpu_supports(\"sse4.2\") ? add_avx2 : add_base; }\n\
         void add(int *a) __attribute__((ifunc(\"resolve\")));\nstatic int a[8]; int main(void) { add(a); return a[0]; }";

    pub(crate) fn compile(dir: &Path, name: &str, main: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let src = dir.join(format!("{}.c", name));
        std::fs::write(&src, format!("{}{}\n", AVX2, main)).unwrap();
        let out = dir.join(name);
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let st = std::process::Command::new(cc).args(["-O2", "-o"]).arg(&out).arg(&src).status().expect("a C compiler");
        assert!(st.success(), "compile {}", name);
        std::fs::remove_file(src).unwrap();
        out
    }

    pub(crate) fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("koval_guard_{}_{}", name, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub(crate) fn ivy() -> Vec<String> {
        crate::hwdefaults::tests::IVY.iter().map(|s| s.to_string()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::swarog::{scan_dir, violations_text};

    fn prove(p: &Path, f: &[String], _: Duration) -> Result<Proof, String> {
        analyze_file(p, f)
    }

    fn judged(name: &str, main: &str) -> (Vec<ScanResult>, Judged, Proof) {
        let d = dir(name);
        let bin = compile(&d, name, main);
        let flags = ivy();
        let scans = scan_dir(&d, &flags).unwrap();
        assert!(scans[0].outside > 0, "{}: the fixture has AVX2: {:?}", name, scans);
        let j = judge(&scans, &d, &flags, &prove);
        let p = analyze_file(&bin, &flags).unwrap();
        std::fs::remove_dir_all(d).ok();
        (scans, j, p)
    }

    #[test]
    fn a_proven_guard_is_accepted_and_recorded() {
        let (scans, j, p) = judged("guarded", GUARDED);
        assert_eq!(j.remaining[0].outside, 0, "{:?}", p);
        assert!(j.remaining[0].by_needs.is_empty() && j.unproven.is_empty());
        assert_eq!(j.guarded.len(), 1);
        assert_eq!(j.guarded[0].instructions, scans[0].outside);
        assert_eq!(j.guarded[0].by_needs, scans[0].by_needs);
        assert!(j.guarded[0].tests.iter().any(|t| t == "avx2"), "{:?}", j.guarded[0].tests);
    }

    #[test]
    fn code_without_any_test_is_unguarded() {
        let (scans, j, _) = judged("unguarded", UNGUARDED);
        assert_eq!(j.remaining[0].outside, scans[0].outside);
        assert!(j.guarded.is_empty());
        assert_eq!(j.unproven[0].unguarded, scans[0].by_needs);
        let t = violations_text(&j.remaining);
        assert!(t.contains("UNGUARDED (no_guard:") && t.contains("vpaddd"), "{}", t);
    }

    #[test]
    fn a_test_of_another_feature_is_not_a_guard() {
        let (scans, j, _) = judged("wrong", WRONG);
        assert_eq!(j.remaining[0].outside, scans[0].outside);
        assert!(j.guarded.is_empty());
        assert_eq!(j.unproven[0].unknown, scans[0].by_needs);
        assert!(j.unproven[0].reasons.contains_key("other_feature_tested"), "{:?}", j.unproven);
        let t = violations_text(&j.remaining);
        assert!(t.contains("guard UNKNOWN (other_feature_tested:") && t.contains("not avx2"), "{}", t);
        assert!(j.warnings.iter().any(|w| w.contains("wrong_feature_test")), "{:?}", j.warnings);
    }

    #[test]
    fn an_ifunc_resolver_is_a_proof_only_of_what_it_tests() {
        // The resolver tests SSE4.2 and returns AVX2 code.
        let (scans, j, _) = judged("ifunc-wrong", IFUNC_WRONG);
        assert_eq!(j.remaining[0].outside, scans[0].outside);
        assert!(j.guarded.is_empty());
        assert!(j.unproven[0].reasons.contains_key("other_feature_tested"), "{:?}", j.unproven);
        assert!(j.warnings.iter().any(|w| w.contains("wrong_feature_test")), "{:?}", j.warnings);
        // The same resolver testing AVX2.
        let right = IFUNC_WRONG.replace("\"sse4.2\"", "\"avx2\"");
        let (scans, j, p) = judged("ifunc-right", &right);
        assert_eq!(j.remaining[0].outside, 0, "{:?}", p);
        assert_eq!(j.guarded[0].instructions, scans[0].outside);
        assert!(j.guarded[0].tests.iter().any(|t| t == "avx2"));
    }

    /// The fixture's AVX2 function behind a test, as a library. `linkage`
    /// says whether the function itself is exported.
    fn library_source(linkage: &str) -> String {
        format!(
            "#include <immintrin.h>\n\
             __attribute__((noinline, target(\"avx2\"))) {linkage} void add_avx2(int *a) {{\n\
             __m256i v = _mm256_loadu_si256((const __m256i *)a);\n\
             _mm256_storeu_si256((__m256i *)a, _mm256_add_epi32(v, v));\n}}\n\
             void add(int *a) {{ if (__builtin_cpu_supports(\"avx2\")) add_avx2(a); else a[0]++; }}\n"
        )
    }

    fn tool(d: &Path, program: &str, args: &[&str]) {
        let st = std::process::Command::new(program).args(args).current_dir(d).status().expect(program);
        assert!(st.success(), "{} {:?}", program, args);
    }

    #[test]
    fn a_shared_library_is_proven_only_where_no_caller_can_skip_the_test() {
        for (linkage, proven) in [("static", true), ("", false)] {
            let d = dir("shared");
            std::fs::create_dir_all(d.join("lib")).unwrap();
            std::fs::write(d.join("a.c"), library_source(linkage)).unwrap();
            tool(&d, "cc", &["-O2", "-fPIC", "-shared", "-o", "lib/liba.so", "a.c"]);
            std::fs::remove_file(d.join("a.c")).unwrap();
            let scans = scan_dir(&d, &ivy()).unwrap();
            assert_eq!(scans[0].file, "lib/liba.so");
            assert!(scans[0].outside > 0, "{:?}", scans);
            let j = judge(&scans, &d, &ivy(), &prove);
            assert_eq!(j.remaining[0].outside == 0, proven, "{:?} {:?}", linkage, j.unproven);
            std::fs::remove_dir_all(d).ok();
        }
    }

    #[test]
    fn a_static_library_is_scanned_and_never_proven() {
        let d = dir("static");
        std::fs::create_dir_all(d.join("lib")).unwrap();
        std::fs::write(d.join("a_member_with_a_long_name.c"), library_source("static")).unwrap();
        tool(&d, "cc", &["-O2", "-c", "a_member_with_a_long_name.c"]);
        tool(&d, "ar", &["crs", "lib/liba.a", "a_member_with_a_long_name.o"]);
        std::fs::remove_file(d.join("a_member_with_a_long_name.c")).unwrap();
        std::fs::remove_file(d.join("a_member_with_a_long_name.o")).unwrap();
        let scans = scan_dir(&d, &ivy()).unwrap();
        assert!(scans[0].outside > 0, "{:?}", scans);
        assert_eq!(scans[0].violations[0].function.as_deref(), Some("a_member_with_a_long_name.o"));
        let j = judge(&scans, &d, &ivy(), &prove);
        assert_eq!(j.remaining[0].outside, scans[0].outside);
        assert!(j.guarded.is_empty() && j.unproven[0].reasons.contains_key("relocatable_object"), "{:?}", j.unproven);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn an_archive_that_cannot_be_scanned_is_an_error() {
        let d = dir("badar");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.c"), "int f(void) { return 1; }\n").unwrap();
        std::fs::write(d.join("t.txt"), "text\n").unwrap();
        tool(&d, "cc", &["-O2", "-c", "a.c"]);
        tool(&d, "cc", &["-O2", "-flto", "-fno-fat-lto-objects", "-c", "-o", "lto.o", "a.c"]);
        tool(&d, "ar", &["crs", "good.a", "a.o"]);
        tool(&d, "ar", &["crsT", "thin.a", "a.o"]);
        tool(&d, "ar", &["crs", "text.a", "t.txt"]);
        tool(&d, "ar", &["crs", "lto.a", "lto.o"]);
        let mut cut = std::fs::read(d.join("good.a")).unwrap();
        cut.truncate(cut.len() - 10);
        std::fs::write(d.join("cut.a"), cut).unwrap();
        assert!(crate::swarog::scan_elf(&d.join("good.a"), &ivy()).unwrap().unwrap().instructions > 0);
        for bad in ["thin.a", "text.a", "lto.a", "cut.a"] {
            let r = crate::swarog::scan_elf(&d.join(bad), &ivy());
            assert!(r.is_err(), "{}: {:?}", bad, r);
        }
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_failing_or_disagreeing_analysis_proves_nothing() {
        let d = dir("fail");
        compile(&d, "guarded", GUARDED);
        let scans = scan_dir(&d, &ivy()).unwrap();
        let fail = |_: &Path, _: &[String], _: Duration| -> Result<Proof, String> { Err("boom".to_string()) };
        // Claims more, fewer or other instructions than the scan found.
        let good = analyze_file(&d.join("guarded"), &ivy()).unwrap();
        let more = |_: &Path, _: &[String], _: Duration| {
            let mut p = good.clone();
            p.outside += 1;
            p.guarded.values_mut().for_each(|v| *v += 1);
            Ok(p)
        };
        let other = |_: &Path, _: &[String], _: Duration| {
            let mut p = good.clone();
            p.guarded = [("fma".to_string(), p.outside)].into();
            Ok(p)
        };
        let nothing = |_: &Path, _: &[String], _: Duration| Ok(Proof::default());
        for prover in [&fail as &Prover, &more, &other, &nothing] {
            let j = judge(&scans, &d, &ivy(), prover);
            assert_eq!(j.remaining[0].outside, scans[0].outside);
            assert_eq!(j.remaining[0].by_needs, scans[0].by_needs);
            assert!(j.guarded.is_empty());
            assert_eq!(j.unproven[0].reasons["analysis_failed"], scans[0].outside);
            assert!(violations_text(&j.remaining).contains("guard UNKNOWN (analysis_failed"));
        }
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_findings_of_all_files_have_one_limit() {
        let scan = |i: usize| ScanResult { file: format!("f{i}"), outside: 1, by_needs: [("avx2".to_string(), 1)].into(), ..Default::default() };
        let scans: Vec<ScanResult> = (0..40).map(scan).collect();
        let long = |_: &Path, _: &[String], _: Duration| {
            Ok(Proof { outside: 1, unknown: [("avx2".to_string(), 1)].into(), findings: vec!["x".repeat(1 << 20)], ..Default::default() })
        };
        let j = judge(&scans, Path::new("/nonexistent"), &[], &long);
        let failed = j.unproven.iter().filter(|u| u.reasons.contains_key("analysis_failed")).count();
        assert_eq!((j.remaining.len(), j.unproven.len(), failed), (40, 40, 9));
    }

    #[test]
    fn a_child_that_hangs_crashes_or_talks_nonsense_is_an_error() {
        let sh = |s: &str| run_command(&["/bin/sh".to_string(), "-c".to_string(), s.to_string()], Duration::from_secs(2));
        let empty = serde_json::to_string(&Proof::default()).unwrap();
        assert_eq!(sh(&format!("echo '{}'", empty)).unwrap(), Proof::default());
        assert!(sh("exec sleep 30").unwrap_err().contains("did not finish"));
        assert!(sh(&format!("echo '{}'; exit 3", empty)).unwrap_err().contains("failed"));
        assert!(sh("kill -SEGV $$").unwrap_err().contains("failed"));
        assert!(sh("echo nonsense").unwrap_err().contains("no valid result"));
        assert!(sh("exit 0").is_err());
        assert!(sh("echo '{\"outside\":0,\"extra\":1}'").is_err());
        assert!(sh("head -c 2000000 /dev/zero").unwrap_err().contains("too much"));
        assert!(run_command(&["/nonexistent".to_string()], Duration::from_secs(1)).is_err());
    }

    /// No answer is told apart from "looked at and refused".
    #[test]
    fn a_reader_that_does_not_finish_is_not_a_refusal() {
        let sh = |s: &str, max| run_child::<Result<u32, String>>(&["/bin/sh".to_string(), "-c".to_string(), s.to_string()], Duration::from_secs(2), max);
        assert_eq!(sh("echo '{\"Ok\":7}'", 100), Ok(Ok(7)));
        assert_eq!(sh("echo '{\"Err\":\"why\"}'", 100), Ok(Err("why".to_string())));
        assert!(sh("echo '{\"Ok\":7}'", 5).unwrap_err().contains("too much"));
        assert!(sh("exec sleep 30", 100).unwrap_err().contains("did not finish"));

        let d = dir("answers");
        std::fs::write(d.join("p"), b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\x3e\0").unwrap();
        let e = crate::swarog::scan_outputs(&d, &[]).unwrap_err();
        assert!(!e.broken && e.message.contains("cannot be scanned"), "{e:?}");
        // An answer of another form.
        let e = ask::<u32>(&d, &Question::Reports).unwrap_err();
        assert!(e.broken && e.message.contains("could not be checked"), "{e:?}");
        std::fs::remove_dir_all(d).ok();
    }

    /// What the metadata does not show still comes back from the child.
    #[test]
    fn the_scan_keeps_the_origin_of_a_finding() {
        let d = dir("origin");
        std::fs::write(d.join("a.c"), library_source("").replace("add_avx2", "_ZN4main3add17h0123456789abcdefE")).unwrap();
        tool(&d, "cc", &["-O2", "-fPIC", "-shared", "-o", "liba.so", "a.c"]);
        std::fs::remove_file(d.join("a.c")).unwrap();
        let (scans, _) = crate::swarog::scan_outputs(&d, &ivy()).unwrap();
        let v = &scans[0].violations[0];
        assert_eq!((v.origin, v.count), (crate::swarog_hint::Origin::Rust, 1), "{v:?}");
        std::fs::remove_dir_all(d).ok();
    }

    /// Code loaded from address 0: the scan reads it in full.
    #[test]
    fn a_file_whose_code_segment_starts_at_zero_is_scanned() {
        let d = dir("zero");
        let src = d.join("z.c");
        std::fs::write(&src, "int main(void) { return 0; }\n").unwrap();
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let st = std::process::Command::new(cc)
            .args(["-O2", "-fPIE", "-pie", "-Wl,-z,noseparate-code", "-o"])
            .arg(d.join("z"))
            .arg(&src)
            .status()
            .expect("a C compiler");
        assert!(st.success());
        assert_eq!(scan_dir(&d, &ivy()).unwrap()[0].outside, 0);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn malformed_files_fail_closed() {
        let d = dir("malformed");
        let bin = compile(&d, "p", UNGUARDED);
        let whole = std::fs::read(&bin).unwrap();
        // Cut in the middle: the section headers at the end are gone.
        std::fs::write(&bin, &whole[..whole.len() / 2]).unwrap();
        let e = scan_dir(&d, &ivy()).unwrap_err();
        assert!(e.contains("cannot be scanned"), "{}", e);
        if let Ok(p) = analyze_file(&bin, &ivy()) {
            assert!(p.guarded.is_empty(), "{:?}", p);
        }
        // Not an x86 ELF file at all: skipped as before.
        std::fs::write(&bin, b"#!/bin/sh\necho hello\n").unwrap();
        assert!(scan_dir(&d, &ivy()).unwrap().is_empty());
        assert!(analyze_file(&bin, &ivy()).is_err());
        // Random damage must not panic.
        for seed in 0..40u64 {
            let mut x = whole.clone();
            let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            for _ in 0..60 {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                let i = 16 + (s as usize % (x.len() - 16));
                x[i] = (s >> 32) as u8;
            }
            std::fs::write(&bin, &x).unwrap();
            let _ = scan_dir(&d, &ivy());
            let _ = analyze_file(&bin, &ivy());
        }
        std::fs::remove_dir_all(d).ok();
    }
}
