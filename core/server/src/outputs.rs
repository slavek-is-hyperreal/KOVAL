//! The files of a finished build: what is scanned and what is packed.
//!
//! One list serves both, so the scan and the packing see the same files of the
//! output directory. Programs are the files at the top of the output directory (as
//! before libraries were returned); libraries, headers and pkg-config files
//! keep the paths they have under the install prefix (`lib/`, `lib64/`,
//! `include/`, `share/`).
//!
//! The guest cannot return symbolic links (the extractor refuses them). It
//! names the library links in `.koval-links`; [`add_links`] checks each one and
//! makes it on the host.

use crate::said::{said, Said};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Directories of the install tree that may be part of an artifact.
pub const TREE_DIRS: [&str; 4] = ["include", "lib", "lib64", "share"];
/// The guest's list of symbolic links: `path\0target\0` pairs.
pub const LINKS_FILE: &str = ".koval-links";
/// Names of this form at the top are Koval's own, never part of an artifact.
const RESERVED_PREFIX: &str = ".koval";
/// The SWARog record the server itself puts into a result built with SWARog.
pub const SWAROG_RECORD: &str = "koval-swarog.json";

const MAX_DEPTH: usize = 32;
const MAX_LINKS: usize = 4096;
const MAX_LINKS_BYTES: u64 = 1 << 20;
/// Links between a link and the file it ends at.
const MAX_HOPS: usize = 8;

/// Every regular file of the artifact, as sorted paths relative to `dir`.
pub fn files(dir: &Path) -> Result<Vec<String>, Said> {
    let mut out = Vec::new();
    walk(dir, "", 0, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<String>) -> Result<(), Said> {
    if depth > MAX_DEPTH {
        return Err(said!("the build installed directories nested too deeply"));
    }
    let at = dir.join(prefix);
    for e in std::fs::read_dir(&at).map_err(|e| said!("Failed to read build outputs: {why}", why = e))? {
        let e = e.map_err(|e| said!("Failed to read build outputs: {why}", why = e))?;
        let name = e.file_name().into_string().map_err(|_| said!("a build output has a name that is not UTF-8"))?;
        // `file_type` does not follow links: a link is neither.
        let kind = e.file_type().map_err(|e| said!("Failed to read build outputs: {why}", why = e))?;
        if depth == 0 && name.starts_with(RESERVED_PREFIX) {
            continue;
        }
        let path = if prefix.is_empty() { name.clone() } else { format!("{}/{}", prefix, name) };
        if kind.is_dir() {
            if depth > 0 || TREE_DIRS.contains(&name.as_str()) {
                walk(dir, &path, depth + 1, out)?;
            }
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Refuses a result that holds a file of the server's own name: nobody could
/// tell the two apart in the artifact. Asked before the server writes its own.
pub fn refuse_reserved(dir: &Path) -> Result<(), Said> {
    match std::fs::symlink_metadata(dir.join(SWAROG_RECORD)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(said!("Failed to read build outputs: {why}", why = e)),
        Ok(_) => Err(said!("the build produced a file named {file}, which Koval reserves for SWARog metadata", file = SWAROG_RECORD)),
    }
}

/// Removes files from the outputs, and the listed links that end at them.
pub fn drop_files(dir: &Path, files: &[String]) -> Result<(), Said> {
    let fail = |e: std::io::Error| said!("cannot leave a file out of the result: {why}", why = e);
    for f in files {
        std::fs::remove_file(dir.join(f)).map_err(fail)?;
    }
    let manifest = dir.join(LINKS_FILE);
    if !std::fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file() && m.len() <= MAX_LINKS_BYTES) {
        return Ok(());
    }
    let text = std::fs::read_to_string(&manifest).map_err(fail)?;
    let words: Vec<&str> = text.split_terminator('\0').collect();
    let (pairs, _) = words.as_chunks::<2>();
    if pairs.len() > MAX_LINKS {
        // Refused by `add_links`.
        return Ok(());
    }
    let sibling = |path: &str, target: &str| format!("{}/{}", path.rsplit_once('/').map_or("", |p| p.0), target);
    let removed: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let links: BTreeMap<String, String> = pairs.iter().map(|p| (p[0].to_string(), sibling(p[0], p[1]))).collect();
    // A link to a link to a removed file goes too.
    let gone = |path: &str| {
        let mut at = path;
        for _ in 0..=MAX_HOPS + 1 {
            if removed.contains(at) {
                return true;
            }
            match links.get(at) {
                Some(next) => at = next,
                None => return false,
            }
        }
        false
    };
    let kept: String = pairs.iter().filter(|p| !gone(p[0])).flat_map(|p| [p[0], "\0", p[1], "\0"]).collect();
    std::fs::write(&manifest, kept).map_err(fail)
}

/// Makes the symbolic links the guest listed and returns their paths, sorted.
/// A link must sit in the install tree, point at a name in its own directory
/// and end, directly or through other listed links, at one of `files`.
pub fn add_links(dir: &Path, files: &[String]) -> Result<Vec<String>, Said> {
    let manifest = dir.join(LINKS_FILE);
    let meta = match std::fs::symlink_metadata(&manifest) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(said!("cannot read the list of links: {why}", why = e)),
    };
    let bad = |m: Said| said!("the build returned an invalid list of links: {what}", what = m);
    if !meta.is_file() || meta.len() > MAX_LINKS_BYTES {
        return Err(bad(said!("not a regular file of at most 1 MiB")));
    }
    let bytes = std::fs::read(&manifest).map_err(|e| said!("cannot read the list of links: {why}", why = e))?;
    let text = String::from_utf8(bytes).map_err(|_| bad(said!("not UTF-8")))?;
    let mut words: Vec<&str> = text.split('\0').collect();
    if words.pop() != Some("") || !words.len().is_multiple_of(2) {
        return Err(bad(said!("not NUL-terminated pairs")));
    }
    if words.len() / 2 > MAX_LINKS {
        return Err(bad(said!("too many links")));
    }
    let have: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    // Directories that hold a returned file: a link never creates one.
    let mut links: BTreeMap<String, String> = BTreeMap::new();
    for pair in words.chunks(2) {
        let (path, target) = (pair[0], pair[1]);
        let parts: Vec<&str> = path.split('/').collect();
        let plain = |s: &str| !s.is_empty() && s != "." && s != ".." && !s.contains('/') && !s.chars().any(char::is_control);
        if parts.len() < 2 || !TREE_DIRS.contains(&parts[0]) || !parts.iter().all(|p| plain(p)) || !plain(target) {
            return Err(bad(format!("{path:?} -> {target:?}").into()));
        }
        if have.contains(path) || links.insert(path.to_string(), target.to_string()).is_some() {
            return Err(bad(said!("{path} is named twice", path = format!("{:?}", path))));
        }
    }
    let sibling = |path: &str, target: &str| format!("{}/{}", path.rsplit_once('/').map_or("", |p| p.0), target);
    for (path, target) in &links {
        let mut at = sibling(path, target);
        let mut hops = 0;
        while let Some(next) = links.get(&at) {
            hops += 1;
            if hops > MAX_HOPS {
                return Err(bad(said!("{path} does not end at a file", path = format!("{:?}", path))));
            }
            at = sibling(&at, next);
        }
        if !have.contains(at.as_str()) {
            return Err(bad(said!("{path} does not end at a returned file", path = format!("{:?}", path))));
        }
    }
    for (path, target) in &links {
        // The parent exists: it holds the file the link ends at.
        std::os::unix::fs::symlink(target, dir.join(path)).map_err(|e| said!("cannot make the link {path}: {why}", path = format!("{:?}", path), why = e))?;
    }
    Ok(links.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("koval_outputs_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        for f in files {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "x").unwrap();
        }
        d
    }

    #[test]
    fn the_list_holds_programs_and_the_install_tree_only() {
        let d = tree(&[
            "prog",
            "koval-swarog.json",
            ".koval-links",
            ".koval-swarog/1.json",
            "lib/libz.so.1.3",
            "lib/pkgconfig/zlib.pc",
            "include/z/zlib.h",
            "share/pkgconfig/a.pc",
            "other/x",
        ]);
        std::os::unix::fs::symlink("/etc/passwd", d.join("lib/evil")).unwrap();
        assert_eq!(
            files(&d).unwrap(),
            ["include/z/zlib.h", "koval-swarog.json", "lib/libz.so.1.3", "lib/pkgconfig/zlib.pc", "prog", "share/pkgconfig/a.pc"]
        );
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn links_to_a_removed_file_go_with_it() {
        let d = tree(&["lib/liba.a", "lib/libb.so.1", "prog"]);
        std::fs::write(d.join(LINKS_FILE), "lib/x.a\0liba.a\0lib/y.a\0x.a\0lib/libb.so\0libb.so.1\0").unwrap();
        drop_files(&d, &["lib/liba.a".to_string()]).unwrap();
        let list = files(&d).unwrap();
        assert_eq!(list, ["lib/libb.so.1", "prog"]);
        assert_eq!(add_links(&d, &list).unwrap(), ["lib/libb.so"]);
        std::fs::remove_dir_all(&d).ok();
    }

    /// A chain listed from its end, as long as the list may be.
    #[test]
    fn a_long_list_of_links_is_read_in_a_moment() {
        let d = tree(&["lib/z", "prog"]);
        let n = 60_000;
        let list: String = (0..n).rev().map(|i| format!("lib/{}\0{}\0", i, if i == 0 { "z".to_string() } else { (i - 1).to_string() })).collect();
        // In the order that finds one link per look at the list.
        std::fs::write(d.join(LINKS_FILE), list).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = d.clone();
        std::thread::spawn(move || tx.send(drop_files(&dir, &["lib/z".to_string()])));
        let done = rx.recv_timeout(std::time::Duration::from_secs(20));
        assert!(done.is_ok(), "still busy");
        assert!(add_links(&d, &files(&d).unwrap()).is_err());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn links_are_made_only_inside_their_directory() {
        let d = tree(&["lib/libz.so.1.3", "lib64/x", "prog"]);
        let list = files(&d).unwrap();
        std::fs::write(d.join(LINKS_FILE), "lib/libz.so\0libz.so.1\0lib/libz.so.1\0libz.so.1.3\0").unwrap();
        assert_eq!(add_links(&d, &list).unwrap(), ["lib/libz.so", "lib/libz.so.1"]);
        assert_eq!(std::fs::read_to_string(d.join("lib/libz.so")).unwrap(), "x");
        std::fs::remove_dir_all(&d).ok();

        for bad in [
            "lib/a\0/etc/passwd\0",
            "lib/a\0../prog\0",
            "lib/a\0..\0",
            "lib/../a\0libz.so.1.3\0",
            "/lib/a\0libz.so.1.3\0",
            "a\0prog\0",
            "other/a\0libz.so.1.3\0",
            "lib/a\0missing\0",
            "lib/a\0a\0",
            "lib/a\0b\0lib/b\0a\0",
            "lib/libz.so.1.3\0libz.so.1.3\0",
            "lib/a\0libz.so.1.3\0lib/a\0libz.so.1.3\0",
            // lib64/x is a file, but not in the link's directory.
            "lib/a\0x\0",
            "lib/a\0libz.so.1.3",
            "lib/a\0",
        ] {
            let d = tree(&["lib/libz.so.1.3", "lib64/x", "prog"]);
            let list = files(&d).unwrap();
            std::fs::write(d.join(LINKS_FILE), bad).unwrap();
            assert!(add_links(&d, &list).is_err(), "{:?}", bad);
            assert!(!d.join("lib/a").exists() && std::fs::symlink_metadata(d.join("lib/a")).is_err(), "{:?}", bad);
            std::fs::remove_dir_all(&d).ok();
        }
    }
}
