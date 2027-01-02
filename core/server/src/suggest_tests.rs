//! Small made-up projects; no name here is a real one.

use super::*;

fn tree(files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("koval_suggest_{}", uuid::Uuid::new_v4()));
    for (path, text) in files {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    root
}

/// Features of an Ivy Bridge CPU, as `/proc/cpuinfo` spells them.
const IVY: &str = "sse sse2 pni pclmulqdq ssse3 sse4_1 sse4_2 popcnt aes avx f16c rdrand fsgsbase";
/// The same without AVX: a Westmere.
const WESTMERE: &str = "sse sse2 pni pclmulqdq ssse3 sse4_1 sse4_2 popcnt aes";

fn job(flags: &str) -> Job {
    let flags: Vec<String> = flags.split(' ').map(str::to_string).collect();
    Job {
        id: "j".into(),
        token_id: 1,
        project: "https://example.invalid/made-up".into(),
        git_ref: "HEAD".into(),
        hardware: serde_json::from_value(serde_json::json!({
            "cpu": {"flags": flags, "cache_topology": "L1:32KB", "core_count": 4},
            "memory": {"total_bytes": 8589934592u64, "available_bytes": 4294967296u64, "bandwidth_mbs": 1.0},
            "storage": {"io_uring": true, "o_direct": true, "read_speed_mbs": 1.0, "write_speed_mbs": 1.0},
            "gpu": {"devices": []}
        }))
        .unwrap(),
        binary: None,
        package: None,
        target: None,
        job_type: "standard".into(),
        pgo_source_job_id: None,
        cmake_args: None,
        options: Default::default(),
    }
}

fn set(flags: &str) -> BTreeSet<String> {
    flags.split(' ').map(norm).collect()
}

fn ask(root: &Path, job: &Job, needs: &[&str], error: &str, log: &str) -> Option<Suggestions> {
    let note = Note { needs: needs.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    work_out(&Facts { job, root, note, failed: Some((error, log)), builder: set(IVY), limits: &LIMITS })
}

fn values(s: &Option<Suggestions>) -> Vec<String> {
    s.iter().flat_map(|s| &s.items).map(|i| format!("{} {}", i.field, i.value)).collect()
}

const REFUSED: &str = "KV-B0002: the binaries contain instructions the target CPU cannot execute";

#[test]
fn a_project_below_the_root_gets_its_directory() {
    let root = tree(&[
        ("source/CMakeLists.txt", "cmake_minimum_required(VERSION 3.5)\nproject (vidpack)\n"),
        ("source/common/CMakeLists.txt", "add_library(x OBJECT a.c)\n"),
        ("doc/CMakeLists.txt", "project(manual)\n"),
        ("build/make.sh", "cmake ../source\n"),
    ]);
    let s = ask(&root, &job(IVY), &[], "No supported project found in project repository root", "");
    assert_eq!(values(&s), ["source_dir source"]);
    let s = s.unwrap();
    assert_eq!((s.items[0].file.as_deref(), s.items[0].line, s.proven), (Some("source/CMakeLists.txt"), Some(2), false));
    assert_eq!(s.request.options.source_dir.as_deref(), Some("source"));
    // Two directories of one rank: no guess.
    let two = tree(&[("left/CMakeLists.txt", "project(a)\n"), ("right/CMakeLists.txt", "project(b)\n")]);
    assert!(ask(&two, &job(IVY), &[], "No supported project found", "").is_none());
}

#[test]
fn cmake_switches_for_features_the_cpu_lacks_are_turned_off() {
    let root = tree(&[(
        "CMakeLists.txt",
        "project(tensorlet)\n\
         option(TL_RUNTIME_CPU \"runtime dispatch cpu routines\" ON)\n\
         option(TL_AVX \"avx\" ON)\n\
         cmake_dependent_option(TL_AVX2 \"avx2\" ON \"TL_AVX\" OFF)\n\
         option(TL_AVX512VNNI \"vnni\" ON)\n\
         tl_option(TL_XOP \"xop\" ON)\n\
         option(TL_F16C \"f16c\" ON)\n\
         option(TL_FMA \"off already\" OFF)\n\
         option(TL_DYNAMIC_LINK \"not about processors\" ON)\n\
         option(TL_SHARED_TESTS \"not a feature, though it starts like sha\" ON)\n",
    )]);
    let s = ask(&root, &job(IVY), &["avx2"], REFUSED, "");
    assert_eq!(values(&s), ["cmake_args -DTL_RUNTIME_CPU=OFF", "cmake_args -DTL_AVX2=OFF", "cmake_args -DTL_AVX512VNNI=OFF", "cmake_args -DTL_XOP=OFF"]);
    // Nothing was refused: nothing to switch off.
    assert!(ask(&root, &job(IVY), &[], "C/C++ build failed", "").is_none());
    // What the request already gives is left as the person set it.
    let mut given = job(IVY);
    given.cmake_args = Some(vec!["-DTL_AVX2=ON".into()]);
    let s = ask(&root, &given, &["avx2"], REFUSED, "").unwrap();
    assert!(!s.items.iter().any(|i| i.value.contains("TL_AVX2=")) && s.request.cmake_args[0] == "-DTL_AVX2=ON");
}

#[test]
fn a_macro_switch_is_passed_through_a_variable_the_makefile_leaves_open() {
    let files = [
        ("Makefile", "include lib/flags.mk\ncheck: PLUSFLAGS += -g\nall:\n\t$(MAKE) x PLUSFLAGS=\"-g\"\n"),
        ("lib/flags.mk", "CPPFLAGS += -DNS=1\nCFLAGS   += $(DEBUGFLAGS) $(PLUSFLAGS)\nDEBUGFLAGS ?= -Wall\n"),
        ("lib/port.h", "#ifndef DYNAMIC_BMI2\n#  define DYNAMIC_BMI2 1\n#endif\n#ifndef STATIC_BMI2\n#endif\n#ifndef DYNAMIC_AVX\n#endif\n#if STATIC_BMI2\n#endif\n"),
        ("lib/a.c", "#if DYNAMIC_BMI2\n#endif\n#if DYNAMIC_AVX\n#endif\n"),
    ];
    let s = ask(&tree(&files), &job(IVY), &["bmi2", "lzcnt"], REFUSED, "");
    assert_eq!(values(&s), ["make_args PLUSFLAGS=-DDYNAMIC_BMI2=0"]);
    assert_eq!(s.unwrap().items[0].file.as_deref(), Some("lib/port.h"));
    // A Makefile that sets CPPFLAGS and leaves nothing open: a value on the
    // command line would replace its own, so there is no suggestion.
    let closed = tree(&[("Makefile", "CPPFLAGS += -DNS=1\n"), files[2], files[3]]);
    assert!(ask(&closed, &job(IVY), &["bmi2"], REFUSED, "").is_none());
}

#[test]
fn configure_that_wants_a_configuration_gets_the_best_one_for_the_cpu() {
    let root = tree(&[("configure", "#!/bin/sh\n"), ("registry", "sandybridge: sandybridge\n")]);
    let log = "configure: *** No configuration given! ***\nconfigure: Please re-run 'configure' and specify one\n\
               configure:   haswell (haswell)\nconfigure:   sandybridge (sandybridge)\nconfigure:   penryn (penryn)\nconfigure:   zen (zen)\n";
    let s = ask(&root, &job(IVY), &[], "C/C++ build failed", log);
    assert_eq!(values(&s), ["configure_args sandybridge"]);
    assert!(ask(&root, &job(IVY), &[], "C/C++ build failed", "error: haswell sandybridge penryn").is_none());
}

const CHOOSES: &str = "project(blas)\nif(DEFINED TARGET)\nendif()\n\
    if (${TARGET} STREQUAL \"HASWELL\" OR ${TARGET} STREQUAL \"SANDYBRIDGE\" OR ${TARGET} STREQUAL \"NEHALEM\")\n\
    elseif (\"${TCORE}\" STREQUAL \"CORE2\" OR \"${TCORE}\" STREQUAL \"PENRYN\" OR \"${TCORE}\" STREQUAL \"ZEN\")\nendif()\n";

#[test]
fn a_processor_chosen_by_the_build_machine_is_not_passed_over_in_silence() {
    let root = tree(&[("CMakeLists.txt", CHOOSES)]);
    // Built on an Ivy Bridge for a Westmere: said also when the build succeeds.
    let done = finished(Some("{\"schema\":1,\"swarog\":{\"warnings\":[]}}".into()), &job(WESTMERE), &root, Note::default(), set(IVY)).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&done).unwrap();
    assert_eq!(doc["suggestions"]["request"]["cmake_args"], serde_json::json!(["-DTARGET=NEHALEM"]), "{doc}");
    assert_eq!(doc["swarog"]["warnings"].as_array().unwrap().len(), 1);
    // Only names the build files compare with: a list in another file is not read.
    let few = tree(&[("CMakeLists.txt", &CHOOSES.replace("NEHALEM", "PENRYN")), ("Targets.txt", "PENRYN\nNEHALEM\nHASWELL\n")]);
    assert_eq!(values(&ask(&few, &job(WESTMERE), &["avx"], REFUSED, "")), ["cmake_args -DTARGET=PENRYN"]);
    // The same kind of CPU: the metadata stays as it was.
    let same = finished(Some("{}".into()), &job(IVY), &root, Note::default(), set(IVY));
    assert_eq!(same.as_deref(), Some("{}"));
}

#[test]
fn a_wrong_processor_in_the_request_is_replaced() {
    let root = tree(&[("CMakeLists.txt", CHOOSES)]);
    let mut wrong = job(IVY);
    wrong.cmake_args = Some(vec!["-DTARGET=HASWELL".into(), "-DKEEP=1".into()]);
    let s = ask(&root, &wrong, &["avx2"], REFUSED, "").unwrap();
    assert_eq!(s.request.cmake_args, ["-DKEEP=1", "-DTARGET=SANDYBRIDGE"]);
    assert_eq!(s.items[0].reason, "wrong_cpu");
    // One that the target can run is the person's choice.
    wrong.cmake_args = Some(vec!["-DTARGET=NEHALEM".into()]);
    assert!(ask(&root, &wrong, &["avx2"], REFUSED, "").is_none());

    // A word of ./configure is replaced only by a name that ./configure printed.
    let root = tree(&[("configure", "#!/bin/sh\n"), ("registry", "haswell: haswell\nsandybridge: sandybridge\npenryn: penryn\n")]);
    let mut worded = job(IVY);
    worded.options.configure_args = vec!["--enable-x".into(), "haswell".into()];
    let asks = "configure: no configuration of that name; specify one of: sandybridge penryn zen";
    let s = ask(&root, &worded, &[], "C/C++ build failed", asks).unwrap();
    assert_eq!((s.request.options.configure_args, s.items[0].reason.as_str()), (vec!["--enable-x".to_string(), "sandybridge".into()], "wrong_cpu"));
    assert!(ask(&root, &worded, &["avx2"], REFUSED, "").is_none());
}

/// KOVAL Guard refused it: nothing was built, and no option changes that.
#[test]
fn a_refusal_of_guard_gets_no_build_options() {
    let root = tree(&[("CMakeLists.txt", CHOOSES)]);
    let mut wrong = job(IVY);
    wrong.cmake_args = Some(vec!["-DTARGET=HASWELL".into()]);
    let ask = |error: &str| after_failure(&wrong, &root, &root.join("meta"), &root, error);
    assert!(ask(REFUSED).is_some(), "this project gets advice at another failure");
    for error in ["KV-G0001: refused by KOVAL Guard (policy deny): x", "KV-G0002: KOVAL Guard could not check the program"] {
        assert!(ask(error).is_none(), "{error}");
    }
}

/// Nothing can be suggested, but the person still hears about it.
#[test]
fn a_foreign_processor_is_said_when_there_is_nothing_to_suggest() {
    let said = |root: &Path, job: &Job| {
        let done = finished(Some("{}".into()), job, root, Note::default(), set(IVY)).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&done).unwrap();
        assert!(doc.get("suggestions").is_none(), "{doc}");
        doc["notes"] == serde_json::json!([{"kind": "cpu_of_build_machine"}])
    };
    // The target runs none of the names the project knows.
    assert!(said(&tree(&[("CMakeLists.txt", CHOOSES)]), &job("sse sse2")));
    // The wrong name is in koval.toml, which a request cannot change.
    let filed = |toml: &str| tree(&[("CMakeLists.txt", CHOOSES), ("koval.toml", toml)]);
    assert!(said(&filed("[c]\ncmake_args = [\"-DTARGET=HASWELL\"]\n"), &job(IVY)));
    // A word of ./configure; `auto` asks the build machine.
    let configure = tree(&[("configure", "#!/bin/sh\n")]);
    let word = |flags: &str, word: &str| {
        let mut j = job(flags);
        j.options.configure_args = vec![word.into()];
        said(&configure, &j)
    };
    assert!(word(IVY, "haswell") && word(WESTMERE, "auto"));
    let quiet = |flags: &str, word: &str| {
        let mut j = job(flags);
        j.options.configure_args = vec![word.into()];
        finished(Some("{}".into()), &j, &configure, Note::default(), set(IVY)).as_deref() == Some("{}")
    };
    assert!(quiet(IVY, "auto") && quiet(IVY, "penryn") && quiet(WESTMERE, "shared"));
    // One that fits is not worth a word.
    assert!(!said(&filed("[c]\ncmake_args = [\"-DTARGET=NEHALEM\"]\n"), &job(IVY)));
}

#[test]
fn a_cached_build_repeats_the_request_of_the_job_that_asks() {
    let mut other = job(IVY);
    other.git_ref = "v2".into();
    let doc = for_job(Some(r#"{"suggestions":{"project":"https://first.invalid/x","git_ref":"v1","items":[]}}"#.into()), &other).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&doc).unwrap();
    assert_eq!((doc["suggestions"]["project"].as_str(), doc["suggestions"]["git_ref"].as_str()), (Some("https://example.invalid/made-up"), Some("v2")));
    assert_eq!(for_job(Some("{ }".into()), &other).as_deref(), Some("{ }"));
}

#[test]
fn the_first_scan_leaves_bounded_evidence_and_a_text_before_the_rebuild() {
    let root = tree(&[("CMakeLists.txt", "project(x)\noption(\n  X_AVX2\n  \"avx2 code\"\n  ON)\n")]);
    let meta = tree(&[("keep", "")]);
    let v = |f: String| crate::swarog::Violation {
        address: "0x1".into(), instruction: "vpaddd".into(), needs: vec!["avx2".into()], function: Some(f), guard: None, reason: None, origin: Default::default(), count: 1,
    };
    let scan = ScanResult {
        file: "lib/x\u{1b}[2J.a".into(), outside: 100, by_needs: [("avx2+fma".to_string(), 100)].into(),
        violations: (0..100).map(|i| v(format!("f{i}{}", "y".repeat(4000)))).collect(), ..Default::default()
    };
    note_scan(&meta, &[scan]);
    let note = read_note(&meta);
    assert_eq!(note.needs, ["avx2", "fma"].map(String::from).into());
    assert_eq!(note.refused.len(), MAX_REFUSED);
    assert!(note.refused.iter().all(|r| r.function.len() <= 200 && !r.file.contains('\u{1b}')));
    let lines = before_rebuild(&job(IVY), &root, &meta);
    assert!(lines[0].contains("not proven") && lines[1] == "  cmake_args -DX_AVX2=OFF", "{lines:?}");
}

#[test]
fn a_program_without_its_library_is_warned_about_and_built_in() {
    let root = tree(&[
        ("CMakeLists.txt", "project (vidpack)\noption(ENABLE_SHARED \"Build shared library\" ON)\nadd_library(vidpack-shared SHARED a.c)\nset_target_properties(vidpack-shared PROPERTIES OUTPUT_NAME vidpack)\n"),
    ]);
    let dynamic = vec![("vidpack".to_string(), None, vec!["libc.so.6".to_string(), "libvidpack.so.9".to_string()])];
    let missing = missing_libraries(&dynamic);
    assert_eq!(missing, [("vidpack".to_string(), "libvidpack.so.9".to_string())]);
    let done = finished(None, &job(IVY), &root, Note { missing, ..Default::default() }, set(IVY)).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&done).unwrap();
    assert!(doc["warnings"][0].as_str().unwrap().contains("libvidpack.so.9"), "{doc}");
    assert_eq!(doc["suggestions"]["request"]["cmake_args"], serde_json::json!(["-DENABLE_SHARED=OFF"]));
    // A library the result holds under its own name is not missing.
    let whole = vec![dynamic[0].clone(), ("lib/libvidpack.so.9.1".to_string(), Some("libvidpack.so.9".to_string()), vec![])];
    assert!(missing_libraries(&whole).is_empty());
}

/// Every program of a system with the C library has its parts too: libmvec
/// (vector mathematics, which gcc links in by itself) and libanl.
#[test]
fn the_parts_of_the_c_library_are_not_missing() {
    let needs = |l: &[&str]| [("prog".to_string(), None, l.iter().map(|x| x.to_string()).collect())];
    assert_eq!(missing_libraries(&needs(&["libc.so.6", "libm.so.6", "libmvec.so.1", "libanl.so.1", "ld-linux-x86-64.so.2"])), []);
    assert_eq!(missing_libraries(&needs(&["libmvector.so.1"])), [("prog".to_string(), "libmvector.so.1".to_string())]);
}

#[test]
fn a_hostile_project_gets_no_more_than_names_that_pass_a_request() {
    let long = "A".repeat(5000);
    let mut lists = format!("project(evil)\noption($(reboot)_AVX2 \"x\" ON)\noption(\"X_AVX2;rm -rf /\" \"x\" ON)\noption({long}_AVX2 \"x\" ON)\noption(CMAKE_AVX2 \"x\" ON)\noption(OK_AVX2 \"x\" ON)\n");
    for i in 0..5000 {
        lists.push_str(&format!("option(N{i}_AVX2 \"x\" ON)\n"));
    }
    let root = tree(&[("CMakeLists.txt", &lists), ("sub\u{202e}dir/CMakeLists.txt", "option(Z_AVX2 \"x\" ON)\n")]);
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", root.join("link")).unwrap();
    let s = ask(&root, &job(IVY), &["avx2"], REFUSED, "").unwrap();
    assert_eq!(s.items.len(), MAX_ITEMS);
    assert!(s.items.iter().all(|i| i.value.len() < 80 && i.value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=".contains(&b))), "{:?}", s.items);
    assert!(s.items.iter().all(|i| !i.value.contains("CMAKE_") && !i.file.as_deref().unwrap_or("").contains('\u{202e}')));
    assert!(s.request.options.swarog.is_none() && crate::options::validate(&s.request.options, None).is_ok());
    // Many names of macros cost one pass, not one each.
    let names: String = (0..60_000).map(|i| format!("#ifndef USE_AVX2_{i}\n#endif\n#if USE_AVX2_{i}\n#endif\n")).collect();
    let many = tree(&[("Makefile", "CFLAGS += $(MOREFLAGS)\n"), ("a.h", &names[..1_000_000]), ("b.h", &names[1_000_000..2_000_000])]);
    let start = std::time::Instant::now();
    assert_eq!(values(&ask(&many, &job(IVY), &["avx2"], REFUSED, "")).len(), 1);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    // A limit that was reached is said.
    let small = Limits { entries: 1, ..LIMITS };
    let (_, cut) = read_tree(&root, &small);
    assert!(cut);
    let (files, cut) = read_tree(&tree(&[("huge.h", &"x".repeat(2 << 20))]), &LIMITS);
    assert!(cut && files.is_empty());
}

#[test]
fn a_switch_that_says_no_is_turned_on_and_never_off() {
    let root = tree(&[(
        "CMakeLists.txt",
        "project(quiet)\noption(QT_NO_AVX2 \"leave avx2 out\" ON)\noption(QT_DISABLE_AVX512F \"leave it out\" OFF)\n\
         option(QT_WITHOUT_FMA \"leave it out\")\noption(QT_AVX \"the CPU has it\" ON)\noption(QT_BMI2 \"found\" ${FOUND_BMI2})\n",
    )]);
    let s = ask(&root, &job(IVY), &["avx2"], REFUSED, "");
    assert_eq!(values(&s), ["cmake_args -DQT_DISABLE_AVX512F=ON", "cmake_args -DQT_WITHOUT_FMA=ON", "cmake_args -DQT_BMI2=OFF"]);
}

#[test]
fn a_cache_variable_is_a_switch_too() {
    let root = tree(&[(
        "CMakeLists.txt",
        "project(cached)\nset(CV_AVX2 ON CACHE BOOL \"avx2 code\")\nset(CV_FMA OFF CACHE BOOL \"off already\")\n\
         set(CV_BMI2 ON)\nset(CV_XOP \"flags\" CACHE STRING \"no switch\")\nset(CV_NO_AVX512F FALSE CACHE BOOL \"\")\n",
    )]);
    let s = ask(&root, &job(IVY), &["avx2"], REFUSED, "");
    assert_eq!(values(&s), ["cmake_args -DCV_AVX2=OFF", "cmake_args -DCV_NO_AVX512F=ON"]);
}

#[test]
fn switches_of_configure_are_read_from_its_text() {
    let help = "#!/bin/sh\ncat <<EOF\n  --disable-avx2          leave out AVX2 code\n  --enable-avx512f        AVX-512 (default: no)\n\
                  --enable-bmi2           (default: auto)\n  --disable-avx           the CPU has it\n  --disable-shared\nEOF\n";
    let autoconf = format!("{help}case $1 in\n  -disable-* | --disable-*) ;;\nesac\n");
    let root = tree(&[("configure", &autoconf)]);
    // One that is on by its help; one that is only named when the scan missed it.
    let s = ask(&root, &job(IVY), &["avx2", "bmi2"], REFUSED, "");
    assert_eq!(values(&s), ["configure_args --disable-avx2", "configure_args --disable-bmi2"]);
    assert_eq!((s.as_ref().unwrap().items[0].file.as_deref(), s.as_ref().unwrap().items[0].line), (Some("configure"), Some(3)));
    // A script that is not autoconf's need not know the opposite of a name.
    let s = ask(&tree(&[("configure", help)]), &job(IVY), &["avx2", "bmi2"], REFUSED, "");
    assert_eq!(values(&s), ["configure_args --disable-avx2"]);
    // What the person gave stays, in either spelling; a word in koval.toml is no reason to be silent.
    let mut given = job(IVY);
    given.options.configure_args = vec!["--enable-avx2=yes".into()];
    assert_eq!(values(&ask(&root, &given, &["avx2", "bmi2"], REFUSED, "")), ["configure_args --disable-bmi2"]);
    let filed = tree(&[("configure", &autoconf), ("koval.toml", "[c]\nconfigure_args = [\"plain\"]\n")]);
    assert_eq!(values(&ask(&filed, &job(IVY), &["avx2"], REFUSED, "")), ["configure_args --disable-avx2"]);
}

#[test]
fn a_make_variable_gets_the_value_its_test_wants() {
    let of = |text: &str| values(&ask(&tree(&[("Makefile", text)]), &job(IVY), &["avx2"], REFUSED, ""));
    assert_eq!(of("USE_AVX2 ?= 1\nifeq ($(USE_AVX2),1)\nendif\n"), ["make_args USE_AVX2=0"]);
    assert_eq!(of("USE_AVX2 = yes\nifeq ($(USE_AVX2), yes)\nendif\n"), ["make_args USE_AVX2=no"]);
    assert_eq!(of("AVX2 := $(shell grep -c avx2 /proc/cpuinfo)\nifneq ($(AVX2),0)\nendif\n"), ["make_args AVX2=0"]);
    assert_eq!(of("HAVE_AVX2 = 1\nifdef HAVE_AVX2\nendif\n"), ["make_args HAVE_AVX2="]);
    assert_eq!(of("ifndef NO_AVX2\nCFLAGS += -mavx2\nendif\n"), ["make_args NO_AVX2=1"]);
    // Off already, no test, or two tests that want different values: silence.
    for unclear in [
        "USE_AVX2 ?= 0\nifeq ($(USE_AVX2),1)\nendif\n",
        "USE_AVX2 ?= 1\n",
        "USE_AVX2 ?= 1\nifeq ($(USE_AVX2),1)\nendif\nifdef USE_AVX2\nendif\n",
        "USE_AVX2 ?= 1\nifeq ($(USE_AVX2),$(OTHER))\nendif\n",
        "NO_AVX2 = 1\nifndef NO_AVX2\nendif\n",
    ] {
        assert_eq!(of(unclear), [""; 0], "{unclear}");
    }
}

#[test]
fn advice_and_translations_are_not_signed() {
    let doc = for_signing(r#"{"schema":1,"notes":[{"kind":"cpu_of_build_machine"}],"suggestions":{"proven":false},"texts":[{"en":"a","pl":"b"}]}"#).unwrap();
    assert_eq!(doc, serde_json::json!({"schema": 1, "notes": [{"kind": "cpu_of_build_machine"}]}));
}

#[test]
fn a_list_that_was_cut_is_said_to_be_incomplete() {
    let many: String = (0..MAX_ITEMS + 1).map(|i| format!("option(N{i}_AVX2 \"x\" ON)\n")).collect();
    let s = ask(&tree(&[("CMakeLists.txt", &format!("project(m)\n{many}"))]), &job(IVY), &["avx2"], REFUSED, "").unwrap();
    assert!(s.items.len() == MAX_ITEMS && s.incomplete);
}

#[test]
fn what_a_finished_build_lacks_is_said_as_data_too() {
    let root = tree(&[("CMakeLists.txt", CHOOSES)]);
    let note = Note { missing: vec![("prog".into(), "libx.so.1".into())], ..Default::default() };
    let done = finished(Some("{\"schema\":1,\"swarog\":{\"warnings\":[]}}".into()), &job(WESTMERE), &root, note, set(IVY)).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&done).unwrap();
    assert_eq!(doc["notes"], serde_json::json!([{"kind": "library_not_returned", "file": "prog", "library": "libx.so.1"}, {"kind": "cpu_of_build_machine"}]), "{doc}");
    // The same in English, marked, so that a client can say it itself.
    let warnings = doc["swarog"]["warnings"].as_array().unwrap();
    assert!(warnings.len() == 2 && warnings.iter().all(|w| w.as_str().unwrap().starts_with("Result note: ")), "{doc}");
}

#[test]
fn a_reached_limit_ends_the_whole_walk() {
    let files: Vec<(String, &str)> = (0..20).map(|i| (format!("d{i:02}/Makefile"), "all:\n")).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let root = tree(&files);
    // Twenty directories and five of their files.
    let w = walk(&root, &Limits { entries: 25, ..LIMITS }, Instant::now(), is_code);
    assert_eq!((w.cut, w.found.len()), (true, 5));
    assert!(w.opened <= 7, "{} directories opened", w.opened);
    let w = walk(&root, &LIMITS, Instant::now(), is_code);
    assert_eq!((w.cut, w.found.len(), w.opened), (false, 20, 21));
}

#[test]
fn processors_and_features_are_told_apart() {
    assert_eq!(feature_of("GGX_AVX512_VNNI").as_deref(), Some("avx512vnni"));
    assert_eq!(feature_of("USE_SSE4_1").as_deref(), Some("sse41"));
    assert_eq!(feature_of("BUILD_SHARED_LIBS"), None);
    let names: Vec<String> = ["HASWELL", "SANDYBRIDGE", "NEHALEM", "ZEN", "BULLDOZER"].map(String::from).into();
    assert_eq!(best_cpu(names.iter(), &set(IVY)).map(String::as_str), Some("SANDYBRIDGE"));
    assert_eq!(best_cpu(names.iter(), &set(WESTMERE)).map(String::as_str), Some("NEHALEM"));
}

const OPTIONS: &str = "# option('not_avx2', type : 'boolean')\n\
    option('enable_asm', type : 'boolean', value : true,\n  description : 'Assembly (x86), if there is # any')\n\
    option('asm_tests', type : 'boolean', value : true)\n\
    option('tool', type : 'combo', choices : ['avx2', 'none'], value : 'avx2')\n";

fn with(mut files: Vec<(&'static str, &str)>, more: &[(&'static str, &'static str)]) -> std::path::PathBuf {
    files.extend(more.iter().copied());
    tree(&files)
}

#[test]
fn options_of_meson_for_features_the_cpu_lacks_are_turned_off() {
    let options = "option('avx2', type : 'feature', description : 'Say \\'avx2\\', or )')\n\
        option(\n  'with-avx512',\n  value : 'auto', type : 'feature')\n\
        option('use_fma', type: 'boolean')\n\
        option('disable_xop', type : 'boolean', value : false)\n\
        option('no_bmi2', type : 'boolean')\n\
        option('cpu_dispatch', type : 'boolean', value : true)\n\
        option('avx', type : 'feature')\n\
        option('avx512_bf16', type : 'feature', value : 'disabled')\n\
        option('avx_vnni', type : 'boolean', value : true, deprecated : true)\n\
        option('avx512_vnni', type : 'feature', deprecated : {'true' : 'enabled', 'false' : 'disabled'})\n\
        option('avx512_fp16', type : 'boolean', deprecated : ['true'])\n\
        option('avx512_ifma', type : 'boolean', deprecated : 'avx2')\n\
        option('fma4_level', type : 'integer', value : 3)\n\
        option('simd_kind', type : 'combo', choices : ['avx2'], value : 'avx2')\n\
        option('x;avx2', type : 'boolean')\n";
    // A configure script and a Makefile beside it are not what is built.
    let more = [("meson.build", "project('made-up', 'c')\n"), ("configure", "#!/bin/sh\n# --disable-avx2\n"), ("Makefile", "ifdef USE_AVX2\nendif\nUSE_AVX2 = 1\n")];
    let wanted = ["-Davx2=disabled", "-Dwith-avx512=disabled", "-Duse_fma=false", "-Ddisable_xop=true", "-Davx512_vnni=disabled", "-Davx512_fp16=false"].map(|v| format!("meson_args {v}"));
    for name in ["meson.options", "meson_options.txt"] {
        let s = ask(&with(vec![(name, options)], &more), &job(IVY), &["avx2"], REFUSED, "");
        assert_eq!(values(&s), [&["meson_args -Dcpu_dispatch=false".to_string()][..], &wanted].concat(), "{name}");
        let s = s.unwrap();
        assert_eq!((s.items[2].file.as_deref(), s.items[2].line), (Some(name), Some(3)));
        assert_eq!(s.tables["c"]["meson_args"].as_array().unwrap().len(), 7, "{}", s.tables);
    }
    let root = with(vec![("meson.options", options)], &more);
    // Nothing was refused; and what the person gave stays.
    assert!(ask(&root, &job(IVY), &[], "C/C++ build failed", "").is_none());
    let mut given = job(IVY);
    given.options.meson_args = vec!["-Davx2=enabled".into()];
    let s = ask(&root, &given, &["avx2"], REFUSED, "").unwrap();
    assert!(s.request.options.meson_args[0] == "-Davx2=enabled" && !s.items.iter().any(|i| i.value.starts_with("-Davx2=")));
    // Options of a part of the project are not those of the project, and
    // without meson.build nothing is built with Meson.
    assert!(ask(&with(vec![("sub/meson.options", options)], &more), &job(IVY), &["avx2"], REFUSED, "").is_none());
    assert!(!values(&ask(&tree(&[("meson.options", options), ("Makefile", "all:\n")]), &job(IVY), &["avx2"], REFUSED, "")).iter().any(|v| v.contains("meson")));
    // Cut in the middle, or no text of Meson at all.
    for cut in (0..options.len()).step_by(7) {
        meson_switches(&[Source { path: "meson.options".into(), depth: 0, text: options[..cut].into() }]);
    }
}

/// Refused functions, as the scan names them.
fn refused(root: &Path, functions: &[&str], left_in_assembly: bool) -> Option<Suggestions> {
    let refused = functions.iter().map(|f| Refused { file: "lib/x.so".into(), function: f.to_string(), needs: "avx2".into() }).collect();
    let note = Note { needs: set("avx2"), refused, left_in_assembly, ..Default::default() };
    work_out(&Facts { job: &job(IVY), root, note, failed: Some((REFUSED, "")), builder: set(IVY), limits: &LIMITS })
}

#[test]
fn the_switch_for_the_assembly_is_named_when_the_refused_code_is_assembly() {
    let build = ("meson.build", "project('made-up', 'c')\n");
    let nasm = ("src/x86/filter.asm", "%macro LOW 2\ncglobal low_%1_%2_rows, 4, 7\n%endmacro\ncglobal blend_16x16, 5, 7\nglobal plain_sum\nplain_sum:\n.loop:\n");
    let c = ("src/filter.c", "void blend_other_avx2(void) { }\n");
    let root = with(vec![("meson_options.txt", OPTIONS)], &[build, nasm, c]);
    for f in ["blend_16x16", "mu_blend_16x16_avx2", "mu_low_8x8_h_rows_avx512icl", "plain_sum"] {
        let s = refused(&root, &["main", f], false);
        assert_eq!(values(&s), ["meson_args -Denable_asm=false"], "{f}");
        assert_eq!(s.unwrap().items[0].reason, "assembly_switch");
    }
    // Code of C, or of names that only look alike.
    for f in ["blend_other_avx2", "blend_16x16_avx2_more_c", "xblend_16x16", "mu_plain_sum_avx2", "main", "low_rows", "?"] {
        assert!(refused(&root, &[f], false).is_none(), "{f}");
    }
    // Nothing was refused by name: nothing is known of where it comes from.
    assert!(ask(&root, &job(IVY), &["avx2"], REFUSED, "").is_none());
    // An option for the feature itself is the smaller change.
    let both = format!("{OPTIONS}option('avx2', type : 'feature')\n");
    assert_eq!(values(&refused(&with(vec![("meson_options.txt", &both)], &[build, nasm]), &["blend_16x16"], false)), ["meson_args -Davx2=disabled"]);

    // SWARog reads sources of the GNU assembler: only when it left something.
    let gas = with(vec![("meson_options.txt", OPTIONS)], &[build, ("src/sum.S", ".globl gas_sum\ngas_sum:\n  vpaddd %ymm0, %ymm0, %ymm0\n")]);
    assert!(refused(&gas, &["gas_sum"], false).is_none());
    assert_eq!(values(&refused(&gas, &["gas_sum"], true)), ["meson_args -Denable_asm=false"]);
    assert!(refused(&gas, &["other_sum"], true).is_none());
}

const MODULES: &str = "[submodule \"deps/one\"]\n\tpath = deps/one\n\turl = https://example.com/one.git\n\tbranch = main\n\
    # a remark\n[submodule \"two\"]\n\tpath = deps/two\n\turl = https://example.com/two.git\n";

#[test]
fn an_empty_submodule_of_a_failed_build_is_named() {
    let root = tree(&[("CMakeLists.txt", "project(x)\n"), (".gitmodules", MODULES), ("deps/one/a.c", ""), ("sub/CMakeLists.txt", "project(y)\n")]);
    std::fs::create_dir(root.join("deps/two")).unwrap();
    let asked = |root: &Path, job: &Job, note: Note| work_out(&Facts { job, root, note, failed: Some(("C/C++ build failed", "")), builder: set(IVY), limits: &LIMITS });
    let failed = || Note { failed: true, ..Default::default() };
    let s = asked(&root, &job(IVY), failed()).unwrap();
    assert_eq!((s.items.len(), s.items[0].field.as_str(), s.items[0].value.as_str(), s.items[0].reason.as_str()), (1, "submodules", "true", "submodules_not_fetched"));
    assert_eq!((s.items[0].file.as_deref(), s.items[0].line, s.request.options.submodules), (Some(".gitmodules"), Some(7), Some(true)));
    assert_eq!(s.tables["source"]["submodules"], true, "{}", s.tables);
    // Named from the root of the repository, whatever directory is built.
    let mut below = job(IVY);
    below.options.source_dir = Some("sub".into());
    assert_eq!(asked(&root, &below, failed()).unwrap().items[0].file.as_deref(), Some(".gitmodules"));

    // The build did not fail: the scan refused it, a limit ended it, or it is done.
    assert!(asked(&root, &job(IVY), Note::default()).is_none());
    assert_eq!(finished(Some("{}".into()), &job(IVY), &root, Note::default(), set(IVY)).as_deref(), Some("{}"));
    // The person, or the project, has said what to do.
    for on in [true, false] {
        let mut given = job(IVY);
        given.options.submodules = Some(on);
        assert!(asked(&root, &given, failed()).is_none(), "{on}");
    }
    std::fs::write(root.join("koval.toml"), "[source]\nsubmodules = true\n").unwrap();
    assert!(asked(&root, &job(IVY), failed()).is_none());
    std::fs::remove_file(root.join("koval.toml")).unwrap();
    // A project in Rust gets this one option, and nothing about C.
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    let meta = tree(&[("keep", "")]);
    assert!(after_failure(&job(IVY), &root, &meta, &meta, "build failed").is_none(), "the build itself did not fail");
    note_failed(&meta);
    let s = after_failure(&job(IVY), &root, &meta, &meta, "build failed").unwrap();
    assert_eq!((values(&Some(s.clone())), s.tables), (vec!["submodules true".to_string()], serde_json::json!({ "source": { "submodules": true } })));
    std::fs::remove_file(root.join("Cargo.toml")).unwrap();
    // One that is there, or was taken out of the tree.
    std::fs::write(root.join("deps/two/b.c"), "").unwrap();
    assert!(asked(&root, &job(IVY), failed()).is_none());
    std::fs::remove_dir_all(root.join("deps/two")).unwrap();
    assert!(asked(&root, &job(IVY), failed()).is_none());
    std::fs::create_dir(root.join("deps/two")).unwrap();
    assert!(asked(&root, &job(IVY), failed()).is_some());
    // The option would only end in a refusal: another kind of address or path.
    for (from, to) in [("https://example.com/one.git", "git@example.com:one.git"), ("https://example.com/one.git", "../one.git"), ("deps/one\n", "../one\n"), ("branch = main", "update = !reboot"), ("# a remark", "nonsense")] {
        std::fs::write(root.join(".gitmodules"), MODULES.replacen(from, to, 1)).unwrap();
        assert!(asked(&root, &job(IVY), failed()).is_none(), "{to}");
    }
    #[cfg(unix)]
    {
        std::fs::remove_file(root.join(".gitmodules")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", root.join(".gitmodules")).unwrap();
        assert!(asked(&root, &job(IVY), failed()).is_none());
    }
}

/// Not a check: prints what is suggested for the checkouts named in
/// `KOVAL_PROBE_SOURCES` (separated by `:`).
#[test]
#[ignore = "prints suggestions for real checkouts named in KOVAL_PROBE_SOURCES"]
fn probe_real_sources() {
    for dir in std::env::var("KOVAL_PROBE_SOURCES").unwrap_or_default().split(':').filter(|d| !d.is_empty()) {
        let root = Path::new(dir);
        let start = std::time::Instant::now();
        for (what, flags) in [("same CPU", IVY), ("Westmere", WESTMERE)] {
            let done = finished(Some("{}".into()), &job(flags), root, Note::default(), set(IVY)).unwrap();
            let refused = ask(root, &job(flags), &["avx2", "bmi2", "lzcnt"], REFUSED, "");
            println!("{dir} [{what}] done: {done:.400}\n{dir} [{what}] refused: {:#?}", refused);
        }
        println!("{dir}: submodules {:?}", crate::submodules::not_fetched(root));
        let names = assembly_names(&read_assembly(root, &LIMITS).0);
        println!("{dir}: {} names in assembly", names.len());
        for f in std::env::var("KOVAL_PROBE_FUNCTIONS").unwrap_or_default().split(',').filter(|f| !f.is_empty()) {
            println!("{dir}: {f} {}", names.iter().any(|n| n.is(f)));
        }
        println!("{dir}: {:?}", start.elapsed());
    }
}

/// A job with a recipe: its `[c]` counts as said, its text is not repeated, and the tables hold both.
#[test]
fn a_job_with_a_recipe_is_advised_on_top_of_it() {
    let root = tree(&[("CMakeLists.txt", "option(X_AVX2 \"use AVX2\" ON)\noption(X_AVX512 \"use AVX-512\" ON)\n"), ("koval.toml", "[c]\ncmake_args = [\"-DOWN=1\"]\n")]);
    let mut j = job(IVY);
    j.options.recipe = Some("# secret remark\n[c]\ncmake_args = [\"-DX_AVX512=OFF\"]\n".into());
    let s = ask(&root, &j, &["avx2", "avx512f"], REFUSED, "").unwrap();
    let doc = serde_json::to_value(&s).unwrap();
    assert_eq!(doc["request"]["cmake_args"], serde_json::json!(["-DX_AVX2=OFF"]), "{doc}");
    assert_eq!(doc["tables"], serde_json::json!({ "c": { "cmake_args": ["-DX_AVX512=OFF", "-DX_AVX2=OFF"] } }), "{doc}");
    assert_eq!(doc["recipe"]["sha384"].as_str().unwrap().len(), 96);
    assert!(!doc.to_string().contains("secret remark"), "{doc}");
    // Without the recipe the project's own table counts.
    j.options.recipe = None;
    let doc = serde_json::to_value(ask(&root, &j, &["avx2", "avx512f"], REFUSED, "").unwrap()).unwrap();
    assert_eq!(doc["tables"]["c"]["cmake_args"][0], "-DOWN=1", "{doc}");
    assert!(doc.get("recipe").is_none(), "{doc}");
    std::fs::remove_dir_all(root).ok();
}

/// A cached result whose advice adds to a recipe is no advice for a job without it.
#[test]
fn cached_advice_is_only_for_a_job_with_the_same_recipe() {
    let mut other = job(IVY);
    let doc = r#"{"suggestions":{"project":"p","git_ref":"v1","items":[],"recipe":{"sha384":"ab"}},"schema":1}"#;
    assert!(!for_job(Some(doc.into()), &other).unwrap().contains("suggestions"));
    other.options.recipe = Some("[c]\n".into());
    assert!(!for_job(Some(r#"{"suggestions":{"project":"p","git_ref":"v1","items":[]}}"#.into()), &other).unwrap().contains("suggestions"));
}

// ------------------------------------------------------------- downloads

fn traced(cmd: &str, args: &[&str]) -> String {
    serde_json::json!({ "cmd": cmd, "args": args, "file": "/run/in/src/a/CMakeLists.txt", "line": 3, "frame": 1 }).to_string()
}

const SHA: &str = "ABCDEF1111111111111111111111111111111111111111111111111111111111";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn declared(args: &[&str]) -> Vec<Download> {
    downloads_of(&[traced("FetchContent_Declare", args), traced("__FetchContent_Populate", &[args[0], "NEW"])].join("\n"))
}

#[test]
fn a_download_is_read_in_the_project_s_own_words() {
    let hash = format!("SHA256={SHA}");
    let problem = |args: &[&str]| declared(args)[0].problem.clone().unwrap_or("none".into());
    let d = &declared(&["lib", "URL", "https://example.com/a.tgz", "https://mirror.example/a.tgz", "URL_HASH", &hash])[0];
    assert_eq!((d.url.as_str(), d.digest.clone(), &d.problem, d.line), ("https://example.com/a.tgz", Some(format!("sha256:{}", SHA.to_lowercase())), &None, Some(3)));
    assert_eq!(d.file.as_deref(), Some("a/CMakeLists.txt"));
    assert_eq!(problem(&["lib", "GIT_REPOSITORY", "https://example.com/a.git", "GIT_TAG", COMMIT]), "none");
    for (args, want) in [
        (&["lib", "URL", "https://example.com/a.tgz"][..], "no_digest"),
        (&["lib", "URL", "https://example.com/a.tgz", "URL_HASH", "MD5=d41d8cd98f00b204e9800998ecf8427e"], "no_digest"),
        (&["lib", "URL", "https://example.com/a.tgz", "URL_MD5", "d41d8cd98f00b204e9800998ecf8427e"], "no_digest"),
        (&["lib", "URL", "https://example.com/a.zip", "URL_HASH", &hash], "zip"),
        (&["lib", "URL", "http://example.com/a.tgz", "URL_HASH", &hash], "address"),
        (&["lib", "URL", "https://192.168.1.1/a.tgz", "URL_HASH", &hash], "address"),
        (&["lib", "GIT_REPOSITORY", "git@example.com:a/b.git", "GIT_TAG", COMMIT], "address"),
        (&["lib", "GIT_REPOSITORY", "https://example.com/a.git", "GIT_TAG", "main"], "no_commit"),
        (&["lib", "GIT_REPOSITORY", "https://example.com/a.git"], "no_commit"),
    ] {
        assert_eq!(problem(args), want, "{args:?}");
    }
    assert!(declared(&["lib", "GIT_REPOSITORY", "https://e.com/a", "GIT_TAG", COMMIT, "PATCH_COMMAND", "x"])[0].patched);
    assert_eq!(downloads_of(&traced("ExternalProject_Add", &["lib", "URL", "https://example.com/a.tgz", "URL_HASH", &hash]))[0].problem.as_deref(), Some("external_project"));
    let direct = traced("FetchContent_Populate", &["lib", "URL", "https://example.com/a.tgz", "URL_HASH", &hash]);
    assert_eq!(downloads_of(&direct)[0].problem.as_deref(), Some("external_project"));
    assert_eq!(problem(&["lib", "URL", "https://example.com/one.h", "URL_HASH", &hash, "DOWNLOAD_NO_EXTRACT", "TRUE"]), "no_extract");
    assert_eq!(problem(&["lib", "URL", "https://example.com/a.tgz", "URL_HASH", &hash, "DOWNLOAD_NO_EXTRACT", "OFF"]), "none");
    // An address is never shortened on its way into the table.
    let long = format!("https://example.com/{}/a.tgz", "long/".repeat(80));
    assert_eq!(declared(&["lib", "URL", &long, "URL_HASH", &hash])[0].url, long);
    // Secrets and escape codes of a project are not repeated.
    let d = &declared(&["lib", "URL", "https://u:hunter@example.com/a?token=s\u{1b}[2J"])[0];
    assert!(!d.url.contains("hunter") && !d.url.contains("token") && !d.url.contains('\u{1b}'), "{d:?}");
}

#[test]
fn only_what_was_asked_for_and_can_be_named_is_a_download() {
    assert!(downloads_of(&traced("FetchContent_Declare", &["lib", "URL", "https://example.com/a.tgz"])).is_empty(), "declared, never used");
    for args in [&["lib", "URL", "/run/in/src/third_party/a.tgz"][..], &["lib", "SOURCE_DIR", "/x"], &["../x", "URL", "https://e.com/a"], &["a b", "URL", "https://e.com/a"], &["lib"]] {
        assert!(declared(args).is_empty(), "{args:?}");
    }
    // The first declaration counts, as for CMake.
    let twice = [traced("FetchContent_Declare", &["Lib", "URL", "https://e.com/1"]), traced("FetchContent_Declare", &["lib", "URL", "https://e.com/2"]), traced("FetchContent_Populate", &["lib"])];
    let found = downloads_of(&twice.join("\n"));
    assert_eq!((found.len(), found[0].url.as_str()), (1, "https://e.com/1"));
    let many: Vec<String> = (0..500).map(|i| traced("ExternalProject_Add", &[&format!("n{i}"), "URL", "https://e.com/x"])).collect();
    assert_eq!(downloads_of(&many.join("\n")).len(), crate::fetched::MAX_ENTRIES);
    assert!(downloads_of("{\"cmd\":\nnot json\n{}").is_empty());
}

/// The ready table holds the complete entries beside those the job had.
#[test]
fn a_failed_build_gets_the_table_of_its_downloads() {
    let own = format!("[[fetch]]\nname = \"had\"\ngit = \"https://example.com/had\"\ncommit = \"{COMMIT}\"\n");
    let root = tree(&[("CMakeLists.txt", "project(x)\n"), ("koval.toml", &own)]);
    let get = |name: &str, digest: Option<&str>, problem: Option<&str>| Download { name: name.into(), url: "https://example.com/x".into(), digest: digest.map(str::to_string), problem: problem.map(str::to_string), ..Default::default() };
    let sha = format!("sha256:{}", "1".repeat(64));
    let ask = |downloads: Vec<Download>, failed: bool| {
        let job = job(IVY);
        let note = Note { downloads, ..Default::default() };
        work_out(&Facts { job: &job, root: &root, note, failed: failed.then_some(("C/C++ build failed", "")), builder: set(IVY), limits: &LIMITS })
    };
    let s = ask(vec![get("HAD", None, Some("no_digest")), get("new", Some(&sha), None), get("tag", None, Some("no_commit"))], true).unwrap();
    assert_eq!(s.downloads.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["new", "tag"]);
    let table = s.tables["fetch"].as_array().unwrap();
    assert_eq!(table.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["had", "new"], "{table:?}");
    let recipe = toml::to_string(&s.tables).unwrap();
    crate::recipe::validate(&recipe).unwrap_or_else(|e| panic!("{e:?}\n{recipe}"));
    assert!(s.text().contains("[[fetch]] tag https://example.com/x  # no_commit"), "{}", s.text());
    assert!(ask(vec![get("had", None, None)], true).is_none(), "named already");
    // Empty directories of submodules are a likely reason of a failure: said then too.
    let j = job(IVY);
    let note = Note { bare: vec!["had".into()], ..Default::default() };
    let s = work_out(&Facts { job: &j, root: &root, note, failed: Some(("C/C++ build failed", "")), builder: set(IVY), limits: &LIMITS }).unwrap();
    assert!(s.items.is_empty() && s.text().starts_with(PREFIX) && s.text().contains("had has git submodules, which are not fetched"), "{}", s.text());
    assert_eq!(serde_json::to_value(&s).unwrap()["without_submodules"], serde_json::json!(["had"]));
    assert!(ask(vec![get("new", Some(&sha), None)], false).is_none(), "the build passed");
    std::fs::remove_dir_all(root).ok();
}
