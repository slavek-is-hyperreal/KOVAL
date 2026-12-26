//! The file `<id>-<version>.kovalplugin`: header, manifest, signatures, zip.
//!
//! | Offset | Bytes | Field |
//! |---|---|---|
//! | 0 | 8 | magic `89 4B 56 50 0D 0A 1A 0A` |
//! | 8, 10 | 2, 2 | format 1, flags 0 |
//! | 12, 16 | 4, 4 | length of the manifest (M), of the signatures (S) |
//! | 20, 24 | 4, 8 | reserved 0, length of the zip (P) |
//! | 32 | M, S, P | manifest, signatures, zip; the file ends there |
//!
//! Numbers are little-endian. What is signed is the manifest bytes, as the
//! payload of a DSSE message of type [`PAYLOAD_TYPE`].
//!
//! [`Package::open`] keeps the order of checks: header and lengths; the keys
//! of the signature part must belong to a known publisher; both signatures
//! over the raw manifest bytes; only then the manifest is read. The zip is
//! gone through once by [`Package::verify_files`] or [`Package::extract`].

use crate::manifest::{FileEntry, Manifest, Role, FORMAT, MAX_MANIFEST, MAX_TEXT_FILE, MAX_ZIP};
use crate::publisher::{decode, find, Publishers, Purpose};
use crate::{text, zip, Error, Kind, Result, Text};
use koval_lang::text;
use koval_provenance::dsse::pae;
use koval_provenance::jcs;
use koval_provenance::keys::{self, Algorithm, Signer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha384};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub const MAGIC: [u8; 8] = *b"\x89KVP\r\n\x1a\n";
pub const HEADER_LEN: usize = 32;
pub const MAX_SIGNATURES: usize = 128 * 1024;
pub const PAYLOAD_TYPE: &str = "application/vnd.koval.plugin-manifest.v1+json";
pub const SUFFIX: &str = ".kovalplugin";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signatures {
    signatures: Vec<OneSignature>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OneSignature {
    alg: String,
    keyid: String,
    sig: String,
}

fn format_error(what: Text) -> Error {
    Error::new(Kind::Format, what)
}

fn signature_error(what: Text) -> Error {
    Error::new(Kind::Signature, what)
}

fn zip_error(what: Text) -> Error {
    Error::new(Kind::Zip, what)
}

#[derive(Debug, Clone, Copy)]
struct Header {
    manifest: usize,
    signatures: usize,
    zip: u64,
}

impl Header {
    /// `unsigned` lets the signature part be empty: the author's file of
    /// [`write_unsigned`], which only [`Unproven`] reads.
    fn parse(h: &[u8; HEADER_LEN], unsigned: bool) -> Result<Header> {
        let le = |at: usize, n: usize| h[at..at + n].iter().rev().fold(0u64, |v, b| v << 8 | u64::from(*b));
        if h[..8] != MAGIC {
            return Err(format_error(text!("not a plugin package")));
        }
        if le(8, 2) != u64::from(FORMAT) || le(10, 2) != 0 || le(20, 4) != 0 {
            return Err(format_error(text!("a format or a flag that this version of KOVAL does not know")));
        }
        let (m, s, p) = (le(12, 4), le(16, 4), le(24, 8));
        if m == 0 || m > MAX_MANIFEST as u64 || (s == 0 && !unsigned) || s > MAX_SIGNATURES as u64 || p > MAX_ZIP {
            return Err(format_error(text!("a part of the package is empty or larger than allowed")));
        }
        Ok(Header { manifest: m as usize, signatures: s as usize, zip: p })
    }

    fn bytes(&self) -> [u8; HEADER_LEN] {
        let mut h = [0u8; HEADER_LEN];
        h[..8].copy_from_slice(&MAGIC);
        h[8..10].copy_from_slice(&FORMAT.to_le_bytes());
        h[12..16].copy_from_slice(&(self.manifest as u32).to_le_bytes());
        h[16..20].copy_from_slice(&(self.signatures as u32).to_le_bytes());
        h[24..32].copy_from_slice(&self.zip.to_le_bytes());
        h
    }
}

/// The signature part, in its one form: canonical JSON, ML-DSA-87 first.
fn read_signatures(bytes: &[u8]) -> Result<Vec<(Algorithm, String, Vec<u8>)>> {
    let bad = || signature_error(text!("the signature part does not hold exactly one ML-DSA-87 and one SLH-DSA-SHA2-256s signature"));
    let parsed: Signatures = serde_json::from_slice(bytes).map_err(|_| bad())?;
    if !jcs::to_canonical(&parsed).is_ok_and(|c| c == bytes) || parsed.signatures.len() != 2 {
        return Err(bad());
    }
    parsed
        .signatures
        .into_iter()
        .zip(Algorithm::ALL)
        .map(|(s, alg)| {
            if s.alg != alg.id() || s.keyid.len() > 200 {
                return Err(bad());
            }
            let sig = decode(&s.sig, alg.signature_len()).ok_or_else(bad)?;
            Ok((alg, s.keyid, sig))
        })
        .collect()
}

/// The checks of a manifest and its signature part, in this order: both
/// signatures over the raw bytes by one publisher's keys, the authorized
/// digest, and only then the manifest.
fn check_signed(manifest_bytes: &[u8], signature_bytes: &[u8], publishers: &Publishers, purpose: Purpose) -> Result<(Manifest, String)> {
    let signatures = read_signatures(signature_bytes)?;
    let wanted: Vec<(Algorithm, &str)> = signatures.iter().map(|(a, k, _)| (*a, k.as_str())).collect();
    let (publisher, public) = find(publishers, &wanted, purpose)?;
    let message = pae(PAYLOAD_TYPE, manifest_bytes);
    for ((alg, _, sig), key) in signatures.iter().zip(&public) {
        if !keys::verify(*alg, key, &message, sig) {
            return Err(signature_error(text!("the {alg} signature does not verify", alg)));
        }
    }
    let digest = Manifest::digest(manifest_bytes);
    if matches!(purpose, Purpose::Authorized(authorized) if authorized != digest) {
        return Err(Error::new(Kind::NotAuthorized, text!("this is not the package that was authorized")));
    }
    let manifest = Manifest::parse(manifest_bytes)?;
    if manifest.publisher != publisher.id {
        return Err(Error::new(Kind::Publisher, text!("the manifest names another publisher than the keys belong to")));
    }
    let listed = manifest.signers.iter().map(|s| (s.alg.as_str(), s.keyid.as_str()));
    if !listed.eq(wanted.iter().map(|(a, k)| (a.id(), *k))) {
        return Err(signature_error(text!("the signatures are not those of the signer list in the manifest")));
    }
    Ok((manifest, digest))
}

/// Checks the manifest and signature bytes kept beside an authorized plugin
/// ([`VerifiedPackage::manifest_bytes`], [`VerifiedPackage::signatures`])
/// against today's publishers: at every start, so that a revoked key stops
/// it. The files are not read here.
pub fn check_stored(manifest: &[u8], signatures: &[u8], publishers: &Publishers, authorized_digest: &str) -> Result<Manifest> {
    if manifest.len() > MAX_MANIFEST || signatures.len() > MAX_SIGNATURES {
        return Err(format_error(text!("a part of the package is empty or larger than allowed")));
    }
    check_signed(manifest, signatures, publishers, Purpose::Authorized(authorized_digest)).map(|(m, _)| m)
}

/// An open file and its parts in front of the zip: nothing of them is checked.
struct Head {
    file: File,
    zip_at: u64,
    header: Header,
    manifest: Vec<u8>,
    signatures: Vec<u8>,
}

/// Opens one plain file, never through a link.
fn open_plain(path: &Path) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| Error::io(&e))?;
    if !file.metadata().map_err(|e| Error::io(&e))?.is_file() {
        return Err(format_error(text!("not a plain file")));
    }
    Ok(file)
}

/// Opens the file `name` of the import folder and reads nothing of it. A name
/// with a folder, a link, a device or a pipe is refused.
pub fn open_file_in(folder: &Path, name: &str) -> Result<File> {
    let plain = name.len() <= 200
        && name.ends_with(SUFFIX)
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !plain {
        return Err(format_error(text!("not a name of a plugin package in the import folder")));
    }
    open_plain(&folder.join(name))
}

/// Whether `name` is `<id>-<version>.kovalplugin` of this manifest.
pub fn check_name(name: &str, manifest: &Manifest) -> Result<()> {
    if name != format!("{}-{}{SUFFIX}", manifest.id, manifest.version) {
        return Err(format_error(text!("the name of the file is not the id and version of the plugin inside")));
    }
    Ok(())
}

/// Reads at a position of its own, so that nobody who shares the open file
/// moves it.
struct At<'a> {
    file: &'a File,
    at: u64,
}

impl Read for At<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = std::os::unix::fs::FileExt::read_at(self.file, buf, self.at)?;
        self.at += n as u64;
        Ok(n)
    }
}

/// Copies file number `index` of the list out of the package `file`, whose
/// manifest and signature part were verified ([`check_stored`]) and are given
/// as they stand in it. Where the file lies follows from the signed list
/// alone; nothing else of the package is read, and what is copied is compared
/// with the list. On an error what was written is worthless.
pub fn copy_entry(file: &File, manifest: &Manifest, manifest_bytes: &[u8], signatures: &[u8], index: usize, out: &mut impl Write) -> Result<()> {
    let entry = manifest.files.get(index).ok_or_else(|| format_error(text!("not a plugin package")))?;
    let header = |f: &FileEntry| zip::local_header(&f.path, f.bytes as u32, 0).len() as u64;
    let before: u64 = manifest.files[..index].iter().map(|f| header(f) + f.bytes).sum();
    let at = (HEADER_LEN + manifest_bytes.len() + signatures.len()) as u64 + before + header(entry);
    let mut text_file = matches!(entry.role, Role::Docs | Role::Texts).then(Vec::new);
    copy(&mut At { file, at }, entry, |part| {
        if let Some(t) = &mut text_file {
            t.extend_from_slice(part);
        }
        out.write_all(part)
    })?;
    text_file.map_or(Ok(()), |t| check_text(entry, &t))
}

/// Reads the header, the manifest and the signature part, unchecked.
fn read_head(mut file: File, unsigned: bool) -> Result<Head> {
    use std::io::{Seek, SeekFrom};
    let meta = file.metadata().map_err(|e| Error::io(&e))?;
    if !meta.is_file() {
        return Err(format_error(text!("not a plain file")));
    }
    file.seek(SeekFrom::Start(0)).map_err(|e| Error::io(&e))?;
    if meta.len() < HEADER_LEN as u64 {
        return Err(format_error(text!("not a plugin package")));
    }
    let mut h = [0u8; HEADER_LEN];
    file.read_exact(&mut h).map_err(|e| Error::io(&e))?;
    let header = Header::parse(&h, unsigned)?;
    // Every part is bounded above, so the sum cannot overflow.
    let zip_at = (HEADER_LEN + header.manifest + header.signatures) as u64;
    if meta.len() != zip_at + header.zip {
        return Err(format_error(text!("the length of the file is not what its header says")));
    }
    let manifest = read_part(&mut file, header.manifest)?;
    let signatures = read_part(&mut file, header.signatures)?;
    Ok(Head { file, zip_at, header, manifest, signatures })
}

/// A file whose form and manifest were read and **whose signatures were not
/// looked at**: the author's unsigned file of [`write_unsigned`], or a package
/// of a publisher nobody has added. It can be read to be signed or examined.
/// There is no way from it to a [`Package`] or a [`VerifiedPackage`].
#[derive(Debug)]
pub struct Unproven {
    file: File,
    zip_at: u64,
    manifest: Manifest,
    manifest_bytes: Vec<u8>,
    signed: bool,
}

impl Unproven {
    pub fn open(path: &Path) -> Result<Unproven> {
        let Head { file, zip_at, header, manifest: manifest_bytes, signatures: signature_bytes } = read_head(open_plain(path)?, true)?;
        if !signature_bytes.is_empty() {
            read_signatures(&signature_bytes)?;
        }
        let manifest = Manifest::parse(&manifest_bytes)?;
        if header.zip != manifest.zip_length() {
            return Err(zip_error(text!("the zip does not have the length that the file list gives")));
        }
        Ok(Unproven { file, zip_at, manifest, manifest_bytes, signed: !signature_bytes.is_empty() })
    }

    /// What the file says. Nothing of it is proven.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest_bytes
    }

    /// Whether a signature part is there; it was not verified.
    pub fn has_signatures(&self) -> bool {
        self.signed
    }

    /// Writes each file into the new folder `dest`, under its number in the
    /// file list, and compares it with the list as [`Package::extract`] does.
    pub fn extract(&mut self, dest: &Path) -> Result<()> {
        extract_to(&mut self.file, self.zip_at, &self.manifest, dest)
    }
}

/// A package whose header, signatures and manifest passed. Its files are not
/// checked yet: that gives a [`VerifiedPackage`].
#[derive(Debug)]
pub struct Package {
    file: File,
    zip_at: u64,
    manifest: Manifest,
    manifest_bytes: Vec<u8>,
    signatures: Vec<u8>,
    digest: String,
}

/// A package whose every file was compared with the signed list. Only this
/// goes to the person who consents. It comes from [`Package::verify_files`]
/// and [`Package::extract`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPackage {
    manifest: Manifest,
    manifest_bytes: Vec<u8>,
    signatures: Vec<u8>,
    digest: String,
    files: Vec<Extracted>,
}

impl VerifiedPackage {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// To keep beside the extracted files.
    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest_bytes
    }

    /// The signature part, to keep beside the extracted files.
    pub fn signatures(&self) -> &[u8] {
        &self.signatures
    }

    /// `sha384:<hex>` of the manifest: the identity of the plugin.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// What [`Package::extract`] wrote; empty after [`Package::verify_files`].
    pub fn files(&self) -> &[Extracted] {
        &self.files
    }
}

/// A file that [`Package::extract`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// The name in the new folder: a number, never the name of the package.
    pub stored: String,
    pub entry: FileEntry,
}

fn read_part(file: &mut File, len: usize) -> Result<Vec<u8>> {
    let mut v = vec![0; len];
    file.read_exact(&mut v).map_err(|e| Error::io(&e))?;
    Ok(v)
}

impl Package {
    /// Opens the file `name` of the import folder. A name with a folder, a
    /// link, a device or a pipe is refused, and a name that is not
    /// `<id>-<version>.kovalplugin` of what is inside.
    pub fn open_in(folder: &Path, name: &str, publishers: &Publishers, purpose: Purpose) -> Result<Package> {
        let p = Package::from_file(open_file_in(folder, name)?, publishers, purpose)?;
        check_name(name, &p.manifest)?;
        Ok(p)
    }

    /// Opens one plain file and checks everything but the zip. All later
    /// reading is from this open file.
    pub fn open(path: &Path, publishers: &Publishers, purpose: Purpose) -> Result<Package> {
        Package::from_file(open_plain(path)?, publishers, purpose)
    }

    /// The same for a file that somebody else has opened.
    pub fn from_file(file: File, publishers: &Publishers, purpose: Purpose) -> Result<Package> {
        let Head { file, zip_at, header, manifest: manifest_bytes, signatures: signature_bytes } = read_head(file, false)?;
        let (manifest, digest) = check_signed(&manifest_bytes, &signature_bytes, publishers, purpose)?;
        if header.zip != manifest.zip_length() {
            return Err(zip_error(text!("the zip does not have the length that the file list gives")));
        }
        Ok(Package { file, zip_at, manifest, manifest_bytes, signatures: signature_bytes, digest })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest_bytes
    }

    /// `sha384:<hex>` of the manifest: the identity of the plugin.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// What [`Package::extract`] writes, to check the free space before.
    pub fn unpacked_bytes(&self) -> u64 {
        self.manifest.files.iter().map(|f| f.bytes).sum()
    }

    fn verified(&self, files: Vec<Extracted>) -> VerifiedPackage {
        let (manifest, manifest_bytes) = (self.manifest.clone(), self.manifest_bytes.clone());
        VerifiedPackage { manifest, manifest_bytes, signatures: self.signatures.clone(), digest: self.digest.clone(), files }
    }

    /// Goes through the zip and writes nothing.
    pub fn verify_files(&mut self) -> Result<VerifiedPackage> {
        walk(&mut self.file, self.zip_at, &self.manifest, None)?;
        Ok(self.verified(Vec::new()))
    }

    /// Writes each file into the new folder `dest`, under a number. On any
    /// difference the folder is deleted again. The files and the folder are
    /// synced; renaming to the store is the caller's step.
    pub fn extract(&mut self, dest: &Path) -> Result<VerifiedPackage> {
        extract_to(&mut self.file, self.zip_at, &self.manifest, dest)?;
        Ok(self.verified(self.manifest.files.iter().enumerate().map(|(i, f)| Extracted { stored: i.to_string(), entry: f.clone() }).collect()))
    }
}

/// [`walk`] into the new folder `dest`, which is deleted again on a failure.
fn extract_to(file: &mut File, zip_at: u64, manifest: &Manifest, dest: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(dest).map_err(|e| Error::io(&e))?;
    let done = walk(file, zip_at, manifest, Some(dest)).and_then(|()| File::open(dest).and_then(|d| d.sync_all()).map_err(|e| Error::io(&e)));
    if done.is_err() {
        // Only the folder made above.
        let _ = std::fs::remove_dir_all(dest);
    }
    done
}

fn expect(file: &mut File, wanted: &[u8]) -> Result<()> {
    let got = read_part(file, wanted.len())?;
    if got != wanted {
        return Err(zip_error(text!("the zip is not the one that the file list allows")));
    }
    Ok(())
}

fn walk(file: &mut File, zip_at: u64, manifest: &Manifest, dest: Option<&Path>) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    use std::os::unix::fs::OpenOptionsExt;
    file.seek(SeekFrom::Start(zip_at)).map_err(|e| Error::io(&e))?;
    let mut central = Vec::new();
    let mut offset = 0u64;
    let count = manifest.files.len();
    for (i, entry) in manifest.files.iter().enumerate() {
        // Sizes and offsets are below MAX_ZIP, which fits in 32 bits.
        let size = entry.bytes as u32;
        let expected = zip::local_header(&entry.path, size, 0);
        let header = read_part(file, expected.len())?;
        let same = |r: std::ops::Range<usize>| header[r.clone()] == expected[r];
        if !same(0..zip::LOCAL_CRC.start) || !same(zip::LOCAL_CRC.end..expected.len()) {
            return Err(zip_error(text!("the zip is not the one that the file list allows")));
        }
        let mut out = match dest {
            Some(d) => Some(std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(d.join(i.to_string())).map_err(|e| Error::io(&e))?),
            None => None,
        };
        let mut text_file = matches!(entry.role, Role::Docs | Role::Texts).then(Vec::new);
        let crc = copy(file, entry, |part| {
            if let Some(t) = &mut text_file {
                t.extend_from_slice(part);
            }
            out.as_mut().map_or(Ok(()), |f| f.write_all(part))
        })?;
        if header[zip::LOCAL_CRC] != crc.to_le_bytes() {
            return Err(zip_error(text!("a CRC-32 of the zip is wrong")));
        }
        if let Some(t) = text_file {
            check_text(entry, &t)?;
        }
        if let Some(f) = out {
            f.sync_all().map_err(|e| Error::io(&e))?;
        }
        central.extend_from_slice(&zip::central_record(&entry.path, size, crc, offset as u32));
        offset += header.len() as u64 + entry.bytes;
    }
    let end = zip::end_record(count as u16, central.len() as u32, offset as u32);
    central.extend_from_slice(&end);
    expect(file, &central)?;
    // The file must end here, also if it grew since it was opened.
    if file.read(&mut [0]).map_err(|e| Error::io(&e))? != 0 {
        return Err(format_error(text!("the length of the file is not what its header says")));
    }
    Ok(())
}

/// Reads exactly the bytes of `entry` from `from`, hands them to `sink`,
/// compares the SHA-384 and gives the CRC-32.
fn copy(from: &mut impl Read, entry: &FileEntry, mut sink: impl FnMut(&[u8]) -> std::io::Result<()>) -> Result<u32> {
    let differs = || zip_error(text!("a file differs from the list: {path}", path = text::clean_line(&entry.path, 80)));
    let mut sha = Sha384::new();
    let mut crc = zip::Crc32::default();
    let mut left = entry.bytes;
    let mut buf = vec![0u8; 1 << 16];
    while left > 0 {
        let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = from.read(&mut buf[..want]).map_err(|e| Error::io(&e))?;
        if n == 0 {
            return Err(differs());
        }
        sha.update(&buf[..n]);
        crc.update(&buf[..n]);
        sink(&buf[..n]).map_err(|e| Error::io(&e))?;
        left -= n as u64;
    }
    if koval_provenance::hex(&sha.finalize()) != entry.sha384 {
        return Err(differs());
    }
    Ok(crc.finish())
}

/// Documentation and translations are read by people: UTF-8, no forbidden
/// characters, also not behind an escape of a `.po` file.
fn check_text(entry: &FileEntry, bytes: &[u8]) -> Result<()> {
    let bad = || Error::new(Kind::Content, text!("empty, not UTF-8 text, or with control, direction or invisible characters: {path}", path = text::clean_line(&entry.path, 80)));
    debug_assert!(bytes.len() as u64 <= MAX_TEXT_FILE);
    let s = std::str::from_utf8(bytes).map_err(|_| bad())?;
    if s.trim().is_empty() || !text::is_block(s) {
        return Err(bad());
    }
    if !text::few_marks(s) || (entry.role == Role::Texts && crate::po::check(s).is_none()) {
        return Err(bad());
    }
    Ok(())
}

/// The signature part for `manifest`: one signature of each algorithm, by the
/// keys of its signer list.
pub fn sign(manifest: &[u8], signers: &[&dyn Signer]) -> Result<Vec<u8>> {
    let m = Manifest::parse(manifest)?;
    let named = m.signers.iter().map(|s| (s.alg.as_str(), s.keyid.as_str()));
    if !named.eq(signers.iter().map(|s| (s.alg().id(), s.keyid()))) {
        return Err(signature_error(text!("the signing keys are not those of the signer list in the manifest")));
    }
    let message = pae(PAYLOAD_TYPE, manifest);
    let failed = || signature_error(text!("signing failed"));
    let signatures = signers
        .iter()
        .map(|s| {
            use base64::Engine as _;
            let sig = s.sign(&message).map_err(|_| failed())?;
            Ok(OneSignature { alg: s.alg().id().to_string(), keyid: s.keyid().to_string(), sig: base64::engine::general_purpose::STANDARD.encode(sig) })
        })
        .collect::<Result<Vec<_>>>()?;
    jcs::to_canonical(&Signatures { signatures }).map_err(|_| failed())
}

/// Writes a package. `open` gives the content of a file of the list; it is
/// called twice for each, first to check it and take its CRC-32. The same
/// files and signatures give the same bytes. The signature part is checked
/// for its form only: the reader verifies it.
pub fn write<R: Read>(out: impl Write, manifest: &[u8], signatures: &[u8], open: impl FnMut(&str) -> std::io::Result<R>) -> Result<()> {
    let m = Manifest::parse(manifest)?;
    let signed = read_signatures(signatures)?;
    let named = m.signers.iter().map(|s| (s.alg.as_str(), s.keyid.as_str()));
    if !named.eq(signed.iter().map(|(a, k, _)| (a.id(), k.as_str()))) || signatures.len() > MAX_SIGNATURES {
        return Err(signature_error(text!("the signatures are not those of the signer list in the manifest")));
    }
    write_parts(out, &m, manifest, signatures, open)
}

/// The author's file before it is signed: a package with an empty signature
/// part. The same manifest and files give the same bytes. [`Package::open`]
/// refuses it; [`Unproven`] reads it.
pub fn write_unsigned<R: Read>(out: impl Write, manifest: &[u8], open: impl FnMut(&str) -> std::io::Result<R>) -> Result<()> {
    let m = Manifest::parse(manifest)?;
    write_parts(out, &m, manifest, &[], open)
}

fn write_parts<R: Read>(mut out: impl Write, m: &Manifest, manifest: &[u8], signatures: &[u8], mut open: impl FnMut(&str) -> std::io::Result<R>) -> Result<()> {
    let io = |e: std::io::Error| Error::io(&e);
    let header = Header { manifest: manifest.len(), signatures: signatures.len(), zip: m.zip_length() };
    out.write_all(&header.bytes()).map_err(io)?;
    out.write_all(manifest).map_err(io)?;
    out.write_all(signatures).map_err(io)?;
    let mut central = Vec::new();
    let mut offset = 0u64;
    for entry in &m.files {
        let mut text_file = matches!(entry.role, Role::Docs | Role::Texts).then(Vec::new);
        let mut first = open(&entry.path).map_err(io)?;
        let crc = copy(&mut first, entry, |part| {
            if let Some(t) = &mut text_file {
                t.extend_from_slice(part);
            }
            Ok(())
        })?;
        if first.read(&mut [0]).map_err(io)? != 0 {
            return Err(zip_error(text!("a file differs from the list: {path}", path = text::clean_line(&entry.path, 80))));
        }
        if let Some(t) = text_file {
            check_text(entry, &t)?;
        }
        let local = zip::local_header(&entry.path, entry.bytes as u32, crc);
        out.write_all(&local).map_err(io)?;
        copy(&mut open(&entry.path).map_err(io)?, entry, |part| out.write_all(part))?;
        central.extend_from_slice(&zip::central_record(&entry.path, entry.bytes as u32, crc, offset as u32));
        offset += local.len() as u64 + entry.bytes;
    }
    let end = zip::end_record(m.files.len() as u16, central.len() as u32, offset as u32);
    out.write_all(&central).map_err(io)?;
    out.write_all(&end).map_err(io)?;
    out.flush().map_err(io)
}
