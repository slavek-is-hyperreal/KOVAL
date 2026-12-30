//! What goes into a program. A component that cannot be compared stays in the
//! list, so that the report can say what was not looked at.
//!
//! The list is stored and compared again when data arrives (G2), so it holds
//! no credentials and no host paths.

use super::database::clean;
use super::testparts::{only_for_tests, Package};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const MAX_LOCK_BYTES: usize = 16 << 20;
const MAX_PACKAGES: usize = 20_000;
const MAX_NAME_CHARS: usize = 256;
const MAX_MEMBERS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Source {
    CratesIo,
    /// Another registry: the crates.io advisories do not speak of it.
    OtherRegistry { registry: String },
    /// A Cargo dependency from git.
    Git { repository: String, commit: String },
    /// A directory: copied or vendored code, of unknown origin.
    Path,
    /// A crate of the project itself.
    Own,
    /// A git submodule.
    Submodule { repository: String, commit: String },
    /// The commit that is built.
    Project { repository: String, commit: String },
    /// A Debian *source* package of one release (`13`).
    Debian { release: String },
    /// A Debian binary package whose source package is not known.
    GuestBinary,
    /// A shared library that a binary loads, version unknown.
    SharedLibrary,
    /// C and C++ code that lies in the repository.
    CopiedSource,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Component {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(flatten)]
    pub source: Source,
    /// Only tests of the project use it ([`super::testparts`]): it does not get
    /// into the program.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tests_only: bool,
}

/// A list that should have been read and could not be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub list: String,
    pub why: String,
}

#[derive(Debug, Clone, Default)]
pub struct Inventory {
    pub components: Vec<Component>,
    pub failed: Vec<Failure>,
}

/// A repository address in one form: no credentials, query, `.git` or
/// trailing slash; scheme and host in lower case (GitHub and GitLab paths too).
pub fn repository(url: &str) -> String {
    let url = clean(url, 2048);
    let url = url.split(['?', '#']).next().unwrap_or("");
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (format!("{}://", s.to_ascii_lowercase()), r),
        None => (String::new(), url),
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let path = if matches!(host.as_str(), "github.com" | "gitlab.com") { path.to_ascii_lowercase() } else { path.to_string() };
    format!("{scheme}{host}/{path}")
}

fn lock_source(name: &str, source: Option<&str>, own: &[String]) -> Source {
    let Some(source) = source else {
        return if own.iter().any(|o| o == name) { Source::Own } else { Source::Path };
    };
    if let Some(git) = source.strip_prefix("git+") {
        let commit = git.rsplit_once('#').map(|(_, c)| clean(c, 64)).unwrap_or_default();
        return Source::Git { repository: repository(git), commit };
    }
    match source {
        "registry+https://github.com/rust-lang/crates.io-index" | "sparse+https://index.crates.io/" => Source::CratesIo,
        other => Source::OtherRegistry { registry: repository(other.split_once('+').map_or(other, |(_, u)| u)) },
    }
}

/// The packages of a `Cargo.lock`. It also lists packages that a build leaves
/// out (other systems, features that are off); they are compared too.
/// `own`: names of the project's workspace members; `tests`: what only its
/// tests use.
pub fn cargo_lock(text: &str, own: &[String], tests: &BTreeSet<Package>) -> Result<Vec<Component>, String> {
    #[derive(Deserialize)]
    struct Lock {
        package: Vec<Package>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
        version: String,
        source: Option<String>,
    }
    if text.len() > MAX_LOCK_BYTES {
        return Err("Cargo.lock is too large".to_string());
    }
    // The parser's message quotes the file: not repeated.
    let lock: Lock = toml::from_str(text).map_err(|_| "Cargo.lock cannot be read".to_string())?;
    if lock.package.is_empty() || lock.package.len() > MAX_PACKAGES {
        return Err("Cargo.lock has no packages or too many".to_string());
    }
    let plain = |s: &str| !s.is_empty() && clean(s, MAX_NAME_CHARS) == s;
    lock.package
        .into_iter()
        .map(|p| {
            if !plain(&p.name) || !plain(&p.version) {
                return Err("Cargo.lock has a name or version that is not text".to_string());
            }
            let source = lock_source(&p.name, p.source.as_deref(), own);
            // Cargo takes no other names from a registry, and they are shown in
            // commands to copy.
            if source == Source::CratesIo && (p.name.starts_with('-') || !p.name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))) {
                return Err("Cargo.lock has a name that crates.io cannot have".to_string());
            }
            let of_lock = (p.name, p.version, p.source);
            let tests_only = tests.contains(&of_lock);
            Ok(Component { tests_only, name: of_lock.0, version: Some(of_lock.1), source })
        })
        .collect()
}

/// The installed packages of a Debian system, from its `/var/lib/dpkg/status`,
/// by the *source* package, which is what Debian's advisories name.
pub fn debian_packages(status: &str, release: &str) -> Result<Vec<Component>, String> {
    let mut out = Vec::new();
    for paragraph in status.split("\n\n").filter(|p| !p.trim().is_empty()) {
        let field = |name: &str| paragraph.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(": ")).map(str::trim);
        if !field("Status").is_some_and(|s| s.ends_with(" installed")) {
            continue;
        }
        let (Some(package), Some(version)) = (field("Package"), field("Version")) else { return Err("the list of packages has one without a name or a version".to_string()) };
        // Only the headers of a kernel that never runs.
        if package == "linux-libc-dev" {
            continue;
        }
        // `Source: gcc-14 (14.2.0-19)`; the version stands there when it differs.
        let (name, source_version) = field("Source").map_or((package, None), |s| s.split_once(" (").map_or((s, None), |(n, v)| (n, Some(v.trim_end_matches(')')))));
        out.push(Component { tests_only: false, name: clean(name, MAX_NAME_CHARS), version: Some(clean(source_version.unwrap_or(version), MAX_NAME_CHARS)), source: Source::Debian { release: clean(release, 20) } });
        if out.len() > MAX_PACKAGES {
            return Err("the list of packages is too long".to_string());
        }
    }
    if out.is_empty() {
        return Err("the list of packages is empty".to_string());
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// The names of the project's own crates, for [`cargo_lock`]: the root package
/// and the workspace members that the root manifest names (a path, or `dir/*`).
/// Read from the checkout without running cargo. A crate that cannot be read
/// this way counts as a directory of unknown origin.
pub fn own_packages(root: &Path) -> Vec<String> {
    let Ok(root) = root.canonicalize() else { return Vec::new() };
    // The manifest of a directory inside the checkout, links included.
    let manifest = |dir: PathBuf| -> Option<toml::Value> {
        let dir = dir.canonicalize().ok().filter(|d| d.starts_with(&root))?;
        toml::from_str(&crate::worker::read_project_file(&dir.join("Cargo.toml")).ok()??).ok()
    };
    let name = |m: &toml::Value| m.get("package")?.get("name")?.as_str().map(str::to_string);
    let Some(top) = manifest(root.clone()) else { return Vec::new() };
    let mut out: Vec<String> = name(&top).into_iter().collect();
    let members = top.get("workspace").and_then(|w| w.get("members")).and_then(|m| m.as_array());
    let mut dirs = Vec::new();
    for m in members.into_iter().flatten().filter_map(|m| m.as_str()).take(MAX_MEMBERS) {
        let (path, all) = m.strip_suffix("/*").map_or((m, false), |p| (p, true));
        if crate::submodules::validate_path(path).is_err() {
            continue;
        }
        if all {
            let found = std::fs::read_dir(root.join(path)).into_iter().flatten().flatten();
            dirs.extend(found.map(|e| e.path()).take(MAX_MEMBERS));
        } else {
            dirs.push(root.join(path));
        }
    }
    out.extend(dirs.into_iter().take(MAX_MEMBERS).filter_map(|d| name(&manifest(d)?)));
    out.sort();
    out.dedup();
    out
}

impl Inventory {
    /// Takes the result of reading `Cargo.lock` (`Ok(None)`: there is none) of
    /// the checkout `root`.
    pub fn add_cargo_lock(&mut self, read: Result<Option<String>, String>, root: &Path) {
        let parsed = read.and_then(|t| t.ok_or_else(|| "there is no Cargo.lock".to_string())).and_then(|t| cargo_lock(&t, &own_packages(root), &only_for_tests(root, &t)));
        match parsed {
            Ok(c) => self.components.extend(c),
            Err(why) => self.failed.push(Failure { list: "cargo_lock".to_string(), why: clean(&why, 300) }),
        }
    }

    pub fn add_submodules(&mut self, subs: &[crate::submodules::SubmoduleInfo]) {
        self.components.extend(subs.iter().map(|s| Component {
            tests_only: false,
            name: clean(&s.path, 1024),
            version: None,
            source: Source::Submodule { repository: repository(&s.url), commit: clean(&s.commit, 64) },
        }));
    }

    pub fn add_project(&mut self, url: &str, commit: &str) {
        let repo = repository(url);
        self.components.push(Component { tests_only: false, name: repo.clone(), version: None, source: Source::Project { repository: repo, commit: clean(commit, 64) } });
    }

    /// C and C++ projects: code copied into the repository is not identified.
    pub fn add_copied_sources(&mut self) {
        self.components.push(Component { tests_only: false, name: "C and C++ code in the repository".to_string(), version: None, source: Source::CopiedSource });
    }
}
