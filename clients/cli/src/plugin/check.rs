//! `koval plugin check`: everything in a package is hostile, and the result is
//! "error", "warnings" or "nothing found", never "safe".

use super::image::{self, Unread};
use super::inspect::{self, Seen};
use super::screen::{Finding, Level, Report};
use super::{author, io_error, refused, Done, TempDir};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text;
use koval_plugin_format::manifest::{Manifest, ManifestData, PluginKind, Role};
use koval_plugin_format::package::{Package, Unproven};
use koval_plugin_format::publisher::{Publishers, Purpose};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The most one file may have to be looked into.
const MAX_FILE: u64 = 1 << 30;
/// The most files of one image that are looked into.
const MAX_WALK: usize = 500_000;
/// The most findings that are kept of one kind.
const MAX_KEPT: usize = 2000;

#[derive(Default)]
struct Findings {
    list: Vec<Finding>,
    totals: BTreeMap<&'static str, usize>,
    seen: HashSet<(&'static str, String, String, Option<u32>)>,
}

impl Findings {
    fn add(&mut self, f: Finding) {
        if !self.seen.insert((f.code, f.file.clone(), f.value.clone(), f.line)) {
            return;
        }
        let n = self.totals.entry(f.code).or_default();
        *n += 1;
        if *n <= MAX_KEPT {
            self.list.push(f);
        }
    }
}

struct Examined {
    manifest: Option<Manifest>,
    digest: Option<String>,
    signature: &'static str,
    /// Whether every part was looked at.
    complete: bool,
    findings: Findings,
}

fn finding(level: Level, code: &'static str, file: impl AsRef<str>, value: impl AsRef<str>) -> Finding {
    Finding::new(level, code, file.as_ref(), value.as_ref())
}

fn warning(code: &'static str, file: impl AsRef<str>, value: impl AsRef<str>) -> Finding {
    finding(Level::Warning, code, file, value)
}

fn refusal(e: koval_plugin_format::Error) -> Finding {
    let mut f = finding(Level::Error, "refused", "", e.text.english());
    f.text = Some(e.text);
    f
}

/// Reads a plain file of the unpacked package or image, without following a
/// link.
fn read(path: &Path) -> Option<Vec<u8>> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    f.take(MAX_FILE).read_to_end(&mut data).ok()?;
    Some(data)
}

/// What the image's own package database lists. The author's word: it sorts
/// the counts and lowers no warning.
fn listed(root: &Path) -> Option<HashSet<String>> {
    // No link of the image leads outside of it.
    let mut at = root.to_path_buf();
    for part in ["var", "lib", "dpkg", "info"] {
        at.push(part);
        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
            return None;
        }
    }
    let merged: Vec<&str> = ["bin", "sbin", "lib", "lib64", "lib32"].into_iter().filter(|d| std::fs::symlink_metadata(root.join(d)).is_ok_and(|m| m.is_symlink())).collect();
    let mut set = HashSet::new();
    let mut left: usize = 64 << 20;
    for entry in std::fs::read_dir(at).ok()?.flatten() {
        if !entry.file_name().to_string_lossy().ends_with(".list") {
            continue;
        }
        let Some(data) = read(&entry.path()).filter(|d| d.len() <= left) else { continue };
        left -= data.len();
        for line in String::from_utf8_lossy(&data).lines() {
            let p = line.trim_start_matches('/');
            let first = p.split('/').next().unwrap_or("");
            set.insert(if merged.contains(&first) { format!("usr/{p}") } else { p.to_string() });
        }
    }
    (!set.is_empty()).then_some(set)
}

/// Whether the absolute `path` of the image names a file, following the links
/// of the image inside the image.
fn exists_in(root: &Path, path: &str) -> bool {
    let mut parts: Vec<String> = path.split('/').rev().map(str::to_string).collect();
    let mut at = root.to_path_buf();
    let mut links = 0;
    while let Some(part) = parts.pop() {
        match part.as_str() {
            "" | "." => continue,
            ".." => {
                if at != root {
                    at.pop();
                }
                continue;
            }
            _ => at.push(&part),
        }
        let Ok(meta) = std::fs::symlink_metadata(&at) else { return false };
        if meta.is_symlink() {
            links += 1;
            let Ok(target) = std::fs::read_link(&at) else { return false };
            if links > 40 {
                return false;
            }
            let target = target.to_string_lossy().into_owned();
            if target.starts_with('/') {
                at = root.to_path_buf();
            } else {
                at.pop();
            }
            parts.extend(target.split('/').rev().map(str::to_string));
        }
    }
    at.is_file()
}

/// What one file says, as findings of this plugin.
struct Look<'a> {
    manifest: &'a Manifest,
    findings: &'a mut Findings,
    /// The pass plugins that were found, with their LLVM.
    hooks: Vec<(String, Option<u32>)>,
}

impl Look<'_> {
    fn file(&mut self, name: &str, data: &[u8], mode: u32, package: Option<bool>) {
        let manifest = self.manifest;
        let language = manifest.kind == PluginKind::Language;
        let mut add = |mut f: Finding| {
            f.package = package;
            self.findings.add(f);
        };
        if mode & 0o6000 != 0 {
            add(warning("setid", name, ""));
        }
        let mut parts = name.rsplit('/');
        let base = parts.next().unwrap_or("");
        let in_bin = matches!(parts.next(), Some("bin" | "sbin"));
        if language && in_bin && ["curl", "wget", "git", "ftp", "scp", "rsync"].contains(&base) {
            add(warning("fetcher", name, ""));
        }
        let seen = inspect::inspect(name, data);
        if language && package == Some(false) && (data.starts_with(b"\x7fELF") || inspect::is_script(name, data)) {
            add(warning("unpackaged", name, ""));
        }
        let declared = |host: &str| manifest.sends_to.iter().any(|d| d.host.as_deref() == Some(host));
        let addressed = seen.iter().any(|s| matches!(s, Seen::ScriptAddress { host, .. } if !declared(host)));
        let at = |mut f: Finding, line: u32| {
            f.line = Some(line);
            f
        };
        for s in seen {
            match s {
                Seen::PrivateKey => add(finding(Level::Error, "private_key", name, "")),
                Seen::KeyInProgram => add(warning("key_in_program", name, "")),
                Seen::Packed => add(warning("packed", name, "")),
                Seen::RawSyscall { number, address, bits } => add(warning("raw_syscall", name, format!("{number} at {address:#x} ({bits}-bit)"))),
                Seen::CLibrary => add(warning("c_library", name, "")),
                Seen::UnknownSyscalls => add(warning("unknown_syscall", name, "")),
                Seen::OtherMachine => add(warning("other_machine", name, "")),
                Seen::NetworkImports => add(warning("network_imports", name, "")),
                Seen::Dlopen => add(warning("dlopen", name, "")),
                Seen::Ptrace => add(warning("ptrace", name, "")),
                Seen::Mount => add(warning("mount", name, "")),
                Seen::Fetches { line, tool } => {
                    if !addressed {
                        add(at(warning("fetch_script", name, tool), line));
                    }
                }
                Seen::ScriptAddress { line, host } => {
                    if !declared(&host) {
                        add(at(warning("script_address", name, host), line));
                    }
                }
                Seen::EvalDecoded { line } => add(at(warning("eval_decoded", name, ""), line)),
                Seen::Address { host } => {
                    if !declared(&host) {
                        add(warning("address", name, host));
                    }
                }
                Seen::PassPlugin { llvm } => self.hooks.push((name.to_string(), llvm)),
                Seen::Omitted { kind, count } => add(warning("omitted", name, format!("{kind}: {count}"))),
            }
        }
    }

    /// Every file below `root`, in the order of their names. `false`: not all
    /// of them were read.
    fn tree(&mut self, root: &Path, prefix: &str) -> bool {
        let packages = listed(root);
        let mut todo: Vec<PathBuf> = vec![PathBuf::new()];
        let (mut count, mut all) = (0, true);
        while let Some(folder) = todo.pop() {
            let Ok(entries) = std::fs::read_dir(root.join(&folder)) else {
                all = false;
                continue;
            };
            let mut names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
            names.sort();
            for name in names {
                let relative = folder.join(&name);
                let path = root.join(&relative);
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    all = false;
                    continue;
                };
                count += 1;
                if count > MAX_WALK {
                    return false;
                }
                if meta.is_dir() {
                    todo.push(relative);
                } else if meta.is_file() {
                    let mode = meta.permissions().mode();
                    if mode & 0o400 == 0 {
                        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode | 0o400));
                    }
                    let inner = relative.to_string_lossy();
                    let package = packages.as_ref().map(|p| p.contains(inner.as_ref()));
                    match read(&path) {
                        Some(data) => self.file(&format!("{prefix}/{inner}"), &data, mode, package),
                        None => all = false,
                    }
                }
            }
        }
        all
    }
}

fn why(unread: Unread) -> &'static str {
    match unread {
        Unread::NotSquashfs => "not_squashfs",
        Unread::NoTools => "no_tools",
        Unread::NoSandbox => "no_sandbox",
        Unread::TooLarge => "too_large",
        Unread::Partly => "partly",
        Unread::Failed => "failed",
    }
}

/// Looks into the files and images of a package that was extracted to
/// `files`, each under its number in the list.
fn contents(manifest: &Manifest, files: &Path, temp: &Path, findings: &mut Findings) -> bool {
    let mut complete = true;
    let mut look = Look { manifest, findings, hooks: Vec::new() };
    for (i, entry) in manifest.files.iter().enumerate() {
        let stored = files.join(i.to_string());
        match entry.role {
            Role::Data | Role::Docs | Role::Texts => {
                let Some(data) = read(&stored) else {
                    complete = false;
                    look.findings.add(warning("not_read", &entry.path, "too_large"));
                    continue;
                };
                if entry.role == Role::Data {
                    look.file(&entry.path, &data, 0, None);
                } else {
                    let mut keys = inspect::KeyScan::default();
                    keys.feed(&data);
                    if keys.found() {
                        look.findings.add(finding(Level::Error, "private_key", &entry.path, ""));
                    }
                }
            }
            Role::Rootfs | Role::Drive => {
                let prefix = if entry.role == Role::Rootfs { "image" } else { "drive" };
                let work = temp.join(format!("image-{i}"));
                let unpacked = std::fs::create_dir(&work).map_err(|_| Unread::Failed).and_then(|()| image::unpack(&stored, &work));
                let unread = match unpacked {
                    Ok(partly) => {
                        let root = work.join("root");
                        let all = look.tree(&root, prefix);
                        let unread = partly.or((!all).then_some(Unread::Partly));
                        if let (Some(started), Role::Rootfs, None) = (&manifest.entry, entry.role, unread) {
                            if !exists_in(&root, started) {
                                look.findings.add(finding(Level::Error, "entry_missing", started, ""));
                            }
                        }
                        unread
                    }
                    Err(unread) => Some(unread),
                };
                if let Some(unread) = unread {
                    complete = false;
                    look.findings.add(warning("not_read", &entry.path, why(unread)));
                }
            }
        }
    }
    if let Some(promised) = manifest.provides.as_ref().filter(|_| complete) {
        for hook in promised {
            if look.hooks.iter().any(|(_, v)| v.is_some_and(|v| v.to_string() == hook.llvm)) {
                continue;
            }
            let f = match look.hooks.first() {
                None => finding(Level::Error, "no_pass_hook", "", &hook.llvm),
                Some((file, Some(v))) => finding(Level::Error, "wrong_llvm", file, format!("{} / {v}", hook.llvm)),
                Some((file, None)) => warning("unknown_llvm", file, &hook.llvm),
            };
            look.findings.add(f);
        }
    }
    complete
}

fn examine(path: &Path, publishers: Option<&Publishers>, temp: &Path) -> Result<Examined, KovalError> {
    // A missing file is a mistake of the caller, not a finding about it.
    std::fs::symlink_metadata(path).map_err(|e| io_error(path, &e))?;
    std::fs::create_dir(temp).map_err(|e| io_error(temp, &e))?;
    let mut findings = Findings::default();
    let verdict = publishers.map(|set| Package::open(path, set, Purpose::Import).and_then(|mut p| p.verify_files()).map(drop));
    let mut package = match Unproven::open(path) {
        Ok(p) => p,
        Err(e) => {
            findings.add(refusal(e));
            return Ok(Examined { manifest: None, digest: None, signature: "refused", complete: false, findings });
        }
    };
    let manifest = package.manifest().clone();
    let digest = Manifest::digest(package.manifest_bytes());
    let signature = match (package.has_signatures(), verdict) {
        (false, _) => {
            findings.add(warning("unsigned", "", ""));
            "unsigned"
        }
        (true, None) => {
            findings.add(warning("signer_not_checked", "", ""));
            "not_checked"
        }
        (true, Some(Ok(()))) => "verified",
        (true, Some(Err(e))) => {
            findings.add(refusal(e));
            "refused"
        }
    };
    let files = temp.join("files");
    let complete = match package.extract(&files) {
        Ok(()) => contents(&manifest, &files, temp, &mut findings),
        Err(e) => {
            findings.add(refusal(e));
            false
        }
    };
    Ok(Examined { manifest: Some(manifest), digest: Some(digest), signature, complete, findings })
}

/// The three numbers of a version.
fn numbers(version: &str) -> Vec<u64> {
    version.split('.').filter_map(|p| p.parse().ok()).collect()
}

/// What `new` asks for or is that `old` did not.
fn changes(new: &Manifest, old: &Manifest, findings: &mut Findings) {
    let mut add = |level, code, value: &str| {
        let mut f = finding(level, code, "", value);
        f.new = Some(true);
        findings.add(f);
    };
    if new.id != old.id {
        add(Level::Error, "other_plugin", &old.id);
    }
    if new.publisher != old.publisher {
        add(Level::Error, "publisher_changed", &old.publisher);
    }
    if new.signers != old.signers {
        add(Level::Warning, "new_keys", "");
    }
    if numbers(&new.version) <= numbers(&old.version) {
        add(Level::Warning, "older_version", &old.version);
    }
    for p in &new.permissions {
        if !old.permissions.iter().any(|o| o.name == p.name) {
            add(Level::Warning, "new_permission", &p.name);
        }
    }
    for d in &new.sends_to {
        let same = old.sends_to.iter().any(|o| {
            (&o.host, &o.host_from_setting, o.port, &o.path_prefix, &o.secret_header) == (&d.host, &d.host_from_setting, d.port, &d.path_prefix, &d.secret_header)
                && d.methods.iter().all(|m| o.methods.contains(m))
                && d.query.iter().flatten().all(|q| o.query.iter().flatten().any(|x| x == q))
        });
        if !same {
            let host = d.host.clone().unwrap_or_else(|| format!("setting:{}", d.host_from_setting.as_deref().unwrap_or("")));
            add(Level::Warning, "new_destination", &format!("{} {host}:{}{}", d.methods.join(","), d.port, d.path_prefix));
        }
    }
    for a in &new.api.actions {
        if !old.api.actions.iter().any(|o| o.name == a.name && o.scope == a.scope && o.suggest == a.suggest) {
            add(Level::Warning, "new_action", &a.name);
        }
    }
    for r in &new.api.routes {
        let same = |o: &&koval_plugin_format::manifest::Route| {
            (&o.method, &o.path, o.answer, &o.needs, &o.job_access, &o.file, &o.select, &o.limits)
                == (&r.method, &r.path, r.answer, &r.needs, &r.job_access, &r.file, &r.select, &r.limits)
        };
        if !old.api.routes.iter().any(|o| same(&o)) {
            add(Level::Warning, "new_route", &format!("{} {}", r.method, r.path));
        }
    }
    // Every other part of the manifest that decides what the plugin is or does.
    let field = |m: &Manifest, name: &str| {
        let data: &ManifestData = m;
        serde_json::to_value(data).ok().and_then(|v| v.get(name).cloned())
    };
    for name in ["kind", "entry", "commands", "resources", "language", "provides", "scanner", "settings", "hardware_profile_versions", "renderers"] {
        if field(new, name) != field(old, name) {
            add(Level::Warning, "changed_field", name);
        }
    }
    let paths: BTreeSet<&str> = new.files.iter().map(|f| f.path.as_str()).collect();
    for f in old.files.iter().filter(|f| !paths.contains(f.path.as_str())) {
        add(Level::Warning, "removed_file", &f.path);
    }
    let digests: BTreeSet<(&str, &str)> = old.files.iter().map(|f| (f.path.as_str(), f.sha384.as_str())).collect();
    for f in &new.files {
        if !digests.contains(&(f.path.as_str(), f.sha384.as_str())) {
            let mut changed = warning("changed_file", &f.path, "");
            changed.new = Some(true);
            findings.add(changed);
        }
    }
}

/// A finding without the address of a call, which moves with every build.
fn key(f: &Finding) -> (&'static str, String, String) {
    let value = if f.code == "raw_syscall" { f.value.split(" at ").next().unwrap_or("") } else { &f.value };
    (f.code, f.file.clone(), value.to_string())
}

pub fn run(file: &Path, publisher: Option<&Path>, against: Option<&Path>, all: bool) -> Result<Done, KovalError> {
    let publishers = match publisher {
        Some(p) => {
            let mut set = Publishers::new();
            set.add(author::read_publisher(p)?).map_err(refused)?;
            Some(set)
        }
        None => None,
    };
    let temp = TempDir::new()?;
    let new = examine(file, publishers.as_ref(), &temp.0.join("new"))?;
    let old = against.map(|p| examine(p, publishers.as_ref(), &temp.0.join("old"))).transpose()?;
    let mut findings = new.findings;
    let mut older = None;
    if let Some(old) = old {
        let Some(before) = &old.manifest else {
            return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the file given with --against is not a package that can be read")));
        };
        older = Some((before.version.clone(), old.digest.clone().unwrap_or_default(), old.signature));
        let known: HashSet<_> = old.findings.list.iter().map(key).collect();
        for f in &mut findings.list {
            f.new = Some(!known.contains(&key(f)));
        }
        if !old.complete {
            findings.add(warning("not_read", "", "older"));
        }
        if let Some(manifest) = &new.manifest {
            changes(manifest, before, &mut findings);
        }
    }
    let manifest = new.manifest.as_ref();
    Ok(Done::Check(Box::new(Report::new(manifest, new.digest, new.signature, older, findings.list, findings.totals, all))))
}
