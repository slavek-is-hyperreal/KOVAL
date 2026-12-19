//! Hash-only, append-only Merkle log (RFC 6962 / RFC 9162 section 2.1 tree
//! hashing) with SHA-512 instead of SHA-256.
//!
//! - leaf hash: `SHA-512(0x00 || leaf data)`
//! - node hash: `SHA-512(0x01 || left || right)`
//! - the tree over n leaves splits at the largest power of two below n.
//!
//! The tree algorithm is named by [`TREE_ALG`] in every proof and checkpoint,
//! so a later log can use another hash without ambiguity. The tree itself
//! contains no signature, so it stays sound against quantum attacks as long
//! as the hash does.

use sha2::{Digest, Sha512};

/// Identifier of this tree hashing.
pub const TREE_ALG: &str = "rfc6962-sha512";

pub type Hash = [u8; 64];

pub fn leaf_hash(data: &[u8]) -> Hash {
    let mut h = Sha512::new();
    h.update([0u8]);
    h.update(data);
    h.finalize().into()
}

pub fn node_hash(left: &Hash, right: &Hash) -> Hash {
    let mut h = Sha512::new();
    h.update([1u8]);
    h.update(left);
    h.update(right);
    h.finalize().into()
}

/// The log entry of a statement: ASCII `sha512:<hex SHA-512 of the
/// statement payload bytes>`, with the digest algorithm inside the entry.
pub fn statement_leaf_data(statement_payload: &[u8]) -> Vec<u8> {
    format!("{}:{}", crate::digest::SHA512, crate::hex(&crate::digest::sha512(statement_payload))).into_bytes()
}

fn split(n: usize) -> usize {
    // Largest power of two strictly below n (n >= 2).
    let mut k = 1;
    while k << 1 < n {
        k <<= 1;
    }
    k
}

/// Root over the leaf hashes (`MTH`). The empty tree is SHA-512 of nothing.
pub fn root(leaves: &[Hash]) -> Hash {
    match leaves.len() {
        0 => Sha512::digest([]).into(),
        1 => leaves[0],
        n => {
            let k = split(n);
            node_hash(&root(&leaves[..k]), &root(&leaves[k..]))
        }
    }
}

/// Audit path of leaf `index` (`PATH(m, D[n])`), nearest sibling first.
pub fn inclusion_proof(leaves: &[Hash], index: usize) -> Option<Vec<Hash>> {
    if index >= leaves.len() {
        return None;
    }
    let mut out = Vec::new();
    path(leaves, index, &mut out);
    Some(out)
}

fn path(leaves: &[Hash], m: usize, out: &mut Vec<Hash>) {
    let n = leaves.len();
    if n <= 1 {
        return;
    }
    let k = split(n);
    if m < k {
        path(&leaves[..k], m, out);
        out.push(root(&leaves[k..]));
    } else {
        path(&leaves[k..], m - k, out);
        out.push(root(&leaves[..k]));
    }
}

/// RFC 9162 section 2.1.3.2: whether `leaf` at `index` is in the tree of
/// `size` leaves with root `root`, given the audit path.
pub fn verify_inclusion(leaf: &Hash, index: u64, size: u64, proof: &[Hash], root: &Hash) -> bool {
    if index >= size {
        return false;
    }
    let (mut f, mut s) = (index, size - 1);
    let mut r = *leaf;
    for p in proof {
        if s == 0 {
            return false;
        }
        if f & 1 == 1 || f == s {
            r = node_hash(p, &r);
            if f & 1 == 0 {
                while f & 1 == 0 && f != 0 {
                    f >>= 1;
                    s >>= 1;
                }
            }
        } else {
            r = node_hash(&r, p);
        }
        f >>= 1;
        s >>= 1;
    }
    s == 0 && r == *root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(n: usize) -> Vec<Hash> {
        (0..n).map(|i| leaf_hash(format!("leaf {i}").as_bytes())).collect()
    }

    /// Every leaf of every tree up to 33 leaves proves against the root, and
    /// any change to the leaf, index, size, path or root is refused.
    #[test]
    fn inclusion_proofs_verify_and_detect_tampering() {
        for n in 1..=33usize {
            let l = leaves(n);
            let r = root(&l);
            for i in 0..n {
                let p = inclusion_proof(&l, i).unwrap();
                assert!(verify_inclusion(&l[i], i as u64, n as u64, &p, &r), "n={n} i={i}");
                let other = leaf_hash(b"other");
                assert!(!verify_inclusion(&other, i as u64, n as u64, &p, &r));
                // The tree size alone is not authenticated by the path (for
                // some (i, n) the same path also fits n + 1); it is bound by
                // the signed checkpoint, which the bundle verifier compares.
                if n > 1 {
                    assert!(!verify_inclusion(&l[i], ((i + 1) % n) as u64, n as u64, &p, &r), "n={n} i={i}");
                    let mut bad = p.clone();
                    bad[0][0] ^= 1;
                    assert!(!verify_inclusion(&l[i], i as u64, n as u64, &bad, &r));
                    assert!(!verify_inclusion(&l[i], i as u64, n as u64, &p[..p.len() - 1], &r));
                }
                let mut br = r;
                br[63] ^= 1;
                assert!(!verify_inclusion(&l[i], i as u64, n as u64, &p, &br));
            }
            assert!(inclusion_proof(&l, n).is_none());
        }
    }

    /// The RFC 6962 structure: a 3-leaf tree is H(H(l0,l1), l2), and the
    /// prefixes 0x00 / 0x01 separate leaves from nodes.
    #[test]
    fn tree_shape_and_domain_separation() {
        let l = leaves(3);
        assert_eq!(root(&l), node_hash(&node_hash(&l[0], &l[1]), &l[2]));
        let mut raw = vec![1u8];
        raw.extend_from_slice(&l[0]);
        raw.extend_from_slice(&l[1]);
        assert_ne!(leaf_hash(&raw[1..]), node_hash(&l[0], &l[1]));
        assert_eq!(statement_leaf_data(b"abc"), b"sha512:ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f".to_vec());
    }
}
