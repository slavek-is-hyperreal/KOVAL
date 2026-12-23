//! `koval job download`: the result of a build, streamed into a temporary
//! file next to its final place, checked, and only then given its name.

use crate::render::{Output, Painter, Renderer};
use crate::{archive, interrupt};
use koval_core::error::{ErrorCode, KovalError};
use koval_core::lang;
use koval_core::{text, tr, word};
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
    /// The programs among the unpacked files, as paths that can be run.
    pub programs: Vec<String>,
    /// The programs were built for this very machine.
    #[serde(skip)]
    pub here: bool,
    /// How to check the signatures, when the server has a provenance bundle.
    pub verify_command: Option<String>,
}

impl Downloaded {
    pub fn human(&self, p: Painter) -> String {
        let check = if self.checked { word!("matches the server's") } else { word!("not checked: the server stated none") };
        let mut out = tr!("Downloaded {file} ({bytes} bytes)\n  SHA-256: {sha256} ({check})\n", file = one_line(&self.file), bytes = self.bytes, sha256 = self.sha256, check);
        if let Some(dir) = &self.extracted {
            out += &tr!("  Unpacked into {dir}\n", dir = one_line(dir));
        }
        if let [first, rest @ ..] = self.programs.as_slice() {
            let first = p.bold(&one_line(&runnable(first)));
            out += &if self.here { tr!("  Ready, run it: {command}\n", command = first) } else { tr!("  Program: {command}\n", command = first) };
            for more in rest.iter().take(9) {
                out += &format!("    {}\n", one_line(&runnable(more)));
            }
            if rest.len() > 9 {
                out += &tr!("    and {count} more\n", count = rest.len() - 9);
            }
        }
        if let Some(c) = &self.verify_command {
            out += &format!("  {} {}\n", p.bold(word!("Signed; verify with:")), one_line(c));
        }
        out
    }
}

/// What to unpack, and where.
pub enum Unpack<'a> {
    No,
    /// Into `<dir>/<job>/`; a refused archive is an error.
    Required(archive::Limits),
    /// Into `<dir>/<name>/`, or `<dir>/<name>-<start of the job id>/` when that
    /// is taken. An archive that cannot be unpacked is still a good result.
    Beside { name: &'a str, here: bool },
}

/// A path as a shell runs it: a bare name would be looked up in PATH.
fn runnable(path: &str) -> String {
    let word = shell_word(path);
    if path.contains('/') { word } else { format!("./{word}") }
}

/// Executable programs under `dir`, sorted; libraries are not programs.
fn programs(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
            if kind.is_dir() {
                todo.push(path);
            } else if kind.is_file() && is_program(&path) {
                out.push(path.to_string_lossy().into_owned());
            }
        }
    }
    out.sort_by_key(|p| (p.matches('/').count(), p.clone()));
    out
}

fn is_program(path: &Path) -> bool {
    use std::io::Read;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if name.ends_with(".so") || name.contains(".so.") {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
            return false;
        }
    }
    let mut start = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && (start == *b"\x7fELF" || start.starts_with(b"#!"))
}

/// Longest pause in a transfer before it counts as broken.
const SILENCE: Duration = Duration::from_secs(60);

fn local(what: &str, path: &Path, e: std::io::Error) -> KovalError {
    let (path, e) = (path.display(), lang::io(&e));
    let what = match what {
        "create" => text!("cannot create {path}: {e}", path, e),
        "make the directory" => text!("cannot make the directory {path}: {e}", path, e),
        _ => text!("cannot write {path}: {e}", path, e),
    };
    KovalError::new(ErrorCode::LocalIo, what)
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn refuse_existing(path: &Path, force: bool) -> Result<(), KovalError> {
    if !force && exists(path) {
        return Err(KovalError::new(ErrorCode::LocalIo, text!("{path} already exists", path = path.display()))
            .with_hint(text!("Pass --force to replace it, or choose another --output.")));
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
            Err(KovalError::new(ErrorCode::BuildFailed, text!("job {job} failed, there is nothing to download: {why}", job, why)))
        }
        "cancelled" => Err(KovalError::new(ErrorCode::Cancelled, text!("job {job} was cancelled, there is nothing to download", job))),
        other => Err(KovalError::new(ErrorCode::NotFinished, text!("job {job} is still '{other}'", job, other))
            .with_hint(text!("Wait for it: koval job wait {job}", job))),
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
        return Err(KovalError::new(ErrorCode::Network, text!("download interrupted: {bytes} of {length} bytes", bytes, length)));
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let stated: Vec<String> = [stream.sha256.take(), status_sha].into_iter().flatten().collect();
    if let Some(want) = stated.iter().find(|w| !w.eq_ignore_ascii_case(&got)) {
        return Err(KovalError::new(ErrorCode::VerifyFailed, text!("the downloaded file has SHA-256 {got}, the server states {want}; the file was removed", got, want))
            .with_hint(text!("Do not use the artifact. Try the download again.")));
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

pub fn run(r: &Renderer, connect: &dyn Fn() -> Result<ApiClient, KovalError>, job: &str, dir: &str, unpack: Unpack, force: bool) -> Result<Output, KovalError> {
    crate::check_job_id(job)?;
    let api = connect()?;
    let status_sha = require_done(&api, job)?;
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| local("make the directory", &dir, e))?;
    let target = dir.join(format!("{job}.tar.gz"));
    let (limits, unpacked, required, here) = match unpack {
        Unpack::No => (None, dir.join(job), true, false),
        Unpack::Required(l) => (Some(l), dir.join(job), true, false),
        Unpack::Beside { name, here } => {
            let short: String = job.chars().take(8).collect();
            let free = [name.to_string(), format!("{name}-{short}"), job.to_string()].into_iter().map(|n| dir.join(n)).find(|p| !exists(p));
            (Some(archive::Limits { size_mib: archive::MAX_SIZE_MIB, entries: archive::MAX_ENTRIES }), free.unwrap_or_else(|| dir.join(job)), false, here)
        }
    };
    refuse_existing(&target, force)?;
    if limits.is_some() && required {
        refuse_existing(&unpacked, force)?;
    }
    interrupt::watch(r.mode, interrupt::downloading(job));
    let part = dir.join(format!(".{job}.tar.gz.{}.partial", std::process::id()));
    let fetched = fetch(&api, job, &part, status_sha).and_then(|f| publish(&part, &target, force).map(|()| f));
    interrupt::remove(&part);
    let (bytes, sha256, checked) = fetched?;
    let extracted = if let Some(limits) = limits {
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
        let done = done.map_err(|e| {
            let m = text!("{message_text} (the checked archive is kept: {target})", message_text = e.message_text(), target = target.display());
            e.with_message(m)
        });
        match done {
            Ok(()) => Some(unpacked.to_string_lossy().into_owned()),
            Err(e) if required => return Err(e),
            Err(e) => {
                if !r.mode.json {
                    eprintln!("{}", koval_core::text::plain(&e.message_text().show(lang::current())));
                }
                None
            }
        }
    } else {
        None
    };
    Ok(Output::Downloaded(Downloaded {
        job: job.to_string(),
        file: target.to_string_lossy().into_owned(),
        bytes,
        sha256,
        checked,
        programs: extracted.as_ref().map(|d| programs(Path::new(d))).unwrap_or_default(),
        here,
        extracted,
        // A long transfer can outlive the access token.
        verify_command: connect().ok().and_then(|api| verify_command(&api, job, &target)),
    }))
}
