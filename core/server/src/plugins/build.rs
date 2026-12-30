//! Which plugins a build uses. Today that is one: the enabled `language`
//! plugin whose id is that of a built-in language (`c`, `rust`) gives the root
//! image of its builds, in place of the image of the server's settings.
//! KOVAL starts the machine, the plugin's `entry` builds, and what its `language`
//! part says holds in place of the server's own description. Of a plugin `rust`
//! only the image is used, and KOVAL's own script builds. Nothing here uses a
//! compiler pass, a scanner or a notifier.
//!
//! **Choosing is not using.** [`choose`] looks, for a plan and for a job alike.
//! Only [`Image::start`] writes down that a job uses the plugin, after the same
//! checks, and without it [`Image::copy`] gives nothing.

use super::run::{self, Ready};
use super::store::Store;
use super::tables::{self, Row};
use super::{locked, Refused, State};
use crate::backend::BuildBackend;
use koval_plugin_format::manifest::{Language, PluginKind, Role};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The code of a build that a plugin or the policy of plugins stops.
pub const CODE: &str = "KV-B0013";

/// The version of the hardware profile (docs/hardware-profile.md): one without
/// `khp_version`.
const PROFILE_VERSION: &str = "0";

/// What the VM of a language build puts on its disks.
const GIVEN: [&str; 3] = ["source.read", "hardware.read", "output.write"];

/// Why there is no build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// For whoever builds; names no path of the server.
    Say(String),
    /// For the server's own messages.
    Failed(String),
}

fn say(what: impl std::fmt::Display) -> Stop {
    Stop::Say(format!("{CODE}: {what}"))
}

impl From<Refused> for Stop {
    fn from(e: Refused) -> Stop {
        match e {
            Refused::Failed(why) => Stop::Failed(why),
            e => say(e.said().en),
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
        match s {
            Stop::Say(m) | Stop::Failed(m) => m,
        }
    }
}

/// The root image of a language plugin.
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

    /// Writes down that `job` uses the plugin, if it still may.
    pub fn start(&mut self, conn: &Arc<Mutex<Connection>>, job: &str) -> Result<(), Stop> {
        let ready = Ready::start(conn, &self.digest, job)?;
        self.used = Some((Arc::new(ready), conn.clone()));
        Ok(())
    }

    /// The image as the new file `to`, compared with the manifest on the way.
    pub fn copy(&self, to: &Path) -> Result<(), String> {
        let (ready, conn) = self.used.as_ref().ok_or("internal error: no job was written down for the plugin")?;
        ready.copy(conn, &self.store, self.index, to, crate::clock::unix_now()).map_err(|e| Stop::from(e).into())
    }
}

/// No scanner runs in builds yet, so a build that needs one fails, instead of
/// passing unread.
pub fn check_policy(conn: &Mutex<Connection>) -> Result<(), Stop> {
    let policy = tables::policy(&locked(conn))?;
    if !policy.scanners.is_empty() {
        return Err(say(format!("the policy of this server requires the scanners {}, and this version of KOVAL cannot run scanners yet", policy.scanners.join(", "))));
    }
    if policy.every_file_scanned {
        return Err(say("the policy of this server requires that a scanner reads every executable file, and this version of KOVAL cannot run scanners yet"));
    }
    Ok(())
}

/// What builds of one language run in.
#[derive(Debug, PartialEq, Eq)]
pub enum Decides {
    Plugin(Row),
    /// Nobody consented to a plugin for it, or what they consented to is
    /// removed: the image of the server's settings.
    OwnImage,
    /// This version was in use once and is off or blocked now. Going on with
    /// another image would hide that.
    Stopped(Row),
}

/// Asked by builds, and by the text of a removal: `without` is then the digest
/// that will be gone. A version that an update replaced stops nothing, and does
/// not come back by itself.
pub fn decides(conn: &Connection, language: &str, without: Option<&str>) -> Result<Decides, rusqlite::Error> {
    let kind = tables::kind_word(PluginKind::Language);
    let mut rows: Vec<Row> = tables::list(conn)?.into_iter().filter(|r| r.id == language && r.kind == kind && Some(r.digest.as_str()) != without).collect();
    if let Some(at) = rows.iter().position(|r| r.state == State::Enabled) {
        return Ok(Decides::Plugin(rows.swap_remove(at)));
    }
    let replaced = |r: &Row| r.state == State::Disabled && r.why.as_deref() == Some(tables::why::REPLACED);
    let stops = |r: &Row| r.consents > 0 && matches!(r.state, State::Disabled | State::Blocked) && !replaced(r);
    Ok(rows.into_iter().find(stops).map_or(Decides::OwnImage, Decides::Stopped))
}

/// The plugin that gives the root image for `backend`; `None`: the image of the
/// server's settings is used.
pub fn choose(conn: &Mutex<Connection>, store: Option<&Arc<Store>>, backend: &dyn BuildBackend, mem_mib: u32) -> Result<Option<Image>, Stop> {
    let conn = locked(conn);
    let row = match decides(&conn, backend.id(), None)? {
        Decides::OwnImage => return Ok(None),
        Decides::Plugin(row) => row,
        Decides::Stopped(r) => {
            return Err(say(format!(
                "the plugin {} {} that builds this language is {} on this server. An administrator can authorize a version of it, or remove this one; when none is left that somebody switched off or blocked, the server's own image is used",
                r.id,
                r.version,
                if r.state == State::Blocked { "blocked" } else { "switched off" },
            )))
        }
    };
    let m = run::allowed(&conn, &row.digest)?;
    let name = format!("the plugin {} {}", m.id, m.version);
    if let Some(p) = GIVEN.iter().find(|p| !m.permission(p)) {
        return Err(say(format!("{name} cannot build: it does not ask for {p}, which the machine of a build always gives")));
    }
    let ours = backend.language();
    if !m.language.as_ref().is_some_and(|l| l.fetch == ours.fetch && l.flags == ours.flags) {
        return Err(say(format!("{name} cannot build: it wants its flags or its dependencies in another way than this version of KOVAL gives them")));
    }
    let wants = m.resources.as_ref().map_or(0, |r| r.min_memory_mib);
    if wants > u64::from(mem_mib) {
        return Err(say(format!("{name} needs {wants} MiB of memory, and a build gets {mem_mib} MiB on this server (KOVAL_FC_MEM_MIB)")));
    }
    // The program of a Rust plugin is not started yet (docs/plugins.md).
    let entry = m.entry.clone().filter(|_| ours.fetch != "cargo");
    let language = m.language.clone().filter(|_| entry.is_some());
    let passes = language.as_ref().is_none_or(|l| l.hooks.iter().flatten().any(|h| h.interface == "llvm-pass"));
    let timeout_secs = m.resources.as_ref().filter(|_| entry.is_some()).map(|r| r.default_timeout_secs);
    let profiles = m.hardware_profile_versions.as_deref().unwrap_or_default();
    if !profiles.iter().any(|v| v == PROFILE_VERSION) {
        return Err(say(format!("{name} cannot build: it reads the hardware profiles of the versions {}, and this version of KOVAL writes version {PROFILE_VERSION}", profiles.join(", "))));
    }
    let (index, file) = m.files.iter().enumerate().find(|(_, f)| f.role == Role::Rootfs).ok_or_else(|| Stop::Failed(format!("{name} has no root image")))?;
    let store = store.ok_or_else(|| Stop::Failed(format!("{name} is enabled and the plugin store was not handed to the build")))?;
    Ok(Some(Image { digest: row.digest.clone(), id: m.id.clone(), version: m.version.clone(), bytes: file.bytes, entry, language, timeout_secs, passes, index, store: store.clone(), used: None }))
}
