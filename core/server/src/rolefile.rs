//! The role file on the disk: reading it at start, `server admin roles check`,
//! and putting a changed one in force without a restart.
//!
//! The file belongs to root and is never written by the server. A running
//! server reads it again when it gets SIGHUP, which only root and the server's
//! own user can send; the signal carries nothing, so what counts is always the
//! file of root. There is no route for it and no port.

use crate::logbook::Logbook;
use koval_log::event::{Digest, Event};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use koval_lang::{text, Lang, Text};
use rusqlite::Connection;

use crate::oidc::OidcVerifier;
use crate::rolemap::{self, compare, Checks, PluginActions, RoleMap};

/// The setting that names the file.
pub const SETTING: &str = "KOVAL_ROLE_MAP";
/// Whose the file must be.
pub const ROOT: u32 = 0;

/// How the running server is told. Only the server itself, not the git and
/// cargo it has started: they would end.
pub const SIGNAL: &str = "systemctl reload koval.service";

/// English and Polish, as the server writes at start.
pub fn both(text: &Text) -> String {
    let english = Lang::ENGLISH;
    format!("koval-server: {}\nkoval-server: {}", text.show(english), text.show(Lang::find("pl").unwrap_or(english)))
}

/// The path in the settings. Blank is not set, as with every other setting.
pub fn configured(get: &dyn Fn(&str) -> Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(path) = get(SETTING).map(|s| PathBuf::from(s.trim())).filter(|p| !p.as_os_str().is_empty()) else { return Ok(None) };
    if !path.is_absolute() {
        return Err(both(&text!("{setting} must be a path from the root folder: {path}", setting = SETTING, path = path.display())));
    }
    Ok(Some(path))
}

/// The answer to the signal when there is nothing to read again.
pub fn not_set() -> Text {
    text!("told to read the role file again, but this server was started without one: set {setting} and restart it", setting = SETTING)
}

fn failed(path: &Path, why: Text) -> Text {
    text!("the role file {path} cannot be used: {why}", path = path.display(), why = why)
}

/// Whoever can write the file gives rights at KOVAL: only its owner may.
fn only_its_owners(meta: &std::fs::Metadata, owner: u32) -> Result<(), Text> {
    use std::os::unix::fs::MetadataExt as _;
    if meta.uid() != owner {
        return Err(text!("it belongs to user {uid} and must belong to root", uid = meta.uid()));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(text!("others than root can write it (mode {mode}); 0640 is good", mode = format!("{:04o}", meta.mode() & 0o7777)));
    }
    Ok(())
}

/// The bytes of an ordinary file of at most [`rolemap::MAX_FILE`], and what is
/// wrong with its owner. Looked at is the file that was opened, not its name.
fn open(path: &Path, owner: u32) -> Result<(Vec<u8>, Result<(), Text>), Text> {
    use std::os::unix::fs::OpenOptionsExt as _;
    // Without O_NONBLOCK a pipe in its place would hold the server up.
    let file = std::fs::File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|e| koval_lang::io(&e))?;
    let meta = file.metadata().map_err(|e| koval_lang::io(&e))?;
    if !meta.is_file() {
        return Err(text!("it is not an ordinary file"));
    }
    let mut bytes = Vec::new();
    // One byte more than allowed, so that the reader sees that it is too long.
    file.take(rolemap::MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(|e| koval_lang::io(&e))?;
    Ok((bytes, only_its_owners(&meta, owner)))
}

fn understood(bytes: &[u8], env_issuer: Option<&str>) -> Result<RoleMap, Text> {
    let checks = Checks { env_issuer, allow_no_admin: false, plugins: &PluginActions::new() };
    rolemap::read(bytes).and_then(|f| f.check(&checks)).map_err(|refusal| refusal.message())
}

/// The mapping of a file that may be used as it is. Whatever is wrong with it
/// is an error: a default in its place could give more than root wrote.
/// The digest is of the very bytes the mapping was made from, for the event log.
pub fn load(path: &Path, owner: u32, env_issuer: Option<&str>) -> Result<(RoleMap, Digest), Text> {
    let (bytes, owned) = open(path, owner).map_err(|e| failed(path, e))?;
    owned.map_err(|e| failed(path, e))?;
    let map = understood(&bytes, env_issuer).map_err(|e| failed(path, e))?;
    Ok((map, Digest::of(&bytes)))
}

/// Reads the file again and puts it in force: `Ok` with what changed, `Err`
/// with the reason why the mapping of before stays, both for the server's log.
/// It is put in force under the database's lock, under which every request is
/// signed in: a request sees the old mapping or the new one, whole, and keeps
/// the rights it was let in with.
pub fn reload(path: &Path, owner: u32, env_issuer: Option<&str>, oidc: &OidcVerifier, conn: &Mutex<Connection>) -> Result<String, String> {
    reload_logged(path, owner, env_issuer, oidc, conn, &Logbook::default())
}

/// [`reload`], written into the event log. A file that gives more than the one
/// in force is not taken while that cannot be written; one that only takes
/// away is.
pub fn reload_logged(path: &Path, owner: u32, env_issuer: Option<&str>, oidc: &OidcVerifier, conn: &Mutex<Connection>, log: &Logbook) -> Result<String, String> {
    let (new, sha384) = load(path, owner, env_issuer).map_err(|why| {
        log.record(&Default::default(), Event::RolesRefused {});
        both(&text!("the role file was NOT taken, the roles of before stay in force: {why}", why = why))
    })?;
    let old = oidc.map();
    let changes = compare(&old, &new, &PluginActions::new());
    // Another provider, or another number for everybody: nobody of before
    // comes back as themselves, so nobody would be seen to have lost a role.
    let (moved, renumbered) = (old.issuer() != new.issuer(), old.subject_at() != new.subject_at());
    let issuer = new.issuer().to_string();
    let warnings: String = new.warnings().iter().map(|w| "\n".to_string() + &both(w)).collect();
    // Written before the database is held: the line waits for the disk.
    let gives = changes.gives_more();
    let written = log.record(&Default::default(), Event::RolesLoaded { sha384: Some(sha384), gives });
    if gives && !written {
        return Err(both(&text!("the role file was NOT taken: it gives more than the one in force, and the event log cannot be written.")));
    }
    let conn = conn.lock().unwrap_or_else(|e| e.into_inner());
    oidc.set_map(new);
    if moved || renumbered {
        if let Err(e) = crate::auth::end_grants_of_others(&conn, (!renumbered).then_some(issuer.as_str())) {
            tracing::error!("role file: open codes and invitations of the people of before could not be ended: {e}");
        }
    }
    let in_force = oidc.map();
    if let Err(e) = crate::factors::follow_provider(&conn, &issuer, &in_force.subject_at().join("\n")) {
        tracing::error!("role file: root's command `factor code` goes by the provider of before until the next start: {e}");
    }
    if let Err(e) = crate::acts::follow_file(&conn, &issuer, Some(&in_force), renumbered) {
        tracing::error!("role file: who counts as an administrator could not be looked at again: {e}");
    }
    if let Err(e) = crate::guard::exceptions::follow_file(&conn, &in_force) {
        tracing::error!("role file: exceptions of KOVAL Guard could not be compared with it: {e}");
    }
    let polish = Lang::find("pl").unwrap_or(Lang::ENGLISH);
    let unwritten = |lang| if written { String::new() } else { "\n".to_string() + &text!("The event log could not be written: this change stands in no line of it.").show(lang) };
    let of = |lang| text!("the role file was read again and is in force.").show(lang) + &unwritten(lang) + "\n" + changes.show_changes(lang).trim_end();
    Ok(format!("koval-server: {}\nkoval-server: {}{warnings}", of(Lang::ENGLISH), of(polish)))
}

/// What a file is compared with, and what to say about it.
fn mapping_of_before(file: &Path, bytes: &[u8], get: &dyn Fn(&str) -> Option<String>) -> Result<(Option<RoleMap>, Text), String> {
    let issuer = get("KOVAL_OIDC_ISSUER");
    let Some(path) = configured(get)? else {
        return Ok(match issuer.filter(|i| !i.trim().is_empty()) {
            Some(_) => (Some(crate::oidc::built_in(&crate::oidc::config_from_lookup(get)?)), text!("Compared with the server without a role file.")),
            None => (None, text!("Not compared with anything: neither KOVAL_ROLE_MAP nor KOVAL_OIDC_ISSUER is set here. Give this command the settings of the server.")),
        });
    };
    let (before, _) = open(&path, ROOT).map_err(|e| both(&failed(&path, e)))?;
    if before == bytes {
        let (file, path) = (file.display(), path.display());
        return Ok((None, text!("Not compared with anything: {file} is what the server is set to read ({path}). What it changes stands in the server's log once it was read again.", file, path)));
    }
    let map = understood(&before, issuer.as_deref()).map_err(|e| both(&failed(&path, e)))?;
    Ok((Some(map), text!("Compared with {path}.", path = path.display())))
}

/// `server admin roles check FILE`: 0 for a good file. A draft need not be
/// root's yet, which is said; the file the server is set to read must be.
/// Touches nothing.
#[expect(clippy::print_stderr, reason = "the answer of a command")]
pub fn check_command(args: &[String], get: &dyn Fn(&str) -> Option<String>, out: &mut dyn std::io::Write, red: bool) -> i32 {
    let lang = koval_lang::current();
    let [word, file] = args else {
        eprintln!("usage: server admin roles check FILE");
        return 2;
    };
    if word != "check" {
        eprintln!("usage: server admin roles check FILE");
        return 2;
    }
    let file = Path::new(file);
    let result = open(file, ROOT).and_then(|(bytes, owned)| Ok((understood(&bytes, get("KOVAL_OIDC_ISSUER").as_deref())?, bytes, owned)));
    let (new, bytes, owned) = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}", failed(file, e).show(lang));
            return 1;
        }
    };
    let mut report = String::new();
    let in_use = configured(get).ok().flatten().is_some_and(|p| p.canonicalize().ok() == file.canonicalize().ok());
    let code = i32::from(in_use && owned.is_err());
    match mapping_of_before(file, &bytes, get) {
        Ok((old, said)) => {
            report += &(said.show(lang) + "\n");
            let comparison = compare(old.as_ref().unwrap_or(&new), &new, &PluginActions::new());
            if old.is_some() {
                report += &comparison.show_changes(lang);
            }
            report += &comparison.show_entries(lang);
        }
        Err(e) => {
            // The file itself is good; the settings beside it are not.
            eprintln!("{e}");
            return 1;
        }
    }
    if let Err(why) = owned {
        report += &format!("! {}\n", text!("As it lies here the server would refuse it: {why}.", why = why).show(lang));
    }
    let next = if get(SETTING).is_some_and(|s| !s.trim().is_empty()) {
        text!("The file is good. The server reads its role file at its start, or when it is told to:\n  {command}\nThen look into its log: it says what changed, or why it kept the roles of before.", command = SIGNAL)
    } else {
        text!("The file is good. To use it, name it in {setting} in the settings of the server and restart it.", setting = SETTING)
    };
    report += &(next.show(lang) + "\n");
    for line in report.lines() {
        let line = if red && line.starts_with('!') { format!("\x1b[31m{line}\x1b[0m") } else { line.to_string() };
        if writeln!(out, "{line}").is_err() {
            return 1;
        }
    }
    code
}
