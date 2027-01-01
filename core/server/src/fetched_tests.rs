//! Fetching with small made-up archives from a server of this test. The
//! process that unpacks is tested in `tests/unpack.rs`.

use super::*;
use sha2::Digest;
use std::sync::{Arc, Mutex};

struct Dir(PathBuf);
impl Dir {
    fn new() -> Dir {
        let d = std::env::temp_dir().join(format!("koval_fetched_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("checkout")).unwrap();
        Dir(d)
    }
    fn get(&self, sources: &[FetchedSource]) -> Result<PathBuf, String> {
        fetch(sources, &self.0.join("checkout"), &self.0.join("meta"), 60).map(|(dir, _)| dir).map_err(String::from)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

type Answer = Box<dyn Fn(&str) -> Vec<u8> + Send>;

/// Serves `answer(path)` for `https://fetched.invalid/<unique>/`; returns that
/// address and the paths that were asked for.
fn server(answer: Answer) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}/a.tar.gz", l.local_addr().unwrap());
    let url = format!("https://fetched.invalid/{}/a.tar.gz", uuid::Uuid::new_v4());
    crate::worker::test_remotes::serve(&url, Path::new(&at));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut b = [0u8; 8192];
            let n = c.read(&mut b).unwrap_or(0);
            let path = String::from_utf8_lossy(&b[..n]).split(' ').nth(1).unwrap_or("").to_string();
            // Noted first: who has the answer may look at once.
            log.lock().unwrap().push(path.clone());
            let _ = c.write_all(&answer(&path));
        }
    });
    (url, seen)
}

fn ok(data: &[u8]) -> Vec<u8> {
    [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).as_bytes(), data].concat()
}

fn status(line: &str) -> Vec<u8> {
    format!("HTTP/1.1 {line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
}

/// An archive of these files, packed by tar with this option (`-z`, `-J`, ...).
fn pack(d: &Dir, option: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let src = d.0.join(format!("pack-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&src).unwrap();
    for (name, text) in files {
        let p = src.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let o = std::process::Command::new("tar").args(["-c", option, "-f", "-", "-C"]).arg(&src).arg(".").output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

fn source(url: &str, data: &[u8]) -> FetchedSource {
    FetchedSource { name: "lib".into(), url: url.into(), digest: format!("sha256:{:x}", sha2::Sha256::digest(data)), subdir: None }
}

#[test]
fn an_archive_is_checked_and_unpacked_beside_the_project() {
    let d = Dir::new();
    for (option, files) in [("-z", &[("lib-1.2/a.c", "one"), ("lib-1.2/b/c.h", "two")][..]), ("-z", &[("a.c", "one"), ("b/c.h", "two")]), ("-v", &[("x/a.c", "one"), ("x/b/c.h", "two")])] {
        let data = pack(&d, option, files);
        let served = data.clone();
        let (url, _) = server(Box::new(move |_| ok(&served)));
        let dir = d.get(&[source(&url, &data)]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("lib/a.c")).unwrap(), "one", "{files:?}");
        assert_eq!(std::fs::read_to_string(dir.join("lib/b/c.h")).unwrap(), "two");
        assert_eq!(std::fs::read_dir(d.0.join("checkout")).unwrap().count(), 0, "nothing in the project");
        std::fs::remove_dir_all(d.0.join("meta")).unwrap();
    }
}

#[test]
fn stronger_digests_are_compared_too() {
    let d = Dir::new();
    let data = pack(&d, "-z", &[("a", "x")]);
    let served = data.clone();
    let (url, _) = server(Box::new(move |_| ok(&served)));
    for (digest, good) in [
        (format!("sha384:{:x}", sha2::Sha384::digest(&data)), true),
        (format!("sha512:{:x}", sha2::Sha512::digest(&data)), true),
        (format!("sha512:{}", "0".repeat(128)), false),
    ] {
        let r = d.get(&[FetchedSource { digest: digest.clone(), ..source(&url, &data) }]);
        assert_eq!(r.is_ok(), good, "{digest}: {r:?}");
        std::fs::remove_dir_all(d.0.join("meta")).unwrap();
    }
}

/// The server at the address changes what it sends: refused, with both digests.
#[test]
fn another_content_is_refused() {
    let d = Dir::new();
    let (first, second) = (pack(&d, "-z", &[("a", "good")]), pack(&d, "-z", &[("a", "evil")]));
    let (a, b, n) = (first.clone(), second.clone(), std::sync::atomic::AtomicU32::new(0));
    let (url, seen) = server(Box::new(move |_| ok(if n.fetch_add(1, Ordering::SeqCst) == 0 { &a } else { &b })));
    let s = source(&url, &first);
    d.get(std::slice::from_ref(&s)).unwrap();
    // One download: what was hashed is what is unpacked.
    assert_eq!(seen.lock().unwrap().len(), 1);
    std::fs::remove_dir_all(d.0.join("meta")).unwrap();
    let e = d.get(&[s]).unwrap_err();
    assert!(e.starts_with(CODE) && e.contains("another content") && e.contains(&format!("{:x}", sha2::Sha256::digest(&second))), "{e}");
    assert!(!d.0.join("meta/fetched/lib").exists());
}

#[test]
fn a_redirect_is_not_followed_and_its_end_is_named_only_when_it_could_stand_in_the_table() {
    let d = Dir::new();
    for (to, named) in [("https://example.com/final.tar.gz", true), ("https://example.com/f?token=secret", false), ("http://169.254.169.254/x", false), ("https://10.0.0.1/x", false), ("/b.tar.gz", false)] {
        let line = format!("302 Found\r\nLocation: {to}");
        let (url, seen) = server(Box::new(move |_| status(&line)));
        let e = d.get(&[source(&url, b"x")]).unwrap_err();
        assert!(e.starts_with(CODE) && e.contains("redirect"), "{e}");
        assert_eq!(e.contains(to), named, "{e}");
        assert!(!e.contains("secret") && !e.contains("169.254"), "{e}");
        assert_eq!(seen.lock().unwrap().len(), 1, "{to}");
    }
    let (url, _) = server(Box::new(|_| status("404 Not Found")));
    assert!(d.get(&[source(&url, b"x")]).unwrap_err().contains("404"));
}

/// A name that leads to this computer: refused before a connection, also when
/// the digest is right. Nothing of the test stands between here and the resolver.
#[test]
fn a_name_with_a_private_address_is_never_connected_to() {
    let d = Dir::new();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.set_nonblocking(true).unwrap();
    let url = format!("https://localhost:{}/a.tar.gz", l.local_addr().unwrap().port());
    for digest in [format!("sha256:{}", "1".repeat(64)), format!("gitCommit:{}", "1".repeat(40))] {
        let e = d.get(&[FetchedSource { name: "lib".into(), url: url.clone(), digest: digest.clone(), subdir: None }]).unwrap_err();
        assert!(e.starts_with(CODE) && e.contains("not public"), "{digest}: {e}");
        assert!(l.accept().is_err(), "{digest}: connected");
    }
}

#[test]
fn hostile_archives_leave_nothing() {
    let d = Dir::new();
    let tar = |script: &str| {
        let work = d.0.join(format!("w-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&work).unwrap();
        let o = std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&work).output().unwrap();
        assert!(o.status.success(), "{script}: {}", String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    for (script, why) in [
        ("mkdir p; ln -s /etc/passwd p/l; tar -cz p", "points to"),
        ("mkdir p; ln -s ../../x p/l; tar -cz p", "points to"),
        ("mkdir p; echo x > p/f; tar -czP --transform 's,^p/f,../../evil,' p/f", "leaves the target"),
        ("mkdir p; echo x > p/f; ln p/f p/g; tar -cz p", "hard link"),
        // The directory at the top goes away: a link may not need it.
        ("mkdir p; echo x > p/f; ln -s ../other p/l; tar -cz p", "points to"),
        ("mkdir p; echo x > p/f; ln -s .. p/l; tar -cz p", "points to"),
        ("mkdir -p p/a; echo x > p/f; ln -s ../../other p/a/l; tar -cz p", "points to"),
        ("mkdir p; echo x > p/f; tar -c p; echo more", "after its end"),
        ("mkfifo f; tar -cz f", "neither a file"),
        ("mkdir p; echo x > p/f; tar -cz p | head -c 60", "archive was not unpacked"),
        ("echo no archive", "archive was not unpacked"),
        ("printf 'PK\\003\\004xxxxxxxx'", "it is a zip"),
        ("tar -cz -T /dev/null", "empty"),
    ] {
        let data = tar(script);
        let served = data.clone();
        let (url, _) = server(Box::new(move |_| ok(&served)));
        let e = d.get(&[source(&url, &data)]).unwrap_err();
        assert!(e.starts_with(CODE) && e.contains(why), "{script}: {e}");
        assert!(!d.0.join("meta/fetched/lib").exists() && !d.0.join("evil").exists(), "{script}");
        std::fs::remove_dir_all(d.0.join("meta")).unwrap();
    }
    // Links between directories stay, with and without a directory at the top.
    for script in ["mkdir -p p/a p/b; echo x > p/b/f; ln -s ../b/f p/a/l; tar -cz p", "mkdir -p a b; echo x > b/f; ln -s ../b/f a/l; tar -cz a b"] {
        let data = tar(script);
        let served = data.clone();
        let (url, _) = server(Box::new(move |_| ok(&served)));
        assert_eq!(std::fs::read_to_string(d.get(&[source(&url, &data)]).unwrap().join("lib/a/l")).unwrap(), "x\n", "{script}");
        std::fs::remove_dir_all(d.0.join("meta")).unwrap();
    }
    // A bomb: 40 MiB of zeros in 40 KiB, against a limit of 10 MiB.
    let bomb = tar("head -c 41943040 /dev/zero > z; tar -cz z");
    assert!(bomb.len() < 100_000);
    let (file, into) = (d.0.join("bomb"), d.0.join("into"));
    std::fs::write(&file, bomb).unwrap();
    std::fs::create_dir(&into).unwrap();
    assert!(unpack(&file, &into, 10 << 20, 100).unwrap_err().contains("10 MiB"));
}

#[test]
fn a_commit_is_fetched_without_its_history_and_submodules() {
    let d = Dir::new();
    let repo = d.0.join("repo");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    let git = |args: &[&str]| {
        let o = std::process::Command::new("git").arg("-C").arg(&repo).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("sub/a"), "x").unwrap();
    std::fs::write(repo.join(".gitmodules"), "[submodule \"m\"]\n\tpath = m\n\turl = https://10.0.0.1/m\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "c"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let url = format!("https://fetched.invalid/{}", uuid::Uuid::new_v4());
    crate::worker::test_remotes::serve(&url, &repo);
    let s = |digest: String, subdir: Option<&str>| FetchedSource { name: "lib".into(), url: url.clone(), digest, subdir: subdir.map(str::to_string) };
    let good = format!("gitCommit:{commit}");
    let (dir, bare) = fetch(&[s(good.clone(), Some("sub"))], &d.0.join("checkout"), &d.0.join("meta"), 60).unwrap();
    assert!(dir.join("lib/sub/a").is_file() && !dir.join("lib/.git").exists());
    assert_eq!(bare, ["lib"]);
    for (bad, why) in [(s(format!("gitCommit:{}", "1".repeat(40)), None), "commit"), (s(good, Some("none")), "subdir")] {
        std::fs::remove_dir_all(d.0.join("meta")).unwrap();
        let e = d.get(&[bad]).unwrap_err();
        assert!(e.starts_with(CODE) && e.contains(why), "{e}");
    }
}

/// What CMake and the build get: paths of the VM, never of the project.
#[test]
fn the_build_is_told_where_each_source_is() {
    let one = |name: &str, subdir: Option<&str>| FetchedSource { name: name.into(), url: String::new(), digest: String::new(), subdir: subdir.map(str::to_string) };
    assert!(cmake_args(&[]).is_empty());
    let args = cmake_args(&[one("Foo-x.y", None), one("bar", Some("a/b"))]);
    assert_eq!(args[2..], ["-DFETCHCONTENT_SOURCE_DIR_FOO-X.Y=/run/in/fetched/Foo-x.y", "-DFETCHCONTENT_SOURCE_DIR_BAR=/run/in/fetched/bar/a/b"]);
    assert_eq!(args[0], "-DFETCHCONTENT_FULLY_DISCONNECTED=ON");
}

#[test]
fn a_table_is_written_as_it_is_read() {
    let text = format!(
        "[[fetch]]\nname = \"a\"\nurl = \"https://example.com/a\"\nsha512 = \"{}\"\nsubdir = \"x\"\n[[fetch]]\nname = \"b\"\ngit = \"https://example.com/b\"\ncommit = \"{}\"\n",
        "AB".repeat(64), "c".repeat(40)
    );
    let read = parse(&text).unwrap();
    assert_eq!(read[0].digest, format!("sha512:{}", "ab".repeat(64)));
    let again = toml::to_string(&serde_json::json!({ "fetch": read.iter().map(as_table).collect::<Vec<_>>() })).unwrap();
    assert_eq!(parse(&again).unwrap(), read, "{again}");
    assert_eq!(materials(&read)[1], ("b".into(), "https://example.com/b".into(), "gitCommit".into(), "c".repeat(40)));
}

#[tokio::test]
async fn a_download_uses_a_post_quantum_exchange() {
    let peer = crate::tls_tests::peer();
    let url = format!("https://fetched.invalid/{}/a.tar.gz", uuid::Uuid::new_v4());
    crate::worker::test_remotes::serve(&url, Path::new(&format!("https://localhost:{}/a.tar.gz", peer.port)));
    let (client, address) = client(&url).ok().unwrap();
    assert!(client.get(address).send().await.is_err(), "nobody's certificate");
    crate::tls_tests::post_quantum(peer);
}

/// github.com is such a server (31 Dec 2026).
#[tokio::test]
async fn a_download_takes_an_old_exchange_where_there_is_no_other() {
    use koval_tls::testing::{group, NamedGroup, Peer, Version};
    let peer = Peer::start(&[group::X25519, group::SECP256R1], Version::Any);
    let url = format!("https://fetched.invalid/{}/a.tar.gz", uuid::Uuid::new_v4());
    crate::worker::test_remotes::serve(&url, Path::new(&format!("https://localhost:{}/a.tar.gz", peer.port)));
    let (client, address) = client(&url).ok().unwrap();
    assert!(client.get(address).send().await.is_err(), "nobody's certificate");
    assert_eq!(peer.met().used, Some(NamedGroup::X25519));
}

#[test]
fn an_address_is_no_project_in_either_language() {
    for bad in ["http://example.com/a", "https://u:p@example.com/a", "https://example.com/a?b", "https://exa mple.com/a", "https://example.com:x/"] {
        let line = check_address(bad).unwrap_err().line().unwrap_or_else(|| panic!("{bad}: only English"));
        assert!(!line.en.contains("project") && !line.pl.contains("projekt"), "{line:?}");
    }
}
