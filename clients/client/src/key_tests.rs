use super::*;

const SERVER: &str = "https://koval.example";
const PASSWORD: &str = "correct horse battery staple";

/// Tiny settings, for tests that open hundreds of files. Only here.
const TINY: Settings = Settings { memory_kib: 32, rounds: 1, lanes: 1 };
const TINY_LIMITS: Limits = Limits { least: TINY, most: Settings { memory_kib: 512, rounds: 4, lanes: 4 } };

fn key() -> FactorKey {
    FactorKey::from_seed(&[7; SEED_LEN])
}

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let d = std::env::temp_dir().join(format!("koval-key-{:016x}", u64::from_be_bytes(random().unwrap())));
        std::fs::create_dir(&d).unwrap();
        Dir(d)
    }
    fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn put(path: &Path, bytes: &[u8]) {
    let _ = std::fs::remove_file(path);
    store(path, bytes, false).unwrap();
}

/// RFC 9106, section 5.3.
#[test]
fn argon2id_of_the_rfc() {
    let mut b = argon2::ParamsBuilder::new();
    b.m_cost(32).t_cost(3).p_cost(4).data(argon2::AssociatedData::new(&[4; 12]).unwrap());
    let a = Argon2::new_with_secret(&[3; 8], Algorithm::Argon2id, Version::V0x13, b.build().unwrap()).unwrap();
    let mut out = [0; 32];
    let mut memory = vec![Block::default(); a.params().block_count()];
    a.hash_password_into_with_memory(&[1; 32], &[2; 16], &mut out, &mut memory).unwrap();
    assert_eq!(koval_provenance::hex(&out), "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659");
}

/// Test case 14 of the GCM specification: AES-256, everything zero.
#[test]
fn aes_gcm_of_the_specification() {
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[0; 32]).unwrap());
    let mut b = [0u8; 16];
    let tag = k.seal_in_place_separate_tag(Nonce::assume_unique_for_key([0; 12]), Aad::empty(), &mut b).unwrap();
    assert_eq!(koval_provenance::hex(&b), "cea7403d4d606b6e074ec5d3baf39d18");
    assert_eq!(koval_provenance::hex(tag.as_ref()), "d0d1c8a799996bf0265b98b5d48ab919");
}

/// A file of version 1 made by OpenSSL and a separate program. It must open
/// for ever; the settings and the layout are thereby fixed.
#[test]
fn a_file_of_another_implementation_opens() {
    let bytes = include_bytes!("../tests/vectors/locked-key-v1.bin").to_vec();
    let locked = LockedKey::parse(bytes, &LIMITS).unwrap();
    assert_eq!(locked.settings, WRITTEN);
    assert_eq!(locked.server(), SERVER);
    let key = locked.unlock(PASSWORD).unwrap();
    assert_eq!(key.seed()[..], (0..32).collect::<Vec<u8>>()[..]);
    assert!(matches!(locked.unlock("correct horse battery stapl"), Err(KeyError::Locked)));
}

#[test]
fn create_read_unlock_change() {
    let d = Dir::new();
    let path = d.0.join("sub/key");
    let k = key();
    create(&path, &k, SERVER, PASSWORD).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let first = std::fs::read(&path).unwrap();
    assert!(!first.windows(SEED_LEN).any(|w| w == &k.seed()[..]));
    let locked = LockedKey::read(&path).unwrap();
    assert_eq!((locked.server(), locked.id(), locked.settings), (SERVER, k.id(), WRITTEN));
    assert_eq!(locked.unlock(PASSWORD).unwrap().seed(), k.seed());
    assert!(matches!(locked.unlock(""), Err(KeyError::Locked)));

    // Never overwritten.
    assert!(matches!(create(&path, &FactorKey::from_seed(&[8; 32]), SERVER, PASSWORD), Err(KeyError::Exists)));
    assert!(matches!(store(&path, b"x", false), Err(KeyError::Exists)));
    // A wrong or bad password changes nothing.
    let new = "another long password";
    assert!(matches!(change_password(&path, new, new), Err(KeyError::Locked)));
    assert!(matches!(change_password(&path, PASSWORD, "short"), Err(KeyError::TooShort)));
    assert_eq!(std::fs::read(&path).unwrap(), first);

    change_password(&path, PASSWORD, new).unwrap();
    let locked = LockedKey::read(&path).unwrap();
    assert!(matches!(locked.unlock(PASSWORD), Err(KeyError::Locked)));
    assert_eq!(locked.unlock(new).unwrap().seed(), k.seed());
    let second = std::fs::read(&path).unwrap();
    // Salt, nonce and everything encrypted are new.
    assert_ne!(first[21..53], second[21..53]);
    assert_ne!(first[53..65], second[53..65]);
    assert_ne!(first[first.len() - 48..], second[second.len() - 48..]);
    assert_eq!(std::fs::read_dir(d.0.join("sub")).unwrap().count(), 1);
}

#[test]
fn every_changed_byte_is_refused_with_one_error() {
    let good = lock(&key(), SERVER, PASSWORD, &TINY).unwrap();
    let open = |b: Vec<u8>, p: &str| LockedKey::parse(b, &TINY_LIMITS).ok_or(KeyError::Locked).and_then(|l| l.unlock(p));
    assert!(open(good.clone(), PASSWORD).is_ok());
    let want = KeyError::Locked.to_string();
    let refused = |b: Vec<u8>, p: &str, what: &str| assert_eq!(open(b, p).err().map(|e| e.to_string()).as_deref(), Some(&want[..]), "{what}");
    refused(good.clone(), "correct horse battery stapl", "password");
    refused(good.clone(), &"x".repeat(MAX_PASSWORD + 1), "long password");
    for i in 0..good.len() {
        for bit in [1, 0x80] {
            let mut b = good.clone();
            b[i] ^= bit;
            refused(b, PASSWORD, &format!("byte {i}"));
        }
        refused(good[..i].to_vec(), PASSWORD, &format!("cut at {i}"));
    }
    refused([&good[..], b"\0"].concat(), PASSWORD, "one byte more");
}

/// A sealed part that is right in itself, under the id of another key.
#[test]
fn the_key_id_is_checked() {
    let settings = TINY;
    let good = lock(&key(), SERVER, PASSWORD, &settings).unwrap();
    let mut head = good[..good.len() - SEED_LEN - TAG_LEN].to_vec();
    head[65] ^= 1;
    let l = LockedKey::parse(good, &TINY_LIMITS).unwrap();
    let mut seed = [7u8; SEED_LEN];
    let tag = cipher(PASSWORD, &l.salt, &settings).unwrap().seal_in_place_separate_tag(Nonce::assume_unique_for_key(l.nonce), Aad::from(&head), &mut seed).unwrap();
    let forged = [&head[..], &seed, tag.as_ref()].concat();
    assert!(matches!(LockedKey::parse(forged, &TINY_LIMITS).unwrap().unlock(PASSWORD), Err(KeyError::Locked)));
}

/// Settings of a hostile or weakened file are refused before the password
/// function runs; the public way uses the real limits.
#[test]
fn hostile_settings_and_sizes() {
    let d = Dir::new();
    let path = d.0.join("key");
    let good = include_bytes!("../tests/vectors/locked-key-v1.bin");
    let with = |s: [u32; 3]| {
        let mut b = good.to_vec();
        for (i, n) in s.into_iter().enumerate() {
            b[9 + 4 * i..13 + 4 * i].copy_from_slice(&n.to_be_bytes());
        }
        b
    };
    let start = std::time::Instant::now();
    put(&path, &with([65536, 3, 4]));
    assert!(LockedKey::read(&path).is_ok());
    for s in [[u32::MAX, 3, 4], [524_289, 3, 4], [65535, 3, 4], [0, 3, 4], [65536, 2, 4], [65536, 0, 4], [65536, 11, 4], [65536, u32::MAX, 4], [65536, 3, 0], [65536, 3, 17], [65536, 3, u32::MAX]] {
        put(&path, &with(s));
        assert!(matches!(LockedKey::read(&path), Err(KeyError::Locked)), "{s:?}");
    }
    put(&path, &lock(&key(), SERVER, PASSWORD, &TINY).unwrap());
    assert!(matches!(LockedKey::read(&path), Err(KeyError::Locked)));
    // Sixteen gigabytes of nothing: only the first bytes are read.
    let f = std::fs::File::create(&path).unwrap();
    f.write_at_end(16 << 30);
    assert!(matches!(LockedKey::read(&path), Err(KeyError::Locked)));
    for len in [0xffff_u16, 513, 0, 20, 22] {
        let mut b = good.to_vec();
        b[113..115].copy_from_slice(&len.to_be_bytes());
        put(&path, &b);
        assert!(matches!(LockedKey::read(&path), Err(KeyError::Locked)), "{len}");
    }
    assert!(start.elapsed().as_secs() < 20);
}

trait Sparse {
    fn write_at_end(&self, len: u64);
}
impl Sparse for std::fs::File {
    fn write_at_end(&self, len: u64) {
        use std::os::unix::fs::PermissionsExt as _;
        self.set_len(len).unwrap();
        self.set_permissions(std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn passwords_and_addresses_that_are_refused() {
    let l = |p: &str, s: &str| lock(&key(), s, p, &TINY);
    assert!(matches!(l("elevenchars", SERVER), Err(KeyError::TooShort)));
    // Characters count, not bytes: eleven of two bytes are too few.
    assert!(matches!(l("ąąąąąąąąąąą", SERVER), Err(KeyError::TooShort)));
    assert!(l("ąąąąąąąąąąąą", SERVER).is_ok());
    assert!(l(&"x".repeat(MAX_PASSWORD), SERVER).is_ok());
    assert!(matches!(l(&"x".repeat(MAX_PASSWORD + 1), SERVER), Err(KeyError::TooLong)));
    for bad in ["", "https://koval.example\n", "https://koval.example/", "koval.example", "http://192.168.1.20/", "ftp://koval.example"] {
        assert!(matches!(l(PASSWORD, bad), Err(KeyError::Server(_))), "{bad:?}");
    }
    let longest = format!("https://{}", "x".repeat(MAX_SERVER - 8));
    assert!(LockedKey::parse(l(PASSWORD, &longest).unwrap(), &TINY_LIMITS).unwrap().unlock(PASSWORD).is_ok());
}

/// Plain http in the home network: refused, with the two ways, in both languages.
#[test]
fn plain_http_names_the_two_ways() {
    for server in ["http://192.168.1.20:3000", "http://koval.local"] {
        let e: KovalError = lock(&key(), server, PASSWORD, &TINY).unwrap_err().into();
        assert_eq!(e.exit(), crate::error::ExitCode::Usage);
        let polish = crate::lang::Lang::find("pl").unwrap();
        for hint in [e.effective_hint().to_string(), e.effective_hint_text().show(polish)] {
            assert!(hint.contains("https") && hint.contains("SSH") && hint.contains("http://127.0.0.1:PORT"), "{hint}");
        }
        assert_ne!(e.effective_hint_text().show(polish), e.effective_hint());
        assert!(e.message.contains(server) && e.message_text().show(polish).contains(server));
    }
    assert!(check_server("http://127.0.0.1:3000").is_ok() && check_server("https://192.168.1.20:3000").is_ok());
}

/// macOS and Linux may write one letter in two ways: one password all the same.
#[test]
fn a_password_opens_however_it_was_typed() {
    let composed = "zażółć gęślą jaźń";
    let decomposed = "zaz\u{307}o\u{301}\u{142}c\u{301} ge\u{328}s\u{301}la\u{328} jaz\u{301}n\u{301}";
    assert_ne!(composed, decomposed);
    let same = [
        (composed, decomposed),
        // Accents in another order.
        ("ǭǭǭǭǭǭǭǭǭǭǭǭ", &*"o\u{304}\u{328}".repeat(12)),
        // A blank that does not break (Option and space on a Mac), a wide one.
        ("correct horse battery", "correct\u{a0}horse\u{3000}battery"),
        ("koval 123456", "ｋｏｖａｌ　１２３４５６"),
    ];
    for (a, b) in same {
        for (made, typed) in [(a, b), (b, a)] {
            let l = LockedKey::parse(lock(&key(), SERVER, made, &TINY).unwrap(), &TINY_LIMITS).unwrap();
            assert!(l.unlock(made).is_ok(), "{made}");
            assert!(l.unlock(typed).is_ok(), "{made} / {typed}");
        }
    }
    // Other passwords stay other passwords.
    let l = LockedKey::parse(lock(&key(), SERVER, composed, &TINY).unwrap(), &TINY_LIMITS).unwrap();
    for other in ["zazolc gesla jazn", "zażółćgęśląjaźń", "zażółć  gęślą jaźń", "Zażółć gęślą jaźń", "zażółć gęślą jaźń "] {
        assert!(matches!(l.unlock(other), Err(KeyError::Locked)), "{other}");
    }
}

/// Normalising changes characters; it never leaves one out.
#[test]
fn no_character_of_a_password_is_dropped() {
    assert_eq!(*normalised("①ﬁ™½ſ\u{200b}\u{ad}\u{fe0f}\0").unwrap(), "1fiTM1\u{2044}2s\u{200b}\u{ad}\u{fe0f}\0");
    for c in char::MIN..=char::MAX {
        assert!(!normalised(c.encode_utf8(&mut [0; 4])).unwrap().is_empty(), "{c:?}");
    }
}

#[test]
fn a_new_password_is_measured_after_normalising() {
    let six = "a\u{328}".repeat(6);
    assert!(matches!(new_password(&six), Err(KeyError::TooShort)));
    // One sign that becomes eighteen letters is one character.
    assert!(matches!(new_password("\u{fdfa}"), Err(KeyError::TooShort)));
    assert!(new_password(&"a\u{328}".repeat(MAX_PASSWORD / 2)).is_ok());
    assert!(matches!(new_password(&"\u{fdfa}".repeat(MAX_PASSWORD / 4)), Err(KeyError::TooLong)));
    assert!(matches!(new_password("twelve chars\u{378}"), Err(KeyError::UnknownCharacter)));
}

#[cfg(unix)]
#[test]
fn files_that_others_can_reach_and_no_files() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = Dir::new();
    let path = d.0.join("key");
    let good = include_bytes!("../tests/vectors/locked-key-v1.bin");
    for (mode, fine) in [(0o600, true), (0o400, true), (0o640, false), (0o604, false), (0o620, false), (0o602, false), (0o644, false)] {
        put(&path, good);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        let r = LockedKey::read(&path);
        assert!(if fine { r.is_ok() } else { matches!(r, Err(KeyError::Open(_))) }, "{mode:o}");
    }
    assert!(matches!(LockedKey::read(&d.0), Err(KeyError::Io(_))));
    assert!(matches!(LockedKey::read(&d.0.join("none")), Err(KeyError::Io(_))));
    // Root is not the owner of somebody's file.
    assert!(only_for(0o100600, 1000, 1000) && only_for(0o100400, 0, 0));
    assert!(!only_for(0o100600, 1000, 0) && !only_for(0o100600, 0, 1000) && !only_for(0o100640, 1000, 1000));
    // A pipe with nobody at its other end: an error at once, no waiting.
    let pipe = d.0.join("pipe");
    assert!(std::process::Command::new("mkfifo").args(["-m", "600"]).arg(&pipe).status().unwrap().success());
    assert!(matches!(LockedKey::read(&pipe), Err(KeyError::Io(_))));
}

#[cfg(unix)]
#[test]
fn new_folders_are_for_the_owner_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = Dir::new();
    put(&d.0.join("a/b/key"), b"x");
    for f in ["a", "a/b"] {
        assert_eq!(std::fs::metadata(d.0.join(f)).unwrap().permissions().mode() & 0o777, 0o700, "{f}");
    }
}

/// The way for file systems without hard links: it replaces nothing either.
#[test]
fn a_file_written_in_place_replaces_nothing() {
    let d = Dir::new();
    let path = d.0.join("key");
    write_new(&path, b"first").unwrap();
    assert!(matches!(write_new(&path, b"second"), Err(KeyError::Exists)));
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
}

/// Whoever reads while others write sees a whole file, old or new; nothing is
/// left behind, also after a failure; a link stays a link.
#[cfg(unix)]
#[test]
fn written_in_one_step() {
    let d = Dir::new();
    let path = d.0.join("key");
    let (a, b) = (lock(&key(), SERVER, PASSWORD, &TINY).unwrap(), lock(&key(), "https://a-longer-name.example", PASSWORD, &TINY).unwrap());
    put(&path, &a);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..100 {
                store(&path, if i % 2 == 0 { &b } else { &a }, true).unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        while !done.load(std::sync::atomic::Ordering::SeqCst) {
            let seen = std::fs::read(&path).unwrap();
            assert!(seen == a || seen == b);
        }
    });
    assert_eq!(d.names(), ["key"]);
    // The target is a folder: the step fails, the temporary file goes.
    std::fs::create_dir_all(d.0.join("folder/x")).unwrap();
    assert!(store(&d.0.join("folder"), &a, true).is_err());
    assert_eq!(d.names(), ["folder", "key"]);

    put(&path, include_bytes!("../tests/vectors/locked-key-v1.bin"));
    let link = d.0.join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    change_password(&link, PASSWORD, "another long password").unwrap();
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert!(LockedKey::read(&path).unwrap().unlock("another long password").is_ok());
    // A link that leads nowhere is not a free place.
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(create(&link, &key(), SERVER, PASSWORD), Err(KeyError::Exists)));
}

#[test]
fn of_two_new_files_at_once_one_stays() {
    let d = Dir::new();
    let path = d.0.join("key");
    let start = std::sync::Barrier::new(4);
    let made = std::thread::scope(|s| {
        let t: Vec<_> = (0..4u8)
            .map(|i| {
                let (start, path) = (&start, &path);
                s.spawn(move || {
                    start.wait();
                    store(path, &[i], false).is_ok()
                })
            })
            .collect();
        t.into_iter().map(|t| t.join().unwrap()).filter(|ok| *ok).count()
    });
    assert_eq!((made, d.names()), (1, vec!["key".to_string()]));
}

#[test]
fn errors_name_no_secret_and_have_a_hint() {
    let e: KovalError = KeyError::Locked.into();
    assert!(e.message.contains("password is wrong or the file is damaged"));
    assert!(e.hint.is_some());
    let e: KovalError = KeyError::TooShort.into();
    assert!(e.message.contains("12"));
}

/// A link could lead to a place somebody else rules, now or later.
#[cfg(unix)]
#[test]
fn a_key_is_never_reached_through_a_link() {
    let d = Dir::new();
    let (path, link) = (d.0.join("keys/key"), d.0.join("keys/link"));
    create(&path, &key(), SERVER, PASSWORD).unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(matches!(LockedKey::read(&link), Err(KeyError::Link(_))));
    assert!(matches!(change_password(&link, PASSWORD, "another long password"), Err(KeyError::Link(_))));
    assert!(LockedKey::read(&path).unwrap().unlock(PASSWORD).is_ok(), "nothing was changed");
    // Nor is a folder that is a link taken for a new key.
    let folder = d.0.join("elsewhere");
    std::os::unix::fs::symlink(d.0.join("keys"), &folder).unwrap();
    assert!(matches!(create(&folder.join("new"), &key(), SERVER, PASSWORD), Err(KeyError::Link(_))));
    assert!(!d.0.join("keys/new").exists());
}

/// Whoever can write into the folder can put another file in its place.
#[cfg(unix)]
#[test]
fn the_folder_of_a_key_is_for_its_owner_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = Dir::new();
    let folder = d.0.join("keys");
    std::fs::create_dir(&folder).unwrap();
    for mode in [0o755, 0o770, 0o701] {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(matches!(create(&folder.join("key"), &key(), SERVER, PASSWORD), Err(KeyError::Folder(_))), "{mode:o}");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "{mode:o}");
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    create(&folder.join("key"), &key(), SERVER, PASSWORD).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(LockedKey::read(&folder.join("key")), Err(KeyError::Folder(_))));
}
