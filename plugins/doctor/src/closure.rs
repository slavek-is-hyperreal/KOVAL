//! The shared-library closure of a binary: `DT_NEEDED`, recursively, found
//! the way glibc's dynamic loader searches. Libraries that cannot be found
//! are reported, never guessed.
//!
//! Search order for a name without `/`, needed by object O (`ld.so(8)`):
//! 1. `DT_RPATH` of O, then of the object that loaded O, up to the
//!    executable, only when O has no `DT_RUNPATH`;
//! 2. `--library-path` (the doctor's stand-in for `LD_LIBRARY_PATH`; the
//!    environment variable is not read, so the result does not depend on
//!    the shell);
//! 3. `DT_RUNPATH` of O;
//! 4. the directories of `/etc/ld.so.conf` (with `include`), from which
//!    `ld.so.cache` is built; the cache file itself is not read;
//! 5. the default directories (multiarch and plain `lib`).
//!
//! `$ORIGIN` is expanded to the directory of the object; entries with other
//! dynamic string tokens (`$LIB`, `$PLATFORM`) are skipped and reported.
//! With `--sysroot`, every absolute directory and path is looked up under it.
//! A candidate of another class or machine is skipped, as the loader does.

use crate::elf::{self, Elf};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub sysroot: Option<PathBuf>,
    pub library_path: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The binary given on the command line.
    Root,
    /// Found through `DT_NEEDED`.
    Needed,
    /// The program interpreter (`PT_INTERP`), loaded with every dynamic
    /// executable.
    Interpreter,
}

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    /// Path as found (under the sysroot when one is given).
    pub path: String,
    /// Canonical path, used to load each file once.
    pub real_path: String,
    /// The `DT_NEEDED` name (the path for the root and the interpreter).
    pub name: String,
    pub soname: Option<String>,
    pub role: Role,
    /// Which search step found it: `rpath`, `library_path`, `runpath`,
    /// `ld.so.conf`, `default`, `path` (a name with `/`), `root`, `interp`.
    pub found_by: String,
    pub needed_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Unresolved {
    pub name: String,
    pub needed_by: String,
    /// Directories searched, in order.
    pub searched: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Closure {
    pub nodes: Vec<Node>,
    pub unresolved: Vec<Unresolved>,
    /// Search-path entries that could not be used (`$LIB`, `$PLATFORM`).
    pub skipped_entries: Vec<String>,
}

fn default_dirs(bitness: u32) -> &'static [&'static str] {
    if bitness == 64 {
        &[
            "/lib/x86_64-linux-gnu",
            "/usr/lib/x86_64-linux-gnu",
            "/lib64",
            "/usr/lib64",
            "/lib",
            "/usr/lib",
        ]
    } else {
        &[
            "/lib/i386-linux-gnu",
            "/usr/lib/i386-linux-gnu",
            "/lib32",
            "/usr/lib32",
            "/lib",
            "/usr/lib",
        ]
    }
}

fn under(sysroot: &Option<PathBuf>, p: &str) -> PathBuf {
    match sysroot {
        Some(r) if p.starts_with('/') => r.join(p.trim_start_matches('/')),
        _ => PathBuf::from(p),
    }
}

/// `*` in the last path component only, as `ld.so.conf` uses it.
fn glob_files(pattern: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (
        pattern.parent(),
        pattern.file_name().map(|n| n.to_string_lossy().to_string()),
    ) else {
        return Vec::new();
    };
    if !name.contains('*') {
        return if pattern.is_file() {
            vec![pattern.to_path_buf()]
        } else {
            Vec::new()
        };
    }
    let (pre, post) = name.split_once('*').unwrap_or((&name, ""));
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .is_some_and(|n| {
                            n.starts_with(pre)
                                && n.ends_with(post)
                                && n.len() >= pre.len() + post.len()
                        })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Directories listed by `/etc/ld.so.conf` (under the sysroot), with
/// `include` lines followed (depth-limited).
pub fn ld_so_conf_dirs(sysroot: &Option<PathBuf>) -> Vec<String> {
    fn read(file: &Path, sysroot: &Option<PathBuf>, depth: u32, out: &mut Vec<String>) {
        if depth > 8 {
            return;
        }
        let Ok(text) = std::fs::read_to_string(file) else {
            return;
        };
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with("hwcap ") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("include") {
                if rest.starts_with(char::is_whitespace) {
                    for pat in rest.split_whitespace() {
                        let p = if pat.starts_with('/') {
                            under(sysroot, pat)
                        } else {
                            file.parent().unwrap_or(Path::new("/")).join(pat)
                        };
                        for f in glob_files(&p) {
                            read(&f, sysroot, depth + 1, out);
                        }
                    }
                    continue;
                }
            }
            for d in line
                .split(|c: char| c.is_whitespace() || c == ':' || c == ',')
                .filter(|d| !d.is_empty())
            {
                if !out.iter().any(|x| x == d) {
                    out.push(d.to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    read(&under(sysroot, "/etc/ld.so.conf"), sysroot, 0, &mut out);
    out
}

struct Loaded {
    path: PathBuf,
    elf: Elf,
    /// RPATH chain of the loaders, nearest first (for objects without RUNPATH).
    loader_rpaths: Vec<(PathBuf, String)>,
}

fn split_path_list(s: &str) -> Vec<String> {
    s.split(':')
        .map(|x| {
            if x.is_empty() {
                ".".to_string()
            } else {
                x.to_string()
            }
        })
        .collect()
}

/// Expands `$ORIGIN` against the directory of `obj`; `None` when another
/// dynamic string token remains.
fn expand(entry: &str, obj: &Path) -> Option<String> {
    let origin = obj
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| ".".into());
    let s = entry
        .replace("${ORIGIN}", &origin)
        .replace("$ORIGIN", &origin);
    if s.contains('$') {
        None
    } else {
        Some(s)
    }
}

fn read_elf(p: &Path) -> Option<Elf> {
    let meta = std::fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() > crate::MAX_FILE_BYTES {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    Elf::parse(&b)
}

/// The file behind `p`, following symbolic links as a process whose root is
/// the sysroot would: an absolute link inside the sysroot stays inside it
/// (the host's library of the same name must never stand in for it).
fn real_path(sysroot: &Option<PathBuf>, p: &Path) -> PathBuf {
    let plain = || std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(root) = sysroot.as_ref().and_then(|r| std::fs::canonicalize(r).ok()) else {
        return plain();
    };
    let given = sysroot.as_deref().unwrap_or(Path::new("/"));
    let Ok(rel) = p.strip_prefix(given).or_else(|_| p.strip_prefix(&root)) else {
        return plain();
    };
    let parts = |q: &Path| -> Vec<std::ffi::OsString> {
        q.components()
            .filter_map(|c| match c {
                Component::Normal(n) => Some(n.to_os_string()),
                Component::ParentDir => Some("..".into()),
                _ => None,
            })
            .collect()
    };
    let mut todo: VecDeque<std::ffi::OsString> = parts(rel).into();
    let mut cur = root.clone();
    let mut links = 0;
    while let Some(c) = todo.pop_front() {
        if c == ".." {
            if cur != root {
                cur.pop();
            }
            continue;
        }
        let next = cur.join(&c);
        match std::fs::read_link(&next) {
            Ok(target) if links < 40 => {
                links += 1;
                if target.is_absolute() {
                    cur = root.clone();
                }
                for t in parts(&target).into_iter().rev() {
                    todo.push_front(t);
                }
            }
            _ => cur = next,
        }
    }
    cur
}

fn compatible(p: &Path, bitness: u32) -> bool {
    let Ok(mut f) = std::fs::File::open(p) else {
        return false;
    };
    let mut head = [0u8; 64];
    use std::io::Read;
    if f.read(&mut head).unwrap_or(0) < 52 {
        return false;
    }
    match elf::ident(&head) {
        Some((elf::EM_X86_64, true)) => bitness == 64,
        Some((elf::EM_386, false)) => bitness == 32,
        _ => false,
    }
}

/// Resolves the closure of `root`.
pub fn resolve(root: &Path, opts: &Options) -> Result<Closure, String> {
    let root_elf = read_elf(root)
        .ok_or_else(|| format!("{}: not a readable x86 or x86-64 ELF file", root.display()))?;
    let bitness = root_elf.bitness;
    let conf = ld_so_conf_dirs(&opts.sysroot);
    let mut c = Closure::default();
    let mut by_real: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    let canon = |p: &Path| real_path(&opts.sysroot, p);

    let root_real = canon(root);
    c.nodes.push(Node {
        path: root.display().to_string(),
        real_path: root_real.display().to_string(),
        name: root.display().to_string(),
        soname: root_elf.soname.clone(),
        role: Role::Root,
        found_by: "root".into(),
        needed_by: Vec::new(),
    });
    by_real.insert(root_real, 0);
    if let Some(s) = &root_elf.soname {
        by_name.insert(s.clone(), 0);
    }
    let interp = root_elf.interp.clone();
    let mut queue: VecDeque<Loaded> = VecDeque::new();
    queue.push_back(Loaded {
        path: root.to_path_buf(),
        elf: root_elf,
        loader_rpaths: Vec::new(),
    });

    while let Some(obj) = queue.pop_front() {
        let obj_name = obj.path.display().to_string();
        // RPATH chain for this object's own needs (used only without RUNPATH).
        let mut rpaths: Vec<(PathBuf, String)> = Vec::new();
        if let Some(r) = &obj.elf.rpath {
            rpaths.push((obj.path.clone(), r.clone()));
        }
        rpaths.extend(obj.loader_rpaths.iter().cloned());
        for name in obj.elf.needed.clone() {
            if let Some(&i) = by_name.get(&name) {
                if !c.nodes[i].needed_by.contains(&obj_name) {
                    c.nodes[i].needed_by.push(obj_name.clone());
                }
                continue;
            }
            let mut searched: Vec<String> = Vec::new();
            let mut found: Option<(PathBuf, &'static str)> = None;
            if name.contains('/') {
                let p = under(&opts.sysroot, &name);
                searched.push(p.display().to_string());
                if compatible(&canon(&p), bitness) {
                    found = Some((p, "path"));
                }
            } else {
                let mut steps: Vec<(&'static str, Vec<PathBuf>)> = Vec::new();
                let mut add = |step: &'static str, dirs: Vec<PathBuf>| steps.push((step, dirs));
                if obj.elf.runpath.is_none() {
                    let mut d = Vec::new();
                    for (owner, list) in &rpaths {
                        for e in split_path_list(list) {
                            match expand(&e, owner) {
                                Some(x) if e.contains("$ORIGIN") || e.contains("${ORIGIN}") => {
                                    d.push(PathBuf::from(x))
                                }
                                Some(x) => d.push(under(&opts.sysroot, &x)),
                                None => c.skipped_entries.push(format!(
                                    "{}: RPATH entry {}",
                                    owner.display(),
                                    e
                                )),
                            }
                        }
                    }
                    add("rpath", d);
                }
                add(
                    "library_path",
                    opts.library_path
                        .iter()
                        .map(|x| under(&opts.sysroot, x))
                        .collect(),
                );
                if let Some(rp) = &obj.elf.runpath {
                    let mut d = Vec::new();
                    for e in split_path_list(rp) {
                        match expand(&e, &obj.path) {
                            Some(x) if e.contains("$ORIGIN") || e.contains("${ORIGIN}") => {
                                d.push(PathBuf::from(x))
                            }
                            Some(x) => d.push(under(&opts.sysroot, &x)),
                            None => c.skipped_entries.push(format!(
                                "{}: RUNPATH entry {}",
                                obj.path.display(),
                                e
                            )),
                        }
                    }
                    add("runpath", d);
                }
                add(
                    "ld.so.conf",
                    conf.iter().map(|x| under(&opts.sysroot, x)).collect(),
                );
                add(
                    "default",
                    default_dirs(bitness)
                        .iter()
                        .map(|x| under(&opts.sysroot, x))
                        .collect(),
                );
                'search: for (step, dirs) in steps {
                    for d in dirs {
                        let p = d.join(&name);
                        searched.push(d.display().to_string());
                        if compatible(&canon(&p), bitness) {
                            found = Some((p, step));
                            break 'search;
                        }
                    }
                }
            }
            let Some((path, step)) = found else {
                searched.dedup();
                c.unresolved.push(Unresolved {
                    name: name.clone(),
                    needed_by: obj_name.clone(),
                    searched,
                });
                continue;
            };
            let real = canon(&path);
            if let Some(&i) = by_real.get(&real) {
                by_name.insert(name.clone(), i);
                if !c.nodes[i].needed_by.contains(&obj_name) {
                    c.nodes[i].needed_by.push(obj_name.clone());
                }
                continue;
            }
            let Some(e) = read_elf(&real) else {
                c.unresolved.push(Unresolved {
                    name: name.clone(),
                    needed_by: obj_name.clone(),
                    searched: vec![format!("{} (unreadable or too large)", path.display())],
                });
                continue;
            };
            let i = c.nodes.len();
            c.nodes.push(Node {
                path: path.display().to_string(),
                real_path: real.display().to_string(),
                name: name.clone(),
                soname: e.soname.clone(),
                role: Role::Needed,
                found_by: step.into(),
                needed_by: vec![obj_name.clone()],
            });
            by_real.insert(real, i);
            by_name.insert(name.clone(), i);
            if let Some(s) = &e.soname {
                by_name.entry(s.clone()).or_insert(i);
            }
            let loader_rpaths = if e.runpath.is_none() {
                rpaths.clone()
            } else {
                Vec::new()
            };
            queue.push_back(Loaded {
                path,
                elf: e,
                loader_rpaths,
            });
        }
    }

    if let Some(ip) = interp {
        let p = under(&opts.sysroot, &ip);
        let real = canon(&p);
        if let Some(&i) = by_real.get(&real) {
            c.nodes[i].role = Role::Interpreter;
        } else if compatible(&canon(&p), bitness) {
            c.nodes.push(Node {
                path: p.display().to_string(),
                real_path: real.display().to_string(),
                name: ip.clone(),
                soname: None,
                role: Role::Interpreter,
                found_by: "interp".into(),
                needed_by: vec![c.nodes[0].path.clone()],
            });
        } else {
            c.unresolved.push(Unresolved {
                name: ip,
                needed_by: c.nodes[0].path.clone(),
                searched: vec![p.display().to_string()],
            });
        }
    }
    c.skipped_entries.sort();
    c.skipped_entries.dedup();
    Ok(c)
}
