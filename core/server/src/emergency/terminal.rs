//! The question to the person at the terminal. The terminal is opened by name,
//! so no pipe and no file answers it.

use koval_lang::{text, Text};
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(600);
const MAX: usize = 4096;

pub struct Terminal(File);

impl Terminal {
    /// `None`: no person sits here.
    pub fn open() -> Option<Terminal> {
        File::options().read(true).write(true).open("/dev/tty").ok().map(Terminal)
    }

    pub fn columns(&self) -> usize {
        // SAFETY: a winsize of zeros is a valid place for the answer.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: an open terminal and a place for the answer.
        match unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCGWINSZ, &mut size) } {
            0 if size.ws_col > 0 => usize::from(size.ws_col),
            _ => 80,
        }
    }

    pub fn say(&mut self, text: &str) -> std::io::Result<()> {
        self.0.write_all(text.as_bytes())?;
        self.0.flush()
    }

    /// One line. What was typed before the question does not answer it.
    pub fn ask(&mut self, prompt: &str) -> Result<String, Text> {
        let failed = |e: std::io::Error| text!("the terminal cannot be used: {why}", why = koval_lang::io(&e));
        // SAFETY: an open terminal and a constant.
        unsafe { libc::tcflush(self.0.as_raw_fd(), libc::TCIFLUSH) };
        self.say(prompt).map_err(failed)?;
        let until = Instant::now() + PATIENCE;
        let mut line = Vec::new();
        while line.last() != Some(&b'\n') && line.len() < MAX {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(text!("nobody answered at the terminal for {minutes} minutes: nothing was done", minutes = PATIENCE.as_secs() / 60));
            }
            let mut p = libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one open descriptor, and its count.
            if unsafe { libc::poll(&mut p, 1, i32::try_from(left.as_millis()).unwrap_or(i32::MAX).max(1)) } <= 0 {
                continue;
            }
            let mut b = [0u8; 256];
            match self.0.read(&mut b).map_err(failed)? {
                0 => break,
                n => line.extend(&b[..n]),
            }
        }
        Ok(String::from_utf8_lossy(&line).trim().to_string())
    }
}
