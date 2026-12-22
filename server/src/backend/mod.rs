//! Build backends. The worker keeps everything that is language independent
//! (job state, source fetch, `koval.toml` evaluation, PGO bookkeeping, cache,
//! hashing, artifact records, webhooks); a backend knows how to recognise a
//! project, identify its toolchain and turn a checkout into an archive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub mod c;
pub mod rust;

/// Result of a successful `detect`: the backend-specific build plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detection {
    Rust(rust::BuildMode),
    C(c::CDetection),
}

impl Detection {
    /// The cargo build mode, for the Rust backend only.
    pub fn rust_mode(&self) -> Option<&rust::BuildMode> {
        match self {
            Detection::Rust(m) => Some(m),
            Detection::C(_) => None,
        }
    }
}

/// Picks the backend for a checkout. Priority: `Cargo.toml` (Rust) first,
/// then the C/C++ build systems (see `c::CBackend`). A tree with none of them
/// is an error naming what was looked for.
pub fn select(
    src: &Path,
    binary: Option<&str>,
    package: Option<&str>,
) -> Result<(&'static dyn BuildBackend, Detection), String> {
    static RUST: rust::RustBackend = rust::RustBackend;
    static C: c::CBackend = c::CBackend;
    // An existing Cargo.toml always selects the Rust backend, including its
    // errors (bad `binary`, unparsable manifest).
    if crate::worker::read_project_file(&src.join("Cargo.toml"))?.is_some() {
        let d = RUST.detect(src, binary, package)?.ok_or("Cargo.toml not found in project repository root")?;
        return Ok((&RUST, d));
    }
    if let Some(d) = C.detect(src, binary, package)? {
        return Ok((&C, d));
    }
    Err("No supported project found in project repository root (looked for Cargo.toml, CMakeLists.txt, meson.build, configure, Makefile)".to_string())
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
    Failed(String),
    /// Server-side problem: `process_job` itself returns an error and the
    /// job is not marked failed (this is how the cargo code always behaved
    /// for non-UTF8 paths).
    Internal(String),
}

pub trait BuildBackend: Send + Sync {
    /// Stable identifier, part of the cache key.
    fn id(&self) -> &'static str;
    /// `Ok(None)` when the tree is not a project of this backend, `Err` when
    /// it is but the request cannot be satisfied.
    fn detect(
        &self,
        src: &Path,
        binary: Option<&str>,
        package: Option<&str>,
    ) -> Result<Option<Detection>, String>;
    /// Toolchain identification for the cache key.
    fn tool_versions(&self, src: &Path) -> String;
    /// Build and package.
    fn build(&self, req: &BuildRequest) -> Result<BuildOutput, BuildError>;
}
