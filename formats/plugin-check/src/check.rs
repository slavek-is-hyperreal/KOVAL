//! Everything in a package is hostile, and the result is "error", "warnings"
//! or "nothing found", never "safe".

use crate::inspect::{self, Seen};
use crate::{image, limited, Error, Finding, Level, TempDir};
use koval_lang::text;
use koval_plugin_format::manifest::{Manifest, ManifestData, PluginKind, Role};
use koval_plugin_format::package::{Package, Unproven};
use koval_plugin_format::publisher::{Publishers, Purpose};
use koval_provenance::keys::{Algorithm, SecretKey, Signer};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The most one file may have to be looked into, and all files of a package.
const MAX_FILE: u64 = 512 << 20;
const MAX_READ: u64 = 16 << 30;
/// The most files of one image that are looked into.
const MAX_WALK: usize = 500_000;
/// The most findings that are kept of one kind, and apart from them of the
/// new ones.
const MAX_KEPT: usize = 2000;

type Key = (&'static str, String, String);

#[derive(Default)]
struct Findings {
    list: Vec<Finding>,
    totals: BTreeMap<&'static str, usize>,
    kept: BTreeMap<(&'static str, bool), usize>,
    seen: HashSet<(&'static str, String, String, Option<u32>)>,
    /// Every finding without the address of a call, which moves with every
    /// build: what an update is compared with.
    keys: HashSet<Key>,
    /// The keys of the older version.
    older: Option<HashSet<Key>>,
    /// Addresses of servers, also those that are not kept.
    hosts: HashSet<String>,
    /// In the reading child: where each finding goes.
    out: Option<std::fs::File>,
}

impl Findings {
    fn add(&mut self, mut f: Finding) {
        if !self.seen.insert((f.code, f.raw.clone(), f.value.clone(), f.line)) {
            return;
        }
        if let Some(out) = &mut self.out {
            let line = json!([f.code, f.raw, f.value, f.line, f.package, f.level == Level::Error]);
            let _ = writeln!(out, "{line}");
            return;
        }
        let value = if f.code == "raw_syscall" { f.value.split(" at ").next().unwrap_or("") } else { &f.value };
        let key = (f.code, f.raw.clone(), value.to_string());
        if let Some(older) = &self.older {
            f.new = Some(f.new == Some(true) || !older.contains(&key));
        }
        self.keys.insert(key);
        if f.code == "address" {
            self.hosts.insert(f.value.clone());
        }
        *self.totals.entry(f.code).or_default() += 1;
        let n = self.kept.entry((f.code, f.new == Some(true))).or_default();
        *n += 1;
        if *n <= MAX_KEPT {
            self.list.push(f);
        }
    }

    /// Takes over the lines of a child; an unknown one is passed over.
    fn take(&mut self, said: &[u8]) {
        for line in said.split(|b| *b == b'\n') {
            let Ok((code, file, value, at, package, error)) = serde_json::from_slice::<(String, String, String, Option<u32>, Option<bool>, bool)>(line) else { continue };
            let Some(code) = crate::code(&code) else { continue };
            let mut f = finding(if error { Level::Error } else { Level::Warning }, code, &file, &value);
            (f.line, f.package) = (at, package);
            self.add(f);
        }
    }
}

struct Examined {
    manifest: Option<Manifest>,
    digest: Option<String>,
    signature: &'static str,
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

/// Why a file was not read.
enum Unread {
    Failed,
    TooLarge,
}

/// Reads a plain file of the unpacked package or image, without following a
/// link; never more than `max` bytes.
fn read_file(path: &Path, max: u64) -> Result<Vec<u8>, Unread> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|_| Unread::Failed)?;
    let meta = f.metadata().map_err(|_| Unread::Failed)?;
    if !meta.is_file() {
        return Err(Unread::Failed);
    }
    if meta.len() > max {
        return Err(Unread::TooLarge);
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    f.take(max).read_to_end(&mut data).map_err(|_| Unread::Failed)?;
    Ok(data)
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
        let Ok(data) = read_file(&entry.path(), left as u64) else { continue };
        left -= data.len();
        for line in String::from_utf8_lossy(&data).lines() {
            let p = line.trim_start_matches('/');
            let first = p.split('/').next().unwrap_or("");
            set.insert(if merged.contains(&first) { format!("usr/{p}") } else { p.to_string() });
        }
    }
    (!set.is_empty()).then_some(set)
}

/// The file that the absolute `path` of the image leads to, following the links
/// of the image inside the image: its path below `root`, as [`spelled`]. `None`:
/// there is no such file.
fn resolve_in(root: &Path, path: &str) -> Option<String> {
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
        let Ok(meta) = std::fs::symlink_metadata(&at) else { return None };
        if meta.is_symlink() {
            links += 1;
            let Ok(target) = std::fs::read_link(&at) else { return None };
            if links > 40 {
                return None;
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
    let found = std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_file());
    at.strip_prefix(root).ok().filter(|_| found).map(spelled)
}

/// What one file says, as findings of this plugin.
struct Look<'a> {
    manifest: &'a Manifest,
    findings: &'a mut Findings,
    /// The pass plugins that were found, with their LLVM.
    hooks: Vec<(String, Option<u32>)>,
    /// Key ids whose secret files may not be inside.
    keys: &'a HashSet<String>,
    /// The file of the image behind the manifest's `entry`, when that is a link
    /// or stands below one.
    entry: Option<String>,
    /// Bytes that may still be read.
    left: u64,
    /// Whether every file was read.
    all: bool,
}

impl Look<'_> {
    fn file(&mut self, name: &str, data: &[u8], mode: u32, package: Option<bool>) {
        let manifest = self.manifest;
        let language = manifest.kind == PluginKind::Language;
        let network_matters = language || manifest.kind == PluginKind::Scanner;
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
        if network_matters && in_bin && ["curl", "wget", "git", "ftp", "scp", "rsync"].contains(&base) {
            add(warning("fetcher", name, ""));
        }
        if secret_key(base, data, self.keys) {
            add(finding(Level::Error, "private_key", name, ""));
        }
        // A scanner and whatever answers requests have no business outside.
        let inner = name.strip_prefix("image/");
        let started = inner.is_some() && (inner == manifest.entry.as_deref().map(|e| e.trim_start_matches('/')) || inner == self.entry.as_deref());
        let answers = manifest.commands.iter().flatten().any(|c| c == "answer");
        let watched = started && (manifest.kind == PluginKind::Scanner || answers);
        let seen = inspect::inspect(name, data, started || in_bin);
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
                Seen::NetworkImports => add(warning(if watched { "entry_network" } else { "network_imports" }, name, "")),
                Seen::Unclear { why } => add(warning("not_judged", name, why)),
                Seen::Preload => add(warning("preload", name, "")),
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

    /// Reads one file and looks into it.
    fn open(&mut self, path: &Path, name: &str, mode: u32, package: Option<bool>) {
        match read_file(path, MAX_FILE.min(self.left)) {
            Ok(data) => {
                self.left -= data.len() as u64;
                self.file(name, &data, mode, package);
            }
            Err(why) => {
                self.all = false;
                let why = match why {
                    Unread::TooLarge if self.left < MAX_FILE => "total",
                    Unread::TooLarge => "too_large",
                    Unread::Failed => "failed",
                };
                self.findings.add(warning("not_judged", name, why));
            }
        }
    }

    /// Every file below `root`, in the order of their names.
    fn tree(&mut self, root: &Path, prefix: &str) {
        let packages = listed(root);
        if packages.is_none() && self.manifest.kind == PluginKind::Language && prefix == "image" {
            self.findings.add(warning("no_package_list", "", ""));
        }
        let mut todo: Vec<PathBuf> = vec![PathBuf::new()];
        let mut count = 0;
        while let Some(folder) = todo.pop() {
            let Ok(entries) = std::fs::read_dir(root.join(&folder)) else {
                self.all = false;
                self.findings.add(warning("not_judged", format!("{prefix}/{}", folder.display()), "failed"));
                continue;
            };
            let mut names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
            names.sort();
            for name in names {
                let relative = folder.join(&name);
                let path = root.join(&relative);
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    self.all = false;
                    continue;
                };
                count += 1;
                if count > MAX_WALK {
                    self.all = false;
                    self.findings.add(warning("not_judged", prefix, "total"));
                    return;
                }
                if meta.is_dir() {
                    todo.push(relative);
                } else if meta.is_file() {
                    let mode = meta.permissions().mode();
                    let inner = spelled(&relative);
                    let package = packages.as_ref().map(|p| p.contains(&inner));
                    self.open(&path, &format!("{prefix}/{inner}"), mode, package);
                }
            }
        }
    }
}

/// A path as text that no two paths share: a byte that is not UTF-8 is
/// written out.
fn spelled(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for part in path.as_os_str().as_bytes().utf8_chunks() {
        out.push_str(part.valid());
        part.invalid().iter().for_each(|b| out.push_str(&format!("\\x{b:02x}")));
    }
    out
}

/// A secret key of KOVAL: by its name, or because it is the secret of one of
/// these key ids.
fn secret_key(name: &str, data: &[u8], keys: &HashSet<String>) -> bool {
    Algorithm::ALL.iter().any(|alg| {
        if data.len() != alg.secret_len() {
            return false;
        }
        let named = name.strip_suffix(".key").and_then(|n| n.strip_prefix(alg.short())).is_some_and(|n| n.starts_with('-'));
        named || SecretKey::from_secret(*alg, data).is_ok_and(|k| keys.contains(k.keyid()))
    })
}

fn why(unread: image::Unread) -> &'static str {
    use image::Unread;
    match unread {
        Unread::NotSquashfs => "not_squashfs",
        Unread::NoTools => "no_tools",
        Unread::NoSandbox => "no_sandbox",
        Unread::TooLarge => "too_large",
        Unread::Time => "time",
        Unread::Partly => "partly",
        Unread::Failed => "failed",
    }
}

/// An image that was unpacked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    /// Its number in the manifest's list of files.
    pub index: usize,
    pub complete: bool,
}

impl Tree {
    /// Below the folder that [`images`] was given.
    fn root(&self, work: &Path) -> PathBuf {
        work.join(format!("image-{}", self.index)).join("root")
    }
}

/// Reads what is below `files` and in the unpacked images: in the child.
fn read_all(manifest: &Manifest, files: &Path, work: &Path, trees: &[Tree], keys: &HashSet<String>, findings: &mut Findings) {
    let mut look = Look { manifest, findings, hooks: Vec::new(), keys, entry: None, left: MAX_READ, all: true };
    for (i, entry) in manifest.files.iter().enumerate() {
        let stored = files.join(i.to_string());
        match entry.role {
            Role::Data => look.open(&stored, &entry.path, 0, None),
            Role::Docs | Role::Texts => {
                if let Ok(data) = read_file(&stored, MAX_FILE) {
                    let mut scan = inspect::KeyScan::default();
                    scan.feed(&data);
                    if scan.found() {
                        look.findings.add(finding(Level::Error, "private_key", &entry.path, ""));
                    }
                }
            }
            Role::Rootfs | Role::Drive => {}
        }
    }
    let mut complete = true;
    for tree in trees {
        let Some(role) = manifest.files.get(tree.index).map(|f| f.role) else { continue };
        let root = tree.root(work);
        look.all = true;
        look.entry = manifest.entry.as_ref().filter(|_| role == Role::Rootfs).and_then(|e| resolve_in(&root, e));
        look.tree(&root, if role == Role::Rootfs { "image" } else { "drive" });
        complete &= tree.complete && look.all;
        if let (Some(started), Role::Rootfs, true) = (&manifest.entry, role, tree.complete) {
            if look.entry.is_none() {
                look.findings.add(finding(Level::Error, "entry_missing", started, ""));
            }
        }
    }
    // Only a complete reading can say that something is not there.
    let images = manifest.files.iter().filter(|f| matches!(f.role, Role::Rootfs | Role::Drive)).count();
    if let Some(promised) = manifest.provides.as_ref().filter(|_| complete && trees.len() == images) {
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
}

/// Unpacks the images of a package below `work`; `files` holds each file under
/// its number in the list. Reads of them only the head.
fn unpack_all(manifest: &Manifest, files: &Path, work: &Path, room: &image::Room, findings: &mut Findings) -> Vec<Tree> {
    let mut trees = Vec::new();
    let mut unpacker = image::Unpacker::new(room);
    for (i, entry) in manifest.files.iter().enumerate() {
        if !matches!(entry.role, Role::Rootfs | Role::Drive) {
            continue;
        }
        let stored = files.join(i.to_string());
        for found in image::hidden(&stored) {
            findings.add(warning("not_judged", &entry.path, found).own());
        }
        let own = work.join(format!("image-{i}"));
        let unpacked = std::fs::create_dir(&own).map_err(|_| image::Unread::Failed).and_then(|()| unpacker.unpack(&stored, &own));
        let unread = match unpacked {
            Ok(partly) => {
                trees.push(Tree { index: i, complete: partly.is_none() });
                partly
            }
            Err(unread) => Some(unread),
        };
        if let Some(unread) = unread {
            findings.add(warning("not_read", &entry.path, why(unread)).own());
        }
    }
    trees
}

/// Reads everything in a limited child.
fn read_limited(manifest: &Manifest, files: &Path, work: &Path, trees: &[Tree], keys: &HashSet<String>, time: Duration, findings: &mut Findings) {
    let (said, good) = limited::run(time, |out| {
        let mut child = Findings { out: Some(out), ..Findings::default() };
        read_all(manifest, files, work, trees, keys, &mut child);
    });
    if !good {
        findings.add(warning("not_judged", "", "limit").own());
    }
    findings.take(&said);
}

fn contents(manifest: &Manifest, files: &Path, temp: &Path, keys: &HashSet<String>, findings: &mut Findings) {
    let trees = unpack_all(manifest, files, temp, &image::Room::default(), findings);
    read_limited(manifest, files, temp, &trees, keys, limited::WALL, findings);
}

fn examine(path: &Path, publishers: Option<&Publishers>, temp: &Path, older: Option<HashSet<Key>>) -> Result<Examined, Error> {
    // A missing file is a mistake of the caller, not a finding about it.
    std::fs::symlink_metadata(path).map_err(|e| Error::io(path, e))?;
    std::fs::create_dir(temp).map_err(|e| Error::io(temp, e))?;
    let mut findings = Findings { older, ..Findings::default() };
    let files = temp.join("files");
    let mut keys = HashSet::new();
    for p in publishers.iter().flat_map(|s| s.list()) {
        keys.extend(p.keys.iter().map(|k| k.keyid.clone()));
    }
    // One opened file from the first byte to the last: what was verified is
    // what is read.
    let (manifest, digest, signature, extracted) = match publishers.map(|set| Package::open(path, set, Purpose::Import)) {
        Some(Ok(mut package)) => {
            let (manifest, digest) = (package.manifest().clone(), package.digest().to_string());
            let extracted = package.extract(&files).map(drop);
            (manifest, digest, "verified", extracted)
        }
        verdict => {
            let mut package = match Unproven::open(path) {
                Ok(p) => p,
                Err(e) => {
                    findings.add(refusal(e));
                    return Ok(Examined { manifest: None, digest: None, signature: "refused", findings });
                }
            };
            let signature = match (package.has_signatures(), verdict) {
                (false, None) => {
                    findings.add(warning("unsigned", "", ""));
                    "unsigned"
                }
                (true, None) => {
                    findings.add(warning("signer_not_checked", "", ""));
                    "not_checked"
                }
                // A publisher was named: what it did not sign is refused.
                (signed, Some(Err(e))) => {
                    // The format's sentence for an empty signature part is
                    // about lengths.
                    let e = if signed { e } else { koval_plugin_format::Error::new(e.kind, text!("it is not signed, and a publisher file was given")) };
                    findings.add(refusal(e));
                    "refused"
                }
                (_, Some(Ok(_))) => "refused",
            };
            let manifest = package.manifest().clone();
            let digest = Manifest::digest(package.manifest_bytes());
            let extracted = package.extract(&files);
            (manifest, digest, signature, extracted)
        }
    };
    keys.extend(manifest.signers.iter().map(|s| s.keyid.clone()));
    match extracted {
        Ok(()) => contents(&manifest, &files, temp, &keys, &mut findings),
        Err(e) => findings.add(refusal(e)),
    }
    Ok(Examined { manifest: Some(manifest), digest: Some(digest), signature, findings })
}

/// The three numbers of a version.
fn numbers(version: &str) -> Vec<u64> {
    version.split('.').filter_map(|p| p.parse().ok()).collect()
}

/// What `new` asks for or is that `old` did not.
fn compare(new: &Manifest, old: &Manifest, findings: &mut Findings) {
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
            (&o.host, &o.host_from_setting, o.port, &o.path_prefix, &o.secret_header, &o.data) == (&d.host, &d.host_from_setting, d.port, &d.path_prefix, &d.secret_header, &d.data)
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
            add(Level::Warning, "new_route", &format!("{} {} ({})", r.method, r.path, r.answer.word()));
        }
    }
    // Every other part of the manifest that decides what the plugin is or does.
    let field = |m: &Manifest, name: &str| {
        let data: &ManifestData = m;
        serde_json::to_value(data).ok().and_then(|v| v.get(name).cloned())
    };
    for name in ["kind", "entry", "commands", "resources", "language", "provides", "scanner", "settings", "hardware_profile_versions", "renderers", "function"] {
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

/// The older package that a new one was compared with.
#[derive(Debug, Clone)]
pub struct Older {
    pub version: String,
    pub digest: String,
    pub signature: &'static str,
}

/// What was found.
#[derive(Debug)]
pub struct Checked {
    /// `None`: the file cannot be read as a package.
    pub manifest: Option<Manifest>,
    pub digest: Option<String>,
    /// `verified`, `not_checked`, `unsigned` or `refused`.
    pub signature: &'static str,
    pub against: Option<Older>,
    pub findings: Vec<Finding>,
    /// Per kind, also those that are not kept in `findings`.
    pub totals: BTreeMap<&'static str, usize>,
    /// Servers whose addresses were found.
    pub hosts: usize,
}

/// Looks at a package file, also at one that is not signed. With `publishers`
/// what they did not sign is refused.
pub fn package(file: &Path, publishers: Option<&Publishers>, against: Option<&Path>) -> Result<Checked, Error> {
    // The temporary folders are removed also after Ctrl+C.
    image::catch_interrupts();
    let temp = TempDir::new()?;
    let old = against.map(|p| examine(p, publishers, &temp.0.join("old"), None)).transpose()?;
    if old.as_ref().is_some_and(|o| o.manifest.is_none()) {
        return Err(Error::OldUnreadable);
    }
    let known = old.as_ref().map(|o| o.findings.keys.clone());
    go_on()?;
    let new = examine(file, publishers, &temp.0.join("new"), known)?;
    go_on()?;
    let mut findings = new.findings;
    let mut older = None;
    if let Some(old) = old {
        if old.findings.totals.keys().any(|c| *c == "not_read" || *c == "not_judged") {
            findings.add(warning("not_read", "", "older"));
        }
        if let (Some(manifest), Some(before)) = (&new.manifest, &old.manifest) {
            older = Some(Older { version: before.version.clone(), digest: old.digest.clone().unwrap_or_default(), signature: old.signature });
            compare(manifest, before, &mut findings);
        }
    }
    Ok(checked(new.manifest, new.digest, new.signature, older, findings))
}

/// The first step for files that were taken out of a package: `files` holds
/// each under its number in the manifest's list. The images are unpacked below
/// `work`, an empty folder of the caller, who also removes it (with
/// [`image::open_up`] first). Gives what [`read()`] needs, and what could not be
/// unpacked.
pub fn images(manifest: &Manifest, files: &Path, work: &Path, room: &image::Room) -> (Vec<Tree>, Vec<Finding>) {
    let mut findings = Findings::default();
    let trees = unpack_all(manifest, files, work, room, &mut findings);
    (trees, findings.list)
}

/// The second step: reads the files and the unpacked images, for as long as
/// `time`. What was found until then is given, with an [`Finding::own`] finding
/// that the reading did not end.
pub fn read(manifest: &Manifest, files: &Path, work: &Path, trees: &[Tree], time: Duration) -> Checked {
    let keys = manifest.signers.iter().map(|s| s.keyid.clone()).collect();
    let mut findings = Findings::default();
    read_limited(manifest, files, work, trees, &keys, time, &mut findings);
    checked(Some(manifest.clone()), None, "verified", None, findings)
}

fn go_on() -> Result<(), Error> {
    if image::STOP.load(std::sync::atomic::Ordering::SeqCst) { Err(Error::Interrupted) } else { Ok(()) }
}

fn checked(manifest: Option<Manifest>, digest: Option<String>, signature: &'static str, against: Option<Older>, findings: Findings) -> Checked {
    Checked { manifest, digest, signature, against, hosts: findings.hosts.len(), findings: findings.list, totals: findings.totals }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn manifest(id: &str, change: impl FnOnce(&mut serde_json::Value)) -> Manifest {
        let text = include_str!("../../plugin/tests/samples/examples.json");
        let mut m = serde_json::from_str::<serde_json::Value>(text).unwrap()["manifests"][id].clone();
        change(&mut m);
        Manifest::parse(&koval_provenance::jcs::canonicalize(&m).unwrap()).unwrap()
    }

    /// A shared object that imports `connect` and has nothing to run.
    fn networked() -> Vec<u8> {
        let mut v = b"\x7fELF\x02\x01\x01".to_vec();
        v.resize(64, 0);
        (v[16], v[18]) = (3, 62);
        let (symbols, names) = (64u64, 64 + 48u64);
        v.resize(names as usize, 0);
        v[64 + 24] = 1; // the name of symbol 1
        v.extend(b"\0connect\0");
        v.resize(128, 0);
        for (kind, offset, size, link) in [(0u32, 0u64, 0u64, 0u32), (11, symbols, 48, 2), (3, names, 9, 0)] {
            let mut s = [0u8; 64];
            s[4..8].copy_from_slice(&kind.to_le_bytes());
            s[24..32].copy_from_slice(&offset.to_le_bytes());
            s[32..40].copy_from_slice(&size.to_le_bytes());
            s[40..44].copy_from_slice(&link.to_le_bytes());
            v.extend(s);
        }
        v[40] = 128;
        (v[58], v[60]) = (64, 3);
        v
    }

    /// What reading the unpacked root image `fill` made gives, as codes and files.
    fn found(m: &Manifest, fill: impl FnOnce(&Path)) -> Vec<(&'static str, String)> {
        let dir = TempDir::new().unwrap();
        let index = m.files.iter().position(|f| f.role == Role::Rootfs).unwrap();
        let tree = Tree { index, complete: true };
        let root = tree.root(&dir.0);
        std::fs::create_dir_all(&root).unwrap();
        fill(&root);
        let mut findings = Findings::default();
        read_all(m, &dir.0.join("files"), &dir.0, &[tree], &HashSet::new(), &mut findings);
        findings.list.into_iter().map(|f| (f.code, f.file)).collect()
    }

    #[test]
    fn the_program_that_is_started_is_known_behind_a_link() {
        let m = manifest("doctor", |_| {});
        let real = |root: &Path| {
            std::fs::create_dir_all(root.join("usr/lib/plugin")).unwrap();
            std::fs::write(root.join("usr/lib/plugin/real"), networked()).unwrap();
        };
        let watched = ("entry_network", "image/usr/lib/plugin/real".to_string());
        let list = found(&m, |root| {
            real(root);
            std::fs::create_dir(root.join("koval")).unwrap();
            symlink("../usr/lib/plugin/real", root.join("koval/plugin")).unwrap();
        });
        assert!(list.contains(&watched) && !list.iter().any(|(c, _)| *c == "entry_missing"), "{list:?}");
        // A folder on the way is the link.
        let list = found(&m, |root| {
            real(root);
            std::fs::rename(root.join("usr/lib/plugin/real"), root.join("usr/lib/plugin/plugin")).unwrap();
            symlink("/usr/lib/plugin", root.join("koval")).unwrap();
        });
        assert!(list.contains(&("entry_network", "image/usr/lib/plugin/plugin".into())), "{list:?}");
        // Another program is counted, and a link to nothing is missing.
        let list = found(&m, |root| {
            real(root);
            std::fs::create_dir(root.join("koval")).unwrap();
            symlink("/nowhere", root.join("koval/plugin")).unwrap();
        });
        assert!(list.contains(&("network_imports", watched.1)) && list.iter().any(|(c, _)| *c == "entry_missing"), "{list:?}");
    }

    /// No program is started for an image when the time is over.
    #[test]
    fn every_image_is_named_when_there_is_no_time() {
        let sha = "0".repeat(96);
        let m = manifest("swarog", |m| {
            let files = m["files"].as_array_mut().unwrap();
            files.extend((0..5).map(|i| json!({"path": format!("z{i}.squashfs"), "role": "drive", "bytes": 96, "sha384": sha})));
        });
        let dir = TempDir::new().unwrap();
        let (files, work) = (dir.0.join("files"), dir.0.join("work"));
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let mut head = b"hsqs".to_vec();
        head.resize(96, 0xff);
        head[4..8].copy_from_slice(&1u32.to_le_bytes());
        head[40..48].copy_from_slice(&96u64.to_le_bytes());
        for i in 0..m.files.len() {
            std::fs::write(files.join(i.to_string()), &head).unwrap();
        }
        let (trees, said) = images(&m, &files, &work, &image::Room { reserve: 0, until: std::time::Instant::now() });
        assert!(trees.is_empty());
        assert_eq!(said.iter().map(|f| (f.code, f.value.as_str(), f.own)).collect::<Vec<_>>(), vec![("not_read", "time", true); 6]);
    }
}
