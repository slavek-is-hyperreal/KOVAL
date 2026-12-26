//! Which plugins a build uses. Today that is one: the enabled `language`
//! plugin whose id is that of a built-in language (`c`, `rust`) gives the root
//! image of its builds, in place of the image of the server's settings.
//! KOVAL's own start script runs in it; the plugin's `entry` is not called, and
//! of the `language` part only `fetch` and `flags` are compared. Nothing here
//! uses a compiler pass, a scanner or a notifier.
//!
//! **Choosing is not using.** [`choose`] looks, for a plan and for a job alike.
//! Only [`Image::start`] writes down that a job uses the plugin, after the same
//! checks, and without it [`Image::copy`] gives nothing.

use super::run::{self, Ready};
use super::store::Store;
use super::{locked, tables, Refused, State};
use crate::backend::BuildBackend;
use koval_plugin_format::manifest::{PluginKind, Role};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The code of a build that a plugin or the policy of plugins stops.
pub const CODE: &str = "KV-B0013";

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

/// The plugin that gives the root image for `backend`; `None`: there is none,
/// and the image of the server's settings is used.
///
/// One that somebody consented to and that is off or blocked now stops the
/// build: going on with another image would hide it.
pub fn choose(conn: &Mutex<Connection>, store: Option<&Arc<Store>>, backend: &dyn BuildBackend, mem_mib: u32) -> Result<Option<Image>, Stop> {
    let conn = locked(conn);
    let language = tables::kind_word(PluginKind::Language);
    let rows: Vec<_> = tables::list(&conn)?.into_iter().filter(|r| r.id == backend.id() && r.kind == language).collect();
    let Some(row) = rows.iter().find(|r| r.state == State::Enabled) else {
        let off = rows.iter().find(|r| r.consents > 0 && matches!(r.state, State::Disabled | State::Blocked));
        return match off {
            None => Ok(None),
            Some(r) => Err(say(format!(
                "the plugin {} {} that builds this language is {} on this server. An administrator can authorize a version of it, or remove it; without it the server's own image is used",
                r.id,
                r.version,
                if r.state == State::Blocked { "blocked" } else { "switched off" },
            ))),
        };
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
    let (index, file) = m.files.iter().enumerate().find(|(_, f)| f.role == Role::Rootfs).ok_or_else(|| Stop::Failed(format!("{name} has no root image")))?;
    let store = store.ok_or_else(|| Stop::Failed(format!("{name} is enabled and the plugin store was not handed to the build")))?;
    Ok(Some(Image { digest: row.digest.clone(), id: m.id.clone(), version: m.version.clone(), bytes: file.bytes, index, store: store.clone(), used: None }))
}
