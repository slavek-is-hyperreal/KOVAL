//! Sources that a C or C++ build would download, named beforehand:
//! `[[fetch]]` of `koval.toml` or of a recipe.
//!
//! Every entry has a digest or a full commit, so what is fetched is decided by
//! the table and not by the server at the address. The addresses follow the
//! rules of project addresses ([`crate::source`]), also when a stranger wrote
//! them; size, files, time and disk are shared with the project and its
//! submodules ([`crate::room`]). Archives are unpacked by the strict reader
//! ([`koval_source::tar`]) in a process that sees only the archive and one
//! empty directory. The build finds each source in [`GUEST_DIR`], beside the
//! project and never in it; the build VM has no network, and nothing is
//! fetched that the table does not name.

use crate::said::{said, Said};
use crate::room::{Clock, Limits};
use koval_source::tar;
use schema::plan::FetchedSource;
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A bad table, or a source that could not be fetched as the table says.
pub const CODE: &str = "KV-B0012";
pub const MAX_ENTRIES: usize = 32;
const NAME_MAX: usize = 64;
/// Where the build VM has the sources, one directory for each name.
pub const GUEST_DIR: &str = "/run/in/fetched";
/// Holds [`GUEST_DIR`] in the environment of a build with fetched sources.
pub const GUEST_ENV: &str = "KOVAL_FETCHED_DIR";
/// `digest` of a git source starts with this, as in the signed statement.
const COMMIT: &str = "gitCommit";
/// Hidden command of the server's binary: unpacks one archive.
pub const SUBCOMMAND: &str = "__unpack";

// ------------------------------------------------------------------ table

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    name: String,
    url: Option<String>,
    sha256: Option<String>,
    sha384: Option<String>,
    sha512: Option<String>,
    git: Option<String>,
    commit: Option<String>,
    subdir: Option<String>,
}

fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect()
}

/// `[[fetch]]` of a file, sorted by name. Nothing is fetched here.
pub fn parse(raw_toml: &str) -> Result<Vec<FetchedSource>, Said> {
    let bad = |which: Said, why: Said| said!("{code}: koval.toml [[fetch]]{which}: {why}", code = CODE, which, why);
    let mut all: toml::Table = toml::from_str(raw_toml).map_err(|e| said!("Failed to parse koval.toml: {why}", why = e.message()))?;
    let Some(list) = all.remove("fetch") else { return Ok(Vec::new()) };
    let toml::Value::Array(list) = list else { return Err(bad(Said::default(), said!("expected a list of tables"))) };
    if list.len() > MAX_ENTRIES {
        return Err(bad(Said::default(), said!("{count} entries (at most {max_entries})", count = list.len(), max_entries = MAX_ENTRIES)));
    }
    let mut out: Vec<FetchedSource> = Vec::new();
    for (i, value) in list.into_iter().enumerate() {
        let which: Said = match value.get("name").and_then(|n| n.as_str()) {
            Some(n) => format!(" {:?}", short(n)).into(),
            None => format!(" #{}", i + 1).into(),
        };
        let raw: Raw = value.try_into().map_err(|e: toml::de::Error| bad(which.clone(), e.message().into()))?;
        let entry = checked(raw).map_err(|e| bad(which.clone(), e))?;
        // CMake asks for the name in capital letters.
        if out.iter().any(|o| o.name.eq_ignore_ascii_case(&entry.name)) {
            return Err(bad(which, said!("the name is given twice (capital and small letters are the same)")));
        }
        out.push(entry);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// A name is a directory, a part of a CMake variable and a word in a message.
fn name_ok(name: &str) -> bool {
    name.len() <= NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
}

/// What is said of the address of a project, for another address.
fn of_address(e: &Said) -> Said {
    e.with(("project URLs", "addresses"), ("adresy projektów", "adresy")).with(("project URL", "the address"), ("adres projektu", "adres"))
}

/// The rules of project and submodule addresses.
pub fn check_address(url: &str) -> Result<(), Said> {
    crate::submodules::validate_url(url).map_err(|e| of_address(&e))
}

/// `sha256:<hex>` and the like, or `None` for anything else.
pub fn digest_of(algorithm: &str, hex: &str) -> Option<String> {
    let lengths: &[usize] = match algorithm {
        "sha256" => &[64],
        "sha384" => &[96],
        "sha512" => &[128],
        COMMIT => &[40, 64],
        _ => return None,
    };
    (lengths.contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("{algorithm}:{}", hex.to_ascii_lowercase()))
}

fn checked(raw: Raw) -> Result<FetchedSource, Said> {
    if !name_ok(&raw.name) {
        return Err(said!("the name has 1 to {name_max} characters of A-Z a-z 0-9 _ . + - and starts with a letter, a digit or _", name_max = NAME_MAX));
    }
    let given: Vec<(&str, &String)> = [("sha256", &raw.sha256), ("sha384", &raw.sha384), ("sha512", &raw.sha512)].into_iter().filter_map(|(n, v)| Some((n, v.as_ref()?))).collect();
    let (url, digest) = match (&raw.url, &raw.git, &given[..], &raw.commit) {
        (Some(url), None, [(algorithm, hex)], None) => {
            (url, digest_of(algorithm, hex).ok_or_else(|| said!("{algorithm} is not a digest of that kind in hexadecimal digits", algorithm))?)
        }
        (Some(_), None, [], _) => return Err(said!("url needs a digest of the archive: sha256, sha384 or sha512")),
        (None, Some(url), [], Some(commit)) => {
            (url, digest_of(COMMIT, commit).ok_or_else(|| said!("commit is the full commit id (40 or 64 hexadecimal digits), not a branch, a tag or its beginning"))?)
        }
        (None, Some(_), [], None) => return Err(said!("git needs commit, the full commit id: a branch or a tag can change")),
        _ => return Err(said!("give either url with one of sha256, sha384 and sha512, or git with commit")),
    };
    check_address(url)?;
    if let Some(dir) = &raw.subdir {
        crate::submodules::validate_path(dir).map_err(|e| said!("subdir: {e}", e))?;
        if !dir.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-/".contains(&b)) {
            return Err(said!("subdir: only A-Z a-z 0-9 _ . + - / are allowed"));
        }
    }
    Ok(FetchedSource { name: raw.name, url: url.clone(), digest, subdir: raw.subdir })
}

fn parts(digest: &str) -> (&str, &str) {
    digest.split_once(':').unwrap_or(("", digest))
}

/// The entry as `koval.toml` writes it.
pub fn as_table(s: &FetchedSource) -> serde_json::Value {
    let (algorithm, hex) = parts(&s.digest);
    let mut t = match algorithm {
        COMMIT => serde_json::json!({ "name": s.name, "git": s.url, "commit": hex }),
        _ => serde_json::json!({ "name": s.name, "url": s.url, algorithm: hex }),
    };
    if let Some(dir) = &s.subdir {
        t["subdir"] = dir.as_str().into();
    }
    t
}

/// `(name, address, algorithm, digest)` of each source, for the signed
/// statement and for whoever compares components with advisories (KOVAL Guard).
/// The algorithm of a git source is `gitCommit`.
pub fn materials(sources: &[FetchedSource]) -> Vec<(String, String, String, String)> {
    sources
        .iter()
        .map(|s| {
            let (algorithm, hex) = parts(&s.digest);
            (s.name.clone(), s.url.clone(), algorithm.to_string(), hex.to_string())
        })
        .collect()
}

// ------------------------------------------------------- what the build sees

fn guest_path(s: &FetchedSource) -> String {
    match &s.subdir {
        Some(dir) => format!("{GUEST_DIR}/{}/{dir}", s.name),
        None => format!("{GUEST_DIR}/{}", s.name),
    }
}

/// What tells CMake's FetchContent where the sources are (CMake 3.31,
/// module FetchContent: `FETCHCONTENT_SOURCE_DIR_<uppercaseName>`). Fully
/// disconnected, and with policy CMP0170 a source nobody named is an error that
/// names it, not a warning. In front of the project's and the person's own
/// arguments, which win: a project with archives of its own in the repository
/// needs `-DFETCHCONTENT_FULLY_DISCONNECTED=OFF`.
pub fn cmake_args(sources: &[FetchedSource]) -> Vec<String> {
    if sources.is_empty() {
        return Vec::new();
    }
    let mut out = vec!["-DFETCHCONTENT_FULLY_DISCONNECTED=ON".to_string(), "-DCMAKE_POLICY_DEFAULT_CMP0170=NEW".to_string()];
    out.extend(sources.iter().map(|s| format!("-DFETCHCONTENT_SOURCE_DIR_{}={}", s.name.to_ascii_uppercase(), guest_path(s))));
    out
}

// ------------------------------------------------------------------- fetch

enum Fail {
    /// A limit, a cancel or the server: the message is complete.
    Stop(Said),
    /// About this source.
    Refused(Said),
}

use Fail::{Refused, Stop};

/// Fetches every source into `<meta_dir>/fetched/<name>` and returns that
/// directory with the names of git sources whose submodules were left out. `timeout_secs` is the time for the
/// whole source, what the project and its submodules took included.
pub fn fetch(sources: &[FetchedSource], checkout: &Path, meta_dir: &Path, timeout_secs: u64) -> Result<(PathBuf, Vec<String>), Said> {
    let clock = Clock::go_on(checkout, timeout_secs);
    let (out, work) = (meta_dir.join("fetched"), meta_dir.join("fetching"));
    let limits = Limits::from_env();
    let mut bare = Vec::new();
    for s in sources {
        let dest = out.join(&s.name);
        let prepare = std::fs::create_dir_all(&out).and_then(|()| std::fs::create_dir_all(&work));
        prepare.map_err(|e| said!("{code}: cannot prepare a directory for fetched sources: {e}", code = crate::room::CODE_SERVER, e))?;
        let (algorithm, hex) = parts(&s.digest);
        let done = match algorithm {
            COMMIT => commit(s, hex, checkout, meta_dir, &dest, &clock, &mut bare),
            _ => archive(s, checkout, meta_dir, &work, &dest, &limits, &clock),
        };
        let done = done.and_then(|()| match &s.subdir {
            Some(dir) if !real_directory(&dest, dir) => Err(Refused(said!("subdir {dir} is not a directory of it", dir = format!("{:?}", dir)))),
            _ => Ok(()),
        });
        done.map_err(|f| match f {
            Stop(message) => message,
            Refused(why) => said!("{code}: [[fetch]] {name} ({url}): {why}", code = CODE, name = format!("{:?}", s.name), url = s.url, why),
        })?;
    }
    std::fs::remove_dir_all(&work).ok();
    Ok((out, bare))
}

/// No part of the path may be a link.
fn real_directory(root: &Path, rel: &str) -> bool {
    let mut at = root.to_path_buf();
    rel.split('/').all(|part| {
        at.push(part);
        std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir())
    })
}

fn commit(s: &FetchedSource, commit: &str, checkout: &Path, meta_dir: &Path, dest: &Path, clock: &Clock, bare: &mut Vec<String>) -> Result<(), Fail> {
    use crate::submodules::CommitError;
    std::fs::create_dir_all(dest).map_err(|e| Stop(said!("{code}: {e}", code = crate::room::CODE_SERVER, e)))?;
    #[cfg(test)]
    let local = crate::worker::test_remotes::local(&s.url);
    #[cfg(not(test))]
    let local: Option<String> = None;
    let protocol = if local.is_some() { "file" } else { "https" };
    let git = crate::hostgit::Git::new(checkout, protocol, clock).and(meta_dir);
    crate::submodules::fetch_commit(&git, dest, local.as_deref().unwrap_or(&s.url), commit, local.is_some()).map_err(|e| match e {
        CommitError::Stop(m) => Stop(m),
        CommitError::Refused(m) => Refused(m),
    })?;
    if std::fs::symlink_metadata(dest.join(".gitmodules")).is_ok() {
        bare.push(s.name.clone());
    }
    std::fs::remove_dir_all(dest.join(".git")).map_err(|e| Stop(said!("{code}: {e}", code = crate::room::CODE_SERVER, e)))
}

fn archive(s: &FetchedSource, checkout: &Path, meta_dir: &Path, work: &Path, dest: &Path, limits: &Limits, clock: &Clock) -> Result<(), Fail> {
    let (file, tree) = (work.join("archive"), work.join("tree"));
    let server = |e: std::io::Error| Stop(said!("{code}: {e}", code = crate::room::CODE_SERVER, e));
    let dirs = [checkout, meta_dir];
    // Hashed as it arrives; from then on only this file is used.
    limits.guard(&dirs, |stop| download(&s.url, &s.digest, &file, limits, clock, stop)).map_err(|e| Stop(e.into()))??;
    std::fs::create_dir(&tree).map_err(server)?;
    limits.guard(&dirs, |stop| unpack_apart(&file, &tree, limits, clock, stop)).map_err(|e| Stop(e.into()))??;
    // As CMake and people do it: a single directory at the top is the source.
    let mut top = std::fs::read_dir(&tree).map_err(server)?.flatten();
    let root = match (top.next(), top.next()) {
        (Some(one), None) if one.file_type().is_ok_and(|t| t.is_dir()) => one.path(),
        (None, _) => return Err(Refused(said!("the archive is empty"))),
        _ => tree.clone(),
    };
    if root != tree {
        // Links were checked with the directory at the top, which goes away.
        links_stay_inside(&root).map_err(|e| Refused(said!("the archive was not unpacked: {e}", e)))?;
    }
    std::fs::rename(root, dest).map_err(server)?;
    std::fs::remove_file(&file).ok();
    std::fs::remove_dir_all(&tree).ok();
    Ok(())
}

/// Whether no link of an unpacked tree leads out of `root`. None is followed.
fn links_stay_inside(root: &Path) -> Result<(), Said> {
    let mut left = vec![PathBuf::new()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(root.join(&dir)).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let (path, kind) = (dir.join(entry.file_name()), entry.file_type().map_err(|e| e.to_string())?);
            if kind.is_dir() {
                left.push(path);
            } else if kind.is_symlink() {
                let to = std::fs::read_link(entry.path()).map_err(|e| e.to_string())?.to_string_lossy().into_owned();
                if !tar::stays_inside(&path, &to) {
                    return Err(tar::Refused::LinkTarget { name: path.to_string_lossy().into_owned(), to }.to_string().into());
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- download

/// Waits for `future` and looks at `check` five times a second.
async fn watched<T>(future: impl std::future::Future<Output = T>, check: &dyn Fn() -> Result<(), Fail>) -> Result<T, Fail> {
    let mut future = std::pin::pin!(future);
    loop {
        check()?;
        if let Ok(done) = tokio::time::timeout(Duration::from_millis(200), &mut future).await {
            return Ok(done);
        }
    }
}

/// A client that connects only to the addresses that were checked, and the
/// address to ask.
fn client(url: &str) -> Result<(reqwest::Client, reqwest::Url), Fail> {
    let builder = reqwest::Client::builder().use_preconfigured_tls(koval_tls::config_for_downloads()).redirect(reqwest::redirect::Policy::none()).user_agent("koval");
    let built = |b: reqwest::ClientBuilder| b.build().map_err(|e| Stop(said!("{code}: {e}", code = crate::room::CODE_SERVER, e)));
    #[cfg(test)]
    {
        // A local server of a test stands for the address, whose text is still checked.
        let local = crate::worker::test_remotes::resolve(url);
        if local != url {
            check_address(url).map_err(Refused)?;
            return Ok((built(builder.no_proxy())?, reqwest::Url::parse(&local).unwrap()));
        }
    }
    match crate::source::checked_addresses(url) {
        Ok((parsed, addresses)) => {
            let host = parsed.host_str().unwrap_or("").to_string();
            Ok((built(if addresses.is_empty() { builder } else { builder.resolve_to_addrs(&host, &addresses) })?, parsed))
        }
        Err(crate::source::Denied::Refused(why)) => Err(Refused(of_address(&why))),
        Err(crate::source::Denied::Unresolved) => Err(Refused(said!("the name of the host cannot be resolved"))),
    }
}

/// Where a redirect leads, when that address could be named in the table.
fn nameable(from: &reqwest::Url, location: Option<&reqwest::header::HeaderValue>) -> Option<String> {
    let to = from.join(location?.to_str().ok()?).ok()?.to_string();
    check_address(&to).is_ok().then_some(to)
}

fn download(url: &str, digest: &str, to: &Path, limits: &Limits, clock: &Clock, stop: &AtomicBool) -> Result<(), Fail> {
    let cancel = crate::live::current().map(|l| l.cancel_flag());
    let check = || -> Result<(), Fail> {
        if stop.load(Ordering::SeqCst) || cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
            return Err(Stop(said!("job cancelled")));
        }
        clock.left().map(drop).map_err(|e| Stop(e.into()))
    };
    let (algorithm, want) = parts(digest);
    let mut hash: Box<dyn sha2::digest::DynDigest> = match algorithm {
        "sha256" => Box::new(<sha2::Sha256 as sha2::Digest>::new()),
        "sha384" => Box::new(<sha2::Sha384 as sha2::Digest>::new()),
        _ => Box::new(<sha2::Sha512 as sha2::Digest>::new()),
    };
    let server = |e: std::io::Error| Stop(said!("{code}: {e}", code = crate::room::CODE_SERVER, e));
    let failed = |_: reqwest::Error| Refused(said!("it cannot be downloaded: the connection failed"));
    let work = async {
        check()?;
        let (client, address) = client(url)?;
        let mut answer = watched(client.get(address.clone()).send(), &check).await?.map_err(failed)?;
        let status = answer.status();
        if status.is_redirection() {
            return Err(Refused(match nameable(&address, answer.headers().get(reqwest::header::LOCATION)) {
                Some(to) => said!("the server at this address answers with a redirect, and KOVAL follows none: name the final address, {to}", to),
                None => said!("the server at this address answers with a redirect to an address that cannot be named here (a temporary one, for example): name another address, or git with commit"),
            }));
        }
        if !status.is_success() {
            return Err(Refused(said!("the server at this address answers {status}", status = status.as_u16())));
        }
        // Counted here: the look at the disk is only taken from time to time.
        let (mut got, too_large) = (0u64, || Stop(limits.too_large().into()));
        if answer.content_length().is_some_and(|n| n > limits.bytes) {
            return Err(too_large());
        }
        let mut file = std::fs::File::create(to).map_err(server)?;
        while let Some(chunk) = watched(answer.chunk(), &check).await?.map_err(failed)? {
            got += chunk.len() as u64;
            if got > limits.bytes {
                return Err(too_large());
            }
            hash.update(&chunk);
            file.write_all(&chunk).map_err(server)?;
        }
        Ok(())
    };
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(work)?,
        Err(_) => tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(server)?.block_on(work)?,
    }
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != want {
        std::fs::remove_file(to).ok();
        return Err(Refused(said!("another content than the table says: expected {digest}, the server at the address sent {algorithm}:{got}", digest, algorithm, got)));
    }
    Ok(())
}

// ------------------------------------------------------------------ unpack

/// Unpacks in a process of its own: no network, no environment, the archive
/// read-only, one directory to write into, limits of memory and time. (Unit
/// tests have no server binary to start; `tests/unpack.rs` runs the process.)
fn unpack_apart(archive: &Path, into: &Path, limits: &Limits, clock: &Clock, stop: &AtomicBool) -> Result<(), Fail> {
    let refused = |why: Said| Refused(said!("the archive was not unpacked: {why}", why));
    if cfg!(test) {
        return unpack(archive, into, limits.bytes, limits.files).map_err(refused);
    }
    let left = clock.left().map_err(|e| Stop(e.into()))?;
    let exe = std::env::current_exe().map_err(|e| Stop(said!("{code}: {e}", code = crate::room::CODE_SERVER, e)))?;
    if !exe.is_file() {
        return Err(Stop(said!("{code}: the server's program was replaced while it runs; its administrator has to restart the server", code = crate::room::CODE_SERVER)));
    }
    let args = sandbox_args(&exe, archive, into, limits, left);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let o = crate::worker::run_watched("bwrap", &refs, &Default::default(), Path::new("/"), left, Some(stop)).map_err(|e| {
        Stop(match e.kind() {
            std::io::ErrorKind::TimedOut => clock.over().into(),
            crate::worker::CANCELLED_KIND => e.to_string().into(),
            _ => said!("{code}: bwrap cannot be started: {e}", code = crate::room::CODE_SERVER, e),
        })
    })?;
    if o.status.success() {
        return Ok(());
    }
    let said: String = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).take(500).collect();
    if o.status.code() == Some(1) && !said.is_empty() {
        return Err(refused(Said::stored(&said)));
    }
    tracing::warn!("unpacking {} failed ({}): {}", archive.display(), o.status, String::from_utf8_lossy(&o.stderr).chars().take(1000).collect::<String>());
    Err(Stop(said!("{code}: the server cannot unpack an archive in its sandbox (bwrap); its administrator: deploy/setup.sh --check", code = crate::room::CODE_SERVER)))
}

/// The bwrap arguments and the command.
pub fn sandbox_args(exe: &Path, archive: &Path, into: &Path, limits: &Limits, secs: u64) -> Vec<String> {
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let mut a: Vec<String> = ["--unshare-all", "--die-with-parent", "--clearenv", "--new-session"].map(String::from).to_vec();
    a.extend(crate::fetch::system_dirs());
    a.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--ro-bind"].map(String::from));
    a.extend([text(exe), "/koval-server".into(), "--ro-bind".into(), text(archive), "/archive".into(), "--bind".into(), text(into), "/out".into()]);
    a.extend(["--chdir", "/out", "--setenv", "PATH", "/usr/bin:/bin"].map(String::from));
    let [prlimit, fsize, data, core, end] = crate::room::prlimit(limits);
    a.extend([prlimit, fsize, data, core, format!("--cpu={}", secs.max(1)), end]);
    a.extend(["/koval-server".into(), SUBCOMMAND.into(), "/archive".into(), "/out".into(), limits.bytes.to_string(), limits.files.to_string()]);
    a
}

/// `server __unpack <archive> <directory> <bytes> <entries>`: 0, or 1 with the
/// reason on stdout.
#[expect(clippy::print_stdout, reason = "the answer of a helper process")]
pub fn child_main(args: &[String]) -> i32 {
    std::fs::write("/proc/self/oom_score_adj", "500").ok();
    let numbers = |a: &String, b: &String| Some((a.parse().ok()?, b.parse().ok()?));
    let [archive, into, bytes, entries] = args else { return 2 };
    let Some((bytes, entries)) = numbers(bytes, entries) else { return 2 };
    match unpack(Path::new(archive), Path::new(into), bytes, entries) {
        Ok(()) => 0,
        Err(why) => {
            println!("{}", &*why);
            1
        }
    }
}

/// `server __unpack-apart <archive> <directory> <bytes> <entries>`: as a build
/// unpacks, sandbox included.
#[expect(clippy::print_stdout, reason = "the answer of a helper process")]
pub fn apart_main(args: &[String]) -> i32 {
    let [archive, into, bytes, entries] = args else { return 2 };
    let (Ok(bytes), Ok(files)) = (bytes.parse(), entries.parse()) else { return 2 };
    let limits = Limits { bytes, files, reserve: 0 };
    match unpack_apart(Path::new(archive), Path::new(into), &limits, &Clock::start(Path::new(into), 120), &AtomicBool::new(false)) {
        Ok(()) => 0,
        Err(Refused(why)) => {
            println!("refused: {}", &*why);
            1
        }
        Err(Stop(why)) => {
            println!("stopped: {}", &*why);
            3
        }
    }
}

/// The program that decompresses what starts with these bytes; `None`: a tar
/// that is not compressed.
fn decompressor(start: &[u8]) -> Result<Option<(&'static str, &'static [&'static str])>, Said> {
    Ok(match start {
        [0x1f, 0x8b, ..] => Some(("gzip", &["-dc"])),
        [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Some(("xz", &["-dc", "-T1", "--memlimit-decompress=256MiB"])),
        [b'B', b'Z', b'h', ..] => Some(("bzip2", &["-dc"])),
        [0x28, 0xb5, 0x2f, 0xfd, ..] => Some(("zstd", &["-dc"])),
        [b'P', b'K', 3, 4, ..] => return Err(said!("it is a zip; KOVAL unpacks tar archives (also gz, xz, bz2, zst): name the project's tar archive, or git with commit")),
        _ => None,
    })
}

fn unpack(archive: &Path, into: &Path, bytes: u64, entries: u64) -> Result<(), Said> {
    let cannot = |e: std::io::Error| said!("it cannot be read ({e})", e);
    let mut file = std::fs::File::open(archive).map_err(cannot)?;
    let mut start = Vec::new();
    Read::by_ref(&mut file).take(8).read_to_end(&mut start).map_err(cannot)?;
    std::io::Seek::rewind(&mut file).map_err(cannot)?;
    let limits = tar::Limits { bytes, entries };
    let read = |from: &mut dyn Read| -> Result<(), Said> {
        let mut from = from;
        tar::unpack(&mut from, into, limits, tar::Links::Inside, || ()).map_err(|e| e.to_string().into())
    };
    let Some((program, options)) = decompressor(&start)? else { return read(&mut std::io::BufReader::new(file)) };
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(options)
        .stdin(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| said!("the server has no {program}, which this archive needs", program))?;
    let mut out = child.stdout.take().expect("piped");
    let result = read(&mut out);
    drop(out);
    if result.is_err() {
        child.kill().ok();
    }
    let status = child.wait().map_err(cannot)?;
    result?;
    if status.success() { Ok(()) } else { Err(said!("the compressed data is damaged")) }
}

#[cfg(test)]
#[path = "fetched_tests.rs"]
mod tests;
