//! Build backends. The worker keeps everything that is language independent
//! (job state, source fetch, `koval.toml` evaluation, PGO bookkeeping, cache,
//! hashing, artifact records, webhooks); a backend knows how to recognise a
//! project, identify its toolchain and turn a checkout into an archive.
//!
//! Every backend describes its language (`BuildBackend::language`) in the shape
//! of a plugin manifest's `language` part. The core asks that description, or
//! a method of the trait where the format has no field for the answer.

use crate::said::{said, Said};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use koval_plugin_format::manifest::Language;

use crate::sandbox::Config;
use crate::worker::{RunError, VmJob, VmRun};

pub mod c;
pub mod rust;

/// Result of a successful `detect`: the backend-specific build plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detection {
    Rust(rust::BuildMode),
    C(c::CDetection),
}

/// The built-in languages, in the order they are asked about a checkout.
pub fn all() -> [&'static dyn BuildBackend; 2] {
    static RUST: rust::RustBackend = rust::RustBackend;
    static C: c::CBackend = c::CBackend;
    [&RUST, &C]
}

/// The language with this [`BuildBackend::id`].
pub fn by_id(id: &str) -> Option<&'static dyn BuildBackend> {
    all().into_iter().find(|b| b.id() == id)
}

/// The built-in language whose flags and dependencies are given in these ways:
/// what it does around a build serves a plugin with any id.
pub fn by_ways(flags: &str, fetch: &str) -> Option<&'static dyn BuildBackend> {
    all().into_iter().find(|b| b.language().flags == flags && b.language().fetch == fetch)
}

/// The kind of a job in the words of the protocol.
fn mode_of(job_type: &str) -> koval_plugin_format::protocol::Mode {
    use koval_plugin_format::protocol::Mode;
    match job_type {
        "pgo_instrument" => Mode::PgoInstrument,
        "pgo_optimize" => Mode::PgoOptimize,
        _ => Mode::Normal,
    }
}

/// How a language's flags reach its compiler (`language.flags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flags {
    /// `cflags`: `CFLAGS`, `CXXFLAGS`, `LDFLAGS`.
    CFlags,
    /// `rustflags`: `RUSTFLAGS` and cargo features.
    RustFlags,
}

impl Flags {
    pub fn of(language: &Language) -> Flags {
        match language.flags.as_str() {
            "cflags" => Flags::CFlags,
            _ => Flags::RustFlags,
        }
    }
}

/// What a language's `detect` list says about a checkout.
pub enum Hit<'a> {
    None,
    /// The first file of the list that is there.
    Build(&'a str),
    /// The same, when the list says why such a project is not built.
    Refuse(Said),
}

/// The first entry of `detect` whose file is in the checkout.
pub fn first_hit<'a>(src: &Path, language: &'a Language) -> Result<Hit<'a>, Said> {
    for d in &language.detect {
        if crate::worker::read_project_file(&src.join(&d.file))?.is_some() {
            return Ok(match &d.refuse {
                Some(why) => Hit::Refuse(Said::stored(why)),
                None => Hit::Build(&d.file),
            });
        }
    }
    Ok(Hit::None)
}

impl From<c::CDetection> for Detection {
    fn from(found: c::CDetection) -> Self {
        Detection::C(found)
    }
}

impl Detection {
    /// The language that made this detection.
    pub fn backend(&self) -> &'static dyn BuildBackend {
        let [rust, c] = all();
        match self {
            Detection::Rust(_) => rust,
            Detection::C(_) => c,
        }
    }

    /// The build system, where a language has several.
    pub fn system(&self) -> Option<c::CBuildSystem> {
        match self {
            Detection::Rust(_) => None,
            Detection::C(c) => Some(c.system),
        }
    }

    /// The cargo build mode, for the Rust backend only.
    pub fn rust_mode(&self) -> Option<&rust::BuildMode> {
        match self {
            Detection::Rust(m) => Some(m),
            Detection::C(_) => None,
        }
    }
}

/// Whether options of CMake, `configure` or `make` can change the build of this
/// checkout. Also for one that no backend builds: its project may lie below
/// the root. A link named `Cargo.toml` counts as one and is not followed.
pub fn takes_build_options(src: &Path) -> bool {
    std::fs::symlink_metadata(src.join("Cargo.toml")).is_err()
}

/// [`select_from`] the built-in languages.
#[cfg(test)]
pub fn select(src: &Path, binary: Option<&str>, package: Option<&str>) -> Result<(&'static dyn BuildBackend, Detection), Said> {
    let found = select_from(&all().map(|b| (b.id(), b, b.language())), src, binary, package)?;
    Ok((all()[found.0], found.1()?))
}

/// What a language that was found makes of the project: asked apart, because
/// whether this server builds the language at all is said before.
type Detect<'a> = Box<dyn FnOnce() -> Result<Detection, Said> + 'a>;

/// Picks the language for a checkout, by its place in `languages` (id, what the
/// server does for it, description): the first
/// whose `detect` list names a file that is there. A refusal of one language
/// counts only when no language builds. A tree nobody knows is an error naming
/// what was looked for.
pub fn select_from<'a>(
    languages: &[(&str, &'static dyn BuildBackend, &'a Language)],
    src: &'a Path,
    binary: Option<&'a str>,
    package: Option<&'a str>,
) -> Result<(usize, Detect<'a>), Said> {
    let mut refused = None;
    for (at, &(id, backend, language)) in languages.iter().enumerate() {
        match first_hit(src, language)? {
            // A hit is final, with its errors (bad `binary`, unparsable manifest).
            // The server's own habit; whoever names another plugin first means it.
            Hit::Build(file) if id != backend.id() || !backend.yields(src, file) => {
                let detect = move || backend.detect(src, file, binary, package)?.ok_or_else(|| said!("{file} not found in project repository root", file));
                return Ok((at, Box::new(detect)));
            }
            Hit::Refuse(why) => {
                refused.get_or_insert(why);
            }
            Hit::Build(_) | Hit::None => {}
        }
    }
    Err(refused.unwrap_or_else(|| {
        let files: Vec<&str> = languages.iter().flat_map(|(_, _, l)| l.detect.iter().map(|d| d.file.as_str())).collect();
        said!("No supported project found in project repository root (looked for {files})", files = files.join(", "))
    }))
}

impl Detection {
    /// Narrows the build to several named programs (`binaries` of a request).
    pub fn select_binaries(&mut self, names: &[String], package: Option<&str>) {
        match self {
            // The C guest splits the list on commas; no name can hold one.
            Detection::C(c) => c.binary = Some(names.join(",")),
            Detection::Rust(mode) => *mode = rust::BuildMode::Binaries(names.to_vec(), package.map(str::to_string)),
        }
    }
}

/// Everything a backend needs to build one job.
pub struct BuildRequest<'a> {
    /// Checked-out source tree.
    pub src: &'a Path,
    /// Result of `detect` for this tree and request.
    pub detection: &'a Detection,
    /// Compiler flags in effect (config flags plus PGO flags).
    pub flags: &'a str,
    /// Feature list from the evaluated build configuration.
    pub features: &'a [String],
    /// Environment for the build command.
    pub env: &'a HashMap<String, String>,
    pub target: Option<&'a str>,
    /// Directory the archive is written to.
    pub artifacts_dir: &'a Path,
    /// Archive file name inside `artifacts_dir`.
    pub archive_name: &'a str,
    pub timeout_secs: u64,
}

/// A finished build: the packaged archive.
pub struct BuildOutput {
    pub archive_path: PathBuf,
}

/// Why a build did not produce an archive.
#[derive(Debug)]
pub enum BuildError {
    /// The job fails with this message (recorded in the database, webhook).
    Failed(Said),
    /// Server-side problem: `process_job` itself returns an error and the
    /// job is not marked failed (this is how the cargo code always behaved
    /// for non-UTF8 paths).
    Internal(Said),
}

pub trait BuildBackend: Send + Sync {
    /// Stable identifier, part of the cache key.
    fn id(&self) -> &'static str;
    /// The language in the shape of a manifest's `language` part.
    fn language(&self) -> &'static Language;

    // What the manifest's `language` part has no field for.

    /// The target a job is built for, from the requested one and the profile.
    fn target(&self, requested: Option<&str>, hardware: &schema::HardwareProfile) -> Option<String>;
    /// Whether this server can build for `target` at all (`in_vm`: in the sandbox).
    fn check_environment(&self, _target: Option<&str>, _in_vm: bool) -> Result<(), Said> {
        Ok(())
    }
    /// The language's own root file system; `None` is the sandbox's default.
    fn root_image(&self, _cfg: &Config) -> Result<Option<PathBuf>, Said> {
        Ok(None)
    }
    /// What the flags add to the cache key beyond themselves, under `cflags`.
    /// `own_script`: the server's guest script builds, not a plugin's program.
    fn flags_key_suffix(&self, _target: Option<&str>, _hardware: &schema::HardwareProfile, _own_script: bool) -> Result<String, Said> {
        Ok(String::new())
    }
    /// Flags the language puts in front of all others in every compiler call.
    fn wrapper_flags(&self, _target: Option<&str>, _hardware: &schema::HardwareProfile) -> Result<Vec<&'static str>, Said> {
        Ok(Vec::new())
    }
    /// A target for which a CPU without extensions is nothing to warn about.
    fn plain_target(&self, _target: Option<&str>) -> bool {
        false
    }
    /// The source languages SWARog Ext link rules can name; none: no link rules.
    fn link_languages(&self) -> &'static [&'static str] {
        &[]
    }
    /// An addition to the options of the cache key of a job that names a package.
    fn package_key_suffix(&self) -> &'static str {
        ""
    }
    /// Whether a scan of this language's build can say what SWARog could do.
    fn swarog_hint(&self) -> bool {
        false
    }
    /// The build system as the plan names it.
    fn build_system(&self, detection: &Detection) -> String;
    /// Effective CMake arguments (`koval.toml`, then the request), or why they
    /// are refused.
    fn cmake_args(&self, _detection: &Detection, raw_toml: &str, request: &[String]) -> Result<Vec<String>, Said> {
        if request.is_empty() && c::toml_cmake_args(raw_toml)?.is_empty() {
            return Ok(Vec::new());
        }
        Err(said!("cmake_args are only supported for C/C++ projects built with CMake, not for this project"))
    }
    /// Whether a checkout with this file is left to the languages asked later.
    fn yields(&self, _src: &Path, _file: &str) -> bool {
        false
    }
    /// `file`: the one of the language's `detect` list that was found.
    /// `Ok(None)` when the tree is not a project of this backend, `Err` when
    /// it is but the request cannot be satisfied.
    fn detect(
        &self,
        src: &Path,
        file: &str,
        binary: Option<&str>,
        package: Option<&str>,
    ) -> Result<Option<Detection>, Said>;
    /// Toolchain identification for the cache key.
    fn tool_versions(&self, src: &Path) -> String;
    /// One build in a microVM, with or without SWARog. `vendor` holds
    /// what the core fetched (`language.fetch`, or `[[fetch]]`); `vm_id` names the
    /// VM's job directories (the job id, or a fresh UUID for a rebuild).
    fn run_in_vm(
        &self,
        cfg: &Config,
        v: &VmJob,
        vendor: Option<&Path>,
        vm_id: &str,
        with_swarog: bool,
    ) -> Result<VmRun, RunError>;
    /// Build and package.
    fn build(&self, req: &BuildRequest) -> Result<BuildOutput, BuildError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifests of the plugin format's own examples.
    fn example(id: &str) -> serde_json::Value {
        let text = include_str!("../../../../formats/plugin/tests/samples/examples.json");
        let all: serde_json::Value = serde_json::from_str(text).unwrap();
        all["manifests"][id].clone()
    }

    /// The format's parser on the C example with this `language` part.
    fn manifest_takes(language: &Language) -> Result<(), String> {
        let mut m = example("c");
        m["language"] = serde_json::to_value(language).unwrap();
        let bytes = koval_provenance::jcs::canonicalize(&m).unwrap();
        koval_plugin_format::manifest::Manifest::parse(&bytes).map(|_| ()).map_err(|e| e.to_string())
    }

    /// The examples are the manifests of `plugins/c` and `plugins/rust`
    /// (`scripts/check-language-plugins.py`).
    #[test]
    fn the_descriptions_are_those_of_the_manifests() {
        for backend in all() {
            assert_eq!(serde_json::to_value(backend.language()).unwrap(), example(backend.id())["language"]);
            manifest_takes(backend.language()).unwrap();
        }
    }

    #[test]
    fn meson_is_refused_only_when_nobody_else_builds() {
        let tree = |files: &[&str]| {
            let d = std::env::temp_dir().join(format!("koval_select_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&d).unwrap();
            for f in files {
                std::fs::write(d.join(f), "[package]\nname = \"x\"\nversion = \"0.1.0\"\n").unwrap();
            }
            let r = select(&d, None, None).map(|(b, _)| b.id());
            std::fs::remove_dir_all(&d).ok();
            r
        };
        assert_eq!(tree(&["meson.build", "Cargo.toml"]), Ok("rust"));
        assert_eq!(tree(&["meson.build"]), Ok("c"));
        // Without the block it is refused as long as no language asked later takes it.
        let mut c = c::CBackend.language().clone();
        c::with_blocks(&mut c, &[("nasm".to_string(), "/b".into())].into());
        let refuses = |l: &Language| l.detect.iter().filter(|d| d.refuse.is_some()).map(|d| d.file.clone()).collect::<Vec<_>>();
        assert_eq!(refuses(&c), ["meson.build"]);
        let mut c = c::CBackend.language().clone();
        c::with_blocks(&mut c, &[(crate::blocks::MESON.to_string(), "/b".into())].into());
        assert!(refuses(&c).is_empty());
    }

    /// The answer is about the checkout: where a link points makes no difference.
    #[test]
    fn a_link_named_like_the_manifest_is_judged_by_its_name() {
        let root = std::env::temp_dir().join(format!("koval_link_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        std::fs::write(root.join("there"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("there"), root.join("a/Cargo.toml")).unwrap();
        std::os::unix::fs::symlink(root.join("not-there"), root.join("b/Cargo.toml")).unwrap();
        let answers = (takes_build_options(&root.join("a")), takes_build_options(&root.join("b")));
        let without = takes_build_options(&root);
        std::fs::remove_dir_all(&root).ok();
        assert_eq!((answers, without), ((false, false), true));
    }

    /// Whether this is the C/C++ language is asked in `backend/` only.
    #[test]
    fn the_core_does_not_ask_whether_it_is_c() {
        fn read(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() && !path.ends_with("backend") {
                    read(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    out.push((path, text));
                }
            }
        }
        let asks = |text: &str, what: &str| {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            text.match_indices(what).any(|(at, _)| !text[at + what.len()..].starts_with(word))
        };
        let mut files = Vec::new();
        read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        for name in ["worker.rs", "planning.rs", "sandbox/mod.rs"] {
            assert!(files.iter().any(|(p, _)| p.ends_with(name)), "{name} was not read");
        }
        for (path, text) in &files {
            for what in ["is_c", "Detection::C", "backend_id == \"c\""] {
                assert!(!asks(text, what), "{}: {what}", path.display());
            }
        }
    }
}
