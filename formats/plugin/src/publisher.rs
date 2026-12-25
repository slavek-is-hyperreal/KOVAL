//! Publisher files: id, name, a counter and public keys, in the form of
//! KOVAL's key list. **A signature says who, never what is allowed.**
//!
//! A publisher file is added by an administrator who compared its key ids over
//! a second way; this crate cannot do that part. It refuses a renewal that the
//! old keys did not sign, and one that would lift a revocation.

use crate::{text, Error, Kind, Result, Text};
use koval_lang::text;
use koval_provenance::dsse::{pae, Envelope};
use koval_provenance::jcs;
use koval_provenance::keys::{self, Algorithm, KeyList, KeyState, PublicKey, Signer};
use serde::{Deserialize, Serialize};

/// Payload type of a signed renewal.
pub const RENEWAL_TYPE: &str = "application/vnd.koval.publisher.v1+json";
/// The largest publisher file, plain or signed.
pub const MAX_FILE: usize = 256 * 1024;
const MAX_KEYS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publisher {
    pub id: String,
    pub name: String,
    pub counter: u64,
    pub keys: Vec<PublicKey>,
}

/// What a package is checked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A new package, or one that waits for consent: only active keys.
    Import,
    /// A package that was authorized before: active or retired keys.
    Authorized,
}

fn bad(what: Text) -> Error {
    Error::new(Kind::Publisher, what)
}


impl Publisher {
    pub fn parse(bytes: &[u8]) -> Result<Publisher> {
        if bytes.len() > MAX_FILE {
            return Err(bad(text!("the publisher file is too large")));
        }
        let p: Publisher = serde_json::from_slice(bytes).map_err(|e| bad(text!("not a publisher file: {why}", why = text::clean_line(&e.to_string(), 200))))?;
        p.check()?;
        Ok(p)
    }

    /// The rules of a publisher file, also for one built in memory.
    pub fn check(&self) -> Result<()> {
        if !crate::manifest::is_id(&self.id) {
            return Err(bad(text!("the publisher id is not a plain name")));
        }
        if self.name.is_empty() || self.name.chars().count() > 100 || !text::is_line(&self.name) {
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
    /// signed by both algorithms with keys of `self` that are not revoked.
    /// After a theft the old keys prove nothing: compare the new key ids over
    /// a second way and add the file as a new one.
    pub fn renewal(&self, signed: &[u8]) -> Result<Publisher> {
        if signed.len() > MAX_FILE {
            return Err(bad(text!("the publisher file is too large")));
        }
        let e: Envelope = serde_json::from_slice(signed).map_err(|_| bad(text!("not a signed publisher file")))?;
        if e.payload_type != RENEWAL_TYPE || e.signatures.len() != 2 {
            return Err(bad(text!("not a signed publisher file")));
        }
        let payload = e.payload_bytes().map_err(|_| bad(text!("not a signed publisher file")))?;
        let message = pae(RENEWAL_TYPE, &payload);
        for alg in Algorithm::ALL {
            let ok = e.signatures.iter().find(|s| s.alg == alg.id()).is_some_and(|s| {
                let trusted = matches!(self.state(&s.keyid), Some(KeyState::Active | KeyState::Retired));
                let sig = decode(&s.sig, alg.signature_len());
                trusted && self.key(&s.keyid, alg).zip(sig).is_some_and(|(k, sig)| keys::verify(alg, &k, &message, &sig))
            });
            if !ok {
                return Err(Error::new(Kind::Signature, text!("the new publisher file is not signed with both old keys")));
            }
        }
        let new = Publisher::parse(&payload)?;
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
        Ok(new)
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

/// The publisher who holds both keys, with the public keys in the order of
/// `wanted`. The strictest status of an id, over all files, wins.
pub(crate) fn find<'a>(publishers: &'a [Publisher], wanted: &[(Algorithm, &str)], purpose: Purpose) -> Result<(&'a Publisher, Vec<Vec<u8>>)> {
    for (_, keyid) in wanted {
        match publishers.iter().filter_map(|p| p.state(keyid)).max() {
            None => return Err(bad(text!("signed with a key of no known publisher"))),
            Some(KeyState::Revoked | KeyState::Unknown) => return Err(bad(text!("signed with a revoked key"))),
            Some(KeyState::Retired) if purpose == Purpose::Import => return Err(bad(text!("signed with a retired key: no new packages are taken"))),
            Some(KeyState::Active | KeyState::Retired) => {}
        }
    }
    let holds = |p: &&Publisher| wanted.iter().all(|(alg, keyid)| p.key(keyid, *alg).is_some());
    let mut found = publishers.iter().filter(holds);
    let p = found.next().ok_or_else(|| bad(text!("the two keys do not belong to one publisher")))?;
    if found.any(|other| other.id != p.id) {
        return Err(bad(text!("two publishers claim the same keys")));
    }
    let keys = wanted.iter().filter_map(|(alg, keyid)| p.key(keyid, *alg)).collect();
    Ok((p, keys))
}
