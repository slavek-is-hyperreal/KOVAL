//! The author's side: keys, one unsigned file from a folder, two signatures.
//!
//! The keys are kept as KOVAL's provenance keys are (`server admin
//! provenance-keys`): a folder with mode 0700, one file per secret key with
//! mode 0600. A secret key is never an argument and never printed.

use super::{io_error, not_checked, refused, shown, Done};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text;
use koval_plugin_check::{inspect, TempDir};
use koval_plugin_format::manifest::{Manifest, MAX_FILES, MAX_MANIFEST, MAX_ZIP};
use koval_plugin_format::package::{self, Package, Unproven, SUFFIX};
use koval_plugin_format::publisher::{Publisher, PublisherData, Publishers, Purpose, MAX_FILE};
use koval_provenance::keys::{Algorithm, KeyState, PublicKey, SecretKey, Signer};
use serde_json::{json, Value};
use sha2::{Digest, Sha384};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const PUBLISHER_FILE: &str = "publisher.json";
pub const UNSIGNED_SUFFIX: &str = ".kovalplugin-unsigned";
const SOURCE: &str = "manifest.json";

fn usage(what: impl Into<koval_client::lang::Text>) -> KovalError {
    KovalError::new(ErrorCode::UsageGeneric, what)
}

/// Reads one plain file of at most `max` bytes; a link or a pipe is refused.
fn read_plain(path: &Path, max: u64) -> Result<(Vec<u8>, u32), KovalError> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|e| io_error(path, &e))?;
    let meta = f.metadata().map_err(|e| io_error(path, &e))?;
    if !meta.is_file() {
        return Err(usage(text!("'{path}' is not a plain file", path = shown(&path.display().to_string()))));
    }
    let mut data = Vec::new();
    f.take(max + 1).read_to_end(&mut data).map_err(|e| io_error(path, &e))?;
    if data.len() as u64 > max {
        return Err(usage(text!("'{path}' is too large", path = shown(&path.display().to_string()))));
    }
    Ok((data, meta.permissions().mode()))
}

pub fn read_publisher(path: &Path) -> Result<Publisher, KovalError> {
    let (data, _) = read_plain(path, MAX_FILE as u64)?;
    Publisher::parse(&data).map_err(refused)
}

fn secret_file(keyid: &str, alg: Algorithm) -> String {
    let hash = keyid.rsplit(':').next().unwrap_or("");
    format!("{}-{}.key", alg.short(), &hash[..hash.len().min(32)])
}

fn write_new(path: &Path, bytes: &[u8], mode: u32) -> Result<(), KovalError> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(path).map_err(|e| io_error(path, &e))?;
    f.write_all(bytes).and_then(|()| f.sync_all()).map_err(|e| io_error(path, &e))
}

pub fn keygen(id: &str, name: &str, dir: &Path) -> Result<Done, KovalError> {
    let failed = || KovalError::new(ErrorCode::LocalIo, text!("the keys cannot be made"));
    let keys = Algorithm::ALL.iter().map(|a| SecretKey::generate(*a)).collect::<Result<Vec<_>, _>>().map_err(|_| failed())?;
    let data = PublisherData { id: id.to_string(), name: name.to_string(), counter: 1, keys: keys.iter().map(|k| k.public_key("active", None)).collect() };
    // Every rule of a publisher file, before anything is written.
    data.check().map_err(refused)?;
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        // An empty folder that only the owner can enter will do.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let empty = std::fs::read_dir(dir).map_err(|e| io_error(dir, &e))?.next().is_none();
            let meta = std::fs::symlink_metadata(dir).map_err(|e| io_error(dir, &e))?;
            if !empty || !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
                return Err(usage(text!("'{path}' already exists: name a new folder for the keys", path = shown(&dir.display().to_string()))));
            }
        }
        Err(e) => return Err(io_error(dir, &e)),
    }
    for k in &keys {
        write_new(&dir.join(secret_file(k.keyid(), k.alg())), k.secret_bytes(), 0o600)?;
    }
    let file = dir.join(PUBLISHER_FILE);
    let text = serde_json::to_string_pretty(&data).map_err(|_| failed())? + "\n";
    write_new(&file, text.as_bytes(), 0o644)?;
    Ok(Done::Key { publisher: data.id, publisher_file: file.display().to_string(), keys: keys.iter().map(|k| (k.alg().id(), k.keyid().to_string())).collect() })
}

/// The signing keys of `dir` for the key ids of a manifest.
fn secrets(dir: &Path, publisher: &Publisher, manifest: &Manifest) -> Result<Vec<SecretKey>, KovalError> {
    let meta = std::fs::symlink_metadata(dir).map_err(|e| io_error(dir, &e))?;
    // SAFETY: geteuid cannot fail.
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } {
        return Err(usage(text!("'{path}' is not a folder of your own", path = shown(&dir.display().to_string()))));
    }
    let open = |mode: u32, path: &Path| {
        usage(text!("'{path}' is open to other users (mode {mode}): it must be for its owner only", path = shown(&path.display().to_string()), mode = format!("{:o}", mode & 0o777)))
    };
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(open(meta.permissions().mode(), dir));
    }
    let listed: &[PublicKey] = &publisher.keys;
    manifest
        .signers
        .iter()
        .zip(Algorithm::ALL)
        .map(|(s, alg)| {
            let active = listed.iter().any(|k| k.keyid == s.keyid) && listed.iter().filter(|k| k.keyid == s.keyid).all(|k| k.state() == KeyState::Active);
            if !active {
                return Err(usage(text!("the file was packed for the key {keyid}, which is not an active key of this publisher: pack it again", keyid = shown(&s.keyid))));
            }
            let path = dir.join(secret_file(&s.keyid, alg));
            let (bytes, mode) = read_plain(&path, alg.secret_len() as u64)?;
            let bytes = zeroize::Zeroizing::new(bytes);
            if mode & 0o077 != 0 {
                return Err(open(mode, &path));
            }
            let not_this = || usage(text!("'{path}' is not the secret key of its key id", path = shown(&path.display().to_string())));
            let key = SecretKey::from_secret(alg, &bytes).map_err(|_| not_this())?;
            if key.keyid() != s.keyid {
                return Err(not_this());
            }
            Ok(key)
        })
        .collect()
}

/// Every file below `dir`, by its path with `/`. Links and special files are
/// an error: what is packed is what stands there.
fn files_of(dir: &Path) -> Result<BTreeSet<String>, KovalError> {
    let mut found = BTreeSet::new();
    let mut todo = vec![(dir.to_path_buf(), String::new(), 0)];
    while let Some((folder, prefix, depth)) = todo.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| io_error(&folder, &e))? {
            let entry = entry.map_err(|e| io_error(&folder, &e))?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(|e| io_error(&entry.path(), &e))?;
            if kind.is_dir() && depth < 16 {
                todo.push((entry.path(), format!("{name}/"), depth + 1));
            } else if kind.is_file() && found.len() <= MAX_FILES {
                found.insert(name);
            } else {
                return Err(usage(text!("'{name}' is a link, a special file or too deep or one of too many: a plugin holds plain files only", name = shown(&name))));
            }
        }
    }
    Ok(found)
}

/// The SHA-384 and size of a file, and whether it holds a private key.
fn measure(path: &Path, name: &str, publisher: &Publisher) -> Result<(u64, String), KovalError> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|e| io_error(path, &e))?;
    let mut f = f.take(MAX_ZIP + 1);
    let mut sha = Sha384::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    let mut keys = inspect::KeyScan::default();
    loop {
        let n = f.read(&mut buf).map_err(|e| io_error(path, &e))?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        keys.feed(&buf[..n]);
        size += n as u64;
    }
    // KOVAL's own secret keys are short binary files without a header.
    let own = Algorithm::ALL.iter().any(|alg| {
        size == alg.secret_len() as u64
            && read_plain(path, size).is_ok_and(|(data, _)| {
                SecretKey::from_secret(*alg, &zeroize::Zeroizing::new(data)).is_ok_and(|k| publisher.keys.iter().any(|p| p.keyid == k.keyid()))
            })
    });
    let named = Algorithm::ALL.iter().any(|alg| size == alg.secret_len() as u64 && name.ends_with(".key") && name.rsplit('/').next().is_some_and(|n| n.starts_with(alg.short())));
    if own || named || keys.found() {
        return Err(usage(text!("'{name}' holds a private key: a plugin is published, so take it out", name = shown(name))));
    }
    Ok((size, koval_provenance::hex(&sha.finalize())))
}

/// A folder that is ready to be packed.
struct Source {
    bytes: Vec<u8>,
    manifest: Manifest,
    /// Where each file of the list stands.
    paths: BTreeMap<String, PathBuf>,
}

/// The author's `manifest.json` (without sizes, digests and signers) with
/// these filled in, as the canonical bytes that will be signed.
fn manifest_of(dir: &Path, publisher: &Publisher) -> Result<Source, KovalError> {
    let (source, _) = read_plain(&dir.join(SOURCE), MAX_MANIFEST as u64)?;
    let mut m: Value = serde_json::from_slice(&source).map_err(|e| usage(text!("manifest.json is not JSON: {why}", why = shown(&e.to_string()))))?;
    let form = || usage(text!("manifest.json is an object with a list `files` of {{\"path\": ..., \"role\": ...}}"));
    let object = m.as_object_mut().ok_or_else(form)?;
    if object.contains_key("signers") {
        return Err(usage(text!("leave `signers` out of manifest.json: `pack` writes it from the publisher file")));
    }
    if object.get("publisher").and_then(Value::as_str) != Some(publisher.id.as_str()) {
        return Err(usage(text!("`publisher` of manifest.json is not {id}, the publisher of the publisher file", id = shown(&publisher.id))));
    }
    let signers = Algorithm::ALL
        .iter()
        .map(|alg| {
            let mut active = publisher.keys.iter().filter(|k| k.algorithm() == Some(*alg) && k.state() == KeyState::Active);
            match (active.next(), active.next()) {
                (Some(k), None) => Ok(json!({"alg": alg.id(), "keyid": k.keyid})),
                _ => Err(usage(text!("the publisher file needs exactly one active {alg} key", alg = alg.id()))),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    object.insert("signers".into(), signers.into());
    let mut unlisted = files_of(dir)?;
    unlisted.remove(SOURCE);
    let mut paths = BTreeMap::new();
    let list = object.get_mut("files").and_then(Value::as_array_mut).ok_or_else(form)?;
    for f in list.iter_mut() {
        let entry = f.as_object_mut().ok_or_else(form)?;
        let path = entry.get("path").and_then(Value::as_str).ok_or_else(form)?.to_string();
        if entry.contains_key("bytes") || entry.contains_key("sha384") {
            return Err(usage(text!("leave `bytes` and `sha384` out of manifest.json: `pack` measures the files")));
        }
        // Only a name that was found below the folder is opened.
        if !unlisted.remove(&path) {
            return Err(usage(text!("manifest.json lists '{path}': there is no such file, or it is listed twice", path = shown(&path))));
        }
        let lang = match entry.get("role").and_then(Value::as_str) {
            Some("docs") => path.strip_prefix("docs/").and_then(|p| p.strip_suffix(".md")),
            Some("texts") => path.strip_prefix("lang/").and_then(|p| p.strip_suffix(".po")),
            _ => None,
        };
        if let Some(lang) = lang {
            entry.entry("lang").or_insert_with(|| lang.into());
        }
        let file = dir.join(&path);
        let (bytes, sha384) = measure(&file, &path, publisher)?;
        entry.insert("bytes".into(), bytes.into());
        entry.insert("sha384".into(), sha384.into());
        paths.insert(path, file);
    }
    if let Some(name) = unlisted.iter().next() {
        return Err(usage(text!("'{name}' is not listed in manifest.json ({count} such files): list it, or keep it out of the folder", name = shown(name), count = unlisted.len())));
    }
    list.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    let bytes = koval_provenance::jcs::canonicalize(&m).map_err(|_| usage(text!("manifest.json holds a number that is not whole or is too large")))?;
    let manifest = Manifest::parse(&bytes).map_err(refused)?;
    Ok(Source { bytes, manifest, paths })
}

/// Writes through a new file beside the target, so that no half file stays.
fn replace(target: &Path, write: impl FnOnce(&mut std::fs::File) -> Result<(), KovalError>, check: impl FnOnce(&Path) -> Result<(), KovalError>) -> Result<u64, KovalError> {
    let part = target.with_file_name(format!(".{}.{}.part", target.file_name().and_then(|n| n.to_str()).unwrap_or("plugin"), std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&part).map_err(|e| io_error(&part, &e))?;
    let done = write(&mut f)
        .and_then(|()| f.sync_all().map_err(|e| io_error(&part, &e)))
        .and_then(|()| check(&part))
        // A link never replaces what is there.
        .and_then(|()| {
            std::fs::hard_link(&part, target).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => usage(text!("'{path}' already exists: remove it or choose another --output", path = shown(&target.display().to_string()))),
                _ => io_error(target, &e),
            })
        });
    // Only the file made above.
    let _ = std::fs::remove_file(&part);
    done?;
    std::fs::metadata(target).map(|m| m.len()).map_err(|e| io_error(target, &e))
}

pub fn pack(dir: &Path, publisher: &Path, output: &Path) -> Result<Done, KovalError> {
    let publisher = read_publisher(publisher)?;
    let Source { bytes, manifest, paths } = manifest_of(dir, &publisher)?;
    let target = output.join(format!("{}-{}{UNSIGNED_SUFFIX}", manifest.id, manifest.version));
    let size = replace(
        &target,
        |f| {
            package::write_unsigned(std::io::BufWriter::new(f), &bytes, |path| {
                let file = paths.get(path).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
                std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(file)
            })
            .map_err(refused)
        },
        |_| Ok(()),
    )?;
    Ok(Done::Packed { file: target.display().to_string(), bytes: size, id: manifest.id.clone(), version: manifest.version.clone(), digest: Manifest::digest(&bytes) })
}

pub fn sign(file: &Path, keys: &Path, output: &Path) -> Result<Done, KovalError> {
    let mut packed = Unproven::open(file).map_err(refused)?;
    if packed.has_signatures() {
        return Err(usage(text!("this file is signed already: sign what `koval plugin pack` wrote")));
    }
    let manifest = packed.manifest().clone();
    let bytes = packed.manifest_bytes().to_vec();
    let publisher = read_publisher(&keys.join(PUBLISHER_FILE))?;
    let secrets = secrets(keys, &publisher, &manifest)?;
    let signers: Vec<&dyn Signer> = secrets.iter().map(|k| k as &dyn Signer).collect();
    let temp = TempDir::new().map_err(not_checked)?;
    let files = temp.0.join("files");
    packed.extract(&files).map_err(refused)?;
    let numbers: BTreeMap<&str, usize> = manifest.files.iter().enumerate().map(|(i, f)| (f.path.as_str(), i)).collect();
    let signatures = package::sign(&bytes, &signers).map_err(refused)?;
    let name = format!("{}-{}{SUFFIX}", manifest.id, manifest.version);
    let target = output.join(&name);
    let mut set = Publishers::new();
    set.add(publisher.clone()).map_err(refused)?;
    let size = replace(
        &target,
        |f| {
            package::write(std::io::BufWriter::new(f), &bytes, &signatures, |path| {
                let n = numbers.get(path).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
                std::fs::File::open(files.join(n.to_string()))
            })
            .map_err(refused)
        },
        // What is given out is what the reader takes.
        |part| Package::open(part, &set, Purpose::Import).and_then(|mut p| p.verify_files()).map(drop).map_err(refused),
    )?;
    Ok(Done::Signed {
        file: target.display().to_string(),
        bytes: size,
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        digest: Manifest::digest(&bytes),
        publisher: publisher.id.clone(),
    })
}
