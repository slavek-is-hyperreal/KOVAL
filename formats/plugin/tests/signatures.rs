//! Signatures, publisher files, key states and renewal.

mod common;

use common::*;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package::{self, PAYLOAD_TYPE};
use koval_plugin_format::publisher::{Publisher, Publishers, Purpose};
use koval_plugin_format::Kind;
use koval_provenance::dsse::pae;
use koval_provenance::keys::{Algorithm, PublicKey, Signer};
use serde_json::{json, Value};

fn publisher() -> Draft {
    keys().publisher("koval-project")
}

/// A renewal of `old`, as a set takes it.
fn renew(old: &Draft, signed: &[u8]) -> koval_plugin_format::Result<Publisher> {
    set_of(std::slice::from_ref(old))?.renew(&old.id, signed).cloned()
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
    let digest = Manifest::digest(&parts(&data).0);
    let folder = Folder::new();
    let try_open = |p: &[Draft], authorized: bool| {
        let purpose = if authorized { Purpose::Authorized(&digest) } else { Purpose::Import };
        let p_file = folder.file("s.kovalplugin", &data);
        open(&p_file, p, purpose).map(drop).map_err(|e| e.kind)
    };
    assert_eq!(try_open(&[], false), Err(Kind::Publisher));
    for (status, import, authorized) in [("active", true, true), ("retired", false, true), ("revoked", false, false), ("suspended", false, false)] {
        for i in 0..2 {
            let mut p = publisher();
            p.keys[i].status = status.into();
            assert_eq!(try_open(std::slice::from_ref(&p), false).is_ok(), import, "{status}");
            assert_eq!(try_open(std::slice::from_ref(&p), true).is_ok(), authorized, "{status}");
        }
    }
    // A publisher's file speaks about its own keys only: another cannot revoke
    // or block them.
    let mut revoker = Pair::new().publisher("other");
    revoker.keys.push(PublicKey { keyid: keys().slh.keyid().into(), alg: String::new(), public_key: String::new(), status: "revoked".into(), created: None });
    revoker.check().unwrap();
    // Two publishers, one key each: no publisher holds both.
    let mut a = publisher();
    a.keys.remove(1);
    let mut b = keys().publisher("other");
    b.keys.remove(0);
    assert_eq!(try_open(&[a, b], false), Err(Kind::Publisher));
    // And no such file is taken in the first place.
    let mut set = Publishers::new();
    set.add(checked(&publisher()).unwrap()).unwrap();
    assert!(set.add(checked(&keys().publisher("copycat")).unwrap()).is_err(), "a key of another");
    assert!(set.add(checked(&revoker).unwrap()).is_err(), "not even to forbid it");
    assert!(set.add(checked(&Pair::new().publisher("koval-project")).unwrap()).is_err(), "an id twice");
    let other = Pair::new();
    set.add(checked(&other.publisher("other")).unwrap()).unwrap();
    let mut new = other.publisher("other");
    new.counter = 2;
    new.keys.extend(publisher().keys);
    assert!(set.renew("other", &new.sign_renewal(&other.signers()).unwrap()).is_err(), "brought by a renewal");
    new.keys.truncate(2);
    set.renew("other", &new.sign_renewal(&other.signers()).unwrap()).unwrap();
    assert_eq!(set.list().len(), 2);
}

#[test]
fn an_authorized_package_is_named_by_its_digest() {
    let folder = Folder::new();
    let data = valid("doctor");
    let digest = Manifest::digest(&parts(&data).0);
    let path = folder.file("p.kovalplugin", &data);
    let open = |digest: &str| open(&path, &[publisher()], Purpose::Authorized(digest)).map(drop).map_err(|e| e.kind);
    assert_eq!(open(&digest), Ok(()));
    assert_eq!(open(&Manifest::digest(&parts(&valid("c")).0)), Err(Kind::NotAuthorized));
    assert_eq!(open(""), Err(Kind::NotAuthorized));
}

#[test]
fn a_publisher_file_holds_only_its_two_kinds_of_keys() {
    let p = publisher();
    let text = serde_json::to_vec_pretty(&p).unwrap();
    assert_eq!(Publisher::parse(&text).unwrap(), checked(&p).unwrap());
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
    assert_eq!(renew(&old, &signed).unwrap(), checked(&new).unwrap());
    // Not newer, not the same id, not by the old keys, not by both.
    assert!(renew(&new, &signed).is_err());
    let mut other = new.clone();
    other.id = "other".into();
    assert!(renew(&old, &other.sign_renewal(&keys().signers()).unwrap()).is_err());
    assert!(renew(&old, &new.sign_renewal(&next.signers()).unwrap()).is_err());
    let half: [&dyn Signer; 2] = [&keys().ml, &next.slh];
    assert!(renew(&old, &new.sign_renewal(&half).unwrap()).is_err());
    assert!(renew(&old, &new.sign_renewal(&[&keys().ml]).unwrap()).is_err());
    assert!(renew(&old, b"{}").is_err());
    // After a theft the old keys prove nothing.
    let mut stolen = old.clone();
    stolen.keys[0].status = "revoked".into();
    assert!(renew(&stolen, &signed).is_err());
    // A renewal does not bring a key back.
    let mut was = new.clone();
    was.counter = 2;
    let mut back = was.clone();
    back.counter = 3;
    back.keys.iter_mut().for_each(|k| k.status = "active".into());
    assert!(renew(&was, &back.sign_renewal(&next.signers()).unwrap()).is_err());
}

/// Otherwise a publisher could not change keys any more once the file is full.
#[test]
fn a_renewal_may_leave_old_keys_out_and_they_are_revoked() {
    let old = publisher();
    let next = Pair::new();
    for status in ["retired", "revoked"] {
        let mut was = next.publisher("koval-project");
        was.keys.extend(old.keys.iter().cloned().map(|mut k| {
            k.status = status.into();
            k
        }));
        let mut set = set_of(std::slice::from_ref(&was)).unwrap();
        let mut short = next.publisher("koval-project");
        short.counter = was.counter + 1;
        set.renew("koval-project", &short.sign_renewal(&next.signers()).unwrap()).unwrap();
        assert_eq!(set.list()[0].keys.len(), 2);
        // Also after storing: the keys stay revoked, whoever names them.
        for mut set in [set.clone(), Publishers::from_bytes(&set.to_bytes().unwrap()).unwrap()] {
            for again in ["active", "retired"] {
                let mut back = short.clone();
                back.counter += 1;
                back.keys.extend(old.keys.iter().cloned().map(|mut k| {
                    k.status = again.into();
                    k
                }));
                assert!(set.renew("koval-project", &back.sign_renewal(&next.signers()).unwrap()).is_err(), "{status} comes back as {again}");
                assert!(set.replace(checked(&back).unwrap()).is_err());
            }
        }
    }
}

/// A counter that leaves no room for a renewal is a mistake or a trap.
#[test]
fn a_new_file_leaves_room_for_later_counters() {
    let mut high = publisher();
    high.counter = 1 << 53;
    assert!(set_of(std::slice::from_ref(&high)).is_err(), "add");
    let mut set = set_of(&[publisher()]).unwrap();
    assert!(set.replace(checked(&high).unwrap()).is_err(), "replace");
    high.counter = 1 << 52;
    set.replace(checked(&high).unwrap()).unwrap();
    // A set stored by an earlier version, with such a counter, is still read.
    let stored = String::from_utf8(set.to_bytes().unwrap()).unwrap().replace(&(1u64 << 52).to_string(), &(1u64 << 53).to_string());
    Publishers::from_bytes(stored.as_bytes()).unwrap();
}

/// Raw text, since a `Value` cannot hold a name twice.
#[test]
fn a_publisher_file_and_its_renewal_are_read_in_one_form() {
    let p = publisher();
    let text = serde_json::to_string(&p).unwrap();
    Publisher::parse(text.as_bytes()).unwrap();
    for (from, to) in [
        ("\"status\":\"active\"", "\"status\":\"revoked\",\"status\":\"active\""),
        ("\"status\":\"active\"", "\"status\":\"active\",\"created\":null"),
        ("\"counter\":1", "\"counter\":1,\"counter\":1"),
    ] {
        assert!(text.contains(from));
        assert!(Publisher::parse(text.replacen(from, to, 1).as_bytes()).is_err(), "{to}");
    }
    let mut new = p.clone();
    new.counter = 2;
    let signed = String::from_utf8(new.sign_renewal(&keys().signers()).unwrap()).unwrap();
    renew(&p, signed.as_bytes()).unwrap();
    assert!(renew(&p, signed.replacen('{', "{\"note\":1,", 1).as_bytes()).is_err(), "an unknown field of the envelope");
}

#[test]
fn a_stolen_key_is_replaced_without_lifting_a_revocation() {
    let mut stolen = publisher();
    stolen.keys[0].status = "revoked".into();
    let mut set = set_of(std::slice::from_ref(&stolen)).unwrap();
    let next = Pair::new();
    // No signature of an old key: a person compared the new ids.
    let mut new = next.publisher("koval-project");
    new.counter = 2;
    let mut back = new.clone();
    back.keys.extend(publisher().keys);
    assert!(set.replace(checked(&back).unwrap()).is_err(), "the revocation is lifted");
    let mut old_counter = new.clone();
    old_counter.counter = 1;
    assert!(set.replace(checked(&old_counter).unwrap()).is_err());
    set.replace(checked(&new).unwrap()).unwrap();
    assert_eq!(set.list(), [checked(&new).unwrap()]);
    // The file left the old keys out; both stay revoked, also after storing.
    for mut set in [set.clone(), Publishers::from_bytes(&set.to_bytes().unwrap()).unwrap()] {
        back.counter = 3;
        assert!(set.replace(checked(&back).unwrap()).is_err(), "named as active again");
        set.remove("koval-project").unwrap();
        assert!(set.add(checked(&publisher()).unwrap()).is_err(), "nor after removal");
        assert!(set.add(checked(&next.publisher("koval-project")).unwrap()).is_err(), "removed keys are revoked");
        assert!(set.add(checked(&keys().publisher("other")).unwrap()).is_err(), "nor under another id");
        set.add(checked(&Pair::new().publisher("koval-project")).unwrap()).unwrap();
    }
    let mut unknown = Pair::new().publisher("nobody");
    unknown.counter = 9;
    assert!(set.replace(checked(&unknown).unwrap()).is_err());
    assert!(set.remove("nobody").is_err());
    assert!(Publishers::from_bytes(b"{}").is_err());
}

#[test]
fn a_stored_plugin_is_checked_against_todays_publishers() {
    let folder = Folder::new();
    let mut p = open_with(&folder, &valid("doctor"), &[publisher()], Purpose::Import).unwrap();
    let v = p.verify_files().unwrap();
    let mut set = set_of(&[publisher()]).unwrap();
    let check = |set: &Publishers, digest: &str| package::check_stored(v.manifest_bytes(), v.signatures(), set, digest).map(drop).map_err(|e| e.kind);
    assert_eq!(check(&set, v.digest()), Ok(()));
    assert_eq!(check(&set, "sha384:00"), Err(Kind::NotAuthorized));
    set.remove("koval-project").unwrap();
    assert_eq!(check(&set, v.digest()), Err(Kind::Publisher));
}
