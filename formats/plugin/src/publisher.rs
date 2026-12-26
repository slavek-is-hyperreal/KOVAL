//! Publisher files: id, name, a counter and public keys, in the form of
//! KOVAL's key list. **A signature says who, never what is allowed.**
//!
//! A publisher file is added by an administrator who compared its key ids over
//! a second way; this crate cannot do that part. It refuses a renewal that the
//! active old keys did not sign, and one that would lift a revocation.
//!
//! A publisher file speaks only about its own keys. One key belongs to one
//! publisher, for good: [`Publishers`] refuses a file that brings a key of
//! another, also one that the other no longer lists. A key that leaves its
//! publisher's file is revoked, and no later file lifts a retirement or a
//! revocation. The set remembers this; keep it with [`Publishers::to_bytes`].

use crate::{text, Error, Kind, Result, Text};
use koval_lang::text;
use koval_provenance::dsse::{pae, Envelope};
use koval_provenance::jcs;
use koval_provenance::keys::{self, Algorithm, KeyList, KeyState, PublicKey, Signer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Payload type of a signed renewal.
pub const RENEWAL_TYPE: &str = "application/vnd.koval.publisher.v1+json";
/// The largest publisher file, plain or signed.
pub const MAX_FILE: usize = 256 * 1024;
const MAX_KEYS: usize = 32;

/// The content of a publisher file. Its fields can be changed, and nothing
/// trusts it: [`PublisherData::to_checked`] gives a [`Publisher`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PublisherData {
    pub id: String,
    pub name: String,
    pub counter: u64,
    pub keys: Vec<PublicKey>,
}

/// A publisher file that passed every rule. It comes only from
/// [`Publisher::parse`] and [`PublisherData::to_checked`], and reads like its
/// data; nothing can change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publisher {
    data: PublisherData,
}

impl std::ops::Deref for Publisher {
    type Target = PublisherData;

    fn deref(&self) -> &PublisherData {
        &self.data
    }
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


/// The most a signed renewal raises the counter, so that no renewal can put it
/// out of reach of [`Publishers::replace`].
const MAX_STEP: u64 = 1000;

impl Publisher {
    pub fn parse(bytes: &[u8]) -> Result<Publisher> {
        if bytes.len() > MAX_FILE {
            return Err(bad(text!("the publisher file is too large")));
        }
        let file = strict::<File>(bytes, |f| serde_json::to_value(f.data()).ok()).map_err(|e| bad(text!("not a publisher file: {why}", why = text::clean_line(&e, 200))))?;
        file.data().to_checked()
    }
}

impl File {
    fn data(&self) -> PublisherData {
        PublisherData { id: self.id.clone(), name: self.name.clone(), counter: self.counter, keys: self.keys.clone() }
    }
}

impl PublisherData {
    /// This data as a checked publisher file.
    pub fn to_checked(&self) -> Result<Publisher> {
        self.check()?;
        Ok(Publisher { data: self.clone() })
    }

    /// The rules of a publisher file.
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

    /// The signed form of `self`, for [`Publishers::renew`].
    pub fn sign_renewal(&self, signers: &[&dyn Signer]) -> Result<Vec<u8>> {
        self.check()?;
        let cannot = || Error::new(Kind::Signature, text!("signing failed"));
        let payload = jcs::to_canonical(self).map_err(|_| cannot())?;
        let e = Envelope::sign(RENEWAL_TYPE, &payload, signers).map_err(|_| cannot())?;
        serde_json::to_vec(&e).map_err(|_| cannot())
    }

    /// The bytes of the key `keyid`, if an entry holds them.
    fn key(&self, keyid: &str, alg: Algorithm) -> Option<Vec<u8>> {
        self.keys.iter().filter(|k| k.keyid == keyid && k.algorithm() == Some(alg) && k.id_matches()).find_map(|k| k.bytes().ok())
    }

}

impl Publisher {
    /// A renewal: an envelope with a publisher file of a higher counter,
    /// signed by both algorithms with active keys of `self`. Retired keys
    /// verify only what was signed before. Only [`Publishers::renew`] uses
    /// this, which also knows the keys of the others.
    pub(crate) fn renewal(&self, signed: &[u8]) -> Result<Publisher> {
        if signed.len() > MAX_FILE {
            return Err(bad(text!("the publisher file is too large")));
        }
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

    /// What a renewal keeps: the id, a counter a little higher, and the
    /// retirement or revocation of every key that it still lists.
    fn succeeded_by(&self, new: &PublisherData) -> Result<()> {
        if new.id != self.id || new.counter <= self.counter || new.counter - self.counter > MAX_STEP {
            return Err(bad(text!("a renewal keeps the id and raises the counter by 1 to {max}", max = MAX_STEP)));
        }
        for k in &self.keys {
            let old = self.state(&k.keyid);
            let kept = new.state(&k.keyid);
            // A listed key does not become better again. One that is left out
            // is revoked for good by the set, and cannot come back.
            if kept.is_some() && kept < old {
                return Err(bad(text!("a renewal cannot lift the revocation or retirement of a key")));
            }
        }
        Ok(())
    }
}

/// The highest counter of a file that no old key signed: room for renewals.
const MAX_FIRST: u64 = 1 << 52;

fn leaves_room(p: &PublisherData) -> Result<()> {
    if p.counter > MAX_FIRST {
        return Err(bad(text!("the counter of the publisher file is too large")));
    }
    Ok(())
}

/// Base64 of exactly `len` bytes; the length is checked before decoding.
pub(crate) fn decode(b64: &str, len: usize) -> Option<Vec<u8>> {
    use base64::Engine as _;
    if b64.len() != len.div_ceil(3) * 4 {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(b64).ok().filter(|v| v.len() == len)
}

/// The largest stored set.
pub const MAX_SET: usize = 16 << 20;
/// The most key ids a set remembers.
const MAX_REMEMBERED: usize = 1 << 16;

/// What the set knows about one key id of one publisher.
#[derive(Debug, Clone, Copy)]
struct Memory {
    /// The publisher had the key's bytes: the key is theirs for good.
    held: bool,
    /// The strictest state the key ever had.
    state: KeyState,
}

/// The publishers an administrator has added: each id once, each key with one
/// publisher, and what every key ever was.
#[derive(Debug, Clone, Default)]
pub struct Publishers {
    list: Vec<Publisher>,
    /// By key id, then publisher id. Never forgotten, also not by
    /// [`Publishers::remove`].
    keys: BTreeMap<String, BTreeMap<String, Memory>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredKey {
    keyid: String,
    publisher: String,
    held: bool,
    state: String,
}

#[derive(Serialize)]
struct StoredSet<'a> {
    publishers: Vec<&'a PublisherData>,
    keys: Vec<StoredKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadSet {
    publishers: Vec<File>,
    keys: Vec<StoredKey>,
}

fn state_name(s: KeyState) -> &'static str {
    match s {
        KeyState::Active => "active",
        KeyState::Retired => "retired",
        KeyState::Unknown => "unknown",
        KeyState::Revoked => "revoked",
    }
}

impl Publishers {
    pub fn new() -> Publishers {
        Publishers::default()
    }

    pub fn list(&self) -> &[Publisher] {
        &self.list
    }

    fn position(&self, id: &str) -> Result<usize> {
        self.list.iter().position(|p| p.id == id).ok_or_else(|| bad(text!("there is no such publisher")))
    }

    /// Whether the set lets `p` be the file of its publisher.
    fn admits(&self, p: &PublisherData) -> Result<()> {
        for k in &p.keys {
            let Some(owners) = self.keys.get(&k.keyid) else { continue };
            let own = owners.get(&p.id);
            // An entry without the bytes occupies nothing; who only ever
            // forbade an id may go on doing so.
            let others = owners.iter().any(|(id, m)| *id != p.id && m.held);
            if others && (!k.public_key.is_empty() || own.is_none()) {
                return Err(bad(text!("the file brings a key of another publisher")));
            }
            if own.is_some_and(|m| p.state(&k.keyid) < Some(m.state)) {
                return Err(bad(text!("the file lifts the revocation or retirement of a key")));
            }
        }
        Ok(())
    }

    fn remember(&mut self, p: &PublisherData) {
        for k in &p.keys {
            let state = p.state(&k.keyid).unwrap_or(KeyState::Unknown);
            let m = self.keys.entry(k.keyid.clone()).or_default().entry(p.id.clone()).or_insert(Memory { held: false, state });
            m.held |= !k.public_key.is_empty();
            m.state = m.state.max(state);
        }
    }

    /// The keys of the file at `at` that `new` leaves out are revoked for
    /// good.
    fn revoke_left_out(&mut self, at: usize, new: Option<&PublisherData>) {
        let old = &self.list[at];
        for k in &old.keys {
            if new.is_some_and(|n| n.state(&k.keyid).is_some()) {
                continue;
            }
            if let Some(m) = self.keys.get_mut(&k.keyid).and_then(|o| o.get_mut(&old.id)) {
                m.state = KeyState::Revoked;
            }
        }
    }

    fn put(&mut self, at: usize, new: Publisher) {
        self.revoke_left_out(at, Some(&new));
        self.remember(&new);
        self.list[at] = new;
    }

    /// Takes a new publisher. **Only after the administrator compared the key
    /// ids over a second way.**
    pub fn add(&mut self, p: Publisher) -> Result<()> {
        leaves_room(&p)?;
        self.insert(p)
    }

    fn insert(&mut self, p: Publisher) -> Result<()> {
        if self.list.iter().any(|o| o.id == p.id) {
            return Err(bad(text!("two publisher files have the same id")));
        }
        self.admits(&p)?;
        self.remember(&p);
        self.list.push(p);
        Ok(())
    }

    /// Replaces a publisher's file by one that no old key signed, after a
    /// theft. **Only after the administrator compared the new key ids over a
    /// second way**, as for [`Publishers::add`]. The file may leave out old
    /// keys: they are revoked. It cannot lift a retirement or revocation.
    pub fn replace(&mut self, new: Publisher) -> Result<()> {
        let at = self.position(&new.id)?;
        leaves_room(&new)?;
        if new.counter <= self.list[at].counter {
            return Err(bad(text!("the new file needs a higher counter")));
        }
        self.admits(&new)?;
        self.put(at, new);
        Ok(())
    }

    /// Replaces the file of `id` by its signed renewal. A key the renewal
    /// leaves out is revoked.
    pub fn renew(&mut self, id: &str, signed: &[u8]) -> Result<&Publisher> {
        let at = self.position(id)?;
        let new = self.list[at].renewal(signed)?;
        self.admits(&new)?;
        self.put(at, new);
        Ok(&self.list[at])
    }

    /// Takes a publisher away. Its keys are revoked and stay its own.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        let at = self.position(id)?;
        self.revoke_left_out(at, None);
        self.list.remove(at);
        Ok(())
    }

    /// The set with its memory, to store.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let keys = self.keys.iter().flat_map(|(keyid, owners)| {
            owners.iter().map(move |(publisher, m)| StoredKey { keyid: keyid.clone(), publisher: publisher.clone(), held: m.held, state: state_name(m.state).into() })
        });
        let set = StoredSet { publishers: self.list.iter().map(|p| &p.data).collect(), keys: keys.collect() };
        let bytes = serde_json::to_vec(&set).map_err(|_| bad(text!("not a stored set of publishers")))?;
        // Counted as `from_bytes` counts them: one for each holder of an id.
        if bytes.len() > MAX_SET || self.keys.values().map(BTreeMap::len).sum::<usize>() > MAX_REMEMBERED {
            return Err(bad(text!("the set of publishers is too large")));
        }
        Ok(bytes)
    }

    /// The set from [`Publishers::to_bytes`], with every rule checked again.
    pub fn from_bytes(bytes: &[u8]) -> Result<Publishers> {
        let broken = || bad(text!("not a stored set of publishers"));
        if bytes.len() > MAX_SET {
            return Err(bad(text!("the set of publishers is too large")));
        }
        let read: ReadSet = serde_json::from_slice(bytes).map_err(|_| broken())?;
        if read.keys.len() > MAX_REMEMBERED {
            return Err(bad(text!("the set of publishers is too large")));
        }
        let mut set = Publishers::new();
        let mut held = std::collections::BTreeSet::new();
        for k in read.keys {
            if k.held && !held.insert(k.keyid.clone()) {
                return Err(broken());
            }
            let state = KeyState::of(&k.state);
            if state_name(state) != k.state || set.keys.entry(k.keyid).or_default().insert(k.publisher, Memory { held: k.held, state }).is_some() {
                return Err(broken());
            }
        }
        for file in read.publishers {
            set.insert(file.data().to_checked()?)?;
        }
        // One form only: a field that was left out or not understood would
        // change what is stored next.
        let written = |b: &[u8]| serde_json::from_slice::<Value>(b).ok();
        if written(&set.to_bytes()?) != written(bytes) {
            return Err(broken());
        }
        Ok(set)
    }
}

/// The publisher whose file holds both keys and lets them sign for `purpose`,
/// and the public keys in the order of `wanted`.
pub(crate) fn find<'a>(publishers: &'a Publishers, wanted: &[(Algorithm, &str)], purpose: Purpose) -> Result<(&'a Publisher, Vec<Vec<u8>>)> {
    let list = publishers.list();
    // At most one: the set gives each key to one publisher.
    let Some(p) = list.iter().find(|p| wanted.iter().all(|(alg, keyid)| p.key(keyid, *alg).is_some())) else {
        let revoked = wanted.iter().any(|(_, keyid)| publishers.keys.get(*keyid).is_some_and(|o| o.values().any(|m| m.held && m.state >= KeyState::Unknown)));
        return Err(if revoked { bad(text!("signed with a revoked key")) } else { bad(text!("the two keys do not belong to a known publisher")) });
    };
    for (_, keyid) in wanted {
        match p.state(keyid) {
            None => return Err(bad(text!("signed with a key of no known publisher"))),
            Some(KeyState::Revoked | KeyState::Unknown) => return Err(bad(text!("signed with a revoked key"))),
            Some(KeyState::Retired) if purpose == Purpose::Import => return Err(bad(text!("signed with a retired key: no new packages are taken"))),
            Some(KeyState::Active | KeyState::Retired) => {}
        }
    }
    let keys = wanted.iter().filter_map(|(alg, keyid)| p.key(keyid, *alg)).collect();
    Ok((p, keys))
}
