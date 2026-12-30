//! The four examples, the sheet and the manifest rules.

mod common;

use common::*;
use koval_plugin_format::manifest::{Manifest, PluginKind, CORE_ACTIONS, RESERVED_IDS};
use koval_plugin_format::package;
use koval_plugin_format::publisher::Purpose;
use koval_plugin_format::{text, Kind};
use serde_json::{json, Value};

const NAMES: [&str; 4] = ["c", "swarog", "doctor", "chat-notifier"];

fn parse(m: &Value) -> koval_plugin_format::Result<Manifest> {
    Manifest::parse(&canonical(m))
}

/// The example `name` changed by `f` must be refused.
fn refused(name: &str, what: &str, f: impl FnOnce(&mut Value)) {
    let mut m = examples()[name].clone();
    f(&mut m);
    match parse(&m) {
        Err(e) => assert_eq!(e.kind, Kind::Manifest, "{what}: {e}"),
        Ok(_) => panic!("accepted: {what}"),
    }
}

fn accepted(name: &str, f: impl FnOnce(&mut Value)) {
    let mut m = examples()[name].clone();
    f(&mut m);
    parse(&m).unwrap_or_else(|e| panic!("{name}: {e}"));
}

fn remove(v: &mut Value, key: &str) {
    v.as_object_mut().unwrap().remove(key);
}

fn push(v: &mut Value, item: Value) {
    v.as_array_mut().unwrap().push(item);
}

fn file(path: &str, role: &str) -> Value {
    json!({"path": path, "role": role, "bytes": 1, "sha384": "0".repeat(96)})
}

#[test]
fn the_four_examples_pass_as_written() {
    let kinds = [PluginKind::Language, PluginKind::CompilerPass, PluginKind::Scanner, PluginKind::Notifier];
    for (name, kind) in NAMES.iter().zip(kinds) {
        let m = parse(&examples()[*name]).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(m.kind, kind);
        assert_eq!(m.to_bytes().unwrap(), canonical(&examples()[*name]), "{name}: one form");
    }
}

#[test]
fn the_four_examples_as_packages_pass_and_extract_under_numbers() {
    for name in NAMES {
        let (m, files) = example(name, keys());
        let data = build(&m, &files, keys());
        let publisher = keys().publisher(m["publisher"].as_str().unwrap());
        let folder = Folder::new();
        let path = folder.file("x.kovalplugin", &data);
        let mut p = open(&path, &[publisher], Purpose::Import).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(p.digest(), Manifest::digest(&canonical(&m)));
        assert_eq!(p.unpacked_bytes(), files.values().map(|f| f.len() as u64).sum::<u64>());
        let dest = folder.0.join("out");
        let verified = p.extract(&dest).unwrap();
        assert_eq!(verified.digest(), Manifest::digest(&canonical(&m)));
        let out = verified.files();
        assert_eq!(out.len(), files.len());
        for (i, e) in out.iter().enumerate() {
            assert_eq!(e.stored, i.to_string());
            assert_eq!(std::fs::read(dest.join(&e.stored)).unwrap(), files[&e.entry.path]);
        }
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), files.len());
        // Again into the same folder: nothing is overwritten.
        assert!(p.extract(&dest).is_err());
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), files.len());
    }
}

#[test]
fn the_same_files_give_the_same_zip() {
    let (m, files) = example("c", keys());
    let a = parts(&build(&m, &files, keys())).2;
    let b = parts(&build(&m, &files, keys())).2;
    assert_eq!(a, b);
}

#[test]
fn known_tools_read_the_zip() {
    // The end record and the offsets agree with each other.
    let zip = parts(&valid("doctor")).2;
    let end = &zip[zip.len() - 22..];
    assert_eq!(&end[..4], b"PK\x05\x06");
    let cd = u32::from_le_bytes(end[16..20].try_into().unwrap()) as usize;
    assert_eq!(&zip[cd..cd + 4], b"PK\x01\x02");
}

#[test]
fn a_field_of_another_kind_is_refused() {
    let parts = ["language", "provides", "scanner", "settings"];
    let source = [("c", "language"), ("swarog", "provides"), ("doctor", "scanner"), ("chat-notifier", "settings")];
    for name in NAMES {
        for (part, (from, own)) in parts.iter().zip(source) {
            assert_eq!(*part, own);
            if from != name {
                let v = examples()[from][own].clone();
                refused(name, &format!("{own} in {name}"), |m| m[own] = v);
            } else {
                refused(name, &format!("{name} without {own}"), |m| remove(m, own));
            }
        }
    }
    for field in ["entry", "commands", "resources"] {
        let v = examples()["c"][field].clone();
        refused("swarog", field, |m| m[field] = v);
        for name in ["c", "doctor", "chat-notifier"] {
            refused(name, field, |m| remove(m, field));
        }
    }
    refused("c", "scan in a language", |m| m["commands"] = json!(["build", "scan"]));
    refused("doctor", "build in a scanner", |m| m["commands"] = json!(["build"]));
    accepted("doctor", |m| {
        m["commands"] = json!(["scan"]);
        m["api"]["routes"].as_array_mut().unwrap().pop();
        m["function"]["actions"] = json!({});
    });
    refused("doctor", "run without answer", |m| m["commands"] = json!(["scan"]));
    refused("c", "a drive file in a language", |m| push(&mut m["files"], file("x.squashfs", "drive")));
    let drives = |n: usize| move |m: &mut Value| (0..n).for_each(|i| push(&mut m["files"], file(&format!("z{i:02}.squashfs"), "drive")));
    refused("swarog", "more drives than there are LLVMs", drives(16));
    let mut most = examples()["swarog"].clone();
    drives(15)(&mut most);
    parse(&most).unwrap();
    refused("swarog", "a root image in a pass", |m| push(&mut m["files"], file("rootfs.squashfs", "rootfs")));
}

#[test]
fn unknown_fields_and_other_forms_are_refused() {
    for name in NAMES {
        refused(name, "unknown field", |m| m["colour"] = json!("red"));
        refused(name, "schema is gone", |m| m["schema"] = json!(1));
    }
    refused("c", "deep unknown field", |m| m["api"]["routes"][0]["cache"] = json!(true));
    refused("doctor", "unknown part of an action", |m| m["function"]["actions"]["check"]["confirm"] = json!(true));
    refused("c", "unknown field type", |m| m["function"]["things"]["tool"]["fields"]["name"]["type"] = json!("picture"));
    refused("c", "null", |m| m["renderers"] = Value::Null);
    refused("c", "a list where an object stands", |m| m["resources"] = json!([2048, 3600]));
    refused("c", "format 2", |m| m["format"] = json!(2));
    refused("c", "protocol 1", |m| m["protocol"] = json!(1));
    refused("c", "function 1", |m| m["function"]["version"] = json!(1));
    refused("c", "empty function", |m| {
        m["function"] = json!({"version": 0, "things": {}, "questions": {}, "actions": {}});
    });
    let good = canonical(&examples()["c"]);
    let text = String::from_utf8(good.clone()).unwrap();
    for broken in [
        format!("{text} "),
        text.replacen("{", "{ ", 1),
        // A number that is not whole.
        text.replacen("\"min_memory_mib\":2048", "\"min_memory_mib\":2048.0", 1),
        // A name twice: the second would win in many readers.
        text.replacen("\"id\":\"c\"", "\"id\":\"c\",\"id\":\"c\"", 1),
        format!("{}{}", "[".repeat(100_000), "]".repeat(100_000)),
    ] {
        assert!(Manifest::parse(broken.as_bytes()).is_err());
    }
    assert!(Manifest::parse(&[b' '; (1 << 20) + 1]).is_err());
    assert!(Manifest::parse(&good[..good.len() - 1]).is_err());
}

#[test]
fn only_a_notifier_sends_and_permissions_fit_the_kind() {
    let send = json!({"name": "send", "why": "x"});
    for name in ["c", "swarog", "doctor"] {
        refused(name, "send", |m| push(&mut m["permissions"], send.clone()));
        let servers = examples()["chat-notifier"]["sends_to"].clone();
        refused(name, "sends_to", |m| m["sends_to"] = servers);
    }
    refused("chat-notifier", "source.read", |m| push(&mut m["permissions"], json!({"name": "source.read", "why": "x"})));
    refused("chat-notifier", "servers without send", |m| {
        m["permissions"].as_array_mut().unwrap().pop();
    });
    refused("c", "twice", |m| push(&mut m["permissions"], json!({"name": "source.read", "why": "x"})));
    refused("c", "no reason", |m| m["permissions"][0]["why"] = json!(" "));
    refused("c", "hardware without versions", |m| remove(m, "hardware_profile_versions"));
    refused("chat-notifier", "versions without hardware", |m| m["hardware_profile_versions"] = json!(["0"]));
}

#[test]
fn servers_are_exact_names_and_plain_paths() {
    for host in ["*.example.org", "192.168.1.1", "10.0.0.0x1", "2130706433", "[::1]", "localhost", "a.example.org.", "A.example.org", "example.org:80", "a b.example.org"] {
        refused("chat-notifier", host, |m| m["sends_to"][0]["host"] = json!(host));
    }
    for path in ["api", "/api/../x", "/a/./b", "//x", "/a%2f", "/a?x", "/a#x", "/a@b", "/a\\b"] {
        refused("chat-notifier", path, |m| m["sends_to"][0]["path_prefix"] = json!(path));
    }
    for header in ["Host", "content-length", "X Y", "X:Y"] {
        refused("chat-notifier", header, |m| m["sends_to"][0]["secret_header"]["name"] = json!(header));
    }
    refused("chat-notifier", "secret from a host setting", |m| m["sends_to"][0]["secret_header"]["setting"] = json!("own_server"));
    refused("chat-notifier", "host from a secret", |m| m["sends_to"][1]["host_from_setting"] = json!("chat_token"));
    refused("chat-notifier", "host twice", |m| m["sends_to"][1]["host"] = json!("a.example.org"));
    refused("chat-notifier", "no host", |m| remove(&mut m["sends_to"][1], "host_from_setting"));
}

#[test]
fn routes_and_actions_stay_inside_the_plugin() {
    refused("c", "no action", |m| m["api"]["routes"][0]["needs"] = json!([]));
    refused("c", "core action", |m| {
        m["api"]["actions"][0]["name"] = json!("job.read");
        m["api"]["routes"][0]["needs"] = json!(["job.read"]);
    });
    refused("c", "undeclared action", |m| m["api"]["routes"][0]["needs"] = json!(["c.other"]));
    refused("c", "file not in the package", |m| m["api"]["routes"][0]["file"] = json!("data/x.json"));
    refused("c", "file that is not data", |m| m["api"]["routes"][0]["file"] = json!("docs/en.md"));
    refused("c", "a file route is global", |m| m["api"]["actions"][0]["scope"] = json!("own"));
    for path in ["/a/../b", "a", "/", "/A", "/{x}", "/a//b"] {
        refused("c", path, |m| m["api"]["routes"][0]["path"] = json!(path));
    }
    refused("doctor", "job route without job_access", |m| remove(&mut m["api"]["routes"][0], "job_access"));
    refused("doctor", "global action on a job", |m| m["api"]["actions"][0]["scope"] = json!("global"));
    refused("doctor", "foreign job action", |m| m["api"]["routes"][0]["job_access"]["action"] = json!("job.cancel"));
    refused("doctor", "artifact.read without the permission", |m| {
        m["permissions"].as_array_mut().unwrap().remove(0);
    });
    refused("doctor", "raised limit", |m| m["api"]["routes"][2]["limits"]["answer_kib"] = json!(1025));
    refused("doctor", "same place twice", |m| {
        let mut r = m["api"]["routes"][0].clone();
        r["id"] = json!("again");
        push(&mut m["api"]["routes"], r);
    });
}

#[test]
fn bad_and_reserved_names_are_refused() {
    let mut reserved = RESERVED_IDS.to_vec();
    reserved.extend(CORE_ACTIONS.iter().map(|a| a.split('.').next().unwrap()));
    reserved.extend(["", "C", "c.d", "-c", "1c", "c_d", "żółw", "a/b"]);
    for id in reserved {
        let mut m = examples()["c"].clone();
        m["id"] = json!(id);
        assert!(parse(&m).is_err(), "{id}");
    }
    let long = "a".repeat(65);
    let bad_paths = [
        "", ".", "..", "../x", "a/../b", "/etc/passwd", "a//b", "a/", ".hidden", "-x", "_x", "A", "a b", "a\\b", "a:b", "ą", "a\u{0}", "a/b/c/d/e/f/g/h/i", &long,
    ];
    for path in bad_paths {
        refused("swarog", path, |m| {
            m["files"][0]["path"] = json!(path);
            m["api"]["routes"][0]["file"] = json!(path);
        });
    }
    refused("c", "unsorted", |m| m["files"].as_array_mut().unwrap().swap(0, 1));
    refused("c", "twice", |m| {
        let f = m["files"][0].clone();
        m["files"].as_array_mut().unwrap().insert(0, f);
    });
    refused("c", "a file and its folder", |m| m["files"].as_array_mut().unwrap().insert(0, file("data", "data")));
    refused("c", "no English documentation", |m| {
        m["files"].as_array_mut().unwrap().remove(1);
    });
    refused("c", "too large", |m| m["files"][4]["bytes"] = json!((2u64 << 30) - 10));
    refused("c", "huge", |m| m["files"][4]["bytes"] = json!(1u64 << 53));
    refused("c", "too many", |m| {
        let many: Vec<Value> = (0..1025).map(|i| file(&format!("z/{i:05}"), "data")).collect();
        m["files"].as_array_mut().unwrap().extend(many);
    });
    refused("c", "digest in capitals", |m| m["files"][0]["sha384"] = json!("A".repeat(96)));
}

#[test]
fn escape_direction_and_invisible_characters_are_refused_everywhere() {
    for c in ['\u{1b}', '\u{0}', '\n', '\u{7f}', '\u{9b}', '\u{202e}', '\u{2066}', '\u{200b}', '\u{200f}', '\u{feff}', '\u{ad}', '\u{e0041}', '\u{fe0f}', '\u{3164}', '\u{e000}', '\u{f8ff}', '\u{f0000}', '\u{10fffd}'] {
        let bad = format!("a{c}b");
        refused("c", "name", |m| m["name"] = json!(bad));
        refused("c", "why", |m| m["permissions"][0]["why"] = json!(bad));
        refused("c", "a text of the description", |m| m["function"]["things"]["tool"]["plural"] = json!(bad));
        refused("c", "a key", |m| m["language"]["options"][&bad] = json!({"type": "strings", "max_items": 1}));
        assert!(!text::clean_line(&bad, 10).contains(c));
    }
    assert_eq!(text::clean_line("\u{1b}[31mred\u{202e}\n", 100), "\u{FFFD}[31mred\u{FFFD} ");
    assert_eq!(text::clean_block("a\n\tb\r", 100), "a\n\tb ");
    assert_eq!(text::clean_line("zażółć – „gęślą” 𝔸", 100), "zażółć – „gęślą” 𝔸");
}

/// A package whose documentation or translation holds `data`.
fn with_file(path: &str, data: &[u8]) -> koval_plugin_format::Result<()> {
    use sha2::{Digest, Sha384};
    let (mut m, mut files) = example("c", keys());
    for f in m["files"].as_array_mut().unwrap() {
        if f["path"] == path {
            f["bytes"] = json!(data.len());
            f["sha384"] = json!(koval_provenance::hex(&Sha384::digest(data)));
        }
    }
    files.insert(path.into(), data.to_vec());
    let manifest = canonical(&m);
    let signatures = package::sign(&manifest, &keys().signers())?;
    let mut out = Vec::new();
    package::write(&mut out, &manifest, &signatures, |p| Ok(&files[p][..]))
}

#[test]
fn documentation_and_translations_are_clean_texts() {
    with_file("docs/en.md", b"# Fine\n\ttab\n").unwrap();
    for (path, data) in [
        ("docs/en.md", &b""[..]),
        ("docs/en.md", b"  \n"),
        ("docs/en.md", b"\x1b[2J"),
        ("docs/en.md", "a\u{202e}b".as_bytes()),
        ("docs/en.md", b"\xff"),
        ("docs/pl.md", b"a\r\n"),
        ("lang/pl.po", "msgid \"a\"\nmsgstr \"b\u{200b}\"\n".as_bytes()),
        // A line end that the English text does not have.
        ("lang/pl.po", b"msgid \"a\"\nmsgstr \"b\\nc\"\n"),
    ] {
        let e = with_file(path, data).expect_err(path);
        assert_eq!(e.kind, Kind::Content, "{e}");
    }
}

/// The reader checks the content too, not only the writer.
#[test]
fn a_reader_refuses_content_a_writer_would_not_make() {
    use sha2::{Digest, Sha384};
    let (mut m, mut files) = example("c", keys());
    let bad = b"\x1b]0;x\x07".to_vec();
    let good = files["docs/en.md"].clone();
    for f in m["files"].as_array_mut().unwrap() {
        if f["path"] == "docs/en.md" {
            f["bytes"] = json!(bad.len());
            f["sha384"] = json!(koval_provenance::hex(&Sha384::digest(&bad)));
        }
    }
    files.insert("docs/en.md".into(), bad.clone());
    // Put the zip together by hand.
    let manifest = canonical(&m);
    let signatures = package::sign(&manifest, &keys().signers()).unwrap();
    let zip = zip_of(&files);
    let data = assemble(&manifest, &signatures, &zip);
    let publisher = keys().publisher("koval-project");
    let folder = Folder::new();
    let mut p = open_with(&folder, &data, &[publisher], Purpose::Import).unwrap();
    let dest = folder.0.join("out");
    assert_eq!(p.extract(&dest).unwrap_err().kind, Kind::Content);
    assert!(!dest.exists(), "a refused package leaves nothing");
    assert_ne!(good, bad);
}

#[test]
fn only_a_plain_file_of_the_import_folder_is_opened() {
    let data = valid("doctor");
    let publishers = [keys().publisher("koval-project")];
    let folder = Folder::new();
    folder.file("doctor-0.1.0.kovalplugin", &data);
    open_in(&folder.0, "doctor-0.1.0.kovalplugin", &publishers, Purpose::Import).unwrap();
    for name in ["../doctor-0.1.0.kovalplugin", "a/b.kovalplugin", ".x.kovalplugin", "doctor-0.1.0.zip", ""] {
        assert!(open_in(&folder.0, name, &publishers, Purpose::Import).is_err(), "{name}");
    }
    std::os::unix::fs::symlink(folder.0.join("doctor-0.1.0.kovalplugin"), folder.0.join("link.kovalplugin")).unwrap();
    assert_eq!(open_in(&folder.0, "link.kovalplugin", &publishers, Purpose::Import).unwrap_err().kind, Kind::Io);
    std::fs::create_dir(folder.0.join("dir.kovalplugin")).unwrap();
    assert!(open_in(&folder.0, "dir.kovalplugin", &publishers, Purpose::Import).is_err());
    let fifo = std::ffi::CString::new(folder.0.join("pipe.kovalplugin").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(open_in(&folder.0, "pipe.kovalplugin", &publishers, Purpose::Import).is_err(), "and does not wait");
}

#[test]
fn errors_speak_polish_too() {
    let e = Manifest::parse(b"{}x").unwrap_err();
    let pl = koval_lang::Lang::find("pl").unwrap();
    assert!(e.text.show(pl).starts_with("nie można odczytać manifestu"), "{}", e.text.show(pl));
}

/// The author's unsigned file is read only by `Unproven`, which compares the
/// files with the list.
#[test]
fn an_unsigned_file_is_no_package_and_a_changed_one_is_refused() {
    use koval_plugin_format::package::{Package, Unproven};
    let (m, files) = example("doctor", keys());
    let manifest = canonical(&m);
    let mut data = Vec::new();
    package::write_unsigned(&mut data, &manifest, |p| Ok(&files[p][..])).unwrap();
    let folder = Folder::new();
    let path = folder.file("doctor-0.1.0.kovalplugin", &data);
    let set = set_of(&[keys().publisher("koval-project")]).unwrap();
    assert!(Package::open(&path, &set, Purpose::Import).is_err());
    assert!(Package::open_in(&folder.0, "doctor-0.1.0.kovalplugin", &set, Purpose::Import).is_err());
    let mut read = Unproven::open(&path).unwrap();
    assert!(!read.has_signatures());
    read.extract(&folder.0.join("out")).unwrap();
    let at = data.len() - 30;
    data[at] ^= 1;
    let changed = folder.file("changed", &data);
    assert!(Unproven::open(&changed).unwrap().extract(&folder.0.join("no")).is_err());
    assert!(!folder.0.join("no").exists());
}

/// A stored set has one reading: two holders of one key, and a key without its
/// status, are refused.
#[test]
fn a_stored_set_is_read_strictly() {
    use koval_plugin_format::publisher::Publishers;
    let set = set_of(&[keys().publisher("koval-project")]).unwrap();
    let good: Value = serde_json::from_slice(&set.to_bytes().unwrap()).unwrap();
    let read = |v: &Value| Publishers::from_bytes(&serde_json::to_vec(v).unwrap());
    assert!(read(&good).is_ok());
    let mut twice = good.clone();
    let mut other = twice["keys"][0].clone();
    other["publisher"] = json!("someone");
    twice["keys"].as_array_mut().unwrap().push(other);
    assert!(read(&twice).is_err(), "two holders of one key");
    let mut silent = good.clone();
    silent["publishers"][0]["keys"][0].as_object_mut().unwrap().remove("status");
    assert!(read(&silent).is_err(), "a key without its status");
}

/// The way of a server that lets another process read the package first.
#[test]
fn a_file_copied_by_its_place_is_the_file_that_extract_writes() {
    use koval_plugin_format::package::{copy_entry, Package};
    for name in ["c", "swarog", "doctor", "chat-notifier"] {
        let data = valid(name);
        let folder = Folder::new();
        let path = folder.file("p", &data);
        let id = parts_publisher(&data);
        let set = set_of(&[keys().publisher(&id)]).unwrap();
        let mut package = Package::open(&path, &set, Purpose::Import).unwrap();
        let all = package.extract(&folder.0.join("out")).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let copy = |file: &std::fs::File, i: usize| {
            let mut out = Vec::new();
            copy_entry(file, all.manifest(), all.manifest_bytes(), all.signatures(), i, &mut out).map(|()| out)
        };
        for (i, f) in all.files().iter().enumerate() {
            assert_eq!(copy(&file, i).unwrap(), std::fs::read(folder.0.join("out").join(&f.stored)).unwrap(), "{name} {i}");
        }
        assert!(copy(&file, all.files().len()).is_err());
        // One byte of the last file: only that one is refused.
        let last = all.files().len() - 1;
        let content = std::fs::read(folder.0.join("out").join(last.to_string())).unwrap();
        let mut bad = data.clone();
        let at = data.windows(content.len()).rposition(|w| w == content).unwrap();
        bad[at] ^= 1;
        let bad = std::fs::File::open(folder.file("bad", &bad)).unwrap();
        assert!(copy(&bad, last).is_err() && copy(&bad, 0).is_ok(), "{name}");
        let short = std::fs::File::open(folder.file("short", &data[..at])).unwrap();
        assert!(copy(&short, last).is_err());
    }
}

fn parts_publisher(data: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(&parts(data).0).unwrap()["publisher"].as_str().unwrap().to_string()
}
