use super::super::{test_guards, Settings};
use super::*;
use crate::advisories::database::MANIFEST;
use serde_json::json;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    let d = std::env::temp_dir().join(format!("koval_selfwatch_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// A copy with one entry of each: repaired, never repaired, one for Cargo.
fn data(root: &Path, repaired_in: &str) {
    let debian = |id: &str, events: serde_json::Value| json!({ "id": id, "affected": [{ "package": { "ecosystem": "Debian:13", "name": "glibc" }, "ranges": [{ "type": "ECOSYSTEM", "events": events }] }] });
    let (d, c) = (root.join("Debian"), root.join("crates.io"));
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::create_dir_all(&c).unwrap();
    std::fs::write(d.join("DEBIAN-CVE-1.json"), debian("DEBIAN-CVE-1", json!([{ "introduced": "0" }, { "fixed": repaired_in }])).to_string()).unwrap();
    std::fs::write(d.join("DEBIAN-CVE-2.json"), debian("DEBIAN-CVE-2", json!([{ "introduced": "0" }])).to_string()).unwrap();
    std::fs::write(c.join("GHSA-3.json"), json!({ "id": "GHSA-3", "affected": [{ "package": { "ecosystem": "crates.io", "name": "cargo" }, "ranges": [{ "type": "SEMVER", "events": [{ "introduced": "0" }, { "fixed": "0.97.0" }] }] }] }).to_string()).unwrap();
    let at = format!("{}Z", &clock::now_stored()[..19]);
    std::fs::write(root.join(MANIFEST), json!({ "schema": 1, "fetched_at": at, "ecosystems": { "Debian": { "files": 2, "revision": repaired_in }, "crates.io": { "files": 1, "revision": "1" } } }).to_string()).unwrap();
}

const STATUS: &str = "Package: libc6\nStatus: install ok installed\nSource: glibc\nVersion: 2.41-12\n\n";

fn image(name: &str) -> Result<String, String> {
    match name {
        "etc/os-release" => Ok("NAME=\"Debian GNU/Linux\"\nVERSION_ID=\"13\"\nID=debian\n".into()),
        "var/lib/dpkg/status" => Ok(STATUS.into()),
        "etc/koval/channel-rust-*.toml" => Ok("manifest-version = \"2\"\n[pkg.cargo]\nversion = \"0.102.0 (aaa 2026-11-01)\"\n[pkg.cargo.target.x]\nversion = \"9\"\n[pkg.rust]\nversion = \"1.101.0 (bbb 2026-11-01)\"\n".into()),
        other => Err(format!("the image has no {other}")),
    }
}

#[test]
fn an_image_names_its_packages_and_its_cargo() {
    let (parts, rust) = parts_of_image(&image).unwrap();
    let said: Vec<_> = parts.iter().map(|c| (c.name.as_str(), c.version.as_deref().unwrap(), c.source.clone())).collect();
    assert_eq!(said, [("glibc", "2.41-12", Source::Debian { release: "13".into() }), ("cargo", "0.102.0", Source::CratesIo)]);
    assert_eq!(rust.as_deref(), Some("1.101.0"));
    let without = |gone: &'static str| parts_of_image(&move |n| if n == gone { Err(format!("no {n}")) } else { image(n) });
    assert!(without("var/lib/dpkg/status").is_err() && without("etc/os-release").is_err());
    assert_eq!(without("etc/koval/channel-rust-*.toml").unwrap().1, None);
}

#[test]
fn the_kernel_says_its_version_also_across_two_pieces() {
    let d = dir();
    let file = d.0.join("vmlinux");
    for before in [0, 100, (1 << 20) - 7, (1 << 20) - 20] {
        let mut bytes = vec![7u8; before];
        bytes.extend_from_slice(b"Linux version %s\0 Linux version 6.18.71 (koval@koval) and more text after that, enough of it");
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(kernel_version(&file).as_deref(), Some("6.18.71"), "{before}");
    }
    std::fs::write(&file, "nothing").unwrap();
    assert_eq!((kernel_version(&file), kernel_version(&d.0.join("none"))), (None, None));
    // A file without an end.
    assert_eq!(kernel_version(Path::new("/dev/zero")), None);
}

/// Only what has a repair is an alert, told once and to administrators; it ends
/// with a new image and never because something could not be read.
#[test]
fn what_the_server_runs_is_compared_and_told_once() {
    let d = dir();
    let conn = Arc::new(Mutex::new(crate::db::init_db(":memory:").unwrap()));
    let copy = d.0.join("copy");
    data(&copy, "2.41-12+deb13u1");
    let guard = test_guards::set(&conn, Settings { dir: copy.clone(), ..Settings::without_data() });
    let admin = crate::auth::store_token(&conn.lock().unwrap(), "root", "Root", "2026-12-01T00:00:00+00:00", true).unwrap();
    crate::db::insert_webhook(&conn.lock().unwrap(), admin, "https://hook.invalid/a", &"s".repeat(32), "t").unwrap();
    let parts = |status: &str| -> BTreeMap<Component, BTreeSet<String>> {
        let found = debian_packages(status, "13").unwrap().into_iter().chain([Component { tests_only: false, name: "cargo".into(), version: Some("0.102.0".into()), source: Source::CratesIo }]);
        found.map(|c| (c, BTreeSet::from(["image_c".to_string(), "image_rust".to_string()]))).collect()
    };
    let thing = |problem: Option<&str>| vec![GuardServerThing { what: "image_c".into(), compared: problem.is_none(), problem: problem.map(str::to_string), ..Default::default() }];
    let look = |status: &str, problem| compare(&guard, &conn, thing(problem), &parts(status)).unwrap();
    let kept = || -> i64 { conn.lock().unwrap().query_row("SELECT COUNT(*) FROM guard_server", [], |r| r.get(0)).unwrap() };
    let (read, sent) = look(STATUS, None);
    assert!(read && sent.len() == 1, "{}", sent.len());
    let b = &sent[0].body;
    assert_eq!((b["event"].as_str(), b["count"].as_u64(), b["findings"][0]["id"].as_str(), b["findings"][0]["update_to"].as_str()), (Some(EVENT), Some(1), Some("DEBIAN-CVE-1"), Some("2.41-12+deb13u1")), "{b}");
    let s = guard.server.found().unwrap();
    assert_eq!((s.compared, s.findings_count, s.without_repair, s.findings[0].places.len()), (2, 1, 1, 2));
    // Told once, and also after the memory of the process is gone.
    let since = s.findings[0].since.clone();
    assert!(look(STATUS, None).1.is_empty());
    assert_eq!(guard.server.found().unwrap().findings[0].since, since);
    // An image that cannot be read is no repair.
    compare(&guard, &conn, thing(Some("gone")), &BTreeMap::new()).unwrap();
    assert_eq!(kept(), 1);
    let noted: Vec<String> = conn.lock().unwrap().prepare("SELECT what FROM notice_inbox WHERE kind = 'guard'").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    assert!(noted.len() == 1 && noted[0].contains("DEBIAN-CVE-1"), "{noted:?}");
    look(&STATUS.replace("2.41-12", "2.41-12+deb13u1"), None);
    assert_eq!((kept(), guard.server.found().unwrap().findings_count), (0, 0));
    // Without data: said, tried again, nothing ends.
    look(STATUS, None);
    std::fs::remove_file(copy.join("Debian/DEBIAN-CVE-2.json")).unwrap();
    let (read, _) = look(STATUS, None);
    assert_eq!((read, kept(), guard.server.found().unwrap().database.state.as_str()), (false, 1, "damaged"));
}

/// `KOVAL_GUARD_COPY`, `KOVAL_GUARD_IMAGES=<c>:<rust>`, `KOVAL_GUARD_KERNEL`,
/// `KOVAL_GUARD_FC`: the real things.
#[test]
#[ignore = "needs a downloaded copy and the images"]
fn the_real_images() {
    let var = |n: &str| std::env::var(n).ok();
    let (Some(copy), Some(images)) = (var("KOVAL_GUARD_COPY"), var("KOVAL_GUARD_IMAGES")) else { return };
    let conn = Arc::new(Mutex::new(crate::db::init_db(":memory:").unwrap()));
    let guard = test_guards::set(&conn, Settings { dir: copy.into(), ..Settings::without_data() });
    let images = ["image_c", "image_rust"].into_iter().zip(images.split(':').map(PathBuf::from)).collect();
    let places = Places { images, kernel: var("KOVAL_GUARD_KERNEL").map(PathBuf::from), firecracker: var("KOVAL_GUARD_FC").map(PathBuf::from), ..Default::default() };
    let memory = || std::fs::read_to_string("/proc/self/status").unwrap().lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS")).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(", ");
    for turn in ["first", "again"] {
        let start = std::time::Instant::now();
        tick(&guard, &places, &conn).unwrap();
        println!("SELF {turn}: {:?}, {}", start.elapsed(), memory());
    }
    println!("SELF {}", serde_json::to_string(&guard.server.found().unwrap()).unwrap());
}

/// Two parts of an image as they are looked up.
fn found(status: &str, release: &str) -> BTreeMap<Component, BTreeSet<String>> {
    let all = debian_packages(status, release).unwrap().into_iter().chain([Component { tests_only: false, name: "cargo".into(), version: Some("0.95.0".into()), source: Source::CratesIo }]);
    all.map(|c| (c, BTreeSet::from(["image_c".to_string()]))).collect()
}

fn read_well() -> Vec<GuardServerThing> {
    vec![GuardServerThing { what: "image_c".into(), compared: true, ..Default::default() }]
}

fn a_guard(copy: &Path) -> (Arc<Mutex<Connection>>, Arc<Guard>) {
    let conn = Arc::new(Mutex::new(crate::db::init_db(":memory:").unwrap()));
    let guard = test_guards::set(&conn, Settings { dir: copy.to_path_buf(), ..Settings::without_data() });
    (conn, guard)
}

fn kept(conn: &Mutex<Connection>) -> i64 {
    conn.lock().unwrap().query_row("SELECT COUNT(*) FROM guard_server", [], |r| r.get(0)).unwrap()
}

/// What the data could not say ends nothing and does not look like an answer.
#[test]
fn what_could_not_be_compared_is_said_and_ends_nothing() {
    let d = dir();
    let copy = d.0.join("copy");
    data(&copy, "2.41-12+deb13u1");
    let (conn, guard) = a_guard(&copy);
    let look = |release: &str| compare(&guard, &conn, read_well(), &found(STATUS, release)).unwrap().0;
    let server = || guard.server.found().unwrap();
    assert!(look("13") && server().complete());
    assert_eq!((server().findings_count, kept(&conn)), (2, 2));
    // A manifest from the future: nothing was compared.
    let manifest = std::fs::read_to_string(copy.join(MANIFEST)).unwrap();
    let day = |n: i64| clock::stored(clock::now() + clock::secs(86_400 * n))[..19].to_string();
    std::fs::write(copy.join(MANIFEST), manifest.replace(&manifest[manifest.find("fetched_at").unwrap() + 13..][..19], &day(3))).unwrap();
    assert!(!look("13") && !server().complete());
    assert_eq!(kept(&conn), 2);
    std::fs::write(copy.join(MANIFEST), &manifest).unwrap();
    // No entry about Debian's release of the image.
    assert!(look("14"));
    assert_eq!((server().complete(), server().not_compared_count, kept(&conn)), (false, 1, 2));
    // An entry that is cut off.
    std::fs::write(copy.join("Debian/DEBIAN-CVE-1.json"), r#"{"id":"DEBIAN-CVE-1","aff"#).unwrap();
    for n in 3..6 {
        std::fs::write(copy.join(format!("Debian/DEBIAN-CVE-{n}.json")), json!({ "id": format!("DEBIAN-CVE-{n}"), "affected": [{ "package": { "ecosystem": "Debian:13", "name": "other" }, "versions": ["1"] }] }).to_string()).unwrap();
    }
    std::fs::write(copy.join(MANIFEST), manifest.replace("\"files\":2", "\"files\":5")).unwrap();
    assert!(look("13"));
    assert_eq!((server().complete(), server().database.incomplete.as_slice(), kept(&conn)), (false, &["Debian".to_string()][..], 2));
}

/// Another release than those of today, a name in capitals, and an image none of
/// whose packages is in the data.
#[test]
fn an_image_is_compared_by_its_own_release_and_names() {
    let d = dir();
    let copy = d.0.join("copy");
    data(&copy, "2.41-12+deb13u1");
    let entry = |name: &str| std::fs::read_to_string(copy.join(name)).unwrap();
    std::fs::write(copy.join("crates.io/GHSA-3.json"), entry("crates.io/GHSA-3.json").replace("\"cargo\"", "\"Cargo\"")).unwrap();
    std::fs::write(copy.join("Debian/DEBIAN-CVE-2.json"), entry("Debian/DEBIAN-CVE-2.json").replace("Debian:13", "Debian:14")).unwrap();
    let (conn, guard) = a_guard(&copy);
    compare(&guard, &conn, read_well(), &found(STATUS, "14")).unwrap();
    let s = guard.server.found().unwrap();
    assert_eq!((s.compared, s.not_compared_count, s.findings_count, s.without_repair), (2, 0, 1, 1), "{s:?}");
    assert_eq!(s.findings[0].finding.id, "GHSA-3");
    compare(&guard, &conn, read_well(), &found(&STATUS.replace("glibc", "nothing-known"), "13")).unwrap();
    assert!(guard.server.found().unwrap().complete());
}

/// An image that could not be read is looked at again, also when its file is
/// the same; the data are read again only when the answer is another.
#[test]
fn an_image_that_could_not_be_read_is_looked_at_again() {
    let d = dir();
    let copy = d.0.join("copy");
    data(&copy, "2.41-12+deb13u1");
    let (conn, guard) = a_guard(&copy);
    let image = d.0.join("image");
    std::fs::write(&image, "no image").unwrap();
    let places = Places { images: vec![("image_c", image)], ..Default::default() };
    tick(&guard, &places, &conn).unwrap();
    let first = guard.server.found().unwrap();
    assert!(first.things[0].problem.is_some() && !first.complete());
    tick(&guard, &places, &conn).unwrap();
    assert_eq!(guard.server.found().unwrap().checked_at, first.checked_at, "nothing changed");
    // As if the tool had said something else then.
    guard.server.seen.lock().unwrap().as_mut().unwrap().1[0].problem = Some("another reason".into());
    tick(&guard, &places, &conn).unwrap();
    assert_ne!(guard.server.found().unwrap().checked_at, first.checked_at);
}

/// A server whose languages are all plugins has no image of its own, and may
/// have blocks.
#[test]
fn a_block_is_looked_at_without_an_image_of_the_server() {
    let d = dir();
    let copy = d.0.join("copy");
    data(&copy, "2.41-12+deb13u1");
    let (conn, guard) = a_guard(&copy);
    let file = d.0.join("block");
    std::fs::write(&file, "x").unwrap();
    let places = Places { blocks: vec![("block_meson".to_string(), file)], ..Default::default() };
    tick_by(&guard, &places, &conn, &|_, name| image(name)).unwrap();
    let found = guard.server.found().expect("a look");
    assert_eq!((found.things[0].what.as_str(), found.things[0].problem.as_deref()), ("block_meson", None));
    assert!(found.things[0].parts > 0);
}

/// The data go away after a good look: what was found stays, and nobody is told
/// any more that nothing else is known.
#[test]
fn data_that_go_away_are_told_and_end_nothing() {
    let d = dir();
    let copy = d.0.join("copy");
    data(&copy, "2.41-12+deb13u1");
    let (conn, guard) = a_guard(&copy);
    let file = d.0.join("image");
    std::fs::write(&file, "x").unwrap();
    let places = Places { images: vec![("image_rust", file)], ..Default::default() };
    let look = || tick_by(&guard, &places, &conn, &|_, name| image(name)).unwrap();
    look();
    let server = || guard.server.found().unwrap();
    assert!(server().complete() && kept(&conn) == 1, "{:?}", server());
    let manifest = std::fs::read_to_string(copy.join(MANIFEST)).unwrap();
    let dated = |days: i64| manifest.replace(&manifest[manifest.find("fetched_at").unwrap() + 13..][..19], &clock::stored(clock::now() + clock::secs(86_400 * days))[..19]);
    for (text, state) in [(None, "missing"), (Some("{".to_string()), "damaged"), (Some(dated(3)), "damaged")] {
        match text {
            Some(text) => std::fs::write(copy.join(MANIFEST), text).unwrap(),
            None => std::fs::remove_file(copy.join(MANIFEST)).unwrap(),
        }
        look();
        assert_eq!((server().complete(), server().database.state.as_str(), server().findings_count, kept(&conn)), (false, state, 1, 1));
        std::fs::write(copy.join(MANIFEST), &manifest).unwrap();
        look();
        assert!(server().complete());
    }
    // The same data, only older.
    assert!(!server().database.stale);
    let at = server().checked_at;
    std::fs::write(copy.join(MANIFEST), dated(-9)).unwrap();
    look();
    assert_eq!((server().database.stale, server().database.age_days, server().checked_at), (true, Some(9), at));
}

/// All that is read of an image comes from one file, and one for Rust names its Cargo.
#[test]
fn an_image_is_one_file_and_names_its_cargo() {
    let d = dir();
    let (file, other) = (d.0.join("image"), d.0.join("other"));
    let write = |p: &Path| {
        std::fs::write(p, "same size").unwrap();
        std::fs::File::options().write(true).open(p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    };
    write(&file);
    write(&other);
    let places = |what: &'static str| Places { images: vec![(what, file.clone())], ..Default::default() };
    let before = places("image_c").mark();
    // Another file in its place while it is read, of the same size and time.
    let (things, parts) = look(&places("image_c"), &|path, name| {
        if name.contains("dpkg") {
            std::fs::rename(&other, path).unwrap();
        }
        image(name)
    });
    assert!(things[0].problem.as_ref().is_some_and(|p| p.contains("replaced")) && parts.is_empty(), "{things:?}");
    assert_ne!(places("image_c").mark(), before);
    let without_cargo = |_: &Path, name: &str| if name.contains("channel") { Err("no such file".to_string()) } else { image(name) };
    let (things, parts) = look(&places("image_rust"), &without_cargo);
    assert!(things[0].problem.as_ref().is_some_and(|p| p.contains("Cargo")) && parts.len() == 1, "{things:?}");
    assert!(look(&places("image_c"), &without_cargo).0[0].problem.is_none());
    // A block is looked at like an image, under its own name.
    let with_block = Places { blocks: vec![("block_meson".to_string(), other.clone())], ..places("image_c") };
    write(&other);
    assert_ne!(with_block.mark(), places("image_c").mark());
    let (things, parts) = look(&with_block, &without_cargo);
    assert_eq!(things.iter().map(|t| t.what.as_str()).collect::<Vec<_>>(), ["image_c", "block_meson"]);
    assert!(parts.values().all(|p| p.contains("block_meson")) && things[1].problem.is_none(), "{things:?}");
}

/// A program that looks into a file ends in time, and an answer that is cut off is none.
#[test]
fn an_answer_has_limits_of_time_and_size() {
    let sh = |text: &str, seconds| answer(Path::new("/bin/sh"), &["-c", text], seconds);
    assert_eq!(sh("echo yes", 20).unwrap(), b"yes\n");
    let start = std::time::Instant::now();
    assert!(sh("sleep 60", 1).is_err() && start.elapsed() < std::time::Duration::from_secs(30));
    assert!(sh("head -c 20000000 /dev/zero", 20).is_err() && sh("true", 20).is_err() && sh("echo no; exit 1", 20).is_err());
}
