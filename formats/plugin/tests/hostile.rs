//! Further rules for packages and publisher files, each with a control: the
//! same change with a harmless value is taken.

mod common;

use common::*;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package::{self, Package};
use koval_plugin_format::publisher::{Publisher, Purpose};
use koval_plugin_format::{text, Result};
use koval_provenance::keys::{PublicKey, Signer};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

fn parse(name: &str, f: impl FnOnce(&mut Value)) -> Result<Manifest> {
    let mut m = examples()[name].clone();
    f(&mut m);
    Manifest::parse(&canonical(&m))
}

fn publisher() -> Draft {
    keys().publisher("koval-project")
}

/// Every value that is taken although it should not be.
fn none_taken(taken: Vec<String>) {
    assert!(taken.is_empty(), "accepted: {taken:#?}");
}

fn describe(m: &mut Value, path: &str, data: &[u8]) {
    use sha2::{Digest, Sha384};
    let f = m["files"].as_array_mut().unwrap().iter_mut().find(|f| f["path"] == path).unwrap();
    f["bytes"] = json!(data.len());
    f["sha384"] = json!(koval_provenance::hex(&Sha384::digest(data)));
}

/// Writes the doctor package with another content of one file. The writer
/// checks files as the reader does, and signatures for their form only.
fn write_with(path: &str, data: &[u8], f: impl FnOnce(&mut Value)) -> Result<()> {
    use base64::Engine as _;
    use koval_provenance::keys::Algorithm;
    let (mut m, mut files) = example("doctor", keys());
    describe(&mut m, path, data);
    files.insert(path.into(), data.to_vec());
    f(&mut m);
    let sig = |a: Algorithm, id: &str| json!({"alg": a.id(), "keyid": id, "sig": base64::engine::general_purpose::STANDARD.encode(vec![0u8; a.signature_len()])});
    let s = json!({"signatures": [sig(Algorithm::MlDsa87, keys().ml.keyid()), sig(Algorithm::SlhDsaSha2_256s, keys().slh.keyid())]});
    package::write(std::io::sink(), &canonical(&m), &canonical(&s), |p| Ok(&files[p][..]))
}

fn po(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut s = String::from("msgid \"\"\nmsgstr \"Language: pl\\n\"\n");
    for (id, text) in entries {
        s += &format!("\nmsgid \"{id}\"\nmsgstr \"{text}\"\n");
    }
    s.into_bytes()
}

// ---- manifest: names and actions ----

fn as_plugin(id: &str, action: &str) -> Result<Manifest> {
    parse("c", |m| {
        m["id"] = json!(id);
        m["api"]["actions"][0]["name"] = json!(action);
        m["api"]["routes"][0]["needs"] = json!([action]);
    })
}

#[test]
fn first_words_of_core_actions_are_reserved() {
    as_plugin("tools", "tools.x.read").unwrap();
    // The actions of the core (design, table of actions).
    let core = [
        "self.read", "job.read", "artifact.read", "pgo.read", "webhook.read", "account.read", "account.block", "plugin.read", "cache.purge", "pair.create",
        "pair.revoke", "computer.add", "audit.read", "policy.write", "rights.grant", "key.revoke", "data.purge",
    ];
    none_taken(core.iter().filter(|a| as_plugin(a.split('.').next().unwrap(), a).is_ok()).map(|a| a.to_string()).collect());
}

// ---- publisher files ----

#[test]
fn a_renewal_is_not_signed_with_retired_keys() {
    let now = Pair::new();
    let mut old = now.publisher("koval-project");
    old.keys.extend(publisher().keys);
    old.keys[2..].iter_mut().for_each(|k| k.status = "retired".into());
    let mut new = old.clone();
    new.counter = 2;
    new.keys.extend(Pair::new().publisher("x").keys);
    let renew = |by: &Pair| set_of(std::slice::from_ref(&old)).unwrap().renew("koval-project", &new.sign_renewal(&by.signers()).unwrap()).map(drop);
    renew(&now).unwrap();
    assert!(renew(keys()).is_err(), "both retired");
}

#[test]
fn a_key_entry_has_only_known_fields_and_a_status() {
    let p = serde_json::to_value(publisher()).unwrap();
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = p.clone();
        f(&mut v["keys"][0]);
        Publisher::parse(&serde_json::to_vec(&v).unwrap())
    };
    with(&|_| {}).unwrap();
    let mut taken = Vec::new();
    for (key, value) in [("Status", json!("revoked")), ("revoked", json!(true)), ("state", json!("revoked"))] {
        if with(&|k| k[key] = value.clone()).is_ok_and(|p| p.keys[0].status == "active") {
            taken.push(format!("active with {key}: {value}"));
        }
    }
    let without = with(&|k| {
        k.as_object_mut().unwrap().remove("status");
    });
    if without.is_ok_and(|p| p.keys[0].status == "active") {
        taken.push("active without a status".into());
    }
    none_taken(taken);
}

#[test]
fn every_text_of_a_publisher_file_is_clean() {
    let entry = |alg: &str, status: &str, created: Option<&str>| {
        let mut p = publisher();
        p.keys.push(PublicKey { keyid: "koval:x".into(), alg: alg.into(), public_key: String::new(), status: status.into(), created: created.map(Into::into) });
        Publisher::parse(&serde_json::to_vec(&p).unwrap())
    };
    entry("", "revoked", Some("2026-12-24T00:00:00Z")).unwrap();
    let mut taken = Vec::new();
    for bad in ["x\u{1b}[2J", "x\ny", "x\u{202e}"] {
        for (what, r) in [("alg", entry(bad, "revoked", None)), ("status", entry("", bad, None)), ("created", entry("", "revoked", Some(bad)))] {
            if r.is_ok() {
                taken.push(format!("{what}: {bad:?}"));
            }
        }
    }
    let mut p = publisher();
    p.name = "   ".into();
    if checked(&p).is_ok() {
        taken.push("a blank name".into());
    }
    none_taken(taken);
}

#[test]
fn a_publisher_id_belongs_to_one_publisher_file() {
    let folder = Folder::new();
    let data = valid("doctor");
    let other = Pair::new();
    open_with(&folder, &data, &[publisher(), other.publisher("other")], Purpose::Import).unwrap();
    // Two files with other keys and the same id: whose plugin is it?
    assert!(open_with(&folder, &data, &[other.publisher("koval-project"), publisher()], Purpose::Import).is_err());
}

#[test]
fn a_publisher_decides_only_about_its_own_keys() {
    let folder = Folder::new();
    let data = valid("doctor");
    let other = Pair::new();
    let before = other.publisher("other");
    let mut taken = Vec::new();
    for status in ["revoked", "active"] {
        let mut new = before.clone();
        new.counter = 2;
        for mut k in publisher().keys {
            k.status = status.into();
            new.keys.push(k);
        }
        // Signed properly by `other`, about keys of koval-project.
        let mut set = set_of(&[publisher(), before.clone()]).unwrap();
        let renewed = set.renew("other", &new.sign_renewal(&other.signers()).unwrap()).is_ok();
        let digest = Manifest::digest(&parts(&data).0);
        let path = folder.file("p.kovalplugin", &data);
        if renewed || Package::open(&path, set.list(), Purpose::Authorized(&digest)).is_err() {
            taken.push(format!("keys of another publisher listed as {status}"));
        }
    }
    none_taken(taken);
}

// ---- files of the package ----

#[test]
fn files_below_docs_and_lang_have_the_role_of_their_place() {
    let as_data = |path: &str, data: &[u8]| {
        write_with(path, data, |m| {
            let f = m["files"].as_array_mut().unwrap().iter_mut().find(|f| f["path"] == path).unwrap();
            f["role"] = json!("data");
            f.as_object_mut().unwrap().remove("lang");
        })
    };
    write_with("docs/pl.md", b"text\n", |_| {}).unwrap();
    write_with("docs/pl.md", b"\x1b[2Jtext\n", |_| {}).unwrap_err();
    let mut taken = Vec::new();
    for path in ["docs/pl.md", "lang/pl.po"] {
        if as_data(path, b"\x1b[2Jtext\n").is_ok() {
            taken.push(path.to_string());
        }
    }
    // The same through the reader, signed.
    let (mut m, mut files) = example("doctor", keys());
    let data = b"\x1b[2Jtext\n";
    describe(&mut m, "docs/pl.md", data);
    files.insert("docs/pl.md".into(), data.to_vec());
    let f = &mut m["files"].as_array_mut().unwrap()[1];
    assert_eq!(f["path"], "docs/pl.md");
    f["role"] = json!("data");
    f.as_object_mut().unwrap().remove("lang");
    let signed = std::panic::catch_unwind(|| build(&m, &files, keys()));
    if signed.is_ok_and(|d| accept(&d, &[publisher()]).is_ok()) {
        taken.push("docs/pl.md in a signed package".into());
    }
    none_taken(taken);
}

const WHY: &str = "Reads the finished program.";

#[test]
fn a_translation_is_not_blank() {
    write_with("lang/pl.po", &po(&[(WHY, "Czyta gotowy program.")]), |_| {}).unwrap();
    none_taken([" ", "\u{a0}", "\u{3000}"].iter().filter(|t| write_with("lang/pl.po", &po(&[(WHY, t)]), |_| {}).is_ok()).map(|t| format!("{t:?}")).collect());
}

#[test]
fn a_translation_is_not_endless() {
    let long = "a ".repeat(100_000);
    assert!(write_with("lang/pl.po", &po(&[(WHY, long.trim())]), |_| {}).is_err(), "200000 characters for a text of 27");
}

#[test]
fn a_text_is_translated_once() {
    let twice = po(&[(WHY, "Czyta gotowy program."), (WHY, "Nie robi nic.")]);
    assert!(write_with("lang/pl.po", &twice, |_| {}).is_err());
}

#[test]
fn a_translation_has_only_the_escapes_that_are_read() {
    write_with("lang/pl.po", &po(&[(WHY, r#"a \"b\" c\\d"#)]), |_| {}).unwrap();
    // gettext reads a control character here, KOVAL digits.
    let odd = [r"\033[2J", r"\x1b[2J", r"\r", r"\a"];
    none_taken(odd.iter().filter(|t| write_with("lang/pl.po", &po(&[(WHY, t)]), |_| {}).is_ok()).map(|t| t.to_string()).collect());
}

#[test]
fn the_file_name_is_that_of_the_plugin() {
    let folder = Folder::new();
    let data = valid("doctor");
    let open = |name: &str| {
        folder.file(name, &data);
        Package::open_in(&folder.0, name, &[publisher()], Purpose::Import)
    };
    open("doctor-0.1.0.kovalplugin").unwrap();
    none_taken(["c-0.1.0.kovalplugin", "doctor-9.0.0.kovalplugin"].iter().filter(|n| open(n).is_ok()).map(|n| n.to_string()).collect());
}

// ---- texts ----

#[test]
fn every_invisible_format_character_is_forbidden() {
    assert!(text::is_line("Zażółć 漢字 عربي"));
    let chars = ['\u{1BCA0}', '\u{1BCA3}', '\u{16FE4}', '\u{13430}', '\u{1D159}'];
    none_taken(chars.iter().filter(|c| text::is_line(&format!("a{c}b"))).map(|c| format!("U+{:04X}", u32::from(*c))).collect());
}

#[test]
fn a_text_cannot_be_padded_into_a_second_line() {
    let summary = |gap: &str| parse("doctor", |m| m["summary"] = json!(format!("Reads.{gap}Publisher: koval-project")));
    summary(" ").unwrap();
    let mut taken = Vec::new();
    for c in [' ', '\u{a0}', '\u{2003}', '\u{3000}'] {
        if summary(&c.to_string().repeat(120)).is_ok() {
            taken.push(format!("120 x U+{:04X}", u32::from(c)));
        }
    }
    if summary(&"\u{0335}".repeat(120)).is_ok() {
        taken.push("120 combining marks on one letter".into());
    }
    none_taken(taken);
}

// ---- what the consent page shows ----

#[test]
fn the_address_of_a_renderer_shows_its_real_server() {
    let at = |s: &str| parse("doctor", |m| m["renderers"][0]["plugin"]["where"] = json!(s));
    at("https://plugins.example.org/doctor-view").unwrap();
    let odd = ["https://github.com@other.example/x", "https://github.com:443@other.example/", "https:///x", "https://github.com\\@other.example/"];
    none_taken(odd.iter().filter(|s| at(s).is_ok()).map(|s| s.to_string()).collect());
}

#[test]
fn a_secret_goes_to_one_server() {
    let r = parse("chat-notifier", |m| m["sends_to"][1]["secret_header"] = json!({"name": "Authorization", "setting": "chat_token"}));
    assert!(r.is_err(), "one secret for two servers");
}

#[test]
fn a_destination_is_described_once() {
    let r = parse("chat-notifier", |m| {
        let mut again = m["sends_to"][0].clone();
        again["data"] = json!("Nothing.");
        m["sends_to"].as_array_mut().unwrap().push(again);
    });
    assert!(r.is_err(), "the same server, method and path with two descriptions");
}

#[test]
fn a_compiler_pass_says_which_builds_it_changes() {
    parse("swarog", |_| {}).unwrap();
    let r = parse("swarog", |m| {
        m["permissions"].as_array_mut().unwrap().retain(|p| !p["name"].as_str().unwrap().starts_with("change.build:"));
    });
    assert!(r.is_err(), "a pass that seems to change nothing");
}

#[test]
fn a_question_about_a_job_asks_for_the_job() {
    let r = parse("doctor", |m| {
        m["function"]["questions"]["report"].as_object_mut().unwrap().remove("inputs");
    });
    assert!(r.is_err(), "the route has {{job}}, the question does not ask for it");
}

#[test]
fn an_input_and_a_filter_have_two_names() {
    let r = parse("doctor", |m| m["function"]["questions"]["findings"]["inputs"]["guard"] = json!({"type": "text"}));
    assert!(r.is_err(), "one option of the command line, two meanings");
}

#[test]
fn a_fixed_path_is_not_also_a_parameter() {
    let r = parse("doctor", |m| {
        let latest = json!({"id": "latest", "method": "POST", "path": "/check/latest", "answer": "run", "needs": ["doctor.check.run"]});
        m["api"]["routes"].as_array_mut().unwrap().push(latest);
    });
    assert!(r.is_err(), "/check/latest is also /check/{{job}}, there without the check of the job");
}

#[test]
fn a_time_is_a_day_of_the_calendar() {
    let at = |s: &str| parse("doctor", |m| m["created"] = json!(s));
    at("2028-02-29T00:00:00Z").unwrap();
    none_taken(["2026-02-31T00:00:00Z", "2026-02-29T00:00:00Z", "2026-04-31T00:00:00Z"].iter().filter(|s| at(s).is_ok()).map(|s| s.to_string()).collect());
}

// ---- types ----

trait Fallback {
    const RAW: bool = false;
}
struct Probe<T>(std::marker::PhantomData<T>);
impl<T> Fallback for Probe<T> {}
#[allow(dead_code)]
impl<T: DeserializeOwned> Probe<T> {
    const RAW: bool = true;
}

#[test]
fn checked_types_come_only_from_their_checks() {
    const { assert!(Probe::<Value>::RAW && !Probe::<Package>::RAW) };
    let raw = [("Manifest", Probe::<Manifest>::RAW), ("Publisher", Probe::<Publisher>::RAW)];
    none_taken(raw.iter().filter(|r| r.1).map(|r| format!("{} from serde, no rule checked", r.0)).collect());
}
