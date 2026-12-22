//! Build options of a request (`schema::BuildOptions`), and the lists of
//! `configure` and `make` arguments that `koval.toml` and the request give.
//!
//! All of it is untrusted input. No value ever reaches a shell: the guest reads
//! them as NUL-separated words. The rules below keep a value from changing what
//! Koval itself decides (compilers, flags, install prefix) and bound its size.

use schema::{BuildOptions, SwarogEnable};
use serde::Deserialize;

use crate::backend::c::CBuildSystem;

/// Most entries of one list, and the longest entry.
pub const LIST_MAX: usize = 64;
pub const ENTRY_MAX_BYTES: usize = 256;
/// Longest program name in `binaries`.
const NAME_MAX_BYTES: usize = 64;

/// Directory, host and help options of `configure` that are Koval's to choose.
/// autoconf also accepts any unambiguous beginning of a name (`--pre=`).
const CONFIGURE_OWNED: &[&str] = &[
    "prefix", "exec-prefix", "bindir", "sbindir", "libexecdir", "libdir", "includedir", "oldincludedir",
    "datarootdir", "datadir", "sysconfdir", "sharedstatedir", "localstatedir", "runstatedir", "docdir",
    "infodir", "htmldir", "dvidir", "pdfdir", "psdir", "localedir", "mandir", "srcdir", "cache-file",
    "config-cache", "program-prefix", "program-suffix", "program-transform-name", "host", "build",
    "target", "help", "version", "no-create", "no-recursion",
];

/// make variables that are Koval's to set, or that change how make itself runs.
const MAKE_OWNED: &[&str] = &[
    "SHELL", "MAKE", "MAKEFLAGS", "MFLAGS", "GNUMAKEFLAGS", "MAKEOVERRIDES", "MAKEFILES", "MAKELEVEL",
    "DESTDIR", "PREFIX", "prefix", "exec_prefix", "CC", "CXX", "CFLAGS", "CXXFLAGS", "LDFLAGS",
];

fn value_ok(v: &str) -> Result<(), String> {
    match v.chars().find(|c| !(c.is_ascii_alphanumeric() || ".+_,/:=@-".contains(*c))) {
        Some(bad) => Err(format!("character {:?} is not allowed (allowed: A-Z a-z 0-9 . _ + , / : = @ -)", bad)),
        None => Ok(()),
    }
}

/// `[A-Za-z0-9_][A-Za-z0-9_.+-]*`: a word that is never an option or a path.
fn word_ok(w: &str) -> bool {
    w.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && w.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
}

/// The name a `configure` argument is about (`--enable-x`, or a bare word).
fn configure_name(a: &str) -> Result<&str, String> {
    if let Some(option) = a.strip_prefix("--") {
        let (name, value) = match option.split_once('=') {
            Some((n, v)) => (n, Some(v)),
            None => (option, None),
        };
        if !word_ok(name) || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err("not --name or --name=value".to_string());
        }
        value.map_or(Ok(()), value_ok)?;
        if CONFIGURE_OWNED.iter().any(|o| o.starts_with(name)) {
            return Err("Koval sets the directories and the machine of configure".to_string());
        }
        if name.starts_with("koval") {
            return Err("names starting with koval are reserved".to_string());
        }
        return Ok(name);
    }
    if word_ok(a) {
        return Ok(a);
    }
    Err("expected --name, --name=value or one bare word (no other options, no VAR=value)".to_string())
}

/// The name a `make` argument is about: the variable of `VAR=value`, or a goal.
fn make_name(a: &str) -> Result<&str, String> {
    let Some((name, value)) = a.split_once('=') else {
        return if word_ok(a) { Ok(a) } else { Err("expected VAR=value or a goal name (no options)".to_string()) };
    };
    let variable = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !variable {
        return Err("not VAR=value".to_string());
    }
    value_ok(value)?;
    if MAKE_OWNED.contains(&name) || name.starts_with("KOVAL_") || name.starts_with("SWAROG_") {
        return Err("Koval sets this variable (use koval.toml cflags, cxxflags or ldflags for flags)".to_string());
    }
    Ok(name)
}

fn check_list(what: &str, list: &[String], name: fn(&str) -> Result<&str, String>) -> Result<(), String> {
    if list.len() > LIST_MAX {
        return Err(format!("too many {}: {} (at most {})", what, list.len(), LIST_MAX));
    }
    let mut seen: Vec<&str> = Vec::new();
    for a in list {
        let shown: String = a.chars().take(40).collect();
        if a.len() > ENTRY_MAX_BYTES {
            return Err(format!("invalid {} entry {:?}...: longer than {} bytes", what, shown, ENTRY_MAX_BYTES));
        }
        let n = name(a).map_err(|e| format!("invalid {} entry {:?}: {}", what, shown, e))?;
        if seen.contains(&n) {
            return Err(format!("invalid {} entry {:?}: {} is given more than once", what, shown, n));
        }
        seen.push(n);
    }
    Ok(())
}

pub fn validate_configure_args(list: &[String]) -> Result<(), String> {
    check_list("configure_args", list, configure_name)
}

pub fn validate_make_args(list: &[String]) -> Result<(), String> {
    check_list("make_args", list, make_name)
}

/// Checks the options of a request before the job is stored.
pub fn validate(o: &BuildOptions, binary: Option<&str>) -> Result<(), String> {
    validate_configure_args(&o.configure_args)?;
    validate_make_args(&o.make_args)?;
    if !o.binaries.is_empty() && binary.is_some() {
        return Err("give binary or binaries, not both".to_string());
    }
    check_list("binaries", &o.binaries, |b| {
        if b.len() <= NAME_MAX_BYTES && word_ok(b) {
            Ok(b)
        } else {
            Err("not a program name (at most 64 characters of A-Z a-z 0-9 _ . + -, not starting with . or -)".to_string())
        }
    })?;
    if let Some(s) = &o.swarog {
        // A request may ask for more checking, never for less.
        match &s.enable {
            None | Some(SwarogEnable::Bool(true)) => {}
            Some(SwarogEnable::Mode(m)) if m == "auto" => {}
            _ => return Err("swarog.enable of a request is true or \"auto\"; only koval.toml can turn the check off".to_string()),
        }
        let allow = s.allow.as_deref().unwrap_or_default();
        if let Some(a) = allow.iter().find(|a| !crate::swarog::OPT_INS.contains(&a.as_str())) {
            let shown: String = a.chars().take(40).collect();
            return Err(format!("swarog.allow: unknown opt-in {:?} (known: {})", shown, crate::swarog::OPT_INS.join(", ")));
        }
        if allow.len() > LIST_MAX {
            return Err("swarog.allow: too many entries".to_string());
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, Default)]
struct CTable {
    #[serde(default)]
    configure_args: Vec<String>,
    #[serde(default)]
    make_args: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct CTomlFile {
    #[serde(default)]
    c: CTable,
}

/// The arguments one C/C++ job builds with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    pub configure: Vec<String>,
    pub make: Vec<String>,
    /// How many of the first entries of each list come from `koval.toml`.
    pub configure_from_toml: usize,
    pub make_from_toml: usize,
}

/// `[c] configure_args` and `make_args` of `koval.toml`, then the request's;
/// each pair of lists is validated as one, so a request cannot give a name the
/// file already gives. Refused for a build system that has no such step.
/// `system`: `None` for a Rust project.
pub fn arguments(system: Option<CBuildSystem>, raw_toml: &str, request: &BuildOptions) -> Result<Arguments, String> {
    let file: CTomlFile = toml::from_str(raw_toml).map_err(|e| format!("Failed to parse koval.toml: {}", e.message()))?;
    validate_configure_args(&file.c.configure_args).map_err(|e| format!("koval.toml [c]: {}", e))?;
    validate_make_args(&file.c.make_args).map_err(|e| format!("koval.toml [c]: {}", e))?;
    let join = |a: &[String], b: &[String]| -> Vec<String> { a.iter().chain(b).cloned().collect() };
    let out = Arguments {
        configure_from_toml: file.c.configure_args.len(),
        make_from_toml: file.c.make_args.len(),
        configure: join(&file.c.configure_args, &request.configure_args),
        make: join(&file.c.make_args, &request.make_args),
    };
    validate_configure_args(&out.configure)?;
    validate_make_args(&out.make)?;
    let name = system.map_or("cargo", |s| s.guest_name());
    if !out.configure.is_empty() && system != Some(CBuildSystem::Autotools) {
        return Err(format!("configure_args are only supported for projects built with ./configure, but this project builds with {}", name));
    }
    if !out.make.is_empty() && !matches!(system, Some(CBuildSystem::Autotools | CBuildSystem::Make)) {
        return Err(format!("make_args are only supported for configure and Makefile projects, but this project builds with {}", name));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn configure_arguments() {
        for good in ["--enable-avx", "--disable-shared", "--with-x=/opt/a:b,c", "--enable-fma=no", "auto", "sandybridge", "x86_64"] {
            assert!(validate_configure_args(&sv(&[good])).is_ok(), "{}", good);
        }
        for bad in [
            "--prefix=/x", "--pre=/x", "--p", "--exec-prefix=/x", "--libdir=/x", "--host=x", "--srcdir=/x", "--help", "--cache-file=/x",
            "--koval-make--", "-j4", "-", "--", "CC=gcc", "CFLAGS=-O0", "--with-x=a b", "--with-x=$(id)", "--with-x=`id`", "--with-x=a;b",
            "--=1", "--9=1", "a/b", "../x", "", "--with-x=a\nb", "--with-x=a\0b",
        ] {
            assert!(validate_configure_args(&sv(&[bad])).is_err(), "{:?}", bad);
        }
    }

    #[test]
    fn make_arguments() {
        for good in ["TARGET=SANDYBRIDGE", "DYNAMIC_ARCH=0", "ZSTD_NO_ASM=1", "MOREFLAGS=-DDYNAMIC_BMI2=0", "libs", "shared", "lib-release", "EMPTY="] {
            assert!(validate_make_args(&sv(&[good])).is_ok(), "{}", good);
        }
        for bad in [
            "-j4", "--eval=x", "-f", "-C/", "SHELL=/x", "MAKEFLAGS=-n", "DESTDIR=/", "PREFIX=/x", "prefix=/x", "CC=x", "CXX=x", "CFLAGS=-O0",
            "LDFLAGS=-x", "KOVAL_LDFLAGS=x", "SWAROG_ALLOW=x", "A=$(shell id)", "A=a b", "1A=1", "A B=1", "=1", "A+=1", "a/b", "", "X=a\0b",
        ] {
            assert!(validate_make_args(&sv(&[bad])).is_err(), "{:?}", bad);
        }
        let many: Vec<String> = (0..65).map(|i| format!("V{}=1", i)).collect();
        assert!(validate_make_args(&many[..64]).is_ok() && validate_make_args(&many).is_err());
        assert!(validate_make_args(&[format!("A={}", "x".repeat(ENTRY_MAX_BYTES))]).is_err());
        assert!(validate_make_args(&sv(&["A=1", "A=2"])).unwrap_err().contains("more than once"));
    }

    #[test]
    fn request_options() {
        let o = |json: &str| -> Result<(), String> { validate(&serde_json::from_str(json).map_err(|e| e.to_string())?, None) };
        assert!(o("{}").is_ok());
        assert!(o(r#"{"binaries":["a","llama-bench"],"submodules":false,"swarog":{"enable":true}}"#).is_ok());
        assert!(o(r#"{"swarog":{"enable":"auto","allow":["fma-unfused"]}}"#).is_ok());
        for bad in [
            r#"{"binaries":["../a"]}"#, r#"{"binaries":["a","a"]}"#, r#"{"binaries":[".koval"]}"#, r#"{"binaries":["a,b"]}"#,
            r#"{"swarog":{"enable":false}}"#, r#"{"swarog":{"enable":"scan"}}"#, r#"{"swarog":{"allow":["x"]}}"#,
            r#"{"swarog":{"on_violation":"warn"}}"#,
        ] {
            assert!(o(bad).is_err(), "{}", bad);
        }
        let both = BuildOptions { binaries: sv(&["a"]), ..Default::default() };
        assert!(validate(&both, Some("b")).is_err());
    }

    #[test]
    fn file_and_request_are_joined_per_build_system() {
        let raw = "[c]\nconfigure_args = [\"--enable-a\"]\nmake_args = [\"V=1\"]\n";
        let req = BuildOptions { configure_args: sv(&["auto"]), make_args: sv(&["libs"]), ..Default::default() };
        let a = arguments(Some(CBuildSystem::Autotools), raw, &req).unwrap();
        assert_eq!(a.configure, sv(&["--enable-a", "auto"]));
        assert_eq!(a.make, sv(&["V=1", "libs"]));
        assert_eq!((a.configure_from_toml, a.make_from_toml), (1, 1));
        // The request may not give a name the file gives.
        let again = BuildOptions { make_args: sv(&["V=2"]), ..Default::default() };
        assert!(arguments(Some(CBuildSystem::Autotools), raw, &again).unwrap_err().contains("more than once"));
        let make_only = BuildOptions { make_args: sv(&["libs"]), ..Default::default() };
        assert!(arguments(Some(CBuildSystem::Make), "", &make_only).is_ok());
        for system in [Some(CBuildSystem::CMake), None] {
            assert!(arguments(system, "", &make_only).unwrap_err().contains("only supported"));
        }
        assert!(arguments(Some(CBuildSystem::Make), "", &req).unwrap_err().contains("configure_args"));
        assert!(arguments(Some(CBuildSystem::Make), "[c]\nmake_args = [\"SHELL=/x\"]\n", &Default::default()).unwrap_err().contains("koval.toml"));
    }
}
