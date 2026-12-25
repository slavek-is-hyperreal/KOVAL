//! `guest-build-c.sh` without a VM, with this machine's cmake, make, cc and git.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCRIPT: &str = include_str!("../../../../plugins/c/guest-build-c.sh");

fn have(tools: &[&str]) -> bool {
    let missing: Vec<_> = tools.iter().filter(|t| !Command::new(t).arg("--version").output().is_ok_and(|o| o.status.success())).collect();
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
        let script = SCRIPT.replace("/run/", &format!("{}/", self.root.display())).replace("/etc/profile.d/", "/nonexistent/");
        std::fs::write(self.root.join("build.sh"), script).unwrap();
        let o = Command::new("bash").arg(self.root.join("build.sh")).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", self.root.join("in")).env("OUT", self.out()).output().unwrap();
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
