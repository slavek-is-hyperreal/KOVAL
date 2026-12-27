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
    let places = Places { images, kernel: var("KOVAL_GUARD_KERNEL").map(PathBuf::from), firecracker: var("KOVAL_GUARD_FC").map(PathBuf::from) };
    let memory = || std::fs::read_to_string("/proc/self/status").unwrap().lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS")).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(", ");
    for turn in ["first", "again"] {
        let start = std::time::Instant::now();
        tick(&guard, &places, &conn).unwrap();
        println!("SELF {turn}: {:?}, {}", start.elapsed(), memory());
    }
    println!("SELF {}", serde_json::to_string(&guard.server.found().unwrap()).unwrap());
}
