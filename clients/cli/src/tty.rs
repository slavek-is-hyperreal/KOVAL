//! Questions to the person at the terminal, never to a pipe: the terminal is
//! opened by name, whatever stdin and stdout are.

use koval_client::error::{ErrorCode, KovalError};
use koval_client::text;
use zeroize::Zeroizing;

/// Longest answer, in bytes. Room from the start, so that a password leaves no
/// copies behind while it grows.
const MAX: usize = 4096;

fn no_person() -> KovalError {
    KovalError::new(ErrorCode::UsageGeneric, text!("this needs a person at a terminal"))
        .with_hint(text!("Run it in a terminal, without --json and --no-input. A password is never read from a pipe."))
}

#[cfg(unix)]
pub struct Terminal(std::fs::File);

#[cfg(unix)]
impl Terminal {
    /// `agent`: a program asks, so nobody would answer.
    pub fn open(agent: bool) -> Result<Terminal, KovalError> {
        if agent {
            return Err(no_person());
        }
        std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty").map(Terminal).map_err(|_| no_person())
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
        let end = loop {
            let mut b = [0u8];
            if self.0.read(&mut b).map_err(failed)? == 0 {
                break End::Closed;
            }
            match b[0] {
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
            End::Line => String::from_utf8(std::mem::take(&mut *line)).map(Zeroizing::new).map_err(|_| KovalError::new(ErrorCode::UsageGeneric, text!("what was typed is no text (UTF-8)"))),
            End::Closed => Err(no_person()),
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
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::raise(libc::SIGINT);
        }
    }
    e
}

#[cfg(unix)]
enum End {
    Line,
    Closed,
    Interrupt,
}

/// The terminal without echo and line editing of its own, until it is dropped.
/// Ctrl+C comes as a byte, so that the settings are always put back first.
#[cfg(unix)]
struct Raw {
    fd: std::os::fd::RawFd,
    before: libc::termios,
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
        Ok(Raw { fd, before })
    }
}

#[cfg(unix)]
impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: the terminal is still open: `Terminal::ask` drops this first.
        unsafe {
            libc::tcsetattr(self.fd, libc::TCSADRAIN, &self.before);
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
