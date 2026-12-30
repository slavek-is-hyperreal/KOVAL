//! `koval unlock` and `koval lock`: the administrator's part of this computer.
//!
//! `unlock` starts a second process of this program that stays: it opens the
//! key file, makes a fresh key for requests, has the lasting key sign it, and
//! forgets the lasting one (`koval_provenance::proof`). So it can never confirm
//! a dangerous act. Every other `koval` of this user asks it through a socket
//! for the signature of one request. The process that asks for the password
//! never holds a key.

use crate::render::Output;
use koval_client::error::{ErrorCode, KovalError};
use koval_client::{text, ApiClient, Config};
use std::path::PathBuf;

/// First argument of the process that stays. No command for people.
pub const NAME: &str = "__helper";

/// One place for each configuration and server.
fn socket_of(configured: &str) -> PathBuf {
    let config = Config::file_path();
    let own = koval_provenance::hex(&koval_provenance::digest::sha384(format!("{}\0{configured}", config.display()).as_bytes())[..12]);
    // The first one is emptied when the person's login on this computer ends.
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map_or_else(|| config.with_file_name("run"), |d| PathBuf::from(d).join("koval"));
    dir.join(format!("{own}.sock"))
}

/// When the person's sign-in ends, it ends for every server: the parts of all.
/// At this one it is closed too, if `api` reaches it.
pub fn lock_all(config: &Config, api: Option<&ApiClient>) {
    let _ = lock(config, api);
    let folder = socket_of("").parent().map(std::fs::read_dir);
    for file in folder.into_iter().flatten().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "sock")) {
        let _ = end(&file);
    }
}

fn configured(config: &Config) -> String {
    config.effective_server_url().unwrap_or_default().trim_end_matches('/').to_string()
}

#[cfg(not(unix))]
mod part {
    use super::*;
    pub fn unlock(_: &Config, _: &ApiClient, _: &ApiClient, _: bool, _: bool) -> Result<Output, KovalError> {
        Err(KovalError::new(ErrorCode::UsageGeneric, text!("this needs Linux or another Unix")))
    }
    pub fn ready(_: &Config, _: &ApiClient, _: bool) -> Result<(crate::tty::Terminal, koval_client::key::LockedKey, koval_client::client::FactorsView), KovalError> {
        Err(KovalError::new(ErrorCode::UsageGeneric, text!("this needs Linux or another Unix")))
    }
    pub fn not_opened(_: koval_client::client::Opened) -> KovalError {
        KovalError::new(ErrorCode::RateLimited, text!("the server does not open the part now"))
    }
    pub fn lock(_: &Config, _: Option<&ApiClient>) -> Result<Output, KovalError> {
        Ok(Output::Locked { was_open: false })
    }
    pub fn end(_: &std::path::Path) -> Result<bool, KovalError> {
        Ok(false)
    }
    pub fn signed(_: &Config, api: ApiClient) -> ApiClient {
        api
    }
    pub fn run() -> i32 {
        2
    }
}

#[cfg(unix)]
mod part {
    use super::*;
    use crate::tty::{self, Terminal};
    use koval_client::client::{Opened, Signer};
    use koval_client::key::{self, LockedKey};
    use koval_client::lang::Text;
    use koval_client::text::one_line;
    use koval_client::tr;
    use koval_provenance::proof::{Level, Person, Request, RequestSigner};
    use serde::{Deserialize, Serialize};
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::os::fd::{AsFd as _, AsRawFd as _};
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::os::unix::process::CommandExt as _;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;
    use zeroize::Zeroizing;

    /// The same times as the server's.
    const IDLE_S: i64 = 15 * 60;
    const LONGEST_S: i64 = 8 * 3600;
    /// How long another process may take for its question.
    const PATIENCE: Duration = Duration::from_secs(5);
    /// Longest question: a path of at most 8 KiB and little more.
    const MAX_ASKED: u64 = 32 * 1024;

    /// What the staying process is told, once, through a pipe. The password
    /// follows on a line of its own, so that no copy of it is made on the way.
    #[derive(Serialize, Deserialize)]
    struct Start {
        file: PathBuf,
        socket: PathBuf,
        issuer: String,
        subject: String,
        read_only: bool,
    }

    /// What it says to that. The texts are in the person's language already.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Said {
        /// Nobody else can read its memory (any more): the password may come.
        Private,
        Proof { key: String, proof: String },
        No { message: String, hint: Option<String> },
        Ready,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Ask {
        Sign { method: String, path: String, body: String, token: String },
        Lock,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Answer {
        Proof(String),
        Locked,
        No,
    }

    fn io(e: std::io::Error) -> KovalError {
        KovalError::new(ErrorCode::LocalIo, text!("the process that holds the opened part cannot be reached: {why}", why = koval_client::lang::io(&e)))
    }

    fn unix_now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
    }

    /// Everything before the password: a person at a terminal, a key on this
    /// computer, and a server that is the one it was made for.
    pub fn ready(config: &Config, api: &ApiClient, agent: bool) -> Result<(Terminal, LockedKey, koval_client::client::FactorsView), KovalError> {
        let person = Terminal::open(agent)?;
        tty::keep_memory_private()?;
        let at = configured(config);
        let file = crate::computer::key_file(&at);
        if file.symlink_metadata().is_err() {
            return Err(KovalError::new(ErrorCode::UsageGeneric, text!("this computer is not your second factor at {server} yet", server = at)).with_hint(text!("Add it first: koval computer add")));
        }
        let locked = LockedKey::read(&file)?;
        let view = api.factors()?;
        if locked.server() != view.server() {
            return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the key on this computer was made for {made_for}, but the server says that it is {now}", made_for = locked.server(), now = one_line(&view.server())))
                .with_hint(text!("Ask the server's administrator whether its address or its database was changed. koval will not use the key there.")));
        }
        Ok((person, locked, view))
    }

    /// `old`: signs with the part that is open already, if there is one.
    pub fn unlock(config: &Config, api: &ApiClient, old: &ApiClient, agent: bool, read_only: bool) -> Result<Output, KovalError> {
        let (mut person, locked, view) = ready(config, api, agent)?;
        drop(locked);
        let at = configured(config);
        let file = crate::computer::key_file(&at);
        person.say(&if read_only {
            tr!("Opens the administrator's part of {server} for reading lists and states.", server = &view.address)
        } else {
            tr!("Opens the administrator's part of {server}. Every program you start can use it until it ends; for an AI agent: --read-only.", server = &view.address)
        });
        person.say(&tr!("koval never asks for your Google, Microsoft or Keycloak password."));
        let password = person.ask(&tr!("Password of the key on this computer:"), true)?;
        let socket = socket_of(&at);
        let start = Start { file, socket, issuer: view.person.issuer.clone(), subject: view.person.subject.clone(), read_only };
        let word = if read_only { "read" } else { "full" };
        let mut waits = 0;
        loop {
            let mut helper = Helper::start(&start, &password)?;
            let (key, proof) = match helper.said()? {
                Said::Proof { key, proof } => (key, proof),
                Said::No { message, hint } => {
                    let e = KovalError::new(ErrorCode::LocalIo, Text::verbatim(message));
                    return Err(match hint {
                        Some(h) => e.with_hint(Text::verbatim(h)),
                        None => e,
                    });
                }
                Said::Ready | Said::Private => return Err(io(std::io::ErrorKind::InvalidData.into())),
            };
            match api.open_part(&koval_provenance::unhex(&key).unwrap_or_default(), word, &proof)? {
                Opened::Yes(part) => {
                    // The one it takes the place of ends first, here and there.
                    let _ = lock(config, Some(old));
                    helper.stays()?;
                    return Ok(Output::Unlocked { server: view.address, part });
                }
                Opened::Wait(s) if waits < 3 => {
                    waits += 1;
                    drop(helper);
                    person.say(&tr!("The server has just started; trying again in {s} s.", s));
                    std::thread::sleep(Duration::from_secs(s.min(60)));
                }
                other => return Err(not_opened(other)),
            }
        }
    }

    /// Why the server did not open a part.
    pub fn not_opened(answer: Opened) -> KovalError {
        match answer {
            Opened::Clock(ahead) => KovalError::new(ErrorCode::Forbidden, text!("the clock of this computer differs from the server's by {seconds} s", seconds = ahead.unsigned_abs()))
                .with_hint(text!("Set the clock of this computer, or tell the server's administrator.")),
            Opened::NotKnown => KovalError::new(ErrorCode::Forbidden, text!("the server does not know this computer as your second factor"))
                .with_hint(text!("koval computer list shows those it knows. If this one was removed, delete its key file and add it again.")),
            Opened::Wait(_) | Opened::Yes(_) => KovalError::new(ErrorCode::RateLimited, text!("the server does not open the part now")),
        }
    }

    /// The staying process while it is not needed for sure: ended when dropped.
    struct Helper {
        child: Option<Child>,
        answers: BufReader<std::process::ChildStdout>,
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            if let Some(mut c) = self.child.take() {
                // At the end of its pipe it takes its socket away and ends.
                drop(c.stdin.take());
                for _ in 0..40 {
                    if !matches!(c.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }

    impl Helper {
        fn start(start: &Start, password: &str) -> Result<Helper, KovalError> {
            let mut c = Command::new(std::env::current_exe().map_err(io)?);
            c.arg(NAME).env_clear().env("KOVAL_LANG", koval_client::lang::current().code()).current_dir("/");
            c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            // SAFETY: setsid may be called between fork and exec. The end of the
            // terminal does not end it, and it cannot read what is typed there.
            unsafe {
                c.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
            }
            let mut child = c.spawn().map_err(io)?;
            let answers = BufReader::new(child.stdout.take().ok_or_else(|| io(std::io::ErrorKind::BrokenPipe.into()))?);
            let mut helper = Helper { child: Some(child), answers };
            helper.tell(&(serde_json::to_string(start).map_err(|e| io(e.into()))? + "\n"))?;
            // A new program begins with memory that others of this user may read.
            match helper.said()? {
                Said::Private => {}
                Said::No { message, .. } => return Err(KovalError::new(ErrorCode::LocalIo, Text::verbatim(message))),
                _ => return Err(io(std::io::ErrorKind::InvalidData.into())),
            }
            helper.tell(password)?;
            helper.tell("\n")?;
            Ok(helper)
        }

        fn tell(&mut self, line: &str) -> Result<(), KovalError> {
            let pipe = self.child.as_mut().and_then(|c| c.stdin.as_mut()).ok_or_else(|| io(std::io::ErrorKind::BrokenPipe.into()))?;
            pipe.write_all(line.as_bytes()).and_then(|()| pipe.flush()).map_err(io)
        }

        fn said(&mut self) -> Result<Said, KovalError> {
            let mut line = String::new();
            self.answers.read_line(&mut line).map_err(io)?;
            serde_json::from_str(&line).map_err(|e| io(e.into()))
        }

        /// The server has opened the part: from here on it answers others.
        fn stays(mut self) -> Result<(), KovalError> {
            self.tell("go\n")?;
            match self.said()? {
                Said::Ready => {
                    self.child = None;
                    Ok(())
                }
                Said::No { message, .. } => Err(KovalError::new(ErrorCode::LocalIo, Text::verbatim(message))),
                Said::Proof { .. } | Said::Private => Err(io(std::io::ErrorKind::InvalidData.into())),
            }
        }
    }

    /// Asks the staying process; `None`: there is none.
    fn ask(socket: &Path, what: &Ask) -> Result<Option<Answer>, KovalError> {
        let Some(dir) = socket.parent() else { return Ok(None) };
        if socket.symlink_metadata().is_err() {
            return Ok(None);
        }
        // Nobody else can have put it there.
        key::private_folder(dir)?;
        let folder = std::fs::File::open(dir).map_err(io)?;
        let Ok(mut s) = UnixStream::connect(short(&folder, socket)) else { return Ok(None) };
        s.set_read_timeout(Some(PATIENCE)).and_then(|()| s.set_write_timeout(Some(PATIENCE))).map_err(io)?;
        let line = serde_json::to_string(what).map_err(|e| io(e.into()))? + "\n";
        s.write_all(line.as_bytes()).map_err(io)?;
        let mut said = String::new();
        BufReader::new(s.take(MAX_ASKED)).read_line(&mut said).map_err(io)?;
        serde_json::from_str(&said).map(Some).map_err(|e| io(e.into()))
    }

    /// The name of a socket has room for about a hundred bytes (unix(7)), less
    /// than many a home folder: so it is named through its open folder.
    fn short(folder: &std::fs::File, socket: &Path) -> PathBuf {
        match socket.file_name() {
            Some(name) if cfg!(target_os = "linux") => PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd())).join(name),
            _ => socket.to_path_buf(),
        }
    }

    struct Held(PathBuf);

    impl Signer for Held {
        fn sign(&self, method: &str, path: &str, body: [u8; 48], token: [u8; 48]) -> Result<Option<String>, KovalError> {
            let hex = |b: [u8; 48]| koval_provenance::hex(&b);
            match ask(&self.0, &Ask::Sign { method: method.into(), path: path.into(), body: hex(body), token: hex(token) })? {
                Some(Answer::Proof(p)) => Ok(Some(p)),
                None | Some(Answer::Locked) => Ok(None),
                Some(Answer::No) => Err(KovalError::new(ErrorCode::LocalIo, text!("the key of the open part gave no proof"))),
            }
        }
    }

    /// The client signs with the open part, if there is one.
    pub fn signed(config: &Config, api: ApiClient) -> ApiClient {
        api.signed_by(std::sync::Arc::new(Held(socket_of(&configured(config)))))
    }

    /// Closes the part, at the server too when it can be reached.
    pub fn lock(config: &Config, api: Option<&ApiClient>) -> Result<Output, KovalError> {
        let socket = socket_of(&configured(config));
        if socket.symlink_metadata().is_err() {
            return Ok(Output::Locked { was_open: false });
        }
        // Without its key the part is of no use; the server forgets it by itself.
        let _ = api.map(ApiClient::close_part);
        Ok(Output::Locked { was_open: end(&socket)? })
    }

    /// Ends the staying process of this socket; false: there was none.
    pub fn end(socket: &Path) -> Result<bool, KovalError> {
        Ok(ask(socket, &Ask::Lock)?.is_some())
    }

    /// One line, a byte at a time: a buffer would keep a copy of the password.
    fn line(from: &mut std::fs::File) -> Option<Zeroizing<String>> {
        let mut line = Zeroizing::new(Vec::with_capacity(16 * 1024));
        let mut b = [0u8];
        while line.len() < line.capacity() && matches!(from.read(&mut b), Ok(1)) {
            if b[0] == b'\n' {
                return String::from_utf8(std::mem::take(&mut *line)).map(Zeroizing::new).map_err(|e| drop(Zeroizing::new(e.into_bytes()))).ok();
            }
            line.push(b[0]);
        }
        None
    }

    fn clock(which: libc::clockid_t) -> i64 {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `t` is a place for the answer.
        unsafe { libc::clock_gettime(which, &mut t) };
        // 32 bits on some systems.
        #[allow(clippy::useless_conversion)]
        i64::from(t.tv_sec)
    }

    /// Goes on while the computer sleeps.
    #[cfg(target_os = "linux")]
    const ALWAYS: libc::clockid_t = libc::CLOCK_BOOTTIME;
    #[cfg(not(target_os = "linux"))]
    const ALWAYS: libc::clockid_t = libc::CLOCK_REALTIME;

    /// The process that stays.
    pub fn run() -> i32 {
        koval_client::lang::set(koval_client::lang::Lang::from_env());
        let say = |s: &Said| {
            let line = serde_json::to_string(s).unwrap_or_default() + "\n";
            let mut out = std::io::stdout();
            out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_ok()
        };
        let no = |e: KovalError| {
            let lang = koval_client::lang::current();
            say(&Said::No { message: e.message_text().show(lang), hint: Some(e.effective_hint_text().show(lang)).filter(|h| !h.is_empty()) });
            1
        };
        if let Err(e) = tty::keep_memory_private() {
            return no(e);
        }
        let Ok(stdin) = std::io::stdin().as_fd().try_clone_to_owned() else { return 2 };
        let mut lines = std::fs::File::from(stdin);
        let Some(Ok(start)) = line(&mut lines).map(|l| serde_json::from_str::<Start>(&l)) else { return 2 };
        if !say(&Said::Private) {
            return 1;
        }
        let Some(password) = line(&mut lines) else { return 2 };
        let opened = open(&start, &password);
        drop(password);
        let (signer, server, proof) = match opened {
            Ok(x) => x,
            Err(e) => return no(e),
        };
        let (listener, waiting) = match listen(&start.socket) {
            Ok(x) => x,
            Err(e) => return no(e),
        };
        let Start { socket, read_only, .. } = start;
        if !say(&Said::Proof { key: koval_provenance::hex(signer.public_key()), proof }) {
            let _ = std::fs::remove_file(&waiting);
            return 1;
        }
        // In one step in the place of an earlier one, which then ends.
        let placed = line(&mut lines).is_some_and(|l| *l == "go") && std::fs::rename(&waiting, &socket).is_ok();
        if !placed {
            let _ = std::fs::remove_file(&waiting);
            return 1;
        }
        say(&Said::Ready);
        serve(&listener, &socket, &signer, &server, read_only);
        0
    }

    fn open(start: &Start, password: &str) -> Result<(RequestSigner, String, String), KovalError> {
        let locked = LockedKey::read(&start.file)?;
        let server = locked.server().to_string();
        let key = locked.unlock(password)?;
        let level = if start.read_only { Level::ReadOnly } else { Level::Full };
        let (signer, proof) = key
            .open_part(Person { issuer: &start.issuer, subject: &start.subject }, level, &server, unix_now())
            .map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("no key could be made: {why}", why = e)))?;
        let (place, len) = signer.secret_place();
        // Not written to the swap. As far as the limits of this system let it.
        // SAFETY: the memory is ours; locking does not change it.
        unsafe {
            libc::mlock(place.cast(), len);
        }
        Ok((signer, server, proof))
    }

    /// A socket under a name of its own beside the final one.
    fn listen(socket: &Path) -> Result<(UnixListener, PathBuf), KovalError> {
        let dir = socket.parent().unwrap_or(Path::new("."));
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(io)?;
        key::private_folder(dir)?;
        let waiting = socket.with_extension(format!("{}", std::process::id()));
        let _ = std::fs::remove_file(&waiting);
        let folder = std::fs::File::open(dir).map_err(io)?;
        Ok((UnixListener::bind(short(&folder, &waiting)).map_err(io)?, waiting))
    }

    /// `slept`: seconds the computer has slept since the part was opened.
    fn is_over(begun: i64, used: i64, now: i64, slept: i64) -> bool {
        slept > 5 || now - used >= IDLE_S || now - begun >= LONGEST_S
    }

    fn serve(listener: &UnixListener, socket: &Path, signer: &RequestSigner, server: &str, read_only: bool) {
        let which = |p: &Path| p.symlink_metadata().ok().map(|m| (m.dev(), m.ino()));
        let own = which(socket);
        let ours = || own.is_some() && which(socket) == own;
        let (begun, slept) = (clock(ALWAYS), clock(ALWAYS) - clock(libc::CLOCK_MONOTONIC));
        let mut used = begun;
        let _ = listener.set_nonblocking(true);
        loop {
            let mut p = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one open descriptor, and its count.
            unsafe { libc::poll(&mut p, 1, 5000) };
            let now = clock(ALWAYS);
            if !ours() || is_over(begun, used, now, now - clock(libc::CLOCK_MONOTONIC) - slept) {
                break;
            }
            let Ok((mut c, _)) = listener.accept() else { continue };
            if !is_me(&c) || c.set_nonblocking(false).is_err() || c.set_read_timeout(Some(PATIENCE)).is_err() || c.set_write_timeout(Some(PATIENCE)).is_err() {
                continue;
            }
            let mut line = String::new();
            let read = c.try_clone().map(|r| BufReader::new(r.take(MAX_ASKED)).read_line(&mut line));
            let (answer, last) = match serde_json::from_str::<Ask>(&line) {
                _ if !matches!(read, Ok(Ok(_))) => continue,
                Err(_) => (Answer::No, false),
                Ok(Ask::Lock) => (Answer::Locked, true),
                // Asking for a dangerous act gives nothing and needs no part. One
                // for reading changes nothing, so it is asked without it.
                Ok(Ask::Sign { method, path, .. }) if read_only && method == "POST" && path == "/acts" => (Answer::Locked, false),
                Ok(Ask::Sign { method, path, body, token }) => match sign(signer, server, &method, &path, &body, &token) {
                    Some(proof) => {
                        used = now;
                        (Answer::Proof(proof), false)
                    }
                    None => (Answer::No, false),
                },
            };
            if last && ours() {
                let _ = std::fs::remove_file(socket);
            }
            let _ = c.write_all((serde_json::to_string(&answer).unwrap_or_default() + "\n").as_bytes());
            if last {
                return;
            }
        }
        if ours() {
            let _ = std::fs::remove_file(socket);
        }
    }

    /// Only requests, and only to the server the key was made for.
    fn sign(signer: &RequestSigner, server: &str, method: &str, path: &str, body: &str, token: &str) -> Option<String> {
        let digest = |hex: &str| <[u8; 48]>::try_from(koval_provenance::unhex(hex)?).ok();
        signer.sign(&Request { method, path, body: digest(body)?, token: digest(token)?, server }, unix_now()).ok()
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn is_me(c: &UnixStream) -> bool {
        let mut who = libc::ucred { pid: 0, uid: u32::MAX, gid: 0 };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: a place for the answer with its length; geteuid cannot fail.
        unsafe { libc::getsockopt(c.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, std::ptr::from_mut(&mut who).cast(), &mut len) == 0 && who.uid == libc::geteuid() }
    }

    /// The folder is for this user alone, which is looked at before.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn is_me(_: &UnixStream) -> bool {
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_part_ends_without_use_after_a_day_of_work_and_with_sleep() {
            assert!(!is_over(0, 0, IDLE_S - 1, 0) && is_over(0, 0, IDLE_S, 0));
            assert!(!is_over(0, LONGEST_S - 1, LONGEST_S - 1, 0) && is_over(0, LONGEST_S - 1, LONGEST_S, 0));
            assert!(!is_over(0, 0, 1, 5) && is_over(0, 0, 10, 6));
            assert_eq!((IDLE_S, LONGEST_S), (900, 28800), "as the server's");
        }

        /// Whoever asks gets requests signed, and only for this server.
        #[test]
        fn the_helper_signs_requests_for_its_server_alone() {
            let key = koval_provenance::proof::FactorKey::generate().unwrap();
            let person = Person { issuer: "https://id.example", subject: "ada" };
            let (signer, _) = key.open_part(person, Level::Full, "https://k.example", unix_now()).unwrap();
            let digest = koval_provenance::hex(&[7; 48]);
            let proof = sign(&signer, "https://k.example", "GET", "/admin/jobs", &digest, &digest).unwrap();
            let read = koval_provenance::proof::RequestProof::read(&proof).unwrap();
            let request = |server| Request { method: "GET", path: "/admin/jobs", body: [7; 48], token: [7; 48], server };
            let used = koval_provenance::proof::Memory::new(0);
            assert!(read.verify(signer.public_key(), Level::Full, &request("https://other.example"), unix_now(), &used).is_err());
            assert!(read.verify(signer.public_key(), Level::Full, &request("https://k.example"), unix_now(), &used).is_ok());
            for bad in ["", "07", "zz"] {
                assert!(sign(&signer, "https://k.example", "GET", "/admin/jobs", bad, &digest).is_none());
            }
        }

        #[test]
        fn a_long_home_folder_is_no_obstacle() {
            let dir = std::env::temp_dir().join(format!("koval-helper-long-{}-{}", std::process::id(), "x".repeat(120)));
            let socket = dir.join("x.sock");
            let (listener, waiting) = listen(&socket).unwrap();
            std::fs::rename(&waiting, &socket).unwrap();
            let folder = std::fs::File::open(&dir).unwrap();
            assert!(UnixStream::connect(short(&folder, &socket)).is_ok());
            drop(listener);
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// In the place of a socket could be anybody's.
        #[test]
        fn a_folder_that_others_can_change_is_not_used() {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = std::env::temp_dir().join(format!("koval-helper-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
            let socket = dir.join("x.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            let begun = std::time::Instant::now();
            assert!(ask(&socket, &Ask::Lock).is_err() && listen(&socket).is_err());
            assert!(begun.elapsed() < PATIENCE, "it was not even asked");
            drop(listener);
            // One that nobody listens at is no part.
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(ask(&socket, &Ask::Lock).unwrap().is_none());
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}

use part::end;
pub use part::{lock, not_opened, ready, run, signed, unlock};
