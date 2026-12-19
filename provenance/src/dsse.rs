//! DSSE envelope (Dead Simple Signing Envelope, as used by in-toto and
//! SLSA), with an explicit algorithm identifier on every signature.
//!
//! Signatures are computed over the pre-authentication encoding
//! `PAE(type, body) = "DSSEv1" SP LEN(type) SP type SP LEN(body) SP body`,
//! where LEN is the decimal byte length, so the payload type is signed too.

use crate::keys::{Algorithm, Signer};
use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// Payload type of an in-toto statement.
pub const STATEMENT_TYPE: &str = "application/vnd.in-toto+json";
/// Payload type of a signed log checkpoint.
pub const CHECKPOINT_TYPE: &str = "application/vnd.koval.log-checkpoint.v1+json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub keyid: String,
    /// Algorithm id (`ML-DSA-87`, `SLH-DSA-SHA2-256s`); kept as text so an
    /// unknown algorithm is reported, not a parse error.
    pub alg: String,
    /// Standard base64.
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub payload_type: String,
    /// Standard base64 of the payload bytes.
    pub payload: String,
    pub signatures: Vec<Signature>,
}

/// The DSSE v1 pre-authentication encoding.
pub fn pae(payload_type: &str, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(payload.len() + payload_type.len() + 32);
    m.extend_from_slice(b"DSSEv1 ");
    m.extend_from_slice(payload_type.len().to_string().as_bytes());
    m.push(b' ');
    m.extend_from_slice(payload_type.as_bytes());
    m.push(b' ');
    m.extend_from_slice(payload.len().to_string().as_bytes());
    m.push(b' ');
    m.extend_from_slice(payload);
    m
}

impl Envelope {
    /// Signs `payload` with every signer, in the order given.
    pub fn sign(payload_type: &str, payload: &[u8], signers: &[&dyn Signer]) -> Result<Self, String> {
        let msg = pae(payload_type, payload);
        let mut signatures = Vec::with_capacity(signers.len());
        for s in signers {
            let sig = s.sign(&msg)?;
            signatures.push(Signature { keyid: s.keyid().to_string(), alg: s.alg().id().to_string(), sig: crate::b64().encode(sig) });
        }
        Ok(Envelope { payload_type: payload_type.to_string(), payload: crate::b64().encode(payload), signatures })
    }

    pub fn payload_bytes(&self) -> Result<Vec<u8>, String> {
        crate::b64().decode(&self.payload).map_err(|e| format!("payload is not base64: {e}"))
    }

    /// The (alg, keyid) pairs of the signatures, for error messages.
    pub fn signers(&self) -> Vec<(String, String)> {
        self.signatures.iter().map(|s| (s.alg.clone(), s.keyid.clone())).collect()
    }

    /// The signatures with algorithm `alg`.
    pub fn by_alg(&self, alg: Algorithm) -> Vec<&Signature> {
        self.signatures.iter().filter(|s| s.alg == alg.id()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DSSE specification's PAE example.
    #[test]
    fn pae_matches_the_dsse_spec() {
        assert_eq!(pae("http://example.com/HelloWorld", b"hello world"), b"DSSEv1 29 http://example.com/HelloWorld 11 hello world".to_vec());
        assert_eq!(pae("", b""), b"DSSEv1 0  0 ".to_vec());
    }
}
