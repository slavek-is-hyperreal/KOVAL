//! Proof by the key of an added computer: KOVAL's own factor.
//!
//! Two kinds, both ML-DSA-87 (FIPS 204, pure mode, hedged signing):
//!
//! - a **request proof** says "the holder of this key sends exactly this
//!   request to this server now". It is accepted once and for a short time.
//! - an **act proof** says what only a person says, after typing the password of
//!   the key ([`Act`]): "yes" to one dangerous act, "show me its text", or "open
//!   the administrator's part". The kind is signed, so none stands for another.
//!
//! The two use different FIPS 204 context strings. The context is part of what
//! is signed (FIPS 204, algorithms 2 and 3), so a signature of one kind never
//! verifies as the other, nor as a signature of a build statement
//! ([`crate::keys::CONTEXT`]).
//!
//! # Keys
//!
//! A [`FactorKey`] is the lasting key of a computer; it needs the password. For
//! work without the password [`FactorKey::open_part`] makes a second, fresh key,
//! has the lasting one sign its id and level, and drops the lasting one. What
//! stays is a [`RequestSigner`]. The server knows its key only together with the
//! opened part, for requests of that level, and forgets it when the part closes:
//! whoever steals it from memory can never confirm an act.
//!
//! # The bytes that are signed
//!
//! Every field is its length as 4 bytes, big-endian, and then its bytes. Number
//! and order are fixed, so two different inputs never give the same bytes.
//!
//! | Request, context `koval-proof-request-v1` | Act, context `koval-proof-act-v1` |
//! |---|---|
//! | key id: SHA-384 of the public key, 48 bytes | key id, 48 bytes |
//! | level: `full` or `read` | kind: `approve`, `show`, `refuse`, `disown`, `open` or `enrol` |
//! | method, as sent | SHA-384 of the fields of the act, 48 bytes |
//! | path with query, as sent | time |
//! | SHA-384 of the body (of nothing, when there is none) | one-time value |
//! | time: seconds since 1970, 8 bytes, big-endian | address of the server |
//! | one-time value, 24 random bytes | |
//! | SHA-384 of the bearer token | |
//! | name of the server: the address its administrator set, `#`, its identity | |
//!
//! The fields of an act, each with its length as above, in this order:
//!
//! - `approve`: wish, issuer, subject, SHA-384 of the snapshot, English text,
//!   Polish text. `koval` takes the texts it has shown, so a false server cannot
//!   have a signature for an act by showing another one.
//! - `show`, `refuse`, `disown`: wish, issuer, subject.
//! - `open`: issuer, subject, level, id of the new key.
//! - `enrol`: issuer, subject, name of the computer. Signed by the new key itself.
//!
//! # The text that is sent
//!
//! ```text
//! koval1-request.<key id>.<level>.<time>.<one-time value>.<signature>
//! koval1-act.<key id>.<time>.<one-time value>.<signature>
//! ```
//!
//! Binary fields are base64url without padding (RFC 4648, section 5), the time
//! is decimal. A request proof is about 6.3 kB. There is one way to write each
//! proof; every other spelling is refused. What the text leaves out (method,
//! path, digests, address) the server takes from the request itself and from
//! its own settings, never from the sender.

use crate::digest::sha384;
use crate::keys::Algorithm;
use base64::Engine as _;
use fips204::ml_dsa_87;
use fips204::traits::{KeyGen as _, SerDes as _, Signer as _, Verifier as _};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// FIPS 204 context of a request proof.
pub const REQUEST_CONTEXT: &[u8] = b"koval-proof-request-v1";
/// FIPS 204 context of an act proof.
pub const ACT_CONTEXT: &[u8] = b"koval-proof-act-v1";
/// The HTTP header that carries a request proof. A request with two of them is
/// to be refused.
pub const HEADER: &str = "koval-proof";

/// A proof this many seconds old is still accepted, an older one is not.
pub const MAX_AGE_S: i64 = 60;
/// So far may the sender's clock be ahead of the server's.
pub const MAX_AHEAD_S: i64 = 10;

/// Longest text that is read at all.
pub const MAX_TEXT: usize = 6400;
/// Longest address of a server.
pub const MAX_SERVER: usize = 512;
/// Longest path with query.
pub const MAX_PATH: usize = 8192;
/// Longest text of an act in one language.
pub const MAX_SHOWN: usize = 4 << 20;
/// Length of the stored secret, the seed of FIPS 204, algorithm 6.
pub const SEED_LEN: usize = 32;
/// Length of an encoded public key.
pub const PUBLIC_KEY_LEN: usize = ml_dsa_87::PK_LEN;

const REQUEST_TAG: &str = "koval1-request";
const ACT_TAG: &str = "koval1-act";
const NONCE_LEN: usize = 24;
const URL64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

type Nonce = [u8; NONCE_LEN];
type Signature = [u8; ml_dsa_87::SIG_LEN];

/// SHA-384 of a public key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId(pub [u8; 48]);

impl KeyId {
    pub fn of(public_key: &[u8]) -> Self {
        KeyId(sha384(public_key))
    }
}

/// The form of [`crate::keys::key_id`].
impl std::fmt::Display for KeyId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "koval:{}:sha384:{}", Algorithm::MlDsa87.short(), crate::hex(&self.0))
    }
}

/// What the key may be used for until it is locked again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Everything its person may do without confirming an act.
    Full,
    /// Lists and states; no contents of others, no change.
    ReadOnly,
}

impl Level {
    fn id(self) -> &'static str {
        match self {
            Level::Full => "full",
            Level::ReadOnly => "read",
        }
    }
}

/// The request a proof is about. The server fills it from what arrived, before
/// any router or proxy rule of its own changes the path.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Path with query, byte for byte as in the request line.
    pub path: &'a str,
    /// SHA-384 of the body, also of an empty one.
    pub body: [u8; 48],
    /// SHA-384 of the bearer token.
    pub token: [u8; 48],
    /// The server's address as its administrator set it, never the `Host` line.
    pub server: &'a str,
}

impl Request<'_> {
    fn is_sound(&self) -> bool {
        (1..=16).contains(&self.method.len())
            && self.method.bytes().all(|b| b.is_ascii_uppercase())
            && self.path.starts_with('/')
            && self.path.len() <= MAX_PATH
            && self.path.bytes().all(|b| b.is_ascii_graphic() && b != b'#')
            && server_name_is_sound(self.server)
    }

    fn message(&self, key: &KeyId, level: Level, time: i64, nonce: &Nonce) -> Vec<u8> {
        fields(&[
            &key.0,
            level.id().as_bytes(),
            self.method.as_bytes(),
            self.path.as_bytes(),
            &self.body,
            &time.to_be_bytes(),
            nonce,
            &self.token,
            self.server.as_bytes(),
        ])
    }
}

/// Whether `server` can be the address of a server in a proof. It is compared
/// byte for byte, so there is one spelling: `https://host` or `https://host:port`
/// in lower case, without the usual port and without anything behind; `http`
/// only for this computer itself. A name with other letters is written `xn--`.
pub fn server_is_sound(server: &str) -> bool {
    let (rest, usual, secure) = match (server.strip_prefix("https://"), server.strip_prefix("http://")) {
        (Some(r), _) => (r, 443, true),
        (_, Some(r)) => (r, 80, false),
        _ => return false,
    };
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) if !p.ends_with(']') => (h, Some(p)),
        _ => (rest, None),
    };
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n != 0 && n != usual && n.to_string() == p));
    let host_ok = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        // The way the standard library writes an address is the one spelling.
        Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok_and(|a| a.to_string() == v6),
        None => host.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')),
    };
    server.len() <= MAX_SERVER && port_ok && host_ok && (secure || matches!(host, "localhost" | "127.0.0.1" | "[::1]"))
}

/// The name of a server in a proof: its address, `#`, and its identity. Many
/// servers are reached at the same loopback address, through a tunnel; the
/// identity is random and tells them apart.
pub fn server_name(address: &str, identity: &str) -> String {
    format!("{address}#{identity}")
}

/// Address and identity of a [`server_name`].
pub fn server_parts(name: &str) -> (&str, Option<&str>) {
    match name.split_once('#') {
        Some((address, identity)) => (address, Some(identity)),
        None => (name, None),
    }
}

/// `XXXX-XXXX-XXXX-XXXX`, 80 bits: capitals and digits without 0, 1, I and O.
pub fn identity_is_sound(identity: &str) -> bool {
    let symbol = |b: u8| (b.is_ascii_uppercase() || b.is_ascii_digit()) && !b"01IO".contains(&b);
    identity.len() == 19 && identity.bytes().enumerate().all(|(i, b)| if i % 5 == 4 { b == b'-' } else { symbol(b) })
}

/// An address alone is taken too: the version-1 test vectors have one.
pub fn server_name_is_sound(name: &str) -> bool {
    let (address, identity) = server_parts(name);
    name.len() <= MAX_SERVER && server_is_sound(address) && identity.is_none_or(identity_is_sound)
}

fn fields(all: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(all.iter().map(|f| f.len() + 4).sum());
    for f in all {
        // Every caller has checked its lengths; a longer one must not wrap round.
        let len = u32::try_from(f.len()).expect("a field of a proof is shorter than 4 GiB");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(f);
    }
    out
}

/// Who somebody is: the provider and its number for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Person<'a> {
    pub issuer: &'a str,
    pub subject: &'a str,
}

/// What a person confirms with the password of the key. The server fills it
/// from what it has stored, never from what the sender says about it.
#[derive(Debug, Clone, Copy)]
pub enum Act<'a> {
    /// "Yes" to a dangerous act, after its text was shown and the word typed.
    Approve {
        /// The number of the wish.
        wish: &'a str,
        person: Person<'a>,
        /// SHA-384 of the snapshot the texts were made from.
        snapshot: [u8; 48],
        /// The language in which the person read the text: `en` or `pl`.
        lang: &'a str,
        /// The whole text, as it was received and shown in that language.
        text: &'a str,
    },
    /// Shows the text of one wish; approves nothing.
    ShowText { wish: &'a str, person: Person<'a> },
    /// "No" to one wish.
    Refuse { wish: &'a str, person: Person<'a> },
    /// "I did not ask for this": ends what the program asked for, and stops it.
    Disown { wish: &'a str, person: Person<'a> },
    /// Opens the administrator's part for the key `session`.
    OpenPart { person: Person<'a>, level: Level, session: KeyId },
    /// Adds the computer that holds this key, under a name. It says that the
    /// sender has the key and means this server.
    Enrol { person: Person<'a>, name: &'a str },
}

impl Act<'_> {
    fn is_sound(&self) -> bool {
        let short = |s: &str| (1..=MAX_SERVER).contains(&s.len());
        let who = |p: &Person| short(p.issuer) && short(p.subject);
        match self {
            Act::Approve { wish, person, lang, text, .. } => short(wish) && who(person) && short(lang) && (1..=MAX_SHOWN).contains(&text.len()),
            Act::ShowText { wish, person } | Act::Refuse { wish, person } | Act::Disown { wish, person } => short(wish) && who(person),
            Act::OpenPart { person, .. } => who(person),
            Act::Enrol { person, name } => who(person) && short(name),
        }
    }

    fn message(&self, key: &KeyId, time: i64, nonce: &Nonce, server: &str) -> Vec<u8> {
        let (kind, all) = match self {
            Act::Approve { wish, person, snapshot, lang, text } => {
                ("approve", fields(&[wish.as_bytes(), person.issuer.as_bytes(), person.subject.as_bytes(), snapshot, lang.as_bytes(), text.as_bytes()]))
            }
            Act::ShowText { wish, person } => ("show", fields(&[wish.as_bytes(), person.issuer.as_bytes(), person.subject.as_bytes()])),
            Act::Refuse { wish, person } => ("refuse", fields(&[wish.as_bytes(), person.issuer.as_bytes(), person.subject.as_bytes()])),
            Act::Disown { wish, person } => ("disown", fields(&[wish.as_bytes(), person.issuer.as_bytes(), person.subject.as_bytes()])),
            Act::OpenPart { person, level, session } => {
                ("open", fields(&[person.issuer.as_bytes(), person.subject.as_bytes(), level.id().as_bytes(), &session.0]))
            }
            Act::Enrol { person, name } => ("enrol", fields(&[person.issuer.as_bytes(), person.subject.as_bytes(), name.as_bytes()])),
        };
        fields(&[&key.0, kind.as_bytes(), &sha384(&all), &time.to_be_bytes(), nonce, server.as_bytes()])
    }
}

/// Why a proof is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Not a proof of the kind that is expected here, or about a request that
    /// no proof can be about.
    Malformed,
    /// Made with another key than the given one.
    OtherKey,
    /// Of another level than the one the part was opened with.
    OtherLevel,
    /// Too old, or from the future. The sender's clock minus the server's, in
    /// seconds; not proven, only for a message.
    Clock { ahead: i64 },
    /// The signature is not of this key over this request or act.
    Signature,
    /// Accepted before.
    Used,
    /// The server has just started and cannot know whether the proof was used
    /// before that. A new proof in this many seconds will do.
    JustStarted { wait: i64 },
    /// The memory for one-time values is full; nothing is forgotten for it.
    Busy,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Malformed => f.write_str("the proof cannot be read"),
            Refusal::OtherKey => f.write_str("the proof was made with another key"),
            Refusal::OtherLevel => f.write_str("the proof is of another level than the opened part"),
            Refusal::Clock { ahead } if *ahead < 0 => write!(f, "the proof is {} s old by the server's clock", ahead.unsigned_abs()),
            Refusal::Clock { ahead } => write!(f, "the proof is {ahead} s ahead of the server's clock"),
            Refusal::Signature => f.write_str("the proof does not fit"),
            Refusal::Used => f.write_str("the proof was used before"),
            Refusal::JustStarted { wait } => write!(f, "the server has just started; try again in {wait} s"),
            Refusal::Busy => f.write_str("too many proofs at once; try again in a minute"),
        }
    }
}

impl std::error::Error for Refusal {}

/// The private key of an added computer (or of the panel). No `Debug`; the
/// seed and the expanded key are wiped when it is dropped.
pub struct FactorKey {
    signing: Signing,
    public: Vec<u8>,
    seed: Zeroizing<[u8; SEED_LEN]>,
}

/// A fresh key for the time the administrator's part is open, for a helper
/// process. It signs requests of one level; the lasting key is not in it. No
/// `Debug`.
pub struct RequestSigner {
    signing: Signing,
    public: Vec<u8>,
    level: Level,
}

/// The expanded key; it wipes itself when it is dropped.
struct Signing {
    secret: Box<ml_dsa_87::PrivateKey>,
    id: KeyId,
}

impl FactorKey {
    /// A new random key from the operating system's generator.
    pub fn generate() -> Result<Self, String> {
        let mut seed = Zeroizing::new([0u8; SEED_LEN]);
        getrandom::getrandom(&mut seed[..]).map_err(|e| format!("random generator failed: {e}"))?;
        Ok(Self::from_seed(&seed))
    }

    /// The key that belongs to a stored seed.
    pub fn from_seed(seed: &[u8; SEED_LEN]) -> Self {
        let (public, secret) = ml_dsa_87::KG::keygen_from_seed(seed);
        let public = public.into_bytes().to_vec();
        let id = KeyId::of(&public);
        FactorKey { signing: Signing { secret: Box::new(secret), id }, public, seed: Zeroizing::new(*seed) }
    }

    /// The secret, for the locked file only.
    pub fn seed(&self) -> &Zeroizing<[u8; SEED_LEN]> {
        &self.seed
    }

    pub fn public_key(&self) -> &[u8] {
        &self.public
    }

    pub fn id(&self) -> KeyId {
        self.signing.id
    }

    /// The text of [`HEADER`] for one request, good for one use around `now`
    /// (seconds since 1970).
    pub fn sign_request(&self, request: &Request, level: Level, now: i64) -> Result<String, String> {
        self.signing.request(request, level, now)
    }

    /// Confirms an act, once. Only after a person has typed the password of the
    /// key; for [`Act::Approve`] also read the text and typed the word.
    pub fn sign_act(&self, act: &Act, server: &str, now: i64) -> Result<String, String> {
        if !act.is_sound() || !server_name_is_sound(server) || !time_is_sound(now) {
            return Err("no proof can be made for this act, server address or time".into());
        }
        let (key, nonce) = (self.id(), nonce()?);
        let sig = self.signing.raw(&act.message(&key, now, &nonce, server), ACT_CONTEXT)?;
        Ok(ActProof { key, time: now, nonce, sig }.text())
    }

    /// Makes a fresh key for requests of this level and the proof that opens
    /// the administrator's part for it ([`Act::OpenPart`]). The server gets the
    /// proof and [`RequestSigner::public_key`]. The lasting key ends here.
    pub fn open_part(self, person: Person, level: Level, server: &str, now: i64) -> Result<(RequestSigner, String), String> {
        let fresh = FactorKey::generate()?;
        let proof = self.sign_act(&Act::OpenPart { person, level, session: fresh.id() }, server, now)?;
        Ok((RequestSigner { signing: fresh.signing, public: fresh.public, level }, proof))
    }
}

impl RequestSigner {
    pub fn id(&self) -> KeyId {
        self.signing.id
    }

    pub fn public_key(&self) -> &[u8] {
        &self.public
    }

    pub fn level(&self) -> Level {
        self.level
    }

    /// Where the expanded secret key lies, and its length, for keeping it out of
    /// the swap. It stays there until the signer is dropped.
    pub fn secret_place(&self) -> (*const u8, usize) {
        (std::ptr::from_ref(&*self.signing.secret).cast(), std::mem::size_of::<ml_dsa_87::PrivateKey>())
    }

    /// See [`FactorKey::sign_request`]; always of the level given at the start.
    pub fn sign(&self, request: &Request, now: i64) -> Result<String, String> {
        self.signing.request(request, self.level, now)
    }
}

impl Signing {
    fn request(&self, request: &Request, level: Level, now: i64) -> Result<String, String> {
        if !request.is_sound() || !time_is_sound(now) {
            return Err("no proof can be made for this request".into());
        }
        let nonce = nonce()?;
        let sig = self.raw(&request.message(&self.id, level, now, &nonce), REQUEST_CONTEXT)?;
        Ok(RequestProof { key: self.id, level, time: now, nonce, sig }.text())
    }

    fn raw(&self, message: &[u8], context: &[u8]) -> Result<Box<Signature>, String> {
        self.secret.try_sign(message, context).map(Box::new).map_err(|e| format!("ML-DSA-87 signing failed: {e}"))
    }
}

fn nonce() -> Result<Nonce, String> {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce).map_err(|e| format!("random generator failed: {e}"))?;
    Ok(nonce)
}

fn signature_holds(public_key: &[u8], message: &[u8], sig: &Signature, context: &[u8]) -> bool {
    let Ok(pk) = <[u8; PUBLIC_KEY_LEN]>::try_from(public_key) else { return false };
    ml_dsa_87::PublicKey::try_from_bytes(pk).is_ok_and(|pk| pk.verify(message, sig, context))
}

fn time_is_sound(t: i64) -> bool {
    (0..1_000_000_000_000).contains(&t)
}

fn within_time(time: i64, now: i64) -> Result<(), Refusal> {
    let ahead = time.saturating_sub(now);
    if (-MAX_AGE_S..=MAX_AHEAD_S).contains(&ahead) {
        Ok(())
    } else {
        Err(Refusal::Clock { ahead })
    }
}

/// A request proof that was read, and **not checked**: all it is good for is
/// finding the public key and [`RequestProof::verify`]. No field but the key
/// id can be asked for.
pub struct RequestProof {
    key: KeyId,
    level: Level,
    time: i64,
    nonce: Nonce,
    sig: Box<Signature>,
}

impl RequestProof {
    pub fn read(text: &str) -> Result<Self, Refusal> {
        let [key, level, time, nonce, sig] = parts(text, REQUEST_TAG)?;
        let level = [Level::Full, Level::ReadOnly].into_iter().find(|l| l.id() == level).ok_or(Refusal::Malformed)?;
        Ok(RequestProof { key: KeyId(*binary(key)?), level, time: decimal(time)?, nonce: *binary(nonce)?, sig: binary(sig)? })
    }

    /// The key the sender claims to hold.
    pub fn key_id(&self) -> KeyId {
        self.key
    }

    /// Whether it is neither too old nor from the future. Not proven yet: for
    /// refusing before the body of the request is read.
    pub fn is_in_time(&self, now: i64) -> Result<(), Refusal> {
        within_time(self.time, now)
    }

    fn text(&self) -> String {
        let RequestProof { key, level, time, nonce, sig } = self;
        format!("{REQUEST_TAG}.{}.{}.{time}.{}.{}", URL64.encode(key.0), level.id(), URL64.encode(nonce), URL64.encode(&sig[..]))
    }

    /// Checks everything: key, level, time, signature over `request` as the
    /// server saw it, and that this proof was never accepted before. The
    /// one-time value is used up only by a proof that is right in all else.
    ///
    /// `public_key` and `level` are those the server stored when the part was
    /// opened ([`Act::OpenPart`]). The level in the proof gives nothing: whoever
    /// stole the key of a read-only part can write any level there.
    pub fn verify(&self, public_key: &[u8], level: Level, request: &Request, now: i64, used: &dyn OneTime) -> Result<KeyId, Refusal> {
        if !request.is_sound() {
            return Err(Refusal::Malformed);
        }
        if KeyId::of(public_key) != self.key {
            return Err(Refusal::OtherKey);
        }
        if self.level != level {
            return Err(Refusal::OtherLevel);
        }
        within_time(self.time, now)?;
        if !signature_holds(public_key, &request.message(&self.key, self.level, self.time, &self.nonce), &self.sig, REQUEST_CONTEXT) {
            return Err(Refusal::Signature);
        }
        used.take(&self.key, &self.nonce, self.time, now)?;
        Ok(self.key)
    }
}

/// An act proof that was read, and **not checked**.
pub struct ActProof {
    key: KeyId,
    time: i64,
    nonce: Nonce,
    sig: Box<Signature>,
}

impl ActProof {
    pub fn read(text: &str) -> Result<Self, Refusal> {
        let [key, time, nonce, sig] = parts(text, ACT_TAG)?;
        Ok(ActProof { key: KeyId(*binary(key)?), time: decimal(time)?, nonce: *binary(nonce)?, sig: binary(sig)? })
    }

    /// The key the sender claims to hold.
    pub fn key_id(&self) -> KeyId {
        self.key
    }

    fn text(&self) -> String {
        format!("{ACT_TAG}.{}.{}.{}.{}", URL64.encode(self.key.0), self.time, URL64.encode(self.nonce), URL64.encode(&self.sig[..]))
    }

    /// Checks everything: key, time, signature over just this act, and that the
    /// proof was never accepted before. `public_key` is that of a *factor* of
    /// the act's person, never the key of an opened part. A wish must be used
    /// up as well, in the transaction that does the act: two different proofs
    /// for one wish are both right here.
    pub fn verify(&self, public_key: &[u8], act: &Act, server: &str, now: i64, used: &dyn OneTime) -> Result<KeyId, Refusal> {
        if KeyId::of(public_key) != self.key {
            return Err(Refusal::OtherKey);
        }
        within_time(self.time, now)?;
        self.signed_at(public_key, act, server)?;
        used.take(&self.key, &self.nonce, self.time, now)?;
        Ok(self.key)
    }

    /// For looking at a stored proof later, as evidence: the time the signer
    /// wrote, when the signature holds. It says nothing about whether the
    /// proof was, or may be, accepted.
    pub fn signed_at(&self, public_key: &[u8], act: &Act, server: &str) -> Result<i64, Refusal> {
        if !act.is_sound() || !server_name_is_sound(server) {
            return Err(Refusal::Malformed);
        }
        if KeyId::of(public_key) != self.key {
            return Err(Refusal::OtherKey);
        }
        if signature_holds(public_key, &act.message(&self.key, self.time, &self.nonce, server), &self.sig, ACT_CONTEXT) {
            Ok(self.time)
        } else {
            Err(Refusal::Signature)
        }
    }
}

/// Exactly `N` fields after `tag`.
fn parts<'a, const N: usize>(text: &'a str, tag: &str) -> Result<[&'a str; N], Refusal> {
    if text.len() > MAX_TEXT {
        return Err(Refusal::Malformed);
    }
    let rest = text.strip_prefix(tag).and_then(|r| r.strip_prefix('.')).ok_or(Refusal::Malformed)?;
    let mut all = rest.split('.');
    let mut out = [""; N];
    for o in &mut out {
        *o = all.next().ok_or(Refusal::Malformed)?;
    }
    if all.next().is_some() {
        return Err(Refusal::Malformed);
    }
    Ok(out)
}

/// Exactly `N` bytes in their only spelling: this engine refuses padding,
/// other alphabets and unused bits that are not zero.
fn binary<const N: usize>(text: &str) -> Result<Box<[u8; N]>, Refusal> {
    if text.len() != (N * 4).div_ceil(3) {
        return Err(Refusal::Malformed);
    }
    URL64.decode(text).ok().and_then(|v| v.into_boxed_slice().try_into().ok()).ok_or(Refusal::Malformed)
}

fn decimal(text: &str) -> Result<i64, Refusal> {
    // The comparison refuses "+5", "-0" and "05", which `parse` lets through.
    text.parse().ok().filter(|t: &i64| time_is_sound(*t) && t.to_string() == text).ok_or(Refusal::Malformed)
}

/// Remembers which one-time values were used.
pub trait OneTime {
    /// Uses up the value of a proof whose signature and time were found right,
    /// in one step: of two calls with the same values at most one succeeds,
    /// also when both run at once. A value must be remembered until its proof
    /// is too old, that is until `time` + [`MAX_AGE_S`]; when that is not
    /// possible the proof is refused, never let through.
    fn take(&self, key: &KeyId, nonce: &[u8; 24], time: i64, now: i64) -> Result<(), Refusal>;
}

/// [`OneTime`] in memory, for one server process, of bounded size.
///
/// - Full means refused: nothing is thrown out before its time. One key cannot
///   take the room of all others.
/// - **A clock that is set back** makes old proofs look new again. Of the
///   values that were forgotten the times are kept, as a short list of spans,
///   and nothing from within a span is accepted. So a clock that ran far ahead
///   for a while and was put right locks nobody out.
/// - **After a restart** the memory is empty. Proofs that the process before
///   may have accepted are refused for [`GUARD`], measured by a clock nobody can
///   set. By then they are too old, also when checking took a while or the
///   server's clock was set back by some minutes. Who has a right clock waits
///   11 seconds.
pub struct Memory {
    inner: Mutex<Seen>,
    total: usize,
    per_key: usize,
    started: Instant,
    started_at: i64,
}

/// How long the time of the start counts. More than the 70 seconds a proof can
/// live, with room for the clock. Not endless: a server that started with a
/// clock far ahead would lock everybody out.
const GUARD: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Seen {
    /// Ordered by time, so that the oldest are found first.
    values: BTreeSet<(i64, KeyId, Nonce)>,
    of_key: HashMap<KeyId, usize>,
    /// Spans (first, last), in order, that hold the time of every proof whose
    /// value was forgotten.
    forgotten: Vec<(i64, i64)>,
}

/// Forgotten times closer than this become one span.
const SPAN_GAP_S: i64 = 60;
const MAX_SPANS: usize = 64;

impl Seen {
    fn forget(&mut self, time: i64) {
        let mut span = (time, time);
        self.forgotten.retain(|s| {
            let near = s.0.saturating_sub(SPAN_GAP_S) <= time && time <= s.1.saturating_add(SPAN_GAP_S);
            if near {
                span = (span.0.min(s.0), span.1.max(s.1));
            }
            !near
        });
        self.forgotten.push(span);
        self.forgotten.sort_unstable();
        if self.forgotten.len() > MAX_SPANS {
            // The two oldest become one: more is refused, never less.
            let first = self.forgotten.remove(0);
            self.forgotten[0].0 = first.0;
        }
    }

    fn was_forgotten(&self, time: i64) -> bool {
        self.forgotten.iter().any(|s| (s.0..=s.1).contains(&time))
    }
}

impl Memory {
    /// Room for 65,536 values, 8,192 of one key; `now` is the server's clock.
    pub fn new(now: i64) -> Self {
        Self::with_room(now, 65_536, 8_192)
    }

    /// An empty one of the same start, with room for the 8,192 values of one
    /// key: whoever fills theirs takes nothing from others.
    pub fn for_one(&self) -> Self {
        Memory { inner: Mutex::default(), total: self.per_key, per_key: self.per_key, started: self.started, started_at: self.started_at }
    }

    fn with_room(now: i64, total: usize, per_key: usize) -> Self {
        Memory { inner: Mutex::default(), total, per_key, started: Instant::now(), started_at: now }
    }

    /// `running`: how long this memory exists, by a clock nobody can set.
    fn take_at(&self, running: Duration, key: &KeyId, nonce: &Nonce, time: i64, now: i64) -> Result<(), Refusal> {
        // The process before this one accepted nothing dated later than this.
        let before = self.started_at.saturating_add(MAX_AHEAD_S);
        if time <= before && running < GUARD {
            // By the sender's clock, as the next proof will be dated by it.
            let rest = i64::try_from((GUARD - running).as_secs()).unwrap_or(0).saturating_add(1);
            return Err(Refusal::JustStarted { wait: before.saturating_sub(time).saturating_add(1).min(rest) });
        }
        // A panic elsewhere leaves the set usable: each step below is complete.
        let mut seen = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(old) = seen.values.first().copied().filter(|v| v.0.saturating_add(MAX_AGE_S) < now) {
            seen.values.remove(&old);
            seen.forget(old.0);
            if let Some(n) = seen.of_key.get_mut(&old.1) {
                *n -= 1;
                if *n == 0 {
                    seen.of_key.remove(&old.1);
                }
            }
        }
        let value = (time, *key, *nonce);
        if seen.values.contains(&value) || seen.was_forgotten(time) {
            return Err(Refusal::Used);
        }
        let of_key = seen.of_key.get(key).copied().unwrap_or(0);
        if seen.values.len() >= self.total || of_key >= self.per_key {
            return Err(Refusal::Busy);
        }
        seen.values.insert(value);
        seen.of_key.insert(*key, of_key + 1);
        Ok(())
    }
}

impl OneTime for Memory {
    fn take(&self, key: &KeyId, nonce: &[u8; 24], time: i64, now: i64) -> Result<(), Refusal> {
        self.take_at(self.started.elapsed(), key, nonce, time, now)
    }
}

#[cfg(test)]
#[path = "proof_tests.rs"]
mod tests;
