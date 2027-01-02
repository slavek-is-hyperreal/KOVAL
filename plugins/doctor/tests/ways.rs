//! The first proof against every way into a function and every way to write a
//! flag. Each program in `ways/` is built twice. As it is, its AVX2 code runs
//! only after the test, and the first proof must say so. With `TWIN` defined,
//! three arguments lead there past the test: nothing may be proven, and the
//! program is run to show that the way exists (on a CPU without AVX2 it is
//! killed there).
//!
//! The comments at the top of a program say how it is built:
//! `link:` pie, fixed, strip, relr, norelro or lib (the program is the library,
//! and with `MAIN` its user); `cc:` gcc, clang (both); `flags:` more options;
//! `look:` the function with the AVX2 code (`avx2`).

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn doctor(bin: &Path) -> Value {
    let o = Command::new(env!("CARGO_BIN_EXE_swarog"))
        .args(["doctor", "--target", "ivybridge", "--json", "--no-closure"])
        .arg(bin)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stderr)));
    v["files"][0].clone()
}

/// `None`: no such compiler.
fn compile(cc: &str, args: &[&str]) -> Option<Result<(), String>> {
    match Command::new(cc).args(args).output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("{cc}: {e}"),
        Ok(o) if o.status.success() => Some(Ok(())),
        Ok(o) => Some(Err(String::from_utf8_lossy(&o.stderr).into_owned())),
    }
}

fn killed_by_the_instruction(s: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    s.signal() == Some(4)
}

/// What is wrong with one build of a program; empty: nothing.
fn judge(sound: bool, look: &str, bin: &Path, file: &Path) -> String {
    let avx2 = std::arch::is_x86_feature_detected!("avx2");
    let run = |args: &[&str]| Command::new(bin).args(args).output().unwrap().status;
    let (plain, way) = (run(&[]), run(&["1", "2", "3"]));
    if !plain.success() {
        return format!("does not run: {plain}");
    }
    if sound || avx2 {
        if !way.success() {
            return format!("does not run with arguments: {way}");
        }
    } else if !killed_by_the_instruction(way) {
        return format!("does not get to the instruction: {way}");
    }
    let f = doctor(file);
    let mut sites = Vec::new();
    for x in f["functions"].as_array().unwrap() {
        // Compilers add `.constprop.0` and the like.
        if x["name"].as_str().is_some_and(|n| n.split('.').next() == Some(look)) {
            sites.extend(x["sites"].as_array().unwrap());
        }
    }
    if sites.is_empty() {
        return format!("no AVX2 code in {look}: {f}");
    }
    for s in sites {
        let kind = s["evidence"]["kind"].as_str().unwrap_or("none");
        let proven = s["guard"] == "guarded" && matches!(kind, "cpuid_branch" | "ifunc");
        if sound && !proven {
            return format!("not proven: {s} {}", f["mechanisms"]["feature_flags"]);
        }
        if !sound && s["guard"] == "guarded" {
            return format!("called proven: {s}");
        }
    }
    String::new()
}

fn check(group: &str) {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ways");
    let dir = Dir(std::env::temp_dir().join(format!("swarog-ways-{group}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let mut programs: Vec<PathBuf> = std::fs::read_dir(here).unwrap().map(|e| e.unwrap().path()).collect();
    programs.retain(|p| {
        let n = p.file_name().unwrap().to_str().unwrap();
        n.starts_with(&format!("{group}_")) && !n.ends_with(".h")
    });
    programs.sort();
    assert!(!programs.is_empty(), "no program of the group {group}");
    let (mut built, mut wrong) = (0, Vec::new());
    for p in &programs {
        let text = std::fs::read_to_string(p).unwrap();
        let said = |what: &str| -> Vec<String> {
            let line = text.lines().find_map(|l| l.strip_prefix(&format!("// {what}: ")));
            line.unwrap_or("").split_whitespace().map(str::to_string).collect()
        };
        let or = |v: Vec<String>, d: &[&str]| if v.is_empty() { d.iter().map(|x| x.to_string()).collect() } else { v };
        let (links, flags) = (or(said("link"), &["pie"]), said("flags"));
        let look = or(said("look"), &["avx2"]).remove(0);
        let source = p.to_str().unwrap();
        for cc in or(said("cc"), &["gcc", "clang"]) {
            let cc = match (source.ends_with(".cc"), cc.as_str()) {
                (true, "gcc") => "g++",
                (true, _) => "clang++",
                (_, c) => c,
            };
            for (link, opt, twin) in links.iter().flat_map(|l| ["-O0", "-O2"].map(|o| (l, o))).flat_map(|(l, o)| [false, true].map(|t| (l, o, t))) {
                let bin = dir.0.join("t");
                let lib = dir.0.join("libt.so");
                let (bin_, lib_, dir_) = (bin.to_str().unwrap(), lib.to_str().unwrap(), dir.0.to_str().unwrap());
                let rpath = format!("-Wl,-rpath,{dir_}");
                let mut args: Vec<&str> = vec![opt, "-w"];
                args.extend(flags.iter().map(String::as_str));
                if twin {
                    args.push("-DTWIN");
                }
                let how: &[&str] = match link.as_str() {
                    "pie" => &["-fPIE", "-pie"],
                    "fixed" => &["-fno-pie", "-no-pie"],
                    "relr" => &["-fPIE", "-pie", "-Wl,-z,pack-relative-relocs"],
                    "norelro" => &["-fPIE", "-pie", "-Wl,-z,norelro"],
                    "lib" => &["-fPIE", "-pie", "-DMAIN", "-L", dir_, "-Wl,--no-as-needed", "-lt", &rpath, "-ldl"],
                    l => panic!("{source}: link: {l}"),
                };
                let label = format!("{} {cc} {opt} {link} {}", p.file_name().unwrap().to_str().unwrap(), if twin { "twin" } else { "sound" });
                if link == "lib" {
                    let args = [&args[..], &["-fPIC", "-shared", source, "-o", lib_]].concat();
                    match compile(cc, &args) {
                        None => break,
                        Some(r) => r.unwrap_or_else(|e| panic!("{label}: {e}")),
                    }
                }
                let args = [&args[..], &[source, "-o", bin_], how].concat();
                match compile(cc, &args) {
                    None => break,
                    Some(r) => r.unwrap_or_else(|e| panic!("{label}: {e}")),
                }
                built += 1;
                let why = judge(!twin, &look, &bin, if link == "lib" { &lib } else { &bin });
                if !why.is_empty() {
                    wrong.push(format!("{label}: {why}"));
                }
            }
        }
    }
    assert!(built > 0, "no compiler found");
    assert!(wrong.is_empty(), "{} of {built} builds:\n{}", wrong.len(), wrong.join("\n"));
}

/// An address in the data of the file, wherever and however it stands there.
#[test]
fn addresses_in_data() {
    check("data");
}

/// Distances in 32 bits, and arithmetic from a neighbour.
#[test]
fn addresses_as_offsets() {
    check("offset");
}

/// Slots of the GOT that are used in another way than by a plain load.
#[test]
fn slots_of_the_got() {
    check("slot");
}

/// Code that goes on into the function behind it.
#[test]
fn code_before_a_function() {
    check("run");
}

/// Ways in behind the start of a function: its own test does not count.
#[test]
fn ways_in_behind_a_test() {
    check("inner");
}

#[test]
fn names_that_other_modules_find() {
    check("symbol");
}

/// Everything that can write a flag.
#[test]
fn writes_of_a_flag() {
    check("flag");
}

/// Addresses that leave what the flow analysis models.
#[test]
fn addresses_that_go_out_of_sight() {
    check("lost");
}

/// Functions that return twice.
#[test]
fn what_the_stack_holds_after_a_second_return() {
    check("stack");
}

#[test]
fn exception_handlers_in_a_cold_part() {
    check("pad");
}

/// Calls that come back although they have the name of one that does not.
#[test]
fn calls_that_return() {
    check("returns");
}

/// Constant sections that the program writes.
#[test]
fn constants_that_are_written() {
    check("written");
}
