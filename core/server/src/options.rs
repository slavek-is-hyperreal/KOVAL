//! Build options of a request (`schema::BuildOptions`), and the lists of
//! `configure` and `make` arguments that `koval.toml` and the request give.
//!
//! All of it is untrusted input. No value ever reaches a shell: the guest reads
//! them as NUL-separated words. The rules below keep a value from changing what
//! Koval itself decides (compilers, flags, install prefix) and bound its size.

use crate::said::{said, Said};
use std::path::{Path, PathBuf};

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
    "PKG_CONFIG_LIBDIR",
];

/// Options of Meson that are Koval's to choose: the directories, the kind of the
/// build, where it looks for tools, and whether it downloads
/// (<https://mesonbuild.com/Builtin-options.html>). `*_args` are refused by
/// their ending: flags come from the rules.
const MESON_OWNED: &[&str] = &[
    "prefix", "bindir", "datadir", "includedir", "infodir", "libdir", "licensedir", "libexecdir", "localedir",
    "localstatedir", "mandir", "sbindir", "sharedstatedir", "sysconfdir", "buildtype", "debug", "optimization",
    "backend", "genvslite", "vsenv", "layout", "install_umask", "pkg_config_path", "cmake_prefix_path", "wrap_mode",
    "b_pgo", "python.install_env", "python.platlibdir", "python.purelibdir", "python.build_config",
];

fn value_ok(v: &str) -> Result<(), Said> {
    match v.chars().find(|c| !(c.is_ascii_alphanumeric() || ".+_,/:=@-".contains(*c))) {
        Some(bad) => Err(said!("character {bad} is not allowed (allowed: A-Z a-z 0-9 . _ + , / : = @ -)", bad = format!("{:?}", bad))),
        None => Ok(()),
    }
}

/// `[A-Za-z0-9_][A-Za-z0-9_.+-]*`: a word that is never an option or a path.
fn word_ok(w: &str) -> bool {
    w.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && w.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
}

/// The name a `configure` argument is about (`--enable-x`, or a bare word).
fn configure_name(a: &str) -> Result<&str, Said> {
    if let Some(option) = a.strip_prefix("--") {
        let (name, value) = match option.split_once('=') {
            Some((n, v)) => (n, Some(v)),
            None => (option, None),
        };
        if !word_ok(name) || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err(said!("not --name or --name=value"));
        }
        value.map_or(Ok(()), value_ok)?;
        if CONFIGURE_OWNED.iter().any(|o| o.starts_with(name)) {
            return Err(said!("Koval sets the directories and the machine of configure"));
        }
        if name.starts_with("koval") {
            return Err(said!("names starting with koval are reserved"));
        }
        return Ok(name);
    }
    if word_ok(a) {
        return Ok(a);
    }
    Err(said!("expected --name, --name=value or one bare word (no other options, no VAR=value)"))
}

/// The name a `make` argument is about: the variable of `VAR=value`, or a goal.
fn make_name(a: &str) -> Result<&str, Said> {
    let Some((name, value)) = a.split_once('=') else {
        return if word_ok(a) { Ok(a) } else { Err(said!("expected VAR=value or a goal name (no options)")) };
    };
    let variable = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !variable {
        return Err(said!("not VAR=value"));
    }
    value_ok(value)?;
    // Case counts here: make variables like `path` are the project's own.
    if crate::forge::redirects_tools(name) || MAKE_OWNED.contains(&name) || name.starts_with("KOVAL_") || name.starts_with("SWAROG_") {
        return Err(said!("Koval sets this variable (use koval.toml cflags, cxxflags or ldflags for flags)"));
    }
    Ok(name)
}

/// The option a `meson` argument sets: `-Dname=value`, or `-Dsub:name=value` for
/// one of a subproject. Meson reads `build.name` as the same option for the
/// machine that builds, which is the same one here.
fn meson_name(a: &str) -> Result<&str, Said> {
    let (name, value) = a.strip_prefix("-D").and_then(|r| r.split_once('=')).ok_or_else(|| said!("expected -Dname=value or -Dsubproject:name=value"))?;
    let option = match name.split_once(':') {
        Some((of, option)) if word_ok(of) => option,
        Some(_) => return Err(said!("not the name of a subproject")),
        None => name,
    };
    if !word_ok(option) {
        return Err(said!("not the name of an option"));
    }
    value_ok(value)?;
    let bare = option.strip_prefix("build.").unwrap_or(option);
    if bare.ends_with("_args") {
        return Err(said!("flags come from cflags, cxxflags and ldflags of a rule in koval.toml"));
    }
    if MESON_OWNED.contains(&bare) {
        return Err(said!("Koval sets the directories, the build type and the search paths of Meson"));
    }
    Ok(name)
}

fn check_list(what: &str, list: &[String], name: fn(&str) -> Result<&str, Said>) -> Result<(), Said> {
    if list.len() > LIST_MAX {
        return Err(said!("too many {what}: {count} (at most {list_max})", what, count = list.len(), list_max = LIST_MAX));
    }
    let mut seen: Vec<&str> = Vec::new();
    for a in list {
        let shown: String = a.chars().take(40).collect();
        if a.len() > ENTRY_MAX_BYTES {
            return Err(said!("invalid {what} entry {shown}...: longer than {entry_max_bytes} bytes", what, shown = format!("{:?}", shown), entry_max_bytes = ENTRY_MAX_BYTES));
        }
        let n = name(a).map_err(|e| said!("invalid {what} entry {shown}: {why}", what, shown = format!("{:?}", shown), why = e))?;
        if seen.contains(&n) {
            return Err(said!("invalid {what} entry {shown}: {name} is given more than once", what, shown = format!("{:?}", shown), name = n));
        }
        seen.push(n);
    }
    Ok(())
}

pub fn validate_configure_args(list: &[String]) -> Result<(), Said> {
    check_list("configure_args", list, configure_name)
}

pub fn validate_make_args(list: &[String]) -> Result<(), Said> {
    check_list("make_args", list, make_name)
}

pub fn validate_meson_args(list: &[String]) -> Result<(), Said> {
    check_list("meson_args", list, meson_name)
}

/// A `source_dir`: a plain relative path inside the checkout.
fn validate_source_dir(dir: &str) -> Result<(), Said> {
    let shown: String = dir.chars().take(40).collect();
    if dir.len() > ENTRY_MAX_BYTES {
        return Err(said!("invalid source_dir {shown}...: longer than {entry_max_bytes} bytes", shown = format!("{:?}", shown), entry_max_bytes = ENTRY_MAX_BYTES));
    }
    crate::submodules::validate_path(dir).and_then(|()| value_ok(dir)).map_err(|e| said!("invalid source_dir {shown}: {why}", shown = format!("{:?}", shown), why = e))
}

/// Where a job looks for its project, when not in the root of the checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceDir {
    /// Relative to the checkout.
    pub path: String,
    pub from_toml: bool,
}

/// `source_dir` of the request, else `[c] source_dir` of `koval.toml`.
pub fn source_dir(raw_toml: &str, request: &BuildOptions) -> Result<Option<SourceDir>, Said> {
    let of_file = c_table(raw_toml)?.source_dir;
    if let Some(dir) = &of_file {
        validate_source_dir(dir).map_err(|e| said!("koval.toml [c]: {why}", why = e))?;
    }
    if let Some(dir) = &request.source_dir {
        validate_source_dir(dir)?;
        return Ok(Some(SourceDir { path: dir.clone(), from_toml: false }));
    }
    Ok(of_file.map(|path| SourceDir { path, from_toml: true }))
}

impl SourceDir {
    /// The directory in this checkout. No part of the path may be a link: what
    /// is looked at here and what the build enters must be the project's own.
    pub fn in_checkout(&self, checkout: &Path) -> Result<PathBuf, Said> {
        let mut at = checkout.to_path_buf();
        for part in self.path.split('/') {
            at.push(part);
            let wrong = match std::fs::symlink_metadata(&at) {
                Ok(m) if m.is_dir() => continue,
                Ok(m) if m.is_symlink() => said!("is a symbolic link"),
                Ok(_) => said!("is not a directory"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => said!("is not in the repository"),
                Err(_) => said!("cannot be read"),
            };
            return Err(said!("source_dir {path}: {part} {wrong}", path = format!("{:?}", self.path), part = format!("{:?}", part), wrong));
        }
        Ok(at)
    }
}

/// Checks the options of a request before the job is stored.
pub fn validate(o: &BuildOptions, binary: Option<&str>) -> Result<(), Said> {
    validate_configure_args(&o.configure_args)?;
    validate_make_args(&o.make_args)?;
    validate_meson_args(&o.meson_args)?;
    crate::blocks::validate(&o.blocks)?;
    if let Some(dir) = &o.source_dir {
        validate_source_dir(dir)?;
    }
    if !o.binaries.is_empty() && binary.is_some() {
        return Err(said!("give binary or binaries, not both"));
    }
    check_list("binaries", &o.binaries, |b| {
        if b.len() <= NAME_MAX_BYTES && word_ok(b) {
            Ok(b)
        } else {
            Err(said!("not a program name (at most 64 characters of A-Z a-z 0-9 _ . + -, not starting with . or -)"))
        }
    })?;
    if let Some(recipe) = &o.recipe {
        crate::recipe::validate(recipe)?;
    }
    if let Some(s) = &o.swarog {
        // A request may ask for more checking, never for less.
        match &s.enable {
            None | Some(SwarogEnable::Bool(true)) => {}
            Some(SwarogEnable::Mode(m)) if m == "auto" => {}
            _ => return Err(said!("swarog.enable of a request is true or \"auto\"; only koval.toml can turn the check off")),
        }
        let allow = s.allow.as_deref().unwrap_or_default();
        if let Some(a) = allow.iter().find(|a| !crate::swarog::OPT_INS.contains(&a.as_str())) {
            let shown: String = a.chars().take(40).collect();
            return Err(said!("swarog.allow: unknown opt-in {shown} (known: {opt_ins})", shown = format!("{:?}", shown), opt_ins = crate::swarog::OPT_INS.join(", ")));
        }
        if allow.len() > LIST_MAX {
            return Err(said!("swarog.allow: too many entries"));
        }
    }
    Ok(())
}

/// The `[c]` table of `koval.toml`, for both of its readers (here and
/// `backend::c`). A key added here goes into [`C_KEYS`] too.
#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CTable {
    #[serde(default)]
    pub cmake_args: Vec<String>,
    #[serde(default)]
    pub configure_args: Vec<String>,
    #[serde(default)]
    pub make_args: Vec<String>,
    #[serde(default)]
    pub meson_args: Vec<String>,
    pub source_dir: Option<String>,
}

const C_KEYS: [&str; 5] = ["cmake_args", "configure_args", "make_args", "meson_args", "source_dir"];

#[derive(Deserialize, Default)]
struct CTomlFile {
    #[serde(default)]
    c: toml::Table,
}

/// Levenshtein distance, ignoring ASCII case.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.bytes().enumerate() {
            let change = diagonal + usize::from(!x.eq_ignore_ascii_case(&y));
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// Parses `[c]`. An unknown key, a subtable included, is refused: one wrong
/// letter would otherwise build another program.
pub fn c_table(raw_toml: &str) -> Result<CTable, Said> {
    let file: CTomlFile = toml::from_str(raw_toml).map_err(|e| said!("Failed to parse koval.toml: {why}", why = e.message()))?;
    if let Some(key) = file.c.keys().find(|k| !C_KEYS.contains(&k.as_str())) {
        let shown: String = key.chars().take(40).collect();
        let nearest = C_KEYS.iter().min_by_key(|known| distance(&shown, known)).expect("C_KEYS is not empty");
        return Err(said!("koval.toml [c]: unknown key {shown}; the nearest known key is {nearest} (known keys: {c_keys})", shown = format!("{:?}", shown), nearest = format!("{:?}", nearest), c_keys = C_KEYS.join(", ")));
    }
    file.c.try_into().map_err(|e: toml::de::Error| said!("koval.toml [c]: {why}", why = e.message()))
}

/// The arguments one C/C++ job builds with, and where.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    pub configure: Vec<String>,
    pub make: Vec<String>,
    pub meson: Vec<String>,
    /// How many of the first entries of each list come from `koval.toml`.
    pub configure_from_toml: usize,
    pub make_from_toml: usize,
    pub meson_from_toml: usize,
    pub source_dir: Option<SourceDir>,
}

/// `[c]` of a file, checked as far as it goes without the project.
pub fn arguments_of_file(raw_toml: &str) -> Result<CTable, Said> {
    let c = c_table(raw_toml)?;
    validate_configure_args(&c.configure_args).map_err(|e| said!("koval.toml [c]: {why}", why = e))?;
    validate_make_args(&c.make_args).map_err(|e| said!("koval.toml [c]: {why}", why = e))?;
    validate_meson_args(&c.meson_args).map_err(|e| said!("koval.toml [c]: {why}", why = e))?;
    source_dir(raw_toml, &BuildOptions::default())?;
    Ok(c)
}

/// `[c] configure_args`, `make_args` and `meson_args` of `koval.toml`, then the request's;
/// each pair of lists is validated as one, so a request cannot give a name the
/// file already gives. Refused for a build system that has no such step.
/// `system`: `None` for a Rust project.
pub fn arguments(system: Option<CBuildSystem>, raw_toml: &str, request: &BuildOptions) -> Result<Arguments, Said> {
    let c = arguments_of_file(raw_toml)?;
    let join = |a: &[String], b: &[String]| -> Vec<String> { a.iter().chain(b).cloned().collect() };
    let out = Arguments {
        configure_from_toml: c.configure_args.len(),
        make_from_toml: c.make_args.len(),
        meson_from_toml: c.meson_args.len(),
        configure: join(&c.configure_args, &request.configure_args),
        make: join(&c.make_args, &request.make_args),
        meson: join(&c.meson_args, &request.meson_args),
        source_dir: source_dir(raw_toml, request)?,
    };
    validate_configure_args(&out.configure)?;
    validate_make_args(&out.make)?;
    validate_meson_args(&out.meson)?;
    let name = system.map_or("cargo", |s| s.guest_name());
    if !out.configure.is_empty() && system != Some(CBuildSystem::Autotools) {
        return Err(said!("configure_args are only supported for projects built with ./configure, but this project builds with {name}", name));
    }
    if !out.make.is_empty() && !matches!(system, Some(CBuildSystem::Autotools | CBuildSystem::Make)) {
        return Err(said!("make_args are only supported for configure and Makefile projects, but this project builds with {name}", name));
    }
    if !out.meson.is_empty() && system != Some(CBuildSystem::Meson) {
        return Err(said!("meson_args are only supported for Meson projects, but this project builds with {name}", name));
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
    fn meson_arguments() {
        for good in ["-Denable_asm=false", "-Dsub:tests=disabled", "-Db_lto=true", "-Dauto_features=disabled", "-Dc_std=gnu17", "-Dlog-level=2", "-Dx=", "-Dfmt=a,b", "-Dbuild.cpp_std=c++20", "-Ddefault_library=static"] {
            assert!(validate_meson_args(&sv(&[good])).is_ok(), "{}", good);
        }
        for bad in [
            "-Dprefix=/x", "-Dlibdir=/x", "-Dbuildtype=debug", "-Doptimization=0", "-Ddebug=true", "-Dbackend=vs", "-Dwrap_mode=default",
            "-Dc_args=-O0", "-Dcpp_link_args=-s", "-Dbuild.c_args=-O0", "-Dsub:c_args=-O0", "-Dsub:prefix=/x", "-Dsub:build.cpp_args=x",
            "-Db_pgo=use", "-Dpkg_config_path=/x", "-Dbuild.pkg_config_path=/x", "-Dpython.install_env=venv",
            "--prefix=/x", "--wrap-mode=default", "--cross-file=x", "-D", "-Dx", "-D=1", "x=1", "setup", "--", "--koval-make--", "", "-Da:b:c=1", "-D:x=1", "-Da:=1",
            "-Dx=a b", "-Dx=$(id)", "-Dx=`id`", "-Dx=a;b", "-Dx='a'", "-Dx=a\nb", "-Dx=a\0b", "-D--x=1", "-D../x=1",
        ] {
            assert!(validate_meson_args(&sv(&[bad])).is_err(), "{:?}", bad);
        }
        assert!(validate_meson_args(&sv(&["-Da=1", "-Da=2"])).unwrap_err().contains("more than once"));
        assert!(validate_meson_args(&sv(&["-Da=1", "-Ds:a=2"])).is_ok());
        let o = BuildOptions { meson_args: sv(&["-Dprefix=/x"]), ..Default::default() };
        assert!(validate(&o, None).is_err());
        let o = BuildOptions { blocks: sv(&["../x"]), ..Default::default() };
        assert!(validate(&o, None).is_err());
        assert!(arguments_of_file("[c]\nmeson_args = [\"-Dc_args=-O0\"]\n").unwrap_err().contains("koval.toml [c]"));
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
        // Where the tools of the build image are found is not a make variable's to say.
        for bad in [
            "PATH=/usr/bin:/bin", "AS=/usr/bin/as", "LD_PRELOAD=/x.so", "LD_LIBRARY_PATH=/x", "COMPILER_PATH=/usr/bin", "GCC_EXEC_PREFIX=/x/",
            "BASH_ENV=x", "PKG_CONFIG_LIBDIR=/usr/lib/pkgconfig",
        ] {
            assert!(validate_make_args(&sv(&[bad])).unwrap_err().contains("Koval sets this variable"), "{:?}", bad);
        }
        // Names of the project's own, also when they look alike.
        for good in ["OUT=build", "path=x", "ASM=1", "CPPFLAGS=-DX=1", "LDLIBS=-lm", "ENV=release", "I686=0"] {
            assert!(validate_make_args(&sv(&[good])).is_ok(), "{}", good);
        }
        let many: Vec<String> = (0..65).map(|i| format!("V{}=1", i)).collect();
        assert!(validate_make_args(&many[..64]).is_ok() && validate_make_args(&many).is_err());
        assert!(validate_make_args(&[format!("A={}", "x".repeat(ENTRY_MAX_BYTES))]).is_err());
        assert!(validate_make_args(&sv(&["A=1", "A=2"])).unwrap_err().contains("more than once"));
    }

    #[test]
    fn request_options() {
        let o = |json: &str| -> Result<(), String> { validate(&serde_json::from_str(json).map_err(|e| e.to_string())?, None).map_err(String::from) };
        assert!(o("{}").is_ok());
        assert!(o(r#"{"binaries":["a","llama-bench"],"submodules":false,"swarog":{"enable":true}}"#).is_ok());
        assert!(o(r#"{"swarog":{"enable":"auto","allow":["fma-unfused"]}}"#).is_ok());
        for bad in [
            r#"{"binaries":["../a"]}"#, r#"{"binaries":["a","a"]}"#, r#"{"binaries":[".koval"]}"#, r#"{"binaries":["a,b"]}"#,
            r#"{"source_dir":".."}"#, r#"{"source_dir":"a/.GIT/b"}"#, r#"{"source_dir":"a/"}"#, r#"{"source_dir":"-S"}"#, r#"{"source_dir":"a\nb"}"#,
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

    #[test]
    fn the_source_dir_of_the_request_wins() {
        let raw = "[c]\nsource_dir = \"a/b\"\n";
        let dir = |raw: &str, request: Option<&str>| source_dir(raw, &BuildOptions { source_dir: request.map(str::to_string), ..Default::default() });
        assert_eq!(dir("", None).unwrap(), None);
        assert_eq!(dir(raw, None).unwrap(), Some(SourceDir { path: "a/b".into(), from_toml: true }));
        assert_eq!(dir(raw, Some("c")).unwrap(), Some(SourceDir { path: "c".into(), from_toml: false }));
        for bad in ["..", "/a", "", "a/../b", "$(id)"] {
            let e = dir(&format!("[c]\nsource_dir = {bad:?}\n"), None).unwrap_err();
            assert!(e.starts_with("koval.toml [c]: invalid source_dir"), "{e:?}");
            assert!(dir("", Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn unknown_keys_of_the_c_table_are_refused() {
        use crate::backend::c::toml_cmake_args;
        let none = BuildOptions::default();
        for (raw, key, near) in [
            ("[c]\nmake_arg = [\"V=1\"]\n", "make_arg", "make_args"),
            ("[c]\ncmake_arg = [\"-DA=1\"]\n", "cmake_arg", "cmake_args"),
            ("[c]\nconfigure_arg = [\"auto\"]\n", "configure_arg", "configure_args"),
            ("[c]\nMake_Args = []\n", "Make_Args", "make_args"),
            ("[c.sub]\nmake_args = []\n", "sub", ""),
            ("[c.i686-unknown-linux-gnu]\nmake_args = []\n", "i686-unknown-linux-gnu", ""),
            ("[c.targets.i686-unknown-linux-gnu]\nmake_args = []\n", "targets", ""),
            ("c = { make_args = [], cflags = [] }\n", "cflags", ""),
        ] {
            let by_both = [arguments(Some(CBuildSystem::Make), raw, &none).map(drop), toml_cmake_args(raw).map(drop)];
            for result in by_both {
                let e = result.expect_err(raw);
                assert!(e.starts_with("koval.toml [c]: ") && e.contains(&format!("unknown key {key:?}")), "{e:?}");
                assert!(e.contains("known keys: cmake_args, configure_args, make_args"), "{e:?}");
                // For a key that is no slip, any of the three is as near.
                assert!(e.contains(&format!("the nearest known key is \"{near}")), "{e:?}");
            }
        }
        // An untrusted name is cut.
        let long = format!("[c]\n{} = 1\n", "k".repeat(4000));
        assert!(arguments(None, &long, &none).expect_err("long").len() < 220);
    }

    /// Each known key passes both readers; `[[rules]]` and `[defaults]` still
    /// ignore what they do not know.
    #[test]
    fn known_keys_of_the_c_table_and_other_tables_still_pass() {
        use crate::backend::c::toml_cmake_args;
        let raw = "[c]\ncmake_args = [\"-DA=1\"]\n\n[[rules]]\nmin_coresx = 1\n\n[defaults]\nhardwar = false\n";
        assert!(arguments(Some(CBuildSystem::CMake), raw, &Default::default()).is_ok());
        assert_eq!(toml_cmake_args(raw).unwrap(), sv(&["-DA=1"]));
        assert!(toml::from_str::<crate::forge::KovalToml>(raw).is_ok());
        let all = "[c]\ncmake_args = [\"-DA=1\"]\nconfigure_args = [\"auto\"]\nmake_args = [\"V=1\"]\n";
        assert_eq!(toml_cmake_args(all).unwrap(), sv(&["-DA=1"]));
        assert_eq!(arguments(Some(CBuildSystem::Autotools), all, &Default::default()).unwrap().configure, sv(&["auto"]));
    }

    /// Every TOML example of the reference and every `koval.toml` of the
    /// repository passes both readers.
    #[test]
    fn documented_and_committed_files_pass_the_c_table_check() {
        use crate::backend::c::toml_cmake_args;
        let doc = include_str!("../../../docs/koval-toml.md");
        let mut examples: Vec<&str> = doc.split("```toml\n").skip(1).map(|b| b.split("```").next().unwrap()).collect();
        assert!(examples.iter().filter(|e| e.contains("\n[c]\n") || e.starts_with("[c]\n")).count() >= 2);
        examples.extend([
            include_str!("../../../koval.toml"),
            include_str!("../tests/fixtures/c/make-extlink/koval.toml"),
            include_str!("../tests/fixtures/c/make-y2038/koval.toml"),
        ]);
        for e in examples {
            // Cargo.toml examples of the reference pass too: they have no [c].
            assert!(toml_cmake_args(e).is_ok(), "{e}");
            let system = if e.contains("meson_args") { CBuildSystem::Meson } else { CBuildSystem::Autotools };
            if let Err(err) = arguments(Some(system), e, &Default::default()) {
                panic!("{err:?}: {e:?}");
            }
        }
    }
}
