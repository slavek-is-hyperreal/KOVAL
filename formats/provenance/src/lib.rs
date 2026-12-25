//! Build provenance for Koval (`docs/provenance.md`).
//!
//! - [`jcs`]: canonical JSON (a documented subset of RFC 8785), so that a
//!   statement can be re-serialised and checked independently.
//! - [`keys`]: the two post-quantum signature algorithms (ML-DSA-87 and
//!   SLH-DSA-SHA2-256s), key ids and the `Signer` / `verify` interface.
//! - [`dsse`]: the DSSE envelope that carries a payload and its signatures.
//! - [`merkle`]: the hash-only, append-only Merkle log (RFC 6962 tree
//!   hashing with SHA-512) and its inclusion proofs.
//! - [`bundle`]: the detached bundle stored next to an artifact.
//! - [`verify`]: everything `koval verify` checks, as one report.
//!
//! Every hash and signature carries an algorithm identifier (crypto agility):
//! a new algorithm is a new identifier, never a silent change of meaning.

pub mod bundle;
pub mod digest;
pub mod dsse;
pub mod jcs;
pub mod keys;
pub mod merkle;
pub mod proof;
pub mod statement;
pub mod verify;

/// Lower-case hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

/// Decodes lower- or upper-case hex; `None` on odd length or a bad digit.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let v = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    s.as_bytes().chunks(2).map(|p| Some(v(p[0])? << 4 | v(p[1])?)).collect()
}

pub(crate) fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

#[cfg(test)]
mod tests {
    #[test]
    fn hex_round_trip() {
        let b = [0u8, 1, 0xab, 0xff];
        assert_eq!(super::hex(&b), "0001abff");
        assert_eq!(super::unhex("0001ABff").unwrap(), b);
        assert!(super::unhex("abc").is_none());
        assert!(super::unhex("zz").is_none());
    }
}
