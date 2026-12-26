//! What the source of one job may take on this server: bytes, files and time,
//! together for the project, its submodules and its dependencies, and how much
//! of the disk stays free.
//!
//! Checked while a command runs, not only after it ([`Limits::guard`]).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A source above a limit of this server. The message starts with it.
pub const CODE_LIMIT: &str = "KV-B0011";
/// The server, not the project, is the reason.
pub const CODE_SERVER: &str = "KV-I0001";

const SOURCE_ENV: &str = "KOVAL_MAX_SOURCE_MIB";
const RESERVE_ENV: &str = "KOVAL_DISK_RESERVE_MIB";
const DEFAULT_SOURCE_MIB: u64 = 4096;
const DEFAULT_RESERVE_MIB: u64 = 1024;
/// Files and directories of one source, `.git` and vendored crates included.
const MAX_FILES: u64 = 500_000;
/// File entries that stay free, on file systems that count them.
const RESERVE_FILES: u64 = 10_000;
/// Memory of one process that reads the source (`RLIMIT_DATA`).
pub const MEMORY: u64 = 4 << 30;

const MIB: u64 = 1 << 20;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub bytes: u64,
    pub files: u64,
    /// Bytes that stay free on the disk.
    pub reserve: u64,
}

impl Limits {
    /// `KOVAL_MAX_SOURCE_MIB` (default 4096) and `KOVAL_DISK_RESERVE_MIB`
    /// (default 1024); a value that is no number falls back to the default.
    pub fn from_env() -> Limits {
        let mib = |name: &str, default: u64| {
            std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(default).saturating_mul(MIB)
        };
        Limits {
            bytes: mib(SOURCE_ENV, DEFAULT_SOURCE_MIB).max(MIB),
            files: MAX_FILES,
            reserve: mib(RESERVE_ENV, DEFAULT_RESERVE_MIB),
        }
    }

    /// Whether the reserve would be free on the disk of `dir` and on that of
    /// the database after `needed` more bytes in `dir`.
    pub fn room(&self, dir: &Path, needed: u64) -> Result<(), String> {
        for (place, needed) in [(dir, needed), (&database_dir(), 0)] {
            let Some((bytes, files)) = free(place) else { continue };
            if bytes < self.reserve.saturating_add(needed) || files.is_some_and(|f| f < RESERVE_FILES) {
                return Err(format!(
                    "the server is low on disk space: this needs {} MiB free, {} of them as a reserve ({RESERVE_ENV}); tell the administrator",
                    self.reserve.saturating_add(needed) / MIB,
                    self.reserve / MIB
                ));
            }
        }
        Ok(())
    }

    fn check_room(&self, dirs: &[&Path]) -> Result<(), String> {
        dirs.iter().try_for_each(|d| self.room(d, 0)).map_err(|e| format!("{CODE_SERVER}: {e}"))
    }

    /// The message for a source above the limit.
    pub fn too_large(&self) -> String {
        format!(
            "{CODE_LIMIT}: the source with its submodules and dependencies is larger than this server allows \
             ({} MiB, {} files); the administrator can raise {SOURCE_ENV}",
            self.bytes / MIB,
            self.files
        )
    }

    fn check_size(&self, dirs: &[&Path], stop: &AtomicBool) -> Result<(), String> {
        if self.measure(dirs, stop) { Err(self.too_large()) } else { Ok(()) }
    }

    /// Whether the content of `dirs` reaches a limit. Links are not followed;
    /// what vanishes meanwhile does not count.
    fn measure(&self, dirs: &[&Path], stop: &AtomicBool) -> bool {
        let (mut bytes, mut files) = (0u64, 0u64);
        let mut left: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
        while let Some(dir) = left.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                files += 1;
                if let Ok(m) = entry.metadata() {
                    if m.is_dir() {
                        left.push(entry.path());
                    } else {
                        bytes = bytes.saturating_add(m.len());
                    }
                }
                if bytes >= self.bytes || files >= self.files {
                    return true;
                }
            }
        }
        false
    }

    /// Runs `command`, which writes into `dirs`, and looks at the limits
    /// before, during and after it. When one is reached the flag is set and
    /// `command` has to end; the reason is the error.
    pub fn guard<T>(&self, dirs: &[&Path], command: impl FnOnce(&AtomicBool) -> T) -> Result<T, String> {
        const STEP: Duration = Duration::from_millis(200);
        self.check_room(dirs)?;
        let (reached, ended) = (AtomicBool::new(false), AtomicBool::new(false));
        let (result, reason) = std::thread::scope(|s| {
            let watcher = s.spawn(|| {
                // A look at every file may take long: at most a tenth of the time.
                let mut next = Instant::now() + STEP;
                while !ended.load(Ordering::SeqCst) {
                    std::thread::park_timeout(STEP);
                    let mut look = self.check_room(dirs);
                    let start = Instant::now();
                    if look.is_ok() && start >= next {
                        look = self.check_size(dirs, &ended);
                        next = Instant::now() + (start.elapsed() * 9).max(STEP);
                    }
                    if look.is_err() {
                        reached.store(true, Ordering::SeqCst);
                        return look;
                    }
                }
                Ok(())
            });
            // Also when `command` panics: the scope waits for the watcher.
            struct End<'a>(&'a AtomicBool, std::thread::Thread);
            impl Drop for End<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                    self.1.unpark();
                }
            }
            let result = {
                let _end = End(&ended, watcher.thread().clone());
                command(&reached)
            };
            (result, watcher.join().unwrap_or(Ok(())))
        });
        reason?;
        self.check_size(dirs, &AtomicBool::new(false))?;
        Ok(result)
    }
}

/// Where the database is; the logs and artifacts are usually beside it.
fn database_dir() -> PathBuf {
    let db = PathBuf::from(std::env::var_os("KOVAL_DB").unwrap_or_else(|| "koval.db".into()));
    match db.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Free bytes for this user, and free file entries where the file system
/// counts them, at `path` or its nearest parent that exists.
fn free(path: &Path) -> Option<(u64, Option<u64>)> {
    use std::os::unix::ffi::OsStrExt;
    let path = path.ancestors().find(|p| p.exists()).unwrap_or(Path::new("."));
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `path` ends with NUL, `s` is a valid place for the result, and
    // it is read only after the call has filled it.
    let s = unsafe {
        let mut s = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
        if libc::statvfs(path.as_ptr(), s.as_mut_ptr()) != 0 {
            return None;
        }
        s.assume_init()
    };
    #[allow(clippy::unnecessary_cast)] // the types differ between systems
    let (blocks, size, all, files) = (s.f_bavail as u64, s.f_frsize as u64, s.f_files as u64, s.f_favail as u64);
    Some((blocks.saturating_mul(size), (all > 0).then_some(files)))
}

// ------------------------------------------------------------------- time

thread_local! {
    /// The checkout this thread fetched last, and the time spent on it.
    static SPENT: RefCell<(PathBuf, Duration)> = RefCell::new(Default::default());
}

/// The time for one source. The steps (project, submodules, dependencies) run
/// one after another on the thread of their job and share it; what happens
/// between them does not count.
pub struct Clock {
    checkout: PathBuf,
    start: Instant,
    before: Duration,
    total: Duration,
}

impl Clock {
    /// The first step: the fetch of the project.
    pub fn start(checkout: &Path, secs: u64) -> Clock {
        Clock { checkout: checkout.to_path_buf(), start: Instant::now(), before: Duration::ZERO, total: Duration::from_secs(secs) }
    }

    /// A later step on the same checkout.
    pub fn go_on(checkout: &Path, secs: u64) -> Clock {
        let before = SPENT.with(|s| {
            let s = s.borrow();
            if s.0 == checkout { s.1 } else { Duration::ZERO }
        });
        let mut clock = Clock::start(checkout, secs);
        clock.before = before;
        clock
    }

    /// Whole seconds left, at least 1.
    pub fn left(&self) -> Result<u64, String> {
        match self.total.checked_sub(self.before + self.start.elapsed()) {
            Some(left) if !left.is_zero() => Ok((left.as_millis().div_ceil(1000) as u64).max(1)),
            _ => Err(self.over()),
        }
    }

    pub fn over(&self) -> String {
        format!(
            "{CODE_LIMIT}: fetching the source with its submodules and dependencies took longer than {} s; \
             the administrator can raise KOVAL_FETCH_TIMEOUT_SECS",
            self.total.as_secs()
        )
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        let spent = self.before + self.start.elapsed();
        SPENT.with(|s| *s.borrow_mut() = (std::mem::take(&mut self.checkout), spent));
    }
}

/// The start of a command line that sets the limits of a process: the largest
/// file, memory, no core file (1, not 0: a dump that goes to a program
/// ignores 0, see core(5)). Where the limit is 0 already, as in
/// koval.service, it stays: only root may raise it again.
pub fn prlimit(limits: &Limits) -> [String; 5] {
    ["/usr/bin/prlimit".into(), format!("--fsize={}", limits.bytes), format!("--data={MEMORY}"), format!("--core={}", core_limit()), "--".into()]
}

fn core_limit() -> u64 {
    let mut now = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit only writes the struct it is given.
    let known = unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut now) } == 0;
    if known { now.rlim_max.min(1) } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("koval_room_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/f"), [0; 100]).unwrap();
        std::os::unix::fs::symlink("/usr", d.join("link")).unwrap();
        d
    }

    #[test]
    fn a_program_starts_also_where_core_files_are_off() {
        let limits = Limits { bytes: 10_000, files: 9, reserve: 0 };
        if !std::path::Path::new(&prlimit(&limits)[0]).is_file() {
            return;
        }
        // In a process of its own, as koval.service (LimitCORE=0) starts the server.
        if std::env::var_os("KOVAL_TEST_CORE_OFF").is_none() {
            let me = std::env::current_exe().unwrap();
            let o = std::process::Command::new("/usr/bin/prlimit").args(["--core=0:0", "--"]).arg(me)
                .args(["--exact", "room::tests::a_program_starts_also_where_core_files_are_off"])
                .env("KOVAL_TEST_CORE_OFF", "1").output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
        }
        let line = prlimit(&limits);
        let o = std::process::Command::new(&line[0]).args(&line[1..]).arg("true").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }

    #[test]
    fn bytes_and_files_are_counted_together() {
        let (one, two) = (dir(), dir());
        let go = AtomicBool::new(false);
        let l = Limits { bytes: 10_000, files: 9, reserve: 0 };
        assert!(!l.measure(&[&one, &two], &go), "8 entries, about 200 bytes; links are not followed");
        assert!(Limits { files: 8, ..l }.measure(&[&one, &two], &go));
        assert!(Limits { bytes: 200, ..l }.measure(&[&one, &two], &go));
        assert!(!Limits { bytes: 1, ..l }.measure(&[Path::new("/no/such/directory")], &go));
        std::fs::remove_dir_all(one).ok();
        std::fs::remove_dir_all(two).ok();
    }

    #[test]
    fn the_reserve_counts_what_is_still_to_come() {
        let d = dir();
        let l = Limits { bytes: MIB, files: 10, reserve: 0 };
        assert!(l.room(&d, 0).is_ok());
        assert!(l.room(&d.join("not/yet/there"), 0).is_ok());
        assert!(l.room(&d, u64::MAX).unwrap_err().contains(RESERVE_ENV));
        assert!(Limits { reserve: u64::MAX, ..l }.guard(&[&d], |_| panic!("started")).is_err());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_flag_is_set_while_the_command_runs() {
        let d = dir();
        let l = Limits { bytes: MIB, files: 100, reserve: 0 };
        let r = l.guard(&[&d], |stop| {
            std::fs::write(d.join("big"), vec![0; 2 * MIB as usize]).unwrap();
            let start = Instant::now();
            while !stop.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(stop.load(Ordering::SeqCst));
        });
        assert!(r.unwrap_err().starts_with(CODE_LIMIT));
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn steps_share_the_time_of_one_checkout() {
        let (a, b) = (Path::new("/a"), Path::new("/b"));
        let mut c = Clock::start(a, 10);
        c.before = Duration::from_secs(7);
        drop(c);
        std::thread::sleep(Duration::from_millis(5)); // between steps: free
        assert!(Clock::go_on(a, 10).left().unwrap() <= 3);
        assert_eq!(Clock::go_on(b, 10).left().unwrap(), 10);
        let mut c = Clock::start(a, 10);
        c.before = Duration::from_secs(10);
        assert!(c.left().unwrap_err().contains("10 s"));
    }
}
