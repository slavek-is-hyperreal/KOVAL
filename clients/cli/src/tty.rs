//! Questions to the person at the terminal, never to a pipe: the terminal is
//! opened by name, whatever stdin and stdout are.

use koval_client::error::{ErrorCode, KovalError};
use koval_client::text;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Longest answer, in bytes. Room from the start, so that a password leaves no
/// copies behind while it grows.
const MAX: usize = 4096;

/// Longest wait for one answer: as long as the administrator's code is good.
const PATIENCE: Duration = Duration::from_secs(600);

fn no_person() -> KovalError {
    KovalError::new(ErrorCode::UsageGeneric, text!("this needs a person at a terminal"))
        .with_hint(text!("Run it in a terminal, without --json and --no-input. A password is never read from a pipe."))
}

#[cfg(unix)]
pub struct Terminal(std::fs::File, Duration);

#[cfg(unix)]
impl Terminal {
    /// `agent`: a program asks, so nobody would answer.
    pub fn open(agent: bool) -> Result<Terminal, KovalError> {
        if agent {
            return Err(no_person());
        }
        std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty").map(|tty| Terminal(tty, PATIENCE)).map_err(|_| no_person())
    }

    /// Writes into a file instead.
    #[cfg(test)]
    pub fn into_file(file: std::fs::File) -> Terminal {
        Terminal(file, PATIENCE)
    }

    pub fn say(&mut self, line: &str) {
        use std::io::Write as _;
        let _ = writeln!(self.0, "{line}");
    }

    /// Asks for one line; `secret`: what is typed is not shown.
    pub fn ask(&mut self, prompt: &str, secret: bool) -> Result<Zeroizing<String>, KovalError> {
        use std::io::{Read as _, Write as _};
        let failed = |e: std::io::Error| KovalError::new(ErrorCode::LocalIo, text!("the terminal cannot be used: {why}", why = koval_client::lang::io(&e)));
        let raw = Raw::start(&self.0).map_err(failed)?;
        write!(self.0, "{prompt} ").and_then(|()| self.0.flush()).map_err(failed)?;
        let mut line = Zeroizing::new(Vec::with_capacity(MAX));
        let until = Instant::now() + self.1;
        let end = loop {
            let mut b = [0u8];
            if !typed_before(&self.0, until).map_err(failed)? {
                break if ENDED_BY.load(Ordering::SeqCst) != 0 { End::Interrupt } else { End::Nobody };
            }
            if self.0.read(&mut b).map_err(failed)? == 0 {
                break End::Closed;
            }
            match b[0] {
                // Arrows, Delete and the like: whole, for nobody sees them typed in.
                27 => skip_key(&mut self.0).map_err(failed)?,
                b'\r' | b'\n' => break End::Line,
                3 => break End::Interrupt,
                4 if line.is_empty() => break End::Closed,
                // Backspace: the last character, however many bytes it has.
                8 | 127 => {
                    while line.last().is_some_and(|b| b & 0xc0 == 0x80) {
                        line.pop();
                    }
                    if line.pop().is_some() && !secret {
                        let _ = self.0.write_all(b"\x08 \x08");
                    }
                }
                // Ctrl+U: all of it.
                21 => {
                    if !secret {
                        let n = String::from_utf8_lossy(&line).chars().count();
                        let _ = self.0.write_all("\x08 \x08".repeat(n).as_bytes());
                    }
                    line.clear();
                }
                b if b >= 32 && line.len() < MAX => {
                    line.push(b);
                    if !secret {
                        let _ = self.0.write_all(&[b]);
                    }
                }
                _ => {}
            }
        };
        drop(raw);
        let _ = self.0.write_all(b"\n");
        match end {
            End::Line => String::from_utf8(std::mem::take(&mut *line)).map(Zeroizing::new).map_err(|e| {
                drop(Zeroizing::new(e.into_bytes()));
                KovalError::new(ErrorCode::UsageGeneric, text!("what was typed is no text (UTF-8)"))
            }),
            End::Closed => Err(no_person()),
            End::Nobody => Err(KovalError::new(ErrorCode::Timeout, text!("nobody answered at the terminal for {minutes} minutes", minutes = self.1.as_secs() / 60))),
            End::Interrupt => Err(KovalError::new(ErrorCode::Interrupted, text!("interrupted"))),
        }
    }
}

/// After the clean-up: ends as if the terminal had sent Ctrl+C, so that a
/// script that started `koval` stops as well.
pub fn pass_on_interrupt(e: KovalError) -> KovalError {
    #[cfg(unix)]
    if e.code == ErrorCode::Interrupted {
        // SAFETY: plain calls with constants.
        unsafe {
            let by = match ENDED_BY.load(Ordering::SeqCst) {
                0 => libc::SIGINT,
                other => other,
            };
            libc::signal(by, libc::SIG_DFL);
            libc::raise(by);
        }
    }
    e
}

#[cfg(unix)]
enum End {
    Line,
    Closed,
    Interrupt,
    Nobody,
}

/// The signal that told this program to end while it asked.
#[cfg(unix)]
static ENDED_BY: AtomicI32 = AtomicI32::new(0);

#[cfg(unix)]
extern "C" fn told_to_end(signal: libc::c_int) {
    ENDED_BY.store(signal, Ordering::SeqCst);
}

/// The rest of a key that sends several bytes (ECMA-48, 5.4). After Escape
/// alone nothing follows at once.
#[cfg(unix)]
fn skip_key(tty: &mut std::fs::File) -> std::io::Result<()> {
    use std::io::Read as _;
    let mut b = [0u8];
    let mut next = |tty: &mut std::fs::File| -> std::io::Result<Option<u8>> {
        Ok((typed_before(tty, Instant::now() + Duration::from_millis(50))? && tty.read(&mut b)? == 1).then_some(b[0]))
    };
    match next(tty)? {
        Some(b'[') => while next(tty)?.is_some_and(|b| !(0x40..=0x7e).contains(&b)) {},
        Some(b'O') => drop(next(tty)?),
        _ => {}
    }
    Ok(())
}

/// Waits until there is something to read; false when `until` came first, or
/// the program was told to end.
#[cfg(unix)]
fn typed_before(tty: &std::fs::File, until: Instant) -> std::io::Result<bool> {
    use std::os::fd::AsRawFd as _;
    loop {
        if ENDED_BY.load(Ordering::SeqCst) != 0 {
            return Ok(false);
        }
        let left = until.saturating_duration_since(Instant::now());
        // Rounded up, so that the last part of a millisecond is no busy loop.
        // At most a second, for a signal right before the wait.
        let ms = i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX).min(1000);
        let mut p = libc::pollfd { fd: tty.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one descriptor that is open, and its count.
        match unsafe { libc::poll(&mut p, 1, ms) } {
            0 if left.is_zero() => return Ok(false),
            0 => {}
            // A system that cannot wait for a terminal so says POLLNVAL: then it
            // is read without a limit.
            n if n > 0 => return Ok(true),
            _ => {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::Interrupted {
                    return Err(e);
                }
            }
        }
    }
}

/// The terminal without echo and line editing of its own, until it is dropped.
/// Ctrl+C comes as a byte, so that the settings are always put back first.
#[cfg(unix)]
struct Raw {
    fd: std::os::fd::RawFd,
    before: libc::termios,
    signals: [(libc::c_int, libc::sighandler_t); 2],
}

#[cfg(unix)]
impl Raw {
    fn start(tty: &std::fs::File) -> std::io::Result<Raw> {
        use std::os::fd::AsRawFd as _;
        let fd = tty.as_raw_fd();
        // SAFETY: a termios of zeros is a valid place for the answer.
        let mut before: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: fd is open and `before` a place for the answer.
        if unsafe { libc::tcgetattr(fd, &mut before) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut quiet = before;
        quiet.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG | libc::IEXTEN);
        (quiet.c_cc[libc::VMIN], quiet.c_cc[libc::VTIME]) = (1, 0);
        // What was typed before the question is thrown away.
        // SAFETY: fd is open and `quiet` was filled above.
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // Told to end, the terminal is put back first.
        let handler = told_to_end as extern "C" fn(libc::c_int);
        // SAFETY: the handler only stores a number.
        let signals = [libc::SIGTERM, libc::SIGHUP].map(|s| (s, unsafe { libc::signal(s, handler as libc::sighandler_t) }));
        Ok(Raw { fd, before, signals })
    }
}

#[cfg(unix)]
impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: the terminal is still open: `Terminal::ask` drops this first.
        unsafe {
            libc::tcsetattr(self.fd, libc::TCSADRAIN, &self.before);
            for (signal, before) in self.signals {
                libc::signal(signal, before);
            }
        }
    }
}

#[cfg(not(unix))]
pub struct Terminal;

#[cfg(not(unix))]
impl Terminal {
    pub fn open(_: bool) -> Result<Terminal, KovalError> {
        Err(no_person())
    }
    pub fn say(&mut self, _: &str) {}
    pub fn ask(&mut self, _: &str, _: bool) -> Result<Zeroizing<String>, KovalError> {
        Err(no_person())
    }
}

/// Before a key is in memory: no core dump, and no other program of this user
/// may read it there (PR_SET_DUMPABLE(2const)). Asked back, because the limit
/// of core files alone does not hold where cores go to a program (core(5)).
pub fn keep_memory_private() -> Result<(), KovalError> {
    #[cfg(unix)]
    // SAFETY: a plain call with a value. What fails here is asked below on Linux.
    unsafe {
        libc::setrlimit(libc::RLIMIT_CORE, &libc::rlimit { rlim_cur: 0, rlim_max: 0 });
    }
    #[cfg(target_os = "linux")]
    // SAFETY: plain calls with constants.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        if libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) != 0 {
            return Err(KovalError::new(ErrorCode::LocalIo, text!("the system does not keep the memory of this program private")));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::fd::{AsRawFd as _, FromRawFd as _};

    /// The far end of a terminal, and the near one.
    fn pair(patience: Duration) -> (std::fs::File, Terminal) {
        let (mut far, mut near) = (0, 0);
        // SAFETY: two places for descriptors, which are then ours alone.
        unsafe {
            assert_eq!(libc::openpty(&mut far, &mut near, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()), 0);
            (std::fs::File::from_raw_fd(far), Terminal(std::fs::File::from_raw_fd(near), patience))
        }
    }

    fn shows(t: &Terminal) -> bool {
        // SAFETY: a place for the answer, and an open terminal.
        unsafe {
            let mut now: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(t.0.as_raw_fd(), &mut now), 0);
            now.c_lflag & libc::ECHO != 0
        }
    }

    #[test]
    fn a_question_nobody_answers_ends_and_gives_the_terminal_back() {
        use std::io::Write as _;
        let (mut far, mut near) = pair(Duration::from_millis(600));
        let begun = Instant::now();
        // A part of an answer is none, and does not start the time anew.
        let types = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            far.write_all(b"abc").unwrap();
            far
        });
        // On a thread, so that a question without an end fails here.
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = near.ask("Password:", true).map(drop);
            let _ = tell.send((answer, near));
        });
        let (answer, near) = told.recv_timeout(Duration::from_secs(5)).expect("it waits on");
        assert_eq!(answer.unwrap_err().code, ErrorCode::Timeout);
        assert!((Duration::from_millis(600)..Duration::from_secs(5)).contains(&begun.elapsed()), "{:?}", begun.elapsed());
        assert!(shows(&near));
        drop(types.join().unwrap());
    }

    /// Arrows and Delete are no part of a password nobody can see.
    #[test]
    fn keys_that_are_no_letters_are_not_typed_in() {
        use std::io::Write as _;
        for (typed, want) in [(&b"correct horse\x1b[D battery\r"[..], "correct horse battery"), (b"a\x1b[3~b\x1bOPc\r", "abc"), (b"a\x1b[1;5Cb\r", "ab")] {
            let (mut far, mut near) = pair(Duration::from_secs(5));
            let types = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                far.write_all(typed).unwrap();
                far
            });
            assert_eq!(near.ask("Password:", true).unwrap().as_str(), want);
            drop(types.join().unwrap());
        }
    }

    #[test]
    fn a_terminal_that_goes_away_ends_the_question() {
        let (far, mut near) = pair(Duration::from_secs(60));
        let closes = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(far);
        });
        let begun = Instant::now();
        assert!(near.ask("Password:", true).is_err());
        assert!(begun.elapsed() < Duration::from_secs(10));
        closes.join().unwrap();
    }
}
