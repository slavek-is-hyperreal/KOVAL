//! Which crates of a `Cargo.lock` are there for tests alone. The file itself
//! does not say it: it lists the dev-dependencies of the project's own crates
//! among the others. `cargo build` leaves them out, and those of other crates
//! are never in it (The Cargo Book: Specifying Dependencies, Development
//! dependencies; Dependency Resolution, Dev-dependencies).
//!
//! So a crate is a test part when every way to it from the project's own
//! crates goes through a dev-dependency of one of them. Build scripts and
//! procedural macros run during the build: they count like all others.
//!
//! The project is the one that is judged and may be hostile, so nothing is
//! guessed: at anything unexpected (a manifest that cannot be found, two of one
//! name, a way to bring in crates that is not read here) no crate is a test
//! part. The code of the project is never run.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

/// Name, version, source as the lock file writes them.
pub type Package = (String, String, Option<String>);

const MAX_MANIFESTS: usize = 1000;
/// What a `.cargo/config.toml` may hold here; another table could bring in
/// other crates than the manifests say.
const HARMLESS: &[&str] = &["alias", "build", "env", "http", "net", "profile", "registries", "registry", "target", "term"];

/// Names of the packages that one manifest depends on.
#[derive(Default)]
struct Depends {
    built: BTreeSet<String>,
    tested: BTreeSet<String>,
}

fn same(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}

/// The table at `key`; `None` when it is there and is no table.
fn table<'a>(of: &'a Table, key: &str) -> Option<Option<&'a Table>> {
    match of.get(key) {
        None => Some(None),
        Some(v) => v.as_table().map(Some),
    }
}

struct Reader {
    root: PathBuf,
    shared: Table,
    /// Folders whose manifest was read, and those that wait.
    read: BTreeSet<PathBuf>,
    wait: Vec<PathBuf>,
    found: BTreeMap<String, Depends>,
}

impl Reader {
    fn manifest(&self, dir: &Path) -> Option<Table> {
        toml::from_str(&crate::worker::read_project_file(&dir.join("Cargo.toml")).ok()??).ok()
    }

    /// A folder of the checkout, links followed; never one outside of it.
    fn folder(&self, from: &Path, path: &str) -> Option<PathBuf> {
        from.join(path).canonicalize().ok().filter(|d| d.starts_with(&self.root) && d.is_dir())
    }

    fn dependencies(&mut self, dir: &Path, deps: &Table, into: &mut BTreeSet<String>) -> Option<()> {
        for (key, value) in deps {
            let (mut value, mut from) = (value.clone(), dir.to_path_buf());
            if value.get("workspace").is_some() {
                (value, from) = (self.shared.get(key)?.clone(), self.root.clone());
            }
            let name = match &value {
                Value::String(_) => key.clone(),
                Value::Table(t) if t.contains_key("base") || t.contains_key("workspace") => return None,
                Value::Table(t) => {
                    if let Some(path) = t.get("path") {
                        let folder = self.folder(&from, path.as_str()?)?;
                        self.wait.push(folder);
                    }
                    t.get("package").map_or(Some(key.as_str()), Value::as_str)?.to_string()
                }
                _ => return None,
            };
            into.insert(same(&name));
        }
        Some(())
    }

    fn package(&mut self, dir: &Path, m: &Table) -> Option<()> {
        let Some(package) = table(m, "package")? else { return Some(()) };
        let mut out = Depends::default();
        let mut tables = vec![m];
        for t in table(m, "target")?.into_iter().flat_map(|t| t.values()) {
            tables.push(t.as_table()?);
        }
        for t in tables {
            for key in ["dependencies", "build-dependencies", "build_dependencies"] {
                self.dependencies(dir, table(t, key)?.unwrap_or(&Table::new()), &mut out.built)?;
            }
            for key in ["dev-dependencies", "dev_dependencies"] {
                self.dependencies(dir, table(t, key)?.unwrap_or(&Table::new()), &mut out.tested)?;
            }
        }
        self.found.insert(package.get("name")?.as_str()?.to_string(), out).is_none().then_some(())
    }

    fn members(&mut self, workspace: &Table) -> Option<()> {
        for m in workspace.get("members").map_or(Some(&Vec::new()), Value::as_array)? {
            let m = m.as_str()?;
            let (path, all) = m.strip_suffix("/*").map_or((m, false), |p| (p, true));
            if path.contains(['*', '?', '[', '{']) {
                return None;
            }
            let dir = self.folder(&self.root.clone(), path)?;
            if !all {
                self.wait.push(dir);
                continue;
            }
            for e in std::fs::read_dir(dir).ok()? {
                let e = e.ok()?.path();
                if std::fs::symlink_metadata(e.join("Cargo.toml")).is_ok() {
                    self.wait.push(e.canonicalize().ok().filter(|d| d.starts_with(&self.root))?);
                }
                if self.wait.len() > MAX_MANIFESTS {
                    return None;
                }
            }
        }
        Some(())
    }
}

/// The dependencies of every crate that the project itself can bring in.
fn own_crates(root: &Path) -> Option<BTreeMap<String, Depends>> {
    let root = root.canonicalize().ok()?;
    let mut r = Reader { root: root.clone(), shared: Table::new(), read: BTreeSet::new(), wait: vec![root.clone()], found: BTreeMap::new() };
    for config in [".cargo/config", ".cargo/config.toml"] {
        // A link is an error here, and no answer.
        let config: Table = match crate::worker::read_project_file(&root.join(config)).ok()? {
            Some(text) => toml::from_str(&text).ok()?,
            None => continue,
        };
        if config.keys().any(|k| !HARMLESS.contains(&k.as_str())) {
            return None;
        }
    }
    let top = r.manifest(&root)?;
    if ["patch", "replace", "cargo-features"].iter().any(|k| top.contains_key(*k)) {
        return None;
    }
    if let Some(w) = table(&top, "workspace")? {
        r.shared = table(w, "dependencies")?.cloned().unwrap_or_default();
        r.members(w)?;
    }
    while let Some(dir) = r.wait.pop() {
        if !r.read.insert(dir.clone()) {
            continue;
        }
        if r.read.len() > MAX_MANIFESTS {
            return None;
        }
        // A crate of another workspace inherits from that one, not from the top.
        for above in dir.ancestors().take_while(|a| *a != root) {
            if std::fs::symlink_metadata(above.join("Cargo.toml")).is_ok() && r.manifest(above)?.contains_key("workspace") {
                return None;
            }
        }
        let m = r.manifest(&dir)?;
        if table(&m, "package")?.is_some_and(|p| p.contains_key("workspace")) {
            return None;
        }
        r.package(&dir, &m)?;
    }
    Some(r.found)
}

/// The crates of the lock file `text` that only tests of the project use.
/// Empty as well when that cannot be told.
pub fn only_for_tests(root: &Path, text: &str) -> BTreeSet<Package> {
    find(root, text).unwrap_or_default()
}

fn find(root: &Path, text: &str) -> Option<BTreeSet<Package>> {
    #[derive(Deserialize)]
    struct Lock {
        package: Vec<Locked>,
        /// Of very old files: the project stands apart from the others.
        root: Option<Value>,
    }
    #[derive(Deserialize)]
    struct Locked {
        name: String,
        version: String,
        source: Option<String>,
        #[serde(default)]
        dependencies: Vec<String>,
    }
    let lock: Lock = toml::from_str(text).ok()?;
    if lock.root.is_some() {
        return None;
    }
    let own = own_crates(root)?;
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, p) in lock.package.iter().enumerate() {
        by_name.entry(&p.name).or_default().push(i);
    }
    // `name`, `name version` or `name version (source)`.
    let named = |d: &str| -> Option<Vec<usize>> {
        let mut words = d.splitn(3, ' ');
        let (name, version, source) = (words.next()?, words.next(), words.next().map(|s| s.trim_matches(['(', ')'])));
        let fits = |i: &&usize| version.is_none_or(|v| lock.package[**i].version == v) && source.is_none_or(|s| lock.package[**i].source.as_deref() == Some(s));
        let found: Vec<usize> = by_name.get(name)?.iter().filter(fits).copied().collect();
        (!found.is_empty()).then_some(found)
    };
    let mut edges: Vec<Vec<usize>> = Vec::new();
    let (mut built, mut tested) = (Vec::new(), Vec::new());
    for (i, p) in lock.package.iter().enumerate() {
        let mut to = Vec::new();
        // Its own crates are what is built; each has exactly one manifest.
        let depends = match p.source {
            Some(_) => None,
            None if by_name[p.name.as_str()].len() > 1 => return None,
            None => Some(own.get(&p.name)?),
        };
        for d in &p.dependencies {
            let targets = named(d)?;
            let name = same(&lock.package[targets[0]].name);
            match depends {
                Some(own) if !own.built.contains(&name) => {
                    if !own.tested.contains(&name) {
                        return None;
                    }
                    tested.extend(targets);
                }
                _ => to.extend(targets),
            }
        }
        if depends.is_some() {
            built.push(i);
        }
        edges.push(to);
    }
    let reach = |mut wait: Vec<usize>| {
        let mut seen = BTreeSet::new();
        while let Some(i) = wait.pop() {
            if seen.insert(i) {
                wait.extend(&edges[i]);
            }
        }
        seen
    };
    let (built, tested) = (reach(built), reach(tested));
    // Also not one that nothing leads to: such a file is not of Cargo's making.
    Some(tested.difference(&built).map(|&i| &lock.package[i]).map(|p| (p.name.clone(), p.version.clone(), p.source.clone())).collect())
}

#[cfg(test)]
#[path = "testparts_tests.rs"]
mod tests;
