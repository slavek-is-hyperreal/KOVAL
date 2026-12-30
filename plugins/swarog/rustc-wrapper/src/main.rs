// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//! `RUSTC_WRAPPER` of Koval's Rust guest image (design:
//! `plugins/swarog/docs/koval-integration.md`, "Rust builds").
//!
//! Cargo runs `<wrapper> <rustc> <args...>` for every rustc invocation. For a
//! crate compiled to machine code for the target the wrapper adds
//!
//! ```text
//! RUSTC_BOOTSTRAP=<crate name> rustc ... -Z llvm-plugins=<plugin> -Z allow-features=
//! ```
//!
//! and everything else (build scripts, proc-macros, version and feature
//! queries, metadata-only probes) runs exactly as on the stable compiler.
//! `RUSTC_BOOTSTRAP` names one crate, never `1`, and the empty
//! `-Z allow-features=` keeps `#![feature]` refused in that crate as well.
//!
//! The settings of the pass come only from the read-only control disk written
//! by the host. The environment is not trusted for them: a dependency's build
//! script can set any variable for its own crate (`cargo:rustc-env=`).
//!
//! The same program under the name `as` (first on `PATH` in a SWARog build)
//! starts `swarog-as` for the assembly that build scripts compile: gcc runs
//! `as` for every file (`plugins/swarog/docs/assembly.md`). It hands on the
//! arguments unchanged and gives the settings in the same way.
//!
//! Every refusal prints a line starting with `swarog: `, which the server
//! reports as `KV-B0003`.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{exit, Command};

/// The image's rustc and plugin; the image build compiles the real paths in.
const IMAGE_RUSTC: Option<&str> = option_env!("KOVAL_IMAGE_RUSTC");
const IMAGE_PLUGIN: Option<&str> = option_env!("KOVAL_IMAGE_PLUGIN");
/// The image's `swarog-as`, compiled in as well.
const IMAGE_AS: Option<&str> = option_env!("KOVAL_IMAGE_AS");
/// `KEY=VALUE\0...`, written by the host (read-only control disk).
const CONFIG: &str = "/run/ctl/env";
/// Directory of the per-module reports (created by `guest-build-rust.sh`).
const REPORT_DIR: &str = "/run/in/swarog-report";

/// Variables of the pass that the control disk may set.
const CONFIG_KEYS: [&str; 4] = ["SWAROG_TARGET_CPU", "SWAROG_TARGET_FEATURES", "SWAROG_ALLOW", "SWAROG_X87"];

/// What to do with one rustc invocation.
#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// Run rustc unchanged.
    Plain,
    /// Load the plugin for this crate (the exact `--crate-name` value).
    Plugin { crate_name: String },
    /// Do not run rustc at all.
    Refuse(String),
}

/// The parts of a rustc command line the decision depends on.
#[derive(Debug, Default)]
struct Invocation {
    crate_name: Option<OsString>,
    has_target: bool,
    emits_code: bool,
    proc_macro: bool,
    unstable_option: Option<OsString>,
    no_prepopulate: bool,
    incremental: bool,
}

/// Value of an option in any of its spellings: `--name value`, `--name=value`,
/// `-Cvalue`. `next` is consumed only for the first form.
fn option_value(arg: &OsStr, next: Option<&OsString>, long: &str, short: Option<&str>) -> Option<(OsString, usize)> {
    let a = arg.as_bytes();
    if a == long.as_bytes() || short.is_some_and(|s| a == s.as_bytes()) {
        return Some((next.cloned().unwrap_or_default(), 2));
    }
    if let Some(v) = a.strip_prefix(long.as_bytes()).and_then(|r| r.strip_prefix(b"=")) {
        return Some((OsStr::from_bytes(v).to_os_string(), 1));
    }
    match short {
        Some(s) => a.strip_prefix(s.as_bytes()).map(|v| (OsStr::from_bytes(v).to_os_string(), 1)),
        None => None,
    }
}

fn is_codegen_key(value: &OsStr, key: &str) -> bool {
    // rustc accepts `-` and `_` in codegen option names.
    let v: Vec<u8> = value.as_bytes().iter().map(|b| if *b == b'_' { b'-' } else { *b }).collect();
    v.strip_prefix(key.as_bytes()).is_some_and(|r| r.is_empty() || r[0] == b'=')
}

fn parse(args: &[OsString]) -> Invocation {
    let mut inv = Invocation::default();
    let mut i = 0;
    while i < args.len() {
        let (a, next) = (args[i].as_os_str(), args.get(i + 1));
        let mut used = 1;
        if let Some((v, n)) = option_value(a, next, "--crate-name", None) {
            inv.crate_name = Some(v);
            used = n;
        } else if let Some((_, n)) = option_value(a, next, "--target", None) {
            inv.has_target = true;
            used = n;
        } else if let Some((v, n)) = option_value(a, next, "--emit", None) {
            inv.emits_code |= v
                .as_bytes()
                .split(|b| *b == b',')
                .map(|k| k.split(|b| *b == b'=').next().unwrap_or(k))
                .any(|k| matches!(k, b"link" | b"obj" | b"asm"));
            used = n;
        } else if let Some((v, n)) = option_value(a, next, "--crate-type", None) {
            inv.proc_macro |= v.as_bytes().split(|b| *b == b',').any(|t| t == b"proc-macro");
            used = n;
        } else if let Some((v, n)) = option_value(a, next, "--codegen", Some("-C")) {
            inv.no_prepopulate |= is_codegen_key(&v, "no-prepopulate-passes");
            inv.incremental |= is_codegen_key(&v, "incremental");
            used = n;
        } else if a.as_bytes().starts_with(b"-Z") {
            inv.unstable_option = Some(if a.len() == 2 { next.cloned().unwrap_or_default() } else { a.to_os_string() });
            used = if a.len() == 2 { 2 } else { 1 };
        }
        i += used;
    }
    inv
}

/// Decides from the full argument list (argument files already expanded).
///
/// The essential condition is `--target`: the server always builds with
/// `cargo build --target <triple>`, and cargo then passes `--target` to rustc
/// for target crates only, never for build scripts and proc-macros (with or
/// without dependencies of their own), which run in the guest during the
/// build.
fn decide(args: &[OsString]) -> Decision {
    let inv = parse(args);
    let Some(name) = &inv.crate_name else { return Decision::Plain };
    if !inv.has_target || inv.proc_macro || !inv.emits_code {
        return Decision::Plain;
    }
    // Cargo never passes a name with '-' (it maps it to '_'), and rustc
    // refuses one. The value also becomes RUSTC_BOOTSTRAP, where a comma
    // would name several crates.
    let name = match name.to_str() {
        Some(n) if !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_') => n.to_string(),
        _ => return Decision::Refuse(format!("invalid crate name {:?}", name)),
    };
    // `1` would be the global switch. As a crate name rustc reads it the same
    // way, so it gets no special meaning here: refuse it.
    if name == "1" {
        return Decision::Refuse("a crate named \"1\" cannot be built with SWARog".to_string());
    }
    if let Some(z) = &inv.unstable_option {
        return Decision::Refuse(format!("crate {}: unstable option -Z {:?} is not allowed (the toolchain is stable)", name, z));
    }
    if inv.no_prepopulate {
        return Decision::Refuse(format!("crate {}: -C no-prepopulate-passes disables LLVM pass plugins; remove it", name));
    }
    Decision::Plugin { crate_name: name }
}

/// Removes `-C incremental=...`: the pass's settings are not part of rustc's
/// incremental hash, so a reused object could be one for another target.
fn strip_incremental(args: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        match option_value(&args[i], args.get(i + 1), "--codegen", Some("-C")) {
            Some((v, n)) => {
                if !is_codegen_key(&v, "incremental") {
                    out.extend(args[i..(i + n).min(args.len())].iter().cloned());
                }
                i += n;
            }
            None => {
                out.push(args[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// Replaces `@file` arguments by the file's lines (cargo uses them when the
/// command line would be too long). Only for the decision: rustc itself gets
/// the original arguments.
fn expand_arg_files(args: &[OsString], read: impl Fn(&OsStr) -> std::io::Result<Vec<u8>>) -> Result<Vec<OsString>, String> {
    let mut out = Vec::new();
    for a in args {
        match a.as_bytes().strip_prefix(b"@") {
            Some(path) => {
                let path = OsStr::from_bytes(path);
                let text = read(path).map_err(|e| format!("cannot read the argument file {:?}: {}", path, e))?;
                let text = text.strip_suffix(b"\n").unwrap_or(&text);
                out.extend(text.split(|b| *b == b'\n').map(|l| OsString::from_vec(l.strip_suffix(b"\r").unwrap_or(l).to_vec())));
            }
            None => out.push(a.clone()),
        }
    }
    Ok(out)
}

/// The pass's settings from the control disk: known keys only, no shell.
fn parse_config(text: &[u8]) -> Result<Vec<(&'static str, String)>, String> {
    let mut enabled = false;
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for kv in text.split(|b| *b == 0) {
        let Some(eq) = kv.iter().position(|b| *b == b'=') else { continue };
        let (k, v) = (&kv[..eq], &kv[eq + 1..]);
        if k == b"KOVAL_SWAROG" {
            enabled = v == b"1";
        }
        if let Some(key) = CONFIG_KEYS.iter().find(|c| c.as_bytes() == k) {
            let v = std::str::from_utf8(v).map_err(|_| format!("{} is not UTF-8", key))?;
            if out.iter().any(|(o, _)| o == key) {
                return Err(format!("{} is set twice", key));
            }
            out.push((key, v.to_string()));
        }
    }
    if !enabled {
        return Err("KOVAL_SWAROG is not set".to_string());
    }
    if !CONFIG_KEYS[..2].iter().all(|k| out.iter().any(|(o, v)| o == k && !v.is_empty())) {
        return Err("no target CPU or features".to_string());
    }
    Ok(out)
}

/// The rustc command to run: arguments and the variables to set. All
/// inherited `SWAROG_*` and `RUSTC_BOOTSTRAP` are removed first in any case.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    args: Vec<OsString>,
    set: Vec<(&'static str, String)>,
}

fn plan(
    args: &[OsString],
    plugin: &str,
    read_file: impl Fn(&OsStr) -> std::io::Result<Vec<u8>>,
    config: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Plan, String> {
    let all = expand_arg_files(args, read_file)?;
    let crate_name = match decide(&all) {
        Decision::Plain => return Ok(Plan { args: args.to_vec(), set: Vec::new() }),
        Decision::Refuse(why) => return Err(why),
        Decision::Plugin { crate_name } => crate_name,
    };
    let mut out = strip_incremental(args);
    // Incremental is off in the build (CARGO_INCREMENTAL=0); one hidden in an
    // argument file cannot be removed from there.
    if all.len() != args.len() && parse(&all).incremental && !parse(args).incremental {
        return Err(format!("crate {}: incremental compilation is not supported", crate_name));
    }
    out.push("-Z".into());
    out.push(format!("llvm-plugins={}", plugin).into());
    out.push("-Z".into());
    out.push("allow-features=".into());
    let mut set = parse_config(&config()?).map_err(|e| format!("bad settings on the control disk: {}", e))?;
    set.push(("SWAROG_REPORT", REPORT_DIR.to_string()));
    set.push(("RUSTC_BOOTSTRAP", crate_name));
    Ok(Plan { args: out, set })
}

/// The compiler cargo passes must be the image's: `build.rustc` or a
/// workspace wrapper of the project would otherwise sit between us and rustc.
fn check_rustc(given: &OsStr, image: &str) -> Result<(), String> {
    let same = given == OsStr::new(image)
        || matches!((std::fs::canonicalize(given), std::fs::canonicalize(image)), (Ok(a), Ok(b)) if a == b);
    if same {
        return Ok(());
    }
    Err(format!("the project replaces the compiler ({:?} instead of {}); remove build.rustc and rustc-workspace-wrapper from .cargo/config.toml", given, image))
}

fn inherited_to_remove(keys: impl Iterator<Item = OsString>) -> Vec<OsString> {
    keys.filter(|k| k == "RUSTC_BOOTSTRAP" || k.as_bytes().starts_with(b"SWAROG_")).collect()
}

/// Whether we were started as an assembler: `as`, or `x86_64-linux-gnu-as`.
fn is_assembler(program: &OsStr) -> bool {
    let name = Path::new(program).file_name().unwrap_or_default().as_bytes();
    name == b"as" || name.ends_with(b"-as")
}

/// The settings of `swarog-as`. Every inherited `SWAROG_*` is removed first:
/// `[env]` in the project's `.cargo/config.toml` reaches build scripts, and
/// some of these variables choose which assembler runs or turn the work off.
fn assembler_settings(config: &[u8]) -> Result<Vec<(&'static str, String)>, String> {
    let mut set = parse_config(config).map_err(|e| format!("bad settings on the control disk: {}", e))?;
    set.push(("SWAROG_REPORT", REPORT_DIR.to_string()));
    Ok(set)
}

fn run_assembler() -> Result<(), String> {
    let assembler = IMAGE_AS.ok_or("this wrapper was built without the image's paths")?;
    let set = assembler_settings(&std::fs::read(CONFIG).map_err(|e| format!("{}: {}", CONFIG, e))?)?;
    let mut cmd = Command::new(assembler);
    cmd.args(std::env::args_os().skip(1));
    for k in inherited_to_remove(std::env::vars_os().map(|(k, _)| k)) {
        cmd.env_remove(k);
    }
    cmd.envs(set);
    Err(format!("cannot run {}: {}", assembler, cmd.exec()))
}

fn run() -> Result<(), String> {
    if std::env::args_os().next().is_some_and(|p| is_assembler(&p)) {
        return run_assembler();
    }
    let (Some(rustc), Some(plugin)) = (IMAGE_RUSTC, IMAGE_PLUGIN) else {
        return Err("this wrapper was built without the image's paths".to_string());
    };
    let mut argv = std::env::args_os().skip(1);
    check_rustc(&argv.next().ok_or("usage: <wrapper> <rustc> <args...>")?, rustc)?;
    let args: Vec<OsString> = argv.collect();
    let p = plan(&args, plugin, |f| std::fs::read(f), || std::fs::read(CONFIG).map_err(|e| format!("{}: {}", CONFIG, e)))?;
    let mut cmd = Command::new(rustc);
    cmd.args(&p.args);
    for k in inherited_to_remove(std::env::vars_os().map(|(k, _)| k)) {
        cmd.env_remove(k);
    }
    cmd.envs(p.set);
    Err(format!("cannot run {}: {}", rustc, cmd.exec()))
}

fn main() {
    if let Err(e) = run() {
        eprintln!("swarog: {}", e);
        exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Vec<OsString> {
        s.split_whitespace().map(OsString::from).collect()
    }

    /// A target library as cargo compiles it, `%` standing for extra arguments.
    const LIB: &str = "--crate-name demo --edition=2021 src/lib.rs --error-format=json --crate-type lib \
        --emit=dep-info,metadata,link -C opt-level=3 -C metadata=0123 -C extra-filename=-0123 --out-dir /t";
    const CONF: &[u8] = b"CARGO_INCREMENTAL=0\0KOVAL_SWAROG=1\0MY=x\0SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=+avx\0";

    fn target(extra: &str) -> Vec<OsString> {
        os(&format!("{} --target x86_64-unknown-linux-gnu {}", LIB, extra))
    }

    fn plan_of(args: &[OsString]) -> Result<Plan, String> {
        plan(args, "/p.so", |_| Err(std::io::ErrorKind::NotFound.into()), || Ok(CONF.to_vec()))
    }

    fn plugin(name: &str) -> Decision {
        Decision::Plugin { crate_name: name.to_string() }
    }

    #[test]
    fn target_crate_gets_the_plugin_scoped_to_its_name() {
        let args = target("");
        assert_eq!(decide(&args), plugin("demo"));
        let p = plan_of(&args).unwrap();
        assert_eq!(p.args[..args.len()], args[..], "the original arguments stay first and unchanged");
        assert_eq!(p.args[args.len()..], os("-Z llvm-plugins=/p.so -Z allow-features="));
        let set: std::collections::BTreeMap<_, _> = p.set.into_iter().collect();
        assert_eq!(set["RUSTC_BOOTSTRAP"], "demo");
        assert_eq!(set["SWAROG_TARGET_CPU"], "x86-64");
        assert_eq!(set["SWAROG_TARGET_FEATURES"], "+avx");
        assert_eq!(set["SWAROG_REPORT"], REPORT_DIR);
        assert!(!set.contains_key("SWAROG_ALLOW") && !set.contains_key("MY"));
        // --target=<t> and --crate-name=<n> spellings
        let joined = os("--crate-name=demo src/main.rs --crate-type=bin --emit=link --target=x86_64-unknown-linux-gnu");
        assert_eq!(decide(&joined), plugin("demo"));
    }

    /// The same crate without `--target`: a dependency of a build script or a
    /// proc-macro. Nothing but the missing `--target` tells it apart.
    #[test]
    fn host_crate_without_target_is_left_alone() {
        let args = os(LIB);
        assert_eq!(decide(&args), Decision::Plain);
        assert_eq!(plan_of(&args).unwrap(), Plan { args, set: vec![] });
    }

    #[test]
    fn build_script_is_left_alone() {
        let args = os("--crate-name build_script_build --edition=2021 build.rs --crate-type bin --emit=dep-info,link \
            -C embed-bitcode=no -C metadata=1 -C extra-filename=-1 --out-dir /t/build/demo-1");
        assert_eq!(decide(&args), Decision::Plain);
        // An ordinary target library whose name looks like a build script's is
        // still a target crate.
        let lib = os("--crate-name build_script_utils src/lib.rs --crate-type lib --emit=metadata,link --target x86_64-unknown-linux-gnu");
        assert_eq!(decide(&lib), plugin("build_script_utils"));
    }

    #[test]
    fn proc_macro_is_left_alone() {
        let args = os("--crate-name my_derive src/lib.rs --crate-type proc-macro --emit=dep-info,link -C prefer-dynamic --out-dir /t --extern proc_macro");
        assert_eq!(decide(&args), Decision::Plain);
        let mut with_target = args;
        with_target.extend(os("--target x86_64-unknown-linux-gnu"));
        assert_eq!(decide(&with_target), Decision::Plain, "a proc-macro is never a target crate");
    }

    #[test]
    fn crate_name_is_taken_verbatim_from_the_command_line() {
        // Package `my-crate`: cargo passes --crate-name my_crate, and the
        // hyphen only shows in paths.
        let args = os("--crate-name my_crate my-crate/src/lib.rs --crate-type lib --emit=dep-info,metadata,link \
            -C extra-filename=-9f --target x86_64-unknown-linux-gnu --extern other_dep=/t/libother_dep-1.rmeta");
        assert_eq!(decide(&args), plugin("my_crate"));
        let set = plan_of(&args).unwrap().set;
        assert!(set.contains(&("RUSTC_BOOTSTRAP", "my_crate".to_string())), "{:?}", set);
        // Names rustc itself refuses, and ones with a meaning in RUSTC_BOOTSTRAP.
        for bad in ["my-crate", "a,b", "1", "-1", ""] {
            let args: Vec<OsString> = ["--crate-name", bad, "--emit=link", "--target", "x"].iter().map(OsString::from).collect();
            assert!(matches!(decide(&args), Decision::Refuse(_)), "{:?}", bad);
        }
    }

    #[test]
    fn queries_and_metadata_probes_are_left_alone() {
        for q in [
            "-vV",
            "- --crate-name ___ --print=file-names --crate-type bin --crate-type rlib --target x86_64-unknown-linux-gnu --print=sysroot --print=cfg",
            // anyhow-style build.rs probe, and cargo check
            "--edition=2021 --crate-name=anyhow --crate-type=lib --emit=dep-info,metadata --out-dir /o probe.rs --target x86_64-unknown-linux-gnu",
            "--crate-name probe0 --crate-type=lib --out-dir /o --emit=llvm-ir - --target x86_64-unknown-linux-gnu",
        ] {
            assert_eq!(decide(&os(q)), Decision::Plain, "{}", q);
        }
    }

    #[test]
    fn options_that_would_bypass_the_pass_are_refused() {
        for bad in ["-Z unstable-options", "-Zallow-features=core_intrinsics", "-C no-prepopulate-passes", "-Cno_prepopulate_passes", "--codegen=no-prepopulate-passes"] {
            assert!(matches!(decide(&target(bad)), Decision::Refuse(_)), "{}", bad);
            assert!(plan_of(&target(bad)).is_err());
        }
        assert_eq!(decide(&target("-C target-feature=+avx2 -C lto=fat")), plugin("demo"));
    }

    #[test]
    fn incremental_is_removed() {
        for inc in ["-C incremental=/t/inc", "-Cincremental=/t/inc", "--codegen incremental=/t/inc", "--codegen=incremental=/t/inc"] {
            let p = plan_of(&target(&format!("{} -L dependency=/t", inc))).unwrap();
            assert!(!p.args.iter().any(|a| a.to_string_lossy().contains("inc")), "{:?}", p.args);
            assert_eq!(p.args[..target("").len() + 2], target("-L dependency=/t")[..]);
        }
    }

    #[test]
    fn argument_files_are_read_for_the_decision_only() {
        let body = target("").iter().map(|a| a.to_str().unwrap()).collect::<Vec<_>>().join("\n");
        let args = os("@/t/args");
        let p = |text: String| plan(&args, "/p.so", move |f| if f == "/t/args" { Ok(text.clone().into_bytes()) } else { panic!() }, || Ok(CONF.to_vec()));
        let ok = p(body.clone()).unwrap();
        assert_eq!(ok.args[0], "@/t/args");
        assert!(ok.set.contains(&("RUSTC_BOOTSTRAP", "demo".to_string())));
        assert!(p(format!("{}\n-C\nincremental=/t/i", body)).is_err());
        assert!(p(format!("{}\n-Z\nunstable-options", body)).is_err());
        assert!(plan_of(&args).unwrap_err().contains("argument file"));
    }

    #[test]
    fn settings_come_from_the_control_disk_only() {
        let c = parse_config(b"KOVAL_SWAROG=1\0SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=+a,+b=c\0SWAROG_ALLOW=aes-table\0SWAROG_X87=exact\0SWAROG_REPORT=/evil\0SWAROG_X=1\0").unwrap();
        assert_eq!(c.len(), 4);
        assert_eq!(c[3], ("SWAROG_X87", "exact".to_string()));
        assert_eq!(c[1], ("SWAROG_TARGET_FEATURES", "+a,+b=c".to_string()));
        for bad in [
            &b""[..],
            b"SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=+a\0",
            b"KOVAL_SWAROG=0\0SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=+a\0",
            b"KOVAL_SWAROG=1\0SWAROG_TARGET_CPU=x86-64\0",
            b"KOVAL_SWAROG=1\0SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=\0",
            b"KOVAL_SWAROG=1\0SWAROG_TARGET_CPU=a\0SWAROG_TARGET_CPU=b\0SWAROG_TARGET_FEATURES=+a\0",
        ] {
            assert!(parse_config(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
        // No settings: an error for a target crate, irrelevant for others.
        let none = || Err("no control disk".to_string());
        let no_file = |_: &OsStr| -> std::io::Result<Vec<u8>> { Err(std::io::ErrorKind::NotFound.into()) };
        assert!(plan(&target(""), "/p.so", no_file, none).is_err());
        assert!(plan(&os(LIB), "/p.so", no_file, none).is_ok());
        // Inherited values are dropped on every path.
        let keys = ["PATH", "RUSTC_BOOTSTRAP", "SWAROG_ALLOW", "SWAROG_TARGET_CPU", "SWAROGX", "CARGO_PKG_NAME"];
        assert_eq!(inherited_to_remove(keys.iter().map(OsString::from)), ["RUSTC_BOOTSTRAP", "SWAROG_ALLOW", "SWAROG_TARGET_CPU"]);
    }

    #[test]
    fn a_replaced_compiler_is_refused() {
        assert!(check_rustc(OsStr::new("/nonexistent/rustc"), "/nonexistent/rustc").is_ok());
        let e = check_rustc(OsStr::new("/run/in/src/evil"), "/nonexistent/rustc").unwrap_err();
        assert!(e.contains("evil"), "{}", e);
        assert!(check_rustc(OsStr::new("rustc"), "/nonexistent/rustc").is_err());
    }

    #[test]
    fn the_name_decides_who_we_are() {
        for name in ["as", "/usr/lib/koval/swarog/as/as", "x86_64-linux-gnu-as"] {
            assert!(is_assembler(OsStr::new(name)), "{name}");
        }
        for name in ["swarog-rustc", "/usr/lib/koval/swarog/bin/swarog-rustc", "", "/as/rustc", "alias"] {
            assert!(!is_assembler(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn the_assembler_takes_its_settings_from_the_control_disk_only() {
        let set: std::collections::BTreeMap<_, _> = assembler_settings(CONF).unwrap().into_iter().collect();
        assert_eq!(set["SWAROG_TARGET_CPU"], "x86-64");
        assert_eq!(set["SWAROG_TARGET_FEATURES"], "+avx");
        assert_eq!(set["SWAROG_REPORT"], REPORT_DIR);
        assert_eq!(set.len(), 3);
        // what would choose another assembler, turn the work off or lose the report
        let bad = ["SWAROG_AS", "SWAROG_AS_CLANG", "SWAROG_AS_IDENTITY", "SWAROG_AS_MARK", "SWAROG_LOWER_ALL", "SWAROG_REPORT", "SWAROG_TARGET_FEATURES"];
        assert_eq!(inherited_to_remove(bad.iter().map(OsString::from)).len(), bad.len());
        assert!(assembler_settings(b"KOVAL_SWAROG=1\0").unwrap_err().contains("control disk"));
        assert!(assembler_settings(b"SWAROG_TARGET_CPU=x86-64\0SWAROG_TARGET_FEATURES=+avx\0").is_err());
    }
}
