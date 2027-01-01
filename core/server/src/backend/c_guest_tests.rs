//! `guest-build-c.sh` without a VM, with this machine's cmake, make, cc and git.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::sandbox::GUEST_BUILD_C as SCRIPT;

/// Where these tests look for tools, and the build they start too.
const PATH: &str = "/usr/local/bin:/usr/bin:/bin";

fn have(tools: &[&str]) -> bool {
    let missing: Vec<_> = tools.iter().filter(|t| !Command::new("env").env("PATH", PATH).args([t, "--version"]).output().is_ok_and(|o| o.status.success())).collect();
    if !missing.is_empty() {
        eprintln!("skipped: no {missing:?}");
    }
    missing.is_empty()
}

/// A `/run` of the guest: `in/src` with the project, `ctl` with the inputs.
struct Guest {
    root: PathBuf,
}

impl Guest {
    fn new(files: &[(&str, &str)]) -> Guest {
        let root = std::env::temp_dir().join(format!("koval_guest_c_{}", uuid::Uuid::new_v4()));
        for d in ["ctl", "in/src", "out"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        // As git and the script see it, whatever the temporary directory is.
        let g = Guest { root: root.canonicalize().unwrap() };
        for (name, text) in files {
            let path = g.src().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        g
    }

    fn src(&self) -> PathBuf {
        self.root.join("in/src")
    }

    fn out(&self) -> PathBuf {
        self.root.join("out")
    }

    /// `env`: `KEY=VALUE` of the control disk; `args`: the build system first.
    fn build(&self, env: &[&str], args: &[&str]) -> (bool, String) {
        let words = |list: &[&str]| list.iter().flat_map(|w| [w, "\0"]).collect::<String>();
        let ctl = self.root.join("ctl");
        std::fs::write(ctl.join("env"), words(env)).unwrap();
        std::fs::write(ctl.join("args"), words(args)).unwrap();
        std::fs::write(ctl.join("collect"), "multi\0\0").unwrap();
        let script = SCRIPT.replace("/run/", &format!("{}/", self.root.display())).replace("/etc/profile.d/", "/nonexistent/").replace("/usr/lib/koval/", &format!("{}/koval/", self.root.display()));
        std::fs::write(self.root.join("build.sh"), script).unwrap();
        let o = Command::new("bash").arg(self.root.join("build.sh")).env_clear().env("PATH", PATH).env("HOME", self.root.join("in")).env("OUT", self.out()).output().unwrap();
        (o.status.success(), text(&o))
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn run_path(file: &Path) -> String {
    let o = Command::new("readelf").arg("-d").arg(file).env("LC_ALL", "C").output().unwrap();
    let dynamic = text(&o);
    let line = dynamic.lines().find(|l| l.contains("(RUNPATH)") || l.contains("(RPATH)")).unwrap_or_default();
    line.split_once('[').map_or(String::new(), |(_, r)| r.trim_end_matches(']').to_string())
}

/// Programs find the libraries that came with them, whatever run path the
/// project sets for itself, and keep that run path.
#[test]
fn cmake_programs_find_the_libraries_that_came_with_them() {
    if !have(&["cmake", "make", "gcc", "readelf"]) {
        return;
    }
    let cmake = "cmake_minimum_required(VERSION 3.13)
project(t C)
add_library(foo SHARED foo.c)
add_executable(plain main.c)
target_link_libraries(plain foo)
set(CMAKE_INSTALL_RPATH /usr/lib)
add_library(bar SHARED bar.c)
target_link_libraries(bar foo)
add_executable(absolute main.c)
target_link_libraries(absolute bar)
set(CMAKE_INSTALL_RPATH \"\")
add_executable(empty main.c)
target_link_libraries(empty bar)
add_executable(own main.c)
target_link_libraries(own bar)
set_target_properties(own PROPERTIES INSTALL_RPATH \"$ORIGIN/../plugins:/opt/x\")
install(TARGETS foo bar plain absolute empty own RUNTIME DESTINATION bin LIBRARY DESTINATION lib)
";
    let g = Guest::new(&[
        ("CMakeLists.txt", cmake),
        ("foo.c", "int bar(void) { return 7; } int foo(void) { return 7; }\n"),
        ("bar.c", "int foo(void); int bar(void) { return foo(); }\n"),
        ("main.c", "int bar(void); int main(void) { return bar() != 7; }\n"),
    ]);
    // The rules' own link flags stay.
    let (ok, log) = g.build(&["CC=gcc", "LDFLAGS=-Wl,--defsym=koval_marker=0x42"], &["cmake"]);
    assert!(ok, "{log}");
    for (program, keeps) in [("absolute", "/usr/lib"), ("plain", ""), ("empty", ""), ("own", "$ORIGIN/../plugins:/opt/x")] {
        let file = g.out().join(program);
        let path = run_path(&file);
        assert!(path.starts_with("$ORIGIN/lib:"), "{program}: {path:?}");
        assert!(path.ends_with(keeps), "{program}: {path:?}");
        // The dynamic loader's own words: whose library it would load.
        let o = Command::new(&file).env_clear().env("LD_TRACE_LOADED_OBJECTS", "1").output().unwrap();
        let list = text(&o);
        assert!(list.contains(&format!("libfoo.so => {}/lib/", g.out().display())), "{program}: {list}");
        assert!(Command::new(&file).env_clear().status().unwrap().success(), "{program}");
        let bytes = std::fs::read(&file).unwrap();
        assert!(bytes.windows(12).any(|w| w == b"koval_marker"), "{program}");
    }
}

/// `KOVAL_SOURCE_DIR`: the project is in a directory of the checkout, and the
/// rest of the checkout is there too.
#[test]
fn the_build_starts_in_the_source_dir() {
    let main = ("shared/main.c", "int main(void) { return 0; }\n");
    let make = "prog: ../shared/main.c\n\t$(CC) -o $@ ../shared/main.c\n";
    let cmake = "cmake_minimum_required(VERSION 3.13)\nproject(t C)\nadd_executable(prog ../../shared/main.c)\ninstall(TARGETS prog DESTINATION bin)\n";
    let configure = "#!/bin/sh\ns=$(dirname \"$0\")\nprintf 'prog:\\n\\t$(CC) -o prog %s/../shared/main.c\\ninstall:\\n\\tmkdir -p $(DESTDIR)/usr/bin && cp prog $(DESTDIR)/usr/bin/\\n' \"$s\" > Makefile\n";
    for (system, dir, file, content) in [("make", "code", "Makefile", make), ("cmake", "code/c", "CMakeLists.txt", cmake), ("autotools", "code", "configure", configure)] {
        if !have(&["make", "gcc"]) || system == "cmake" && !have(&["cmake"]) {
            continue;
        }
        let name = format!("{dir}/{file}");
        let g = Guest::new(&[main, (&name, content)]);
        if system == "autotools" {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(g.src().join(&name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (ok, log) = g.build(&["CC=gcc", &format!("KOVAL_SOURCE_DIR={dir}")], &[system]);
        assert!(ok, "{system}: {log}");
        assert!(Command::new(g.out().join("prog")).status().unwrap().success(), "{system}");
    }
}

/// The checkout belongs to another user than the one that builds: git still
/// reads it, and a repository inside it (a submodule).
#[test]
fn git_reads_the_checkout_of_another_owner() {
    if !have(&["git", "make"]) {
        return;
    }
    let make = "all:\n\tgit rev-parse HEAD > main.txt\n\tgit -C sub rev-parse HEAD > sub.txt\n\tprintf '#!/bin/sh\\n' > prog && chmod +x prog\n";
    let g = Guest::new(&[("Makefile", make), ("sub/a", "a")]);
    let mut heads = Vec::new();
    for dir in [g.src().join("sub"), g.src()] {
        let git = |args: &[&str]| {
            let o = Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
            assert!(o.status.success(), "{args:?}: {}", text(&o));
            String::from_utf8(o.stdout).unwrap()
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "c"]);
        heads.push(git(&["rev-parse", "HEAD"]));
    }
    // git's own switch for its tests: every repository belongs to somebody else.
    let (ok, log) = g.build(&["CC=gcc", "GIT_TEST_ASSUME_DIFFERENT_OWNER=1"], &["make"]);
    assert!(ok, "{log}");
    for (file, head) in ["sub.txt", "main.txt"].iter().zip(&heads) {
        assert_eq!(&std::fs::read_to_string(g.src().join(file)).unwrap(), head, "{file}: {log}");
    }
}

/// The three together in a real microVM (`KOVAL_TEST_FC=1`): the project is in
/// `source_dir`, sets a run path of its own and asks git for its commit in a
/// checkout that belongs to another user than the guest's root.
#[test]
fn a_project_in_a_directory_with_its_own_run_path_in_vm() {
    if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
        eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
        return;
    }
    use super::BuildBackend;
    let lookup = |k: &str| match k {
        "KOVAL_SANDBOX" => Some("direct-dev".to_string()),
        "KOVAL_FC_ROOTFS" => std::env::var(k).or_else(|_| std::env::var("KOVAL_FC_ROOTFS_C")).ok(),
        _ => std::env::var(k).ok(),
    };
    let mut cfg = crate::sandbox::Config::from_lookup(lookup).unwrap().for_backend("c").unwrap();
    let cmake = "cmake_minimum_required(VERSION 3.13)
project(t C)
set(CMAKE_INSTALL_RPATH /usr/lib)
execute_process(COMMAND git rev-parse HEAD WORKING_DIRECTORY ${CMAKE_SOURCE_DIR} OUTPUT_VARIABLE head OUTPUT_STRIP_TRAILING_WHITESPACE)
add_library(foo SHARED ../foo.c)
target_compile_definitions(foo PRIVATE HEAD=\"${head}\")
add_executable(prog main.c)
target_link_libraries(prog foo)
install(TARGETS foo prog RUNTIME DESTINATION bin LIBRARY DESTINATION lib)
";
    let g = Guest::new(&[
        ("code/CMakeLists.txt", cmake),
        ("code/main.c", "#include <stdio.h>\nconst char *foo(void); int main(void) { puts(foo()); return 0; }\n"),
        ("foo.c", "const char *foo(void) { return HEAD; }\n"),
    ]);
    let git = |args: &[&str]| text(&Command::new("git").arg("-C").arg(g.src()).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(args).output().unwrap());
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "c"]);
    let head = git(&["rev-parse", "HEAD"]);
    cfg.jobs_dir = g.root.join("jobs");
    let options = schema::BuildOptions { source_dir: Some("code".into()), ..Default::default() };
    let arguments = crate::options::arguments(Some(super::CBuildSystem::CMake), "", &options).unwrap();
    let job = crate::queue::Job {
        id: uuid::Uuid::new_v4().to_string(),
        token_id: 1,
        project: "https://example.invalid/c".into(),
        git_ref: "main".into(),
        hardware: Default::default(),
        binary: None,
        package: None,
        target: None,
        job_type: "standard".into(),
        pgo_source_job_id: None,
        cmake_args: None,
        options,
    };
    let v = crate::worker::VmJob {
        fetch: &[],
        job: &job,
        build_dir: &g.src(),
        meta_dir: &g.root.join("meta"),
        detection: &super::CDetection { system: super::CBuildSystem::CMake, binary: None, file: "CMakeLists.txt".into() }.into(),
        build_config: &Default::default(),
        rustflags: "",
        c_flags: &Default::default(),
        swarog: None,
        cmake_args: &[],
        arguments: &arguments,
        source_date_epoch: "1234567890",
        pgo_merged: None,
        hardware_json: Some("{}"),
        archive: g.root.join("a.tar.gz"),
        timeout_secs: 900,
        time_travel: None,
        ext_link: None,
        rootfs: Path::new("/nonexistent").into(),
    };
    let run = super::CBackend.run_in_vm(&cfg, &v, None, &job.id, false).unwrap_or_else(|e| panic!("{}", String::from(crate::said::Said::from(e))));
    let program = run.out_dir.join("prog");
    assert_eq!(run_path(&program), "$ORIGIN/lib:$ORIGIN/../lib:/usr/lib");
    let o = Command::new(program).env_clear().output().unwrap();
    assert_eq!(text(&o), head);
}

const FETCHING: &str = "cmake_minimum_required(VERSION 3.14)
project(t C)
include(FetchContent)
set(V 1.2)
FetchContent_Declare(Alpha URL \"https://example.com/alpha-${V}.tar.gz\" DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_Declare(beta GIT_REPOSITORY https://example.com/beta.git GIT_TAG v${V} SOURCE_SUBDIR cmake)
FetchContent_Declare(never GIT_REPOSITORY https://example.com/never.git GIT_TAG v1)
FetchContent_MakeAvailable(Alpha beta)
add_executable(prog main.c)
target_link_libraries(prog alpha beta)
install(TARGETS prog RUNTIME DESTINATION bin)
";

fn fetching_guest() -> Guest {
    let g = Guest::new(&[("CMakeLists.txt", FETCHING), ("main.c", "int alpha(void); int beta(void); int main(void) { return alpha() + beta() != 3; }\n")]);
    for (name, list, value) in [("Alpha", "", 1), ("beta", "cmake/", 2)] {
        let lower = name.to_lowercase();
        let dir = g.root.join("in/fetched").join(name);
        std::fs::create_dir_all(dir.join(list)).unwrap();
        std::fs::write(dir.join("x.c"), format!("int {lower}(void) {{ return {value}; }}\n")).unwrap();
        let up = if list.is_empty() { "" } else { "../" };
        std::fs::write(dir.join(list).join("CMakeLists.txt"), format!("add_library({lower} STATIC {up}x.c)\n")).unwrap();
    }
    g
}

/// The host's arguments, with the paths of this test's guest.
fn fetch_args(g: &Guest, names: &[&str]) -> Vec<String> {
    let sources: Vec<_> = names.iter().map(|n| schema::plan::FetchedSource { name: n.to_string(), ..Default::default() }).collect();
    let args = crate::fetched::cmake_args(&sources).into_iter().map(|a| a.replace("/run/", &format!("{}/", g.root.display())));
    std::iter::once("cmake".to_string()).chain(args).collect()
}

/// CMake takes the fetched sources without a change to the project.
#[test]
fn cmake_builds_with_the_sources_the_host_fetched() {
    if !have(&["cmake", "make", "gcc"]) {
        return;
    }
    let g = fetching_guest();
    let args = fetch_args(&g, &["Alpha", "beta"]);
    let (ok, log) = g.build(&[], &args.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(ok, "{log}");
    assert!(Command::new(g.out().join("prog")).status().unwrap().success());
    assert!(!g.out().join(".koval-downloads").exists(), "only a failed build is looked at");
}

/// A build that wanted to download fails as before, and says what it wanted,
/// with the variables as CMake works them out.
#[test]
fn a_failed_cmake_build_names_its_downloads() {
    if !have(&["cmake", "make", "gcc"]) {
        return;
    }
    // Nothing named; and one of two.
    for (named, want) in [(&[][..], &["Alpha", "beta"][..]), (&["Alpha"], &["Alpha", "beta"])] {
        let g = fetching_guest();
        let mut args = fetch_args(&g, named);
        // No network in this test either.
        args.push("-DFETCHCONTENT_FULLY_DISCONNECTED=ON".to_string());
        let (ok, log) = g.build(&[], &args.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(!ok && log.contains("looking for sources"), "{log}");
        let meta = g.root.join("meta");
        crate::suggest::note_downloads(&meta, &g.out());
        let note: serde_json::Value = serde_json::from_slice(&std::fs::read(meta.join("suggest.json")).unwrap()).unwrap();
        let names: Vec<&str> = note["downloads"].as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
        assert_eq!(names, want, "{named:?} {note}");
        let alpha = &note["downloads"][0];
        assert_eq!((alpha["url"].as_str(), alpha["problem"].as_str(), alpha["file"].as_str(), alpha["line"].as_u64()), (Some("https://example.com/alpha-1.2.tar.gz"), Some("no_digest"), Some("CMakeLists.txt"), Some(5)), "{note}");
        let beta = &note["downloads"][1];
        assert_eq!((beta["git_ref"].as_str(), beta["problem"].as_str()), (Some("v1.2"), Some("no_commit")), "{note}");
    }
    // A project that downloads nothing is not looked at a second time.
    let g = Guest::new(&[("CMakeLists.txt", "cmake_minimum_required(VERSION 3.14)\nproject(t C)\nmessage(FATAL_ERROR no)\n")]);
    let (ok, log) = g.build(&[], &["cmake"]);
    assert!(!ok && !log.contains("looking for sources") && !g.out().join(".koval-downloads").exists(), "{log}");
}

/// A 32-bit build looks for headers in the sysroot, the project and the
/// fetched sources. (Stand-ins for the image's 32-bit files.)
#[test]
fn a_32_bit_cmake_build_finds_files_of_fetched_sources() {
    if !have(&["cmake", "make", "gcc", "setarch"]) {
        return;
    }
    let g = Guest::new(&[(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.14)\nproject(t NONE)\nfind_path(H only.h PATHS ${WHERE})\nif(NOT H)\n  message(FATAL_ERROR \"only.h not found\")\nendif()\ninstall(FILES ${H}/only.h DESTINATION include)\n",
    )]);
    let i686 = g.root.join("koval/i686");
    for (name, text) in [
        ("bin/gcc", ""),
        ("sysroot/usr/include/stdio.h", ""),
        ("toolchain.cmake", "set(CMAKE_FIND_ROOT_PATH /nonexistent)\nset(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)\n"),
    ] {
        let p = i686.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let lib = g.root.join("in/fetched/lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("only.h"), "").unwrap();
    let wanted = format!("-DWHERE={}", lib.display());
    let fetched = format!("KOVAL_FETCHED_DIR={}", g.root.join("in/fetched").display());
    let (ok, log) = g.build(&["KOVAL_C_TARGET=i686-unknown-linux-gnu", &fetched], &["cmake", &wanted]);
    assert!(ok, "{log}");
    assert!(g.out().join("include/only.h").is_file(), "{log}");
}

/// Which "as" a SWARog build finds first depends on the target alone, not on a
/// variable of the project that happens to be named like one of the script's.
#[test]
fn a_variable_of_the_project_does_not_choose_the_assembler() {
    if !have(&["make", "gcc"]) {
        return;
    }
    let g = Guest::new(&[("Makefile", "prog:\n\tcommand -v as > prog\n\techo $$I686 >> prog\n\tchmod +x prog\n")]);
    let tools = g.root.join("koval/swarog");
    std::fs::create_dir_all(tools.join("as")).unwrap();
    std::fs::write(tools.join("SWARogLower-llvm19.so"), "").unwrap();
    std::fs::write(tools.join("as/as"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(tools.join("as/as"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let gcc = text(&Command::new("sh").args(["-c", "command -v gcc g++ || true"]).env("PATH", PATH).output().unwrap());
    let gcc = gcc.lines().next().unwrap().to_string();
    let (ok, log) = g.build(&[&format!("CC={gcc}"), &format!("CXX={gcc}"), "KOVAL_SWAROG=1", "I686=1"], &["make"]);
    assert!(ok, "{log}");
    assert_eq!(std::fs::read_to_string(g.out().join("prog")).unwrap(), format!("{}\n1\n", tools.join("as/as").display()), "{log}");
}

/// `[[fetch]]` from the table to the program, as a job does it, for every
/// build system and for 32-bit: fetched on the host, on the input disk, found
/// by the build.
#[test]
fn every_build_system_finds_a_fetched_source_in_vm() {
    if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
        eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
        return;
    }
    let lookup = |k: &str| match k {
        "KOVAL_SANDBOX" => Some("direct-dev".to_string()),
        "KOVAL_FC_ROOTFS" => std::env::var(k).or_else(|_| std::env::var("KOVAL_FC_ROOTFS_C")).ok(),
        _ => std::env::var(k).ok(),
    };
    let mut cfg = crate::sandbox::Config::from_lookup(lookup).unwrap().for_backend("c").unwrap();
    let lib = Guest::new(&[
        ("CMakeLists.txt", "add_library(lib STATIC lib.c)\n"),
        ("lib.c", "#include \"lib.h\"\nint lib(void) { return LIB; }\n"),
        ("lib.h", "#define LIB 7\nint lib(void);\n"),
    ]);
    let git = |args: &[&str]| {
        let o = Command::new("git").arg("-C").arg(lib.src()).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
        text(&o).trim().to_string()
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "c"]);
    let url = format!("https://fetched.invalid/{}", uuid::Uuid::new_v4());
    crate::worker::test_remotes::serve(&url, &lib.src());
    let fetch = crate::fetched::parse(&format!("[[fetch]]\nname = \"lib\"\ngit = \"{url}\"\ncommit = \"{}\"\n", git(&["rev-parse", "HEAD"]))).unwrap();

    let make = "prog: main.c\n\t$(CC) $(CFLAGS) -I$(KOVAL_FETCHED_DIR)/lib -o prog main.c $(KOVAL_FETCHED_DIR)/lib/lib.c\ninstall: prog\n\tmkdir -p $(DESTDIR)/usr/bin && cp prog $(DESTDIR)/usr/bin/\n";
    // find_path: a 32-bit build looks only where its toolchain file permits.
    let cmake = "cmake_minimum_required(VERSION 3.14)\nproject(t C)\ninclude(FetchContent)\nFetchContent_Declare(lib GIT_REPOSITORY https://example.com/lib GIT_TAG v1)\nFetchContent_MakeAvailable(lib)\n\
        find_path(H lib.h PATHS ${lib_SOURCE_DIR} REQUIRED)\nadd_executable(prog main.c)\ntarget_include_directories(prog PRIVATE ${H})\ntarget_link_libraries(prog lib)\ninstall(TARGETS prog RUNTIME DESTINATION bin)\n";
    let configure = format!("#!/bin/sh\n[ -f \"$KOVAL_FETCHED_DIR/lib/lib.c\" ] || exit 1\ncp \"$(dirname \"$0\")/main.c\" .\ncat > Makefile <<'END'\n{make}END\n");
    use super::CBuildSystem::{Autotools, CMake, Make};
    for (system, file, content) in [(Make, "Makefile", make), (Autotools, "configure", configure.as_str()), (CMake, "CMakeLists.txt", cmake)] {
        for target in [None, Some(crate::ctarget::I686)] {
            let g = Guest::new(&[(file, content), ("main.c", "#include \"lib.h\"\nint main(void) { return lib() == LIB ? 0 : 1; }\n")]);
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(g.src().join(file), mode).unwrap();
            cfg.jobs_dir = g.root.join("jobs");
            let job = crate::queue::Job {
                id: uuid::Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/c".into(),
                git_ref: "main".into(),
                hardware: Default::default(),
                binary: None,
                package: None,
                target: target.map(str::to_string),
                job_type: "standard".into(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let v = crate::worker::VmJob {
                fetch: &fetch,
                job: &job,
                build_dir: &g.src(),
                meta_dir: &g.root.join("meta"),
                detection: &super::CDetection { system, binary: None, file: file.into() }.into(),
                build_config: &Default::default(),
                rustflags: "",
                c_flags: &Default::default(),
                swarog: None,
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1234567890",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: g.root.join("a.tar.gz"),
                timeout_secs: 600,
                time_travel: None,
                ext_link: None,
                rootfs: Path::new("/nonexistent").into(),
            };
            let (archive, ..) = crate::worker::build_in_vm(&cfg, &v).unwrap_or_else(|e| panic!("{file} {target:?}: {e:?}"));
            assert!(Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&g.root).status().unwrap().success());
            let program = std::fs::read(g.root.join("prog")).unwrap();
            assert_eq!(program[4], if target.is_some() { 1 } else { 2 }, "{file} {target:?}: ELF class");
            // This machine may have no 32-bit C library.
            if target.is_none() {
                assert!(Command::new(g.root.join("prog")).env_clear().status().unwrap().success(), "{file}");
            }
            eprintln!("built in the VM: {file} {target:?}");
        }
    }
}

/// What `guest-build-c.sh` asks of Meson, with the stand-in of
/// `tests/stand-in-meson`, which takes nothing else: the decisions of KOVAL,
/// the options as words of their own, compilers and flags by the environment.
/// That Meson itself understands it is for a build with the real block.
#[test]
fn a_meson_project_is_configured_built_and_installed() {
    if !have(&["gcc", "readelf", "python3"]) {
        return;
    }
    let meson = "project('t', 'c')\nexecutable('prog', 'main.c', install : true)\n";
    let main = "#include <stdio.h>\nint main(void) { printf(\"%d %d\\n\", OPT_answer, LEVEL); return 0; }\n";
    let new = || Guest::new(&[("code/meson.build", meson), ("code/meson_options.txt", "option('answer', type : 'string', value : '1')\n"), ("code/main.c", main)]);
    let g = new();
    let (ok, log) = g.build(&["CC=gcc", "KOVAL_SOURCE_DIR=code"], &["meson"]);
    assert!(!ok && log.contains("has no meson: a Meson project needs the block meson"), "{log}");

    let g = new();
    let tools = g.root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stand-in-meson"), tools.join("meson")).unwrap();
    std::os::unix::fs::symlink("/bin/false", tools.join("ninja")).unwrap();
    let path = format!("PATH={}:{PATH}", tools.display());
    let (ok, log) = g.build(
        &[&path, "STAND_IN_WITHOUT_NINJA=1", "CC=gcc", "CFLAGS=-mavx -DLEVEL=3", "LDFLAGS=-Wl,--defsym=koval_marker=0x42", "KOVAL_SOURCE_DIR=code"],
        &["meson", "-Danswer=42"],
    );
    assert!(ok, "{log}");
    let file = g.out().join("prog");
    assert_eq!(run_path(&file), "$ORIGIN/lib:$ORIGIN/../lib");
    assert_eq!(text(&Command::new(&file).output().unwrap()), "42 3\n");
    assert!(std::fs::read(&file).unwrap().windows(12).any(|w| w == b"koval_marker"));
}
