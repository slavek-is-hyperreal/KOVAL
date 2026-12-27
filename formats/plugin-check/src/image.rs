//! Looking into a root image or drive: `unsquashfs` in a `bwrap` sandbox
//! without network, which may write into one new folder and nowhere else. The
//! image is hostile, so the tool's words are never shown and its result is
//! read back without following any link.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The most an image may unpack to.
const MAX_BYTES: u64 = 32 << 30;
const MAX_INODES: u32 = 4_000_000;
/// Free inodes that are always left.
const INODE_RESERVE: u64 = 100_000;
/// Free space that is always left on the temporary folder's file system.
const RESERVE: u64 = 1 << 30;
const TIMEOUT: Duration = Duration::from_secs(900);

/// The most memory `unsquashfs` may map.
const MAX_MEMORY: u64 = 4 << 30;

/// Set by Ctrl+C: stop, and clean the temporary folder.
pub static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub fn catch_interrupts() {
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM] {
            libc::signal(signal, stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
}

/// What an image holds that no unpacking shows: bytes after its file system,
/// and extended attributes (file capabilities are among them).
pub fn hidden(image: &Path) -> Vec<&'static str> {
    let mut head = [0u8; 96];
    let Ok(mut file) = std::fs::File::open(image) else { return Vec::new() };
    if std::io::Read::read_exact(&mut file, &mut head).is_err() || &head[..4] != b"hsqs" {
        return Vec::new();
    }
    let number = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().unwrap_or_default());
    let mut found = Vec::new();
    // Padded to 4 KiB by `mksquashfs`.
    let end = number(40).div_ceil(4096).saturating_mul(4096);
    if file.metadata().is_ok_and(|m| m.len() > end) {
        found.push("trailing");
    }
    if number(56) != u64::MAX {
        found.push("attributes");
    }
    found
}

/// Why an image was not, or only in part, looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    NotSquashfs,
    NoTools,
    NoSandbox,
    TooLarge,
    Partly,
    Failed,
}

fn tool(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/bin", "/usr/sbin", "/usr/local/bin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

/// Bytes and inodes that are free where `path` stands. ZFS derives the second
/// from the first, so what one image takes of it says nothing.
fn free(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs fills the zeroed struct from a valid C string.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail * s.f_frsize, if s.f_files == 0 { u64::MAX } else { s.f_favail }))
}

/// Gives the owner access to every folder and plain file below `dir`, so that
/// it can be read and deleted. Links are not followed.
pub fn open_up(dir: &Path) {
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                todo.push(entry.path());
            } else if meta.is_file() && meta.permissions().mode() & 0o400 == 0 {
                let _ = std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(meta.permissions().mode() | 0o400));
            }
        }
    }
}

/// What unpacking may take.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    /// Space that stays free on the file system of the folder.
    pub reserve: u64,
    /// When it has to be done.
    pub until: Instant,
}

impl Default for Room {
    fn default() -> Room {
        Room { reserve: RESERVE, until: Instant::now() + TIMEOUT }
    }
}

/// Unpacks `image` into `work/root`. `Ok(Some(..))`: only in part.
pub fn unpack(image: &Path, work: &Path, room: &Room) -> Result<Option<Unread>, Unread> {
    // The superblock begins with the magic and the number of inodes.
    let mut head = [0u8; 8];
    let read = std::fs::File::open(image).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
    if read.is_err() || &head[..4] != b"hsqs" {
        return Err(Unread::NotSquashfs);
    }
    if u32::from_le_bytes([head[4], head[5], head[6], head[7]]) > MAX_INODES {
        return Err(Unread::TooLarge);
    }
    let (Some(bwrap), Some(unsquashfs)) = (tool("bwrap"), tool("unsquashfs")) else { return Err(Unread::NoTools) };
    let mut sandbox = Command::new(&bwrap);
    // User 0 of an own user namespace, without capabilities: only then does
    // `unsquashfs` keep set-user-id bits, which `check` counts.
    sandbox.args(["--unshare-all", "--unshare-user", "--uid", "0", "--gid", "0", "--die-with-parent", "--new-session", "--cap-drop", "ALL", "--clearenv"]);
    for dir in ["/usr", "/bin", "/lib", "/lib64"] {
        sandbox.args(["--ro-bind-try", dir, dir]);
    }
    sandbox.args(["--proc", "/proc", "--dev", "/dev"]);
    // A sandbox that cannot start is told apart from an image that cannot be
    // read. `unsquashfs -version` ends with 0 or 1, by version.
    let mut probe = Command::new(&bwrap);
    probe.args(sandbox.get_args()).arg("--").arg(&unsquashfs).arg("-version");
    if !probe.stdin(Stdio::null()).stderr(Stdio::null()).output().is_ok_and(|o| !o.stdout.is_empty()) {
        return Err(Unread::NoSandbox);
    }
    sandbox.arg("--ro-bind").arg(image).arg("/image").arg("--bind").arg(work).arg("/out");
    sandbox.arg("--").arg(&unsquashfs).args(["-no-progress", "-no-xattrs", "-processors", "2", "-d", "/out/root", "/image"]);
    // Beside the folder, not in it: the sandbox writes there.
    let said = work.with_extension("errors");
    let errors = std::fs::File::create(&said).map_err(|_| Unread::Failed)?;
    sandbox.stdin(Stdio::null()).stdout(Stdio::null()).stderr(errors);
    // SAFETY: setrlimit and close_range only, between fork and exec.
    unsafe {
        sandbox.pre_exec(|| {
            // No open file of a server goes along (Linux 5.11; before that, what
            // Rust opened is closed all the same).
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC);
            for (what, max) in [(libc::RLIMIT_AS, MAX_MEMORY), (libc::RLIMIT_FSIZE, 4u64 << 30), (libc::RLIMIT_CPU, 600), (libc::RLIMIT_CORE, 1)] {
                let limit = libc::rlimit { rlim_cur: max, rlim_max: max };
                libc::setrlimit(what, &limit);
            }
            Ok(())
        });
    }
    let before = free(work).ok_or(Unread::Failed)?.0;
    let mut child = sandbox.spawn().map_err(|_| Unread::NoSandbox)?;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|_| Unread::Failed)? {
            break status;
        }
        let over = free(work).is_none_or(|now| now.0 < room.reserve || before.saturating_sub(now.0) > MAX_BYTES || now.1 < INODE_RESERVE);
        if over || Instant::now() > room.until || STOP.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Unread::TooLarge);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    open_up(work);
    let there = work.join("root").is_dir();
    match status.code() {
        Some(0) if there => Ok(None),
        // 2: not everything could be made as it was.
        Some(2) if there => Ok((!only_owners_and_devices(&said)).then_some(Unread::Partly)),
        _ => Err(Unread::Failed),
    }
}

/// Whether all that `unsquashfs` complained of is what no content depends on:
/// owners that do not exist here and device nodes. A file name with a line end
/// cannot hide a real complaint: its first line stays one.
fn only_owners_and_devices(said: &Path) -> bool {
    let Ok(file) = std::fs::File::open(said) else { return false };
    let mut text = String::new();
    if std::io::Read::read_to_string(&mut std::io::Read::take(file, 16 << 20), &mut text).is_err() || text.len() >= 16 << 20 {
        return false;
    }
    let harmless = |l: &str| {
        l.is_empty()
            || l.starts_with("set_attributes: failed to change uid and gids on ")
            || l.starts_with("create_inode: failed to change uid and gids on ")
            || l.starts_with("create_inode: failed to create character device ")
            || l.starts_with("create_inode: failed to create block device ")
            || l.starts_with("create_inode: could not create character device ")
            || l.starts_with("create_inode: could not create block device ")
    };
    text.lines().all(harmless)
}
