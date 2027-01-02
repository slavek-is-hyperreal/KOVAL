//! Git submodules, opt-in (`[source] submodules = true` in `koval.toml`).
//!
//! The host fetches every submodule in the fetch phase, at exactly the commit
//! the parent pins (no branch tracking), recursively up to `submodule_depth`
//! levels. The guest never needs the network. Everything that names a
//! repository or a directory comes from an untrusted `.gitmodules`, so it is
//! validated before anything is fetched:
//!
//! - the URL passes the same https-only rule as project URLs, and in addition
//!   has no credentials, no whitespace or control characters, no `::`
//!   transport syntax (relative URLs are refused);
//! - the path is relative, has no `..`, `.`, empty or `.git` components, and
//!   no existing parent directory is a symbolic link;
//! - `update = ...` other than `checkout` (in particular `!command`) is refused.
//!
//! Errors carry `KV-B0005` (refused) or `KV-B0006` (depth).

use crate::said::{said, Said};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const CODE_REFUSED: &str = "KV-B0005";
pub const CODE_DEPTH: &str = "KV-B0006";

/// Server default and absolute limit for `KOVAL_MAX_SUBMODULE_DEPTH`.
pub const DEFAULT_MAX_DEPTH: u32 = 3;
const ABSOLUTE_MAX_DEPTH: u32 = 8;
/// Submodules fetched for one job, over all levels.
const MAX_SUBMODULES: usize = 64;
/// Size limit of one `.gitmodules` and of the `git ls-tree` output.
const MAX_LISTING_BYTES: usize = 8 << 20;

/// The server admin's cap on `submodule_depth` (`KOVAL_MAX_SUBMODULE_DEPTH`,
/// default 3, never above 8; unparsable values fall back to the default).
pub fn max_depth() -> u32 {
    std::env::var("KOVAL_MAX_SUBMODULE_DEPTH")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_MAX_DEPTH)
        .min(ABSOLUTE_MAX_DEPTH)
}

/// `[source]` of a `koval.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceCfg {
    pub submodules: bool,
    pub depth: u32,
}

impl Default for SourceCfg {
    fn default() -> Self {
        SourceCfg { submodules: false, depth: 1 }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawSource {
    submodules: Option<bool>,
    submodule_depth: Option<i64>,
}

#[derive(Deserialize, Default)]
struct RawFile {
    source: Option<RawSource>,
}

/// Parses `[source]`. Defaults: `submodules = false`, `submodule_depth = 1`.
/// A depth above `max` is `KV-B0006`.
pub fn parse_source_cfg(raw_toml: &str, max: u32) -> Result<SourceCfg, Said> {
    let f: RawFile = toml::from_str(raw_toml).map_err(|e| said!("koval.toml [source]: {why}", why = e.message()))?;
    let t = f.source.unwrap_or_default();
    let submodules = t.submodules.unwrap_or(false);
    let depth = match t.submodule_depth {
        None => 1,
        Some(d) if d >= 1 && d <= i64::from(ABSOLUTE_MAX_DEPTH) => d as u32,
        Some(d) => return Err(said!("koval.toml [source] submodule_depth: expected 1 to {absolute_max_depth}, not {d}", absolute_max_depth = ABSOLUTE_MAX_DEPTH, d)),
    };
    if !submodules && t.submodule_depth.is_some() {
        return Err(said!("koval.toml [source]: submodule_depth needs submodules = true"));
    }
    if submodules && depth > max {
        return Err(said!("{code}: koval.toml [source] submodule_depth = {depth} exceeds the limit of this server (KOVAL_MAX_SUBMODULE_DEPTH = {max})", code = CODE_DEPTH, depth, max));
    }
    Ok(SourceCfg { submodules, depth })
}

/// One fetched submodule, for the job's provenance and the cache key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubmoduleInfo {
    /// Path from the root of the project, e.g. `3rdparty/llama.cpp` or
    /// `a/b` for a submodule of a submodule.
    pub path: String,
    pub url: String,
    /// Commit pinned by the parent and checked out.
    pub commit: String,
    /// 1 for a submodule of the project, 2 for one of that, and so on.
    pub level: u32,
}

/// Canonical text for the cache key (empty when there are none).
pub fn cache_string(subs: &[SubmoduleInfo]) -> String {
    let mut v: Vec<String> = subs.iter().map(|s| format!("{}|{}|{}", s.path, s.url, s.commit)).collect();
    v.sort();
    v.join("\n")
}

// ---------------------------------------------------------------------------
// Validation (untrusted .gitmodules)
// ---------------------------------------------------------------------------

/// The same rule as project URLs (https only), plus: no credentials, no
/// whitespace or control characters, no `::` (remote helpers), and a host.
pub fn validate_url(url: &str) -> Result<(), Said> {
    crate::worker::validate_project_url(url)?;
    if url.starts_with('-') || url.len() > 2048 {
        return Err(said!("invalid URL"));
    }
    if url.contains("::") {
        return Err(said!("URL contains '::'"));
    }
    let rest = &url[8..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(said!("URL has no host"));
    }
    if authority.contains('@') {
        return Err(said!("URL contains credentials"));
    }
    Ok(())
}

/// A relative path of normal components only.
pub fn validate_path(path: &str) -> Result<(), Said> {
    if path.is_empty() || path.len() > 1024 {
        return Err(said!("empty or too long path"));
    }
    if path.starts_with('-') {
        return Err(said!("path starts with '-'"));
    }
    if path.starts_with('/') || path.contains('\\') || path.chars().any(|c| c.is_control()) {
        return Err(said!("absolute path, backslash or control character"));
    }
    for comp in path.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(said!("path component {comp} is not allowed", comp = format!("{:?}", comp)));
        }
        let t = comp.trim_end_matches([' ', '.']).to_ascii_lowercase();
        if t == ".git" || t == "git~1" || comp.starts_with("-") {
            return Err(said!("path component {comp} is not allowed", comp = format!("{:?}", comp)));
        }
        // Windows drive letters and the like have no meaning on Linux, but
        // refuse them rather than reason about them.
        if comp.contains(':') {
            return Err(said!("path component {comp} is not allowed", comp = format!("{:?}", comp)));
        }
    }
    Ok(())
}

fn refused(what: impl Into<Said>) -> Said {
    said!("{code}: submodule refused: {what}", code = CODE_REFUSED, what = what.into())
}

// ---------------------------------------------------------------------------
// .gitmodules and gitlinks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    path: String,
    url: String,
    commit: String,
}

#[derive(Default)]
struct GmSection {
    path: Option<String>,
    url: Option<String>,
    update: Option<String>,
}

/// Parses the output of `git config -z --list` of a `.gitmodules` file.
fn parse_config_list(out: &str) -> Result<Vec<(String, GmSection)>, Said> {
    let mut names: Vec<String> = Vec::new();
    let mut map: HashMap<String, GmSection> = HashMap::new();
    for rec in out.split('\0').filter(|r| !r.is_empty()) {
        let (key, value) = rec.split_once('\n').unwrap_or((rec, ""));
        let Some(rest) = key.strip_prefix("submodule.") else { continue };
        let Some((name, var)) = rest.rsplit_once('.') else { continue };
        let sec = map.entry(name.to_string()).or_insert_with(|| {
            names.push(name.to_string());
            GmSection::default()
        });
        let slot = match var {
            "path" => &mut sec.path,
            "url" => &mut sec.url,
            "update" => &mut sec.update,
            _ => continue,
        };
        // A repeated key: refuse rather than guess which one git would use.
        if slot.is_some() {
            return Err(refused(said!(".gitmodules sets {var} twice for {name}", var, name = format!("{:?}", name))));
        }
        *slot = Some(value.to_string());
    }
    Ok(names.into_iter().filter_map(|n| map.remove(&n).map(|s| (n, s))).collect())
}

/// `git` for this fetch; an error of its own (a limit, a cancel) ends the job.
struct Git<'a> {
    opts: &'a Opts,
    git: crate::hostgit::Git<'a>,
}

/// Reads and validates the submodules of the checked-out repository in
/// `dir`: every `.gitmodules` entry is validated (even without a gitlink),
/// then paired with the gitlinks of `HEAD`.
fn read_entries(git: &Git, dir: &Path) -> Result<Vec<Entry>, Said> {
    let ls = git.git.run(dir, &["ls-tree", "-r", "-z", "--full-tree", "HEAD"])?;
    if !ls.status.success() || ls.stdout.len() > MAX_LISTING_BYTES {
        return Err(refused(said!("cannot list the tree")));
    }
    let mut links: Vec<(String, String)> = Vec::new();
    for rec in String::from_utf8_lossy(&ls.stdout).split('\0').filter(|r| !r.is_empty()) {
        let Some((meta, path)) = rec.split_once('\t') else { continue };
        let mut it = meta.split(' ');
        if it.next() == Some("160000") {
            let commit = it.nth(1).unwrap_or("").to_string();
            links.push((path.to_string(), commit));
        }
    }
    let gm = dir.join(".gitmodules");
    let text = crate::worker::read_project_file(&gm).map_err(refused)?;
    if text.is_none() {
        if links.is_empty() {
            return Ok(Vec::new());
        }
        return Err(refused(said!("{links} is a submodule but there is no .gitmodules", links = format!("{:?}", links[0].0))));
    }
    let o = git.git.run(dir, &["config", "-f", ".gitmodules", "-z", "--list"])?;
    if !o.status.success() || o.stdout.len() > MAX_LISTING_BYTES {
        return Err(refused(said!(".gitmodules cannot be parsed")));
    }
    let sections = parse_config_list(&String::from_utf8_lossy(&o.stdout))?;
    let mut by_path: HashMap<String, String> = HashMap::new();
    for (name, s) in &sections {
        let path = s.path.clone().ok_or_else(|| refused(said!(".gitmodules entry {name} has no path", name = format!("{:?}", name))))?;
        let url = s.url.clone().ok_or_else(|| refused(said!(".gitmodules entry {name} has no url", name = format!("{:?}", name))))?;
        validate_path(&path).map_err(|e| refused(said!("{name}: path {path}: {why}", name = format!("{:?}", name), path = format!("{:?}", path), why = e)))?;
        (git.opts.check_url)(&url).map_err(|e| refused(said!("{name}: its address is not shown, because it may hold a password: {why}", name = format!("{:?}", name), why = e)))?;
        if let Some(u) = &s.update {
            if u != "checkout" {
                return Err(refused(said!("{name}: update = {u} (only the default checkout is allowed)", name = format!("{:?}", name), u = format!("{:?}", u))));
            }
        }
        if by_path.insert(path.clone(), url).is_some() {
            return Err(refused(said!("two .gitmodules entries use the path {path}", path = format!("{:?}", path))));
        }
    }
    let mut out = Vec::new();
    for (path, commit) in links {
        validate_path(&path).map_err(|e| refused(said!("path {path}: {why}", path = format!("{:?}", path), why = e)))?;
        if !(commit.len() == 40 || commit.len() == 64) || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(refused(said!("{path}: unexpected commit id", path = format!("{:?}", path))));
        }
        let url = by_path.remove(&path).ok_or_else(|| refused(said!("{path} is a submodule but .gitmodules has no entry for it", path = format!("{:?}", path))))?;
        out.push(Entry { path, url, commit });
    }
    Ok(out)
}

/// No parent of `rel` below `root` may be a symbolic link, and the target
/// must not exist or be an empty directory.
fn check_destination(root: &Path, rel: &str) -> Result<(), Said> {
    let mut cur = root.to_path_buf();
    let comps: Vec<&str> = rel.split('/').collect();
    for (i, c) in comps.iter().enumerate() {
        cur.push(c);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => return Err(refused(said!("{rel}: {c} is a symbolic link", rel = format!("{:?}", rel), c = format!("{:?}", c)))),
            Ok(m) if !m.is_dir() => return Err(refused(said!("{rel}: {c} is not a directory", rel = format!("{:?}", rel), c = format!("{:?}", c)))),
            Ok(_) if i + 1 == comps.len() => {
                let empty = std::fs::read_dir(&cur).map(|mut d| d.next().is_none()).unwrap_or(false);
                if !empty {
                    return Err(refused(said!("{rel} exists and is not empty", rel = format!("{:?}", rel))));
                }
            }
            Ok(_) => {}
            Err(_) => {}
        }
    }
    Ok(())
}

/// The submodules of a checkout whose directories are there and empty, which is
/// how git leaves them when nobody fetches them: path and line of
/// `.gitmodules`. None at all when [`fetch_submodules`] would refuse the file
/// or an entry of it, or when it is written in a way that only git reads.
pub fn not_fetched(root: &Path) -> Vec<(String, u32)> {
    let Ok(Some(text)) = crate::worker::read_project_file(&root.join(".gitmodules")) else { return Vec::new() };
    let entries = plain_entries(&text).filter(|e| e.len() <= MAX_SUBMODULES).unwrap_or_default();
    let refused = |(s, _): &(GmSection, u32)| {
        let (Some(path), Some(url)) = (&s.path, &s.url) else { return true };
        validate_path(path).is_err() || validate_url(url).is_err() || s.update.as_ref().is_some_and(|u| u != "checkout")
    };
    if entries.iter().any(refused) {
        return Vec::new();
    }
    let empty = |path: &str| check_destination(root, path).is_ok() && std::fs::symlink_metadata(root.join(path)).is_ok_and(|m| m.is_dir());
    entries.into_iter().filter_map(|(s, line)| Some((s.path?, line))).filter(|(path, _)| empty(path)).collect()
}

/// The sections of a `.gitmodules` as git itself writes it, each with the line
/// of its path; `None` for anything else.
fn plain_entries(text: &str) -> Option<Vec<(GmSection, u32)>> {
    let mut out: Vec<(GmSection, u32)> = Vec::new();
    for (n, line) in (1u32..).zip(text.lines()) {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.starts_with('[') {
            line.strip_prefix("[submodule \"")?.strip_suffix("\"]")?;
            out.push((GmSection::default(), n));
            continue;
        }
        let (key, value) = line.split_once('=')?;
        let value = value.trim();
        if value.contains(['"', '\\', '#', ';']) {
            return None;
        }
        let (section, at) = out.last_mut()?;
        let slot = match key.trim().to_ascii_lowercase().as_str() {
            "path" => {
                *at = n;
                &mut section.path
            }
            "url" => &mut section.url,
            "update" => &mut section.update,
            _ => continue,
        };
        if slot.replace(value.to_string()).is_some() {
            return None;
        }
    }
    Some(out)
}

/// Test and production knobs of the fetch.
pub struct Opts {
    pub check_url: fn(&str) -> Result<(), Said>,
    /// Allow the `file` transport (tests with local repositories only).
    pub allow_file: bool,
}

impl Opts {
    pub fn production() -> Opts {
        Opts { check_url: validate_url, allow_file: false }
    }
}

/// Fetches the submodules of the repository checked out in `root`, in order
/// (parents before their children). `timeout_secs` is the time for the whole
/// source, what the fetch of the project took included. `cfg.submodules == false` returns an
/// empty list without looking at `.gitmodules`.
pub fn fetch_submodules(root: &Path, cfg: &SourceCfg, timeout_secs: u64, opts: &Opts) -> Result<Vec<SubmoduleInfo>, Said> {
    let mut out = Vec::new();
    if !cfg.submodules {
        return Ok(out);
    }
    // The time that is left after the fetch of the project.
    let clock = crate::room::Clock::go_on(root, timeout_secs);
    let git = Git { opts, git: crate::hostgit::Git::new(root, if opts.allow_file { "file" } else { "https" }, &clock) };
    walk(&git, root, root, "", 1, cfg.depth, &mut out)?;
    Ok(out)
}

/// Why a commit was not fetched.
pub enum CommitError {
    /// A limit or a cancel: ends the job, the message is complete.
    Stop(Said),
    /// About this repository.
    Refused(Said),
}

/// Fetches exactly `commit` of `url` into the empty directory `dest` and checks
/// it out. `local`: a test's repository on this disk.
pub fn fetch_commit(git: &crate::hostgit::Git, dest: &Path, url: &str, commit: &str, local: bool) -> Result<(), CommitError> {
    use CommitError::{Refused, Stop};
    let fail = |what: Said| Refused(said!("{what} {commit} of {url}", what, commit, url));
    let ok = |args: &[&str]| git.write(dest, args).map(|o| o.status.success()).map_err(|e| Stop(e.into()));
    if !ok(&crate::hostgit::INIT)? {
        return Err(fail(said!("cannot initialise a repository for")));
    }
    // The same resolved and checked addresses as for the project.
    let options = if local {
        Vec::new()
    } else {
        crate::source::git_options(url).map_err(|d| match d {
            crate::source::Denied::Refused(why) => Refused(why),
            crate::source::Denied::Unresolved => fail(said!("cannot fetch commit")),
        })?
    };
    // A redirect or a limit ends the job at once; what else git refuses is `false`.
    let fetch = |args: &[&str]| -> Result<bool, CommitError> {
        let mut all: Vec<&str> = options.iter().map(String::as_str).collect();
        all.extend_from_slice(args);
        let o = git.write(dest, &all).map_err(|e| Stop(e.into()))?;
        if !o.status.success() && crate::source::is_redirect(&o.stderr) {
            return Err(Refused(Said::stored(crate::source::REDIRECTS)));
        }
        Ok(o.status.success())
    };
    // The pinned commit, shallow; a server that does not serve a commit
    // by id gets one full fetch of its branches instead.
    let shallow = fetch(&["fetch", "-q", "--depth=1", "--no-tags", "--no-recurse-submodules", "--", url, commit])?;
    if !shallow && !fetch(&["fetch", "-q", "--no-tags", "--no-recurse-submodules", "--", url])? {
        return Err(fail(said!("cannot fetch commit")));
    }
    let spec = format!("{commit}^{{commit}}");
    if !git.run(dest, &["cat-file", "-e", &spec]).map_err(|e| Stop(e.into()))?.status.success() {
        return Err(fail(said!("the repository does not contain commit")));
    }
    if !ok(&["-c", "advice.detachedHead=false", "checkout", "-q", "--detach", commit])? {
        return Err(fail(said!("cannot check out")));
    }
    let head = git.run(dest, &["rev-parse", "--verify", "HEAD^{commit}"]).map_err(|e| Stop(e.into()))?;
    if String::from_utf8_lossy(&head.stdout).trim() != commit {
        return Err(fail(said!("checked-out commit differs from")));
    }
    Ok(())
}

fn walk(git: &Git, root: &Path, dir: &Path, prefix: &str, level: u32, max: u32, out: &mut Vec<SubmoduleInfo>) -> Result<(), Said> {
    let entries = read_entries(git, dir)?;
    if entries.is_empty() {
        return Ok(());
    }
    if level > max {
        return Err(said!("{code}: {who} contains submodules at nesting level {level}, deeper than submodule_depth = {max}", code = CODE_DEPTH, who = if prefix.is_empty() { said!("the project") } else { said!("submodule {name}", name = format!("{prefix:?}")) }, level, max));
    }
    for e in entries {
        let full = if prefix.is_empty() { e.path.clone() } else { format!("{}/{}", prefix, e.path) };
        if out.len() >= MAX_SUBMODULES {
            return Err(refused(said!("more than {max_submodules} submodules", max_submodules = MAX_SUBMODULES)));
        }
        (git.opts.check_url)(&e.url).map_err(|err| refused(said!("{full}: {err}", full = format!("{:?}", full), err)))?;
        check_destination(root, &full)?;
        let dest = root.join(&full);
        std::fs::create_dir_all(&dest).map_err(|err| refused(said!("{full}: {err}", full = format!("{:?}", full), err)))?;
        fetch_commit(&git.git, &dest, &e.url, &e.commit, git.opts.allow_file).map_err(|err| match err {
            CommitError::Stop(message) => message,
            CommitError::Refused(why) => refused(said!("{full}: {why}", full = format!("{:?}", full), why)),
        })?;
        out.push(SubmoduleInfo { path: full.clone(), url: e.url.clone(), commit: e.commit.clone(), level });
        walk(git, root, &dest, &full, level + 1, max, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn tmp(tag: &str) -> PathBuf {
        let base = std::env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let d = base.join(format!("koval_sub_{}_{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .args(["-c", "protocol.file.allow=always", "-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    }

    fn new_repo(root: &Path, name: &str) -> PathBuf {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q", "-b", "main"]);
        d
    }

    fn commit_file(d: &Path, f: &str, content: &str) -> String {
        std::fs::write(d.join(f), content).unwrap();
        git(d, &["add", "-A"]);
        git(d, &["commit", "-q", "-m", "c"]);
        git(d, &["rev-parse", "HEAD"])
    }

    fn url_of(d: &Path) -> String {
        format!("file://{}", d.to_string_lossy())
    }

    fn allow_local(u: &str) -> Result<(), Said> {
        if u.starts_with("file://") {
            Ok(())
        } else {
            validate_url(u)
        }
    }

    fn lenient() -> Opts {
        Opts { check_url: allow_local, allow_file: true }
    }

    fn cfg(depth: u32) -> SourceCfg {
        SourceCfg { submodules: true, depth }
    }

    /// A parent whose `.gitmodules` is written by hand with `gitlink` as the
    /// pinned submodule at `path`.
    fn parent_with(root: &Path, gitmodules: &str, gitlinks: &[(&str, &str)]) -> PathBuf {
        let p = new_repo(root, "parent");
        std::fs::write(p.join(".gitmodules"), gitmodules).unwrap();
        git(&p, &["add", ".gitmodules"]);
        for (path, sha) in gitlinks {
            git(&p, &["update-index", "--add", "--cacheinfo", &format!("160000,{},{}", sha, path)]);
        }
        git(&p, &["commit", "-q", "-m", "p"]);
        p
    }

    fn checkout_parent(root: &Path, p: &Path) -> PathBuf {
        let dest = root.join("work");
        crate::worker::fetch_source(&url_of(p), "main", &dest).unwrap();
        dest
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn source_cfg_parsing() {
        assert_eq!(parse_source_cfg("", 3).unwrap(), SourceCfg { submodules: false, depth: 1 });
        assert_eq!(parse_source_cfg("[source]\nsubmodules = true\n", 3).unwrap(), SourceCfg { submodules: true, depth: 1 });
        assert_eq!(parse_source_cfg("[source]\nsubmodules = true\nsubmodule_depth = 3\n", 3).unwrap().depth, 3);
        let e = parse_source_cfg("[source]\nsubmodules = true\nsubmodule_depth = 4\n", 3).unwrap_err();
        assert!(e.starts_with(CODE_DEPTH), "{:?}", e);
        assert!(parse_source_cfg("[source]\nsubmodules = true\nsubmodule_depth = 4\n", 4).is_ok());
        for bad in [
            "[source]\nsubmodules = \"yes\"\n",
            "[source]\nsubmodule_depth = 2\n",
            "[source]\nsubmodules = true\nsubmodule_depth = 0\n",
            "[source]\nsubmodules = true\nsubmodule_depth = -1\n",
            "[source]\nsubmodules = true\nsubmodule_depth = 99\n",
            "[source]\nsubmodules = true\nrecursive = true\n",
        ] {
            assert!(parse_source_cfg(bad, 3).is_err(), "{}", bad);
        }
        // forge still parses a file with a [source] table
        assert!(toml::from_str::<crate::forge::KovalToml>("[source]\nsubmodules = true\n").is_ok());
    }

    #[test]
    fn url_validation() {
        assert!(validate_url("https://github.com/user/repo").is_ok());
        assert!(validate_url("https://github.com/user/repo.git").is_ok());
        for bad in [
            "file:///etc/passwd",
            "http://github.com/x/y",
            "git://github.com/x/y",
            "ssh://git@github.com/x/y",
            "git@github.com:x/y.git",
            "ext::sh -c id",
            "ext::https://github.com/x/y",
            "-upload-pack=id",
            "--upload-pack=id",
            "/local/path",
            "../relative",
            "./relative",
            "",
            "https://",
            "https:///path",
            "https://user:pw@github.com/x/y",
            "https://token@github.com/x/y",
            "https://github.com/x y",
            "https://github.com/x\ny",
            "https://github.com\\x",
            "https://github.com/a::b",
            "https://evil.com@github.com/x",
            "https://github.com/x?token=y",
            "https://github.com/x#y",
            "https://github.com/\u{202e}x",
        ] {
            assert!(validate_url(bad).is_err(), "must be refused: {:?}", bad);
        }
    }

    #[test]
    fn path_validation() {
        for ok in ["ext/lib", "3rdparty/llama.cpp", "a", "a/b/c", "vendor/.github-x", "x.git"] {
            assert!(validate_path(ok).is_ok(), "{}", ok);
        }
        for bad in [
            "", "/abs", "/", "..", "../x", "a/../b", "a/..", ".", "./a", "a/./b", "a//b", "a/", ".git", ".git/hooks", "a/.git", "a/.GIT/x",
            ".git.", ".git ", "git~1", "a\\b", "-opt", "a/-opt", "c:/x", "a\0b", "a\nb",
        ] {
            assert!(validate_path(bad).is_err(), "must be refused: {:?}", bad);
        }
    }

    #[test]
    fn disabled_returns_nothing_and_ignores_gitmodules() {
        let root = tmp("off");
        let p = parent_with(&root, "[submodule \"x\"]\n\tpath = x\n\turl = file:///etc\n", &[("x", SHA)]);
        let w = checkout_parent(&root, &p);
        assert!(fetch_submodules(&w, &SourceCfg::default(), 60, &Opts::production()).unwrap().is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn fetches_pinned_commit_not_branch_tip() {
        let root = tmp("pin");
        let lib = new_repo(&root, "lib");
        let pinned = commit_file(&lib, "a.txt", "one");
        // the branch moves on after the parent pinned it
        commit_file(&lib, "a.txt", "two");
        let p = parent_with(
            &root,
            &format!("[submodule \"lib\"]\n\tpath = 3rdparty/lib\n\turl = {}\n\tbranch = main\n", url_of(&lib)),
            &[("3rdparty/lib", &pinned)],
        );
        let w = checkout_parent(&root, &p);
        assert!(!w.join("3rdparty/lib/a.txt").exists());
        let subs = fetch_submodules(&w, &cfg(1), 120, &lenient()).unwrap();
        assert_eq!(subs, vec![SubmoduleInfo { path: "3rdparty/lib".into(), url: url_of(&lib), commit: pinned.clone(), level: 1 }]);
        assert_eq!(std::fs::read_to_string(w.join("3rdparty/lib/a.txt")).unwrap(), "one");
        assert_eq!(git(&w.join("3rdparty/lib"), &["rev-parse", "HEAD"]), pinned);
        assert!(cache_string(&subs).contains(&pinned));
        std::fs::remove_dir_all(&root).ok();
    }

    /// parent -> mid -> leaf; returns (parent, mid commit, leaf commit).
    fn chain(root: &Path) -> PathBuf {
        let leaf = new_repo(root, "leaf");
        let leaf_c = commit_file(&leaf, "leaf.txt", "leaf");
        let mid = new_repo(root, "mid");
        std::fs::write(mid.join(".gitmodules"), format!("[submodule \"leaf\"]\n\tpath = deep\n\turl = {}\n", url_of(&leaf))).unwrap();
        git(&mid, &["add", ".gitmodules"]);
        git(&mid, &["update-index", "--add", "--cacheinfo", &format!("160000,{},deep", leaf_c)]);
        git(&mid, &["commit", "-q", "-m", "m"]);
        let mid_c = git(&mid, &["rev-parse", "HEAD"]);
        parent_with(root, &format!("[submodule \"mid\"]\n\tpath = mid\n\turl = {}\n", url_of(&mid)), &[("mid", &mid_c)])
    }

    #[test]
    fn nested_up_to_depth_and_error_beyond() {
        let root = tmp("nest");
        let p = chain(&root);
        let w = checkout_parent(&root, &p);
        let e = fetch_submodules(&w, &cfg(1), 120, &lenient()).unwrap_err();
        assert!(e.starts_with(CODE_DEPTH), "{:?}", e);
        assert!(e.contains("level 2"), "{:?}", e);
        std::fs::remove_dir_all(&root).ok();

        let root = tmp("nest2");
        let p = chain(&root);
        let w = checkout_parent(&root, &p);
        let subs = fetch_submodules(&w, &cfg(2), 120, &lenient()).unwrap();
        assert_eq!(subs.iter().map(|s| (s.path.as_str(), s.level)).collect::<Vec<_>>(), vec![("mid", 1), ("mid/deep", 2)]);
        assert_eq!(std::fs::read_to_string(w.join("mid/deep/leaf.txt")).unwrap(), "leaf");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn production_rules_refuse_local_urls_end_to_end() {
        let root = tmp("prod");
        let lib = new_repo(&root, "lib");
        let c = commit_file(&lib, "a.txt", "x");
        let p = parent_with(&root, &format!("[submodule \"lib\"]\n\tpath = lib\n\turl = {}\n", url_of(&lib)), &[("lib", &c)]);
        let w = checkout_parent(&root, &p);
        let e = fetch_submodules(&w, &cfg(1), 60, &Opts::production()).unwrap_err();
        assert!(e.starts_with(CODE_REFUSED), "{:?}", e);
        assert!(!w.join("lib/a.txt").exists());
        std::fs::remove_dir_all(&root).ok();
    }

    /// The reason and the name are said; an address with a password is not.
    #[test]
    fn a_refused_address_is_not_repeated() {
        for url in ["https://ci:hunter2@example.com/r", "https://hunter2@example.com/r", "ci:hunter2@example.com:r", "http://example.com/r?hunter2"] {
            let e = refused_case(&format!("[submodule \"lib\"]\n\tpath = lib\n\turl = {url}\n"), &[("lib", SHA)]);
            assert!(e.starts_with(CODE_REFUSED) && e.contains("\"lib\"") && !e.contains("hunter2"), "{e}");
        }
    }

    fn refused_case(gitmodules: &str, links: &[(&str, &str)]) -> String {
        let root = tmp("bad");
        let p = parent_with(&root, gitmodules, links);
        let w = checkout_parent(&root, &p);
        let e = fetch_submodules(&w, &cfg(2), 60, &Opts::production()).expect_err(gitmodules);
        // nothing was created outside the checkout or under suspicious names
        assert!(!root.join("evil").exists());
        std::fs::remove_dir_all(&root).ok();
        e.into()
    }

    #[test]
    fn malicious_gitmodules_are_refused() {
        let good_url = "https://github.com/x/y";
        let cases: Vec<(String, Vec<(&str, &str)>)> = vec![
            // URL schemes and shapes
            ("[submodule \"a\"]\n\tpath = a\n\turl = file:///etc\n".to_string(), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n\turl = ext::sh -c id\n".into(), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n\turl = ssh://git@github.com/x/y\n".into(), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n\turl = ../sibling\n".into(), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n\turl = /abs/local\n".into(), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n\turl = --upload-pack=touch /tmp/x\n".into(), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n\turl = https://user:pass@github.com/x/y\n".into(), vec![("a", SHA)]),
            // paths
            (format!("[submodule \"a\"]\n\tpath = ../evil\n\turl = {}\n", good_url), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = /tmp/evil\n\turl = {}\n", good_url), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = a/../../evil\n\turl = {}\n", good_url), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = .git/hooks\n\turl = {}\n", good_url), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = x/.GIT/y\n\turl = {}\n", good_url), vec![("a", SHA)]),
            // update commands and modes
            (format!("[submodule \"a\"]\n\tpath = a\n\turl = {}\n\tupdate = !touch /tmp/pwned\n", good_url), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = a\n\turl = {}\n\tupdate = rebase\n", good_url), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = a\n\turl = {}\n\tupdate = none\n", good_url), vec![("a", SHA)]),
            // a bad entry without gitlink still refuses the whole file
            (format!("[submodule \"a\"]\n\tpath = a\n\turl = {}\n[submodule \"b\"]\n\tpath = ../evil\n\turl = {}\n", good_url, good_url), vec![("a", SHA)]),
            // structure
            (format!("[submodule \"a\"]\n\tpath = a\n\turl = {}\n", good_url), vec![("other", SHA)]),
            (format!("[submodule \"a\"]\n\turl = {}\n", good_url), vec![("a", SHA)]),
            ("[submodule \"a\"]\n\tpath = a\n".to_string(), vec![("a", SHA)]),
            (format!("[submodule \"a\"]\n\tpath = p\n\turl = {u}\n[submodule \"b\"]\n\tpath = p\n\turl = {u}\n", u = good_url), vec![("p", SHA)]),
        ];
        for (gm, links) in &cases {
            let e = refused_case(gm, links);
            assert!(e.starts_with(CODE_REFUSED), "{}\n=> {}", gm, e);
            // refused for the right reason, before anything was fetched
            let want = if gm.contains("update = ") {
                Some("update")
            } else if gm.contains("path = ../") || gm.contains("path = /") || gm.contains("path = a/../") || gm.contains(".git") {
                Some("path")
            } else if !gm.contains("url = https://github.com") {
                Some(if gm.contains("url = ") { "address" } else { "no url" })
            } else {
                None
            };
            if let Some(w) = want {
                assert!(e.contains(w), "{}\n=> {}", gm, e);
            }
        }
    }

    #[test]
    fn gitmodules_symlink_and_gitlink_without_file_are_refused() {
        // gitlink but no .gitmodules at all
        let root = tmp("nogm");
        let p = new_repo(&root, "parent");
        std::fs::write(p.join("f"), "x").unwrap();
        git(&p, &["add", "f"]);
        git(&p, &["update-index", "--add", "--cacheinfo", &format!("160000,{},a", SHA)]);
        git(&p, &["commit", "-q", "-m", "p"]);
        let w = checkout_parent(&root, &p);
        assert!(fetch_submodules(&w, &cfg(1), 60, &lenient()).unwrap_err().starts_with(CODE_REFUSED));
        std::fs::remove_dir_all(&root).ok();

        // .gitmodules is a symlink in the checkout
        let root = tmp("symgm");
        let p = parent_with(&root, &format!("[submodule \"a\"]\n\tpath = a\n\turl = {}\n", "https://github.com/x/y"), &[("a", SHA)]);
        let w = checkout_parent(&root, &p);
        std::fs::remove_file(w.join(".gitmodules")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", w.join(".gitmodules")).unwrap();
        assert!(fetch_submodules(&w, &cfg(1), 60, &lenient()).unwrap_err().starts_with(CODE_REFUSED));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn symlinked_parent_directory_is_refused() {
        let root = tmp("symdir");
        let outside = root.join("evil");
        std::fs::create_dir_all(&outside).unwrap();
        let lib = new_repo(&root, "lib");
        let c = commit_file(&lib, "a.txt", "x");
        let p = parent_with(&root, &format!("[submodule \"lib\"]\n\tpath = link/lib\n\turl = {}\n", url_of(&lib)), &[("link/lib", &c)]);
        let w = checkout_parent(&root, &p);
        // the checkout made link/ a directory; make it a symlink out of the tree
        std::fs::remove_dir_all(w.join("link")).unwrap();
        std::os::unix::fs::symlink(&outside, w.join("link")).unwrap();
        let e = fetch_submodules(&w, &cfg(1), 60, &lenient()).unwrap_err();
        assert!(e.starts_with(CODE_REFUSED) && e.contains("symbolic link"), "{:?}", e);
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "something was written through the symlink");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn missing_commit_is_a_clear_error() {
        let root = tmp("nocommit");
        let lib = new_repo(&root, "lib");
        commit_file(&lib, "a.txt", "x");
        let p = parent_with(&root, &format!("[submodule \"lib\"]\n\tpath = lib\n\turl = {}\n", url_of(&lib)), &[("lib", SHA)]);
        let w = checkout_parent(&root, &p);
        let e = fetch_submodules(&w, &cfg(1), 60, &lenient()).unwrap_err();
        assert!(e.starts_with(CODE_REFUSED) && e.contains(SHA), "{:?}", e);
        std::fs::remove_dir_all(&root).ok();
    }
}
