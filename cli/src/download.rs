//! `koval job download`: the result of a build, streamed into a temporary
//! file next to its final place, checked, and only then given its name.

use crate::render::{Output, Painter, Renderer};
use crate::{archive, interrupt};
use koval_core::error::{ErrorCode, KovalError};
use koval_core::text::one_line;
use koval_core::ApiClient;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The document `downloaded`.
#[derive(Debug, Clone, Serialize)]
pub struct Downloaded {
    pub job: String,
    pub file: String,
    pub bytes: u64,
    /// SHA-256 of the file as written.
    pub sha256: String,
    /// Whether the server stated a SHA-256 and it matched.
    pub checked: bool,
    /// Directory the archive was unpacked into (`--extract`).
    pub extracted: Option<String>,
    /// How to check the signatures, when the server has a provenance bundle.
    pub verify_command: Option<String>,
}

impl Downloaded {
    pub fn human(&self, p: Painter) -> String {
        let check = if self.checked { "matches the server's" } else { "not checked: the server stated none" };
        let mut out = format!("Downloaded {} ({} bytes)\n  SHA-256: {} ({check})\n", one_line(&self.file), self.bytes, self.sha256);
        if let Some(dir) = &self.extracted {
            out += &format!("  Unpacked into {}\n", one_line(dir));
        }
        if let Some(c) = &self.verify_command {
            out += &format!("  {} {}\n", p.bold("Signed; verify with:"), one_line(c));
        }
        out
    }
}

/// Longest pause in a transfer before it counts as broken.
const SILENCE: Duration = Duration::from_secs(60);

fn local(what: &str, path: &Path, e: std::io::Error) -> KovalError {
    KovalError::new(ErrorCode::LocalIo, format!("cannot {what} {}: {e}", path.display()))
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn refuse_existing(path: &Path, force: bool) -> Result<(), KovalError> {
    if !force && exists(path) {
        return Err(KovalError::new(ErrorCode::LocalIo, format!("{} already exists", path.display()))
            .with_hint("Pass --force to replace it, or choose another --output."));
    }
    Ok(())
}

/// A word of a shell command.
fn shell_word(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./=+".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Only a finished, successful job has a result; the server's answer for the
/// download alone cannot tell the other states apart.
fn require_done(api: &ApiClient, job: &str) -> Result<Option<String>, KovalError> {
    let view = api.job_status(job)?;
    match view.status.status.as_str() {
        "done" => Ok(view.artifact_sha256),
        "failed" => {
            let why = view.status.error_msg.unwrap_or_else(|| "build failed".to_string());
            Err(KovalError::new(ErrorCode::BuildFailed, format!("job {job} failed, there is nothing to download: {why}")))
        }
        "cancelled" => Err(KovalError::new(ErrorCode::Cancelled, format!("job {job} was cancelled, there is nothing to download"))),
        other => Err(KovalError::new(ErrorCode::NotFinished, format!("job {job} is still '{other}'"))
            .with_hint(format!("Wait for it: koval job wait {job}"))),
    }
}

/// Streams the body into `part`; returns its length and SHA-256 after
/// comparing both with what the server stated.
fn fetch(api: &ApiClient, job: &str, part: &Path, status_sha: Option<String>) -> Result<(u64, String, bool), KovalError> {
    let mut stream = api.artifact(job)?;
    interrupt::unfinished(part.to_path_buf());
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(part).map_err(|e| local("create", part, e))?;
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    while let Some(chunk) = stream.next_chunk(SILENCE)? {
        file.write_all(&chunk).map_err(|e| local("write", part, e))?;
        hash.update(&chunk);
        bytes += chunk.len() as u64;
    }
    file.sync_all().map_err(|e| local("write", part, e))?;
    if let Some(length) = stream.length.filter(|l| *l != bytes) {
        return Err(KovalError::new(ErrorCode::Network, format!("download interrupted: {bytes} of {length} bytes")));
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let stated: Vec<String> = [stream.sha256.take(), status_sha].into_iter().flatten().collect();
    if let Some(want) = stated.iter().find(|w| !w.eq_ignore_ascii_case(&got)) {
        return Err(KovalError::new(ErrorCode::VerifyFailed, format!("the downloaded file has SHA-256 {got}, the server states {want}; the file was removed"))
            .with_hint("Do not use the artifact. Try the download again."));
    }
    Ok((bytes, got, !stated.is_empty()))
}

/// Gives the complete file its name. Without `force` an existing file is never
/// replaced, also not one that appeared during the download.
fn publish(part: &Path, target: &Path, force: bool) -> Result<(), KovalError> {
    if !force {
        match std::fs::hard_link(part, target) {
            Ok(()) => {
                interrupt::remove(part);
                return Ok(());
            }
            // File systems without hard links: check again, then rename.
            Err(_) => refuse_existing(target, false)?,
        }
    }
    std::fs::rename(part, target).map_err(|e| local("write", target, e))
}

fn verify_command(api: &ApiClient, job: &str, file: &Path) -> Option<String> {
    // No bundle (404) or no answer: nothing to say; the download stands.
    api.provenance_bundle(job).ok()?;
    let keys = if crate::default_pinned_keys().is_file() { "" } else { " --fetch-keys" };
    Some(format!("koval verify {} --job {job}{keys}", shell_word(&file.to_string_lossy())))
}

pub fn run(r: &Renderer, connect: &dyn Fn() -> Result<ApiClient, KovalError>, job: &str, dir: &str, unpack: Option<archive::Limits>, force: bool) -> Result<Output, KovalError> {
    crate::check_job_id(job)?;
    let api = connect()?;
    let status_sha = require_done(&api, job)?;
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| local("make the directory", &dir, e))?;
    let target = dir.join(format!("{job}.tar.gz"));
    let unpacked = dir.join(job);
    refuse_existing(&target, force)?;
    if unpack.is_some() {
        refuse_existing(&unpacked, force)?;
    }
    interrupt::watch(r.mode, interrupt::downloading(job));
    let part = dir.join(format!(".{job}.tar.gz.{}.partial", std::process::id()));
    let fetched = fetch(&api, job, &part, status_sha).and_then(|f| publish(&part, &target, force).map(|()| f));
    interrupt::remove(&part);
    let (bytes, sha256, checked) = fetched?;
    let extracted = if let Some(limits) = unpack {
        let temp = dir.join(format!(".{job}.{}.partial", std::process::id()));
        interrupt::unfinished(temp.clone());
        std::fs::create_dir(&temp).map_err(|e| local("make the directory", &temp, e))?;
        let done = archive::extract(&target, &temp, limits).and_then(|()| {
            if force {
                interrupt::remove(&unpacked);
            }
            refuse_existing(&unpacked, false)?;
            std::fs::rename(&temp, &unpacked).map_err(|e| local("write", &unpacked, e))
        });
        interrupt::remove(&temp);
        done.map_err(|mut e| {
            e.message = format!("{} (the checked archive is kept: {})", e.message, target.display());
            e
        })?;
        Some(unpacked.to_string_lossy().into_owned())
    } else {
        None
    };
    Ok(Output::Downloaded(Downloaded {
        job: job.to_string(),
        file: target.to_string_lossy().into_owned(),
        bytes,
        sha256,
        checked,
        extracted,
        // A long transfer can outlive the access token.
        verify_command: connect().ok().and_then(|api| verify_command(&api, job, &target)),
    }))
}
