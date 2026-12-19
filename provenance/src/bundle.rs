//! The detached provenance bundle stored next to an artifact
//! (`<job>.provenance.json`) and returned by `GET /build/{id}/provenance`.

use crate::dsse::{Envelope, CHECKPOINT_TYPE, STATEMENT_TYPE};
use crate::keys::Signer;
use crate::merkle::{self, Hash};
use crate::statement::{self, BuildFacts};
use serde::{Deserialize, Serialize};

pub const BUNDLE_MEDIA_TYPE: &str = "application/vnd.koval.bundle.v1+json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub media_type: String,
    /// The statement, signed with ML-DSA-87 and SLH-DSA.
    pub dsse_envelope: Envelope,
    /// Where the statement sits in the transparency log.
    pub log: LogProof,
}

/// Inclusion of the statement in the log, against a signed checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogProof {
    /// Tree hashing (`rfc6962-sha512`).
    pub tree_alg: String,
    pub leaf_index: u64,
    pub tree_size: u64,
    /// Hex hashes, nearest sibling first.
    pub audit_path: Vec<String>,
    /// A [`Checkpoint`] signed like a statement (DSSE, both algorithms).
    pub checkpoint: Envelope,
}

/// The signed head of the log at one size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    /// Builder id of the server that keeps the log.
    pub origin: String,
    pub tree_alg: String,
    pub tree_size: u64,
    /// Hex root hash.
    pub root_hash: String,
}

/// Builds the statement for `facts`, filling in the signer list, and signs
/// its canonical bytes with every signer.
pub fn sign_statement(facts: &BuildFacts, signers: &[&dyn Signer]) -> Result<Envelope, String> {
    let mut f = facts.clone();
    f.signers = signers.iter().map(|s| (s.alg(), s.keyid().to_string())).collect();
    let payload = crate::jcs::canonicalize(&statement::build(&f)).map_err(|e| e.to_string())?;
    Envelope::sign(STATEMENT_TYPE, &payload, signers)
}

/// Signs a checkpoint over `leaves` (the whole log at this size).
pub fn sign_checkpoint(origin: &str, leaves: &[Hash], signers: &[&dyn Signer]) -> Result<Envelope, String> {
    let cp = Checkpoint { origin: origin.to_string(), tree_alg: merkle::TREE_ALG.to_string(), tree_size: leaves.len() as u64, root_hash: crate::hex(&merkle::root(leaves)) };
    let payload = crate::jcs::to_canonical(&cp).map_err(|e| e.to_string())?;
    Envelope::sign(CHECKPOINT_TYPE, &payload, signers)
}

/// The inclusion proof of leaf `index` in `leaves`, with its checkpoint.
pub fn log_proof(leaves: &[Hash], index: usize, checkpoint: Envelope) -> Option<LogProof> {
    let path = merkle::inclusion_proof(leaves, index)?;
    Some(LogProof {
        tree_alg: merkle::TREE_ALG.to_string(),
        leaf_index: index as u64,
        tree_size: leaves.len() as u64,
        audit_path: path.iter().map(|h| crate::hex(h)).collect(),
        checkpoint,
    })
}

impl Bundle {
    pub fn new(dsse_envelope: Envelope, log: LogProof) -> Self {
        Bundle { media_type: BUNDLE_MEDIA_TYPE.to_string(), dsse_envelope, log }
    }
}
