//! Blocks: tools that a build image does not have (`meson`, `ninja`, `nasm`),
//! each a squashfs file of this server's administrator. A build that needs one
//! gets it as one more read-only disk; `guest-init.sh` lays its `usr` over the
//! image's (docs/koval-toml.md, "Tools that the build image does not have").
//!
//! - `KOVAL_FC_BLOCKS` says which blocks this server has ([`parse_installed`]).
//! - `[image] blocks` of `koval.toml` or a recipe, `blocks` of a request and
//!   the build system say which of them a build gets ([`wanted`]).
//! - `block.json` in the file says what the block is and on which packages of the
//!   image it leans ([`Block::fits`]): both come from the same state of Debian.
//! - The digest of the file is in the toolchain line, and so in the cache key and
//!   in the signed statement ([`Block::identity`]). What the VM gets is a copy
//!   that was compared with it ([`Block::copy`]).

use crate::said::{said, Said};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The block of every project that builds with Meson.
pub const MESON: &str = "meson";
/// So many `koval-jail` takes.
pub const MAX: usize = 8;
const NAME_MAX: usize = 32;
/// What a block says of itself, and where a Debian image lists its packages.
const MANIFEST: &str = "block.json";
const PACKAGES: &str = "etc/koval/packages.txt";

/// `[a-z][a-z0-9-]*`: a name that is a word everywhere it is written.
fn name_ok(name: &str) -> bool {
    name.len() <= NAME_MAX && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The blocks of this server: name and file.
pub type Installed = BTreeMap<String, PathBuf>;

/// `KOVAL_FC_BLOCKS`: `name=/path`, several with commas between them.
pub fn parse_installed(value: &str) -> Result<Installed, String> {
    let mut all = Installed::new();
    for entry in value.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (name, path) = entry.split_once('=').ok_or_else(|| format!("KOVAL_FC_BLOCKS: {entry:?} is not name=/path"))?;
        if !name_ok(name) || !path.starts_with('/') {
            return Err(format!("KOVAL_FC_BLOCKS: {entry:?} is not name=/path (a name has a-z, 0-9 and -)"));
        }
        if all.insert(name.to_string(), path.into()).is_some() {
            return Err(format!("KOVAL_FC_BLOCKS names the block {name} twice"));
        }
    }
    Ok(all)
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    image: Image,
}

/// The table `[image]`.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Image {
    #[serde(default)]
    blocks: Vec<String>,
}

/// `[image] blocks` of `koval.toml` or a recipe.
pub fn of_file(raw: &str) -> Result<Vec<String>, Said> {
    let file: File = toml::from_str(raw).map_err(|e| said!("koval.toml [image]: {why}", why = e.message()))?;
    validate(&file.image.blocks).map_err(|e| said!("koval.toml [image]: {why}", why = e))?;
    Ok(file.image.blocks)
}

/// The form of a list of blocks, before anybody knows which ones there are.
pub fn validate(names: &[String]) -> Result<(), Said> {
    if names.len() > MAX {
        return Err(said!("too many blocks: {count} (at most {max})", count = names.len(), max = MAX));
    }
    match names.iter().find(|n| !name_ok(n)) {
        None => Ok(()),
        Some(bad) => Err(said!("{name} is not the name of a block (a-z, 0-9 and -, at most {max} characters)", name = format!("{:?}", bad.chars().take(40).collect::<String>()), max = NAME_MAX)),
    }
}

/// The blocks of one build by name, with who asked first: the build system, the
/// file, the request. In the order of their names, so that the same blocks are
/// the same build.
pub fn wanted(build_system: Option<&str>, file: (&str, &[String]), request: &[String]) -> BTreeMap<String, String> {
    let of_system = build_system.map(|found| (MESON.to_string(), found.to_string()));
    let of_file = file.1.iter().map(|n| (n.clone(), format!("{} [image] blocks", file.0)));
    let of_request = request.iter().map(|n| (n.clone(), "build request (blocks)".to_string()));
    let mut all = BTreeMap::new();
    for (name, source) in of_system.into_iter().chain(of_file).chain(of_request) {
        all.entry(name).or_insert(source);
    }
    all
}

/// One block of one build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub name: String,
    pub file: PathBuf,
    /// Of the file when the build was planned.
    pub sha256: String,
    pub bytes: u64,
    /// Who asked for it.
    pub source: String,
}

/// `block.json`, as far as the server reads it.
#[derive(Deserialize)]
struct Manifest {
    format: u32,
    name: String,
    /// Packages of the image and the versions that the block was made for.
    needs: BTreeMap<String, String>,
}

/// The blocks named in `wanted`, each there, readable and made for this image.
pub fn choose(wanted: BTreeMap<String, String>, installed: &Installed, image: crate::sandbox::Image) -> Result<Vec<Block>, Said> {
    if wanted.len() > MAX {
        return Err(said!("too many blocks: {count} (at most {max})", count = wanted.len(), max = MAX));
    }
    let mut all = Vec::new();
    for (name, source) in wanted {
        let Some(file) = installed.get(&name) else {
            return Err(match installed.is_empty() {
                true => said!("{source}: this server has no block {name}, and no other; its administrator can install blocks (docs/install.md)", source, name),
                false => said!("{source}: this server has no block {name} (it has {installed})", source, name, installed = installed.keys().cloned().collect::<Vec<_>>().join(", ")),
            });
        };
        let bytes = std::fs::metadata(file).map_err(|e| said!("the block {name} cannot be read: {why}", name, why = e.kind()))?.len();
        crate::sandbox::check_disk(said!("the block {name}", name), bytes)?;
        let sha256 = crate::sandbox::cached_sha256(file)?;
        let block = Block { name, file: file.clone(), sha256, bytes, source };
        block.fits(image)?;
        all.push(block);
    }
    Ok(all)
}

impl Block {
    /// Whether it was made for this image. A program of Debian needs the
    /// libraries of its own state of Debian, and a folder of Python files the
    /// Python of it: another version may work, and may fail in ways that nobody
    /// would look for here.
    fn fits(&self, image: crate::sandbox::Image) -> Result<(), Said> {
        let name = &self.name;
        let said = crate::swarog::image_file(self.file.as_path().into(), MANIFEST)?;
        let m: Manifest = said
            .and_then(|text| serde_json::from_slice(&text).ok())
            .filter(|m: &Manifest| m.format == 1 && m.name == *name)
            .ok_or_else(|| said!("the file of the block {name} is no block of that name (its {manifest})", name, manifest = MANIFEST))?;
        let list = crate::swarog::image_file(image, PACKAGES)?.ok_or_else(|| said!("the build image does not say which packages it has, so the block {name} cannot be used with it", name))?;
        let list = String::from_utf8_lossy(&list);
        // `libc6:amd64\t2.41-12`; a name can stand there for several machines.
        let has = |package: &str| list.lines().filter_map(|l| l.split_once('\t')).filter(|(n, _)| n.split(':').next() == Some(package)).map(|(_, v)| v.trim()).collect::<Vec<_>>();
        for (package, version) in &m.needs {
            let found = has(package);
            if !found.contains(&version.as_str()) {
                let found = if found.is_empty() { said!("none") } else { Said::stored(&found.join(", ")) };
                return Err(said!("the block {name} was made for a build image with {package} {version}, and this one has {found}; the administrator of this server has to make the block again for it", name, package, version, found));
            }
        }
        Ok(())
    }

    /// Its part of the toolchain line, which is in the cache key; the statement
    /// takes the digests out of it.
    pub fn identity(&self) -> String {
        format!(" block:{}={}", self.name, self.sha256)
    }

    /// The file as the new file `to`, if it is still the one that was planned.
    pub fn copy(&self, to: &Path) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        use std::os::unix::fs::OpenOptionsExt;
        let name = &self.name;
        let failed = |e: std::io::Error| format!("copy the block {name}: {e}");
        let mut from = std::fs::File::open(&self.file).map_err(failed)?;
        let mut copy = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to).map_err(failed)?;
        let (mut hash, mut piece) = (Sha256::new(), vec![0u8; 1 << 20]);
        loop {
            let n = from.read(&mut piece).map_err(failed)?;
            if n == 0 {
                break;
            }
            hash.update(&piece[..n]);
            copy.write_all(&piece[..n]).map_err(failed)?;
        }
        if format!("{:x}", hash.finalize()) != self.sha256 {
            std::fs::remove_file(to).ok();
            return Err(format!("the file of the block {name} was changed while this was built; build again"));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;
