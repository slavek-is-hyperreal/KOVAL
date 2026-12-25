//! Every changed, missing and added byte is refused, and seeded random damage
//! never panics.

mod common;

use common::*;
use koval_plugin_format::manifest::Manifest;
use koval_plugin_format::package::{self, Package};
use koval_plugin_format::publisher::{Publisher, Purpose};

fn publishers() -> Vec<Publisher> {
    vec![keys().publisher("koval-project")]
}

fn taken(path: &std::path::Path, publishers: &[Publisher]) -> bool {
    Package::open(path, publishers, Purpose::Import).and_then(|mut p| p.verify_files()).is_ok()
}

#[test]
fn every_single_changed_byte_is_refused() {
    let data = valid("swarog");
    let publishers = publishers();
    let folder = Folder::new();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(4);
    std::thread::scope(|s| {
        for t in 0..threads {
            let (data, publishers, folder) = (&data, &publishers, &folder);
            s.spawn(move || {
                use std::os::unix::fs::FileExt;
                let path = folder.file(&format!("{t}.kovalplugin"), data);
                assert!(taken(&path, publishers), "the unchanged package");
                let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
                for at in (t..data.len()).step_by(threads) {
                    // Another of the eight bits from byte to byte.
                    file.write_all_at(&[data[at] ^ (1 << (at % 8))], at as u64).unwrap();
                    assert!(!taken(&path, publishers), "byte {at} of {} changed and was taken", data.len());
                    file.write_all_at(&[data[at]], at as u64).unwrap();
                }
            });
        }
    });
}

#[test]
fn every_shorter_and_longer_file_is_refused() {
    let data = valid("doctor");
    let publishers = publishers();
    let folder = Folder::new();
    let path = folder.file("p.kovalplugin", &data);
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    for len in (0..data.len()).rev() {
        file.set_len(len as u64).unwrap();
        assert!(!taken(&path, &publishers), "cut to {len}");
    }
    for extra in [1, 2, 22, 4096] {
        let mut longer = data.clone();
        longer.resize(data.len() + extra, 0);
        assert!(accept(&longer, &publishers).is_err());
    }
    // Longer, with a header that says so.
    let (m, s, mut zip) = parts(&data);
    zip.push(0);
    assert!(accept(&assemble(&m, &s, &zip), &publishers).is_err());
    // Something before the zip.
    let (m, s, zip) = parts(&data);
    let mut before = b"MZ".to_vec();
    before.extend(&zip);
    assert!(accept(&assemble(&m, &s, &before), &publishers).is_err());
}

/// Zips that other programs would read: whole in themselves, with right CRCs
/// and offsets, and not the one of the signed list.
#[test]
fn a_consistent_zip_that_is_not_the_listed_one_is_refused() {
    let (m, files) = example("doctor", keys());
    let (manifest, signatures, zip) = parts(&valid("doctor"));
    assert_eq!(zip_of(&files), zip, "the helper makes the zip of the package");
    assert!(m["files"].is_array());
    let publishers = publishers();
    let refused = |what: &str, zip: Vec<u8>| {
        let e = accept(&assemble(&manifest, &signatures, &zip), &publishers).expect_err(what);
        assert_eq!(e.kind, koval_plugin_format::Kind::Zip, "{what}: {e}");
    };
    let entries: Vec<_> = files.iter().collect();
    let mut other_order = entries.clone();
    other_order.swap(0, 1);
    refused("another order", zip_of(other_order));
    let mut twice = entries.clone();
    twice.push(entries[0]);
    refused("a name twice", zip_of(twice));
    refused("one entry less", zip_of(entries[1..].to_vec()));
    // Another content of the same length, CRCs right: only SHA-384 sees it.
    let mut changed = files.clone();
    changed.get_mut("rootfs.squashfs").unwrap()[0] ^= 1;
    refused("other content", zip_of(&changed));
}

/// xorshift64*: the same damage on every run.
struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % below.max(1)
    }

    fn damage(&mut self, data: &mut Vec<u8>) {
        const WORDS: [&[u8]; 14] = [
            b"null", b"[]", b"{}", b"\"\"", b"-1", b"18446744073709551616", b"../", b"\x1b", b"\xff\xff\xff\xff", b"PK\x05\x06", b"\\u0000", b",", b"\"", b"[[[[[[[[",
        ];
        for _ in 0..=self.next(4) {
            let at = self.next(data.len() + 1);
            let n = self.next(64).min(data.len() - at);
            match self.next(7) {
                0 if at < data.len() => data[at] ^= 1 << self.next(8),
                1 => {
                    data.drain(at..at + n);
                }
                2 => {
                    let copy = data[at..at + n].to_vec();
                    let to = self.next(data.len() + 1);
                    data.splice(to..to, copy);
                }
                3 => {
                    let w = WORDS[self.next(WORDS.len())];
                    data.splice(at..at + n.min(w.len()), w.iter().copied());
                }
                4 => data.truncate(at),
                5 => data[at..at + n].iter_mut().for_each(|b| *b = self.next(256) as u8),
                _ if data.len() >= 32 => {
                    // A length of the header, small or huge.
                    let (field, len) = [(12, 4), (16, 4), (24, 8)][self.next(3)];
                    let value = [0, 1, 1 << 20, (1 << 20) + 1, 1 << 31, u64::MAX][self.next(6)];
                    data[field..field + len].copy_from_slice(&value.to_le_bytes()[..len]);
                }
                _ => {}
            }
        }
    }
}

#[test]
fn seeded_damage_is_refused_and_never_panics() {
    let whole = valid("doctor");
    let (manifest, signatures, zip) = parts(&whole);
    let publishers = publishers();
    let publisher_file = serde_json::to_vec(&publishers[0]).unwrap();
    let renewal = publishers[0].sign_renewal(&keys().signers()).unwrap();
    let folder = Folder::new();
    let mut r = Random(0x4B4F_5641_4C00_0001);
    for round in 0..1500 {
        let (mut m, mut s, mut z) = (manifest.clone(), signatures.clone(), zip.clone());
        let data = match round % 4 {
            0 => {
                let mut d = whole.clone();
                r.damage(&mut d);
                d
            }
            // Damage inside one part, with a header that still fits.
            n => {
                r.damage(match n {
                    1 => &mut m,
                    2 => &mut s,
                    _ => &mut z,
                });
                assemble(&m, &s, &z)
            }
        };
        let path = folder.file("p.kovalplugin", &data);
        assert!(data == whole || !taken(&path, &publishers), "round {round}");
    }
    // The readers behind the signatures, on their own and much more often.
    let examples = examples();
    let manifests: Vec<Vec<u8>> = examples.as_object().unwrap().values().map(canonical).collect();
    let mut parsed = 0;
    for round in 0..40_000 {
        let mut m = manifests[round % manifests.len()].clone();
        r.damage(&mut m);
        if let Ok(ok) = Manifest::parse(&m) {
            assert_eq!(ok.to_bytes().unwrap(), m, "what is taken has one form");
            parsed += 1;
        }
        let mut p = publisher_file.clone();
        r.damage(&mut p);
        let _ = Publisher::parse(&p);
        if round % 200 == 0 {
            let mut e = renewal.clone();
            r.damage(&mut e);
            let _ = publishers[0].renewal(&e);
        }
    }
    assert!(parsed < 10_000, "most damage is refused: {parsed}");
    // The writer on a damaged manifest.
    for _ in 0..2000 {
        let mut m = manifest.clone();
        r.damage(&mut m);
        let _ = package::write(std::io::sink(), &m, &signatures, |_| Ok(std::io::empty()));
    }
}
