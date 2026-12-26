//! `koval job status --write-recipe FILE --pin`: works out, once and on the
//! person's own computer, what the project does not say about a source its
//! build downloads: the digest of an archive or the commit behind a tag. The
//! addresses are the project's words, so they are held to the rules the server
//! has for `[[fetch]]`: https, no user name, only public addresses.
//!
//! What comes back is what the server at the address gives today. It is
//! hashed, never unpacked or run, and kept only in the folder a person names
//! (`--pin-dir`).

use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang::{self, Text};
use koval_client::text;
use reqwest::blocking::Client;
use reqwest::Url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// Redirects of a download followed, each to an address that passes the rules.
const MAX_REDIRECTS: usize = 5;
/// Largest archive, as the server's default limit of a whole source.
const MAX_BYTES: u64 = 4 << 30;
const TIMEOUT: Duration = Duration::from_secs(600);

/// How an address is looked up; tests use a server of this computer.
pub struct Rules {
    pub resolve: fn(&str, u16) -> Vec<IpAddr>,
    /// Plain http to this computer (tests only).
    pub local: bool,
}

pub const PUBLIC: Rules = Rules { resolve: |host, port| (host, port).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect()).unwrap_or_default(), local: false };

fn refused(name: &str, why: Text) -> KovalError {
    KovalError::new(ErrorCode::UsageGeneric, text!("no entry for '{name}' could be worked out: {why}", name = koval_client::text::one_line(name), why))
}

/// The address, and the only socket addresses to connect to.
fn checked(url: &str, rules: &Rules) -> Result<(Url, Vec<SocketAddr>), Text> {
    let parsed = Url::parse(url).map_err(|_| text!("the address cannot be read"))?;
    if !(parsed.scheme() == "https" || (rules.local && parsed.scheme() == "http")) || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(text!("the address is not https, or it has a user name"));
    }
    let host = parsed.host_str().unwrap_or("").to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addresses = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => (rules.resolve)(&host, port),
    };
    if addresses.is_empty() {
        return Err(text!("the name {host} cannot be resolved", host));
    }
    if !rules.local && addresses.iter().any(|a| koval_source::address::is_forbidden_ip(*a)) {
        return Err(text!("the address leads into a network that is not public"));
    }
    Ok((parsed, addresses.into_iter().map(|a| SocketAddr::new(a, port)).collect()))
}

fn client(url: &Url, addresses: &[SocketAddr]) -> Result<Client, Text> {
    let mut b = Client::builder().redirect(reqwest::redirect::Policy::none()).user_agent("koval").timeout(TIMEOUT);
    if let Some(host) = url.domain() {
        b = b.resolve_to_addrs(host, addresses);
    }
    b.build().map_err(|_| text!("the download cannot be started"))
}

/// The digests of one download, by their keys in `[[fetch]]`.
struct Digests([(&'static str, String); 3]);

impl Digests {
    fn of(&self, algorithm: &str) -> &str {
        self.0.iter().find(|d| d.0 == algorithm).map_or("", |d| &d.1)
    }
}

/// Downloads `url`, into `keep` when given, and returns the final address with
/// the digests.
fn archive(url: &str, rules: &Rules, mut keep: Option<&mut std::fs::File>) -> Result<(String, Digests), Text> {
    let start = Instant::now();
    let mut at = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let (parsed, addresses) = checked(&at, rules)?;
        let mut answer = client(&parsed, &addresses)?.get(parsed.clone()).send().map_err(|_| text!("the connection failed"))?;
        let status = answer.status();
        if status.is_redirection() {
            let to = answer.headers().get("location").and_then(|l| l.to_str().ok()).and_then(|l| parsed.join(l).ok());
            at = to.ok_or_else(|| text!("the server redirects to nowhere"))?.to_string();
            continue;
        }
        if !status.is_success() {
            return Err(text!("the server at the address answers {status}", status = status.as_u16()));
        }
        if at.contains(['?', '#']) {
            return Err(text!("the download is redirected to a temporary address, which cannot be named; name the source with git and commit, or another address of it"));
        }
        let (mut sha256, mut sha384, mut sha512) = (Sha256::new(), Sha384::new(), Sha512::new());
        let (mut total, mut chunk) = (0u64, vec![0u8; 64 * 1024]);
        let mut first = Vec::new();
        loop {
            let n = answer.read(&mut chunk).map_err(|_| text!("the connection failed"))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_BYTES || start.elapsed() > TIMEOUT {
                return Err(text!("the download is too large or takes too long"));
            }
            if first.len() < 16 {
                first.extend_from_slice(&chunk[..n.min(16)]);
            }
            sha256.update(&chunk[..n]);
            sha384.update(&chunk[..n]);
            sha512.update(&chunk[..n]);
            if let Some(file) = &mut keep {
                file.write_all(&chunk[..n]).map_err(|e| text!("the archive cannot be kept: {e}", e = lang::io(&e)))?;
            }
        }
        if first.starts_with(b"PK\x03\x04") {
            return Err(text!("it is a zip archive, and the server unpacks tar archives only"));
        }
        if first.starts_with(b"<") || first.is_empty() {
            return Err(text!("the address gives a web page or nothing, not an archive"));
        }
        let digests = [("sha256", format!("{:x}", sha256.finalize())), ("sha384", format!("{:x}", sha384.finalize())), ("sha512", format!("{:x}", sha512.finalize()))];
        return Ok((at, Digests(digests)));
    }
    Err(text!("the server redirects too often"))
}

/// [`archive`], kept in `dir` as `<name>-<sha256>` when it is given.
fn kept_archive(name: &str, url: &str, rules: &Rules, dir: Option<&Path>) -> Result<(String, Digests), Text> {
    let Some(dir) = dir else { return archive(url, rules, None) };
    let io = |e: std::io::Error| text!("the archive cannot be kept: {e}", e = lang::io(&e));
    if name.starts_with('.') || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b)) {
        return Err(text!("the name cannot be the name of a file"));
    }
    std::fs::create_dir_all(dir).map_err(io)?;
    let part = dir.join(format!("{name}.{}.part", std::process::id()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(io)?;
    let done = archive(url, rules, Some(&mut file)).and_then(|(at, digests)| {
        std::fs::rename(&part, dir.join(format!("{name}-{}", digests.of("sha256")))).map_err(io)?;
        Ok((at, digests))
    });
    if done.is_err() {
        std::fs::remove_file(&part).ok();
    }
    done
}

/// Whether this `git` connects only to the addresses it is told
/// (`http.curloptResolve`, git 2.37).
fn pins(version: &str) -> bool {
    let mut n = version.trim().trim_start_matches("git version ").split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0)) >= (2, 37)
}

/// `git` that takes nothing from this account or from a repository around it.
fn git(local: bool) -> Command {
    let mut c = Command::new("git");
    for (name, _) in std::env::vars_os() {
        let n = name.to_string_lossy();
        if n.starts_with("GIT_") && n != "GIT_SSL_CAINFO" {
            c.env_remove(&name);
        }
    }
    c.env("HOME", "/nonexistent")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", if local { "https:http" } else { "https" })
        .current_dir("/");
    c
}

/// The commit that a tag, or else a branch, of a repository names now.
fn commit(url: &str, git_ref: &str, rules: &Rules) -> Result<String, Text> {
    let (parsed, addresses) = checked(url, rules)?;
    if git_ref.is_empty() || git_ref.starts_with('-') || git_ref.contains(|c: char| c.is_control() || c.is_whitespace() || "*?[:^~\\".contains(c)) {
        return Err(text!("the name of the tag cannot be used"));
    }
    let bare = git_ref.trim_start_matches("refs/tags/").trim_start_matches("refs/heads/").trim_start_matches("origin/");
    let (tag, peeled, branch) = (format!("refs/tags/{bare}"), format!("refs/tags/{bare}^{{}}"), format!("refs/heads/{bare}"));
    let list: Vec<String> = addresses.iter().map(|a| match a.ip() { IpAddr::V4(v) => v.to_string(), IpAddr::V6(v) => format!("[{v}]") }).collect();
    let pinned = format!("http.curloptResolve={}:{}:{}", parsed.host_str().unwrap_or(""), parsed.port_or_known_default().unwrap_or(443), list.join(","));
    let cannot = |e: std::io::Error| text!("git cannot be started: {e}", e = lang::io(&e));
    let version = git(rules.local).arg("--version").output().map_err(cannot)?;
    if !pins(&String::from_utf8_lossy(&version.stdout)) {
        return Err(text!("this needs git 2.37 or newer"));
    }
    let mut c = git(rules.local);
    for option in ["credential.helper=", "http.followRedirects=false", &pinned] {
        c.args(["-c", option]);
    }
    let out = c
        .args(["ls-remote", "--", url, &tag, &peeled, &branch])
        .output()
        .map_err(cannot)?;
    if !out.status.success() {
        return Err(text!("git cannot read the repository at the address"));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // An annotated tag is an object of its own; `^{}` is the commit it names.
    let found = [&peeled, &tag, &branch].iter().find_map(|want| text.lines().find_map(|l| l.split_once('\t').filter(|(_, r)| r == *want).map(|(id, _)| id.to_string())));
    found
        .filter(|id| matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| text!("the repository has no tag or branch {git_ref}", git_ref))
}

/// Entries of `[[fetch]]` for the downloads that the project left incomplete,
/// and every archive's final address. `known` are the entries the server gave.
pub fn entries(downloads: &[Value], known: &[Value], rules: &Rules, dir: Option<&Path>, tell: &mut dyn FnMut(String)) -> Result<Vec<Value>, KovalError> {
    let mut out = known.to_vec();
    for d in downloads {
        let name = d["name"].as_str().unwrap_or("");
        let url = d["url"].as_str().unwrap_or("");
        let git = d["git"].as_bool() == Some(true);
        let problem = d["problem"].as_str();
        if !matches!(problem, None | Some("no_digest" | "no_commit")) || (git && problem.is_none()) {
            continue;
        }
        tell(koval_client::text::one_line(&format!("{name}: {url}")));
        let entry = if git {
            let id = commit(url, d["git_ref"].as_str().unwrap_or(""), rules).map_err(|why| refused(name, why))?;
            json!({ "name": name, "git": url, "commit": id })
        } else {
            let (at, digests) = kept_archive(name, url, rules, dir).map_err(|why| refused(name, why))?;
            // What the project says stays the measure; only the address may be another.
            let mut kept = known.iter().find(|k| k["name"] == d["name"]).cloned();
            if let Some(k) = &mut kept {
                // Held against the digest the project names, of whatever kind.
                let same = ["sha256", "sha384", "sha512"].iter().filter_map(|a| Some((a, k[*a].as_str()?))).all(|(a, want)| digests.of(a) == want);
                if !same {
                    return Err(refused(name, text!("the server at the address sends another content than the digest in the project says")));
                }
                k["url"] = at.as_str().into();
            }
            kept.unwrap_or_else(|| json!({ "name": name, "url": at, "sha256": digests.of("sha256") }))
        };
        out.retain(|k| k["name"] != d["name"]);
        out.push(entry);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const LOCAL: Rules = Rules { resolve: |_, _| vec![IpAddr::from([127, 0, 0, 1])], local: true };

    /// Answers by path; `/to/x` redirects to `/x`.
    fn server(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut b = [0u8; 8192];
                let n = c.read(&mut b).unwrap_or(0);
                let request = String::from_utf8_lossy(&b[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("").to_string();
                let answer = if let Some(to) = path.strip_prefix("/to") {
                    format!("HTTP/1.1 302 X\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
                } else if let Some((_, data)) = files.iter().find(|(p, _)| *p == path) {
                    [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).as_bytes(), data].concat()
                } else {
                    b"HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                };
                let _ = c.write_all(&answer);
            }
        });
        at
    }

    fn one(d: Value, known: &[Value]) -> Result<Vec<Value>, KovalError> {
        entries(&[d], known, &LOCAL, None, &mut |_| ())
    }

    #[test]
    fn an_archive_gets_its_digest_and_its_final_address() {
        let data = b"\x1f\x8b some archive".to_vec();
        let sha = format!("{:x}", Sha256::digest(&data));
        let at = server(vec![("/a.tgz", data), ("/a.zip", b"PK\x03\x04".to_vec()), ("/page", b"<html>".to_vec()), ("/a.tgz?sig=1", b"\x1f\x8b".to_vec())]);
        let d = |path: &str| json!({ "name": "lib", "url": format!("{at}{path}"), "git": false, "problem": "no_digest" });
        for path in ["/a.tgz", "/to/a.tgz", "/to/to/a.tgz"] {
            assert_eq!(one(d(path), &[]).unwrap(), [json!({ "name": "lib", "url": format!("{at}/a.tgz"), "sha256": sha })], "{path}");
        }
        for path in ["/missing", "/a.zip", "/page", "/to/a.tgz?sig=1", "/to/to/to/to/to/to/to/a.tgz"] {
            assert!(one(d(path), &[]).is_err(), "{path}");
        }
        // The project's own digest is held against what comes.
        let complete = json!({ "name": "lib", "url": format!("{at}/to/a.tgz"), "git": false });
        let known = |s: &str| [json!({ "name": "lib", "url": format!("{at}/to/a.tgz"), "sha256": s })];
        assert_eq!(one(complete.clone(), &known(&sha)).unwrap(), [json!({ "name": "lib", "url": format!("{at}/a.tgz"), "sha256": sha })]);
        assert!(one(complete.clone(), &known(&"0".repeat(64))).is_err());
        for (algorithm, right) in [("sha384", format!("{:x}", Sha384::digest(b"\x1f\x8b some archive"))), ("sha512", format!("{:x}", Sha512::digest(b"\x1f\x8b some archive")))] {
            let known = |s: &str| [json!({ "name": "lib", "url": format!("{at}/to/a.tgz"), algorithm: s })];
            assert_eq!(one(complete.clone(), &known(&right)).unwrap(), [json!({ "name": "lib", "url": format!("{at}/a.tgz"), algorithm: right })]);
            assert!(one(complete.clone(), &known(&"0".repeat(right.len()))).is_err(), "{algorithm}");
        }
        // Kept only where a person says, and nothing half finished.
        let dir = std::env::temp_dir().join(format!("koval_pin_dir_{}", std::process::id()));
        entries(&[d("/a.tgz")], &[], &LOCAL, Some(&dir), &mut |_| ()).unwrap();
        assert!(entries(&[d("/page")], &[], &LOCAL, Some(&dir), &mut |_| ()).is_err());
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, [format!("lib-{sha}")]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn addresses_of_a_project_do_not_reach_into_this_network() {
        for ip in ["127.0.0.1", "10.0.0.1", "192.168.1.1", "169.254.169.254", "[::1]", "[fd00::1]"] {
            assert!(checked(&format!("https://{ip}/a"), &PUBLIC).is_err(), "{ip}");
        }
        let inside = Rules { resolve: |_, _| vec![IpAddr::from([93, 184, 216, 34]), IpAddr::from([192, 168, 1, 1])], local: false };
        assert!(checked("https://example.com/a", &inside).is_err());
        for url in ["http://example.com/a", "file:///etc/passwd", "https://u:p@example.com/a", "ext::sh"] {
            assert!(checked(url, &inside).is_err(), "{url}");
        }
        assert!(commit("https://example.com/a", "--upload-pack=x", &LOCAL).is_err());
    }

    /// What `f` gives within ten seconds.
    fn soon<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(f()));
        wait.recv_timeout(Duration::from_secs(10)).expect("still waiting")
    }

    /// A server that sends `start` and then nothing, and keeps the connection.
    fn stalling(start: &'static [u8]) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for mut c in l.incoming().flatten() {
                let _ = c.read(&mut [0u8; 8192]);
                let _ = c.write_all(start);
                open.push(c);
            }
        });
        at
    }

    #[test]
    fn a_server_that_stalls_does_not_hold_the_command() {
        let at = stalling(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 1000000\r\n\r\n");
        soon(move || assert!(commit(&format!("{at}/r"), "v1", &LOCAL).is_err()));
    }

    #[test]
    fn a_web_page_and_a_zip_are_known_by_their_first_bytes() {
        for start in [&b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\n<html>"[..], b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\nPK\x03\x04more"] {
            let d = json!({ "name": "lib", "url": format!("{}/a", stalling(start)), "git": false, "problem": "no_digest" });
            soon(move || assert!(one(d, &[]).is_err()));
        }
    }

    #[test]
    fn all_downloads_share_one_limit() {
        // In tests 8 MiB: one of 5 is taken, two are not.
        let mut data = b"\x1f\x8b".to_vec();
        data.resize(5 << 20, 0);
        let at = server(vec![("/a", data)]);
        let d = |n: usize| json!({ "name": format!("n{n}"), "url": format!("{at}/a"), "git": false, "problem": "no_digest" });
        let get = |n: usize| entries(&(0..n).map(d).collect::<Vec<_>>(), &[], &LOCAL, None, &mut |_| ());
        assert_eq!(get(1).unwrap().len(), 1);
        assert!(get(2).is_err());
        // More entries than a table may have: nothing is asked for.
        let many: Vec<Value> = (0..33).map(|n| json!({ "name": format!("n{n}"), "url": "https://koval.invalid/a", "git": false, "problem": "no_digest" })).collect();
        let mut told = 0;
        assert!(entries(&many, &[], &LOCAL, None, &mut |_| told += 1).is_err());
        assert_eq!(told, 0);
    }

    /// The same text must be the same address for every program that reads it.
    #[test]
    fn an_address_is_written_plainly() {
        let public = Rules { resolve: |_, _| vec![IpAddr::from([93, 184, 216, 34])], local: false };
        for url in [
            "https://example.com\\@other.example/a", "https:\\\\example.com/a", "https://example.com./a", "https://exam%70le.com/a", "https://ex\u{e4}mple.com/a",
            "https://example.com/\u{202e}a", " https://example.com/a", "https://example.com/a\nb", "https:///example.com/a", "https://example.com:/a", "https://93.184.8738/a",
        ] {
            assert!(checked(url, &public).is_err(), "{url:?}");
        }
        for url in ["https://example.com/a", "https://Example.com:8443/a", "https://example.com:443/a", "https://93.184.216.34/a", "https://example.com/a?b=c"] {
            assert!(checked(url, &public).is_ok(), "{url:?}");
        }
        // The address of a repository is written into the table as it is.
        assert!(commit("https://example.com/a?b=c", "v1", &public).is_err());
    }

    #[test]
    fn an_old_git_is_not_asked() {
        for (v, ok) in [("git version 2.37.0", true), ("git version 2.43.0\n", true), ("git version 3.0", true), ("git version 2.36.9", false), ("?", false), ("", false)] {
            assert_eq!(pins(v), ok, "{v}");
        }
    }

    #[test]
    fn a_tag_becomes_the_commit_it_names() {
        let have = Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success());
        if !have {
            return;
        }
        let d = std::env::temp_dir().join(format!("koval_pin_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let git = |args: &[&str]| {
            let o = Command::new("git").arg("-C").arg(&d).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "tag.gpgsign=false", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
            assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "c"]);
        git(&["tag", "-a", "v1", "-m", "t"]);
        git(&["tag", "light"]);
        // The files of git's plain ("dumb") protocol over http.
        git(&["update-server-info"]);
        let read = |p: &str| std::fs::read(d.join(".git").join(p)).unwrap();
        let at = server(vec![("/r/info/refs?service=git-upload-pack", read("info/refs")), ("/r/info/refs", read("info/refs")), ("/r/HEAD", read("HEAD"))]);
        let head = git(&["rev-parse", "HEAD"]);
        assert_ne!(git(&["rev-parse", "v1"]), head, "an annotated tag is an object of its own");
        for name in ["v1", "refs/tags/v1", "light", "main", "origin/main"] {
            assert_eq!(commit(&format!("{at}/r"), name, &LOCAL).ok(), Some(head.clone()), "{name}");
        }
        assert!(commit(&format!("{at}/r"), "v2", &LOCAL).is_err());
        assert!(commit(&format!("{at}/to/r"), "v1", &LOCAL).is_err(), "no redirect: the server would follow none either");
        let e = one(json!({ "name": "lib", "url": format!("{at}/r"), "git": true, "git_ref": "v1", "problem": "no_commit" }), &[]).unwrap();
        assert_eq!(e, [json!({ "name": "lib", "git": format!("{at}/r"), "commit": head })]);
        std::fs::remove_dir_all(d).ok();
    }
}
