//! Signatures, publisher files, key states and renewal.

mod common;

use common::*;
use koval_plugin_format::package::{self, PAYLOAD_TYPE};
use koval_plugin_format::publisher::{Publisher, Purpose};
use koval_plugin_format::Kind;
use koval_provenance::dsse::pae;
use koval_provenance::keys::{Algorithm, PublicKey, Signer};
use serde_json::{json, Value};

fn publisher() -> Publisher {
    keys().publisher("koval-project")
}

/// The doctor package with its signature part changed by `f`.
fn with_signatures(f: impl FnOnce(&mut Vec<Value>)) -> koval_plugin_format::Result<()> {
    let (manifest, signatures, zip) = parts(&valid("doctor"));
    let mut v: Value = serde_json::from_slice(&signatures).unwrap();
    f(v["signatures"].as_array_mut().unwrap());
    accept(&assemble(&manifest, &canonical(&v), &zip), &[publisher()]).map(drop)
}

#[test]
fn one_signature_alone_or_another_algorithm_is_refused() {
    with_signatures(|_| {}).unwrap();
    let refused = |what: &str, f: &dyn Fn(&mut Vec<Value>)| {
        let e = with_signatures(|s| f(s)).expect_err(what);
        assert_eq!(e.kind, Kind::Signature, "{what}: {e}");
    };
    refused("none", &|s| s.clear());
    refused("ML-DSA alone", &|s| s.truncate(1));
    refused("SLH-DSA alone", &|s| {
        s.remove(0);
    });
    refused("ML-DSA twice", &|s| s[1] = s[0].clone());
    refused("SLH-DSA twice", &|s| s[0] = s[1].clone());
    refused("three", &|s| s.push(s[0].clone()));
    refused("other order", &|s| s.swap(0, 1));
    refused("an unknown field", &|s| s[0]["note"] = json!("x"));
    // 256-bit curves, RSA and smaller parameter sets, as a third, as a
    // replacement and alone.
    for alg in ["Ed25519", "ECDSA-P256", "ECDSA-P384", "RSA-PSS-4096", "ML-DSA-44", "SLH-DSA-SHA2-128s", "none"] {
        let other = json!({"alg": alg, "keyid": "koval:x:sha384:00", "sig": "A".repeat(88)});
        refused(alg, &|s| s.push(other.clone()));
        refused(alg, &|s| s[0] = other.clone());
        refused(alg, &|s| s[1] = other.clone());
        refused(alg, &|s| *s = vec![other.clone()]);
    }
}

#[test]
fn a_missing_foreign_or_false_signature_is_refused() {
    let foreign = Pair::new();
    let (manifest, signatures, zip) = parts(&valid("doctor"));
    // Signed by somebody else, properly, under the same manifest.
    let (mut m, files) = example("doctor", &foreign);
    m["publisher"] = json!("koval-project");
    let other = build(&m, &files, &foreign);
    assert_eq!(accept(&other, &[publisher()]).unwrap_err().kind, Kind::Publisher, "unknown key");
    // The signatures of another manifest of the same keys.
    let c = parts(&valid("c"));
    let e = accept(&assemble(&manifest, &c.1, &zip), &[publisher()]).unwrap_err();
    assert_eq!(e.kind, Kind::Signature, "{e}");
    // Foreign signatures under our manifest: its signer list names other keys.
    let e = accept(&assemble(&manifest, &parts(&other).1, &zip), &[publisher(), foreign.publisher("other")]).unwrap_err();
    assert_eq!(e.kind, Kind::Signature, "{e}");
    // Right key ids, signature bytes of another message.
    let mut v: Value = serde_json::from_slice(&signatures).unwrap();
    let w: Value = serde_json::from_slice(&c.1).unwrap();
    for i in 0..2 {
        let mut x = v.clone();
        x["signatures"][i]["sig"] = w["signatures"][i]["sig"].clone();
        let e = accept(&assemble(&manifest, &canonical(&x), &zip), &[publisher()]).unwrap_err();
        assert_eq!(e.kind, Kind::Signature, "signature {i}: {e}");
    }
    v["signatures"][0]["sig"] = json!("");
    assert!(accept(&assemble(&manifest, &canonical(&v), &zip), &[publisher()]).is_err());
}

#[test]
fn only_the_listed_signers_sign_and_the_manifest_names_their_publisher() {
    let (m, _) = example("doctor", keys());
    let foreign = Pair::new();
    let manifest = canonical(&m);
    assert!(package::sign(&manifest, &foreign.signers()).is_err());
    assert!(package::sign(&manifest, &[&keys().slh, &keys().ml]).is_err());
    assert!(package::sign(&manifest, &[&keys().ml]).is_err());
    // Another publisher's id in a manifest signed with our keys.
    let (mut m, files) = example("doctor", keys());
    m["publisher"] = json!("somebody-else");
    let data = build(&m, &files, keys());
    assert_eq!(accept(&data, &[publisher()]).unwrap_err().kind, Kind::Publisher);
    // The message signed is DSSE with the manifest type, nothing else.
    let parts = parts(&valid("doctor"));
    let v: Value = serde_json::from_slice(&parts.1).unwrap();
    use base64::Engine as _;
    let sig = base64::engine::general_purpose::STANDARD.decode(v["signatures"][0]["sig"].as_str().unwrap()).unwrap();
    let key = keys().ml.public_key_bytes();
    assert!(koval_provenance::keys::verify(Algorithm::MlDsa87, key, &pae(PAYLOAD_TYPE, &parts.0), &sig));
    assert!(!koval_provenance::keys::verify(Algorithm::MlDsa87, key, &parts.0, &sig));
}

#[test]
fn key_states_and_two_publishers() {
    let data = valid("doctor");
    let folder = Folder::new();
    let open = |p: &[Publisher], purpose| open_with(&folder, &data, p, purpose).map(drop).map_err(|e| e.kind);
    assert_eq!(open(&[], Purpose::Import), Err(Kind::Publisher));
    for (status, import, authorized) in [("active", true, true), ("retired", false, true), ("revoked", false, false), ("suspended", false, false)] {
        for i in 0..2 {
            let mut p = publisher();
            p.keys[i].status = status.into();
            assert_eq!(open(std::slice::from_ref(&p), Purpose::Import).is_ok(), import, "{status}");
            assert_eq!(open(std::slice::from_ref(&p), Purpose::Authorized).is_ok(), authorized, "{status}");
        }
    }
    // The strictest status wins, also from another file and without key bytes.
    let mut revoker = Pair::new().publisher("other");
    revoker.keys.push(PublicKey { keyid: keys().slh.keyid().into(), alg: String::new(), public_key: String::new(), status: "revoked".into(), created: None });
    revoker.check().unwrap();
    assert_eq!(open(&[publisher(), revoker], Purpose::Authorized), Err(Kind::Publisher));
    // Two publishers, one key each: no publisher holds both.
    let mut a = publisher();
    a.keys.remove(1);
    let mut b = keys().publisher("other");
    b.keys.remove(0);
    assert_eq!(open(&[a, b], Purpose::Import), Err(Kind::Publisher));
    assert_eq!(open(&[publisher(), keys().publisher("copycat")], Purpose::Import), Err(Kind::Publisher));
}

#[test]
fn a_publisher_file_holds_only_its_two_kinds_of_keys() {
    let p = publisher();
    let text = serde_json::to_vec_pretty(&p).unwrap();
    assert_eq!(Publisher::parse(&text).unwrap(), p);
    let broken = |f: &dyn Fn(&mut Value)| {
        let mut v = serde_json::to_value(&p).unwrap();
        f(&mut v);
        assert!(Publisher::parse(&serde_json::to_vec(&v).unwrap()).is_err(), "{v}");
    };
    broken(&|v| v["role"] = json!("admin"));
    broken(&|v| v["id"] = json!("A B"));
    broken(&|v| v["name"] = json!("x\u{202e}"));
    broken(&|v| v["keys"] = json!([]));
    broken(&|v| v["keys"][0]["alg"] = json!("Ed25519"));
    broken(&|v| v["keys"][0]["publicKey"] = json!("AAAA"));
    broken(&|v| v["keys"][0]["keyid"] = v["keys"][1]["keyid"].clone());
    broken(&|v| {
        let k = v["keys"][0].clone();
        v["keys"] = Value::Array(vec![k; 33]);
    });
    assert!(Publisher::parse(&vec![b'['; 1 << 20]).is_err());
}

#[test]
fn a_renewal_is_signed_with_both_old_keys() {
    let old = publisher();
    let next = Pair::new();
    let mut new = next.publisher("koval-project");
    new.counter = 2;
    let mut retired = old.keys.clone();
    retired.iter_mut().for_each(|k| k.status = "retired".into());
    new.keys.extend(retired);
    let signed = new.sign_renewal(&keys().signers()).unwrap();
    assert_eq!(old.renewal(&signed).unwrap(), new);
    // Not newer, not the same id, not by the old keys, not by both.
    assert!(new.renewal(&signed).is_err());
    let mut other = new.clone();
    other.id = "other".into();
    assert!(old.renewal(&other.sign_renewal(&keys().signers()).unwrap()).is_err());
    assert!(old.renewal(&new.sign_renewal(&next.signers()).unwrap()).is_err());
    let half: [&dyn Signer; 2] = [&keys().ml, &next.slh];
    assert!(old.renewal(&new.sign_renewal(&half).unwrap()).is_err());
    assert!(old.renewal(&new.sign_renewal(&[&keys().ml]).unwrap()).is_err());
    assert!(old.renewal(b"{}").is_err());
    // After a theft the old keys prove nothing.
    let mut stolen = old.clone();
    stolen.keys[0].status = "revoked".into();
    assert!(stolen.renewal(&signed).is_err());
    // A renewal does not bring a key back.
    let mut was = new.clone();
    was.counter = 2;
    let mut back = was.clone();
    back.counter = 3;
    back.keys.iter_mut().for_each(|k| k.status = "active".into());
    assert!(was.renewal(&back.sign_renewal(&next.signers()).unwrap()).is_err());
    back.keys.truncate(2);
    assert!(was.renewal(&back.sign_renewal(&next.signers()).unwrap()).is_err(), "nor forget it");
}
