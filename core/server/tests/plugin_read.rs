//! The process that reads one plugin package, as the server starts it.

use base64::Engine as _;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package;
use koval_plugin_format::publisher::{PublisherData, Publishers};
use koval_provenance::keys::{Algorithm, SecretKey, Signer};
use serde_json::{json, Value};
use sha2::{Digest, Sha384};
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

fn ask(request: &[u8], limits: &[&str]) -> (Option<i32>, Value) {
    // No core file, also where they are off already and only root raises that.
    let mut core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut core) }, 0);
    let core = format!("--core={}", core.rlim_max.min(1));
    let server = env!("CARGO_BIN_EXE_server");
    let mut child = Command::new("/usr/bin/prlimit")
        .args(limits)
        .arg(core)
        .args(["--", server, "__plugin-read"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(request);
    let out = child.wait_with_output().unwrap();
    (out.status.code(), serde_json::from_slice(&out.stdout).unwrap_or(Value::Null))
}

#[test]
fn the_server_binary_reads_a_package_in_a_process_of_its_own() {
    let dir = std::env::temp_dir().join(format!("koval_plugin_read_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (ml, slh) = (SecretKey::generate(Algorithm::MlDsa87).unwrap(), SecretKey::generate(Algorithm::SlhDsaSha2_256s).unwrap());
    let examples: Value = serde_json::from_str(include_str!("../../../formats/plugin/tests/samples/examples.json")).unwrap();
    let mut m = examples["manifests"]["doctor"].clone();
    m["signers"] = json!([{"alg": "ML-DSA-87", "keyid": ml.keyid()}, {"alg": "SLH-DSA-SHA2-256s", "keyid": slh.keyid()}]);
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for f in m["files"].as_array_mut().unwrap() {
        let path = f["path"].as_str().unwrap().to_string();
        let data = if path.ends_with(".po") { "msgid \"\"\nmsgstr \"Language: pl\\n\"\n".to_string() } else { format!("content of {path}\n") }.into_bytes();
        f["bytes"] = json!(data.len());
        f["sha384"] = json!(koval_provenance::hex(&Sha384::digest(&data)));
        files.insert(path, data);
    }
    let manifest = koval_provenance::jcs::canonicalize(&m).unwrap();
    let signers: [&dyn Signer; 2] = [&ml, &slh];
    let signatures = package::sign(&manifest, &signers).unwrap();
    let mut data = Vec::new();
    package::write(&mut data, &manifest, &signatures, |p| Ok(&files[p][..])).unwrap();
    std::fs::write(dir.join("doctor-0.1.0.kovalplugin"), &data).unwrap();

    let mut set = Publishers::new();
    let publisher = PublisherData { id: "koval-project".into(), name: "A".into(), counter: 1, keys: vec![ml.public_key("active", None), slh.public_key("active", None)] };
    set.add(publisher.to_checked().unwrap()).unwrap();
    let request = |dest: &str, name: &str| {
        let publishers = String::from_utf8(set.to_bytes().unwrap()).unwrap();
        serde_json::to_vec(&json!({"folder": dir, "name": name, "publishers": publishers, "dest": dir.join(dest), "here": [], "mend": [], "packages": 4, "bytes": 1 << 30, "reserve": 0})).unwrap()
    };
    let limits = ["--as=4294967296"];
    let (code, found) = ask(&request("one", "doctor-0.1.0.kovalplugin"), &limits);
    assert_eq!(code, Some(0));
    assert_eq!(found["Ok"]["digest"], json!(Manifest::digest(&manifest)));
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(found["Ok"]["manifest"].as_str().unwrap()).unwrap(), manifest);
    for (i, f) in m["files"].as_array().unwrap().iter().enumerate() {
        assert_eq!(std::fs::read(dir.join("one").join(i.to_string())).unwrap(), files[f["path"].as_str().unwrap()]);
    }

    let (code, refused) = ask(&request("two", "../x.kovalplugin"), &limits);
    assert_eq!((code, &refused["Err"]["refused"]), (Some(0), &json!("package")));
    // Files larger than the limit: no answer that could be taken for one.
    let (code, none) = ask(&request("three", "doctor-0.1.0.kovalplugin"), &["--fsize=5"]);
    assert!(code != Some(0) || none["Ok"].is_null(), "{code:?} {none}");
    let (code, none) = ask(b"nonsense", &limits);
    assert_eq!((code, none), (Some(2), Value::Null));
    std::fs::remove_dir_all(dir).unwrap();
}
