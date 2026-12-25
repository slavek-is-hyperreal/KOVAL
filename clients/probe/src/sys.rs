//! What the probe asks the kernel: which CPUs it may use, how much memory it may take, whether other
//! programs are running, and what kind of file system a directory is on.

use std::fs;
use std::path::Path;

/// Logical CPUs this process may run on.
pub fn allowed_cpus() -> Vec<usize> {
    // SAFETY: `set` is a plain bit set of the size given to the kernel.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return Vec::new();
        }
        (0..libc::CPU_SETSIZE as usize).filter(|&i| libc::CPU_ISSET(i, &set)).collect()
    }
}

/// Keeps the calling thread (and threads it starts) on the given CPUs. A refusal (a sandbox) is not an error.
pub fn pin(cpus: &[usize]) {
    // SAFETY: as above.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &c in cpus.iter().filter(|&&c| c < libc::CPU_SETSIZE as usize) {
            libc::CPU_SET(c, &mut set);
        }
        if !cpus.is_empty() {
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
        }
    }
}

fn read_u64(path: &str) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Bytes still free under the memory limit of this process's control group (containers), if there is one.
/// `/proc/meminfo` shows the whole host there.
pub fn cgroup_free_bytes() -> Option<u64> {
    let mut dirs = vec!["/sys/fs/cgroup".to_string(), "/sys/fs/cgroup/memory".to_string()];
    for line in fs::read_to_string("/proc/self/cgroup").unwrap_or_default().lines() {
        let mut parts = line.splitn(3, ':');
        let (_, controllers, path) = (parts.next(), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if controllers.is_empty() {
            dirs.push(format!("/sys/fs/cgroup{path}"));
        } else if controllers.split(',').any(|c| c == "memory") {
            dirs.push(format!("/sys/fs/cgroup/memory{path}"));
        }
    }
    dirs.iter()
        .filter_map(|d| {
            let limit = read_u64(&format!("{d}/memory.max")).or_else(|| read_u64(&format!("{d}/memory.limit_in_bytes")))?;
            let used = read_u64(&format!("{d}/memory.current"))
                .or_else(|| read_u64(&format!("{d}/memory.usage_in_bytes")))
                .unwrap_or(0);
            // "No limit" is a number near the top of the range.
            (limit < 1 << 50).then(|| limit.saturating_sub(used))
        })
        .min()
}

/// CPU time of this process, all threads, in seconds.
fn own_cpu_seconds() -> f64 {
    // SAFETY: the kernel fills the structure.
    unsafe {
        let mut t: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t);
        t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
    }
}

/// Time the CPUs of the machine were busy (user, nice, system, interrupts, stolen by a hypervisor).
fn busy_seconds(stat: &str) -> Option<f64> {
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = line.split_whitespace().skip(1).map(|x| x.parse().unwrap_or(0)).collect();
    let ticks: u64 = [0, 1, 2, 5, 6, 7].iter().filter_map(|&i| v.get(i)).sum();
    // SAFETY: a plain query.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    (hz > 0).then_some(ticks as f64 / hz as f64)
}

fn read_busy() -> Option<f64> {
    busy_seconds(&fs::read_to_string("/proc/stat").unwrap_or_default())
}

/// How much other programs used the CPUs while something was measured.
pub struct Others {
    wall: std::time::Instant,
    busy: Option<f64>,
    own: f64,
}

impl Others {
    pub fn start() -> Self {
        Others { wall: std::time::Instant::now(), busy: read_busy(), own: own_cpu_seconds() }
    }

    /// CPUs' worth of work by other programs since `start`; `None` when it cannot be told.
    pub fn cpus(&self) -> Option<f64> {
        let busy = read_busy()? - self.busy?;
        let wall = self.wall.elapsed().as_secs_f64();
        let others = busy - (own_cpu_seconds() - self.own);
        // The counter moves in steps of 10 ms: a short stretch or a few steps say nothing.
        (wall > 0.2).then_some(if others > 0.05 { others / wall } else { 0.0 })
    }

    /// A quarter of one CPU, or a twentieth of a large machine, taken by others disturbs a measurement.
    pub fn busy(&self) -> bool {
        // SAFETY: a plain query.
        let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as f64;
        self.cpus().is_some_and(|c| c > (online / 20.0).max(0.25))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FsInfo {
    pub name: &'static str,
    /// Held in memory: a test there says nothing about a disk.
    pub in_memory: bool,
    /// Why a speed measured there may not be the speed of a disk.
    pub doubtful: Option<&'static str>,
    pub free_bytes: u64,
}

pub fn fs_info(dir: &Path) -> Option<FsInfo> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a NUL-terminated path and a structure the kernel fills.
    #[allow(clippy::unnecessary_cast)] // the field types differ between targets
    let (magic, free) = unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        if libc::statfs(c.as_ptr(), &mut s) != 0 {
            return None;
        }
        (s.f_type as u64 & 0xffff_ffff, (s.f_bavail as u64).saturating_mul(s.f_bsize as u64))
    };
    let (name, in_memory, doubtful) = describe_fs(magic);
    Some(FsInfo { name, in_memory, doubtful, free_bytes: free })
}

fn describe_fs(magic: u64) -> (&'static str, bool, Option<&'static str>) {
    match magic {
        0x0102_1994 => ("tmpfs", true, None),
        0x8584_58f6 => ("ramfs", true, None),
        0xef53 => ("ext4", false, None),
        0x5846_5342 => ("xfs", false, None),
        0x9123_683e => ("btrfs", false, Some("btrfs may compress or cache the test file")),
        0x2fc1_2fc1 => ("zfs", false, Some("ZFS answers reads from its own cache")),
        0x794c_7630 => ("overlay", false, Some("the file system of a container")),
        0x6969 => ("nfs", false, Some("a network file system")),
        0xff53_4d42 | 0xfe53_4d42 => ("cifs", false, Some("a network file system")),
        0x6573_5546 => ("fuse", false, Some("a file system in user space")),
        0x0102_1997 => ("9p", false, Some("a directory shared with a virtual machine")),
        _ => ("other", false, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_time_leaves_out_idle_and_waiting() {
        // SAFETY: a plain query.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
        let s = busy_seconds("cpu  100 0 50 9999 9999 5 5 40 7 7\ncpu0 1 1 1 1\n").unwrap();
        assert!((s - 200.0 / hz).abs() < 1e-9, "{s}");
        assert_eq!(busy_seconds("intr 1"), None);
    }

    #[test]
    fn memory_file_systems_are_not_disks() {
        assert!(describe_fs(0x0102_1994).1);
        assert!(!describe_fs(0xef53).1);
        assert!(describe_fs(0x2fc1_2fc1).2.is_some());
    }

    #[test]
    fn this_process_may_run_somewhere() {
        assert!(!allowed_cpus().is_empty());
    }
}
