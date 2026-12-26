//! The locked key file of this computer: the private key with which `koval`
//! proves requests and acts ([`koval_provenance::proof`]), locked with a
//! password, like an SSH key.
//!
//! AES-256-GCM under Argon2id(password, 32 random bytes). No cryptography of
//! our own: Argon2id is RFC 9106, version 0x13, with 32 bytes of output; the
//! settings written today are its second recommended option (section 4: 3
//! rounds, 4 lanes, 64 MiB), with a longer salt.
//!
//! **The password** is normalised to Unicode's form NFKC before it is counted
//! and used, as different keyboards and systems write one letter in different
//! ways: "ó" as one code point or as "o" with an accent, a blank as one of
//! several widths. After that a file opens on every computer with the password
//! as a person sees it. (NIST SP 800-63B, revision 3, section 5.1.1.2: NFKC or
//! NFKD. Revision 4, section 3.1.1.2, names NFC, which would keep blanks of
//! different width apart.) Characters Unicode does not know yet are refused in a
//! new password, because a later version might normalise them differently
//! (Unicode Standard Annex 15, section 12.1).
//!
//! # The file, version 1
//!
//! | Bytes | What |
//! |---|---|
//! | 8 | `KOVALKEY` |
//! | 1 | version, 1 |
//! | 4, 4, 4 | memory in KiB, rounds, lanes; big-endian, like all numbers here |
//! | 32 | salt |
//! | 12 | nonce of AES-GCM |
//! | 48 | key id: SHA-384 of the public key |
//! | 2 | length of the address |
//! | up to 512 | name of the server the key is for: its address, `#`, its identity |
//! | 32 + 16 | the seed of the key, encrypted, and the tag |
//!
//! Everything before the encrypted part is its associated data, so the lock
//! covers each byte of the file. Key id and address can be read without the
//! password, for a prompt that names the server; they are proven only by
//! [`LockedKey::unlock`].
//!
//! **Nonce.** AES-GCM must never use a nonce twice with one key (NIST SP
//! 800-38D, section 8). Each locking takes a new random salt, so each key of
//! AES encrypts exactly once; the nonce is random as well (section 8.2.2).
//!
//! **Copies.** A new password locks a new file. An older copy (a backup, a
//! second hard link) still opens with the old password and holds the same key.
//! Against a stolen file only removing this computer at the server helps.
//!
//! The file is the only copy: a forgotten password has no way back.

use crate::error::{ErrorCode, KovalError};
use crate::lang::{self, Text};
use crate::text;
use argon2::{Algorithm, Argon2, Block, Params, Version};
use koval_provenance::proof::{server_is_sound, server_name_is_sound, server_parts, FactorKey, KeyId, MAX_SERVER, SEED_LEN};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use unicode_normalization::{char::is_public_assigned, UnicodeNormalization as _};
use zeroize::Zeroizing;

/// Shortest password, in characters.
pub const MIN_PASSWORD: usize = 12;
/// Longest password, in bytes of its normalised form.
pub const MAX_PASSWORD: usize = 1024;

const MAGIC: &[u8; 8] = b"KOVALKEY";
const VERSION: u8 = 1;
const SALT_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// Everything but the address.
const FIXED_LEN: usize = 8 + 1 + 12 + SALT_LEN + NONCE_LEN + 48 + 2 + SEED_LEN + TAG_LEN;
const MAX_LEN: usize = FIXED_LEN + MAX_SERVER;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Settings {
    memory_kib: u32,
    rounds: u32,
    lanes: u32,
}

/// The settings a file may have. The upper ones protect this computer from a
/// file that asks for endless memory or time, the lower ones the key.
struct Limits {
    least: Settings,
    most: Settings,
}

/// What new files get.
const WRITTEN: Settings = Settings { memory_kib: 64 * 1024, rounds: 3, lanes: 4 };
/// Room upwards, so that later versions may write stronger settings.
const LIMITS: Limits = Limits { least: Settings { memory_kib: 64 * 1024, rounds: 3, lanes: 1 }, most: Settings { memory_kib: 512 * 1024, rounds: 10, lanes: 16 } };

impl Limits {
    fn allow(&self, s: &Settings) -> bool {
        (self.least.memory_kib..=self.most.memory_kib).contains(&s.memory_kib)
            && (self.least.rounds..=self.most.rounds).contains(&s.rounds)
            && (self.least.lanes..=self.most.lanes).contains(&s.lanes)
    }
}

/// Why a key file cannot be written or opened.
#[derive(Debug, Clone)]
pub enum KeyError {
    /// The password is wrong or the file is damaged. Nobody can tell which.
    Locked,
    /// A new password with fewer than [`MIN_PASSWORD`] characters.
    TooShort,
    /// A new password with more than [`MAX_PASSWORD`] bytes.
    TooLong,
    /// A new password with a character that Unicode does not know (yet).
    UnknownCharacter,
    /// An address over plain `http` that is not this computer itself.
    PlainHttp(String),
    /// Not the one spelling of an address, see [`server_is_sound`].
    Server(String),
    /// There is a key at this place already. It is never overwritten.
    Exists,
    /// Other users of this computer may read or change the file.
    Open(PathBuf),
    /// The file, or its folder, is a link. What it leads to may change.
    Link(PathBuf),
    /// Other users may look into the folder of the file, or change it.
    Folder(PathBuf),
    /// No memory for the password function.
    Memory,
    /// The file cannot be read or written, or something else outside failed.
    Io(Text),
}

impl KeyError {
    fn text(&self) -> Text {
        match self {
            KeyError::Locked => text!("the key of this computer cannot be opened: the password is wrong or the file is damaged"),
            KeyError::TooShort => text!("the password is too short: at least {least} characters", least = MIN_PASSWORD),
            KeyError::TooLong => text!("the password is too long: at most {most} bytes", most = MAX_PASSWORD),
            KeyError::UnknownCharacter => text!("the password has a character that other computers may read differently"),
            KeyError::PlainHttp(server) => text!("KOVAL's key does not work over plain http with another computer ({server})", server),
            KeyError::Server(server) => text!("the server's address cannot be used like this: {server}", server),
            KeyError::Exists => text!("this computer already has a key for this server"),
            KeyError::Open(path) => text!("other users of this computer have access to the key file {path}", path = path.display().to_string()),
            KeyError::Link(path) => text!("{path} is a link; the key file and its folder must be the real ones", path = path.display().to_string()),
            KeyError::Folder(path) => text!("the folder of the key file is not yours alone: {path}", path = path.display().to_string()),
            KeyError::Memory => text!("not enough free memory to open the key"),
            KeyError::Io(what) => text!("the key file cannot be read or written: {what}", what = what.clone()),
        }
    }
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text().english())
    }
}

impl std::error::Error for KeyError {}

impl From<KeyError> for KovalError {
    fn from(e: KeyError) -> Self {
        let code = match e {
            KeyError::TooShort | KeyError::TooLong | KeyError::UnknownCharacter | KeyError::PlainHttp(_) | KeyError::Server(_) => ErrorCode::UsageGeneric,
            _ => ErrorCode::LocalIo,
        };
        let err = KovalError::new(code, e.text());
        match e {
            KeyError::Locked => err.with_hint(text!("Try the password again. If it is lost, or the file is damaged, nothing can open this key: add this computer again.")),
            KeyError::TooShort | KeyError::TooLong | KeyError::UnknownCharacter => err.with_hint(text!("Choose another password.")),
            KeyError::PlainHttp(_) => err.with_hint(text!("There are two ways: give the server https, or reach it through an SSH tunnel and use http://127.0.0.1:PORT as its address.")),
            KeyError::Server(_) => err.with_hint(text!("Write it as https://NAME or https://NAME:PORT, in lower case and with nothing behind it.")),
            KeyError::Exists => err.with_hint(text!("Change its password, or remove this computer first.")),
            KeyError::Open(_) => err.with_hint(text!("Only you may have access: chmod 600. If others could read the file, add this computer anew and remove the old one: koval computer remove.")),
            KeyError::Folder(_) => err.with_hint(text!("Only you may have access: chmod 700. Then look whether every file in it is yours.")),
            _ => err,
        }
    }
}

fn io(e: std::io::Error) -> KeyError {
    KeyError::Io(lang::io(&e))
}

/// A key file that was read, still locked.
#[derive(Clone)]
pub struct LockedKey {
    bytes: Vec<u8>,
    settings: Settings,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
    id: KeyId,
    server: String,
}

/// Takes the next `N` bytes.
fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (first, after) = rest.split_first_chunk::<N>()?;
    *rest = after;
    Some(*first)
}

impl LockedKey {
    /// Reads the file. Refused: one that others may read or change, one that
    /// belongs to somebody else, a link, one in a folder that others can reach,
    /// and what is not a plain file.
    pub fn read(path: &Path) -> Result<Self, KeyError> {
        private_folder(folder_of(path))?;
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        {
            // Opening a pipe would wait for its other end. For a file it changes nothing.
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        }
        let file = opts.open(path).map_err(|e| if is_link(path) { KeyError::Link(path.to_path_buf()) } else { io(e) })?;
        // Of the open file, so that nobody can change it for another one meanwhile.
        let meta = file.metadata().map_err(io)?;
        if !meta.is_file() {
            return Err(KeyError::Io(text!("not a plain file")));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            // SAFETY: geteuid has no arguments and cannot fail.
            if !only_for(meta.mode(), meta.uid(), unsafe { libc::geteuid() }) {
                return Err(KeyError::Open(path.to_path_buf()));
            }
        }
        let mut bytes = Vec::new();
        file.take(MAX_LEN as u64 + 1).read_to_end(&mut bytes).map_err(io)?;
        Self::parse(bytes, &LIMITS).ok_or(KeyError::Locked)
    }

    /// The length follows from the content, so a cut or longer file is refused
    /// here, and so are settings outside the limits: before any memory is
    /// taken for them.
    fn parse(bytes: Vec<u8>, limits: &Limits) -> Option<Self> {
        let mut rest = &bytes[..];
        if bytes.len() > MAX_LEN || take(&mut rest)? != *MAGIC || take(&mut rest)? != [VERSION] {
            return None;
        }
        let settings = Settings {
            memory_kib: u32::from_be_bytes(take(&mut rest)?),
            rounds: u32::from_be_bytes(take(&mut rest)?),
            lanes: u32::from_be_bytes(take(&mut rest)?),
        };
        let (salt, nonce, id) = (take(&mut rest)?, take(&mut rest)?, KeyId(take(&mut rest)?));
        let len = usize::from(u16::from_be_bytes(take(&mut rest)?));
        let (server, sealed) = rest.split_at_checked(len)?;
        let server = std::str::from_utf8(server).ok().filter(|s| server_name_is_sound(s))?.to_string();
        if sealed.len() != SEED_LEN + TAG_LEN || !limits.allow(&settings) {
            return None;
        }
        Some(LockedKey { settings, salt, nonce, id, server, bytes })
    }

    /// The server the file says it is for. Not proven before `unlock`.
    pub fn server(&self) -> &str {
        &self.server
    }

    /// The key id the file names. Not proven before `unlock`.
    pub fn id(&self) -> KeyId {
        self.id
    }

    /// Opens the key. Takes 64 MiB and a moment, on purpose.
    pub fn unlock(&self, password: &str) -> Result<FactorKey, KeyError> {
        let password = normalised(password).ok_or(KeyError::Locked)?;
        let (head, sealed) = self.bytes.split_at(self.bytes.len() - SEED_LEN - TAG_LEN);
        let mut sealed = Zeroizing::new(sealed.to_vec());
        let opened = cipher(&password, &self.salt, &self.settings)?
            .open_in_place(Nonce::assume_unique_for_key(self.nonce), Aad::from(head), &mut sealed)
            .map_err(|_| KeyError::Locked)?;
        let mut seed = Zeroizing::new([0u8; SEED_LEN]);
        seed.copy_from_slice(opened);
        let key = FactorKey::from_seed(&seed);
        // AES-GCM alone does not bind a file to one key: a crafted one can open
        // with several passwords. The key id allows only one content.
        if key.id() == self.id {
            Ok(key)
        } else {
            Err(KeyError::Locked)
        }
    }
}

fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

/// Whoever can write into the folder can put another file in the place of the
/// key. Looked at is the folder itself, not those above it.
pub fn private_folder(dir: &Path) -> Result<(), KeyError> {
    let meta = dir.symlink_metadata().map_err(io)?;
    if meta.file_type().is_symlink() {
        return Err(KeyError::Link(dir.to_path_buf()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        // SAFETY: geteuid has no arguments and cannot fail.
        if !only_for(meta.mode(), meta.uid(), unsafe { libc::geteuid() }) {
            return Err(KeyError::Folder(dir.to_path_buf()));
        }
    }
    Ok(())
}

/// Whether a file of `owner` with these permissions is for `me` alone. Root can
/// read every file, but one of somebody else is not root's key.
#[cfg(unix)]
fn only_for(mode: u32, owner: u32, me: u32) -> bool {
    mode & 0o077 == 0 && owner == me
}

/// The password in the form NFKC; `None` when that has more than
/// [`MAX_PASSWORD`] bytes.
fn normalised(password: &str) -> Option<Zeroizing<String>> {
    // Room from the start: a string that grows leaves copies behind.
    let mut out = Zeroizing::new(String::with_capacity(MAX_PASSWORD));
    for c in password.nfkc() {
        if out.len() + c.len_utf8() > MAX_PASSWORD {
            return None;
        }
        out.push(c);
    }
    Some(out)
}

/// Checks a new password and gives its normalised form.
fn new_password(password: &str) -> Result<Zeroizing<String>, KeyError> {
    let out = normalised(password).ok_or(KeyError::TooLong)?;
    if !password.chars().all(is_public_assigned) {
        return Err(KeyError::UnknownCharacter);
    }
    // The smaller number: normalising joins a letter and its accent, but also
    // makes several letters of one sign.
    if out.chars().count().min(password.chars().count()) < MIN_PASSWORD {
        return Err(KeyError::TooShort);
    }
    Ok(out)
}

/// Whether a key can be made for this address, with the reason if not.
pub fn check_server(server: &str) -> Result<(), KeyError> {
    if server_name_is_sound(server) {
        return Ok(());
    }
    let server = server_parts(server).0;
    let shown: String = server.chars().take(200).flat_map(char::escape_debug).collect();
    match server.strip_prefix("http://").map(|rest| server_is_sound(&format!("https://{rest}"))) {
        Some(true) => Err(KeyError::PlainHttp(shown)),
        _ => Err(KeyError::Server(shown)),
    }
}

/// The bytes of a new file for `key`.
fn lock(key: &FactorKey, server: &str, password: &str, settings: &Settings) -> Result<Vec<u8>, KeyError> {
    let password = new_password(password)?;
    check_server(server)?;
    let server_len = u16::try_from(server.len()).map_err(|_| KeyError::Server(String::new()))?;
    let (salt, nonce) = (random::<SALT_LEN>()?, random::<NONCE_LEN>()?);
    let mut out = Vec::with_capacity(FIXED_LEN + server.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    for n in [settings.memory_kib, settings.rounds, settings.lanes] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&key.id().0);
    out.extend_from_slice(&server_len.to_be_bytes());
    out.extend_from_slice(server.as_bytes());
    let mut seed = key.seed().clone();
    let tag = cipher(&password, &salt, settings)?
        .seal_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), Aad::from(&out), &mut seed[..])
        .map_err(|_| KeyError::Io(text!("the encryption failed")))?;
    out.extend_from_slice(&seed[..]);
    out.extend_from_slice(tag.as_ref());
    Ok(out)
}

/// AES-256-GCM under Argon2id(normalised password, salt).
fn cipher(password: &str, salt: &[u8; SALT_LEN], s: &Settings) -> Result<LessSafeKey, KeyError> {
    let params = Params::new(s.memory_kib, s.rounds, s.lanes, Some(32)).map_err(|_| KeyError::Locked)?;
    let blocks = params.block_count();
    // Asked for, not demanded: too little memory is an error, not the end of
    // the program. Wiped when it is given back.
    let mut memory: Zeroizing<Vec<Block>> = Zeroizing::new(Vec::new());
    memory.try_reserve_exact(blocks).map_err(|_| KeyError::Memory)?;
    memory.resize(blocks, Block::default());
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(password.as_bytes(), salt, &mut key[..], &mut memory[..])
        .map_err(|_| KeyError::Locked)?;
    UnboundKey::new(&AES_256_GCM, &key[..]).map(LessSafeKey::new).map_err(|_| KeyError::Locked)
}

fn random<const N: usize>() -> Result<[u8; N], KeyError> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| KeyError::Io(Text::verbatim(e.to_string())))?;
    Ok(b)
}

/// Locks `key` into a new file. A file that is there already stays as it is.
pub fn create(path: &Path, key: &FactorKey, server: &str, password: &str) -> Result<(), KeyError> {
    // Asked early, so that nobody waits for the password function in vain;
    // `store` makes sure.
    if path.symlink_metadata().is_ok() {
        return Err(KeyError::Exists);
    }
    if folder_of(path).symlink_metadata().is_ok() {
        private_folder(folder_of(path))?;
    }
    store(path, &lock(key, server, password, &WRITTEN)?, false)
}

/// Locks the same key with another password, a new salt and today's settings.
/// Until the new file is complete on the disk the old one stays. Copies of the
/// old file still open with the old password.
pub fn change_password(path: &Path, old: &str, new: &str) -> Result<(), KeyError> {
    let locked = LockedKey::read(path)?;
    let key = locked.unlock(old)?;
    let bytes = lock(&key, &locked.server, new, &WRITTEN)?;
    store(path, &bytes, true)
}

/// Writes a file for the owner alone beside `path`, forces it to the disk and
/// gives it the name `path` in one step.
fn store(path: &Path, bytes: &[u8], replace: bool) -> Result<(), KeyError> {
    let dir = folder_of(path);
    let mut folders = std::fs::DirBuilder::new();
    folders.recursive(true);
    #[cfg(unix)]
    {
        // Those that are there already stay as they are, and are looked at below.
        use std::os::unix::fs::DirBuilderExt as _;
        folders.mode(0o700);
    }
    folders.create(dir).map_err(io)?;
    private_folder(dir)?;
    let name = path.file_name().ok_or_else(|| KeyError::Io(text!("not a plain file")))?;
    let mut tmp = std::ffi::OsString::from(".");
    tmp.push(name);
    tmp.push(format!(".{:016x}.tmp", u64::from_be_bytes(random()?)));
    let tmp = dir.join(tmp);
    write_new(&tmp, bytes)?;
    let written = {
        if replace {
            std::fs::rename(&tmp, path).map_err(io)
        } else {
            // A rename would replace a file that appeared meanwhile; a link does not.
            match std::fs::hard_link(&tmp, path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(KeyError::Exists),
                // A file system without hard links (link(2): EPERM). Written in
                // place: a power cut may leave a part of a new key, but nothing
                // that was there is ever replaced.
                Err(_) => write_new(path, bytes),
            }
        }
    };
    // Gone after a rename; a second name after a link; useless after a failure.
    let _ = std::fs::remove_file(&tmp);
    written?;
    // The new name survives a power cut only once the folder is written too.
    #[cfg(unix)]
    std::fs::File::open(dir).and_then(|d| d.sync_all()).map_err(io)?;
    Ok(())
}

/// Writes a file that must not be there yet, for the owner alone, and forces it
/// to the disk. After a failure nothing of it stays.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), KeyError> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => KeyError::Exists,
        _ => io(e),
    })?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|e| {
        let _ = std::fs::remove_file(path);
        io(e)
    })
}

#[cfg(test)]
#[path = "key_tests.rs"]
mod tests;
