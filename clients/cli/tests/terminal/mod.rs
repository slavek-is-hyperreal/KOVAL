//! `koval` on a terminal of its own (a pseudo-terminal), for the tests of
//! commands that talk to a person.

use std::io::{Read, Write};
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A home folder of its own for `koval`.
pub struct Dir(pub PathBuf);
impl Dir {
    pub fn new() -> Dir {
        // Counted: two tests can begin at the same moment.
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("koval-cli-computer-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    /// The key files, with nothing else beside them.
    pub fn keys(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.0.join("keys")).map(|all| all.map(|f| f.unwrap().path()).collect()).unwrap_or_default()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One request as it came: its head without the empty line, and its body.
pub fn read_request(c: &mut std::net::TcpStream) -> Option<(String, Vec<u8>)> {
    let (mut buf, mut tmp) = (Vec::new(), [0u8; 4096]);
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_string();
            let length = head.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
            if buf.len() >= end + 4 + length {
                return Some((head, buf[end + 4..].to_vec()));
            }
        }
        match c.read(&mut tmp) {
            Ok(n) if n > 0 => buf.extend_from_slice(&tmp[..n]),
            _ => return None,
        }
    }
}

/// Method and path of one request, and its body.
pub fn request(c: &mut std::net::TcpStream) -> Option<(String, String)> {
    let (head, body) = read_request(c)?;
    let first: Vec<&str> = head.split_whitespace().take(2).collect();
    Some((first.join(" "), String::from_utf8_lossy(&body).to_string()))
}

/// Ends the program and all it started, also when the test fails before.
struct Ended(std::process::Child);
impl Drop for Ended {
    fn drop(&mut self) {
        // SAFETY: a plain call; the program leads a session, so also a group.
        unsafe {
            libc::kill(-(self.0.id() as i32), libc::SIGKILL);
        }
        let _ = self.0.wait();
    }
}

/// What is typed after a text: made from all that stands on the terminal then.
pub type Answer<'a> = &'a dyn Fn(&str) -> String;

/// Runs `koval` with a terminal of its own. Each step waits for a text and
/// then types. Returns the exit code and all that stood on the terminal.
pub fn on_a_terminal(c: Command, steps: &[(&str, &str)]) -> (Option<i32>, String) {
    let typed: Vec<_> = steps.iter().map(|(_, t)| move |_: &str| t.to_string()).collect();
    on_a_terminal_by(c, &steps.iter().zip(&typed).map(|((wait_for, _), t)| (*wait_for, t as Answer)).collect::<Vec<_>>())
}

/// The same for a person who types what depends on what they read.
pub fn on_a_terminal_by(mut c: Command, steps: &[(&str, Answer)]) -> (Option<i32>, String) {
    // Closed in every other program from the start (openpty(3) cannot do that):
    // a `koval` of a test beside this one would hold this terminal open.
    // SAFETY: a plain call with constants.
    let master = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    assert!(master >= 0, "{}", std::io::Error::last_os_error());
    // SAFETY: posix_openpt has just given it to us alone.
    let master = unsafe { std::fs::File::from_raw_fd(master) };
    let mut name = [0u8; 64];
    // SAFETY: an open terminal, and a buffer with its length.
    assert!(unsafe { libc::grantpt(master.as_raw_fd()) == 0 && libc::unlockpt(master.as_raw_fd()) == 0 && libc::ptsname_r(master.as_raw_fd(), name.as_mut_ptr().cast(), name.len()) == 0 });
    let name = std::ffi::CStr::from_bytes_until_nul(&name).unwrap().to_str().unwrap();
    let slave = std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(name).unwrap();
    c.stdin(slave.try_clone().unwrap()).stdout(slave.try_clone().unwrap()).stderr(slave.try_clone().unwrap());
    // SAFETY: only calls that are allowed between fork and exec.
    unsafe {
        c.pre_exec(|| if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = Ended(c.spawn().unwrap());
    drop((c, slave));
    let seen = Arc::new(Mutex::new(String::new()));
    let (mut from, into) = (master.try_clone().unwrap(), seen.clone());
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            into.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    });
    let (mut to, mut at) = (master, 0);
    let end = Instant::now() + Duration::from_secs(60);
    for (wait_for, typed) in steps {
        loop {
            let now = seen.lock().unwrap().clone();
            if let Some(i) = now[at..].find(wait_for) {
                at += i + wait_for.len();
                break;
            }
            assert!(child.0.try_wait().unwrap().is_none() && Instant::now() < end, "no {wait_for:?} in {now}");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The prompt stands before the terminal is read.
        std::thread::sleep(Duration::from_millis(100));
        let typed = typed(&seen.lock().unwrap());
        to.write_all(typed.as_bytes()).unwrap();
        to.write_all(b"\r").unwrap();
    }
    let status = loop {
        if let Some(s) = child.0.try_wait().unwrap() {
            break s;
        }
        assert!(Instant::now() < end, "it does not end: {}", seen.lock().unwrap());
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(to);
    let _ = reader.join();
    let all = seen.lock().unwrap().clone();
    (status.code(), all)
}

