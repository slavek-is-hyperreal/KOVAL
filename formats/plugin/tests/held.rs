//! Attempts that the crate refuses, kept so that it stays so.

mod common;

use common::*;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package::Package;
use koval_plugin_format::publisher::Purpose;
use koval_plugin_format::Kind;
use serde_json::json;
use std::io::{Seek, SeekFrom, Write};

#[test]
fn a_file_changed_after_opening_is_not_extracted() {
    let folder = Folder::new();
    let data = valid("doctor");
    let publishers = [keys().publisher("koval-project")];
    let path = folder.file("p.kovalplugin", &data);
    let dest = folder.0.join("out");
    let mut p = Package::open(&path, &publishers, Purpose::Import).unwrap();
    p.verify_files().unwrap();
    // The same file, one byte of the last content.
    let at = data.windows(8).position(|w| w == b"content ").unwrap();
    let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    f.seek(SeekFrom::Start(at as u64)).unwrap();
    f.write_all(b"C").unwrap();
    assert_eq!(p.extract(&dest).unwrap_err().kind, Kind::Zip);
    assert!(!dest.exists());
    // Longer than at opening.
    std::fs::write(&path, &data).unwrap();
    let mut p = Package::open(&path, &publishers, Purpose::Import).unwrap();
    f.seek(SeekFrom::End(0)).unwrap();
    f.write_all(b"x").unwrap();
    assert!(p.extract(&dest).is_err() && !dest.exists());
    // Another file under the name: the open one counts.
    std::fs::write(&path, &data).unwrap();
    let mut p = Package::open(&path, &publishers, Purpose::Import).unwrap();
    std::fs::rename(folder.file("other", b"other"), &path).unwrap();
    p.extract(&dest).unwrap();
}

#[test]
fn links_and_foreign_folders_are_refused() {
    let folder = Folder::new();
    let publishers = [keys().publisher("koval-project")];
    let path = folder.file("real.kovalplugin", &valid("doctor"));
    std::os::unix::fs::symlink(&path, folder.0.join("link.kovalplugin")).unwrap();
    for name in ["link.kovalplugin", "../x.kovalplugin", "a/b.kovalplugin", ".x.kovalplugin", "x\0.kovalplugin", "x\n.kovalplugin", "x"] {
        assert!(Package::open_in(&folder.0, name, &publishers, Purpose::Import).is_err(), "{name:?}");
    }
    // The new folder may not be a link either.
    let dest = folder.0.join("dest");
    std::os::unix::fs::symlink(&folder.0, &dest).unwrap();
    let mut p = Package::open(&path, &publishers, Purpose::Import).unwrap();
    assert!(p.extract(&dest).is_err() && path.exists());
}

#[test]
fn one_manifest_has_one_writing() {
    let good = String::from_utf8(canonical(&examples()["doctor"])).unwrap();
    Manifest::parse(good.as_bytes()).unwrap();
    let change = |from: &str, to: &str| {
        assert!(good.contains(from), "{from}");
        good.replacen(from, to, 1)
    };
    let id = "\"id\":\"doctor\"";
    let versions = [
        change("\"protocol\":0", "\"protocol\":-0"),
        change("\"protocol\":0", "\"protocol\":0.0"),
        change("\"protocol\":0", "\"protocol\":0e0"),
        change("\"format\":1", "\"format\":1.0"),
        change("\"format\":1", "\"format\":\"1\""),
        change(id, "\"id\":\"other\",\"id\":\"doctor\""),
        change(id, "\"id\":\"\\u0064octor\""),
        change(id, "\"ID\":\"x\",\"id\":\"doctor\""),
        change("\"entry\":", "\"entry\" :"),
        change("\"scanner\":{\"file_types\":[\"elf-x86\"]}", "\"scanner\":[[\"elf-x86\"]]"),
        format!("\u{feff}{good}"),
        format!("{good}\n"),
        format!("{good}{good}"),
        "[".repeat(1 << 20),
    ];
    for v in versions {
        let e = Manifest::parse(v.as_bytes()).expect_err(&v[..60]);
        assert!(!e.to_string().contains(char::is_control) && e.to_string().len() < 1000);
    }
}

/// Unsigned bytes of the largest size cost no more than two signature checks.
#[test]
fn the_largest_unsigned_package_is_refused_soon() {
    let (_, signatures, zip) = parts(&valid("doctor"));
    let data = assemble(&vec![b'['; 1 << 20], &signatures, &zip);
    let start = std::time::Instant::now();
    assert_eq!(accept(&data, &[keys().publisher("koval-project")]).unwrap_err().kind, Kind::Signature);
    println!("refused after {:?}", start.elapsed());
    assert!(start.elapsed().as_secs() < 10);
}

#[test]
fn hostile_values_stay_one_line_in_errors() {
    for bad in ["\u{1b}]0;x\u{7}\n\nOK", "\u{202e}x", "{value}{why}\r\n"] {
        for field in ["id", "version", "publisher", "created", "entry", "kind"] {
            let mut m = examples()["doctor"].clone();
            m[field] = json!(bad.repeat(50));
            let e = Manifest::parse(&canonical(&m)).unwrap_err();
            for lang in ["en", "pl"] {
                let s = e.text.show(koval_lang::Lang::find(lang).unwrap());
                assert!(koval_plugin_format::text::is_line(&s) && s.chars().count() < 400, "{field}: {s:?}");
            }
        }
    }
}
