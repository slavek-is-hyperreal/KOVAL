//! The two post-quantum signature algorithms and their keys.
//!
//! Koval signs with **both** ML-DSA-87 (FIPS 204, lattice) and
//! SLH-DSA-SHA2-256s (FIPS 205, hash-based); a verifier requires both. No
//! elliptic-curve or other classical signature is ever produced.
//!
//! Secret keys have no `Debug`, `Display` or `Serialize` implementation, so
//! they cannot reach a log by accident; their bytes are wiped on drop.

use fips204::ml_dsa_87;
use fips204::traits::{KeyGen as _, SerDes as _, Signer as _, Verifier as _};
use fips205::slh_dsa_sha2_256s;
use fips205::traits::{SerDes as SlhSerDes, Signer as SlhSigner, Verifier as SlhVerifier};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// FIPS 204/205 context string of every Koval signature (domain separation
/// from any other use of the same keys). The DSSE payload type separates
/// statements from log checkpoints.
pub const CONTEXT: &[u8] = b"koval-dsse-v1";

/// Signature algorithm, with its stable identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Algorithm {
    #[serde(rename = "ML-DSA-87")]
    MlDsa87,
    #[serde(rename = "SLH-DSA-SHA2-256s")]
    SlhDsaSha2_256s,
}

impl Algorithm {
    /// Every algorithm this build of Koval implements.
    pub const ALL: [Algorithm; 2] = [Algorithm::MlDsa87, Algorithm::SlhDsaSha2_256s];

    /// The identifier written into envelopes and key lists.
    pub fn id(self) -> &'static str {
        match self {
            Algorithm::MlDsa87 => "ML-DSA-87",
            Algorithm::SlhDsaSha2_256s => "SLH-DSA-SHA2-256s",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Short lower-case name used in key ids and file names.
    pub fn short(self) -> &'static str {
        match self {
            Algorithm::MlDsa87 => "ml-dsa-87",
            Algorithm::SlhDsaSha2_256s => "slh-dsa-sha2-256s",
        }
    }

    pub fn public_key_len(self) -> usize {
        match self {
            Algorithm::MlDsa87 => ml_dsa_87::PK_LEN,
            Algorithm::SlhDsaSha2_256s => slh_dsa_sha2_256s::PK_LEN,
        }
    }

    pub fn signature_len(self) -> usize {
        match self {
            Algorithm::MlDsa87 => ml_dsa_87::SIG_LEN,
            Algorithm::SlhDsaSha2_256s => slh_dsa_sha2_256s::SIG_LEN,
        }
    }

    /// Length of the stored secret: the 32-byte seed for ML-DSA (FIPS 204
    /// allows keeping the seed instead of the expanded key), the full
    /// secret key (SK.seed, SK.prf, PK.seed, PK.root) for SLH-DSA.
    pub fn secret_len(self) -> usize {
        match self {
            Algorithm::MlDsa87 => 32,
            Algorithm::SlhDsaSha2_256s => slh_dsa_sha2_256s::SK_LEN,
        }
    }
}

impl std::fmt::Display for Algorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id())
    }
}

/// Key id: `koval:<alg>:sha384:<hex SHA-384 of the public key>`. The hash
/// algorithm is named, so it can change without ambiguity.
pub fn key_id(alg: Algorithm, public_key: &[u8]) -> String {
    format!("koval:{}:sha384:{}", alg.short(), crate::hex(&crate::digest::sha384(public_key)))
}

/// A public key as published at `GET /keys` and pinned by verifiers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicKey {
    pub keyid: String,
    /// Algorithm id, kept as text so that a key of a later algorithm does not
    /// make the list unreadable (see [`PublicKey::algorithm`]).
    #[serde(default)]
    pub alg: String,
    /// Standard base64 of the encoded public key (FIPS 204 / 205 format).
    #[serde(default)]
    pub public_key: String,
    /// `active` (signs new statements), `retired` (signs nothing new, its
    /// signatures stay valid) or `revoked` (its signatures are refused); see
    /// [`KeyState`].
    #[serde(default = "active")]
    pub status: String,
    /// RFC 3339 time of creation, informational.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
}

fn active() -> String {
    "active".to_string()
}

/// What a verifier does with a key, by the `status` of its entry. Ordered:
/// when several entries name one key id, the greatest wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    Active,
    Retired,
    /// A status this version does not know: refused, as it may forbid the key.
    Unknown,
    Revoked,
}

impl KeyState {
    pub fn of(status: &str) -> Self {
        match status {
            "active" => KeyState::Active,
            "retired" => KeyState::Retired,
            "revoked" => KeyState::Revoked,
            _ => KeyState::Unknown,
        }
    }
}

impl PublicKey {
    /// The algorithm, when this version implements it.
    pub fn algorithm(&self) -> Option<Algorithm> {
        Algorithm::from_id(&self.alg)
    }

    pub fn state(&self) -> KeyState {
        KeyState::of(&self.status)
    }

    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        use base64::Engine as _;
        let alg = self.algorithm().ok_or_else(|| format!("unknown algorithm {:?}", self.alg))?;
        let b = crate::b64().decode(&self.public_key).map_err(|e| format!("key {}: bad base64: {e}", self.keyid))?;
        if b.len() != alg.public_key_len() {
            return Err(format!("key {}: {alg} public key must be {} bytes, got {}", self.keyid, alg.public_key_len(), b.len()));
        }
        Ok(b)
    }

    /// Whether `keyid` is the id this key's bytes produce (so a key list
    /// cannot carry a key under someone else's id).
    pub fn id_matches(&self) -> bool {
        self.algorithm().zip(self.bytes().ok()).is_some_and(|(a, b)| key_id(a, &b) == self.keyid)
    }
}

/// `GET /keys` document and the pinned-keys file of `koval verify`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyList {
    pub keys: Vec<PublicKey>,
}

impl KeyList {
    /// The state of a key id: the most restrictive of all entries that name
    /// it, whatever else they hold. `None`: no entry names it.
    pub fn state(&self, keyid: &str) -> Option<KeyState> {
        self.keys.iter().filter(|k| k.keyid == keyid).map(PublicKey::state).max()
    }

    /// Takes over from `other` the statuses that forbid a key of this list:
    /// `revoked`, and one this version does not know. It only takes trust
    /// away: no key is added and no status is lifted, so `other` does not need
    /// to be trusted.
    pub fn take_revocations(&mut self, other: &KeyList) {
        for k in &mut self.keys {
            let theirs = other.keys.iter().filter(|o| o.keyid == k.keyid).max_by_key(|o| o.state());
            if let Some(o) = theirs.filter(|o| o.state() >= KeyState::Unknown && o.state() > k.state()) {
                k.status = o.status.clone();
            }
        }
    }
}

/// Something that signs with one algorithm under one key id. Both slots of
/// Koval's composite signature use this interface, so a key held elsewhere
/// (an HSM, a FIPS 140-3 module) can replace the software key.
pub trait Signer {
    fn alg(&self) -> Algorithm;
    fn keyid(&self) -> &str;
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String>;
}

enum Inner {
    MlDsa87(Box<ml_dsa_87::PrivateKey>),
    Slh(Box<slh_dsa_sha2_256s::PrivateKey>),
}

/// A software secret key. No `Debug`: the value never appears in output.
pub struct SecretKey {
    inner: Inner,
    public: Vec<u8>,
    keyid: String,
    secret: Zeroizing<Vec<u8>>,
}

impl SecretKey {
    /// A new random key from the operating system's generator.
    pub fn generate(alg: Algorithm) -> Result<Self, String> {
        let mut secret = Zeroizing::new(vec![0u8; alg.secret_len()]);
        match alg {
            Algorithm::MlDsa87 => getrandom::getrandom(&mut secret).map_err(|e| format!("random generator failed: {e}"))?,
            Algorithm::SlhDsaSha2_256s => {
                let (_pk, sk) = slh_dsa_sha2_256s::try_keygen().map_err(|e| format!("SLH-DSA key generation failed: {e}"))?;
                let bytes = Zeroizing::new(sk.into_bytes());
                secret.copy_from_slice(&bytes[..]);
            }
        }
        Self::from_secret(alg, &secret)
    }

    /// Rebuilds a key from its stored secret (see [`Algorithm::secret_len`]).
    pub fn from_secret(alg: Algorithm, secret: &[u8]) -> Result<Self, String> {
        if secret.len() != alg.secret_len() {
            return Err(format!("{alg} secret must be {} bytes, got {}", alg.secret_len(), secret.len()));
        }
        let (inner, public) = match alg {
            Algorithm::MlDsa87 => {
                let mut seed = Zeroizing::new([0u8; 32]);
                seed.copy_from_slice(secret);
                let (pk, sk) = ml_dsa_87::KG::keygen_from_seed(&seed);
                (Inner::MlDsa87(Box::new(sk)), pk.into_bytes().to_vec())
            }
            Algorithm::SlhDsaSha2_256s => {
                let mut arr = Zeroizing::new([0u8; slh_dsa_sha2_256s::SK_LEN]);
                arr.copy_from_slice(secret);
                let sk = <slh_dsa_sha2_256s::PrivateKey as SlhSerDes>::try_from_bytes(*arr).map_err(|e| format!("bad SLH-DSA secret key: {e}"))?;
                let pk = SlhSigner::get_public_key(&sk);
                (Inner::Slh(Box::new(sk)), SlhSerDes::into_bytes(pk).to_vec())
            }
        };
        let keyid = key_id(alg, &public);
        Ok(SecretKey { inner, public, keyid, secret: Zeroizing::new(secret.to_vec()) })
    }

    /// The stored form of the secret. Callers write it only to a file with
    /// owner-only permissions.
    pub fn secret_bytes(&self) -> &[u8] {
        &self.secret
    }

    pub fn public_key_bytes(&self) -> &[u8] {
        &self.public
    }

    /// The public half, ready for a key list.
    pub fn public_key(&self, status: &str, created: Option<String>) -> PublicKey {
        use base64::Engine as _;
        PublicKey { keyid: self.keyid.clone(), alg: self.alg().id().to_string(), public_key: crate::b64().encode(&self.public), status: status.to_string(), created }
    }
}

impl Signer for SecretKey {
    fn alg(&self) -> Algorithm {
        match self.inner {
            Inner::MlDsa87(_) => Algorithm::MlDsa87,
            Inner::Slh(_) => Algorithm::SlhDsaSha2_256s,
        }
    }

    fn keyid(&self) -> &str {
        &self.keyid
    }

    /// Hedged (randomised) signing, pure mode (no pre-hash), with [`CONTEXT`].
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        match &self.inner {
            Inner::MlDsa87(sk) => sk.try_sign(message, CONTEXT).map(|s| s.to_vec()).map_err(|e| format!("ML-DSA-87 signing failed: {e}")),
            Inner::Slh(sk) => SlhSigner::try_sign(sk.as_ref(), message, CONTEXT, true)
                .map(|s| s.to_vec())
                .map_err(|e| format!("SLH-DSA signing failed: {e}")),
        }
    }
}

/// Verifies `signature` over `message` with [`CONTEXT`]. Wrong lengths and
/// malformed keys are a failed verification, never a panic.
pub fn verify(alg: Algorithm, public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    match alg {
        Algorithm::MlDsa87 => {
            let (Ok(pk), Ok(sig)) = (<[u8; ml_dsa_87::PK_LEN]>::try_from(public_key), <[u8; ml_dsa_87::SIG_LEN]>::try_from(signature)) else {
                return false;
            };
            match ml_dsa_87::PublicKey::try_from_bytes(pk) {
                Ok(pk) => pk.verify(message, &sig, CONTEXT),
                Err(_) => false,
            }
        }
        Algorithm::SlhDsaSha2_256s => {
            let (Ok(pk), Ok(sig)) = (
                <[u8; slh_dsa_sha2_256s::PK_LEN]>::try_from(public_key),
                <[u8; slh_dsa_sha2_256s::SIG_LEN]>::try_from(signature),
            ) else {
                return false;
            };
            match <slh_dsa_sha2_256s::PublicKey as SlhSerDes>::try_from_bytes(pk) {
                Ok(pk) => SlhVerifier::verify(&pk, message, &sig, CONTEXT),
                Err(_) => false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for a in Algorithm::ALL {
            assert_eq!(Algorithm::from_id(a.id()), Some(a));
            assert_eq!(serde_json::to_value(a).unwrap(), serde_json::json!(a.id()));
        }
        assert_eq!(Algorithm::from_id("Ed25519"), None);
    }

    #[test]
    fn ml_dsa_sign_verify_and_reload() {
        let k = SecretKey::generate(Algorithm::MlDsa87).unwrap();
        let sig = k.sign(b"m").unwrap();
        assert_eq!(sig.len(), Algorithm::MlDsa87.signature_len());
        assert!(verify(Algorithm::MlDsa87, k.public_key_bytes(), b"m", &sig));
        assert!(!verify(Algorithm::MlDsa87, k.public_key_bytes(), b"n", &sig));
        let again = SecretKey::from_secret(Algorithm::MlDsa87, k.secret_bytes()).unwrap();
        assert_eq!(again.keyid(), k.keyid());
        assert!(k.public_key("active", None).id_matches());
        // Wrong lengths are a failure, not a panic.
        assert!(!verify(Algorithm::MlDsa87, &[0u8; 3], b"m", &sig));
        assert!(!verify(Algorithm::MlDsa87, k.public_key_bytes(), b"m", &sig[1..]));
    }
}
