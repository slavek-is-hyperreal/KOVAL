//! What is in a package, looked at when it is imported and shown before
//! anybody consents (`formats/plugin-check` holds the examination itself).
//!
//! 1. The server unpacks the images: `unsquashfs` in a sandbox of its own.
//! 2. A child in the reader's sandbox reads the files and the unpacked images.
//!    It sees nothing else, and can write nothing.
//! 3. The server takes the answer as words of a stranger: known kinds, clean
//!    and bounded. What it saw itself (an image that could not be unpacked, a
//!    reading that did not end) stands apart and is never cut.
//!
//! **Nothing here refuses a package.** What could not be looked at is a finding
//! itself, so a crash never looks like "nothing found"; whoever consents reads
//! it. The child read hostile files: one that was taken over can hide what it
//! saw or name files that are not there, and has no sentence of its own.

use super::store::{in_sandbox, remove_tree, Ended};
use super::Refused;
use koval_plugin_check::report::Report;
use koval_plugin_check::{check, image, Finding, Level, Tree};
use koval_plugin_format::manifest::Manifest;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// First argument of the server binary that reads one unpacked package.
pub const SUBCOMMAND: &str = "__plugin-look";

/// Time for the whole look. The lock of the store is held meanwhile.
const AT_LEAST: Duration = Duration::from_secs(120);
/// Bytes of the package a second. Measured: 870 MB in 52 s with the import
/// itself. A look that has no time left says so and refuses nothing.
const RATE: u64 = 8 << 20;
const MAX_ANSWER: u64 = 8 << 20;
const MAX_ASK: u64 = 4 << 20;

/// Where the child finds the files and the unpacked images.
const FILES: &str = "/files";
const WORK: &str = "/work";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// The canonical JSON, as it was signed.
    manifest: String,
    trees: Vec<Tree>,
    /// After so many seconds the reading ends with what it has.
    seconds: u64,
}

/// What the child says.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Told {
    report: Report,
    /// Whether it read everything: said by the process that waited for the one
    /// that read.
    ended: bool,
}

pub(super) fn time_to_look(bytes: u64) -> Duration {
    AT_LEAST + Duration::from_secs(bytes.min(koval_plugin_format::manifest::MAX_ZIP) / RATE)
}

fn not_looked_at(why: &str) -> Finding {
    Finding::new(Level::Warning, "not_judged", "", why)
}

/// The time of the child for reading, out of what it has for everything: the
/// rest is for handing over what it found.
fn time_to_tell(time: Duration) -> Duration {
    time.saturating_sub((time / 10).min(Duration::from_secs(30)))
}

/// Looks at the files of `m`, each in `files` under its number. `work` is a
/// name for a new folder, which the clean-up of the store removes.
pub(super) fn look(sandbox: &Path, m: &Manifest, manifest: &[u8], files: &Path, work: &Path, reserve: u64) -> Result<Report, Refused> {
    let until = Instant::now() + time_to_look(m.files.iter().fold(0, |n, f| n.saturating_add(f.bytes)));
    std::fs::DirBuilder::new().mode(0o700).create(work)?;
    let (trees, unread) = check::images(m, files, work, &image::Room { reserve, until });
    let read = read_in_child(sandbox, manifest, files, work, trees, until.saturating_duration_since(Instant::now()));
    // An image may be made so that it cannot be deleted; the findings count
    // all the same, and the clean-up tries again.
    if let Err(e) = remove_tree(work) {
        tracing::warn!("plugin store: {} cannot be deleted now: {e}", work.display());
    }
    let report = match read {
        Ok(Some(Told { report, ended: true })) => report,
        Ok(Some(Told { report, ended: false })) => report.with_own(&[not_looked_at("limit")]),
        Ok(None) => Report::default().with_own(&[not_looked_at("limit")]),
        // The sandbox worked a moment ago, for the reader of the package.
        Err(Refused::NoSandbox) => Report::default().with_own(&[Finding::new(Level::Warning, "not_read", "", "no_sandbox")]),
        Err(e) => return Err(e),
    };
    Ok(report.with_own(&unread))
}

fn read_in_child(sandbox: &Path, manifest: &[u8], files: &Path, work: &Path, trees: Vec<Tree>, time: Duration) -> Result<Option<Told>, Refused> {
    let program = File::open("/proc/self/exe")?;
    let manifest = String::from_utf8(manifest.to_vec()).map_err(|e| Refused::Failed(e.to_string()))?;
    let ask = serde_json::to_vec(&Ask { manifest, trees, seconds: time_to_tell(time).as_secs() }).map_err(|e| Refused::Failed(e.to_string()))?;
    let call = [format!("/proc/self/fd/{}", program.as_raw_fd()), SUBCOMMAND.to_string()];
    let Ended { good, answer, .. } = in_sandbox(sandbox, &[(files, FILES), (work, WORK)], &[&program], &call, ask, MAX_ANSWER, time)?;
    let told = serde_json::from_slice::<Told>(&answer).ok().filter(|_| good);
    Ok(told.map(|t| Told { report: t.report.of_a_reader(), ended: t.ended }))
}

/// The child: one [`Ask`] comes on its input, one [`Told`] goes to its
/// output. It has one thread, as [`check::read()`] needs.
#[expect(clippy::disallowed_methods, reason = "the answer of a helper process")]
pub fn child_main() -> i32 {
    let mut asked = Vec::new();
    if std::io::stdin().take(MAX_ASK).read_to_end(&mut asked).is_err() {
        return 1;
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(&asked) else { return 2 };
    let Ok(m) = Manifest::parse(ask.manifest.as_bytes()) else { return 2 };
    let found = check::read(&m, Path::new(FILES), Path::new(WORK), &ask.trees, Duration::from_secs(ask.seconds));
    let ended = !found.findings.iter().any(|f| f.own);
    match serde_json::to_vec(&Told { report: Report::new(&found).of_a_reader(), ended }) {
        Ok(a) if std::io::stdout().write_all(&a).is_ok() => 0,
        _ => 1,
    }
}
