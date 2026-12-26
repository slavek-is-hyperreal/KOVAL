//! The one place where the server starts `git`.
//!
//! It works on repositories of strangers, so nothing of this computer takes
//! part (git(1), git-config(1), git-init(1), gitattributes(5)):
//!
//! - no configuration or attributes of the system or the account
//!   (`GIT_CONFIG_NOSYSTEM`, `GIT_CONFIG_GLOBAL`, `GIT_ATTR_NOSYSTEM`, a
//!   `HOME` that does not exist, so no `.netrc` either). A filter that a
//!   repository names, LFS for example, is then not defined, and git takes the
//!   file as it is stored;
//! - no templates, hooks, file system monitor, credential helpers, prompts or
//!   maintenance in the background;
//! - only the protocol of the caller. Addresses are checked and pinned in
//!   [`crate::source`], whose options the caller passes with the fetch.
//!
//! `HTTPS_PROXY`, `GIT_SSL_CAINFO` and the like still come from the server's
//! environment.

use crate::room::{Clock, Limits};
use crate::worker::run_watched;
use std::collections::HashMap;
use std::path::Path;
use std::process::Output;
use std::sync::atomic::AtomicBool;

const OPTIONS: [&str; 6] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "core.attributesFile=/dev/null",
    "credential.helper=",
    "gc.auto=0",
    "maintenance.auto=false",
];

/// `git init` with nothing from the template directory.
pub const INIT: [&str; 3] = ["init", "-q", "--template="];

fn environment(protocol: &str) -> HashMap<String, String> {
    [
        ("HOME", "/nonexistent"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        // Overrides every `protocol.*` setting.
        ("GIT_ALLOW_PROTOCOL", protocol),
        // For `source::is_redirect`.
        ("LC_ALL", "C"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .into()
}

/// What `git --version` prints.
pub fn version() -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("--version")
        .env_clear()
        .envs(std::env::var_os("PATH").map(|p| ("PATH", p)))
        .envs(environment(""))
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `git` for one source.
pub struct Git<'a> {
    /// The checkout of the project, its submodules inside; and what is fetched
    /// beside it.
    roots: Vec<&'a Path>,
    protocol: &'static str,
    limits: Limits,
    clock: &'a Clock,
}

impl<'a> Git<'a> {
    pub fn new(root: &'a Path, protocol: &'static str, clock: &'a Clock) -> Git<'a> {
        Git { roots: vec![root], protocol, limits: Limits::from_env(), clock }
    }

    /// `dir` counts too: it is written into, and shares the limits.
    pub fn and(mut self, dir: &'a Path) -> Git<'a> {
        self.roots.push(dir);
        self
    }

    /// Runs git in `dir`. An error ends the job: a limit, a cancel, or git
    /// cannot be started. What git itself refuses is in the output's status.
    pub fn run(&self, dir: &Path, args: &[&str]) -> Result<Output, String> {
        self.start(dir, args, None)
    }

    /// [`Git::run`] for a command that writes into the checkout.
    pub fn write(&self, dir: &Path, args: &[&str]) -> Result<Output, String> {
        self.limits.guard(&self.roots, |stop| self.start(dir, args, Some(stop)))?
    }

    fn start(&self, dir: &Path, args: &[&str], stop: Option<&AtomicBool>) -> Result<Output, String> {
        let prlimit = crate::room::prlimit(&self.limits);
        let dir_text = dir.to_string_lossy();
        let mut all: Vec<&str> = Vec::new();
        if Path::new(&prlimit[0]).is_file() {
            all.extend(prlimit.iter().map(String::as_str));
        }
        all.push("git");
        all.extend(OPTIONS.iter().flat_map(|o| ["-c", o]));
        all.extend(["-C", &dir_text]);
        all.extend_from_slice(args);
        let (program, args) = (all[0], &all[1..]);
        run_watched(program, args, &environment(self.protocol), dir, self.clock.left()?, stop).map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => self.clock.over(),
            crate::worker::CANCELLED_KIND => e.to_string(),
            _ => format!("git cannot be started: {e}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_command_line_and_the_repository_configure_git() {
        let d = std::env::temp_dir().join(format!("koval_git_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        let clock = Clock::start(&d, 60);
        let git = Git::new(&d, "https", &clock);
        assert!(git.write(&d, &INIT).unwrap().status.success());
        assert!(!d.join(".git/hooks").exists() && !d.join(".git/info").exists(), "templates");
        let o = git.run(&d, &["config", "--list", "--show-origin"]).unwrap();
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(o.status.success() && text.contains("command line:\tcredential.helper=\n"), "{text}");
        assert!(text.lines().all(|l| l.starts_with("command line:") || l.starts_with("file:.git/config\t")), "{text}");
        // Another protocol than the caller's.
        let o = git.run(&d, &["ls-remote", "file:///nonexistent"]).unwrap();
        assert!(String::from_utf8_lossy(&o.stderr).contains("'file' not allowed"), "{o:?}");
        assert!(version().unwrap().starts_with("git version "));
        std::fs::remove_dir_all(d).ok();
    }
}
