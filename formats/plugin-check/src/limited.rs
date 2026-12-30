//! Reading of hostile files in a child process with limits of memory and time.
//! The child hands over each finding as it makes it, one line each, so that
//! what was found before a limit stays; how it ended is said apart.

use crate::image::STOP;
use std::fs::File;
use std::io::Read;
use std::os::fd::FromRawFd;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The most memory the reading may map.
const MEMORY: u64 = 4 << 30;
const CPU_SECONDS: u64 = 900;
/// The longest that reading may take.
pub const WALL: Duration = Duration::from_secs(1800);
/// The most the child may hand over.
const MAX_OUTPUT: usize = 256 << 20;

/// The memory limit; the environment can only lower it (for the tests).
fn memory() -> u64 {
    let asked = std::env::var("KOVAL_PLUGIN_CHECK_MEMORY_MIB").ok().and_then(|v| v.parse::<u64>().ok());
    asked.map_or(MEMORY, |m| m.saturating_mul(1 << 20).min(MEMORY))
}

/// Runs `work` in a forked child. **The process must have one thread**, as
/// `koval plugin` has: only then may the child do anything. Gives what the child
/// wrote, also when `time` stopped it, and whether it ended well.
pub fn run(time: Duration, work: impl FnOnce(File)) -> (Vec<u8>, bool) {
    let mut ends = [0; 2];
    // SAFETY: pipe fills two descriptors.
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return (Vec::new(), false);
    }
    // SAFETY: the process has one thread.
    let child = unsafe { libc::fork() };
    if child < 0 {
        return (Vec::new(), false);
    }
    if child == 0 {
        // SAFETY: the child closes its copy of the reading end, limits itself,
        // silences the messages of an abort, and ends with `_exit`.
        unsafe {
            libc::close(ends[0]);
            for (what, max) in [(libc::RLIMIT_AS, memory()), (libc::RLIMIT_CPU, CPU_SECONDS), (libc::RLIMIT_CORE, 1)] {
                let limit = libc::rlimit { rlim_cur: max, rlim_max: max };
                libc::setrlimit(what, &limit);
            }
            let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
            libc::dup2(null, 2);
            let out = File::from_raw_fd(ends[1]);
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(out))).is_ok();
            libc::_exit(if done { 0 } else { 1 });
        }
    }
    // SAFETY: the writing end is the child's; the reading end is owned here.
    let mut from = unsafe {
        libc::close(ends[1]);
        File::from_raw_fd(ends[0])
    };
    let started = Instant::now();
    let mut said = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut stopped = false;
    loop {
        if started.elapsed() > time.min(WALL) || said.len() > MAX_OUTPUT || STOP.load(Ordering::SeqCst) {
            stopped = true;
            break;
        }
        let mut wait = libc::pollfd { fd: ends[0], events: libc::POLLIN, revents: 0 };
        // SAFETY: one descriptor that is open.
        if unsafe { libc::poll(&mut wait, 1, 200) } <= 0 {
            continue;
        }
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => said.extend_from_slice(&buf[..n]),
        }
    }
    let mut status = 0;
    // SAFETY: the child is this one's, and waited for once.
    let waited = unsafe {
        if stopped {
            libc::kill(child, libc::SIGKILL);
        }
        libc::waitpid(child, &mut status, 0)
    };
    let good = !stopped && waited == child && libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
    (said, good)
}
