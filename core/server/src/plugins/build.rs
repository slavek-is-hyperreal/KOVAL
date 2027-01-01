//! Which plugins a build uses: an enabled `language` plugin, a `scanner`, and
//! the compiler pass [`OWN_PASS`].
//! A language whose id is that of a built-in language (`c`, `rust`) builds in place of
//! the server's own image and script; any other id is a language more.
//! KOVAL starts the machine, the plugin's `entry` builds, and what its `language`
//! part says holds in place of the server's own description. Nothing here uses
//! another compiler pass or a notifier.
//!
//! SWARog comes from the enabled plugin when it is made for the language and
//! its LLVM ([`passing`]), else from the root image as before.
//!
//! The scanner reads the finished files in a machine of its own ([`super::scan`]):
//! the one that the policy requires, else the plugin [`OWN_SCANNER`], else the
//! server's own scan.
//!
//! **Choosing is not using.** [`offers`] and [`scanning`] look, for a plan and
//! for a job alike.
//! Only [`Image::start`] writes down that a job uses the plugin, after the same
//! checks, and without it [`Image::copy`] gives nothing.

use crate::said::{said, Said};
use super::run::{self, Ready};
use super::store::Store;
use super::tables::{self, Row};
use super::{locked, Refused, State};
use crate::backend::{self, BuildBackend};
use crate::swarog::{Compiler, PluginIdentity};
use koval_plugin_format::manifest::{Language, Manifest, PluginKind, Role};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The code of a build that a plugin or the policy of plugins stops.
pub const CODE: &str = "KV-B0013";

/// The version of the hardware profile (docs/hardware-profile.md): one without
/// `khp_version`.
const PROFILE_VERSION: &str = "0";

/// What the VM of a language build puts on its disks.
const GIVEN: [&str; 3] = ["source.read", "hardware.read", "output.write"];
/// What that of a scanner does.
const GIVEN_TO_SCANNER: [&str; 3] = ["artifact.read", "hardware.read", "findings.write"];

/// The id of the scanner that takes the place of the server's own scan without
/// being named in the policy.
pub const OWN_SCANNER: &str = "doctor";
/// The file type that a scanner must read (static libraries of such files too).
const FILE_TYPE: &str = "elf-x86";

/// Why there is no build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// For whoever builds; names no path of the server.
    Say(Said),
    /// For the server's own messages.
    Failed(Said),
}

fn say(what: impl Into<Said>) -> Stop {
    Stop::Say(said!("{code}: {what}", code = CODE, what = what.into()))
}

impl From<Refused> for Stop {
    fn from(e: Refused) -> Stop {
        match e {
            Refused::Failed(why) => Stop::Failed(why.into()),
            e => Stop::Say(said!("{code}: {what}", code = CODE, what = Said::from(e.said()))),
        }
    }
}

impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Stop {
        Refused::from(e).into()
    }
}

impl From<Stop> for String {
    fn from(s: Stop) -> String {
        Said::from(s).into()
    }
}

impl From<Stop> for Said {
    fn from(s: Stop) -> Said {
        match s {
            Stop::Say(m) | Stop::Failed(m) => m,
        }
    }
}

/// The root image of a language or scanner, or the disk of a compiler pass.
#[derive(Clone)]
pub struct Image {
    pub digest: String,
    pub id: String,
    pub version: String,
    pub bytes: u64,
    /// The program that builds; `None`: the server's own script does.
    pub entry: Option<String>,
    /// Its language, when `entry` builds; else that of the server holds.
    pub language: Option<Language>,
    pub timeout_secs: Option<u64>,
    /// Whether its compilers load compiler passes.
    pub passes: bool,
    index: usize,
    store: Arc<Store>,
    /// Once a job is written down as using it.
    used: Option<(Arc<Ready>, Arc<Mutex<Connection>>)>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {} {}", self.id, self.version, self.digest)
    }
}

impl Image {
    /// The file in the store. Only for reading what the image says of itself,
    /// in a sandbox: a VM gets a checked copy.
    pub fn stored(&self) -> PathBuf {
        self.store.file(&self.digest, self.index)
    }

    /// The SHA-384 that this file has by the manifest.
    pub fn sha384(&self, conn: &Mutex<Connection>) -> Result<String, Stop> {
        let papers = tables::papers(&locked(conn), &self.digest)?;
        let manifest = Manifest::parse(&papers.0).map_err(Refused::from)?;
        manifest.files.get(self.index).map(|f| f.sha384.clone()).ok_or_else(|| Refused::NotFound.into())
    }

    /// The file in the store is not that of the manifest.
    pub fn spoiled(&self, conn: &Mutex<Connection>) -> Result<(), Stop> {
        Ok(run::modified(&locked(conn), &self.digest, crate::clock::unix_now())?)
    }

    /// Writes down that `job` uses the plugin, if it still may.
    pub fn start(&mut self, conn: &Arc<Mutex<Connection>>, job: &str) -> Result<(), Stop> {
        let ready = Ready::start(conn, &self.digest, job)?;
        self.used = Some((Arc::new(ready), conn.clone()));
        Ok(())
    }

    /// Takes back what [`Image::start`] wrote down: the result of the job was
    /// made without the plugin. What the job had from elsewhere stays.
    pub fn not_used(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        self.used.as_ref().map_or(Ok(()), |(ready, _)| ready.not_used(conn))
    }

    /// The image as the new file `to`, compared with the manifest on the way.
    pub fn copy(&self, to: &Path) -> Result<(), Said> {
        let (ready, conn) = self.used.as_ref().ok_or("internal error: no job was written down for the plugin")?;
        ready.copy(conn, &self.store, self.index, to, crate::clock::unix_now()).map_err(|e| Stop::from(e).into())
    }
}

/// How the finished files of a build are read.
#[derive(Debug, Clone, Default)]
pub struct Scanning {
    /// The scanner; `None`: the server's own scan.
    pub by: Option<Image>,
    /// The policy names it, so no build goes on without it.
    pub required: bool,
    /// The policy wants every file read that can be run or unpacked.
    pub every_file: bool,
}

/// What the policy asks of every build, as it was when a job was planned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Demands {
    scanners: Vec<String>,
    every_file: bool,
}

pub fn demands(conn: &Connection) -> Result<Demands, Stop> {
    let policy = tables::policy(conn)?;
    Ok(Demands { scanners: policy.scanners, every_file: policy.every_file_scanned })
}

impl Demands {
    /// Asked at the commit of a job: a policy that was approved while it was
    /// built holds for it too. One that asks for less changes nothing. (Which
    /// plugin builds is another matter: a job that began goes on with its own.)
    pub fn still_enough(&self, conn: &Connection) -> Result<(), Stop> {
        let now = demands(conn)?;
        if now.scanners.iter().any(|s| !self.scanners.contains(s)) || (now.every_file && !self.every_file) {
            return Err(say("the policy of this server was made stricter while this was built, and the result was not kept: build again"));
        }
        Ok(())
    }
}

impl Scanning {
    /// Text for the cache key, empty as long as there is neither a scanner nor a
    /// policy: a result says who read it, and how strictly.
    pub fn cache_string(&self) -> String {
        let mut c = self.by.as_ref().map_or(String::new(), |p| format!(";scanner=plugin:{}={}", p.id, p.digest));
        for (on, what) in [(self.required, ";scanner_required"), (self.every_file, ";every_file_scanned")] {
            if on {
                c.push_str(what);
            }
        }
        c
    }

    /// The scanner in words, for messages.
    pub fn name(&self) -> Option<Said> {
        self.by.as_ref().map(|p| said!("the scanner {id} {version}", id = p.id, version = p.version))
    }
}

/// What reads the finished files, by the policy and the enabled plugins.
/// `scans`: this build is scanned; `Err` with the reason when the project itself
/// switched that off, `Ok(false)` when there is nothing to scan for its target.
pub fn scanning(conn: &Mutex<Connection>, store: Option<&Arc<Store>>, mem_mib: u32, scans: Result<bool, Said>) -> Result<Scanning, Stop> {
    let conn = locked(conn);
    let policy = tables::policy(&conn)?;
    let named = match policy.scanners.as_slice() {
        [] => None,
        [one] => Some(one.as_str()),
        more => return Err(say(said!("the policy of this server requires the scanners {more}, and this version of KOVAL runs one scanner for each build", more = more.join(", ")))),
    };
    let mut scanning = Scanning { by: None, required: named.is_some(), every_file: policy.every_file_scanned };
    let id = named.unwrap_or(OWN_SCANNER);
    match (scans, named) {
        (Ok(true), _) => {}
        (Err(why), Some(id)) => return Err(say(said!("the policy of this server requires the scanner {id}, and this project is built without a scan: {why}", id, why))),
        _ => return Ok(scanning),
    }
    let row = match decides(&conn, PluginKind::Scanner, id, None)? {
        Decides::OwnImage if named.is_some() => return Err(say(said!("the policy of this server requires the scanner {id}, and no such plugin is authorized", id))),
        Decides::OwnImage => return Ok(scanning),
        Decides::Stopped(r) => {
            let state = stopped_how(&r.state);
            return Err(say(said!("the scanner {id} {version} that reads the finished programs is {state} on this server. An administrator can authorize a version of it, or remove this one", id = r.id, version = r.version, state)));
        }
        Decides::Plugin(row) => row,
    };
    let (m, name) = usable(&conn, &row, said!("scan"), &GIVEN_TO_SCANNER, mem_mib)?;
    if !m.scanner.as_ref().is_some_and(|s| s.file_types.iter().any(|t| t == FILE_TYPE)) {
        return Err(say(said!("{name} cannot scan: it does not read files of the type {file_type}", name, file_type = FILE_TYPE)));
    }
    scanning.by = Some(root_image(store, &row, &m, name)?);
    Ok(scanning)
}

/// The id of the compiler pass that builds can use.
pub const OWN_PASS: &str = "swarog";
/// Who its passes are, by LLVM ([`PassOf`]).
const PASSES_FILE: &str = "data/passes.json";
const PASSES_MAX: u64 = 1 << 20;

/// One entry of [`PASSES_FILE`].
#[derive(serde::Deserialize)]
struct PassOf {
    pass: PluginIdentity,
    compiler: Compiler,
}

/// Where the SWARog of a build comes from.
#[derive(Debug, Clone)]
pub enum Passing {
    /// From the root image, if it holds one: there is no plugin for this.
    Image,
    Plugin(Box<Pass>),
    /// Nobody gives one, and why: a plugin that is off, blocked or does not
    /// fit does not give way to the image in silence.
    Stopped(Said),
}

#[derive(Debug, Clone)]
pub struct Pass {
    pub disk: Image,
    pub folder: String,
    pub identity: PluginIdentity,
    /// The compiler that it was made for.
    pub compiler: Compiler,
}

/// What the plugin [`OWN_PASS`] gives builds of the language `id`. Whatever is
/// wrong with the plugin ends no build here: SWARog cannot be applied then, for
/// that reason, and what needs none goes on. Whether it was made for the very
/// compiler of the image is asked by the caller.
pub fn passing(conn: &Mutex<Connection>, store: Option<&Arc<Store>>, id: &str, language: &Language) -> Result<Passing, Stop> {
    let conn = locked(conn);
    let (row, stopped) = match decides(&conn, PluginKind::CompilerPass, OWN_PASS, None)? {
        Decides::OwnImage => return Ok(Passing::Image),
        Decides::Plugin(row) => (row, false),
        Decides::Stopped(row) => (row, true),
    };
    // Not for this language, or for one that loads no passes.
    let wanted: Vec<&str> = language.hooks.iter().flatten().filter(|h| h.interface == "llvm-pass").map(|h| h.llvm.as_str()).collect();
    if wanted.is_empty() || super::acts::readable(&conn, &row.digest)?.is_some_and(|m| !m.permission(&format!("change.build:{id}"))) {
        return Ok(Passing::Image);
    }
    let name = said!("the plugin {id} {version}", id = row.id, version = row.version);
    if stopped {
        let state = stopped_how(&row.state);
        return Ok(Passing::Stopped(said!("{name} is {state} on this server; an administrator can authorize a version of it, or remove this one", name, state)));
    }
    match fitting(&conn, store, &row, &wanted) {
        Ok(pass) => Ok(Passing::Plugin(Box::new(pass))),
        Err(Unfit::Why(why)) => Ok(Passing::Stopped(said!("{name} {why}", name, why))),
        Err(Unfit::Stop(e)) => Err(e),
    }
}

/// Why an enabled pass is not used.
enum Unfit {
    /// Goes on after the name of the plugin.
    Why(Said),
    /// The server's own fault.
    Stop(Stop),
}

impl From<Refused> for Unfit {
    fn from(e: Refused) -> Unfit {
        match e {
            Refused::Failed(_) => Unfit::Stop(e.into()),
            e => Unfit::Why(said!("cannot be used: {said}", said = Said::from(e.said()).map(|s| s.trim_end_matches('.').to_string()))),
        }
    }
}

fn fitting(conn: &Connection, store: Option<&Arc<Store>>, row: &Row, wanted: &[&str]) -> Result<Pass, Unfit> {
    let m = run::allowed(conn, &row.digest)?;
    let no = |why: Said| Err(Unfit::Why(why));
    if !m.permission("hardware.read") || !m.hardware_profile_versions.iter().flatten().any(|v| v == PROFILE_VERSION) {
        return no(said!("does not read hardware profiles of version {profile_version}", profile_version = PROFILE_VERSION));
    }
    let Some(llvm) = m.provides.iter().flatten().map(|h| h.llvm.as_str()).find(|l| wanted.contains(l)) else {
        return no(said!("has no pass for LLVM {wanted}, which this language uses", wanted = wanted.join(", ")));
    };
    let drives: Vec<(usize, u64)> = m.files.iter().enumerate().filter(|(_, f)| f.role == Role::Drive).map(|(i, f)| (i, f.bytes)).collect();
    let [(index, bytes)] = drives[..] else {
        return no(said!("has {count} disks, and this version of KOVAL gives a build one", count = drives.len()));
    };
    if let Err(why) = crate::sandbox::check_pass(bytes) {
        return no(said!("cannot be used: {why}", why));
    }
    let store = store.ok_or_else(|| Unfit::Stop(Stop::Failed(said!("the plugin {what} is enabled and the plugin store was not handed to the build", what = m.id))))?;
    let Some(papers) = m.files.iter().position(|f| f.path == PASSES_FILE && f.bytes <= PASSES_MAX) else {
        return no(said!("has no {passes_file}", passes_file = PASSES_FILE));
    };
    let text = run::read(conn, store, &row.digest, &m.files[papers], papers)?;
    let of: Result<BTreeMap<String, PassOf>, _> = serde_json::from_slice(&text);
    let Some(of) = of.ok().and_then(|mut all| all.remove(llvm)) else {
        return no(said!("says nothing of its pass for LLVM {llvm} in {passes_file}", llvm, passes_file = PASSES_FILE));
    };
    if let Err(what) = of.pass.check() {
        return no(said!("has no plain {what} in {passes_file}", what, passes_file = PASSES_FILE));
    }
    let disk = Image { digest: row.digest.clone(), id: m.id.clone(), version: m.version.clone(), bytes, entry: None, language: None, timeout_secs: None, passes: false, index, store: store.clone(), used: None };
    Ok(Pass { disk, folder: format!("llvm-{llvm}"), identity: of.pass, compiler: of.compiler })
}

impl Passing {
    /// The same for the image with this compiler (`None`: it does not say).
    pub fn for_compiler(self, has: Option<Compiler>) -> Passing {
        let Passing::Plugin(p) = &self else { return self };
        if has.as_ref() == Some(&p.compiler) {
            return self;
        }
        let has = has.map_or(said!("one that it does not name"), |c| c.to_string().into());
        Passing::Stopped(said!("the plugin {id} {version} was made for {compiler}, and the build image has {has}", id = p.disk.id, version = p.disk.version, compiler = p.compiler, has))
    }

    pub fn origin(&self) -> crate::swarog::PassOrigin {
        use crate::swarog::PassOrigin;
        match self {
            Passing::Image => PassOrigin::Image,
            Passing::Plugin(p) => PassOrigin::Plugin((&p.disk).into()),
            Passing::Stopped(why) => PassOrigin::Stopped(why.clone()),
        }
    }
}

/// What builds of one language run in, or what scans them.
#[derive(Debug, PartialEq, Eq)]
pub enum Decides {
    Plugin(Row),
    /// Nobody consented to a plugin for it, or what they consented to is
    /// removed: the image of the server's settings, or its own scan.
    OwnImage,
    /// This version was in use once and is off or blocked now. Going on with
    /// another image would hide that.
    Stopped(Row),
}

/// Asked by builds, and by the text of a removal: `without` is then the digest
/// that will be gone. A version that an update replaced stops nothing, and does
/// not come back by itself.
pub fn decides(conn: &Connection, kind: PluginKind, id: &str, without: Option<&str>) -> Result<Decides, rusqlite::Error> {
    let kind = tables::kind_word(kind);
    let mut rows: Vec<Row> = tables::list(conn)?.into_iter().filter(|r| r.id == id && r.kind == kind && Some(r.digest.as_str()) != without).collect();
    if let Some(at) = rows.iter().position(|r| r.state == State::Enabled) {
        return Ok(Decides::Plugin(rows.swap_remove(at)));
    }
    let replaced = |r: &Row| r.state == State::Disabled && r.why.as_deref() == Some(tables::why::REPLACED);
    let stops = |r: &Row| r.consents > 0 && matches!(r.state, State::Disabled | State::Blocked) && !replaced(r);
    Ok(rows.into_iter().find(stops).map_or(Decides::OwnImage, Decides::Stopped))
}

/// A language that a project may be written in.
pub struct Offer {
    /// The id of the plugin, or of the built-in language.
    pub id: String,
    /// What the server does around its builds.
    pub backend: &'static dyn BuildBackend,
    /// As the manifest describes it, or the server itself.
    pub language: Language,
    /// What builds it; `None`: the server's own script in its own image. An
    /// error stops only the projects of this language.
    pub plugin: Result<Option<Image>, Stop>,
}

fn own(backend: &'static dyn BuildBackend) -> Offer {
    Offer { id: backend.id().to_string(), backend, language: backend.language().clone(), plugin: Ok(None) }
}

/// The built-in languages, without any plugin.
pub fn own_offers() -> Vec<Offer> {
    backend::all().map(own).into()
}

/// The languages in the order in which they are asked about a project: those
/// that the policy names, the built-in ones, then the others by their ids. So
/// a new plugin takes no project from another language before somebody says so.
pub fn offers(conn: &Mutex<Connection>, store: Option<&Arc<Store>>, mem_mib: u32) -> Result<Vec<Offer>, Stop> {
    let conn = locked(conn);
    let kind = tables::kind_word(PluginKind::Language);
    let named = tables::policy(&conn)?.languages.into_iter();
    let built_in = backend::all().into_iter().map(|b| b.id().to_string());
    let others = tables::list(&conn)?.into_iter().filter(|r| r.kind == kind).map(|r| r.id);
    let mut seen = BTreeSet::new();
    let ids: Vec<String> = named.chain(built_in).chain(others).filter(|id| seen.insert(id.clone())).collect();
    let mut out = Vec::new();
    for id in ids {
        out.extend(offer(&conn, store, id, mem_mib)?);
    }
    Ok(out)
}

/// `None`: no plugin with this id was ever consented to, and none is built in.
fn offer(conn: &Connection, store: Option<&Arc<Store>>, id: String, mem_mib: u32) -> Result<Option<Offer>, Stop> {
    let built_in = backend::by_id(&id);
    let (row, stopped) = match decides(conn, PluginKind::Language, &id, None)? {
        Decides::OwnImage => return Ok(built_in.map(own)),
        Decides::Plugin(row) => (row, false),
        Decides::Stopped(row) => (row, true),
    };
    let described = super::acts::readable(conn, &row.digest)?.and_then(|m| m.language.clone());
    let (backend, described) = match (built_in, described) {
        // Until its plugin was checked, the server's own word holds.
        (Some(b), _) => (b, b.language().clone()),
        // Ways that no built-in language has are refused by `image`.
        (None, Some(l)) => (backend::by_ways(&l.flags, &l.fetch).unwrap_or(backend::all()[0]), l),
        // Nobody can say which projects were its own.
        (None, None) => return Ok(None),
    };
    let plugin = match stopped {
        true => Err(is_stopped(&row, built_in.is_some())),
        false => image(conn, store, &row, backend, mem_mib).map(Some),
    };
    let language = match &plugin {
        Ok(Some(Image { language: Some(l), .. })) => l.clone(),
        _ => described,
    };
    Ok(Some(Offer { id, backend, language, plugin }))
}

fn stopped_how(state: &State) -> Said {
    if *state == State::Blocked { said!("blocked") } else { said!("switched off") }
}

fn is_stopped(r: &Row, built_in: bool) -> Stop {
    say(said!("the plugin {id} {version} that builds this language is {state} on this server. An administrator can authorize a version of it, or remove this one{also}", id = r.id, version = r.version, state = stopped_how(&r.state), also = if built_in { said!("; when none is left that somebody switched off or blocked, the server's own image is used") } else { Said::default() }))
}

/// The manifest of an enabled plugin with a program, and its name in messages,
/// when the machine that it gets here is what it needs. `does`: build or scan.
fn usable(conn: &Connection, row: &Row, does: Said, given: &[&str], mem_mib: u32) -> Result<(Manifest, Said), Stop> {
    let m = run::allowed(conn, &row.digest)?;
    let name = said!("the plugin {id} {version}", id = m.id, version = m.version);
    if let Some(p) = given.iter().find(|p| !m.permission(p)) {
        return Err(say(said!("{name} cannot {does}: it does not ask for {p}, which the machine of a {does} always gives", name, does, p)));
    }
    let wants = m.resources.as_ref().map_or(0, |r| r.min_memory_mib);
    if wants > u64::from(mem_mib) {
        return Err(say(said!("{name} needs {wants} MiB of memory, and a {does} gets {mem_mib} MiB on this server (KOVAL_FC_MEM_MIB)", name, wants, does, mem_mib)));
    }
    let profiles = m.hardware_profile_versions.as_deref().unwrap_or_default();
    if !profiles.iter().any(|v| v == PROFILE_VERSION) {
        return Err(say(said!("{name} cannot {does}: it reads the hardware profiles of the versions {profiles}, and this version of KOVAL writes version {profile_version}", name, does, profiles = profiles.join(", "), profile_version = PROFILE_VERSION)));
    }
    Ok((m, name))
}

fn root_image(store: Option<&Arc<Store>>, row: &Row, m: &Manifest, name: Said) -> Result<Image, Stop> {
    let (index, file) = m.files.iter().enumerate().find(|(_, f)| f.role == Role::Rootfs).ok_or_else(|| Stop::Failed(said!("{name} has no root image", name)))?;
    let store = store.ok_or_else(|| Stop::Failed(said!("{name} is enabled and the plugin store was not handed to the build", name)))?;
    // The format refuses a language or scanner without a program.
    let entry = m.entry.clone();
    let language = m.language.clone().filter(|_| entry.is_some());
    let passes = language.as_ref().is_none_or(|l| l.hooks.iter().flatten().any(|h| h.interface == "llvm-pass"));
    let timeout_secs = m.resources.as_ref().filter(|_| entry.is_some()).map(|r| r.default_timeout_secs);
    Ok(Image { digest: row.digest.clone(), id: m.id.clone(), version: m.version.clone(), bytes: file.bytes, entry, language, timeout_secs, passes, index, store: store.clone(), used: None })
}

/// The root image of an enabled language, when this server can build with it.
fn image(conn: &Connection, store: Option<&Arc<Store>>, row: &Row, backend: &dyn BuildBackend, mem_mib: u32) -> Result<Image, Stop> {
    let (m, name) = usable(conn, row, said!("build"), &GIVEN, mem_mib)?;
    let ours = backend.language();
    if !m.language.as_ref().is_some_and(|l| l.fetch == ours.fetch && l.flags == ours.flags) {
        return Err(say(said!("{name} cannot build: it wants its flags or its dependencies in another way than this version of KOVAL gives them", name)));
    }
    // What the server reads of a Cargo project, and nothing else, reaches the plugin.
    let cargo_only = |l: &Language| l.detect.iter().all(|d| d.refuse.is_some() || d.file == "Cargo.toml") && l.options.iter().flatten().next().is_none();
    if ours.fetch == "cargo" && !m.language.as_ref().is_some_and(cargo_only) {
        return Err(say(said!("{name} cannot build: with dependencies by cargo this version of KOVAL knows projects with a Cargo.toml only, and no options of a plugin", name)));
    }
    root_image(store, row, &m, name)
}
