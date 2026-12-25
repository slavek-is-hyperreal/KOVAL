//! Publisher files: id, name, a counter and public keys, in the form of
//! KOVAL's key list. **A signature says who, never what is allowed.**
//!
//! A publisher file is added by an administrator who compared its key ids over
//! a second way; this crate cannot do that part. It refuses a renewal that the
//! active old keys did not sign, and one that would lift a revocation.
//!
//! A publisher file speaks only about its own keys. One key belongs to one
//! publisher: [`Publishers`] refuses a file that brings a key of another, and
//! what a file says about a foreign key counts for nothing.

use crate::{text, Error, Kind, Result, Text};
use koval_lang::text;
use koval_provenance::dsse::{pae, Envelope};
use koval_provenance::jcs;
use koval_provenance::keys::{self, Algorithm, KeyList, KeyState, PublicKey, Signer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Payload type of a signed renewal.
pub const RENEWAL_TYPE: &str = "application/vnd.koval.publisher.v1+json";
/// The largest publisher file, plain or signed.
pub const MAX_FILE: usize = 256 * 1024;
const MAX_KEYS: usize = 32;

/// The content of a publisher file. Its fields can be changed, so every use
/// checks it again ([`Publisher::check`]); it is read only by
/// [`Publisher::parse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Publisher {
    pub id: String,
    pub name: String,
    pub counter: u64,
    pub keys: Vec<PublicKey>,
}

/// The form of a publisher file, before any rule.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    id: String,
    name: String,
    counter: u64,
    keys: Vec<PublicKey>,
}

/// What a package is checked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose<'a> {
    /// A new package, or one that waits for consent: only active keys.
    Import,
    /// The package that was authorized, named by its digest
    /// (`sha384:<hex>`, [`crate::manifest::Manifest::digest`]): active or
    /// retired keys.
    Authorized(&'a str),
}

/// Reads JSON in one form only: a name twice, an unknown, missing or
/// differently written field, or a list where an object stands is refused.
fn strict<T: serde::de::DeserializeOwned>(bytes: &[u8], written: impl FnOnce(&T) -> Option<Value>) -> std::result::Result<T, String> {
    // The derived reader refuses a name twice, which a `Value` would hide.
    let typed: T = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if written(&typed) != Some(value) {
        return Err("a field is missing or not in the expected form".to_string());
    }
    Ok(typed)
}

fn bad(what: Text) -> Error {
    Error::new(Kind::Publisher, what)
}


impl Publisher {
    pub fn parse(bytes: &[u8]) -> Result<Publisher> {
        if bytes.len() > MAX_FILE {
            return Err(bad(text!("the publisher file is too large")));
        }
        let of = |f: &File| Publisher { id: f.id.clone(), name: f.name.clone(), counter: f.counter, keys: f.keys.clone() };
        let file = strict::<File>(bytes, |f| serde_json::to_value(of(f)).ok()).map_err(|e| bad(text!("not a publisher file: {why}", why = text::clean_line(&e, 200))))?;
        let p = of(&file);
        p.check()?;
        Ok(p)
    }

    /// The rules of a publisher file, also for one built in memory.
    pub fn check(&self) -> Result<()> {
        if !crate::manifest::is_id(&self.id) {
            return Err(bad(text!("the publisher id is not a plain name")));
        }
        if self.name.trim().is_empty() || self.name.chars().count() > 100 || !text::is_plain_line(&self.name) {
            return Err(bad(text!("the publisher name is empty, too long or has forbidden characters")));
        }
        if self.counter > 1 << 53 {
            return Err(bad(text!("the counter of the publisher file is too large")));
        }
        if self.keys.is_empty() || self.keys.len() > MAX_KEYS {
            return Err(bad(text!("a publisher file holds 1 to {max} keys", max = MAX_KEYS)));
        }
        for k in &self.keys {
            // An entry that only forbids an id needs no key bytes.
            let forbids = k.state() >= KeyState::Unknown && k.public_key.is_empty();
            let id_ok = k.keyid.len() <= 200 && k.keyid.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b':' || b == b'-');
            let word = |s: &str| s.len() <= 32 && s.bytes().all(|b| b.is_ascii_graphic());
            if !word(&k.alg) || !word(&k.status) || !k.created.as_deref().is_none_or(crate::manifest::is_time) {
                return Err(bad(text!("alg and status of a key are plain words, and created is a time such as 2026-12-24T00:00:00Z")));
            }
            if !id_ok || !(forbids || k.id_matches()) {
                return Err(bad(text!("a key of the publisher file is not an ML-DSA-87 or SLH-DSA-SHA2-256s key under its own id")));
            }
        }
        Ok(())
    }

    fn state(&self, keyid: &str) -> Option<KeyState> {
        KeyList { keys: self.keys.clone() }.state(keyid)
    }

    /// The bytes of the key `keyid`, if an entry holds them.
    fn key(&self, keyid: &str, alg: Algorithm) -> Option<Vec<u8>> {
        self.keys.iter().filter(|k| k.keyid == keyid && k.algorithm() == Some(alg) && k.id_matches()).find_map(|k| k.bytes().ok())
    }

    /// A renewal: an envelope with a publisher file of a higher counter,
    /// signed by both algorithms with active keys of `self`. Retired keys
    /// verify only what was signed before. The caller keeps the result through
    /// [`Publishers::renew`], which also knows the keys of the others.
    /// After a theft the old keys prove nothing: see [`Publishers::replace`].
    pub fn renewal(&self, signed: &[u8]) -> Result<Publisher> {
        if signed.len() > MAX_FILE {
            return Err(bad(text!("the publisher file is too large")));
        }
        self.check()?;
        let e = strict::<Envelope>(signed, |e| serde_json::to_value(e).ok()).map_err(|_| bad(text!("not a signed publisher file")))?;
        if e.payload_type != RENEWAL_TYPE || e.signatures.len() != 2 {
            return Err(bad(text!("not a signed publisher file")));
        }
        let payload = e.payload_bytes().map_err(|_| bad(text!("not a signed publisher file")))?;
        let message = pae(RENEWAL_TYPE, &payload);
        for alg in Algorithm::ALL {
            let ok = e.signatures.iter().find(|s| s.alg == alg.id()).is_some_and(|s| {
                let trusted = self.state(&s.keyid) == Some(KeyState::Active);
                let sig = decode(&s.sig, alg.signature_len());
                trusted && self.key(&s.keyid, alg).zip(sig).is_some_and(|(k, sig)| keys::verify(alg, &k, &message, &sig))
            });
            if !ok {
                return Err(Error::new(Kind::Signature, text!("the new publisher file is not signed with both active old keys")));
            }
        }
        let new = Publisher::parse(&payload)?;
        self.succeeded_by(&new)?;
        Ok(new)
    }

    /// What every later file of a publisher keeps: the id, a higher counter,
    /// and every retirement and revocation.
    fn succeeded_by(&self, new: &Publisher) -> Result<()> {
        if new.id != self.id || new.counter <= self.counter {
            return Err(bad(text!("a renewal keeps the id and has a higher counter")));
        }
        for k in &self.keys {
            let old = self.state(&k.keyid);
            let kept = new.state(&k.keyid);
            // A forbidden key stays listed and forbidden; a retired one does
            // not become active again.
            if old > Some(KeyState::Active) && kept < old {
                return Err(bad(text!("a renewal cannot lift the revocation or retirement of a key")));
            }
        }
        Ok(())
    }

    /// The signed form of `self`, for [`Publisher::renewal`].
    pub fn sign_renewal(&self, signers: &[&dyn Signer]) -> Result<Vec<u8>> {
        self.check()?;
        let cannot = || Error::new(Kind::Signature, text!("signing failed"));
        let payload = jcs::to_canonical(self).map_err(|_| cannot())?;
        let e = Envelope::sign(RENEWAL_TYPE, &payload, signers).map_err(|_| cannot())?;
        serde_json::to_vec(&e).map_err(|_| cannot())
    }
}

/// Base64 of exactly `len` bytes; the length is checked before decoding.
pub(crate) fn decode(b64: &str, len: usize) -> Option<Vec<u8>> {
    use base64::Engine as _;
    if b64.len() != len.div_ceil(3) * 4 {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(b64).ok().filter(|v| v.len() == len)
}

/// The publishers an administrator has added: each id once, each key with one
/// publisher.
#[derive(Debug, Clone, Default)]
pub struct Publishers {
    list: Vec<Publisher>,
}

impl Publishers {
    pub fn new() -> Publishers {
        Publishers::default()
    }

    pub fn list(&self) -> &[Publisher] {
        &self.list
    }

    /// Whether `p` names a key that another id than its own holds.
    fn foreign_key(&self, p: &Publisher) -> bool {
        self.list.iter().filter(|o| o.id != p.id).any(|o| o.keys.iter().any(|k| p.keys.iter().any(|mine| mine.keyid == k.keyid)))
    }

    /// Takes a new publisher.
    pub fn add(&mut self, p: Publisher) -> Result<()> {
        p.check()?;
        if self.list.iter().any(|o| o.id == p.id) {
            return Err(bad(text!("two publisher files have the same id")));
        }
        if self.foreign_key(&p) {
            return Err(bad(text!("the file brings a key of another publisher")));
        }
        self.list.push(p);
        Ok(())
    }

    /// Replaces a publisher's file by one that no old key signed, after a
    /// theft. **Only after the administrator compared the new key ids over a
    /// second way**, as for [`Publishers::add`]. Revocations and retirements
    /// of the old file stay.
    pub fn replace(&mut self, new: Publisher) -> Result<()> {
        new.check()?;
        let at = self.list.iter().position(|p| p.id == new.id).ok_or_else(|| bad(text!("there is no such publisher")))?;
        self.list[at].succeeded_by(&new)?;
        if self.foreign_key(&new) {
            return Err(bad(text!("the file brings a key of another publisher")));
        }
        self.list[at] = new;
        Ok(())
    }

    /// Replaces the file of `id` by its signed renewal.
    pub fn renew(&mut self, id: &str, signed: &[u8]) -> Result<&Publisher> {
        let at = self.list.iter().position(|p| p.id == id).ok_or_else(|| bad(text!("there is no such publisher")))?;
        let new = self.list[at].renewal(signed)?;
        if self.foreign_key(&new) {
            return Err(bad(text!("the file brings a key of another publisher")));
        }
        self.list[at] = new;
        Ok(&self.list[at])
    }
}

/// Every file is in order and no id stands twice.
fn check_all(publishers: &[Publisher]) -> Result<()> {
    let mut ids = std::collections::HashSet::new();
    for p in publishers {
        p.check()?;
        if !ids.insert(p.id.as_str()) {
            return Err(bad(text!("two publisher files have the same id")));
        }
    }
    Ok(())
}

/// Whether the file of `p` itself lets these keys sign for `purpose`.
fn usable(p: &Publisher, wanted: &[(Algorithm, &str)], purpose: Purpose) -> Result<()> {
    for (_, keyid) in wanted {
        match p.state(keyid) {
            None => return Err(bad(text!("signed with a key of no known publisher"))),
            Some(KeyState::Revoked | KeyState::Unknown) => return Err(bad(text!("signed with a revoked key"))),
            Some(KeyState::Retired) if purpose == Purpose::Import => return Err(bad(text!("signed with a retired key: no new packages are taken"))),
            Some(KeyState::Active | KeyState::Retired) => {}
        }
    }
    Ok(())
}

/// The publishers whose own file holds both keys and lets them sign, and the
/// public keys in the order of `wanted`. A key id is the digest of the key, so
/// all holders have the same bytes. Which holder it is, the signed manifest
/// says.
pub(crate) fn find<'a>(publishers: &'a [Publisher], wanted: &[(Algorithm, &str)], purpose: Purpose) -> Result<(Vec<&'a Publisher>, Vec<Vec<u8>>)> {
    check_all(publishers)?;
    let mut found = Vec::new();
    let mut refusal = None;
    let mut known = false;
    for p in publishers {
        known |= wanted.iter().all(|(_, keyid)| p.state(keyid).is_some());
        if wanted.iter().all(|(alg, keyid)| p.key(keyid, *alg).is_some()) {
            match usable(p, wanted, purpose) {
                Ok(()) => found.push(p),
                Err(e) => refusal = Some(e),
            }
        }
    }
    let Some(first) = found.first() else {
        return Err(match refusal {
            Some(e) => e,
            None if known => bad(text!("signed with a revoked key")),
            None => bad(text!("the two keys do not belong to a known publisher")),
        });
    };
    let keys = wanted.iter().filter_map(|(alg, keyid)| first.key(keyid, *alg)).collect();
    Ok((found, keys))
}
