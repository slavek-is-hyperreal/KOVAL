//! Sign / verify round trip of a provenance bundle and every way it must
//! fail, plus known-answer tests of both signature schemes.

use base64::Engine as _;
use koval_provenance::bundle::{self, Bundle};
use koval_provenance::digest::{self, DigestSet};
use koval_provenance::dsse::{Envelope, STATEMENT_TYPE};
use koval_provenance::keys::{self, Algorithm, KeyList, SecretKey, Signer};
use koval_provenance::merkle;
use koval_provenance::statement::BuildFacts;
use koval_provenance::verify::{verify_bundle, FailureKind, Policy, Report, TrustedKeys};
use std::sync::OnceLock;

const ARTIFACT: &[u8] = b"pretend this is a tar.gz of a release binary\n";

struct Fixture {
    ml: SecretKey,
    slh: SecretKey,
    /// A second, also trusted, pair (as after a key rotation).
    ml2: SecretKey,
    slh2: SecretKey,
    bundle: Bundle,
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn facts() -> BuildFacts {
    let mut f = BuildFacts {
        artifact_name: "job-1.tar.gz".into(),
        artifact_digests: digest::digest_reader(ARTIFACT).unwrap(),
        repository: "https://example.org/project.git".into(),
        git_ref: "main".into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        submodules: vec![("vendor/lib".into(), "https://example.org/lib.git".into(), "89abcdef0123456789abcdef0123456789abcdef".into())],
        job_id: "job-1".into(),
        job_type: "build".into(),
        builder_id: "urn:koval:builder:test".into(),
        builder_version: "0.1.0".into(),
        cache_key: ("sha256".into(), "ab".repeat(32)),
        cache_status: "built".into(),
        build_metadata: Some(serde_json::json!({ "schema": 1, "swarog": { "applied": true }, "time_travel": { "verdict": "pass" } })),
        ..Default::default()
    };
    let mut img = DigestSet::new();
    img.insert("sha256".into(), "cd".repeat(32));
    f.images = vec![("rootfs".into(), img)];
    f.hardware_profile_digest = digest::digest_reader(&b"{}"[..]).unwrap();
    f
}

fn fixture() -> &'static Fixture {
    static F: OnceLock<Fixture> = OnceLock::new();
    F.get_or_init(|| {
        let ml = SecretKey::generate(Algorithm::MlDsa87).unwrap();
        let slh = SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap();
        let ml2 = SecretKey::generate(Algorithm::MlDsa87).unwrap();
        let slh2 = SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap();
        let signers: [&dyn Signer; 2] = [&ml, &slh];
        let env = bundle::sign_statement(&facts(), &signers).unwrap();
        // The statement is entry 3 of a log of 6.
        let mut leaves: Vec<merkle::Hash> = (0..6).map(|i| merkle::leaf_hash(format!("other {i}").as_bytes())).collect();
        leaves[3] = merkle::leaf_hash(&merkle::statement_leaf_data(&env.payload_bytes().unwrap()));
        let cp = bundle::sign_checkpoint("urn:koval:builder:test", &leaves, &signers).unwrap();
        let bundle = Bundle::new(env, bundle::log_proof(&leaves, 3, cp).unwrap());
        Fixture { ml, slh, ml2, slh2, bundle }
    })
}

fn trusted() -> TrustedKeys {
    let f = fixture();
    let list = KeyList { keys: [&f.ml, &f.slh, &f.ml2, &f.slh2].iter().map(|k| k.public_key("active", None)).collect() };
    let (t, rejected) = TrustedKeys::from_list(&list);
    assert!(rejected.is_empty());
    t
}

fn run(b: &Bundle) -> Report {
    verify_bundle(b, &digest::digest_reader(ARTIFACT).unwrap(), &trusted(), &Policy::default())
}

fn assert_fails(r: &Report, kind: FailureKind, check: &str) {
    assert!(!r.verified, "must not verify: {:#?}", r.checks);
    let (k, c) = r.failure().unwrap();
    assert_eq!(k, kind, "{:#?}", r.checks);
    assert!(c.name.starts_with(check), "first failure {} (expected {check}): {:#?}", c.name, r.checks);
    assert!(r.statement.is_none());
}

fn statement_sig(b: &mut Bundle, alg: Algorithm) -> &mut koval_provenance::dsse::Signature {
    b.dsse_envelope.signatures.iter_mut().find(|s| s.alg == alg.id()).unwrap()
}

#[test]
fn round_trip_verifies_every_check() {
    let r = run(&fixture().bundle);
    assert!(r.verified, "{:#?}", r.checks);
    let names: Vec<&str> = r.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "statement.signature.ML-DSA-87",
            "statement.signature.SLH-DSA-SHA2-256s",
            "statement.format",
            "statement.signers",
            "artifact.digest",
            "checkpoint.signature.ML-DSA-87",
            "checkpoint.signature.SLH-DSA-SHA2-256s",
            "log.inclusion",
        ]
    );
    let st = r.statement.unwrap();
    assert_eq!(st["predicate"]["runDetails"]["metadata"]["invocationId"], "job-1");
    // The bundle survives a JSON round trip unchanged.
    let text = serde_json::to_string(&fixture().bundle).unwrap();
    assert_eq!(serde_json::from_str::<Bundle>(&text).unwrap(), fixture().bundle);
}

#[test]
fn tampered_artifact_fails() {
    let r = verify_bundle(&fixture().bundle, &digest::digest_reader(&b"pretend this is a tar.gz of a release binarY\n"[..]).unwrap(), &trusted(), &Policy::default());
    assert_fails(&r, FailureKind::DigestMismatch, "artifact.digest");
}

#[test]
fn tampered_statement_fails() {
    let mut b = fixture().bundle.clone();
    let payload = String::from_utf8(b.dsse_envelope.payload_bytes().unwrap()).unwrap();
    let evil = payload.replace("https://example.org/project.git", "https://example.org/evil.git!");
    assert_ne!(payload, evil);
    b.dsse_envelope.payload = b64().encode(evil);
    let r = run(&b);
    assert_fails(&r, FailureKind::SignatureInvalid, "statement.signature.ML-DSA-87");
    // Both signatures fail, not only the first.
    assert_eq!(r.checks.iter().filter(|c| c.failure == Some(FailureKind::SignatureInvalid)).count(), 2);
}

#[test]
fn statement_resigned_by_untrusted_keys_fails() {
    let f = fixture();
    let a = SecretKey::generate(Algorithm::MlDsa87).unwrap();
    let s = SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap();
    let mut b = f.bundle.clone();
    let signers: [&dyn Signer; 2] = [&a, &s];
    b.dsse_envelope = bundle::sign_statement(&facts(), &signers).unwrap();
    assert_fails(&run(&b), FailureKind::UntrustedKey, "statement.signature.ML-DSA-87");
}

#[test]
fn removed_ml_dsa_signature_fails() {
    let mut b = fixture().bundle.clone();
    b.dsse_envelope.signatures.retain(|s| s.alg != Algorithm::MlDsa87.id());
    assert_fails(&run(&b), FailureKind::SignatureMissing, "statement.signature.ML-DSA-87");
}

#[test]
fn removed_slh_dsa_signature_fails() {
    let mut b = fixture().bundle.clone();
    b.dsse_envelope.signatures.retain(|s| s.alg != Algorithm::SlhDsaSha2_256s.id());
    assert_fails(&run(&b), FailureKind::SignatureMissing, "statement.signature.SLH-DSA-SHA2-256s");
}

/// Each signature is checked on its own: a broken SLH-DSA signature fails
/// even though the ML-DSA one is valid, and the other way round.
#[test]
fn corrupted_slh_dsa_signature_alone_fails() {
    let mut b = fixture().bundle.clone();
    let s = statement_sig(&mut b, Algorithm::SlhDsaSha2_256s);
    let mut raw = b64().decode(&s.sig).unwrap();
    raw[100] ^= 0x01;
    s.sig = b64().encode(raw);
    let r = run(&b);
    assert_fails(&r, FailureKind::SignatureInvalid, "statement.signature.SLH-DSA-SHA2-256s");
    assert!(r.checks[0].ok, "ML-DSA must still verify: {:#?}", r.checks);
}

#[test]
fn corrupted_ml_dsa_signature_alone_fails() {
    let mut b = fixture().bundle.clone();
    let s = statement_sig(&mut b, Algorithm::MlDsa87);
    let mut raw = b64().decode(&s.sig).unwrap();
    raw[100] ^= 0x01;
    s.sig = b64().encode(raw);
    let r = run(&b);
    assert_fails(&r, FailureKind::SignatureInvalid, "statement.signature.ML-DSA-87");
    assert!(r.checks[1].ok, "SLH-DSA must still verify: {:#?}", r.checks);
}

#[test]
fn wrong_key_id_fails() {
    // An id nobody trusts.
    let mut b = fixture().bundle.clone();
    statement_sig(&mut b, Algorithm::SlhDsaSha2_256s).keyid = "koval:slh-dsa-sha2-256s:sha384:00".into();
    assert_fails(&run(&b), FailureKind::UntrustedKey, "statement.signature.SLH-DSA-SHA2-256s");
    // A trusted id of the other algorithm.
    let mut b = fixture().bundle.clone();
    statement_sig(&mut b, Algorithm::SlhDsaSha2_256s).keyid = fixture().ml.keyid().to_string();
    assert_fails(&run(&b), FailureKind::UntrustedKey, "statement.signature.SLH-DSA-SHA2-256s");
    // The right key, but the verifier does not trust it.
    let f = fixture();
    let list = KeyList { keys: vec![f.ml.public_key("active", None)] };
    let r = verify_bundle(&f.bundle, &digest::digest_reader(ARTIFACT).unwrap(), &TrustedKeys::from_list(&list).0, &Policy::default());
    assert_fails(&r, FailureKind::UntrustedKey, "statement.signature.SLH-DSA-SHA2-256s");
}

/// A valid signature by another trusted key (from a rotation) swapped in
/// for one slot does not match the signer list inside the statement.
#[test]
fn signature_swapped_for_another_trusted_key_fails() {
    let f = fixture();
    let mut b = f.bundle.clone();
    let payload = b.dsse_envelope.payload_bytes().unwrap();
    let other = Envelope::sign(STATEMENT_TYPE, &payload, &[&f.slh2 as &dyn Signer]).unwrap();
    *statement_sig(&mut b, Algorithm::SlhDsaSha2_256s) = other.signatures[0].clone();
    assert_fails(&run(&b), FailureKind::UntrustedKey, "statement.signers");
}

#[test]
fn broken_log_inclusion_proof_fails() {
    let mut b = fixture().bundle.clone();
    let mut h = koval_provenance::unhex(&b.log.audit_path[0]).unwrap();
    h[0] ^= 1;
    b.log.audit_path[0] = koval_provenance::hex(&h);
    assert_fails(&run(&b), FailureKind::LogProofInvalid, "log.inclusion");

    let mut b = fixture().bundle.clone();
    b.log.leaf_index = 2;
    assert_fails(&run(&b), FailureKind::LogProofInvalid, "log.inclusion");

    let mut b = fixture().bundle.clone();
    b.log.audit_path.pop();
    assert_fails(&run(&b), FailureKind::LogProofInvalid, "log.inclusion");

    let mut b = fixture().bundle.clone();
    b.log.tree_size = 7;
    assert_fails(&run(&b), FailureKind::LogProofInvalid, "log.checkpoint");
}

#[test]
fn forged_checkpoint_fails() {
    // A different root in the checkpoint breaks its signatures.
    let mut b = fixture().bundle.clone();
    let cp = String::from_utf8(b.log.checkpoint.payload_bytes().unwrap()).unwrap();
    let root = cp.split("\"rootHash\":\"").nth(1).unwrap()[..128].to_string();
    b.log.checkpoint.payload = b64().encode(cp.replace(&root, &"0".repeat(128)));
    assert_fails(&run(&b), FailureKind::SignatureInvalid, "checkpoint.signature.ML-DSA-87");
    // An unsigned checkpoint is refused.
    let mut b = fixture().bundle.clone();
    b.log.checkpoint.signatures.clear();
    assert_fails(&run(&b), FailureKind::SignatureMissing, "checkpoint.signature");
}

#[test]
fn non_canonical_payload_and_wrong_types_fail() {
    let f = fixture();
    let signers: [&dyn Signer; 2] = [&f.ml, &f.slh];
    // Correctly signed, but not canonical JSON: refused.
    let mut b = f.bundle.clone();
    let pretty = serde_json::to_vec_pretty(&serde_json::from_slice::<serde_json::Value>(&b.dsse_envelope.payload_bytes().unwrap()).unwrap()).unwrap();
    b.dsse_envelope = Envelope::sign(STATEMENT_TYPE, &pretty, &signers).unwrap();
    assert_fails(&run(&b), FailureKind::Malformed, "statement.format");
    // A checkpoint envelope presented as a statement.
    let mut b = f.bundle.clone();
    b.dsse_envelope = b.log.checkpoint.clone();
    assert_fails(&run(&b), FailureKind::Malformed, "statement.payload_type");
    let mut b = f.bundle.clone();
    b.media_type = "application/json".into();
    assert_fails(&run(&b), FailureKind::Malformed, "bundle.media_type");
}

#[test]
fn key_list_with_a_false_key_id_is_rejected() {
    let f = fixture();
    let mut k = f.slh.public_key("active", None);
    k.keyid = f.slh2.keyid().to_string();
    let (t, rejected) = TrustedKeys::from_list(&KeyList { keys: vec![k] });
    assert!(t.is_empty());
    assert_eq!(rejected.len(), 1);
}

/// Known answers: NIST ACVP key generation vectors for ML-DSA-87 and
/// SLH-DSA-SHA2-256s (`tests/vectors/acvp-keygen.json`).
#[test]
fn acvp_keygen_vectors() {
    use fips204::traits::{KeyGen as _, SerDes as _};
    let v: serde_json::Value = serde_json::from_str(include_str!("vectors/acvp-keygen.json")).unwrap();
    let h = |s: &serde_json::Value| koval_provenance::unhex(s.as_str().unwrap()).unwrap();
    let ml = v["ml_dsa_87"].as_array().unwrap();
    assert!(!ml.is_empty());
    for t in ml {
        let seed: [u8; 32] = h(&t["seed"]).try_into().unwrap();
        let (pk, sk) = fips204::ml_dsa_87::KG::keygen_from_seed(&seed);
        assert_eq!(pk.into_bytes().to_vec(), h(&t["pk"]), "tcId {}", t["tcId"]);
        assert_eq!(sk.into_bytes().to_vec(), h(&t["sk"]), "tcId {}", t["tcId"]);
        // Koval's stored form (the seed) gives the same public key.
        let k = SecretKey::from_secret(Algorithm::MlDsa87, &seed).unwrap();
        assert_eq!(k.public_key_bytes(), &h(&t["pk"])[..]);
    }
    let slh = v["slh_dsa_sha2_256s"].as_array().unwrap();
    assert!(!slh.is_empty());
    for t in slh {
        use fips205::traits::{KeyGen as _, SerDes as _};
        let a: [u8; 32] = h(&t["skSeed"]).try_into().unwrap();
        let b: [u8; 32] = h(&t["skPrf"]).try_into().unwrap();
        let c: [u8; 32] = h(&t["pkSeed"]).try_into().unwrap();
        let (pk, sk) = fips205::slh_dsa_sha2_256s::KG::keygen_from_seed(&a, &b, &c);
        assert_eq!(pk.into_bytes().to_vec(), h(&t["pk"]), "tcId {}", t["tcId"]);
        assert_eq!(sk.into_bytes().to_vec(), h(&t["sk"]), "tcId {}", t["tcId"]);
        let k = SecretKey::from_secret(Algorithm::SlhDsaSha2_256s, &h(&t["sk"])).unwrap();
        assert_eq!(k.public_key_bytes(), &h(&t["pk"])[..]);
        // And it signs and verifies.
        let sig = k.sign(b"kat").unwrap();
        assert!(keys::verify(Algorithm::SlhDsaSha2_256s, k.public_key_bytes(), b"kat", &sig));
    }
}

/// Signing time and bundle size on this machine. Run with
/// `cargo test --release -p koval-provenance --test provenance -- --ignored --nocapture measure`.
#[test]
#[ignore]
fn measure_signing_time_and_bundle_size() {
    use std::time::Instant;
    let t = Instant::now();
    let ml = SecretKey::generate(Algorithm::MlDsa87).unwrap();
    let t_ml_kg = t.elapsed();
    let t = Instant::now();
    let slh = SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap();
    let t_slh_kg = t.elapsed();
    let msg = vec![7u8; 4096];
    let n = 5;
    let t = Instant::now();
    for _ in 0..n {
        ml.sign(&msg).unwrap();
    }
    let t_ml = t.elapsed() / n;
    let t = Instant::now();
    for _ in 0..n {
        slh.sign(&msg).unwrap();
    }
    let t_slh = t.elapsed() / n;
    let sig_slh = slh.sign(&msg).unwrap();
    let t = Instant::now();
    for _ in 0..n {
        assert!(keys::verify(Algorithm::SlhDsaSha2_256s, slh.public_key_bytes(), &msg, &sig_slh));
    }
    let t_slh_v = t.elapsed() / n;
    // The alternative parameter set, for the choice in docs/provenance.md.
    {
        use fips205::traits::{Signer as _, Verifier as _};
        let (pk, sk) = fips205::slh_dsa_sha2_256f::try_keygen().unwrap();
        let t = Instant::now();
        for _ in 0..n {
            sk.try_sign(&msg, b"", true).unwrap();
        }
        let sign = t.elapsed() / n;
        let sig = sk.try_sign(&msg, b"", true).unwrap();
        let t = Instant::now();
        for _ in 0..n {
            assert!(pk.verify(&msg, &sig, b""));
        }
        println!("for comparison SLH-DSA-SHA2-256f: sign {sign:?}, verify {:?}, sig {} B", t.elapsed() / n, sig.len());
    }
    let signers: [&dyn Signer; 2] = [&ml, &slh];
    let t = Instant::now();
    let env = bundle::sign_statement(&facts(), &signers).unwrap();
    let mut leaves: Vec<merkle::Hash> = (0..1000).map(|i| merkle::leaf_hash(format!("x{i}").as_bytes())).collect();
    leaves[999] = merkle::leaf_hash(&merkle::statement_leaf_data(&env.payload_bytes().unwrap()));
    let cp = bundle::sign_checkpoint("urn:koval:builder:test", &leaves, &signers).unwrap();
    let b = Bundle::new(env, bundle::log_proof(&leaves, 999, cp).unwrap());
    let t_bundle = t.elapsed();
    let text = serde_json::to_vec(&b).unwrap();
    let t = Instant::now();
    let keys = TrustedKeys::from_list(&KeyList { keys: vec![ml.public_key("active", None), slh.public_key("active", None)] }).0;
    let mut f = facts();
    f.artifact_digests = digest::digest_reader(ARTIFACT).unwrap();
    let r = verify_bundle(&b, &digest::digest_reader(ARTIFACT).unwrap(), &keys, &Policy::default());
    let t_verify = t.elapsed();
    assert!(r.verified);
    println!("keygen ML-DSA-87 {t_ml_kg:?}, SLH-DSA-SHA2-256s {t_slh_kg:?}");
    println!("sign 4 KiB: ML-DSA-87 {t_ml:?}, SLH-DSA-SHA2-256s {t_slh:?} (mean of {n}); SLH verify {t_slh_v:?}");
    println!("whole bundle (statement + checkpoint, both algorithms): {t_bundle:?}; verify bundle {t_verify:?}");
    println!(
        "sizes: ML-DSA-87 sig {} B, pk {} B; SLH-DSA-SHA2-256s sig {} B, pk {} B; statement {} B; bundle JSON {} B (log of 1000)",
        Algorithm::MlDsa87.signature_len(),
        Algorithm::MlDsa87.public_key_len(),
        Algorithm::SlhDsaSha2_256s.signature_len(),
        Algorithm::SlhDsaSha2_256s.public_key_len(),
        b.dsse_envelope.payload_bytes().unwrap().len(),
        text.len()
    );
}

// ---- key states: active, retired, revoked ----

/// The fixture's two signing keys as the JSON of a key list, built from text
/// so that states and entries from a newer Koval can be written.
fn key_json() -> [serde_json::Value; 2] {
    let f = fixture();
    [&f.ml, &f.slh].map(|k| serde_json::to_value(k.public_key("active", None)).unwrap())
}

fn verify_with(entries: &[serde_json::Value]) -> Report {
    let list: KeyList = serde_json::from_value(serde_json::json!({ "keys": entries })).expect("the key list is readable");
    let trusted = TrustedKeys::from_list(&list).0;
    verify_bundle(&fixture().bundle, &digest::digest_reader(ARTIFACT).unwrap(), &trusted, &Policy::default())
}

fn with_status(mut k: serde_json::Value, status: &str) -> serde_json::Value {
    k["status"] = status.into();
    k
}

#[test]
fn retired_keys_and_keys_without_a_status_still_verify() {
    let [ml, slh] = key_json();
    let r = verify_with(&[with_status(ml.clone(), "retired"), with_status(slh.clone(), "retired")]);
    assert!(r.verified, "{:#?}", r.checks);
    let shown = serde_json::to_value(&r.checks[0]).unwrap();
    assert_eq!(shown["key_state"], "retired", "{shown}");
    assert!(shown["detail"].as_str().unwrap().contains("retired"), "{shown}");
    let (mut ml, mut slh) = (ml, slh);
    for k in [&mut ml, &mut slh] {
        k.as_object_mut().unwrap().remove("status");
    }
    let r = verify_with(&[ml, slh]);
    assert!(r.verified, "{:#?}", r.checks);
    assert_eq!(serde_json::to_value(&r.checks[0]).unwrap()["key_state"], "active");
}

/// One revoked key is enough, since both signatures are required; with both
/// revoked it is still a refused signature, not a missing key list.
#[test]
fn a_revoked_key_is_refused() {
    let [ml, slh] = key_json();
    let r = verify_with(&[with_status(ml.clone(), "revoked"), slh.clone()]);
    assert_fails(&r, FailureKind::UntrustedKey, "statement.signature.ML-DSA-87");
    assert!(r.failure().unwrap().1.detail.contains("revoked"));
    let r = verify_with(&[ml.clone(), with_status(slh.clone(), "revoked")]);
    assert_fails(&r, FailureKind::UntrustedKey, "statement.signature.SLH-DSA-SHA2-256s");
    let r = verify_with(&[with_status(ml, "revoked"), with_status(slh, "revoked")]);
    assert_fails(&r, FailureKind::UntrustedKey, "statement.signature.ML-DSA-87");
}

/// A revocation wins over every other entry of the same id, in either order,
/// and needs nothing but the id.
#[test]
fn revocation_wins_over_another_entry_of_the_same_key() {
    let [ml, slh] = key_json();
    let bare = serde_json::json!({ "keyid": ml["keyid"], "status": "revoked" });
    for entries in [
        vec![ml.clone(), slh.clone(), bare.clone()],
        vec![bare.clone(), ml.clone(), slh.clone()],
        vec![with_status(ml.clone(), "revoked"), ml.clone(), slh.clone()],
    ] {
        assert_fails(&verify_with(&entries), FailureKind::UntrustedKey, "statement.signature.ML-DSA-87");
    }
}

#[test]
fn an_unknown_status_is_refused() {
    let [ml, slh] = key_json();
    for status in ["compromised", "Revoked", ""] {
        let r = verify_with(&[with_status(ml.clone(), status), slh.clone()]);
        assert_fails(&r, FailureKind::UntrustedKey, "statement.signature.ML-DSA-87");
    }
}

/// A later algorithm in the list does not make the list unreadable; a
/// signature that needs such a key fails.
#[test]
fn an_unknown_algorithm_is_skipped_and_named() {
    let [ml, slh] = key_json();
    let later = serde_json::json!({ "keyid": "koval:lms:sha384:00", "alg": "LMS", "publicKey": "AAAA", "status": "active", "extra": 1 });
    let r = verify_with(&[later.clone(), ml.clone(), slh.clone()]);
    assert!(r.verified, "{:#?}", r.checks);
    let shown = serde_json::to_value(&r).unwrap();
    assert_eq!(shown["skipped_keys"][0]["keyid"], "koval:lms:sha384:00", "{shown}");
    assert!(shown["skipped_keys"][0]["reason"].as_str().unwrap().contains("LMS"), "{shown}");
    let mut other = ml;
    other["alg"] = "LMS".into();
    let r = verify_with(&[other, slh]);
    assert_fails(&r, FailureKind::UntrustedKey, "statement.signature.ML-DSA-87");
}

/// A list from elsewhere can only restrict: it passes on revocations and
/// statuses this version does not know, adds no key and lifts nothing.
#[test]
fn another_list_only_takes_trust_away() {
    let [ml, slh] = key_json();
    let list = |entries: Vec<serde_json::Value>| -> KeyList { serde_json::from_value(serde_json::json!({ "keys": entries })).unwrap() };
    let merged = |pinned: &str, other: &str| {
        let mut p = list(vec![with_status(ml.clone(), pinned), slh.clone()]);
        p.take_revocations(&list(vec![with_status(ml.clone(), other), serde_json::json!({ "keyid": "koval:other", "status": "revoked" })]));
        assert_eq!(p.keys.len(), 2, "nothing is added");
        p.keys[0].status.clone()
    };
    assert_eq!(merged("active", "compromised"), "compromised");
    assert_eq!(merged("retired", "compromised"), "compromised");
    assert_eq!(merged("active", "revoked"), "revoked");
    assert_eq!(merged("revoked", "compromised"), "revoked");
    assert_eq!(merged("revoked", "active"), "revoked");
    assert_eq!(merged("compromised", "active"), "compromised");
    assert_eq!(merged("retired", "active"), "retired");
}

/// A key with an unknown status is named even when it signed nothing here.
#[test]
fn an_unknown_status_is_named() {
    let [ml, slh] = key_json();
    let later = serde_json::json!({ "keyid": "koval:later", "alg": "ML-DSA-87", "status": "suspended" });
    let r = verify_with(&[ml, slh, later]);
    assert!(r.verified, "{:#?}", r.checks);
    let shown = serde_json::to_value(&r).unwrap();
    assert_eq!(shown["skipped_keys"][0]["keyid"], "koval:later", "{shown}");
    assert!(shown["skipped_keys"][0]["reason"].as_str().unwrap().contains("suspended"), "{shown}");
}
