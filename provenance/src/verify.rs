//! Everything `koval verify` checks, as one report.
//!
//! The checks run in a fixed order and the report says which passed; a
//! bundle or signature that cannot be used ends the run early. The first
//! failure decides the error kind (and the KV-V code in `koval-core`).

use crate::bundle::{Bundle, Checkpoint, BUNDLE_MEDIA_TYPE};
use crate::digest::{self, DigestSet};
use crate::dsse::{pae, Envelope, CHECKPOINT_TYPE, STATEMENT_TYPE};
use crate::keys::{self, Algorithm, KeyList, PublicKey};
use crate::merkle;
use crate::statement;
use base64::Engine as _;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Why verification failed. Each kind maps to one stable error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// The bundle, envelope or statement cannot be read or is not canonical.
    Malformed,
    /// A signature required by the policy is absent.
    SignatureMissing,
    /// A signature does not verify.
    SignatureInvalid,
    /// A key id is not among the trusted keys, or the signatures do not
    /// match the signer list inside the statement.
    UntrustedKey,
    /// The artifact's digest differs from the statement's subject.
    DigestMismatch,
    /// The log inclusion proof or its checkpoint does not verify.
    LogProofInvalid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<FailureKind>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub verified: bool,
    pub checks: Vec<Check>,
    /// The verified statement (only when every check passed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement: Option<Value>,
}

impl Report {
    /// The first failure, if any.
    pub fn failure(&self) -> Option<(FailureKind, &Check)> {
        self.checks.iter().find(|c| !c.ok).map(|c| (c.failure.unwrap_or(FailureKind::Malformed), c))
    }
}

/// The algorithms a verifier requires. Default: both of Koval's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub required: Vec<Algorithm>,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { required: Algorithm::ALL.to_vec() }
    }
}

/// Public keys the verifier trusts, by key id.
#[derive(Debug, Clone, Default)]
pub struct TrustedKeys {
    keys: BTreeMap<String, PublicKey>,
}

impl TrustedKeys {
    /// Keys whose id does not match their bytes are dropped and named in the
    /// second value.
    pub fn from_list(list: &KeyList) -> (Self, Vec<String>) {
        let mut keys = BTreeMap::new();
        let mut rejected = Vec::new();
        for k in &list.keys {
            if k.id_matches() {
                keys.insert(k.keyid.clone(), k.clone());
            } else {
                rejected.push(k.keyid.clone());
            }
        }
        (TrustedKeys { keys }, rejected)
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

struct Checks(Vec<Check>);

impl Checks {
    fn ok(&mut self, name: &str, detail: impl Into<String>) {
        self.0.push(Check { name: name.into(), ok: true, detail: detail.into(), failure: None });
    }
    fn fail(&mut self, name: &str, kind: FailureKind, detail: impl Into<String>) {
        self.0.push(Check { name: name.into(), ok: false, detail: detail.into(), failure: Some(kind) });
    }
}

/// Verifies the signatures of `env` against `keys` for every algorithm in
/// `policy`. `what` prefixes the check names (`statement`, `checkpoint`).
fn verify_envelope(what: &str, env: &Envelope, expected_type: &str, keys: &TrustedKeys, policy: &Policy, out: &mut Checks) -> Option<Vec<u8>> {
    if env.payload_type != expected_type {
        out.fail(&format!("{what}.payload_type"), FailureKind::Malformed, format!("payload type is {:?}, expected {expected_type:?}", env.payload_type));
        return None;
    }
    let payload = match env.payload_bytes() {
        Ok(p) => p,
        Err(e) => {
            out.fail(&format!("{what}.payload"), FailureKind::Malformed, e);
            return None;
        }
    };
    let msg = pae(&env.payload_type, &payload);
    for alg in &policy.required {
        let name = format!("{what}.signature.{}", alg.id());
        let sigs = env.by_alg(*alg);
        let sig = match sigs.as_slice() {
            [] => {
                out.fail(&name, FailureKind::SignatureMissing, format!("no {alg} signature"));
                continue;
            }
            [s] => *s,
            _ => {
                out.fail(&name, FailureKind::Malformed, format!("{} {alg} signatures, expected one", sigs.len()));
                continue;
            }
        };
        let key = match keys.keys.get(&sig.keyid) {
            Some(k) if k.alg == *alg => k,
            Some(k) => {
                out.fail(&name, FailureKind::UntrustedKey, format!("key {} is a {} key, the signature says {alg}", sig.keyid, k.alg));
                continue;
            }
            None => {
                out.fail(&name, FailureKind::UntrustedKey, format!("key {} is not trusted", sig.keyid));
                continue;
            }
        };
        let (Ok(pk), Ok(raw)) = (key.bytes(), crate::b64().decode(&sig.sig)) else {
            out.fail(&name, FailureKind::Malformed, "undecodable key or signature");
            continue;
        };
        if keys::verify(*alg, &pk, &msg, &raw) {
            out.ok(&name, format!("valid, key {}", sig.keyid));
        } else {
            out.fail(&name, FailureKind::SignatureInvalid, format!("{alg} signature does not verify with key {}", sig.keyid));
        }
    }
    Some(payload)
}

/// Verifies `bundle` for an artifact with digests `artifact` (see
/// [`digest::digest_file`]).
pub fn verify_bundle(bundle: &Bundle, artifact: &DigestSet, keys: &TrustedKeys, policy: &Policy) -> Report {
    let mut out = Checks(Vec::new());
    if bundle.media_type != BUNDLE_MEDIA_TYPE {
        out.fail("bundle.media_type", FailureKind::Malformed, format!("unsupported bundle media type {:?}", bundle.media_type));
        return Report { verified: false, checks: out.0, statement: None };
    }
    if policy.required.is_empty() {
        out.fail("policy", FailureKind::SignatureMissing, "the policy requires no signature algorithm");
        return Report { verified: false, checks: out.0, statement: None };
    }

    // 1. Signatures over the statement.
    let payload = verify_envelope("statement", &bundle.dsse_envelope, STATEMENT_TYPE, keys, policy, &mut out);
    let Some(payload) = payload else {
        return Report { verified: false, checks: out.0, statement: None };
    };

    // 2. The statement: parseable, canonical, the expected types.
    let statement: Option<Value> = match serde_json::from_slice::<Value>(&payload) {
        Ok(v) => match crate::jcs::canonicalize(&v) {
            Ok(c) if c == payload => {
                if v["_type"] == statement::STATEMENT_V1 && v["predicateType"] == statement::SLSA_PROVENANCE_V1 {
                    out.ok("statement.format", "in-toto Statement v1, SLSA Provenance v1, canonical JSON");
                    Some(v)
                } else {
                    out.fail("statement.format", FailureKind::Malformed, "not an in-toto v1 statement with an SLSA v1 predicate");
                    None
                }
            }
            Ok(_) => {
                out.fail("statement.format", FailureKind::Malformed, "payload is not in canonical form");
                None
            }
            Err(e) => {
                out.fail("statement.format", FailureKind::Malformed, e.to_string());
                None
            }
        },
        Err(e) => {
            out.fail("statement.format", FailureKind::Malformed, format!("payload is not JSON: {e}"));
            None
        }
    };

    if let Some(st) = &statement {
        // 3. The signatures match the signer list inside the signed statement.
        match statement::signed_signers(st) {
            Some(mut signed) => {
                let mut present = bundle.dsse_envelope.signers();
                signed.sort();
                present.sort();
                if signed == present {
                    out.ok("statement.signers", format!("{} signatures, as listed in the statement", signed.len()));
                } else {
                    out.fail("statement.signers", FailureKind::UntrustedKey, format!("envelope signatures {present:?} differ from the signed list {signed:?}"));
                }
            }
            None => out.fail("statement.signers", FailureKind::Malformed, "the statement has no signer list"),
        }

        // 4. The artifact.
        match statement::subject_digests(st) {
            Some(want) => match digest::check(&want, artifact) {
                Ok(algs) => out.ok("artifact.digest", format!("{} match", algs.join(", "))),
                Err(e) => out.fail("artifact.digest", FailureKind::DigestMismatch, e),
            },
            None => out.fail("artifact.digest", FailureKind::Malformed, "the statement has no subject digest"),
        }
    }

    // 5. The transparency log.
    verify_log(bundle, &payload, keys, policy, &mut out);

    let verified = out.0.iter().all(|c| c.ok);
    Report { verified, statement: if verified { statement } else { None }, checks: out.0 }
}

fn verify_log(bundle: &Bundle, statement_payload: &[u8], keys: &TrustedKeys, policy: &Policy, out: &mut Checks) {
    let log = &bundle.log;
    if log.tree_alg != merkle::TREE_ALG {
        out.fail("log.tree_alg", FailureKind::LogProofInvalid, format!("unsupported tree algorithm {:?}", log.tree_alg));
        return;
    }
    let Some(cp_payload) = verify_envelope("checkpoint", &log.checkpoint, CHECKPOINT_TYPE, keys, policy, out) else {
        return;
    };
    let cp: Checkpoint = match serde_json::from_slice(&cp_payload) {
        Ok(c) => c,
        Err(e) => {
            out.fail("log.checkpoint", FailureKind::LogProofInvalid, format!("checkpoint is not readable: {e}"));
            return;
        }
    };
    if cp.tree_alg != log.tree_alg || cp.tree_size != log.tree_size {
        out.fail("log.checkpoint", FailureKind::LogProofInvalid, format!("checkpoint is for {} size {}, proof for {} size {}", cp.tree_alg, cp.tree_size, log.tree_alg, log.tree_size));
        return;
    }
    let root = crate::unhex(&cp.root_hash).and_then(|r| <merkle::Hash>::try_from(r).ok());
    let path: Option<Vec<merkle::Hash>> = log.audit_path.iter().map(|h| crate::unhex(h).and_then(|b| b.try_into().ok())).collect();
    let (Some(root), Some(path)) = (root, path) else {
        out.fail("log.inclusion", FailureKind::LogProofInvalid, "malformed root hash or audit path");
        return;
    };
    let leaf = merkle::leaf_hash(&merkle::statement_leaf_data(statement_payload));
    if merkle::verify_inclusion(&leaf, log.leaf_index, log.tree_size, &path, &root) {
        out.ok("log.inclusion", format!("entry {} of {} under the signed checkpoint of {}", log.leaf_index, log.tree_size, cp.origin));
    } else {
        out.fail("log.inclusion", FailureKind::LogProofInvalid, format!("entry {} does not prove into the checkpoint root of size {}", log.leaf_index, log.tree_size));
    }
}
