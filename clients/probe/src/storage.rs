//! The disk under the home directory of the person who runs the probe: a small temporary file, removed at
//! once, never more than a hundredth of the free space.

use koval_lang::known;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use schema::DiskRead;
use crate::sys::{fs_info, FsInfo};

/// Smallest test file: below this the result says little.
const MIN_BYTES: u64 = 4 << 20;
const CHUNK: usize = 1 << 20;
const ALIGN: usize = 4096;

/// `true` when the kernel lets this process make an io_uring; a module or a setting may be there and a
/// sandbox may still refuse.
pub fn io_uring_works() -> bool {
    // `struct io_uring_params` is 120 bytes of zeroes when nothing is asked for.
    let mut params = [0u64; 15];
    // SAFETY: a ring of one entry, parameters of the right size; the descriptor is closed again.
    unsafe {
        let fd = libc::syscall(libc::SYS_io_uring_setup, 1u32, params.as_mut_ptr());
        if fd < 0 {
            return false;
        }
        libc::close(fd as libc::c_int);
    }
    true
}

/// Where to test: the given directory, else the first of the user's cache directory, home, `/var/tmp` and
/// `/tmp` that is on a disk. A file system held in memory is never taken for a disk.
pub fn pick_dir(explicit: Option<&Path>) -> Option<(PathBuf, FsInfo)> {
    let env = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    let candidates: Vec<PathBuf> = match explicit {
        Some(d) => vec![d.to_path_buf()],
        None => [env("XDG_CACHE_HOME"), env("HOME").map(|h| h.join(".cache")), env("HOME"), Some("/var/tmp".into()), Some("/tmp".into())]
            .into_iter()
            .flatten()
            .collect(),
    };
    candidates.into_iter().find_map(|d| {
        let info = fs_info(&d)?;
        (!info.in_memory && d.is_dir() && create(&d).is_some()).then_some((d, info))
    })
}

/// A new file that has no name any more: nothing is left behind, however the probe ends.
fn create(dir: &Path) -> Option<File> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let path = dir.join(format!(".koval-probe-{}-{nanos}.tmp", std::process::id()));
    let file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path).ok()?;
    fs::remove_file(&path).ok()?;
    Some(file)
}

/// Turns `O_DIRECT` on (its number differs between architectures); `false` when the file system refuses.
fn set_direct(file: &File, on: bool) -> bool {
    // SAFETY: flag changes on a descriptor this function borrows.
    unsafe {
        let flags = libc::fcntl(file.as_raw_fd(), libc::F_GETFL);
        if flags < 0 {
            return false;
        }
        let flags = if on { flags | libc::O_DIRECT } else { flags & !libc::O_DIRECT };
        libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags) == 0
    }
}

struct Aligned {
    ptr: *mut u8,
    layout: Layout,
}

impl Aligned {
    fn new(size: usize) -> Option<Self> {
        let layout = Layout::from_size_align(size, ALIGN).ok()?;
        // SAFETY: `size` is not zero (checked by the callers' constants).
        let ptr = unsafe { alloc_zeroed(layout) };
        (!ptr.is_null()).then_some(Aligned { ptr, layout })
    }

    fn slice(&mut self) -> &mut [u8] {
        // SAFETY: the allocation is initialised, of this size and borrowed mutably.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for Aligned {
    fn drop(&mut self) {
        // SAFETY: allocated with this layout.
        unsafe { dealloc(self.ptr, self.layout) }
    }
}

/// Data that a compressing or deduplicating file system cannot shrink.
fn fill_random(b: &mut [u8], mut state: u64) {
    for w in b.as_chunks_mut::<8>().0 {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        w.copy_from_slice(&state.wrapping_mul(0x2545_f491_4f6c_dd1d).to_le_bytes());
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Disk {
    pub o_direct: bool,
    /// MiB/s, 0.0 when not measured.
    pub read_mbs: f64,
    pub write_mbs: f64,
    pub reads: Vec<DiskRead>,
    /// With `several`: how far three reads of 1 MiB requests were apart, percent.
    pub read_spread: Option<f64>,
    pub filesystem: Option<String>,
    /// Why the speeds may be wrong.
    pub doubt: Option<String>,
}

/// Bytes of the test file: at most `max`, at most a hundredth of the free space; `None`: too little room.
fn file_size(max: u64, free: u64) -> Option<u64> {
    let size = max.min(free / 100) / CHUNK as u64 * CHUNK as u64;
    (size >= MIN_BYTES).then_some(size)
}

/// Reads the first `size` bytes in requests of `request` bytes until done, `seconds` passed or `stop`.
fn read_pass(file: &File, buf: &mut [u8], request: usize, size: u64, seconds: f64, stop: &dyn Fn() -> bool) -> Option<f64> {
    let start = Instant::now();
    let mut done = 0u64;
    while done + request as u64 <= size && start.elapsed().as_secs_f64() < seconds && !stop() {
        file.read_exact_at(&mut buf[..request], done).ok()?;
        done += request as u64;
    }
    let took = start.elapsed().as_secs_f64();
    (done > 0 && took > 0.0).then_some(done as f64 / (1024.0 * 1024.0) / took)
}

/// Writes and reads back a temporary file in `dir`. `several`: also reads with requests of other sizes.
pub fn measure(dir: Option<&Path>, max_bytes: u64, several: bool, stop: &dyn Fn() -> bool) -> Disk {
    let mut out = Disk::default();
    let Some((dir, info)) = pick_dir(dir) else {
        out.doubt = Some(known!("no directory on a disk can be written").to_string());
        return out;
    };
    out.filesystem = Some(info.name.to_string());
    out.doubt = info.doubtful.map(str::to_string);
    let Some(size) = file_size(max_bytes, info.free_bytes) else {
        out.doubt = Some(known!("too little free space for a test").to_string());
        return out;
    };
    let (Some(file), Some(mut buf)) = (create(&dir), Aligned::new(8 * CHUNK)) else { return out };
    fill_random(buf.slice(), 0x9e37_79b9_7f4a_7c15);

    let mut direct = set_direct(&file, true);
    let start = Instant::now();
    let mut written = 0u64;
    while written < size && start.elapsed().as_secs_f64() < 5.0 && !stop() {
        // Every 4 KiB block differs from every other one.
        for (i, block) in buf.slice()[..CHUNK].as_chunks_mut::<ALIGN>().0.iter_mut().enumerate() {
            block[..8].copy_from_slice(&(written / ALIGN as u64 + i as u64).to_le_bytes());
        }
        match file.write_all_at(&buf.slice()[..CHUNK], written) {
            Ok(()) => written += CHUNK as u64,
            // Some file systems accept the flag and refuse the write.
            Err(e) if direct && written == 0 && e.raw_os_error() == Some(libc::EINVAL) => {
                direct = !set_direct(&file, false);
                if direct {
                    return out;
                }
            }
            Err(_) => return out,
        }
    }
    if written == 0 || file.sync_data().is_err() {
        return out;
    }
    out.write_mbs = written as f64 / (1024.0 * 1024.0) / start.elapsed().as_secs_f64();

    if !direct {
        // Ask the kernel to drop its copy; it may keep it.
        // SAFETY: advice on a descriptor owned here.
        unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    if let Some(mbs) = read_pass(&file, buf.slice(), CHUNK, written, 5.0, stop) {
        out.read_mbs = mbs;
        out.o_direct = direct;
    }
    if !direct {
        out.doubt = Some(known!("the file system refuses O_DIRECT: the page cache may have answered the reads").to_string());
    } else if several {
        let times: Vec<f64> = (0..3)
            .filter_map(|_| read_pass(&file, buf.slice(), CHUNK, written, 3.0, stop))
            .map(|mbs| 1.0 / mbs)
            .collect();
        out.read_spread = (times.len() == 3).then(|| crate::parallel::fastest(&times).map(|f| f.1)).flatten();
        for request in [4 << 10, 64 << 10, CHUNK, 8 * CHUNK] {
            if let Some(mbs) = read_pass(&file, buf.slice(), request, written, 3.0, stop) {
                out.reads.push(DiskRead { request_bytes: request as u64, read_mbs: (mbs * 10.0).round() / 10.0 });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_file_is_a_small_share_of_the_free_space() {
        assert_eq!(file_size(16 << 20, 100 << 30), Some(16 << 20));
        assert_eq!(file_size(256 << 20, 1 << 30), Some(10 << 20));
        assert_eq!(file_size(16 << 20, 300 << 20), None);
    }

    #[test]
    fn a_memory_file_system_is_not_measured() {
        let shm = Path::new("/dev/shm");
        if shm.is_dir() {
            assert!(pick_dir(Some(shm)).is_none());
            assert_eq!(measure(Some(shm), 16 << 20, false, &|| false).read_mbs, 0.0);
        }
    }

    #[test]
    fn nothing_is_left_in_the_directory() {
        let dir = std::env::temp_dir().join(format!("koval_disk_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        measure(Some(&dir), 8 << 20, true, &|| false);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_data_does_not_compress() {
        let mut a = vec![0u8; 4096];
        fill_random(&mut a, 1);
        assert!(a.iter().filter(|&&x| x == 0).count() < 100);
    }
}
