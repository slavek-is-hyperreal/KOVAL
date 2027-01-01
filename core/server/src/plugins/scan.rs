//! A scanner plugin reads the finished files of a build, in a machine of its
//! own ([`crate::sandbox::run_scan`]), and says which instructions the target
//! lacks and which of them a CPUID test guards. In words: the command `scan` in
//! `formats/plugin/PROTOCOL.md`.
//!
//! **What the scanner says is a claim; this file holds it to its form.** The
//! core reads itself which files are x86 code or static libraries, asks about
//! each of them, and takes an answer only when it has exactly one entry for
//! each, with sums that are right. Anything else, also a scanner that crashes or
//! does not end, is a [`Failure`] that is `broken`, and the build fails: a
//! program that nobody checked is never passed on in silence. A scanner that
//! says "nothing found" in the right form is believed; the signed statement
//! names it.
//!
//! What follows from a finding is decided in `worker.rs`, the same for the
//! server's own scan.

use super::build::{Image, CODE};
use crate::isaguard::{judge, proven, Failure, Judged, PROOFS};
use crate::sandbox::{run_scan, Config, VmScan, GUEST_FILES, GUEST_OUT};
use crate::said::{said, Said};
use crate::swarog::ScanResult;
use koval_plugin_format::manifest::PROTOCOL;
use schema::scan::{clean, AskedFile, Counts, FileType, Findings, Proof, Scan, Seen, FINDINGS_FILE, LIST_MAX, MAX_FINDINGS};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The time of one scan; what the plugin proposes only lowers it. As long as
/// the server's own scan and its proofs may take together.
const TIMEOUT_SECS: u64 = 1800;
/// Characters of a symbol or of the name of an instruction.
const NAME_MAX: usize = 4096;
/// Different feature sets or instructions of one file.
const KEYS_MAX: usize = 8192;
/// Features that the tests on the way to an instruction prove.
const TESTS_MAX: usize = 64;

/// Which plugin read the result (`build_metadata.swarog.scanned_by`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScannedBy {
    pub id: String,
    pub version: String,
    pub digest: String,
}

impl From<&Image> for ScannedBy {
    fn from(i: &Image) -> ScannedBy {
        ScannedBy { id: i.id.clone(), version: i.version.clone(), digest: i.digest.clone() }
    }
}

/// What the returned files hold, from the server's own scan or from a scanner.
#[derive(Debug, Default)]
pub struct Read {
    pub scans: Vec<ScanResult>,
    /// Static libraries that cannot be scanned (file, reason).
    pub unread: Vec<(String, Said)>,
    pub judged: Judged,
    /// Libraries that a scanner read and that hold no code.
    pub no_code: Vec<String>,
    /// The scanner that ran; the server's own scan, or none, leaves it out.
    pub by: Option<ScannedBy>,
}

/// The files of the result that a scanner must read, by their first bytes.
pub fn to_scan(dir: &Path) -> Result<Vec<(String, FileType)>, String> {
    let mut out = Vec::new();
    for name in crate::outputs::files(dir)? {
        let mut head = Vec::new();
        std::fs::File::open(dir.join(&name)).and_then(|f| f.take(64).read_to_end(&mut head)).map_err(|e| format!("Failed to read build outputs: {e}"))?;
        if swarog_doctor::scan::is_x86_elf(&head) {
            out.push((name, FileType::ElfX86));
        } else if head.starts_with(b"!<arch>\n") || head.starts_with(b"!<thin>\n") {
            out.push((name, FileType::Archive));
        }
    }
    Ok(out)
}

/// Lets the scanner read the files of `dir` in the machine `vm_id`.
pub fn read(cfg: &Config, scanner: &Image, vm_id: &str, dir: &Path, flags: &[String]) -> Result<Read, Failure> {
    let found = to_scan(dir).map_err(|message| Failure { message: message.into(), broken: false })?;
    if found.is_empty() {
        // Nobody needs a machine to look at nothing; the worker says that
        // nothing was checked.
        return Ok(Read::default());
    }
    let who = said!("the scanner {id} {version}", id = scanner.id, version = scanner.version);
    let broken = |why: Said| Failure { message: said!("{code}: {who} did not check the finished programs, so this build fails: {why}", code = CODE, who, why), broken: true };
    let asked: Vec<AskedFile> =
        found.iter().enumerate().map(|(n, (name, kind))| AskedFile { path: format!("{GUEST_FILES}/{n}"), name: name.clone(), kind: *kind }).collect();
    let request = Scan {
        protocol: PROTOCOL,
        command: "scan".to_string(),
        out: GUEST_OUT.to_string(),
        features: flags.to_vec(),
        proofs: PROOFS.map(String::from).to_vec(),
        files: asked,
    };
    let scan = VmScan {
        id: vm_id,
        files: found.iter().map(|(name, _)| dir.join(name)).collect(),
        request: &request,
        timeout_secs: scanner.timeout_secs.unwrap_or(TIMEOUT_SECS).min(TIMEOUT_SECS),
    };
    let work = cfg.jobs_dir.join(vm_id).with_extension("work");
    let answer = run_scan(cfg, scanner, &scan).map_err(Said::from).and_then(|res| {
        crate::worker::plugin_verdict(&who, scanner.entry.as_deref().unwrap_or_default(), &res).map_err(|(why, _)| {
            let log = clean_end(&res.guest_log);
            if log.is_empty() { why } else { said!("{why}; the end of its log: {log}", why, log) }
        })?;
        findings(&res.out_dir.join(FINDINGS_FILE)).map_err(Said::from)
    });
    std::fs::remove_dir_all(&work).ok();
    let checked = answer.and_then(|f| check(&request.files, f).map_err(Said::from)).map_err(broken)?;
    // As for the server's own scan: only a library may be left out.
    if let Some((_, message)) = checked.unreadable.iter().find(|(name, _)| !name.ends_with(".a")) {
        return Err(Failure { message: crate::tool_words::said(message), broken: false });
    }
    let judged = judge(&checked.scans, dir, flags, &|path, _, _| {
        let name = path.strip_prefix(dir).ok().and_then(Path::to_str).unwrap_or_default();
        checked.proofs.get(name).cloned().unwrap_or_else(|| Err("the scanner gave no proof".to_string()))
    });
    Ok(Read { scans: checked.scans, unread: checked.unreadable.into_iter().map(|(f, why)| (f, crate::tool_words::said(&why))).collect(), judged, no_code: checked.no_code, by: Some(scanner.into()) })
}

/// The last lines of a log, as one line.
fn clean_end(log: &str) -> String {
    let lines: Vec<&str> = log.lines().rev().take(3).collect();
    clean(&lines.into_iter().rev().collect::<Vec<_>>().join(" | "))
}

fn findings(file: &Path) -> Result<Findings, String> {
    let mut said = Vec::new();
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
        .and_then(|f| f.take(MAX_FINDINGS + 1).read_to_end(&mut said))
        .map_err(|_| "it returned no findings".to_string())?;
    if said.len() as u64 > MAX_FINDINGS {
        return Err(format!("its findings are longer than {MAX_FINDINGS} bytes"));
    }
    serde_json::from_slice(&said).map_err(|e| format!("its findings have another form than protocol {PROTOCOL}: {}", clean(&e.to_string())))
}

#[derive(Debug, Default)]
struct Checked {
    scans: Vec<ScanResult>,
    /// (file, message)
    unreadable: Vec<(String, String)>,
    no_code: Vec<String>,
    proofs: BTreeMap<String, Result<Proof, String>>,
}

/// Holds the findings against what was asked.
fn check(asked: &[AskedFile], said: Findings) -> Result<Checked, String> {
    if said.files.len() != asked.len() {
        return Err(format!("it was asked about {} files and answered about {}", asked.len(), said.files.len()));
    }
    let mut out = Checked::default();
    for (a, seen) in asked.iter().zip(said.files) {
        let wrong = |what: &str| format!("what it says of {} cannot be true: {what}", clean(&a.name));
        match seen {
            Seen::NoCode {} if a.kind == FileType::Archive => out.no_code.push(a.name.clone()),
            Seen::NoCode {} => return Err(wrong("an x86 program without x86 code")),
            Seen::Unreadable { why } => {
                let why = text(&why);
                let message = if why.starts_with(&a.name) { why } else { format!("{}: {why}", a.name) };
                out.unreadable.push((a.name.clone(), message));
            }
            Seen::Code { mut scan, origins, proof } => {
                if scan.file != a.name {
                    return Err(wrong("it names another file"));
                }
                counts(&scan).map_err(wrong)?;
                if origins.len() != scan.violations.len() {
                    return Err(wrong("the origins do not belong to the instructions listed"));
                }
                for (v, origin) in scan.violations.iter_mut().zip(origins) {
                    if v.guard.is_some() || v.reason.is_some() || !features(&v.needs) {
                        return Err(wrong("an instruction in its list has another form"));
                    }
                    (v.origin, v.count) = (origin, 1);
                    (v.address, v.instruction) = (clean(&v.address), text(&v.instruction));
                    v.function = v.function.as_deref().map(text);
                }
                scan.undecodable_reached_at.iter_mut().for_each(|at| *at = clean(at));
                match proof {
                    None if scan.outside == 0 => {}
                    Some(proof) if scan.outside > 0 => {
                        let proof = match proof {
                            Ok(p) => Ok(proof_of(&scan, p).map_err(wrong)?),
                            Err(why) => Err(clean(&why)),
                        };
                        out.proofs.insert(a.name.clone(), proof);
                    }
                    _ => return Err(wrong("it has a proof without an instruction outside the target, or the other way round")),
                }
                out.scans.push(scan);
            }
        }
    }
    Ok(out)
}

/// A symbol or a longer sentence: without control characters.
fn text(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect()
}

fn sum(c: &Counts) -> Option<u64> {
    c.values().try_fold(0u64, |a, b| a.checked_add(*b))
}

/// Names of CPU features, which rules and exceptions compare.
fn features(names: &[String]) -> bool {
    let plain = |n: &String| !n.is_empty() && n.len() <= 64 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    !names.is_empty() && names.len() <= 16 && names.iter().all(plain)
}

/// Keys of `by_needs`: features in order, each once.
fn feature_sets(c: &Counts) -> bool {
    c.len() <= KEYS_MAX
        && c.keys().all(|k| {
            let names: Vec<String> = k.split('+').map(String::from).collect();
            features(&names) && names.windows(2).all(|w| w[0] < w[1])
        })
}

fn mnemonics(c: &Counts) -> bool {
    c.len() <= KEYS_MAX && c.keys().all(|k| k.len() <= 64 && k.bytes().all(|b| b.is_ascii_graphic()))
}

fn counts(r: &ScanResult) -> Result<(), &'static str> {
    if sum(&r.by_needs) != Some(r.outside) || sum(&r.by_mnemonic) != Some(r.outside) {
        return Err("its sums are not the number of instructions outside the target");
    }
    if [r.outside, r.tzcnt_on_non_bmi, r.prefetchw_as_hint].iter().try_fold(0u64, |a, b| a.checked_add(*b)).is_none_or(|n| n > r.instructions) {
        return Err("more instructions outside the target than instructions");
    }
    if r.violations.len() as u64 != r.outside.min(LIST_MAX as u64) {
        return Err("the list of instructions is not as long as it must be");
    }
    if !feature_sets(&r.by_needs) || !mnemonics(&r.by_mnemonic) {
        return Err("the names of features or instructions have another form");
    }
    if r.undecodable_reached > r.undecodable || r.undecodable_reached_at.len() as u64 > r.undecodable_reached.min(LIST_MAX as u64) {
        return Err("the places that cannot be decoded do not add up");
    }
    Ok(())
}

fn proof_of(r: &ScanResult, mut p: Proof) -> Result<Proof, &'static str> {
    let guarded = proven(r, &p).ok_or("the proof does not account for the instructions found, or is of a kind that nobody asked for")?;
    // Both are parts of `outside`, which has been summed up.
    let open = sum(&guarded).and_then(|n| r.outside.checked_sub(n));
    if sum(&p.reasons) != open || sum(&p.mnemonics) != open || !mnemonics(&p.mnemonics) || !mnemonics(&p.reasons) {
        return Err("the reasons do not account for the instructions without a proof");
    }
    let listed = p.sites.iter().try_fold(0u64, |n, s| n.checked_add(s.count));
    if p.sites.len() > LIST_MAX || listed.is_none_or(|n| Some(n) > open) || (p.sites.is_empty() && open != Some(0)) {
        return Err("the list of unproven places does not fit the counts");
    }
    if p.tests.len() > TESTS_MAX || p.findings.len() > LIST_MAX {
        return Err("a list is longer than it may be");
    }
    for s in &mut p.sites {
        if !matches!(s.state.as_str(), "unguarded" | "unknown") || !features(&s.needs) {
            return Err("an unproven place has another form");
        }
        for t in [&mut s.address, &mut s.mnemonic, &mut s.code, &mut s.text] {
            *t = clean(t);
        }
        s.function = s.function.as_deref().map(clean);
    }
    p.tests.iter_mut().chain(&mut p.findings).for_each(|t| *t = clean(t));
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isaguard::fixtures;
    use schema::scan::Origin;

    fn ask(name: &str, kind: FileType) -> AskedFile {
        AskedFile { path: "/run/in/files/0".into(), name: name.into(), kind }
    }

    /// What the plugin's code says of this program.
    fn honest(main: &str) -> (AskedFile, Findings) {
        let d = fixtures::dir("scanner");
        let bin = fixtures::compile(&d, "prog", main);
        let scan = swarog_doctor::scan::file(&bin, "prog", &fixtures::ivy(), 1 << 20).unwrap().unwrap();
        let scan = ScanResult { file: "prog".into(), ..scan };
        let proof = (scan.outside > 0).then(|| swarog_doctor::scan::prove(&bin, &fixtures::ivy(), &PROOFS.map(String::from)));
        std::fs::remove_dir_all(d).ok();
        (ask("prog", FileType::ElfX86), Findings { files: vec![Seen::Code { origins: scan.violations.iter().map(|v| v.origin).collect(), scan, proof }] })
    }

    fn json(f: &Findings) -> serde_json::Value {
        serde_json::to_value(f).unwrap()
    }

    #[test]
    fn honest_findings_pass_whole() {
        for main in [fixtures::GUARDED, fixtures::UNGUARDED, fixtures::WRONG, fixtures::IFUNC_WRONG, "int main(void) { return 0; }"] {
            let (asked, said) = honest(main);
            // As it comes: through JSON.
            let came: Findings = serde_json::from_value(json(&said)).unwrap();
            let c = check(&[asked], came).unwrap();
            let Seen::Code { scan, proof, .. } = &said.files[0] else { panic!() };
            assert_eq!((&c.scans[0], c.proofs.get("prog")), (scan, proof.as_ref()), "{main}");
        }
    }

    /// Every way to be wrong in form that the core knows.
    #[test]
    fn findings_that_cannot_be_true_are_refused() {
        type Change = (&'static str, fn(&mut serde_json::Value));
        let big = serde_json::json!(u64::MAX);
        assert_eq!(big.as_u64(), Some(u64::MAX));
        let changes: &[Change] = &[
            ("no file", |v| v["files"] = serde_json::json!([])),
            ("a file more", |v| { let f = v["files"][0].clone(); v["files"].as_array_mut().unwrap().push(f) }),
            ("no code in a program", |v| v["files"][0] = serde_json::json!({"no_code": {}})),
            ("another file", |v| v["files"][0]["code"]["scan"]["file"] = "other".into()),
            ("fewer outside", |v| v["files"][0]["code"]["scan"]["outside"] = 0.into()),
            ("nothing outside, no proof", |v| { let c = &mut v["files"][0]["code"]; c["scan"]["outside"] = 0.into(); c.as_object_mut().unwrap().remove("proof"); }),
            ("no proof", |v| drop(v["files"][0]["code"].as_object_mut().unwrap().remove("proof"))),
            ("no list", |v| { let c = &mut v["files"][0]["code"]; c["scan"]["violations"] = serde_json::json!([]); c["origins"] = serde_json::json!([]) }),
            ("no origins", |v| v["files"][0]["code"]["origins"] = serde_json::json!([])),
            ("more outside than instructions", |v| v["files"][0]["code"]["scan"]["instructions"] = 0.into()),
            ("a mnemonic too many", |v| v["files"][0]["code"]["scan"]["by_mnemonic"]["x"] = 1.into()),
            ("a sum that overflows", |v| v["files"][0]["code"]["scan"]["by_mnemonic"]["x"] = u64::MAX.into()),
            ("a feature that is no name", |v| { let n = &mut v["files"][0]["code"]["scan"]["by_needs"]; let c = n["avx2"].take(); *n = serde_json::json!({"avx2+": c}) }),
            ("a verdict in the list", |v| v["files"][0]["code"]["scan"]["violations"][0]["guard"] = "guarded".into()),
            ("guarded by a promise", |v| { let p = &mut v["files"][0]["code"]["proof"]["Ok"]; let u = p["unguarded"].take(); p["unguarded"] = serde_json::json!({}); p["guarded"] = serde_json::json!({"a_promise": u}) }),
            ("guarded, and the reasons say open", |v| { let p = &mut v["files"][0]["code"]["proof"]["Ok"]; let u = p["unguarded"].take(); p["unguarded"] = serde_json::json!({}); p["guarded"] = serde_json::json!({"ifunc": u}) }),
            ("less proven than found", |v| v["files"][0]["code"]["proof"]["Ok"]["unguarded"] = serde_json::json!({})),
            ("no unproven place", |v| v["files"][0]["code"]["proof"]["Ok"]["sites"] = serde_json::json!([])),
            ("a state of its own", |v| v["files"][0]["code"]["proof"]["Ok"]["sites"][0]["state"] = "fine".into()),
            ("an unknown field", |v| v["files"][0]["code"]["scan"]["signed"] = true.into()),
            ("a number that is none", |v| v["files"][0]["code"]["scan"]["outside"] = 1.5.into()),
            ("a negative number", |v| v["files"][0]["code"]["scan"]["undecodable"] = (-1).into()),
        ];
        let (asked, said) = honest(fixtures::UNGUARDED);
        for (what, change) in changes {
            let mut v = json(&said);
            change(&mut v);
            let r = serde_json::from_value::<Findings>(v).map_err(|e| e.to_string()).and_then(|f| check(std::slice::from_ref(&asked), f));
            assert!(r.is_err(), "{what}: {r:?}");
        }
    }

    #[test]
    fn a_failed_proof_and_an_unreadable_library_are_answers() {
        let (asked, mut said) = honest(fixtures::GUARDED);
        let Seen::Code { proof, .. } = &mut said.files[0] else { panic!() };
        *proof = Some(Err("did not\nfinish".into()));
        said.files.push(Seen::Unreadable { why: "lib/a.a: a thin archive".into() });
        said.files.push(Seen::NoCode {});
        let c = check(&[asked, ask("lib/a.a", FileType::Archive), ask("lib/b.a", FileType::Archive)], said).unwrap();
        assert_eq!(c.proofs["prog"], Err("did notfinish".to_string()));
        assert_eq!(c.unreadable, [("lib/a.a".to_string(), "lib/a.a: a thin archive".to_string())]);
        assert_eq!(c.scans.len(), 1);
    }

    /// Texts of the file go through without what could forge a line; numbers stay
    /// what they are, also above 2^53.
    #[test]
    fn texts_are_cleaned_and_numbers_are_whole() {
        const N: u64 = (1 << 53) + 1;
        let scan = ScanResult {
            file: "p".into(),
            instructions: N,
            outside: 0,
            undecodable: N,
            undecodable_reached: 1,
            undecodable_reached_at: vec!["0x1\n".into()],
            ..Default::default()
        };
        let said: Findings = serde_json::from_str(&serde_json::to_string(&Findings { files: vec![Seen::Code { scan, origins: vec![], proof: None }] }).unwrap()).unwrap();
        let c = check(&[ask("p", FileType::ElfX86)], said).unwrap();
        assert_eq!((c.scans[0].instructions, c.scans[0].undecodable, c.scans[0].undecodable_reached_at[0].as_str()), (N, N, "0x1"));
        assert_eq!(Origin::default(), Origin::NoName);
    }

    #[test]
    fn the_core_reads_itself_what_must_be_scanned() {
        let d = fixtures::dir("types");
        fixtures::compile(&d, "prog", "int main(void) { return 0; }");
        std::fs::create_dir_all(d.join("lib")).unwrap();
        let arm = { let mut h = b"\x7fELF\x02\x01\x01".to_vec(); h.resize(64, 0); h[18] = 183; h };
        for (name, bytes) in [("script", &b"#!/bin/sh\n"[..]), ("arm", &arm), ("lib/empty.a", b"!<arch>\n"), ("lib/thin.a", b"!<thin>\n"), ("nothing", b"")] {
            std::fs::write(d.join(name), bytes).unwrap();
        }
        let found = to_scan(&d).unwrap();
        assert_eq!(found, [("lib/empty.a".to_string(), FileType::Archive), ("lib/thin.a".to_string(), FileType::Archive), ("prog".to_string(), FileType::ElfX86)]);
        std::fs::remove_dir_all(d).ok();
    }
}
