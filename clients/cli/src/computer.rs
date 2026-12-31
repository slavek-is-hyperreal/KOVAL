//! `koval computer`: this computer's key as a person's second factor.

use crate::render::Output;
use crate::tty::{self, Terminal};
use clap::{Args, Subcommand};
use koval_client::client::{Added, FactorsView};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::key::{self, LockedKey};
use koval_client::text::one_line;
use koval_client::{text, tr, ApiClient, Config};
use koval_provenance::proof::{Act, FactorKey, Person};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Args, Debug)]
pub struct ComputerArgs {
    #[command(subcommand)]
    pub command: ComputerCommand,
}

#[derive(Subcommand, Debug)]
pub enum ComputerCommand {
    /// Make a key on this computer and add it as your second factor. Needs a one-time code from the server's administrator, and a terminal
    Add {
        /// How this computer is called in your list (default: its host name)
        #[arg(long)]
        name: Option<String>,
        /// The server is reached through an SSH tunnel, so it names another address than the one configured here. Both are shown
        #[arg(long)]
        tunnel: bool,
    },
    /// Remove one of your computers. Needs the open administrator's part (koval unlock)
    Remove {
        /// Its number in `koval computer list`
        id: i64,
    },
    /// Your second factors at this server, and whether this computer is one of them
    List,
}

pub fn run(config: &Config, api: &ApiClient, agent: bool, command: ComputerCommand) -> Result<Output, KovalError> {
    let configured = config.effective_server_url().unwrap_or_default().trim_end_matches('/').to_string();
    let file = key_file(&configured);
    match command {
        ComputerCommand::List => {
            let view = api.factors()?;
            let mine = if file.symlink_metadata().is_ok() { Some(LockedKey::read(&file)?) } else { None };
            Ok(Output::Factors(Box::new(Listed { this_computer: mine.map(|k| (k.id().to_string(), k.server().to_string())), view })))
        }
        ComputerCommand::Remove { id } => {
            // Asked before: afterwards the server does not know the key any more.
            let key = api.factors()?.factors.into_iter().find(|f| f.id == id).and_then(|f| f.key);
            api.remove_factor(id)?;
            let mine = LockedKey::read(&file).is_ok_and(|k| Some(k.id().to_string()) == key);
            let key_deleted = mine && std::fs::remove_file(&file).is_ok();
            if mine {
                // The server has closed its part already.
                let _ = crate::helper::lock(config, None);
            }
            Ok(Output::ComputerRemoved { id, key_deleted })
        }
        ComputerCommand::Add { name, tunnel } => {
            let mut person = Terminal::open(agent)?;
            tty::keep_memory_private()?;
            let view = api.factors()?;
            address_is_meant(&configured, &view.address, tunnel)?;
            if !koval_provenance::proof::identity_is_sound(&view.identity) {
                return Err(KovalError::new(ErrorCode::BadResponse, text!("the server does not say its identity; it is older than this program")));
            }
            if file.symlink_metadata().is_ok() {
                return Err(KovalError::from(key::KeyError::Exists)
                    .with_hint(text!("koval computer list says whether the server knows it. If it does not, delete {file} and add this computer again.", file = file.display())));
            }
            add(api, &mut person, &view, &configured, &file, &name.unwrap_or_else(host_name)).map_err(tty::pass_on_interrupt)
        }
    }
}

/// Beside the configuration, in a folder of its own that is for this user
/// alone; named after the server as it is configured here.
pub fn key_file(configured: &str) -> PathBuf {
    let name: String = configured.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') { c } else { '_' }).collect();
    Config::file_path().with_file_name("keys").join(format!("{name}.key"))
}

fn on_this_computer(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("http://").or_else(|| address.strip_prefix("https://")) else { return false };
    // Nothing but a port may follow: what stands before an @ is no host.
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|h| {
        rest.strip_prefix(h).is_some_and(|p| p.is_empty() || p.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok_and(|n| n.to_string() == p)))
    })
}

/// The address a server names is not simply believed: a proof made for the
/// address of another server is good at that one.
fn address_is_meant(configured: &str, named: &str, tunnel: bool) -> Result<(), KovalError> {
    key::check_server(named)?;
    if configured == named {
        return Ok(());
    }
    let refused = KovalError::new(ErrorCode::UsageGeneric, text!("the server at {configured} says that its address is {named}", configured, named));
    if !on_this_computer(configured) {
        return Err(refused.with_hint(text!("If that is the same server, set it here (koval config set-server) to the address it names, or have its administrator set KOVAL_PUBLIC_URL. Otherwise somebody stands between you and the server.")));
    }
    if tunnel {
        return Ok(());
    }
    Err(refused.with_hint(text!("If {configured} is your own tunnel (ssh -L) to {named}, add --tunnel. Otherwise do not go on.", configured, named)))
}

fn host_name() -> String {
    let mut buf = [0u8; 256];
    #[cfg(unix)]
    // SAFETY: the buffer is ours, one byte longer than what is asked for.
    unsafe {
        libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1);
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
    let name: String = one_line(&String::from_utf8_lossy(&buf[..end])).chars().take(64).collect();
    if name.trim().is_empty() { "computer".into() } else { name.trim().into() }
}

/// Tries at the code; then the person had better ask for a new one.
const TRIES: u32 = 3;

fn add(api: &ApiClient, person: &mut Terminal, view: &FactorsView, configured: &str, file: &Path, name: &str) -> Result<Output, KovalError> {
    let server = &view.server();
    if configured != view.address {
        person.say(&tr!("Through the tunnel {configured} to the server {server}.", configured = one_line(configured), server = &view.address));
    }
    person.say(&tr!("This makes a key on THIS COMPUTER for the server {server}. Choose a password for it, at least {least} characters.", server = &view.address, least = key::MIN_PASSWORD));
    person.say(&tr!("The server's identity is {identity}. Go on only if the administrator's command shows the same.", identity = &view.identity));
    person.say(&tr!("koval never asks for your Google, Microsoft or Keycloak password."));
    let password = person.ask(&tr!("Password of the new key on this computer:"), true)?;
    let again = person.ask(&tr!("The same password again:"), true)?;
    if *password != *again {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the two passwords differ")));
    }
    let new = FactorKey::generate().map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no key could be made: {why}", why = e)))?;
    // Before the server hears of it: a key it knows and nobody has helps nobody.
    key::create(file, &new, server, &password)?;
    drop((password, again));
    let id = new.id().to_string();
    let gone = |e: KovalError| {
        let _ = std::fs::remove_file(file);
        e
    };
    let me = Person { issuer: &view.person.issuer, subject: &view.person.subject };
    let mut tries = 0;
    let mut code = person.ask(&tr!("One-time code from the server's administrator:"), false).map_err(gone)?;
    let mut waits = 0;
    loop {
        let proof = new
            .sign_act(&Act::Enrol { person: me, name }, server, now())
            .map_err(|_| gone(KovalError::new(ErrorCode::UsageGeneric, text!("the name must be one line of at most 64 characters"))))?;
        match api.add_computer(&code, name, new.public_key(), &proof) {
            Ok(Added::Yes) => break,
            Ok(Added::Wait(s)) if waits < 3 => {
                waits += 1;
                person.say(&tr!("The server has just started; trying again in {s} s.", s));
                std::thread::sleep(Duration::from_secs(s.min(60)));
            }
            Ok(Added::WrongCode) if tries + 1 < TRIES => {
                tries += 1;
                person.say(&tr!("This code is not valid for you. A code works once, for 10 minutes, and only for the person it was made for."));
                code = person.ask(&tr!("One-time code from the server's administrator:"), false).map_err(gone)?;
            }
            Ok(Added::WrongCode) => {
                return Err(gone(KovalError::new(ErrorCode::Forbidden, text!("this code is not valid for you; the key was deleted again"))
                    .with_hint(text!("Ask the server's administrator for a new code. If you are sure you typed it right, tell them: somebody else may have used it."))))
            }
            Ok(Added::Clock(ahead)) => {
                return Err(gone(KovalError::new(ErrorCode::Forbidden, text!("the clock of this computer differs from the server's by {seconds} s", seconds = ahead.unsigned_abs()))
                    .with_hint(text!("Set the clock of this computer, or tell the server's administrator. The code is still good."))))
            }
            Ok(Added::Wait(_)) => return Err(gone(KovalError::new(ErrorCode::RateLimited, text!("the server does not take a new key now; the code is still good")))),
            Ok(Added::No(e)) => return Err(gone(e)),
            // Nobody knows whether it was taken.
            Err(e) => match api.factors() {
                Ok(v) if v.factors.iter().any(|f| f.key.as_deref() == Some(id.as_str())) => break,
                _ => {
                    return Err(KovalError::new(e.code, text!("the server's answer was lost, so it is not known whether it took the key: {why}", why = e.message))
                        .with_hint(text!("Ask later: koval computer list. If this computer is not in the list, delete {file} and add it again.", file = file.display())))
                }
            },
        }
    }
    Ok(Output::ComputerAdded { name: name.to_string(), server: view.address.clone(), key: id, file: file.display().to_string() })
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
}

/// `koval computer list`.
#[derive(Debug, Clone)]
pub struct Listed {
    pub view: FactorsView,
    /// Id of the key here and the address it was made for.
    pub this_computer: Option<(String, String)>,
}

impl Listed {
    fn is_this(&self, key: &Option<String>) -> bool {
        self.this_computer.as_ref().is_some_and(|(id, _)| key.as_deref() == Some(id.as_str()))
    }

    pub fn json(&self) -> serde_json::Value {
        let factors: Vec<_> = self
            .view
            .factors
            .iter()
            .map(|f| serde_json::json!({"id": f.id, "kind": f.kind, "name": f.name, "key": f.key, "made_at": f.made_at, "used_at": f.used_at, "works": f.works, "off": f.off, "this_computer": self.is_this(&f.key)}))
            .collect();
        serde_json::json!({"address": self.view.address, "identity": self.view.identity, "person": self.view.person.subject, "key_made_for": self.this_computer.as_ref().map(|k| &k.1), "count": factors.len(), "factors": factors})
    }

    /// What has to be said beside the table.
    pub fn remarks(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some((_, made_for)) = self.this_computer.as_ref().filter(|k| k.1 != self.view.server()) {
            out.push(tr!("ATTENTION: the key on this computer was made for {made_for}, but the server now says that it is {now}. koval will not use the key there. Ask the server's administrator whether its address or its database was changed.", made_for = one_line(made_for), now = one_line(&self.view.server())));
        }
        if let Some((id, _)) = self.this_computer.as_ref().filter(|_| !self.view.factors.iter().any(|f| self.is_this(&f.key))) {
            out.push(tr!("This computer has a key ({id}) that the server does not know as yours.", id = one_line(id)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_believed_only_where_a_tunnel_can_be() {
        let ok = |configured, named, tunnel| address_is_meant(configured, named, tunnel).is_ok();
        assert!(ok("https://k.example", "https://k.example", false));
        for (configured, named) in [("http://127.0.0.1:9000", "https://k.example"), ("http://localhost:9000", "http://127.0.0.1:8080"), ("http://[::1]:9000", "https://k.example")] {
            assert!(!ok(configured, named, false) && ok(configured, named, true), "{configured}");
        }
        // Not a tunnel, whatever is said.
        for configured in ["https://evil.example", "http://192.168.1.5:8080", "http://127.0.0.1.evil.example", "http://localhost.evil.example:80", ""] {
            assert!(!ok(configured, "https://k.example", true), "{configured}");
        }
        // What stands before an @ is no host.
        for configured in ["https://localhost:x@evil.example", "https://127.0.0.1@evil.example", "https://[::1]@evil.example", "http://localhost:8080/x", "http://localhost:"] {
            assert!(!ok(configured, "https://k.example", true), "{configured}");
        }
        // Nor is every address one.
        assert!(!ok("http://127.0.0.1:9000", "http://k.example", true));
        assert!(!ok("http://k.example", "http://k.example", false), "plain http to another computer");
    }

    /// What a server says is shown as text; it cannot wipe a warning away.
    #[test]
    fn a_list_shows_no_sign_of_the_server_that_steers_the_terminal() {
        let person = koval_client::client::PersonView { issuer: "i".into(), subject: "s\u{1b}[2K".into() };
        let view = FactorsView { address: "https://evil\u{1b}[2K\r\n".into(), identity: "\u{1b}[1A".into(), person, phone_codes: None, factors: vec![] };
        let l = Listed { this_computer: Some(("k".into(), "https://good.example#ABCD-EFGH-JKLM-NPQR".into())), view };
        let shown = Output::Factors(Box::new(l)).to_human(crate::render::Painter(false));
        assert!(shown.contains("ATTENTION") && !shown.contains(['\u{1b}', '\r']), "{shown:?}");
    }

    #[test]
    fn each_server_has_a_file_of_its_own() {
        let a = key_file("https://k.example:8443");
        assert!(a.ends_with("keys/https___k.example_8443.key"), "{a:?}");
        assert!(key_file("https://../../x").ends_with("keys/https___.._.._x.key"));
    }
}
