//! Keys, publishers and small real packages for the tests.
#![allow(dead_code)]

use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package::{self, Package};
use koval_plugin_format::publisher::{Publisher, Publishers, Purpose};
use koval_provenance::keys::{Algorithm, SecretKey, Signer};
use serde_json::{json, Value};
use sha2::{Digest, Sha384};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

pub type Files = BTreeMap<String, Vec<u8>>;

/// The content of a publisher file that a test may change.
pub type Draft = Publisher;

pub fn checked(draft: &Draft) -> koval_plugin_format::Result<Publisher> {
    draft.check()?;
    Ok(draft.clone())
}

/// The set that an administrator gets who adds these files one by one.
pub fn set_of(drafts: &[Draft]) -> koval_plugin_format::Result<Publishers> {
    let mut set = Publishers::new();
    for d in drafts {
        set.add(checked(d)?)?;
    }
    Ok(set)
}

pub struct Pair {
    pub ml: SecretKey,
    pub slh: SecretKey,
}

impl Pair {
    pub fn new() -> Pair {
        let key = |a| SecretKey::generate(a).unwrap();
        Pair { ml: key(Algorithm::MlDsa87), slh: key(Algorithm::SlhDsaSha2_256s) }
    }
    pub fn signers(&self) -> [&dyn Signer; 2] {
        [&self.ml, &self.slh]
    }
    pub fn publisher(&self, id: &str) -> Draft {
        Draft { id: id.into(), name: "A publisher".into(), counter: 1, keys: vec![self.ml.public_key("active", None), self.slh.public_key("active", None)] }
    }
}

/// The keys of the publisher, made once: SLH-DSA is slow.
pub fn keys() -> &'static Pair {
    static KEYS: OnceLock<Pair> = OnceLock::new();
    KEYS.get_or_init(Pair::new)
}

pub fn examples() -> Value {
    serde_json::from_str::<Value>(include_str!("../samples/examples.json")).unwrap()["manifests"].clone()
}

pub fn canonical(v: &Value) -> Vec<u8> {
    koval_provenance::jcs::canonicalize(v).unwrap()
}

fn sha(data: &[u8]) -> String {
    koval_provenance::hex(&Sha384::digest(data))
}

fn content(path: &str) -> Vec<u8> {
    match path {
        "lang/pl.po" => "msgid \"\"\nmsgstr \"Language: pl\\n\"\n\nmsgid \"Name\"\nmsgstr \"Nazwa\"\n".into(),
        "docs/pl.md" => "# Wtyczka\n\nZażółć gęślą jaźń.\n".into(),
        "docs/en.md" => "# Plugin\n\nText.\n".into(),
        _ => format!("content of {path}\n").into_bytes(),
    }
}

/// An example manifest with real sizes, digests and key ids, its publisher id
/// and the files it lists.
pub fn example(name: &str, pair: &Pair) -> (Value, Files) {
    let mut m = examples()[name].clone();
    let mut files = Files::new();
    for f in m["files"].as_array_mut().unwrap() {
        let path = f["path"].as_str().unwrap().to_string();
        let data = content(&path);
        f["bytes"] = json!(data.len());
        f["sha384"] = json!(sha(&data));
        files.insert(path, data);
    }
    m["signers"] = json!([
        {"alg": "ML-DSA-87", "keyid": pair.ml.keyid()},
        {"alg": "SLH-DSA-SHA2-256s", "keyid": pair.slh.keyid()},
    ]);
    (m, files)
}

pub fn build(m: &Value, files: &Files, pair: &Pair) -> Vec<u8> {
    let manifest = canonical(m);
    let signatures = package::sign(&manifest, &pair.signers()).unwrap();
    let mut out = Vec::new();
    package::write(&mut out, &manifest, &signatures, |p| Ok(&files[p][..])).unwrap();
    out
}

/// A small valid package of each example, signed once.
pub fn valid(name: &'static str) -> Vec<u8> {
    static DOCTOR: OnceLock<Vec<u8>> = OnceLock::new();
    let make = || {
        let (m, files) = example(name, keys());
        build(&m, &files, keys())
    };
    if name == "doctor" {
        DOCTOR.get_or_init(make).clone()
    } else {
        make()
    }
}

/// The parts of a package: manifest, signature part, zip.
pub fn parts(package: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let n = |at: usize| u32::from_le_bytes(package[at..at + 4].try_into().unwrap()) as usize;
    let (m, s) = (n(12), n(16));
    (package[32..32 + m].to_vec(), package[32 + m..32 + m + s].to_vec(), package[32 + m + s..].to_vec())
}

/// A package from parts, with a header that fits them.
pub fn assemble(manifest: &[u8], signatures: &[u8], zip: &[u8]) -> Vec<u8> {
    let mut v = koval_plugin_format::package::MAGIC.to_vec();
    v.extend_from_slice(&[1, 0, 0, 0]);
    v.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
    v.extend_from_slice(&(signatures.len() as u32).to_le_bytes());
    v.extend_from_slice(&[0; 4]);
    v.extend_from_slice(&(zip.len() as u64).to_le_bytes());
    v.extend_from_slice(manifest);
    v.extend_from_slice(signatures);
    v.extend_from_slice(zip);
    v
}

/// A zip of these entries in this order, with right CRCs and offsets.
pub fn zip_of<'a>(files: impl IntoIterator<Item = (&'a String, &'a Vec<u8>)>) -> Vec<u8> {
    use koval_plugin_format::zip::{central_record, end_record, local_header, Crc32};
    let (mut zip, mut central, mut n) = (Vec::new(), Vec::new(), 0);
    for (path, data) in files {
        let mut crc = Crc32::default();
        crc.update(data);
        let (size, crc) = (data.len() as u32, crc.finish());
        central.extend(central_record(path, size, crc, zip.len() as u32));
        zip.extend(local_header(path, size, crc));
        zip.extend_from_slice(data);
        n += 1;
    }
    let end = end_record(n, central.len() as u32, zip.len() as u32);
    zip.extend(central);
    zip.extend(end);
    zip
}

/// A new empty folder below TMPDIR, deleted when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("koval-plugin-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&p).unwrap();
        Folder(p)
    }
    pub fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, data).unwrap();
        p
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `Package::open` with the set of these publishers.
pub fn open(path: &std::path::Path, publishers: &[Draft], purpose: Purpose) -> koval_plugin_format::Result<Package> {
    Package::open(path, set_of(publishers)?.list(), purpose)
}

/// `Package::open_in` with the set of these publishers.
pub fn open_in(folder: &std::path::Path, name: &str, publishers: &[Draft], purpose: Purpose) -> koval_plugin_format::Result<Package> {
    Package::open_in(folder, name, set_of(publishers)?.list(), purpose)
}

/// A purpose, or `Purpose::Authorized` alone: the package at hand is then the
/// authorized one.
pub trait AsPurpose {
    fn purpose(self, digest: &'static str) -> Purpose<'static>;
}

impl AsPurpose for Purpose<'static> {
    fn purpose(self, _: &'static str) -> Purpose<'static> {
        self
    }
}

impl<F: Fn(&'static str) -> Purpose<'static>> AsPurpose for F {
    fn purpose(self, digest: &'static str) -> Purpose<'static> {
        self(digest)
    }
}

pub fn open_with(folder: &Folder, data: &[u8], publishers: &[Draft], purpose: impl AsPurpose) -> koval_plugin_format::Result<Package> {
    let p = folder.file("p.kovalplugin", data);
    // A few bytes of a test are kept for good.
    let digest = Box::leak(Manifest::digest(&parts(data).0).into_boxed_str());
    open(&p, publishers, purpose.purpose(digest))
}

/// Opens and goes through the zip, as an import does.
pub fn accept(data: &[u8], publishers: &[Draft]) -> koval_plugin_format::Result<Manifest> {
    let folder = Folder::new();
    let mut p = open_with(&folder, data, publishers, Purpose::Import)?;
    Ok(p.verify_files()?.manifest().clone())
}
