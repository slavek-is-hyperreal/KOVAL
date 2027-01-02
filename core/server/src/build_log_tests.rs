//! Logs in the forms of real tools; the projects in them are made up.

use super::*;

/// What is shown of a log; lines are joined as they stand.
fn first(lines: &[&str]) -> Option<String> {
    first_error(&lines.join("\n"))
}

#[test]
fn a_compiler_under_make() {
    let log = [
        "cc -c probe.c",
        "probe.c:1:10: fatal error: linux/none.h: No such file or directory",
        "compilation terminated.",
        "make[1]: *** [probe.mk:3: probe] Error 1",
        "make: [Makefile:9: look] Error 2 (ignored)",
        "cc -c a.c",
        "cc -c b.c",
        "a.c: In function 'f':",
        "/run/in/src/a.c:3:5: error: expected ';' before '}' token",
        "    3 |     x",
        "      |     ^",
        "a.c:4:1: warning: unused",
        "/run/in/src/a.c:9:5: error: too few arguments to function 'g'",
        "make[2]: *** [sub.mk:4: a.o] Error 1",
        "make[2]: *** Waiting for unfinished jobs....",
        "b.c:1:1: warning: something else",
        "make[1]: *** [all.mk:2: sub] Error 2",
        "make: *** [Makefile:1: all] Error 2",
    ];
    assert_eq!(first(&log).as_deref(), Some("a.c:3:5: error: expected ';' before '}' token"));
    // Two jobs fail at once: the one that stopped make first.
    let two = [&log[5..15], &["b.c:7:1: error: second", "make[2]: *** [sub.mk:5: b.o] Error 1"], &log[16..]].concat();
    assert_eq!(first(&two).as_deref(), Some("a.c:3:5: error: expected ';' before '}' token"));
    // The same errors, and the build went on to its end: nothing stopped it.
    assert_eq!(first(&log[..13]), None);
    // An inner make that failed is not why, when the outer one went on.
    assert_eq!(first(&[&log[8..14], &["echo fine"]].concat()), None);
    // An old stop, and much after it: what ended the build did not say why.
    let later: Vec<&str> = log.iter().copied().chain(std::iter::repeat_n("checking for something... yes", 60)).collect();
    assert_eq!(first(&later), None);
}

#[test]
fn a_step_that_says_nothing_known_is_named() {
    let log = ["c.c:1:1: error: long ago, in a test of the build"].into_iter().chain(std::iter::repeat_n("cc -c x.c", 50));
    let log: Vec<&str> = log.chain(["./gen: something went wrong", "make: *** [Makefile:7: table.h] Error 3"]).collect();
    assert_eq!(first(&log).as_deref(), Some("make: *** [Makefile:7: table.h] Error 3"));
}

#[test]
fn the_words_of_make_itself_and_of_the_shell() {
    let rule = "make[1]: *** No rule to make target 'x.h', needed by 'a.o'.  Stop.";
    assert_eq!(first(&["a.c:1:1: error: old", rule, "make: *** [Makefile:2: all] Error 2"]).as_deref(), Some("make[1]: *** No rule to make target 'x.h', needed by 'a.o'. Stop."));
    assert_eq!(first(&["Makefile:12: *** missing separator.  Stop."]).as_deref(), Some("Makefile:12: *** missing separator. Stop."));
    let shell = ["/bin/sh: 1: yasm: not found", "make: *** [Makefile:5: a.o] Error 127"];
    assert_eq!(first(&shell).as_deref(), Some(shell[0]));
    assert_eq!(first(&["make: yasm: No such file or directory", shell[1]]).as_deref(), Some("make: yasm: No such file or directory"));
    // A Makefile that only asks whether a program is there.
    assert_eq!(first(&["/bin/sh: 1: svnversion: not found", "a.c:1:1: error: real", "make: *** [Makefile:5: a.o] Error 1"]).as_deref(), Some("a.c:1:1: error: real"));
}

#[test]
fn a_linker_an_assembler_and_a_killed_compiler() {
    let log = [
        "gcc -o prog main.o",
        "/usr/bin/ld: warning: a.o: missing .note.GNU-stack section implies executable stack",
        "/usr/bin/ld: main.o: in function `main':",
        "main.c:(.text+0x5): undefined reference to `first'",
        "/usr/bin/ld: main.c:(.text+0x9): undefined reference to `second'",
        "collect2: error: ld returned 1 exit status",
        "gmake[2]: *** [CMakeFiles/prog.dir/build.make:97: prog] Error 1",
        "gmake[1]: *** [CMakeFiles/Makefile2:83: CMakeFiles/prog.dir/all] Error 2",
        "gmake: *** [Makefile:136: all] Error 2",
    ];
    assert_eq!(first(&log).as_deref(), Some("main.c:(.text+0x5): undefined reference to `first'"));
    let stop = "make: *** [Makefile:5: x] Error 1";
    for line in [
        "/usr/bin/ld: cannot find -lnone: No such file or directory",
        "ld.lld: error: undefined symbol: first",
        "a.s:12: Error: no such instruction: `frob %eax'",
        "a.asm:7: error: symbol `x' not defined",
        "gcc: fatal error: Killed signal terminated program cc1plus",
        "a.c:3:1: internal compiler error: Segmentation fault",
        "clang: error: unknown argument: '-fnone'",
    ] {
        assert_eq!(first(&["cc", line, stop]).as_deref(), Some(line));
    }
    // Only said again what the linker had said, or no error at all.
    for line in ["clang: error: linker command failed with exit code 1 (use -v to see invocation)", "a.c:3:1: warning: error: is only a word", "note: a test for: error: x", "0 errors: error: none"] {
        assert_eq!(first(&["cc", line, stop]).as_deref(), Some(stop), "{line}");
    }
}

#[test]
fn ninja_writes_the_error_after_the_step() {
    let log = [
        "[1/9] Building C object a.o",
        "a.c:1:1: error: of a test that the build passed over",
        "[2/9] Building C object b.o",
        "FAILED: [code=1] b.o",
        "cc -c b.c",
        "In file included from b.c:1:",
        "b.h:2:3: error: unknown type name 'word'",
        "b.c:5:3: error: another",
        "[3/9] Building C object c.o",
        "FAILED: c.o",
        "c.c:5:3: error: third",
        "ninja: build stopped: subcommand failed.",
    ];
    assert_eq!(first(&log).as_deref(), Some("b.h:2:3: error: unknown type name 'word'"));
    assert_eq!(first(&["FAILED: table.h", "python3 gen.py", "Oh no", log[8], log[10], log[11]]).as_deref(), Some("FAILED: table.h"));
    let missing = "ninja: error: 'x.c', needed by 'x.o', missing and no known rule to make it";
    assert_eq!(first(&[log[0], missing]).as_deref(), Some(missing));
}

const PACKAGE_MISSING: &[&str] = &[
    "-- Looking for connect in socket - not found",
    "-- Could NOT find Docs (missing: DOCS_EXECUTABLE)",
    "CMake Warning at CMakeLists.txt:3 (find_package):",
    "  By not providing \"FindMaybe.cmake\" in CMAKE_MODULE_PATH this project has",
    "  asked CMake to find a package configuration file provided by \"Maybe\", but",
    "  CMake did not find one.",
    "",
    "CMake Error at /usr/share/cmake-3.31/Modules/FindPackageHandleStandardArgs.cmake:233 (message):",
    "  Could NOT find Cipher, try to set the path to Cipher root folder in the",
    "  system variable CIPHER_ROOT_DIR (missing: CIPHER_LIBRARY)",
    "Call Stack (most recent call first):",
    "  CMakeLists.txt:874 (find_package)",
    "",
    "",
    "-- Configuring incomplete, errors occurred!",
    "koval: the build failed; looking for sources that it would download",
];

#[test]
fn cmake_says_what_is_wrong_in_the_lines_below() {
    let said = first(PACKAGE_MISSING).unwrap();
    assert!(said.starts_with("CMake Error at ") && said.contains("(message): Could NOT find Cipher, try"), "{said}");
    let folder = [
        "CMake Error at CMakeLists.txt:43 (add_subdirectory):",
        "  The source directory",
        "",
        "    /run/in/src/deps/none",
        "",
        "  does not contain a CMakeLists.txt file.",
        "",
        "",
        "CMake Error at CMakeLists.txt:60 (get_target_property):",
        "  get_target_property() called with non-existent target \"none\".",
        "",
        "-- Configuring incomplete, errors occurred!",
    ];
    assert_eq!(first(&folder).as_deref(), Some("CMake Error at CMakeLists.txt:43 (add_subdirectory): The source directory deps/none does not contain a CMakeLists.txt file."));
    // At the installation, after a build that went well.
    let install = ["-- Installing: /run/in/stage/usr/lib/a.a", "CMake Error at build/cmake_install.cmake:56 (file):", "  file INSTALL cannot find \"/run/in/build/a.cmake\": No such file or", "  directory.", "", ""];
    assert_eq!(first(&install).as_deref(), Some("CMake Error at build/cmake_install.cmake:56 (file): file INSTALL cannot find 'build/a.cmake': No such file or directory."));
    // A warning is none.
    assert_eq!(first(&PACKAGE_MISSING[..7]), None);
}

#[test]
fn configure_meson_and_cargo() {
    let configure = ["checking for gcc... gcc", "configure: error: in `/run/in/build':", "configure: error: C compiler cannot create executables", "See `config.log' for more details"];
    assert_eq!(first(&configure).as_deref(), Some(configure[2]));
    let meson = ["Run-time dependency extra found: NO (tried pkgconfig and cmake)", "", "../run/in/src/meson.build:12:6: ERROR: Dependency \"cipher\" not found, tried pkgconfig and cmake", "", "A full log can be found at /run/in/build/meson-logs/meson-log.txt"];
    assert!(first(&meson).unwrap().ends_with("meson.build:12:6: ERROR: Dependency 'cipher' not found, tried pkgconfig and cmake"));
    assert_eq!(first(&meson[..1]), None);
    let cargo = [
        "   Compiling made-up v0.1.0 (/run/in/src)",
        "warning: unused variable: `error`",
        "error[E0425]: cannot find value `x` in this scope",
        " --> src/main.rs:5:3",
        "  |",
        "error[E0308]: mismatched types",
        "error: aborting due to 2 previous errors",
        "error: could not compile `made-up` (bin \"made-up\") due to 2 previous errors",
    ];
    assert_eq!(first(&cargo).as_deref(), Some("error[E0425]: cannot find value `x` in this scope (src/main.rs:5:3)"));
    let script = ["   Compiling sys v1.0.0", "error: failed to run custom build command for `sys v1.0.0`", "", "Caused by:"];
    assert_eq!(first(&script).as_deref(), Some(script[1]));
    assert_eq!(first(&cargo[..5]), None, "cargo did not say that it gave up");
}

#[test]
fn a_strangers_line_is_short_plain_and_one_line() {
    let long = format!("a.c:1:1: error: \u{1b}[31mred\u{1b}[0m \"quoted\" \u{202e}\u{7}{}", "x".repeat(6000));
    let said = first(&[&long, "make: *** [Makefile:1: a.o] Error 1"]).unwrap();
    assert!(said.starts_with("a.c:1:1: error: red 'quoted' xxx") && said.chars().count() == LINE_MAX + 3, "{said}");
    assert!(!said.chars().any(|c| c.is_control() || koval_lang::plain::invisible(c)));
    for junk in ["", "\n\n", "make: ***", "CMake Error at ", "[", "FAILED: ", "ninja: build stopped: ", ": *** [", "make[99999999999999999999999]: *** [x] Error 1"] {
        first_error(junk);
        not_found(junk);
    }
    // A log made to be slow: as large as one can be.
    let huge = "a.c:1:1: error: x\nmake[1]: *** [x] Error 1\n".repeat(90_000) + "make: *** [x] Error 1";
    let start = std::time::Instant::now();
    first_error(&huge);
    not_found(&huge);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

fn missing(lines: &[&str]) -> Vec<String> {
    not_found(&lines.join("\n"))
}

#[test]
fn packages_that_stopped_the_build_are_named() {
    assert_eq!(missing(PACKAGE_MISSING), ["Cipher"]);
    let config = ["CMake Error at CMakeLists.txt:9 (find_package):", PACKAGE_MISSING[3], "  asked CMake to find a package configuration file provided by \"Cipher\", but", PACKAGE_MISSING[5], ""];
    assert_eq!(missing(&config), ["Cipher"]);
    let pkg = ["--   No package 'cipher' found", "CMake Error at /usr/share/cmake-3.31/Modules/FindPkgConfig.cmake:645 (message):", "  The following required packages were not found:", "", "   - cipher>=1.2", "   - other", "", "Call Stack (most recent call first):"];
    assert_eq!(missing(&pkg), ["cipher", "other"]);
    let library = ["CMake Error at CMakeLists.txt:5 (find_library):", "  Could not find CIPHER_LIB using the following names: cipher, libcipher", ""];
    assert_eq!(missing(&library), ["cipher"]);
    let configure = ["configure: error: Package requirements (cipher >= 1.2) were not met:", "", "No package 'cipher' found", "", "Consider adjusting the PKG_CONFIG_PATH environment variable if you"];
    assert_eq!(missing(&configure), ["cipher"]);
    assert_eq!(missing(&[configure[0], "", "Package 'cipher', required by 'virtual:world', not found"]), ["cipher"]);
    assert_eq!(missing(&["meson.build:12:6: ERROR: Dependency \"cipher\" not found, tried pkgconfig and cmake"]), ["cipher"]);
    assert_eq!(missing(&["meson.build:3:0: ERROR: C shared or static library 'cipher' not found"]), ["cipher"]);
}

#[test]
fn what_a_build_does_without_or_has_is_not_missing() {
    assert!(missing(&PACKAGE_MISSING[..7]).is_empty());
    for lines in [
        &["-- Checking for module 'cipher'", "--   Package 'cipher', required by 'virtual:world', not found", "--   No package 'cipher' found"][..],
        &["checking for cipher... no", "No package 'cipher' found"],
        &["Run-time dependency cipher found: NO (tried pkgconfig and cmake)", "Library cipher found: NO"],
        // It is there in another version, or without one of its parts.
        &["CMake Error at x.cmake:233 (message):", "  Could NOT find Cipher: Found unsuitable version \"1.0\", but required is at", "  least \"3\" (found /usr/lib/libcipher.so)"],
        &["CMake Error at x.cmake:233 (message):", "  Could NOT find Cipher (missing: ssl) (found version \"3.0\")"],
        &["CMake Error at CMakeLists.txt:4 (find_package):", "  Could not find a configuration file for package \"Cipher\" that is compatible", "  with requested version \"9\"."],
        &["configure: error: Package requirements (cipher >= 9) were not met:", "", "Requested 'cipher >= 9' but version of cipher is 3.0", "No package 'cipher' found"],
        // A name that is none.
        &["meson.build:1:1: ERROR: Dependency \"$(reboot)\" not found, tried pkgconfig"],
    ] {
        assert!(missing(lines).is_empty(), "{lines:?}");
    }
    // An earlier step missed a package, and something else ended the build.
    let steps = std::iter::repeat_n("cc -c x.c", 60);
    let compiler = ["a.c:1:1: error: unknown type name 'word'", "make: *** [Makefile:1: a.o] Error 1"];
    let old: Vec<&str> = PACKAGE_MISSING.iter().copied().chain(steps).chain(compiler).collect();
    assert!(missing(&old).is_empty() && first(&old).as_deref() == Some(compiler[0]));
    let again = [PACKAGE_MISSING, &["-- The C compiler identification is GNU", "CMake Error at CMakeLists.txt:3 (message):", "  No.", "", INCOMPLETE]].concat();
    assert!(missing(&again).is_empty() && first(&again).unwrap().ends_with("(message): No."));
    // The same through make: a configuration inside a build is what ended it.
    let inside = [PACKAGE_MISSING, &["make: *** [Makefile:2: part] Error 1"]].concat();
    assert_eq!(missing(&inside), ["Cipher"]);
    // A tool that a block brings.
    assert!(missing(&["CMake Error at x.cmake:233 (message):", "  Could NOT find NASM (missing: NASM_EXECUTABLE)", "", INCOMPLETE]).is_empty());
    let many: Vec<String> = (0..50).map(|i| format!("meson.build:1:1: ERROR: Dependency \"p{i}\" not found")).collect();
    assert_eq!(not_found(&many.join("\n")).len(), MAX_MISSING);
}

/// Not a check: prints what is said of the real logs named in `KOVAL_PROBE_LOGS`
/// (separated by `:`).
#[test]
#[ignore = "prints what is said of real logs named in KOVAL_PROBE_LOGS"]
fn probe_real_logs() {
    for path in std::env::var("KOVAL_PROBE_LOGS").unwrap_or_default().split(':').filter(|d| !d.is_empty()) {
        let log = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
        println!("{path}\n    first: {:?}\n    not found: {:?}", first_error(&log), not_found(&log));
    }
}
