//! Digests with algorithm identifiers (an in-toto `DigestSet`).

use sha2::{Digest, Sha384, Sha512};
use std::collections::BTreeMap;
use std::io::Read;

/// Algorithm id of SHA-512 (FIPS 180-4, CNSA 2.0).
pub const SHA512: &str = "sha512";
/// Algorithm id of SHA-384 (FIPS 180-4, CNSA 2.0).
pub const SHA384: &str = "sha384";

/// Digest algorithms a verifier accepts as security-relevant. `sha256` may
/// appear in a statement as an identifier (image digests, cache key) but
/// never satisfies an artifact digest check on its own.
pub const ACCEPTED_ARTIFACT_DIGESTS: &[&str] = &[SHA512, SHA384];

/// Algorithm id -> lower-case hex digest.
pub type DigestSet = BTreeMap<String, String>;

/// SHA-384 and SHA-512 of everything `r` yields, read once.
pub fn digest_reader<R: Read>(mut r: R) -> std::io::Result<DigestSet> {
    let mut a = Sha384::new();
    let mut b = Sha512::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        a.update(&buf[..n]);
        b.update(&buf[..n]);
    }
    let mut set = DigestSet::new();
    set.insert(SHA384.to_string(), crate::hex(&a.finalize()));
    set.insert(SHA512.to_string(), crate::hex(&b.finalize()));
    Ok(set)
}

/// [`digest_reader`] of a file.
pub fn digest_file(path: &std::path::Path) -> std::io::Result<DigestSet> {
    digest_reader(std::fs::File::open(path)?)
}

/// SHA-512 of `data`.
pub fn sha512(data: &[u8]) -> [u8; 64] {
    Sha512::digest(data).into()
}

/// SHA-384 of `data`.
pub fn sha384(data: &[u8]) -> [u8; 48] {
    Sha384::digest(data).into()
}

/// Compares the accepted digests in `expected` with `actual`. Every accepted
/// algorithm present in `expected` must match, and at least one must be
/// present. Returns the algorithms that matched.
pub fn check(expected: &DigestSet, actual: &DigestSet) -> Result<Vec<String>, String> {
    let mut matched = Vec::new();
    for alg in ACCEPTED_ARTIFACT_DIGESTS {
        if let Some(want) = expected.get(*alg) {
            match actual.get(*alg) {
                Some(got) if got.eq_ignore_ascii_case(want) => matched.push(alg.to_string()),
                Some(got) => return Err(format!("{alg} mismatch: statement {want}, artifact {got}")),
                None => return Err(format!("{alg} could not be computed")),
            }
        }
    }
    if matched.is_empty() {
        return Err(format!("the statement has no accepted artifact digest (need one of {})", ACCEPTED_ARTIFACT_DIGESTS.join(", ")));
    }
    Ok(matched)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FIPS 180-4 example "abc".
    #[test]
    fn known_digests_of_abc() {
        let s = digest_reader(&b"abc"[..]).unwrap();
        assert_eq!(s[SHA512], "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
        assert_eq!(s[SHA384], "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    }

    #[test]
    fn check_needs_an_accepted_digest_and_all_to_match() {
        let actual = digest_reader(&b"abc"[..]).unwrap();
        assert_eq!(check(&actual, &actual).unwrap(), vec!["sha512", "sha384"]);
        let mut only256 = DigestSet::new();
        only256.insert("sha256".into(), "00".into());
        assert!(check(&only256, &actual).is_err());
        let mut bad = actual.clone();
        bad.insert(SHA384.into(), "00".into());
        assert!(check(&bad, &actual).is_err());
    }
}
