//! Builds that a scanner plugin reads; see `build_tests.rs`. The stand-in for
//! Firecracker gives back what the test lets the scanner say.

use super::*;
use crate::isaguard::{fixtures, PROOFS};
use schema::scan::{Findings, Scan, Seen, FINDINGS_FILE};

const AVX2: &str = "__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");";
const DONE: &str = r#"{"protocol":0,"status":"done"}"#;

/// What the plugin's program says of these files, with the features of the
/// target of these jobs.
fn honest(files: &[(&str, &Path)]) -> Findings {
    let flags = job("x").hardware.cpu.flags;
    let look = |(name, path): &(&str, &Path)| match swarog_doctor::scan::file(path, name, &flags, 1 << 20) {
        Err(why) => Seen::Unreadable { why },
        Ok(None) => Seen::NoCode {},
        Ok(Some(mut scan)) => {
            scan.file = name.to_string();
            let proof = (scan.outside > 0).then(|| swarog_doctor::scan::prove(path, &flags, &PROOFS.map(String::from)));
            Seen::Code { origins: scan.violations.iter().map(|v| v.origin).collect(), scan, proof }
        }
    };
    Findings { files: files.iter().map(look).collect() }
}

impl Builds {
    /// VM number `n` gives back these files (`koval-out`), and ends so.
    pub(super) fn gives(&self, n: usize, files: &[(&str, &[u8])], exit: &str) {
        let guest = self.w.dir.join(format!("given{n}"));
        let _ = std::fs::remove_dir_all(&guest);
        std::fs::create_dir_all(guest.join("koval-out")).unwrap();
        for (name, data) in files {
            let at = guest.join("koval-out").join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, data).unwrap();
        }
        std::fs::write(guest.join("exit_code"), exit).unwrap();
        std::fs::write(guest.join("log"), "the scanner's log\n").unwrap();
        let args = ["--format=posix", "-cf", &format!("{n}.tar"), "-C", &format!("given{n}"), "koval-out", "exit_code", "log"];
        assert!(Command::new("tar").args(args).current_dir(&self.w.dir).status().unwrap().success());
    }

    /// VM number `n` is a scanner that says this.
    pub(super) fn says(&self, n: usize, findings: &Value) {
        self.gives(n, &[(ANSWER_FILE, DONE.as_bytes()), (FINDINGS_FILE, findings.to_string().as_bytes())], "0");
    }

    /// The program that VM number `n + 1` gives back.
    pub(super) fn program(&self, n: usize) -> PathBuf {
        self.w.dir.join(format!("guest{n}/koval-out/prog"))
    }

    pub(super) fn honest(&self, n: usize) -> Value {
        serde_json::to_value(honest(&[("prog", &self.program(n))])).unwrap()
    }

    fn policy(&self, scanners: &[&str], every: bool) -> String {
        let act = acts::form("policy.write", "policy", &json!({"policy": {"languages": [], "scanners": scanners, "every_file_scanned": every}})).unwrap();
        let seen = self.w.look(&act).unwrap();
        self.w.apply(&act, &seen).unwrap();
        english(&seen)
    }

    fn koval_toml(&mut self, text: &str) {
        self.url = remote(&self.w.dir.join(uuid::Uuid::new_v4().to_string()), &[("Makefile", "all:\n"), ("koval.toml", text)]).0;
    }

    pub(super) fn record(&self, id: &str) -> Value {
        let (_, status) = self.ask("GET", &format!("/build/{id}/status"));
        serde_json::from_str::<Value>(&status).unwrap()["build_metadata"].clone()
    }

    #[track_caller]
    fn stops(&self, words: &str) {
        let d = self.run();
        assert!(d.status == "failed" && d.error.starts_with(CODE) && d.error.contains(words), "{} {}", d.status, d.error);
    }
}

#[test]
fn a_scanner_reads_the_result_in_a_machine_of_its_own() {
    // Plain; then the program of a second project, and its scan.
    let b = builds_of(&["", ""]);
    let own = b.builds();
    let digest = b.w.waiting("doctor", "0.1.0");
    assert_eq!(b.builds().len(), own.len(), "waiting changes nothing");
    assert_eq!(b.booted().len(), 1);
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    let plan = b.plan().1;
    assert_eq!((&plan["plugins"][0]["digest"], &plan["cache"]["status"]), (&json!(digest), &json!("miss")), "{plan}");
    b.says(3, &b.honest(1));
    let id = b.builds();
    assert_eq!((b.booted(), b.plugins_of(&id)), (vec!["c image".to_string(), "c image".to_string(), IMAGE.to_string()], vec![digest.clone()]));
    // It gets the files and the features, and nothing of the project.
    assert_eq!(control(&b, 3, "cmd").unwrap(), "exec /koval/plugin scan");
    assert!(control(&b, 3, "env").is_none() && control(&b, 3, "build.sh").is_none());
    let asked: Scan = serde_json::from_str(&control(&b, 3, "request.json").unwrap()).unwrap();
    assert_eq!((asked.command.as_str(), asked.files.len(), asked.files[0].name.as_str(), asked.files[0].path.as_str()), ("scan", 1, "prog", "/run/in/files/0"));
    assert_eq!((asked.features, asked.proofs), (job("x").hardware.cpu.flags, PROOFS.map(String::from).to_vec()));
    // The record is that of the server's own scan, and names the scanner.
    let (mut theirs, ours) = (b.record(&id), b.record(&own));
    let by = theirs["swarog"].as_object_mut().unwrap().remove("scanned_by").unwrap();
    assert_eq!(by, json!({"id": "doctor", "version": "0.1.0", "digest": digest}));
    assert_eq!(theirs, ours);
    assert!(ours["swarog"]["scan"][0]["instructions"].as_u64().unwrap() > 0);
    // From the cache, and a block meets it.
    let hit = b.builds();
    assert_eq!((b.booted().len(), b.plugins_of(&hit)), (3, vec![digest.clone()]));
    b.w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!(b.ask("GET", &format!("/build/{hit}/binary")).0, StatusCode::CONFLICT);
    b.refuses("the scanner doctor 0.1.0 that reads the finished programs is blocked");
    // Removed: the server's own scan again.
    b.w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    let again = b.builds();
    assert!(b.record(&again)["swarog"].get("scanned_by").is_none());
    // Nothing of a scan is left on the disk.
    let left: Vec<_> = std::fs::read_dir(b.w.dir.join("jobs")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Its report is asked for later: out of the record, without the plugin, and
/// nothing that it ever got holds the token of whoever asked for the build.
#[test]
fn a_report_is_given_without_asking_the_scanner() {
    let mut b = builds_of(&[AVX2]);
    b.koval_toml("[swarog]\nenable = \"scan\"\n");
    let digest = b.w.waiting("doctor", "0.1.0");
    b.w.act(PLUGIN, &digest, json!({"do": "plugin", "grants": {"doctor.report.read": ["koval-read"]}})).unwrap();
    b.says(2, &b.honest(0));
    let id = b.builds();
    assert_eq!(b.booted().len(), 2);
    let whole = std::fs::read(b.w.dir.join("ctl2")).unwrap();
    assert!(whole.windows(7).any(|w| w == b"/run/in") && !whole.windows(5).any(|w| w == b"alice"), "the disk with its request");
    let get = |what: &str| {
        let (status, body) = b.ask("GET", &format!("/plugins/doctor/api/report/{id}{what}"));
        assert_eq!(status, StatusCode::OK, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()
    };
    let (report, found, record) = (get(""), get("/findings"), b.record(&id));
    assert_eq!((&report["items"][0]["file"], &report["items"][0]["verdict"], &report["complete"]), (&json!("prog"), &json!("needs_action"), &json!(true)), "{report}");
    assert_eq!(report["items"][0]["outside"], record["swarog"]["scan"][0]["outside"]);
    assert_eq!(found["items"][0]["needs"], json!(["avx2"]));
    assert_eq!(found["total"], json!(record["swarog"]["scan"][0]["violations"].as_array().unwrap().len()));
    // From the cache it is a result of the same plugin.
    let hit = b.builds();
    assert_eq!(b.ask("GET", &format!("/plugins/doctor/api/report/{hit}")).0, StatusCode::OK);
    assert_eq!(b.booted().len(), 2, "nothing was started");
    // A script beside it: nobody has read that.
    let program = std::fs::read(b.program(0)).unwrap();
    b.koval_toml("[swarog]\nenable = \"scan\"\n");
    b.gives(3, &[(ANSWER_FILE, DONE.as_bytes()), ("prog", &program), ("run.sh", b"#!/bin/sh\n")], "0");
    b.says(4, &b.honest(0));
    let id = b.builds();
    assert_eq!(b.record(&id)["isa_scan"]["status"], "incomplete");
    let report: Value = serde_json::from_str(&b.ask("GET", &format!("/plugins/doctor/api/report/{id}")).1).unwrap();
    assert_eq!((&report["complete"], &report["items"][1]), (&json!(false), &json!({"file": "run.sh", "verdict": "not_read"})), "{report}");
}

/// Whatever a scanner does instead of answering: the build fails, also where the
/// project accepts every finding.
#[test]
fn a_scanner_that_does_not_answer_fails_the_build() {
    for toml in ["", "[swarog]\nenable = \"scan\"\n"] {
        let mut b = builds();
        b.koval_toml(toml);
        b.w.enabled("doctor", "0.1.0");
        let good = b.honest(0);
        let mut lie = good.clone();
        lie["files"][0]["code"]["scan"]["outside"] = json!(7);
        let long = " ".repeat((32 << 20) + 1);
        let (answer, findings) = ((ANSWER_FILE, DONE.as_bytes()), good.to_string());
        let mut scan = 0;
        let mut says = |files: &[(&str, &[u8])], exit: &str, words: &str| {
            scan += 2;
            // An odd number is the build.
            if scan > 2 {
                std::fs::copy(b.w.dir.join("1.tar"), b.w.dir.join(format!("{}.tar", scan - 1))).unwrap();
            }
            b.gives(scan, files, exit);
            b.stops(words);
            assert_eq!(b.booted().len(), scan);
        };
        says(&[answer], "0", "returned no findings");
        says(&[answer, (FINDINGS_FILE, b"{")], "0", "another form");
        says(&[answer, (FINDINGS_FILE, long.as_bytes())], "0", "longer than");
        says(&[answer, (FINDINGS_FILE, lie.to_string().as_bytes())], "0", "cannot be true");
        says(&[answer, (FINDINGS_FILE, br#"{"files":[]}"#)], "0", "answered about 0");
        says(&[(FINDINGS_FILE, findings.as_bytes())], "0", "without the answer that it is done");
        says(&[answer, (FINDINGS_FILE, findings.as_bytes())], "139", "crashed (exit status 139); the end of its log: the scanner's log");
        says(&[answer, (FINDINGS_FILE, findings.as_bytes())], "127", "has no program /koval/plugin");
        // The right answer, at last.
        b.says(18, &good);
        std::fs::copy(b.w.dir.join("1.tar"), b.w.dir.join("17.tar")).unwrap();
        b.builds();
    }
}

/// What it finds counts as what the server finds itself, and a scanner that
/// breaks down after the rebuild with SWARog does not leave the first build.
#[test]
fn findings_of_a_scanner_lead_to_the_rebuild() {
    let mut b = builds_of(&[AVX2, "", ""]);
    b.koval_toml("[swarog]\non_violation = \"warn\"\n");
    crate::swarog::test_images::serve(&b.w.dir.join("rootfs-c"), crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() });
    b.w.enabled("doctor", "0.1.0");
    // VM 1 builds, 2 scans, 3 builds again (it gives back `3.tar`), 4 scans.
    b.says(2, &b.honest(0));
    b.gives(4, &[(ANSWER_FILE, DONE.as_bytes())], "0");
    b.stops("returned no findings");
    assert_eq!(b.booted().len(), 4);
    // The same with an answer.
    std::fs::copy(b.w.dir.join("1.tar"), b.w.dir.join("5.tar")).unwrap();
    std::fs::copy(b.w.dir.join("2.tar"), b.w.dir.join("6.tar")).unwrap();
    std::fs::copy(b.w.dir.join("3.tar"), b.w.dir.join("7.tar")).unwrap();
    b.says(8, &b.honest(2));
    let r = b.record(&b.builds());
    assert!(r["swarog"]["applied"] == true && r["swarog"]["decision"].as_str().unwrap().contains("scan clean"), "{r}");
    assert_eq!(r["swarog"]["scan_without_swarog"][0]["outside"], 1, "{r}");
}

#[test]
fn a_required_scanner_cannot_be_missed() {
    let mut b = builds_of(&["", ""]);
    let text = b.policy(&[], true);
    assert!(text.contains("Afterwards a build fails when no scanner has read an executable file") && !text.contains("EVERY BUILD FAILS"), "{text}");
    b.policy(&[], false);
    // The policy takes only what is authorized, so the plugin comes first.
    let digest = b.w.enabled("doctor", "0.1.0");
    assert!(b.policy(&["doctor"], false).contains("A build fails when that scanner is switched off"));
    b.says(2, &b.honest(0));
    b.builds();
    acts::disable(&locked(&b.w.conn), &digest, ADMIN, NOW).unwrap();
    b.refuses("is switched off");
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    // A project cannot do without it.
    b.koval_toml("[swarog]\nenable = false\n");
    b.refuses("this project is built without a scan: [swarog] enable = false");
    // One that the policy does not name is not used there, and nobody is asked.
    b.policy(&[], false);
    let id = b.builds();
    assert!(b.plugins_of(&id).is_empty());
}

/// A script beside a program is named; under the strict policy the build fails.
#[test]
fn a_file_that_nobody_read_is_named_or_stops_the_build() {
    let mut b = builds();
    let program = std::fs::read(b.program(0)).unwrap();
    let files = [(ANSWER_FILE, DONE.as_bytes()), ("prog", &program[..]), ("run.sh", &b"#!/bin/sh\nexec ./prog\n"[..])];
    b.gives(1, &files, "0");
    b.w.enabled("doctor", "0.1.0");
    b.says(2, &b.honest(0));
    let r = b.record(&b.builds());
    assert_eq!((&r["swarog"]["unread"]["files"][0]["file"], &r["swarog"]["unread"]["files"][0]["kind"]), (&json!("run.sh"), &json!("script")), "{r}");
    assert!(r["swarog"]["warnings"].to_string().contains("run.sh (script)"), "{r}");
    // Another policy is another key: the old result does not answer.
    b.policy(&[], true);
    b.gives(3, &files, "0");
    b.says(4, &b.honest(0));
    b.stops("wants every file scanned that can be run or unpacked: 1 returned file(s)");
    // Also where the project switched the scan off.
    b.koval_toml("[swarog]\nenable = false\n");
    b.gives(5, &files, "0");
    b.stops("wants every file scanned");
    // Without a VM nothing is scanned at all.
    b.url = remote(&b.w.dir.join("rust"), &[("Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.1.0\"\n"), ("Cargo.lock", "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n"), ("src/main.rs", "fn main() {}\n")]).0;
    let d = b.run_as("standard", Config { mode: crate::sandbox::Mode::HostUnsafeDev, ..b.config.clone() });
    assert!(d.status == "failed" && d.error.contains("only builds in the Firecracker sandbox"), "{}", d.error);
}

/// The scanner answered for every file: what it could not read is then the
/// project's settings' matter, also when the policy names the scanner.
#[test]
fn a_library_without_code_or_that_cannot_be_read_is_an_answer() {
    let mut b = builds();
    // Else the library that cannot be read is left out of the result.
    b.koval_toml("[swarog]\nenable = \"scan\"\n");
    b.w.enabled("doctor", "0.1.0");
    let member = |data: &str| format!("!<arch>\n{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n{data}", "a.o/", 0, 0, 0, 100644, data.len()).into_bytes();
    // One member with nothing in it, and one that is text.
    let (empty, text) = (member(""), member("text"));
    let program = std::fs::read(b.program(0)).unwrap();
    let paths = [("lib/empty.a", b.w.dir.join("empty.a")), ("lib/text.a", b.w.dir.join("text.a")), ("prog", b.program(0))];
    std::fs::write(&paths[0].1, &empty).unwrap();
    std::fs::write(&paths[1].1, &text).unwrap();
    let findings = honest(&paths.each_ref().map(|(n, p)| (*n, p.as_path())));
    assert!(matches!(findings.files[..], [Seen::NoCode {}, Seen::Unreadable { .. }, Seen::Code { .. }]), "{findings:?}");
    let both = serde_json::to_value(findings).unwrap();
    b.policy(&["doctor"], false);
    b.gives(1, &[(ANSWER_FILE, DONE.as_bytes()), ("prog", &program), ("lib/empty.a", &empty), ("lib/text.a", &text)], "0");
    b.says(2, &both);
    let r = b.record(&b.builds());
    let unread = r["swarog"]["unread"]["files"].to_string();
    assert!(unread.contains("lib/text.a") && !unread.contains("lib/empty.a"), "{r}");
    // Every file: the empty one was read, the other was not.
    b.policy(&["doctor"], true);
    b.gives(3, &[(ANSWER_FILE, DONE.as_bytes()), ("prog", &program), ("lib/empty.a", &empty)], "0");
    let mut one = both.clone();
    one["files"].as_array_mut().unwrap().remove(1);
    b.says(4, &one);
    b.builds();
    b.koval_toml("[swarog]\nenable = \"scan\"\n");
    b.gives(5, &[(ANSWER_FILE, DONE.as_bytes()), ("prog", &program), ("lib/empty.a", &empty), ("lib/text.a", &text)], "0");
    b.says(6, &both);
    b.stops("wants every file scanned that can be run or unpacked: 1 returned file(s)");
}

/// Nothing to scan: no machine starts, and the record names no scanner.
#[test]
fn a_scanner_that_was_not_asked_is_not_named() {
    let b = builds();
    b.gives(1, &[(ANSWER_FILE, DONE.as_bytes()), ("run.sh", b"#!/bin/sh\n")], "0");
    b.w.enabled("doctor", "0.1.0");
    let r = b.record(&b.builds());
    assert_eq!(b.booted().len(), 1);
    assert!(r["swarog"].get("scanned_by").is_none() && r["isa_scan"]["status"] == "not_run", "{r}");
}

/// A block of the scanner stops the scan that runs.
#[test]
fn a_block_stops_the_scan_that_runs() {
    let b = builds();
    let digest = b.w.enabled("doctor", "0.1.0");
    std::fs::write(b.w.dir.join("slow2"), "").unwrap();
    let job = b.add("standard");
    let id = job.id.clone();
    let (conn, artifacts, config) = (b.w.conn.clone(), b.w.dir.join("artifacts"), b.config.clone());
    let build = std::thread::spawn(move || crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(config)).map_err(|e| e.to_string()));
    let started = std::time::Instant::now();
    while b.booted().len() < 2 {
        assert!(started.elapsed().as_secs() < 60 && !build.is_finished(), "{}", b.done(id.clone()).error);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let after = b.w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!(after.at_once, std::slice::from_ref(&id));
    acts::stop_jobs(&locked(&b.w.conn), &after.at_once).unwrap();
    build.join().unwrap().unwrap();
    let d = b.done(id);
    assert_eq!((d.status.as_str(), d.error.as_str()), ("cancelled", acts::BLOCKED));
    assert!(started.elapsed().as_secs() < 90, "it ran to its end");
    let left: Vec<_> = std::fs::read_dir(b.w.dir.join("jobs")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_scanner_that_does_not_fit_is_refused() {
    for (words, change) in [
        ("does not ask for findings.write", (|m| drop(m["permissions"].as_array_mut().unwrap().remove(2))) as fn(&mut Value)),
        ("does not read files of the type elf-x86", |m| m["scanner"]["file_types"] = json!(["pe"])),
        ("MiB of memory", |m| m["resources"]["min_memory_mib"] = json!(1 << 20)),
        ("hardware profiles of the versions 7", |m| m["hardware_profile_versions"] = json!(["7"])),
    ] {
        let b = builds();
        let (data, digest) = package_with("doctor", "0.1.0", &pairs()[0], change);
        b.w.put("doctor-0.1.0.kovalplugin", &data);
        assert_eq!(b.w.import("doctor-0.1.0.kovalplugin").unwrap(), digest);
        b.w.act(PLUGIN, &digest, consent()).unwrap();
        b.refuses(words);
    }
}

/// The real plugin in a real microVM finds what the server finds itself, in the
/// same result. KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_TEST_DOCTOR_PACKAGE and KOVAL_TEST_DOCTOR_PUBLISHER (`plugins/doctor/build.sh`);
/// KOVAL_TEST_DOCTOR_FILES=<folder>: also this result, with the time and no comparison less.
#[test]
fn a_real_scanner_finds_the_same_as_the_server() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") || std::env::var_os("KOVAL_TEST_DOCTOR_PACKAGE").is_none() {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 and KOVAL_TEST_DOCTOR_PACKAGE to run");
    }
    let mut b = builds();
    let digest = b.import_real("doctor", "KOVAL_TEST_DOCTOR").expect("the package");
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    b.config.kernel = from_env("KOVAL_FC_KERNEL");
    b.config.firecracker = from_env("KOVAL_FC_BIN");
    let result = b.w.dir.join("result");
    std::fs::create_dir_all(result.join("lib")).unwrap();
    for (name, main) in [("guarded", fixtures::GUARDED), ("unguarded", fixtures::UNGUARDED), ("wrong", fixtures::WRONG), ("ifunc", fixtures::IFUNC_WRONG), ("clean", "int main(void) { return 0; }")] {
        fixtures::compile(&result, name, main);
    }
    let run = |cmd: &str, args: &[&str]| assert!(Command::new(cmd).args(args).current_dir(&b.w.dir).status().unwrap().success(), "{cmd} {args:?}");
    std::fs::write(b.w.dir.join("a.c"), "#include <immintrin.h>\n__attribute__((target(\"avx2\"))) void f(int *a) { _mm256_storeu_si256((void *)a, _mm256_abs_epi32(_mm256_loadu_si256((void *)a))); }\n").unwrap();
    run("gcc", &["-O2", "-c", "a.c"]);
    run("ar", &["crs", "result/lib/liba.a", "a.o"]);
    run("ar", &["crsT", "result/lib/thin.a", "a.o"]);
    run("ar", &["crs", "result/lib/empty.a"]);
    run("gcc", &["-O2", "-shared", "-fPIC", "-o", "result/lib/liba.so", "a.c"]);
    // No header: they need the 32-bit C library.
    std::fs::write(b.w.dir.join("b.c"), "typedef int v8 __attribute__((vector_size(32)));\n__attribute__((target(\"avx2\"))) void f(v8 *a) { *a += *a; }\n").unwrap();
    run("gcc", &["-O2", "-m32", "-c", "-o", "result/lib/a32.o", "b.c"]);
    std::fs::write(result.join("run.sh"), "#!/bin/sh\n").unwrap();
    let conn = b.w.conn.clone();
    let compare = |dir: &Path| {
        let job = b.add("standard");
        let mut scanner = crate::plugins::build::scanning(&conn, Some(&b.w.store), b.config.mem_mib, Ok(true)).unwrap().by.unwrap();
        scanner.start(&conn, &job.id).unwrap();
        let start = std::time::Instant::now();
        let theirs = crate::plugins::scan::read(&b.config, &scanner, &job.id, dir, &fixtures::ivy());
        let took = start.elapsed();
        let (scans, unread) = match crate::swarog::scan_outputs(dir, &fixtures::ivy()) {
            Ok(s) => s,
            // The server names the file by its path on the host.
            Err(ours) => {
                let theirs = theirs.unwrap_err();
                assert_eq!((theirs.broken, String::from(theirs.message)), (false, ours.message.replace(&format!("{}/", dir.display()), "")));
                return;
            }
        };
        let own = start.elapsed() - took;
        let judged = crate::isaguard::judge(&scans, dir, &fixtures::ivy(), &crate::isaguard::default_prover);
        let theirs = theirs.unwrap();
        eprintln!("SCAN {} files, {} outside: in the VM {took:?}, here {own:?} and the proofs {:?}", scans.len(), scans.iter().map(|s| s.outside).sum::<u64>(), start.elapsed() - took - own);
        assert_eq!((&theirs.scans, &theirs.unread), (&scans, &unread));
        assert_eq!((&theirs.judged.remaining, &theirs.judged.guarded, &theirs.judged.unproven, &theirs.judged.warnings), (&judged.remaining, &judged.guarded, &judged.unproven, &judged.warnings));
        assert!(!judged.guarded.is_empty() && !judged.unproven.is_empty() || scans.iter().all(|s| s.outside == 0), "the files try both");
    };
    compare(&result);
    if let Some(files) = std::env::var_os("KOVAL_TEST_DOCTOR_FILES") {
        compare(Path::new(&files));
    }
    // A program that cannot be read is refused by both, in the same words.
    let whole = std::fs::read(result.join("clean")).unwrap();
    std::fs::write(result.join("cut"), &whole[..whole.len() / 2]).unwrap();
    compare(&result);
    // From end to end, when there is a C image: one VM builds, another scans.
    let Some(image) = std::env::var_os("KOVAL_FC_ROOTFS_C") else { return eprintln!("no whole job: set KOVAL_FC_ROOTFS_C") };
    b.config.rootfs_c = Some(image.into());
    let source = std::fs::read_to_string(b.w.dir.join("a.c")).unwrap() + "int main(void) { int a[8] = {-1}; __builtin_cpu_init(); if (__builtin_cpu_supports(\"avx2\")) f(a); else a[0] = 1; return a[0] != 1; }\n";
    b.url = remote(&b.w.dir.join("whole"), &[("Makefile", "all: prog run.sh\nprog: prog.c\n\t$(CC) -O2 -o prog prog.c\nrun.sh:\n\tprintf '#!/bin/sh\\n' > run.sh; chmod +x run.sh\ninstall: all\n\tmkdir -p $(DESTDIR)$(PREFIX)/bin && cp prog run.sh $(DESTDIR)$(PREFIX)/bin/\n"), ("prog.c", &source)]).0;
    let start = std::time::Instant::now();
    let id = b.builds();
    eprintln!("WHOLE JOB {:?}", start.elapsed());
    let r = b.record(&id);
    assert_eq!(r["swarog"]["scanned_by"]["digest"], json!(digest), "{r}");
    assert!(r["swarog"]["guarded"][0]["instructions"].as_u64().unwrap() > 0 && r["swarog"]["warnings"].to_string().contains("run.sh (script)"), "{r}");
    assert!(Command::new(b.unpacked(&id, "prog")).status().unwrap().success());
}
