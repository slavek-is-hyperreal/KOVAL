//! Second round: what a set of publishers keeps through theft and renewal.

mod common;

use common::*;
use koval_plugin_format::manifest::{is_reserved, Manifest};
use koval_plugin_format::package::Package;
use koval_plugin_format::publisher::Purpose;
use koval_plugin_format::text;
use koval_provenance::keys::PublicKey;
use serde_json::json;

fn publisher() -> Draft {
    keys().publisher("koval-project")
}

/// Neither the set nor `Package::open` takes these two files together.
#[test]
fn a_revoked_key_does_not_return_under_another_id() {
    let (mut m, files) = example("doctor", keys());
    m["publisher"] = json!("other");
    let data = build(&m, &files, keys());
    let folder = Folder::new();
    let path = folder.file("p.kovalplugin", &data);
    let mut revoked = publisher();
    revoked.keys.iter_mut().for_each(|k| k.status = "revoked".into());
    let list = [revoked, keys().publisher("other")];
    assert!(set_of(&list).is_err(), "refused by the set");
    assert!(Package::open(&path, &list, Purpose::Import).is_err(), "refused by open as well");
}

/// After `renewal`, signed with the old keys, a file with fresh keys that an
/// administrator compared must still be possible.
fn replaceable_after(renewal: &Draft) -> bool {
    let mut set = set_of(&[publisher()]).unwrap();
    if set.renew("koval-project", &renewal.sign_renewal(&keys().signers()).unwrap()).is_err() {
        return true;
    }
    let fresh = Pair::new().publisher("koval-project");
    let forbidden: Vec<PublicKey> = set.list()[0].keys.iter().filter(|k| k.status != "active").cloned().collect();
    [2, renewal.counter, renewal.counter + 1].into_iter().any(|counter| {
        [&forbidden[..], &[]].into_iter().any(|kept| {
            let mut new = fresh.clone();
            new.counter = counter;
            new.keys.extend_from_slice(kept);
            checked(&new).and_then(|n| set.clone().replace(n)).is_ok()
        })
    })
}

#[test]
fn a_replacement_is_possible_after_a_normal_renewal() {
    let mut new = publisher();
    new.counter = 2;
    assert!(replaceable_after(&new));
}

#[test]
fn a_replacement_is_possible_after_the_highest_counter() {
    let mut new = publisher();
    new.counter = 1 << 53;
    assert!(replaceable_after(&new));
}

#[test]
fn a_replacement_is_possible_after_a_full_list_of_keys() {
    let mut new = publisher();
    new.counter = 2;
    let forbid = |n: usize| PublicKey { keyid: format!("koval:x{n}"), alg: String::new(), public_key: String::new(), status: "revoked".into(), created: None };
    new.keys = (0..32).map(forbid).collect();
    assert!(replaceable_after(&new));
}

#[test]
fn a_replaced_key_stays_with_its_publisher() {
    let copy = checked(&keys().publisher("other")).unwrap();
    let mut set = set_of(&[publisher()]).unwrap();
    assert!(set.add(copy.clone()).is_err(), "before");
    let mut new = Pair::new().publisher("koval-project");
    new.counter = 2;
    // A replacement may name the old keys or not; neither frees them.
    if set.replace(checked(&new).unwrap()).is_ok() {
        assert!(set.add(copy).is_err(), "after");
    }
}

#[test]
fn a_destination_inside_another_is_described_once() {
    let parse = |prefix: &str| {
        let mut m = examples()["chat-notifier"].clone();
        let mut again = m["sends_to"][0].clone();
        again["path_prefix"] = json!(prefix);
        again["data"] = json!("Nothing.");
        m["sends_to"].as_array_mut().unwrap().push(again);
        Manifest::parse(&canonical(&m))
    };
    parse("/other").unwrap();
    for prefix in ["/", "/api", "/api/messages/new"] {
        assert!(parse(prefix).is_err(), "{prefix} and /api/messages");
    }
}

#[test]
fn no_reserved_name_was_lost() {
    for id in "admin api audit auth build cache completions computer config core data events explain guard help job key keycloak keys koval koval-cli koval-panel lock login logout people pgo plan plugin plugins policy probe rights schema self server token tokens unlock user users verify version webhook whoami artifact account pair factor notice invite".split(' ') {
        assert!(is_reserved(id), "{id}");
    }
}

#[test]
fn a_cleaned_line_is_a_plain_line() {
    for c in (0..0x11_0000).filter_map(char::from_u32) {
        let s = text::clean_line(&format!("a {c}{c}{c}{c}{c}{c} {c} b"), 80);
        assert!(text::is_plain_line(&s), "U+{:04X}", u32::from(c));
    }
}
