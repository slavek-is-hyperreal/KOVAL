//! Where the source of a project and of its submodules may be fetched from.
//!
//! An address is `https`, has no user name or password, and leads to a public
//! address (the rule of webhook destinations, [`crate::webhook::is_forbidden_ip`]),
//! unless the server's administrator names its host in
//! `KOVAL_SOURCE_ALLOW_HOSTS`. `git` is then told to use exactly the addresses
//! that were checked and to follow no redirect. To fetch by name this needs
//! [`MIN_GIT`] or newer.
//!
//! With `HTTPS_PROXY` set the proxy resolves the name again; what it may reach
//! is the proxy's own rule.

use crate::said::{said, Said};
use crate::webhook::{is_forbidden_ip, parse_host_ip};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::OnceLock;
use std::time::Duration;

/// The first `git` with `http.curloptResolve`.
pub const MIN_GIT: (u32, u32) = (2, 37);

/// Hosts, separated by commas, that may have an address that is not public.
pub const ALLOW_ENV: &str = "KOVAL_SOURCE_ALLOW_HOSTS";

const HTTPS_ONLY: &str = koval_lang::known!("Only https:// project URLs are permitted");
const CREDENTIALS: &str = koval_lang::known!("project URL must not contain a user name or password");
pub const NOT_PUBLIC: &str = koval_lang::known!("project URL leads to an address that is not public; the server's administrator can allow the host with KOVAL_SOURCE_ALLOW_HOSTS");
pub const GIT_TOO_OLD: &str = koval_lang::known!("fetching a source by name needs git 2.37 or newer on the server, and the server's git is older or its version cannot be read; tell the administrator");
pub const REDIRECTS: &str = koval_lang::known!("the server at this address answers with a redirect, and KOVAL follows none: give the final address of the repository (often the one ending in .git)");
const NOT_PLAIN: &str = koval_lang::known!("project URL: write the host in its plain form (a name or an address, optionally a port)");

/// Why `git` must not be started.
pub enum Denied {
    Refused(Said),
    /// The name has no address: an ordinary failed fetch.
    Unresolved,
}

const QUERY: &str = koval_lang::known!("project URL must not have a query (?) or a fragment (#)");

fn is_https(url: &str) -> bool {
    url.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

fn authority(url: &str) -> &str {
    url.get(8..).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("")
}

/// True for anything that may carry a user name or a password, whatever the
/// scheme. In an `https` URL that parses, an `@` after the host is part of the path.
fn has_credentials(url: &str) -> bool {
    url.contains('@') && (!is_https(url) || authority(url).contains('@') || reqwest::Url::parse(url).is_err())
}

/// The hosts named in [`ALLOW_ENV`].
pub fn allowed_hosts() -> Vec<String> {
    parse_hosts(&std::env::var(ALLOW_ENV).unwrap_or_default())
}

fn bare(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

fn parse_hosts(list: &str) -> Vec<String> {
    list.split(',').map(|h| bare(h.trim()).to_ascii_lowercase()).filter(|h| !h.is_empty()).collect()
}

fn is_allowed(host: &str, allowed: &[String]) -> bool {
    allowed.iter().any(|a| a.eq_ignore_ascii_case(bare(host)))
}

/// What can be told from the text of the address, without the network.
pub fn check(url: &str, allowed: &[String]) -> Result<reqwest::Url, Said> {
    if has_credentials(url) {
        return Err(Said::stored(CREDENTIALS));
    }
    if !is_https(url) {
        return Err(Said::stored(HTTPS_ONLY));
    }
    if url.len() > 2048 || !url.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return Err(said!("project URL is too long, or it contains whitespace, control, backslash or other characters than plain ASCII (write those as %XX)"));
    }
    // The address is stored, shown and signed; a query may hold a secret.
    if url.contains(['?', '#']) {
        return Err(Said::stored(QUERY));
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| said!("project URL is not a valid URL"))?;
    let host = parsed.host_str().unwrap_or("");
    // `git` and the check must read the same host out of the text.
    let written = authority(url);
    let with_port = format!("{}:{}", host, parsed.port_or_known_default().unwrap_or(443));
    if host.is_empty() || host.ends_with('.') || !(written.eq_ignore_ascii_case(host) || written.eq_ignore_ascii_case(&with_port)) {
        return Err(Said::stored(NOT_PLAIN));
    }
    #[cfg(test)]
    if test_fixtures::is_allowed(url) {
        return Ok(parsed);
    }
    if parse_host_ip(host).is_some_and(is_forbidden_ip) && !is_allowed(host, allowed) {
        return Err(Said::stored(NOT_PUBLIC));
    }
    Ok(parsed)
}

/// The check when a request arrives, before anything is stored. An address
/// with another scheme and no user name is still accepted here and fails as a job.
pub fn check_request(project: &str) -> Result<(), Said> {
    if has_credentials(project) {
        return Err(Said::stored(CREDENTIALS));
    }
    if project.contains(['?', '#']) {
        return Err(Said::stored(QUERY));
    }
    if is_https(project) {
        check(project, &allowed_hosts())?;
    }
    Ok(())
}

fn parse_git_version(out: &str) -> Option<(u32, u32)> {
    let mut parts = out.trim().strip_prefix("git version ")?.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor: String = parts.next()?.chars().take_while(char::is_ascii_digit).collect();
    Some((major, minor.parse().ok()?))
}

/// The version of the `git` on the `PATH`. Kept once it has been read; a
/// failure is not kept. Not run through the job's command runner, which fails
/// for a cancelled job.
fn git_version() -> Option<(u32, u32)> {
    static VERSION: OnceLock<(u32, u32)> = OnceLock::new();
    if let Some(v) = VERSION.get() {
        return Some(*v);
    }
    let v = parse_git_version(&crate::hostgit::version()?)?;
    Some(*VERSION.get_or_init(|| v))
}

/// What the server says at start when its `git` cannot fetch by name.
pub fn start_warning() -> Option<String> {
    let found = match git_version() {
        Some(v) if v >= MIN_GIT => return None,
        Some((major, minor)) => format!("this is {major}.{minor}"),
        None => "its version cannot be read".to_string(),
    };
    Some(format!("WARNING: git 2.37 or newer is needed to fetch sources by name ({found}). Such builds fail until git is updated and the server restarted."))
}

/// Whether a failed `git fetch` (run with `LC_ALL=C` and redirects off) was
/// answered with a redirect. Only this is taken from what `git` says.
pub fn is_redirect(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr).lines().any(|line| {
        line.starts_with("fatal: unable to access ")
            && line.rsplit_once("The requested URL returned error: ").is_some_and(|(_, code)| matches!(code.trim(), "301" | "302" | "303" | "307" | "308"))
    })
}

/// Longest wait for the addresses of one name. The system's resolver knows no
/// cancel and no deadline of a job.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(15);

fn system_resolver(host: &str, port: u16) -> Vec<IpAddr> {
    let host = host.to_string();
    within(RESOLVE_TIMEOUT, move || (host.as_str(), port).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect()).unwrap_or_default())
}

/// What `look_up` finds in this time, else nothing. The thread then ends by itself.
fn within(time: Duration, look_up: impl FnOnce() -> Vec<IpAddr> + Send + 'static) -> Vec<IpAddr> {
    let (found, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || found.send(look_up()));
    wait.recv_timeout(time).unwrap_or_default()
}

/// The addresses of a host by name, when every one of them may be reached.
fn public_addresses(host: &str, port: u16, allowed: &[String], resolve: fn(&str, u16) -> Vec<IpAddr>) -> Result<Vec<IpAddr>, Denied> {
    let addrs = resolve(host, port);
    if addrs.is_empty() {
        return Err(Denied::Unresolved);
    }
    if !is_allowed(host, allowed) && addrs.iter().any(|a| is_forbidden_ip(*a)) {
        return Err(Denied::Refused(Said::stored(NOT_PUBLIC)));
    }
    Ok(addrs)
}

/// For a download that is not `git`'s: the parsed address, and the only
/// socket addresses to connect to (none for a host that is a number).
pub fn checked_addresses(url: &str) -> Result<(reqwest::Url, Vec<SocketAddr>), Denied> {
    addresses_with(url, &allowed_hosts(), system_resolver)
}

fn addresses_with(url: &str, allowed: &[String], resolve: fn(&str, u16) -> Vec<IpAddr>) -> Result<(reqwest::Url, Vec<SocketAddr>), Denied> {
    let parsed = check(url, allowed).map_err(Denied::Refused)?;
    let host = parsed.host_str().unwrap_or("");
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs = match parse_host_ip(host) {
        Some(_) => Vec::new(),
        None => public_addresses(host, port, allowed, resolve)?.into_iter().map(|a| SocketAddr::new(a, port)).collect(),
    };
    Ok((parsed, addrs))
}

/// The `git` options of one fetch from `url`, after its name has been resolved
/// and every address checked.
pub fn git_options(url: &str) -> Result<Vec<String>, Denied> {
    options_with(url, &allowed_hosts(), git_version, system_resolver)
}

fn options_with(
    url: &str,
    allowed: &[String],
    git: fn() -> Option<(u32, u32)>,
    resolve: fn(&str, u16) -> Vec<IpAddr>,
) -> Result<Vec<String>, Denied> {
    let parsed = check(url, allowed).map_err(Denied::Refused)?;
    let host = parsed.host_str().unwrap_or("");
    let mut out = vec!["-c".to_string(), "http.followRedirects=false".to_string()];
    if parse_host_ip(host).is_some() {
        return Ok(out);
    }
    if git().is_none_or(|v| v < MIN_GIT) {
        return Err(Denied::Refused(Said::stored(GIT_TOO_OLD)));
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs = public_addresses(host, port, allowed, resolve)?;
    let list: Vec<String> = addrs
        .iter()
        .map(|a| match a {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        })
        .collect();
    out.push("-c".to_string());
    out.push(format!("http.curloptResolve={}:{}:{}", host, port, list.join(",")));
    Ok(out)
}

/// Test builds only: lets one address of a local fixture (a server a test
/// started) pass the check of literal addresses, without touching the
/// environment that other tests read.
#[cfg(test)]
pub(crate) mod test_fixtures {
    use std::sync::Mutex;

    static URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub fn allow(url: &str) {
        URLS.lock().unwrap_or_else(|e| e.into_inner()).push(url.to_string());
    }

    pub fn is_allowed(url: &str) -> bool {
        URLS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u == url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(r: Result<Vec<String>, Denied>) -> String {
        match r {
            Err(Denied::Refused(m)) => m.into(),
            Err(Denied::Unresolved) => "unresolved".to_string(),
            Ok(o) => panic!("accepted: {o:?}"),
        }
    }

    fn public(_: &str, _: u16) -> Vec<IpAddr> {
        vec!["93.184.216.34".parse().unwrap(), "2606:2800:220:1::1".parse().unwrap()]
    }
    fn mixed(_: &str, _: u16) -> Vec<IpAddr> {
        vec!["93.184.216.34".parse().unwrap(), "192.168.1.5".parse().unwrap()]
    }
    fn local(_: &str, _: u16) -> Vec<IpAddr> {
        vec!["127.0.0.1".parse().unwrap()]
    }
    fn none(_: &str, _: u16) -> Vec<IpAddr> {
        Vec::new()
    }

    fn new_git() -> Option<(u32, u32)> {
        Some((2, 37))
    }

    #[test]
    fn source_needs_a_git_that_pins_to_fetch_by_name() {
        for git in [(|| Some((2, 36))) as fn() -> Option<(u32, u32)>, || Some((1, 99)), || None] {
            assert_eq!(refused(options_with("https://example.com/r", &[], git, public)), GIT_TOO_OLD);
            // A numbered address has no name to pin.
            assert!(options_with("https://93.184.216.34/r", &[], git, public).is_ok());
        }
        assert_eq!(parse_git_version("git version 2.39.5 (Apple Git-154)\n"), Some((2, 39)));
        assert_eq!(parse_git_version("git version 2.37.0-rc0"), Some((2, 37)));
        assert_eq!(parse_git_version("git version 2.45.1.windows.1"), Some((2, 45)));
        assert_eq!(parse_git_version("something else"), None);
    }

    /// The real `git` against a local plain-HTTP server, as production runs it
    /// but for the scheme.
    #[test]
    fn source_redirect_is_recognised_from_what_git_says() {
        use std::io::{Read, Write};
        for (status, redirect) in [(301, true), (302, true), (303, true), (307, true), (308, true), (404, false), (500, false)] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/r", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                for mut c in listener.incoming().flatten() {
                    let _ = c.read(&mut [0u8; 65536]);
                    let _ = write!(c, "HTTP/1.1 {status} X\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            });
            let out = std::process::Command::new("git")
                .args(["-c", "http.followRedirects=false", "ls-remote", &url])
                .env("LC_ALL", "C")
                .env("NO_PROXY", "*")
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .unwrap();
            assert_eq!(is_redirect(&out.stderr), redirect, "{status}: {}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    fn source_options_pin_the_checked_addresses_and_stop_redirects() {
        let Ok(o) = options_with("https://Example.com/r", &[], new_git, public) else { panic!("refused") };
        assert_eq!(o, ["-c", "http.followRedirects=false", "-c", "http.curloptResolve=example.com:443:93.184.216.34,[2606:2800:220:1::1]"]);
        assert_eq!(refused(options_with("https://example.com/r", &[], new_git, mixed)), NOT_PUBLIC);
        assert_eq!(refused(options_with("https://example.com/r", &[], new_git, none)), "unresolved");
    }

    #[test]
    fn a_download_connects_only_to_checked_addresses() {
        let Ok((_, a)) = addresses_with("https://example.com:8443/a.tgz", &[], public) else { panic!("refused") };
        assert_eq!(a, ["93.184.216.34:8443".parse().unwrap(), "[2606:2800:220:1::1]:8443".parse::<SocketAddr>().unwrap()]);
        for resolve in [mixed as fn(&str, u16) -> Vec<IpAddr>, local] {
            assert!(matches!(addresses_with("https://example.com/a.tgz", &[], resolve), Err(Denied::Refused(m)) if m == NOT_PUBLIC));
        }
        assert!(matches!(addresses_with("https://example.com/a.tgz", &[], none), Err(Denied::Unresolved)));
        assert!(matches!(addresses_with("https://10.0.0.1/a.tgz", &[], public), Err(Denied::Refused(_))));
        assert!(addresses_with("https://git.lan/a.tgz", &parse_hosts("git.lan"), local).is_ok());
    }

    #[test]
    fn source_allow_list_is_by_exact_host_and_keeps_the_other_rules() {
        let allow = parse_hosts(" git.home.lan , 10.0.0.1,[fd00::1],, ");
        assert_eq!(allow, ["git.home.lan", "10.0.0.1", "fd00::1"]);
        for url in ["https://git.home.lan:8443/r", "https://GIT.home.lan/r", "https://10.0.0.1/r", "https://[fd00::1]/r"] {
            assert!(options_with(url, &allow, new_git, mixed).is_ok(), "{url}");
        }
        for url in ["https://other.home.lan/r", "https://sub.git.home.lan/r", "https://10.0.0.2/r"] {
            assert_eq!(refused(options_with(url, &allow, new_git, mixed)), NOT_PUBLIC, "{url}");
        }
        assert_eq!(refused(options_with("http://git.home.lan/r", &allow, new_git, mixed)), HTTPS_ONLY);
        assert_eq!(refused(options_with("https://u:p@git.home.lan/r", &allow, new_git, mixed)), CREDENTIALS);
    }

    #[test]
    fn source_host_must_be_written_plainly() {
        for url in [
            "https://127.1/r", "https://0x7f000001/r", "https://2130706433/r", "https://exam%70le.com/r",
            "https://example.com./r", "https:///example.com/r", "https://example.com:/r", "https://exämple.com/r",
        ] {
            assert!(check(url, &[]).is_err(), "{url}");
        }
        for url in ["https://example.com:443/r", "HTTPS://Example.COM/a@b", "https://93.184.216.34/r"] {
            assert!(check(url, &[]).is_ok(), "{url}");
        }
    }

    /// An address is stored, shown and signed: what may hold a secret or
    /// looks like another address has no place in it.
    #[test]
    fn source_address_has_no_query_and_only_plain_characters() {
        for url in ["https://example.com/r?token=x", "https://example.com/r#x", "https://example.com/\u{202e}r", "https://example.com/é"] {
            assert!(check(url, &[]).is_err(), "{url}");
            assert!(check_request(url).is_err(), "{url}");
        }
        assert!(check_request("http://example.com/r?token=x").is_err());
        assert!(check("https://example.com/%C3%A9/a~b_c-d.git", &[]).is_ok());
    }

    #[test]
    fn a_resolver_that_does_not_answer_is_not_waited_for() {
        let ip: IpAddr = "93.184.216.34".parse().unwrap();
        assert_eq!(within(Duration::from_secs(5), move || vec![ip]), [ip]);
        let start = std::time::Instant::now();
        assert!(within(Duration::from_millis(50), || { std::thread::sleep(Duration::from_secs(5)); Vec::new() }).is_empty());
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    /// `git` really connects to the address it was given: the name exists nowhere.
    #[test]
    fn source_pin_is_what_git_connects_to() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let url = format!("https://koval-pin.invalid:{port}/r");
        let Ok(options) = options_with(&url, &parse_hosts("koval-pin.invalid"), new_git, local) else { panic!("refused") };
        let mut child = std::process::Command::new("git")
            .args(&options)
            .args(["ls-remote", &url])
            .env("NO_PROXY", "*")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut connected = false;
        for _ in 0..600 {
            if listener.accept().is_ok() {
                connected = true;
                break;
            }
            if child.try_wait().unwrap().is_some() {
                connected = listener.accept().is_ok();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(connected, "git did not connect to the pinned address");
    }
}
