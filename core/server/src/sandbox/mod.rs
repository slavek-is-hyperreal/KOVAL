//! Firecracker build sandbox.
//!
//! A build runs in a microVM with no network. The host prepares three disk
//! images (control, input, output). It starts the VM either through the
//! root-owned `koval-jail` helper (production) or by running Firecracker
//! directly (development only), and reads results back through the strict
//! extractor. Building untrusted code on the host is a separate,
//! development-only mode, and there is never a fallback to it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::blocks::{Block, Installed};
use crate::said::{said, Said};
use crate::plugins::{build::{Image as PluginImage, Scanning}, store::Store};
use koval_plugin_format::protocol::{self, Answer, Build};
use crate::worker::{run_with_timeout, run_with_timeout_ex, StdoutSink, StopHook};

/// Feeds the VM's console output (Firecracker's stdout) into the live view
/// of the job the current worker thread runs; without one it is dropped.
/// The pipe is always drained, so the VM never blocks on it.
fn console_sink() -> StdoutSink {
    match crate::live::current() {
        Some(live) => Box::new(move |b: &[u8]| live.push_bytes(b)),
        None => Box::new(|_: &[u8]| {}),
    }
}

fn flush_console() {
    if let Some(live) = crate::live::current() {
        live.flush_console();
    }
}

/// Guest init (PID 1) and the extractor are shared with the deploy scripts.
const GUEST_INIT: &str = include_str!("../../../sandbox/guest-init.sh");
const GUEST_BUILD_RUST: &str = include_str!("../../../../plugins/rust/guest-build-rust.sh");
pub(crate) const GUEST_BUILD_C: &str = include_str!("../../../../plugins/c/guest-build-c.sh");
const GUEST_TIME_TRAVEL: &str = include_str!("../../../sandbox/guest-time-travel.sh");
const GUEST_EXT_LINK: &str = include_str!("../../../sandbox/guest-ext-link.sh");
/// SHA-256 of the C/C++ guest script (part of the cache key of C/C++ jobs).
pub fn guest_c_script_sha256() -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(GUEST_BUILD_C.as_bytes()).iter().map(|b| format!("{:02x}", b)).collect()
}

const EXTRACTOR: &str = include_str!("../../../sandbox/extract-output.py");

/// How the error of a build starts when the server's extractor refused what
/// the build returned (`extract-output.py`): the same request is refused again.
pub const REFUSED_OUTPUT: &str = "build output rejected: REJECTED:";

/// Kernel command line. Must stay identical to the one in `koval-jail`.
/// The serial port is enabled (no `8250.nr_uarts=0`) for the live log: the
/// guest mirrors its build log to `/dev/ttyS0`, which Firecracker writes to
/// its stdout. No `console=` is given, so kernel messages stay on tty0.
pub const BOOT_ARGS: &str = "reboot=k panic=1 pci=off ro root=/dev/vda rootfstype=squashfs init=/bin/sh -- -c \"mount -t proc proc /proc; mount -t tmpfs tmpfs /run; mkdir /run/ctl /run/in /run/meta; mount -t ext4 -o ro,noload /dev/vdb /run/ctl; exec /bin/bash /run/ctl/init.sh\"";

/// How builds are executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Firecracker through the jailer helper (default).
    Jail,
    /// Firecracker without the jailer, as the server's own user. Development only.
    DirectDev,
    /// No VM: cargo runs on the host. Development only; never for untrusted code.
    HostUnsafeDev,
}

/// `KOVAL_SANDBOX`: unset or `firecracker` (default), `direct-dev`, `host-unsafe-dev`.
pub fn mode_from(value: Option<&str>) -> Result<Mode, String> {
    match value.map(str::trim) {
        None | Some("") | Some("firecracker") => Ok(Mode::Jail),
        Some("direct-dev") => Ok(Mode::DirectDev),
        Some("host-unsafe-dev") => Ok(Mode::HostUnsafeDev),
        Some(other) => Err(format!("unknown KOVAL_SANDBOX value: {}", other)),
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub mode: Mode,
    pub kernel: PathBuf,
    pub rootfs: PathBuf,
    /// Root filesystem of the C/C++ backend (`KOVAL_FC_ROOTFS_C`); `None`
    /// when C builds are not configured.
    pub rootfs_c: Option<PathBuf>,
    /// Per-job directories; in `Jail` mode this must equal the helper's `JOBS_BASE`.
    pub jobs_dir: PathBuf,
    pub helper: PathBuf,
    pub firecracker: PathBuf,
    pub vcpus: u32,
    pub mem_mib: u32,
    /// The store of plugins, for choosing `plugin`.
    pub plugins: Option<Arc<Store>>,
    /// The root image is that of this plugin; `rootfs` is then empty.
    pub plugin: Option<PluginImage>,
    /// The program in the root image that builds (`entry` of the plugin's
    /// manifest); `None`: the server's own script does.
    pub entry: Option<String>,
    /// SWARog as a plugin, for the builds that are made with it.
    pub pass: Option<Pass>,
    /// What reads the finished files ([`run_scan`] with a scanner).
    pub scanning: Scanning,
    /// The blocks that this server has (`KOVAL_FC_BLOCKS`).
    pub installed: Installed,
    /// Those that the builds of this job get.
    pub blocks: Vec<Block>,
}

/// The files of a compiler pass (`pass.squashfs` of its plugin): one more
/// read-only disk, which the guest puts in the place of the image's own.
#[derive(Debug, Clone)]
pub struct Pass {
    pub disk: PassDisk,
    /// The folder on it for the LLVM of the root image.
    pub folder: String,
}

#[derive(Debug, Clone)]
pub enum PassDisk {
    Plugin(Box<PluginImage>),
    /// For tests of single builds.
    #[cfg(test)]
    File(PathBuf),
}

impl Pass {
    pub fn plugin(&self) -> Option<&PluginImage> {
        match &self.disk {
            PassDisk::Plugin(p) => Some(p),
            #[cfg(test)]
            PassDisk::File(_) => None,
        }
    }

    pub fn plugin_mut(&mut self) -> Option<&mut PluginImage> {
        match &mut self.disk {
            PassDisk::Plugin(p) => Some(p),
            #[cfg(test)]
            PassDisk::File(_) => None,
        }
    }

    fn bytes(&self) -> u64 {
        match &self.disk {
            PassDisk::Plugin(p) => p.bytes,
            #[cfg(test)]
            PassDisk::File(f) => std::fs::metadata(f).map_or(0, |m| m.len()),
        }
    }

    fn copy(&self, to: &Path) -> Result<(), String> {
        match &self.disk {
            PassDisk::Plugin(p) => p.copy(to).map_err(String::from),
            #[cfg(test)]
            PassDisk::File(f) => std::fs::copy(f, to).map(drop).map_err(|e| e.to_string()),
        }
    }
}

/// Where a root image lies, for reading what it says of itself.
#[derive(Debug, Clone, Copy)]
pub struct Image<'a> {
    pub path: &'a Path,
    /// Made by a publisher, not by this server's administrator: read it only
    /// in a sandbox, and only when it has this SHA-384, that of its manifest.
    pub of_plugin: Option<&'a str>,
    /// Whether its compilers load compiler passes, as its manifest says.
    pub passes: bool,
}

impl<'a, P: AsRef<Path> + ?Sized> From<&'a P> for Image<'a> {
    fn from(path: &'a P) -> Image<'a> {
        Image { path: path.as_ref(), of_plugin: None, passes: true }
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |k: &str| lookup(k).filter(|v| !v.is_empty());
        let mode = mode_from(get("KOVAL_SANDBOX").as_deref())?;
        let num = |k: &str, d: u32, lo: u32, hi: u32| -> Result<u32, String> {
            match get(k) {
                None => Ok(d),
                Some(v) => v
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (lo..=hi).contains(n))
                    .ok_or_else(|| format!("{} must be between {} and {}", k, lo, hi)),
            }
        };
        let cfg = Config {
            mode,
            kernel: get("KOVAL_FC_KERNEL").map(PathBuf::from).unwrap_or_default(),
            rootfs: get("KOVAL_FC_ROOTFS").map(PathBuf::from).unwrap_or_default(),
            rootfs_c: get("KOVAL_FC_ROOTFS_C").map(PathBuf::from),
            jobs_dir: jobs_dir(get("KOVAL_FC_JOBS_DIR")),
            helper: get("KOVAL_JAIL_HELPER")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/usr/local/libexec/koval/koval-jail")),
            firecracker: get("KOVAL_FC_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/usr/local/lib/koval/firecracker/firecracker")),
            vcpus: num("KOVAL_FC_VCPUS", 2, 1, 4)?,
            mem_mib: num("KOVAL_FC_MEM_MIB", 2048, 128, 8192)?,
            plugins: None,
            plugin: None,
            entry: None,
            pass: None,
            scanning: Scanning::default(),
            installed: crate::blocks::parse_installed(&get("KOVAL_FC_BLOCKS").unwrap_or_default())?,
            blocks: Vec::new(),
        };
        if cfg.mode != Mode::HostUnsafeDev {
            for (name, p) in [("KOVAL_FC_KERNEL", &cfg.kernel), ("KOVAL_FC_ROOTFS", &cfg.rootfs)] {
                // Without one a plugin builds Rust, or nobody does (`root_image`).
                let none = name == "KOVAL_FC_ROOTFS" && p.as_os_str().is_empty();
                if !none && !p.is_file() {
                    return Err(format!("sandbox not configured: {} must point to an existing file", name));
                }
            }
        }
        if let Some(p) = &cfg.rootfs_c {
            if cfg.mode != Mode::HostUnsafeDev && !p.is_file() {
                return Err("sandbox not configured: KOVAL_FC_ROOTFS_C must point to an existing file".to_string());
            }
        }
        if let Some((name, _)) = cfg.installed.iter().find(|(_, p)| cfg.mode != Mode::HostUnsafeDev && !p.is_file()) {
            return Err(format!("sandbox not configured: KOVAL_FC_BLOCKS: {name} must point to an existing file"));
        }
        Ok(cfg)
    }

    /// The configuration for one backend: same kernel and limits, with the
    /// backend's own root filesystem. Both the build and the cache key
    /// (`image_identity`) must use the result, so the key always names the
    /// image that was really booted.
    pub fn for_backend(&self, backend_id: &str) -> Result<Config, String> {
        let mut c = self.clone();
        if let Some(backend) = crate::backend::by_id(backend_id) {
            if let Some(rootfs) = backend.root_image(self)? {
                c.rootfs = rootfs;
            }
            // The tests of real builds go through the package's program too, with
            // an image that `add-program.sh` of `plugins/c` or
            // `plugins/rust` changed.
            #[cfg(test)]
            {
                let var = if backend.language().fetch == "cargo" { "KOVAL_TEST_RUST_ENTRY" } else { "KOVAL_TEST_C_ENTRY" };
                c.entry = std::env::var(var).ok();
                // SWARog from the disk of the plugin, for images without it.
                if let Ok(file) = std::env::var("KOVAL_TEST_PASS") {
                    let llvm = &backend.language().hooks.as_ref().expect("a hook")[0].llvm;
                    c.pass = Some(Pass { disk: PassDisk::File(file.into()), folder: format!("llvm-{llvm}") });
                    crate::swarog::test_images::by_pass(&c.rootfs, &format!("llvm-{llvm}"));
                }
            }
        }
        Ok(c)
    }

    /// Whether the compilers of the root image load compiler passes.
    pub fn passes(&self) -> bool {
        self.plugin.as_ref().is_none_or(|p| p.passes)
    }

    /// The same configuration with the root image of a plugin.
    pub fn with_plugin(&self, plugin: PluginImage) -> Config {
        Config { rootfs: PathBuf::new(), entry: plugin.entry.clone(), plugin: Some(plugin), ..self.clone() }
    }
}

/// Where the job directories of the VMs are (`KOVAL_FC_JOBS_DIR`).
pub fn jobs_dir(value: Option<String>) -> PathBuf {
    value.filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/srv/koval/jobs"))
}

/// SHA-256 of a file, cached per (path, size, mtime), so large files are read once.
pub(crate) fn cached_sha256(p: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    use std::sync::{Mutex, OnceLock};
    type Key = (PathBuf, u64, std::time::SystemTime);
    static CACHE: OnceLock<Mutex<HashMap<Key, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let m = std::fs::metadata(p).map_err(|e| format!("{}: {}", p.display(), e))?;
    let key = (p.to_path_buf(), m.len(), m.modified().map_err(|e| e.to_string())?);
    if let Some(d) = cache.lock().unwrap().get(&key).cloned() {
        return Ok(d);
    }
    let mut f = std::fs::File::open(p).map_err(|e| format!("{}: {}", p.display(), e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let d = format!("{:x}", h.finalize());
    cache.lock().unwrap().insert(key, d.clone());
    Ok(d)
}

/// Identifies the guest toolchain for the cache key: SHA-256 of the kernel
/// and of the root filesystem (which contains the language toolchain). A
/// plugin is named by its digest: what lies in the store is not asked. The
/// blocks follow, when the build has any.
pub fn image_identity(cfg: &Config) -> Result<String, String> {
    let kernel = cached_sha256(&cfg.kernel)?;
    let root = match &cfg.plugin {
        Some(p) => format!("plugin:{}={}", p.id, p.digest),
        None => format!("rootfs={}", cached_sha256(&cfg.rootfs)?),
    };
    let blocks: String = cfg.blocks.iter().map(Block::identity).collect();
    Ok(format!("firecracker-vm kernel={kernel} {root}{blocks}"))
}

/// What to copy out of the guest after a successful build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Collect {
    /// One named binary (`<name>` or `<name>.wasm`).
    Single(String),
    /// Every executable (or wasm artifact) in the release directory.
    Multi,
}

/// Which guest build script a VM runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guest {
    Rust,
    C,
}

/// One build to run in a VM.
pub struct VmBuild<'a> {
    pub guest: Guest,
    pub job_id: &'a str,
    /// Checkout directory (copied into the input disk as `src/`).
    pub src: &'a Path,
    /// Vendored dependencies (copied as `vendor/`), if any.
    pub vendor: Option<&'a Path>,
    /// Sources of `[[fetch]]` (copied as `fetched/`), if any.
    pub fetched: Option<&'a Path>,
    /// Extra server-provided files copied into `meta/` (name, host path).
    pub meta_files: Vec<(String, PathBuf)>,
    pub env: &'a HashMap<String, String>,
    /// Arguments for the guest script (cargo arguments; for C the build system name).
    pub cargo_args: &'a [String],
    pub collect: Collect,
    pub target: Option<&'a str>,
    pub timeout_secs: u64,
    /// `[time_travel]`: after a successful build the guest runs the program
    /// at the real time and at each instant (`guest-time-travel.sh`).
    pub time_travel: Option<&'a crate::timetravel::Policy>,
    /// `[swarog_ext] link`: the guest compiles the replacements and runs the
    /// oracles before the build, and lists library uses after it
    /// (`guest-ext-link.sh`). C/C++ only.
    pub ext_link: Option<&'a crate::extlink::Plan>,
    /// The same build in the words of the protocol, for the program of a plugin.
    pub request: Option<Build>,
}

/// `MAX_TIMEOUT` of `koval-jail`, which refuses longer runs.
const HELPER_MAX_TIMEOUT: u64 = 7200;

/// Time limit of the whole VM run: the build limit plus the time-travel
/// runs. The addition never goes beyond what the jail helper accepts; a build
/// limit already above that is passed on unchanged.
fn launch_timeout(build_secs: u64, tt: Option<&crate::timetravel::Policy>, ext_link: bool) -> u64 {
    let base = build_secs.max(30);
    let extra = tt.map_or(0, |p| p.extra_timeout_secs()) + if ext_link { crate::extlink::EXTRA_TIMEOUT_SECS } else { 0 };
    if extra == 0 {
        return base;
    }
    (base + extra).min(HELPER_MAX_TIMEOUT.max(base))
}

/// The control-disk command: with link rules first their preparation (whose
/// failure stops the run), then the build script, then (only after a
/// successful build) the link rules' library list and the time-travel
/// script, whose own statuses are ignored so that the recorded exit status is
/// always the build's.
fn guest_cmd(entry: Option<&str>, time_travel: bool, ext_link: bool) -> Vec<u8> {
    // The form of `entry` is checked with the manifest: a plain absolute path.
    let build = entry.map_or("/bin/bash /run/ctl/build.sh".to_string(), |e| format!("{e} build"));
    if !time_travel && !ext_link {
        return format!("exec {build}").into_bytes();
    }
    let mut c = String::new();
    if ext_link {
        c.push_str("/bin/bash /run/ctl/ext-link.sh prepare || exit $?; ");
    }
    c.push_str(&format!("{build} || exit $?; "));
    if ext_link {
        c.push_str("/bin/bash /run/ctl/ext-link.sh libs; ");
    }
    if time_travel {
        c.push_str("/bin/bash /run/ctl/time-travel.sh; ");
    }
    c.push_str("exit 0");
    c.into_bytes()
}

/// Result of a VM run: the extracted outputs and the guest's report.
#[derive(Debug)]
pub struct VmResult {
    pub out_dir: PathBuf,
    /// Exit code reported by the guest. Advisory only: it comes from untrusted code.
    pub guest_exit: Option<i32>,
    pub guest_log: String,
    /// What the program of a plugin says of the build.
    pub answer: Option<Answer>,
}

/// Guest paths of server-provided files; those of a compiler pass lie in
/// `/run/pass`.
pub const GUEST_SRC: &str = "/run/in/src";
pub const GUEST_OUT: &str = "/run/in/koval-out";
pub const GUEST_META: &str = "/run/in/meta";
pub const GUEST_VENDOR: &str = "/run/in/vendor";
/// Exit status of `guest-init.sh` when the disk of a pass or of a block cannot
/// be used: then nothing of the project ran.
pub const DISK_EXIT: i32 = 96;
/// The largest disk of a pass or a block that `koval-jail` takes.
const DISK_MAX_BYTES: u64 = 1 << 30;
/// The guest knows the disks by their order, `/dev/vda` to `/dev/vdd` are the
/// usual ones: a pass is the next, then come the blocks.
const PASS_DEVICE: u8 = b'e';

/// What `koval-jail` refuses, said before a machine starts.
pub(crate) fn check_disk(what: impl Into<Said>, bytes: u64) -> Result<(), Said> {
    if bytes == 0 || !bytes.is_multiple_of(512) || bytes > DISK_MAX_BYTES {
        return Err(said!("{what} cannot be a disk: {bytes} bytes; it needs whole sectors of 512 bytes and at most {max} bytes", what = what.into(), bytes, max = DISK_MAX_BYTES));
    }
    Ok(())
}

pub(crate) fn check_pass(bytes: u64) -> Result<(), Said> {
    check_disk(said!("the files of the compiler pass"), bytes)
}

/// The file `blocks` of the control disk: device and name of each.
fn blocks_for_guest(blocks: &[Block], with_pass: bool) -> String {
    let first = PASS_DEVICE + u8::from(with_pass);
    blocks.iter().zip(first..).map(|(b, letter)| format!("/dev/vd{} {}\n", char::from(letter), b.name)).collect()
}

/// The names of the files of the blocks in the folder of a job.
fn block_files(count: usize) -> impl Iterator<Item = String> {
    (1..=count).map(|n| format!("block{n}.squashfs"))
}

fn nul_join<I: IntoIterator<Item = S>, S: AsRef<str>>(items: I) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for s in items {
        let s = s.as_ref();
        if s.contains('\0') {
            return Err("NUL byte in build argument".to_string());
        }
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    }
    Ok(out)
}

fn is_valid_env_key(k: &str) -> bool {
    !k.is_empty()
        && !k.as_bytes()[0].is_ascii_digit()
        && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn dir_size(p: &Path) -> u64 {
    fn walk(p: &Path, acc: &mut u64) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                if let Ok(m) = e.path().symlink_metadata() {
                    if m.is_dir() {
                        walk(&e.path(), acc);
                    } else {
                        *acc += m.len();
                    }
                }
            }
        }
    }
    let mut acc = 0;
    walk(p, &mut acc);
    acc
}

fn run_ok(program: &str, args: &[&str], dir: &Path, what: &str) -> Result<(), String> {
    let out = run_with_timeout(program, args, &HashMap::new(), dir, 900)
        .map_err(|e| format!("{}: {}", what, e))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{} failed: {}", what, String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Absolute path of a system tool. Admin tools such as mkfs.ext4 live in
/// /usr/sbin, which is often missing from a service user's PATH.
fn system_tool(name: &str) -> String {
    for d in ["/usr/sbin", "/sbin", "/usr/bin", "/bin"] {
        let p = Path::new(d).join(name);
        if p.is_file() {
            return p.to_string_lossy().to_string();
        }
    }
    name.to_string()
}

fn make_ext4(image: &Path, content: &Path, size_bytes: u64, dir: &Path) -> Result<(), String> {
    let f = std::fs::File::create(image).map_err(|e| format!("create {}: {}", image.display(), e))?;
    f.set_len(size_bytes).map_err(|e| format!("size {}: {}", image.display(), e))?;
    drop(f);
    let img = image.to_string_lossy().to_string();
    let src = content.to_string_lossy().to_string();
    run_ok(&system_tool("mkfs.ext4"), &["-q", "-F", "-O", "^has_journal", "-d", &src, &img], dir, "mkfs.ext4")
}

/// Copies a directory tree, preserving symlinks as symlinks (they only
/// matter inside the guest) and never following them.
fn copy_tree(from: &Path, to: &Path, dir: &Path) -> Result<(), String> {
    let f = format!("{}/.", from.to_string_lossy());
    let t = to.to_string_lossy().to_string();
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    run_ok(&system_tool("cp"), &["-a", "--no-dereference", "--", &f, &t], dir, "copy input tree")
}

/// Runs one build in a microVM and returns the validated outputs.
pub fn run_build(cfg: &Config, b: &VmBuild) -> Result<VmResult, String> {
    if cfg.mode == Mode::HostUnsafeDev {
        return Err("run_build called in host mode".to_string());
    }
    #[cfg(test)]
    if crate::plan_tests::capture::guest(b) {
        return Err("recorded, not started".to_string());
    }
    in_folders(cfg, b.job_id, |job_dir, work| run_build_inner(cfg, b, job_dir, work))
}

/// `run` with fresh folders for the machine `id`: that of its disks, which is
/// gone afterwards, and `<id>.work`, which is the caller's to remove.
fn in_folders(cfg: &Config, id: &str, run: impl FnOnce(&Path, &Path) -> Result<VmResult, String>) -> Result<VmResult, String> {
    let job_dir = cfg.jobs_dir.join(id);
    let work = job_dir.with_extension("work");
    for d in [&job_dir, &work] {
        if d.exists() {
            std::fs::remove_dir_all(d).map_err(|e| format!("cleanup {}: {}", d.display(), e))?;
        }
    }
    std::fs::create_dir_all(&job_dir).map_err(|e| format!("create job dir: {}", e))?;
    let result = run(&job_dir, &work);
    // Images are large; outputs were already extracted into `work/out`.
    for f in ["vmlinux", "rootfs.squashfs", "pass.squashfs", "ctl.img", "in.img", "out.img", "vm.json", "cancel"] {
        std::fs::remove_file(job_dir.join(f)).ok();
    }
    for f in block_files(crate::blocks::MAX) {
        std::fs::remove_file(job_dir.join(f)).ok();
    }
    std::fs::remove_dir(&job_dir).ok();
    result.map(|mut r| {
        r.out_dir = work.join("out");
        r
    })
}

/// The files that a scanner reads, and what it is asked about them.
pub struct VmScan<'a> {
    pub id: &'a str,
    /// Put into the machine as [`GUEST_FILES`]`/0`, `/1`, ...
    pub files: Vec<PathBuf>,
    pub request: &'a schema::scan::Scan,
    pub timeout_secs: u64,
}

/// Where a scanner finds the files.
pub const GUEST_FILES: &str = "/run/in/files";

/// Runs the program of a scanner in a machine of its own: it gets the finished
/// files and the request, nothing of the project and no build tools. Nothing of
/// it goes to the live view, which shows the build.
pub fn run_scan(cfg: &Config, scanner: &PluginImage, s: &VmScan) -> Result<VmResult, String> {
    let entry = scanner.entry.as_deref().ok_or("internal error: a scanner without a program")?;
    let cfg = Config { rootfs: PathBuf::new(), plugin: Some(scanner.clone()), entry: Some(entry.to_string()), pass: None, blocks: Vec::new(), scanning: Scanning::default(), ..cfg.clone() };
    in_folders(&cfg, s.id, |job_dir, work| {
        let (ctl, input) = (work.join("ctl"), work.join("in"));
        let files = input.join("files");
        for d in [&ctl, &files] {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let request = serde_json::to_vec(s.request).map_err(|e| e.to_string())?;
        if request.len() > protocol::MAX_BYTES {
            return Err(format!("the request to the scanner is larger than {} bytes", protocol::MAX_BYTES));
        }
        for (name, data) in [("init.sh", GUEST_INIT.as_bytes()), ("request.json", &request), ("cmd", format!("exec {entry} scan").as_bytes())] {
            std::fs::write(ctl.join(name), data).map_err(|e| format!("write {name}: {e}"))?;
        }
        let bytes: u64 = s.files.iter().map(|f| std::fs::symlink_metadata(f).map_or(0, |m| m.len())).sum();
        // A copy at most, the input disk and what comes back.
        crate::room::Limits::from_env().room(&cfg.jobs_dir, bytes * 2 + scanner.bytes + (1 << 30)).map_err(|e| format!("{}: {}", crate::room::CODE_SERVER, e))?;
        for (n, from) in s.files.iter().enumerate() {
            let to = files.join(n.to_string());
            if std::fs::hard_link(from, &to).is_err() {
                std::fs::copy(from, &to).map_err(|e| format!("copy a file for the scanner: {e}"))?;
            }
        }
        let m = Machine { id: s.id, job_dir, work, timeout: s.timeout_secs.min(HELPER_MAX_TIMEOUT), live: false, pass: None };
        boot(&cfg, &m, &ctl, &input, bytes * 2 + (256 << 20) + ((s.files.len() as u64) << 14))
    })
}

fn run_build_inner(cfg: &Config, b: &VmBuild, job_dir: &Path, work: &Path) -> Result<VmResult, String> {
    // 1. Control disk: init, build script and NUL-separated inputs.
    let ctl = work.join("ctl");
    std::fs::create_dir_all(&ctl).map_err(|e| e.to_string())?;
    let write = |name: &str, data: &[u8]| -> Result<(), String> {
        std::fs::write(ctl.join(name), data).map_err(|e| format!("write {}: {}", name, e))
    };
    write("init.sh", GUEST_INIT.as_bytes())?;
    // Only a build with SWARog has the disk.
    let swarog = b.env.get("KOVAL_SWAROG").is_some_and(|v| v == "1");
    let pass = cfg.pass.as_ref().filter(|_| swarog);
    if let Some(p) = pass {
        check_pass(p.bytes())?;
        write("pass", p.folder.as_bytes())?;
    }
    if !cfg.blocks.is_empty() {
        write("blocks", blocks_for_guest(&cfg.blocks, pass.is_some()).as_bytes())?;
    }
    // The program of a plugin gets the request; the server's script the same as
    // separate files.
    let entry = cfg.entry.as_deref();
    match (entry, &b.request) {
        (None, _) => {
            let script = match b.guest {
                Guest::Rust => GUEST_BUILD_RUST,
                Guest::C => GUEST_BUILD_C,
            };
            write("build.sh", script.as_bytes())?;
        }
        (Some(_), None) => return Err("internal error: a build with a plugin has no request".to_string()),
        (Some(_), Some(request)) => {
            for (k, v) in &request.env {
                if !is_valid_env_key(k) || v.contains('\0') {
                    return Err(format!("invalid environment variable: {k:?}"));
                }
            }
            let request = serde_json::to_vec(request).map_err(|e| e.to_string())?;
            if request.len() > protocol::MAX_BYTES {
                return Err(format!("the request to the plugin is larger than {} bytes", protocol::MAX_BYTES));
            }
            write("request.json", &request)?;
        }
    }
    write("cmd", &guest_cmd(entry, b.time_travel.is_some(), b.ext_link.is_some()))?;
    if let Some(x) = b.ext_link {
        if b.guest != Guest::C {
            return Err("SWARog Ext link rules apply to C/C++ builds only".to_string());
        }
        write("ext-link.sh", GUEST_EXT_LINK.as_bytes())?;
        for (name, data) in x.ctl_files() {
            write(&name, &data)?;
        }
    }
    if let Some(tt) = b.time_travel {
        write("time-travel.sh", GUEST_TIME_TRAVEL.as_bytes())?;
        write("tt-spec", &nul_join(tt.guest_spec())?)?;
        write("tt-run", &nul_join(&tt.run)?)?;
    }
    let mut env_lines = Vec::new();
    let mut keys: Vec<&String> = b.env.keys().collect();
    keys.sort();
    for k in keys {
        if !is_valid_env_key(k) {
            return Err(format!("invalid environment variable name: {:?}", k));
        }
        env_lines.push(format!("{}={}", k, b.env[k]));
    }
    // The server's own script for link rules reads the environment too. And the
    // wrapper of a compiler takes SWARog's settings from here only, where the
    // project's build scripts cannot write.
    if entry.is_none() || b.ext_link.is_some() || swarog {
        write("env", &nul_join(&env_lines)?)?;
    }
    if entry.is_none() {
        write("args", &nul_join(b.cargo_args)?)?;
        let (mode, name) = match &b.collect {
            Collect::Single(n) => ("single", n.as_str()),
            Collect::Multi => ("multi", ""),
        };
        write("collect", &nul_join([mode, name, b.target.unwrap_or("")])?)?;
    }

    // 2. Input disk: src/, vendor/, meta/ with headroom for target/.
    let input = work.join("in");
    // The copy, the input disk with its headroom and the output disk: the
    // guest may fill both disks.
    let needed = (dir_size(b.src) + b.vendor.map_or(0, dir_size) + b.fetched.map_or(0, dir_size)) * 3 + 7 * 1024 * 1024 * 1024 + cfg.plugin.as_ref().map_or(0, |p| p.bytes) + pass.map_or(0, Pass::bytes) + cfg.blocks.iter().map(|b| b.bytes).sum::<u64>();
    crate::room::Limits::from_env().room(&cfg.jobs_dir, needed).map_err(|e| format!("{}: {}", crate::room::CODE_SERVER, e))?;
    copy_tree(b.src, &input.join("src"), work)?;
    if let Some(v) = b.vendor {
        copy_tree(v, &input.join("vendor"), work)?;
    }
    if let Some(f) = b.fetched {
        copy_tree(f, &input.join("fetched"), work)?;
    }
    let meta = input.join("meta");
    std::fs::create_dir_all(&meta).map_err(|e| e.to_string())?;
    for (name, path) in &b.meta_files {
        if name.contains('/') || name.starts_with('.') {
            return Err(format!("invalid meta file name: {}", name));
        }
        std::fs::copy(path, meta.join(name)).map_err(|e| format!("copy {}: {}", name, e))?;
    }
    let input_size = dir_size(&input) * 2 + 6 * 1024 * 1024 * 1024;
    let timeout = launch_timeout(b.timeout_secs, b.time_travel, b.ext_link.is_some());
    boot(cfg, &Machine { id: b.job_id, job_dir, work, timeout, live: true, pass }, &ctl, &input, input_size)
}

/// One start of a machine.
struct Machine<'a> {
    id: &'a str,
    /// The folder of its disks.
    job_dir: &'a Path,
    work: &'a Path,
    timeout: u64,
    /// Whether its console goes to the live view of the job.
    live: bool,
    pass: Option<&'a Pass>,
}

impl Machine<'_> {
    fn console(&self) -> StdoutSink {
        if self.live { console_sink() } else { Box::new(|_: &[u8]| {}) }
    }
}

/// Makes the disks from the folders `ctl` and `input` (which is then gone),
/// starts the machine and reads what comes back.
fn boot(cfg: &Config, m: &Machine, ctl: &Path, input: &Path, input_size: u64) -> Result<VmResult, String> {
    let (job_dir, work) = (m.job_dir, m.work);
    make_ext4(&job_dir.join("ctl.img"), ctl, 16 * 1024 * 1024, work)?;
    make_ext4(&job_dir.join("in.img"), input, input_size, work)?;
    std::fs::remove_dir_all(input).ok();
    let out_img = job_dir.join("out.img");
    std::fs::File::create(&out_img)
        .and_then(|f| f.set_len(1024 * 1024 * 1024))
        .map_err(|e| format!("create out.img: {}", e))?;

    // 3. Kernel and root filesystem: hard links when possible. A plugin's
    // image is copied and compared at every start.
    let mut linked = vec![(&cfg.kernel, "vmlinux")];
    match &cfg.plugin {
        Some(p) => p.copy(&job_dir.join("rootfs.squashfs"))?,
        None => linked.push((&cfg.rootfs, "rootfs.squashfs")),
    }
    if let Some(p) = m.pass {
        p.copy(&job_dir.join("pass.squashfs"))?;
    }
    for (b, name) in cfg.blocks.iter().zip(block_files(cfg.blocks.len())) {
        b.copy(&job_dir.join(name))?;
    }
    for (src, name) in linked {
        let dst = job_dir.join(name);
        if std::fs::hard_link(src, &dst).is_err() {
            std::fs::copy(src, &dst).map_err(|e| format!("copy {}: {}", name, e))?;
        }
    }

    // 4. Boot.
    match cfg.mode {
        Mode::Jail => launch_jail(cfg, m)?,
        Mode::DirectDev => launch_direct(cfg, m)?,
        Mode::HostUnsafeDev => unreachable!(),
    }

    // 5. Extract strictly.
    let out = work.join("out");
    let meta_out = work.join("meta");
    let extractor = work.join("extract-output.py");
    std::fs::write(&extractor, EXTRACTOR).map_err(|e| e.to_string())?;
    let args = [
        "-I".to_string(),
        extractor.to_string_lossy().to_string(),
        out_img.to_string_lossy().to_string(),
        out.to_string_lossy().to_string(),
        meta_out.to_string_lossy().to_string(),
    ];
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let ex = run_with_timeout(&system_tool("python3"), &refs, &HashMap::new(), work, 600).map_err(|e| format!("extractor: {}", e))?;
    if !ex.status.success() {
        return Err(format!(
            "build output rejected: {}",
            String::from_utf8_lossy(&ex.stderr).trim()
        ));
    }
    let guest_exit = std::fs::read_to_string(meta_out.join("exit_code"))
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok());
    let guest_log = std::fs::File::open(meta_out.join("log"))
        .and_then(|f| {
            let mut b = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(f, 4 << 20), &mut b)?;
            Ok(b)
        })
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default();
    let answer = cfg.entry.as_ref().and_then(|_| {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(out.join(protocol::ANSWER_FILE)).ok()?;
        let mut said = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, protocol::MAX_BYTES as u64 + 1), &mut said).ok()?;
        Answer::parse(&said)
    });
    // It is no part of the result.
    std::fs::remove_file(out.join(protocol::ANSWER_FILE)).ok();
    Ok(VmResult { out_dir: out, guest_exit, guest_log, answer })
}

fn launch_jail(cfg: &Config, machine: &Machine) -> Result<(), String> {
    let (job_id, job_dir, timeout) = (machine.id, machine.job_dir, machine.timeout);
    let helper = cfg.helper.to_string_lossy().to_string();
    let t = timeout.to_string();
    let v = cfg.vcpus.to_string();
    let m = cfg.mem_mib.to_string();
    // The helper enforces `timeout` itself; we wait a little longer. We may
    // not signal sudo or the helper (they run as root), so a cancel (or our
    // own timeout) creates the file `cancel` in the job directory. The
    // helper's supervisor loop looks for it every 0.5 s and then stops the VM
    // exactly as on a timeout.
    let cancel_file = job_dir.join("cancel");
    let on_stop: StopHook = Box::new(move || {
        std::fs::write(&cancel_file, b"").ok();
    });
    let mut args = vec!["-n", helper.as_str(), "run", job_id, &t, &v, &m];
    if machine.pass.is_some() {
        args.push("pass");
    }
    let blocks = format!("blocks={}", cfg.blocks.len());
    if !cfg.blocks.is_empty() {
        args.push(&blocks);
    }
    // The helper passes the VM's console (serial port) through its stdout.
    let out = run_with_timeout_ex(&system_tool("sudo"), &args, &HashMap::new(), &cfg.jobs_dir, timeout + 120, Some(machine.console()), Some(on_stop));
    flush_console();
    let out = out.map_err(|e| format!("sandbox helper: {}", e))?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(11) => Err(format!("build timed out after {} s", timeout)),
        code => {
            let said = String::from_utf8_lossy(&out.stderr);
            if machine.pass.is_some() && knows_no(code, &said, "[pass]") {
                return Err("the installed koval-jail is older than this server and cannot give a build the disk of the plugin swarog; its administrator: core/sandbox/setup-host.sh".to_string());
            }
            if !cfg.blocks.is_empty() && knows_no(code, &said, "[blocks=") {
                return Err("the installed koval-jail is older than this server and cannot give a build blocks; its administrator: core/sandbox/setup-host.sh".to_string());
            }
            Err(format!("sandbox helper failed ({}): {}", out.status, said.trim()))
        }
    }
}

/// Whether the helper refused a word because it is older than it: its usage
/// does not name it. The same exit status has other causes.
fn knows_no(code: Option<i32>, said: &str, word: &str) -> bool {
    code == Some(2) && said.contains("usage: koval-jail run") && !said.contains(word)
}

fn launch_direct(cfg: &Config, machine: &Machine) -> Result<(), String> {
    let (job_dir, timeout) = (machine.job_dir, machine.timeout);
    tracing::warn!("KOVAL_SANDBOX=direct-dev runs Firecracker without the jailer; development use only");
    let p = |n: &str| job_dir.join(n).to_string_lossy().to_string();
    let mut vm = serde_json::json!({
        "boot-source": {"kernel_image_path": p("vmlinux"), "boot_args": BOOT_ARGS},
        "drives": [
            {"drive_id": "rootfs", "path_on_host": p("rootfs.squashfs"), "is_root_device": true, "is_read_only": true},
            {"drive_id": "ctl", "path_on_host": p("ctl.img"), "is_root_device": false, "is_read_only": true},
            {"drive_id": "input", "path_on_host": p("in.img"), "is_root_device": false, "is_read_only": false},
            {"drive_id": "output", "path_on_host": p("out.img"), "is_root_device": false, "is_read_only": false}
        ],
        "machine-config": {"vcpu_count": cfg.vcpus, "mem_size_mib": cfg.mem_mib, "smt": false}
    });
    // The same order as in `koval-jail`.
    let more = machine.pass.map(|_| "pass.squashfs".to_string()).into_iter().chain(block_files(cfg.blocks.len()));
    if let Some(drives) = vm["drives"].as_array_mut() {
        drives.extend(more.map(|file| serde_json::json!({"drive_id": file.trim_end_matches(".squashfs"), "path_on_host": p(&file), "is_root_device": false, "is_read_only": true})));
    }
    let cfg_path = job_dir.join("vm.json");
    std::fs::write(&cfg_path, vm.to_string()).map_err(|e| e.to_string())?;
    let fc = cfg.firecracker.to_string_lossy().to_string();
    let cp = cfg_path.to_string_lossy().to_string();
    // Its own messages come on the same stream as the console: the end is kept for the error.
    let end = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (mut console, kept) = (machine.console(), end.clone());
    let sink: StdoutSink = Box::new(move |b: &[u8]| {
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.extend_from_slice(b);
        let more = kept.len().saturating_sub(1000);
        kept.drain(..more);
        console(b)
    });
    let run = run_with_timeout_ex(&fc, &["--no-api", "--config-file", &cp, "--level", "Error"], &HashMap::new(), job_dir, timeout, Some(sink), None);
    flush_console();
    match run {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let said = [&out.stderr[..], &end.lock().unwrap_or_else(|e| e.into_inner())[..]].concat();
            let said: String = String::from_utf8_lossy(&said).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            Err(format!("firecracker exited with {}: {}", out.status, said.trim()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Err(format!("build timed out after {} s", timeout)),
        Err(e) if e.kind() == crate::worker::CANCELLED_KIND => Err("build cancelled".to_string()),
        Err(e) => Err(format!("firecracker: {}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exit status 2 alone does not say that the helper is old.
    #[test]
    fn an_old_helper_is_told_apart() {
        let source = include_str!("../../../sandbox/koval-jail");
        let today = source.lines().find_map(|l| l.strip_prefix("usage() { echo \"")?.split('"').next()).expect("its usage");
        for (word, in_usage) in [("[pass]", " [pass]"), ("[blocks=", " [blocks=<1-8>]")] {
            assert!(!knows_no(Some(2), today, word), "{today}");
            let old = today.replace(in_usage, "");
            assert!(old != today && knows_no(Some(2), &old, word));
            assert!(!knows_no(Some(13), &old, word) && !knows_no(Some(2), "sudo: a password is required", word));
        }
    }

    /// `guest-build-c.sh` on a plain Makefile without a VM, with this
    /// machine's make and cc: the project's own `LDFLAGS`, however it assigns
    /// them, stays in front of Koval's link flags.
    #[test]
    fn test_make_keeps_the_projects_ldflags() {
        let have = |p: &str| std::process::Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success());
        if !have("make") || !have("gcc") {
            eprintln!("skipped: no make or gcc");
            return;
        }
        // --defsym: visible in the program only if it reached the link.
        const KOVAL: &str = "-Wl,--defsym=koval_marker=0x42 -Wl,-rpath,$ORIGIN/koval";
        // (name, LDFLAGS lines of the Makefile, LDFLAGS as make sees them without Koval's)
        let cases = [
            ("recursive", "LDFLAGS = -lm", "-lm"),
            ("simple", "LDFLAGS := -lm -Wl,-rpath,$$ORIGIN", "-lm -Wl,-rpath,$ORIGIN"),
            ("append", "LDFLAGS += -lm", "-lm"),
            ("if-unset", "LDFLAGS ?= -lm", "-lm"),
            ("reference", "LDFLAGS = $(LIBS)\nLIBS = -lm -Wl,-O1", "-lm -Wl,-O1"),
            ("override", "override LDFLAGS += -lm", "-lm"),
            ("none", "", ""),
        ];
        for (name, lines, project) in cases {
            for koval in [KOVAL, ""] {
                let root = std::env::temp_dir().join(format!("koval_make_{}_{}", name, uuid::Uuid::new_v4()));
                let (ctl, src, out) = (root.join("ctl"), root.join("in/src"), root.join("out"));
                for d in [&ctl, &src, &out] {
                    std::fs::create_dir_all(d).unwrap();
                }
                // sqrt of a volatile: the link fails without -lm.
                let lm = if lines.is_empty() { "-lm" } else { "" };
                std::fs::write(src.join("main.c"), "#include <math.h>\nvolatile double x = 2; int main(void) { return sqrt(x) > 9; }\n").unwrap();
                std::fs::write(
                    src.join("Makefile"),
                    format!("{}\napp: main.c\n\t$(CC) -O0 -fno-builtin -o $@ main.c $(LDFLAGS) {}\n\tprintf '%s' '$(LDFLAGS)' > ldflags.txt\n", lines, lm),
                )
                .unwrap();
                let env = if koval.is_empty() { "CC=gcc\0".to_string() } else { format!("CC=gcc\0LDFLAGS={}\0KOVAL_LDFLAGS={}\0", koval, koval) };
                std::fs::write(ctl.join("env"), env).unwrap();
                std::fs::write(ctl.join("args"), "make\0").unwrap();
                std::fs::write(ctl.join("collect"), "multi\0\0\0").unwrap();
                let script = GUEST_BUILD_C.replace("/run/", &format!("{}/", root.display())).replace("/etc/profile.d/", "/nonexistent/");
                std::fs::write(root.join("build.sh"), script).unwrap();
                let o = std::process::Command::new("bash")
                    .arg(root.join("build.sh"))
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .env("OUT", &out)
                    .output()
                    .unwrap();
                let log = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                // Without Koval's flags nothing changes: make runs as before.
                assert!(o.status.success(), "{} {:?}: {}", name, koval, log);
                let seen = std::fs::read_to_string(src.join("ldflags.txt")).unwrap();
                let want = match (project, koval) {
                    (p, "") => p.to_string(),
                    ("", k) => k.to_string(),
                    (p, k) => format!("{} {}", p, k),
                };
                // `override ... +=` appends after the command line.
                let want = if name == "override" && !koval.is_empty() { format!("{} {}", koval, project) } else { want };
                assert_eq!(seen.split_whitespace().collect::<Vec<_>>(), want.split_whitespace().collect::<Vec<_>>(), "{} {:?}: {}", name, koval, log);
                let bin = std::fs::read(out.join("app")).unwrap();
                let has = |w: &[u8]| bin.windows(w.len()).any(|x| x == w);
                assert_eq!(has(b"koval_marker"), !koval.is_empty(), "{} {:?}", name, koval);
                assert!(!log.contains("cannot read the Makefile"), "{}", log);
                std::fs::remove_dir_all(&root).ok();
            }
        }
    }

    /// `guest-build-c.sh` without a VM on a Makefile that installs a program,
    /// a shared and a static library with their links, a header and a
    /// pkg-config file; then the host's packaging of what it returned.
    #[test]
    fn test_libraries_are_collected_and_packed() {
        let have = |p: &str| std::process::Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success());
        if !have("make") || !have("gcc") || !have("readelf") {
            eprintln!("skipped: no make, gcc or readelf");
            return;
        }
        let makefile = "\
all: prog libfoo.a
libfoo.so.1.0: foo.c
\t$(CC) -O2 -fPIC -shared -Wl,-soname,libfoo.so.1 -o $@ foo.c
libfoo.a: foo.c
\t$(CC) -O2 -c -o foo.o foo.c && ar crs $@ foo.o
prog: main.c libfoo.so.1.0
\t$(CC) -O2 -o $@ main.c ./libfoo.so.1.0
D = $(DESTDIR)$(PREFIX)
install: all
\tmkdir -p $(D)/bin $(D)/lib/pkgconfig $(D)/include/foo $(D)/share/doc
\tcp prog $(D)/bin/
\tcp libfoo.so.1.0 libfoo.a $(D)/lib/
\tln -s libfoo.so.1.0 $(D)/lib/libfoo.so.1
\tln -s $(PREFIX)/lib/libfoo.so.1 $(D)/lib/libfoo.so
\tln -s /etc/hostname $(D)/include/outside.h
\tcp foo.h $(D)/include/foo/
\tprintf 'prefix=/usr\\nName: foo\\nVersion: 1\\nDescription: f\\nLibs: -lfoo\\n' > $(D)/lib/pkgconfig/foo.pc
\techo no > $(D)/share/doc/x
";
        for (mode, want) in [
            ("multi\0\0\0", "include/foo/foo.h lib/libfoo.a lib/libfoo.so lib/libfoo.so.1 lib/libfoo.so.1.0 lib/pkgconfig/foo.pc prog"),
            ("single\0prog\0\0", "lib/libfoo.so.1 lib/libfoo.so.1.0 prog"),
        ] {
            let root = std::env::temp_dir().join(format!("koval_libs_{}", uuid::Uuid::new_v4()));
            let (ctl, src, out) = (root.join("ctl"), root.join("in/src"), root.join("out"));
            for d in [&ctl, &src, &out] {
                std::fs::create_dir_all(d).unwrap();
            }
            std::fs::write(src.join("Makefile"), makefile).unwrap();
            std::fs::write(src.join("foo.h"), "int foo(void);\n").unwrap();
            std::fs::write(src.join("foo.c"), "int foo(void) { return 7; }\n").unwrap();
            std::fs::write(src.join("main.c"), "int foo(void); int main(void) { return foo() != 7; }\n").unwrap();
            std::fs::write(ctl.join("env"), "CC=gcc\0").unwrap();
            std::fs::write(ctl.join("args"), "make\0").unwrap();
            std::fs::write(ctl.join("collect"), mode).unwrap();
            let script = GUEST_BUILD_C.replace("/run/", &format!("{}/", root.display())).replace("/etc/profile.d/", "/nonexistent/");
            std::fs::write(root.join("build.sh"), script).unwrap();
            let o = std::process::Command::new("bash").arg(root.join("build.sh")).env_clear().env("PATH", "/usr/bin:/bin").env("OUT", &out).output().unwrap();
            assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            let archive = crate::worker::package_outputs(&out, &root.join("a.tar.gz")).unwrap();
            let unpacked = root.join("x");
            std::fs::create_dir_all(&unpacked).unwrap();
            assert!(std::process::Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&unpacked).status().unwrap().success());
            let list = std::process::Command::new("tar").arg("-tzf").arg(&archive).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&list.stdout).split_whitespace().collect::<Vec<_>>().join(" "), want, "{:?}", mode);
            // The unpacked program runs with the unpacked library.
            let run = std::process::Command::new(unpacked.join("prog")).env_clear().env("LD_LIBRARY_PATH", unpacked.join("lib")).status().unwrap();
            assert!(run.success(), "{:?}", mode);
            std::fs::remove_dir_all(&root).ok();
        }
    }

    /// `configure` and `make` arguments of a request reach the build as words
    /// of their own: options to `configure`, variables to every `make` call,
    /// goals to the one that builds.
    #[test]
    fn test_configure_and_make_arguments_reach_the_build() {
        let have = |p: &str| std::process::Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success());
        if !have("make") || !have("gcc") {
            eprintln!("skipped: no make or gcc");
            return;
        }
        let makefile = "\
NAME = none
default:
\tfalse
extra: main.c
\t$(CC) -o $(NAME) main.c
install:
\tmkdir -p $(DESTDIR)$(PREFIX)/bin && cp $(NAME) $(DESTDIR)$(PREFIX)/bin/
";
        let configure = "#!/bin/sh
printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/seen\"
{ echo \"PREFIX=/usr\"; cat \"$(dirname \"$0\")/Makefile.in\" | sed \"s|main.c|$(dirname \"$0\")/main.c|g\"; } > Makefile
";
        let a = crate::options::Arguments {
            make: vec!["NAME=prog".into(), "extra".into()],
            ..Default::default()
        };
        for system in ["make", "autotools"] {
            let root = std::env::temp_dir().join(format!("koval_args_{}", uuid::Uuid::new_v4()));
            let (ctl, src, out) = (root.join("ctl"), root.join("in/src"), root.join("out"));
            for d in [&ctl, &src, &out] {
                std::fs::create_dir_all(d).unwrap();
            }
            std::fs::write(src.join("main.c"), "int main(void) { return 0; }\n").unwrap();
            let mut a = a.clone();
            if system == "autotools" {
                a.configure = vec!["--enable-x=a,b".into(), "auto".into()];
                std::fs::write(src.join("Makefile.in"), makefile).unwrap();
                std::fs::write(src.join("configure"), configure).unwrap();
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(src.join("configure"), std::fs::Permissions::from_mode(0o755)).unwrap();
            } else {
                std::fs::write(src.join("Makefile"), makefile).unwrap();
            }
            let mut args = vec![system.to_string()];
            args.extend(crate::worker::guest_arguments(&[], &a));
            std::fs::write(ctl.join("env"), "CC=gcc\0").unwrap();
            std::fs::write(ctl.join("args"), args.iter().flat_map(|a| [a.as_str(), "\0"]).collect::<String>()).unwrap();
            std::fs::write(ctl.join("collect"), "single\0prog\0\0").unwrap();
            let script = GUEST_BUILD_C.replace("/run/", &format!("{}/", root.display())).replace("/etc/profile.d/", "/nonexistent/");
            std::fs::write(root.join("build.sh"), script).unwrap();
            let o = std::process::Command::new("bash").arg(root.join("build.sh")).env_clear().env("PATH", "/usr/bin:/bin").env("OUT", &out).output().unwrap();
            assert!(o.status.success(), "{}: {}{}", system, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            assert!(out.join("prog").is_file(), "{}", system);
            if system == "autotools" {
                assert_eq!(std::fs::read_to_string(src.join("seen")).unwrap(), "--prefix=/usr\n--enable-x=a,b\nauto\n");
            }
            std::fs::remove_dir_all(&root).ok();
        }
    }

    #[test]
    fn test_mode_parsing_defaults_to_jail() {
        assert_eq!(mode_from(None).unwrap(), Mode::Jail);
        assert_eq!(mode_from(Some("")).unwrap(), Mode::Jail);
        assert_eq!(mode_from(Some("firecracker")).unwrap(), Mode::Jail);
        assert_eq!(mode_from(Some("direct-dev")).unwrap(), Mode::DirectDev);
        assert_eq!(mode_from(Some("host-unsafe-dev")).unwrap(), Mode::HostUnsafeDev);
        assert!(mode_from(Some("host")).is_err());
    }

    #[test]
    fn test_config_fails_closed_without_images() {
        let none = |_: &str| None;
        let err = Config::from_lookup(none).unwrap_err();
        assert!(err.contains("sandbox not configured"), "{}", err);

        let direct = |k: &str| (k == "KOVAL_SANDBOX").then(|| "direct-dev".to_string());
        assert!(Config::from_lookup(direct).is_err(), "direct-dev also needs images");

        let host = |k: &str| (k == "KOVAL_SANDBOX").then(|| "host-unsafe-dev".to_string());
        assert_eq!(Config::from_lookup(host).unwrap().mode, Mode::HostUnsafeDev);

        let typo = |k: &str| (k == "KOVAL_SANDBOX").then(|| "off".to_string());
        assert!(Config::from_lookup(typo).is_err(), "unknown modes are refused, not treated as host");
    }

    #[test]
    fn test_rootfs_per_backend() {
        let dir = std::env::temp_dir().join(format!("koval_rootfs_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["k", "r", "c"] {
            std::fs::write(dir.join(n), n).unwrap();
        }
        let p = |n: &str| dir.join(n).to_string_lossy().to_string();
        let with_c = |k: &str| match k {
            "KOVAL_FC_KERNEL" => Some(p("k")),
            "KOVAL_FC_ROOTFS" => Some(p("r")),
            "KOVAL_FC_ROOTFS_C" => Some(p("c")),
            _ => None,
        };
        let cfg = Config::from_lookup(with_c).unwrap();
        assert_eq!(cfg.for_backend("rust").unwrap().rootfs, dir.join("r"));
        assert_eq!(cfg.for_backend("c").unwrap().rootfs, dir.join("c"));
        let without_c = |k: &str| if k == "KOVAL_FC_ROOTFS_C" { None } else { with_c(k) };
        let cfg = Config::from_lookup(without_c).unwrap();
        assert!(cfg.for_backend("rust").is_ok());
        assert!(cfg.for_backend("c").unwrap_err().contains("KOVAL_FC_ROOTFS_C"));
        let without_rust = |k: &str| if k == "KOVAL_FC_ROOTFS" { None } else { with_c(k) };
        let cfg = Config::from_lookup(without_rust).unwrap();
        assert!(cfg.for_backend("c").is_ok());
        assert!(cfg.for_backend("rust").unwrap_err().contains("KOVAL_FC_ROOTFS"));
        for var in ["KOVAL_FC_ROOTFS", "KOVAL_FC_ROOTFS_C", "KOVAL_FC_KERNEL"] {
            let missing = |k: &str| if k == var { Some(p("nope")) } else { with_c(k) };
            assert!(Config::from_lookup(missing).unwrap_err().contains(var));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_system_tool_finds_sbin_tools() {
        let p = system_tool("mkfs.ext4");
        assert!(p.starts_with('/'), "mkfs.ext4 must resolve to an absolute path, got {}", p);
    }

    #[test]
    fn test_launch_timeout_stays_within_the_jail_helper_limit() {
        let helper = include_str!("../../../sandbox/koval-jail");
        assert!(helper.lines().any(|l| l == format!("MAX_TIMEOUT={}", HELPER_MAX_TIMEOUT)));
        let parse = |t: &str| crate::timetravel::parse_policy(t).unwrap().unwrap();
        let small = parse("[time_travel]\nrun = [\"x\"]\n");
        let at: Vec<String> = (40..48).map(|y| format!("\"20{}-01-01T00:00:00Z\"", y)).collect();
        let big = parse(&format!("[time_travel]\nrun = [\"x\"]\nat = [{}]\ntimeout_secs = 600\n", at.join(",")));
        assert_eq!(launch_timeout(3600, None, false), 3600);
        assert_eq!(launch_timeout(5, None, false), 30);
        assert_eq!(launch_timeout(3600, Some(&small), false), 3600 + 3 * 75);
        assert_eq!(launch_timeout(3600, Some(&small), true), 3600 + 3 * 75 + crate::extlink::EXTRA_TIMEOUT_SECS);
        assert_eq!(launch_timeout(3600, None, true), 3600 + crate::extlink::EXTRA_TIMEOUT_SECS);
        assert_eq!(launch_timeout(3600, Some(&big), false), HELPER_MAX_TIMEOUT);
        assert_eq!(launch_timeout(9000, Some(&big), true), 9000);
    }

    #[test]
    fn test_guest_cmd_keeps_the_build_status() {
        assert_eq!(guest_cmd(None, false, false), b"exec /bin/bash /run/ctl/build.sh");
        let c = String::from_utf8_lossy(&guest_cmd(None, true, false)).to_string();
        assert!(c.starts_with("/bin/bash /run/ctl/build.sh || exit $?;"), "{}", c);
        assert!(c.ends_with("exit 0"), "{}", c);
        // Link rules: prepared before the build (a failure stops the run),
        // libraries listed after a successful build, before the time travel.
        let c = String::from_utf8_lossy(&guest_cmd(None, true, true)).to_string();
        assert_eq!(
            c,
            "/bin/bash /run/ctl/ext-link.sh prepare || exit $?; /bin/bash /run/ctl/build.sh || exit $?; \
             /bin/bash /run/ctl/ext-link.sh libs; /bin/bash /run/ctl/time-travel.sh; exit 0"
        );
    }

    /// The guest script with a fake `date` on PATH (no root, no VM): checks
    /// the result file, that each instant is set before its run, the argv
    /// passing without a shell, and the clock-error path. The real clock
    /// setting is covered by the Firecracker test in `worker.rs`.
    #[test]
    fn test_guest_time_travel_script_with_fake_clock() {
        let root = std::env::temp_dir().join(format!("koval_tt_guest_{}", uuid::Uuid::new_v4()));
        let (ctl, out, fakebin) = (root.join("ctl"), root.join("out"), root.join("fakebin"));
        for d in [&ctl, &out, &fakebin] {
            std::fs::create_dir_all(d).unwrap();
        }
        // Fake clock in a file; `date -s @N` sets it, refuses N = 4000000000.
        let clock = root.join("clock");
        std::fs::write(&clock, "1800000000").unwrap();
        let date = format!(
            "#!/bin/bash\nC={c}\nfor a in \"$@\"; do case \"$a\" in\n  @4000000000) [ \"$prev\" = -s ] && exit 1 ;;\n  @*) if [ \"$prev\" = -s ]; then echo \"${{a#@}}\" > $C; exit 0; fi; d=${{a#@}} ;;\nesac; prev=$a; done\ncase \"$*\" in *+%s*) cat $C ;; *) echo \"T${{d:-$(cat $C)}}\" ;; esac\n",
            c = clock.display()
        );
        std::fs::write(fakebin.join("date"), date).unwrap();
        // The program under test: prints the fake clock and its arguments,
        // fails when the clock is past 2^31 - 1.
        std::fs::write(
            out.join("prog"),
            format!("#!/bin/bash\nt=$(cat {c}); printf 'arg:%s\\n' \"$@\"; [ \"$t\" -le 2147483647 ]\n", c = clock.display()),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        for f in [fakebin.join("date"), out.join("prog")] {
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let p = crate::timetravel::parse_policy(
            "[time_travel]\nrun = [\"prog\", \"a b\", \"$(touch pwned)\"]\nat = [\"y2038\", \"y2038-after\", \"2096-10-02T07:06:40Z\"]\n",
        )
        .unwrap()
        .unwrap();
        std::fs::write(ctl.join("tt-spec"), nul_join(p.guest_spec()).unwrap()).unwrap();
        std::fs::write(ctl.join("tt-run"), nul_join(&p.run).unwrap()).unwrap();
        let script = GUEST_TIME_TRAVEL.replace("/run/ctl/", &format!("{}/", ctl.display())).replace(
            "TT=/run/in/koval-time-travel",
            &format!("TT={}/tt", root.display()),
        );
        let script_path = root.join("tt.sh");
        std::fs::write(&script_path, script).unwrap();
        let o = std::process::Command::new("bash")
            .arg(&script_path)
            .env("OUT", &out)
            .env("PATH", format!("{}:/usr/bin:/bin", fakebin.display()))
            .current_dir(&root)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&o.stdout).to_string();
        assert!(o.status.success(), "{}", log);
        let results = std::fs::read_to_string(out.join(".koval-time-travel/results")).unwrap();
        // 4000000000 (2096-10-02T07:06:40Z) cannot be set by the fake date.
        assert_eq!(results, "0 0\n1 0\n2 1\n3 clock-error\n", "{}", log);
        assert!(log.contains("arg:a b\narg:$(touch pwned)\n"), "{}", log);
        assert!(!root.join("tt/work-0/pwned").exists() && !root.join("pwned").exists());
        let rep = crate::timetravel::parse_results(&results, 4).unwrap();
        assert_eq!(rep[3], crate::timetravel::Reported::ClockError);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn test_nul_join_rejects_embedded_nul() {
        assert_eq!(nul_join(["a", "b c"]).unwrap(), b"a\0b c\0".to_vec());
        assert!(nul_join(["a\0b"]).is_err());
    }

    #[test]
    fn test_env_key_validation() {
        assert!(is_valid_env_key("RUSTFLAGS"));
        assert!(is_valid_env_key("CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER"));
        assert!(!is_valid_env_key(""));
        assert!(!is_valid_env_key("1A"));
        assert!(!is_valid_env_key("A=B"));
        assert!(!is_valid_env_key("A B"));
    }

    /// The supervisor loop of the real helper script, run without root
    /// around a plain `sleep`: the cancel file stops it with exit 12, a
    /// timeout still with 11, a normal end with 0.
    #[test]
    fn test_jail_helper_loop_stops_on_cancel_file() {
        let helper = include_str!("../../../sandbox/koval-jail");
        let from = helper.find("\nrc=0\nSECONDS=0\n").expect("loop start");
        let to = from + helper[from..].find("\nVM_PID=\"\"\n").expect("loop end");
        let body = &helper[from..to];
        let dir = std::env::temp_dir().join(format!("koval_loop_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |vm_secs: &str, timeout: &str| {
            // stop_vm needs root (cgroup.kill); here it only stops the stand-in VM and leaves a mark
            let script = format!("set -euo pipefail\nstop_vm() {{ kill -KILL $VM_PID 2>/dev/null || true; touch '{d}/stopped'; }}\nsleep {vm_secs} &\nVM_PID=$!\nJOB_DIR='{d}'; TIMEOUT={timeout}\n{body}\nkill -0 $VM_PID 2>/dev/null && exit 99\nexit $rc\n", d = dir.display());
            let start = std::time::Instant::now();
            let s = std::process::Command::new("bash").args(["-c", &script]).status().unwrap();
            (s.code(), start.elapsed())
        };
        assert_eq!(run("1", "20").0, Some(0));
        assert_eq!(run("20", "1").0, Some(11));
        assert!(dir.join("stopped").exists(), "a timeout goes through stop_vm");
        std::fs::remove_file(dir.join("stopped")).unwrap();
        let d = dir.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(1));
            std::fs::write(d.join("cancel"), b"").unwrap();
        });
        let (code, took) = run("20", "20");
        t.join().unwrap();
        assert_eq!(code, Some(12));
        assert!(dir.join("stopped").exists(), "cancel goes through stop_vm (cgroup.kill), not only the supervisor");
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_boot_args_match_jail_helper() {
        let helper = include_str!("../../../sandbox/koval-jail");
        let line = helper
            .lines()
            .find(|l| l.starts_with("BOOT_ARGS="))
            .expect("BOOT_ARGS in koval-jail");
        let value = line.trim_start_matches("BOOT_ARGS='").trim_end_matches('\'');
        assert_eq!(value, BOOT_ARGS.replace("\\\"", "\""));
    }

    /// Live console and cancel in a real microVM (direct mode, C image).
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS_C=<C image> KOVAL_FC_BIN=...
    /// (KOVAL_FC_ROOTFS must also point to an existing file.)
    #[test]
    fn test_direct_vm_live_log_and_cancel() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") || std::env::var("KOVAL_FC_ROOTFS_C").is_err() {
            eprintln!("skipped: set KOVAL_TEST_FC=1 and KOVAL_FC_ROOTFS_C to run");
            return;
        }
        use std::time::{Duration, Instant};
        let lookup = |k: &str| if k == "KOVAL_SANDBOX" { Some("direct-dev".to_string()) } else { std::env::var(k).ok() };
        let mut cfg = Config::from_lookup(lookup).expect("sandbox config").for_backend("c").unwrap();
        let root = std::env::temp_dir().join(format!("koval_fc_live_{}", uuid::Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("Makefile"),
            "all:\n\t@for i in 1 2 3 4 5 6 7 8; do printf 'tick %s \\033[31mred\\033[0m\\n' $$i; sleep 1; done\n\tcc -o hello hello.c\n",
        )
        .unwrap();
        std::fs::write(src.join("hello.c"), "#include <stdio.h>\nint main(void){puts(\"hi\");return 0;}\n").unwrap();
        let env = HashMap::new();
        let args = vec!["make".to_string()];
        fn build<'a>(job_id: &'a str, src: &'a Path, env: &'a HashMap<String, String>, args: &'a [String]) -> VmBuild<'a> {
            VmBuild {
                guest: Guest::C,
                job_id,
                src,
                vendor: None,
                fetched: None,
                meta_files: vec![],
                env,
                cargo_args: args,
                collect: Collect::Multi,
                target: None,
                timeout_secs: 300,
                time_travel: None,
                ext_link: None,
                request: None,
            }
        }

        // 1. Lines arrive while the VM runs, cleaned.
        let job = uuid::Uuid::new_v4().to_string();
        let reg = crate::live::register(&job);
        let l = reg.live().clone();
        let start = Instant::now();
        let watcher = std::thread::spawn(move || {
            for _ in 0..1200 {
                if l.read_after(0, 100, 1 << 20).lines.iter().any(|x| x.starts_with("tick 1")) {
                    return Some(start.elapsed());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            None
        });
        let res = run_build(&cfg, &build(&job, &src, &env, &args)).expect("vm build");
        let total = start.elapsed();
        let first = watcher.join().unwrap().expect("tick 1 seen live");
        assert_eq!(res.guest_exit, Some(0), "{}", res.guest_log);
        let lines = reg.live().read_after(0, 1000, 1 << 20).lines;
        eprintln!("live: first line after {first:?}, VM done after {total:?}; {} live lines: {lines:?}", lines.len());
        assert!(total - first > Duration::from_secs(5), "the first line came {first:?}, the VM ended at {total:?}");
        assert!(lines.contains(&"tick 8 red".to_string()), "{lines:?}");
        assert!(res.guest_log.contains("tick 8 \u{1b}[31mred"), "the stored log is the raw one");
        drop(reg);

        // 2. Cancel stops the VM through the timeout path.
        let job = uuid::Uuid::new_v4().to_string();
        let reg = crate::live::register(&job);
        let l = reg.live().clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            l.request_cancel()
        });
        let start = Instant::now();
        let r = run_build(&cfg, &build(&job, &src, &env, &args));
        let took = start.elapsed();
        assert_eq!(canceller.join().unwrap(), crate::live::CancelOutcome::Requested);
        let e = r.expect_err("cancelled build");
        eprintln!("cancel: run_build returned after {took:?}: {e}");
        assert!(e.contains("cancelled"), "{e}");
        assert!(took < Duration::from_secs(12), "took {took:?}");
        let ps = std::process::Command::new("pgrep").args(["-f", &job]).output().unwrap();
        assert!(ps.stdout.is_empty(), "no process of the job is left: {}", String::from_utf8_lossy(&ps.stdout));
        assert!(!cfg.jobs_dir.join(&job).exists(), "job directory removed");
        drop(reg);

        // 3. A burst (about 300 KB at once): the guest skips ahead and says
        // so, the build is not held up, the stored log is complete.
        std::fs::write(src.join("Makefile"), "all:\n\t@for i in $$(seq 1 10000); do echo burst line number $$i of it; done; sleep 2\n\tcc -o hello hello.c\n").unwrap();
        let job = uuid::Uuid::new_v4().to_string();
        let reg = crate::live::register(&job);
        let start = Instant::now();
        let res = run_build(&cfg, &build(&job, &src, &env, &args)).expect("burst build");
        let took = start.elapsed();
        let b = reg.live().read_after(0, 100_000, 1 << 24);
        let stored = root.join("stored.log");
        std::fs::write(&stored, &res.guest_log).unwrap();
        reg.live().compare_with_stored(&stored);
        eprintln!("burst: {} log bytes, {} live lines, VM done after {took:?}", res.guest_log.len(), b.lines.len());
        assert!(res.guest_log.contains("burst line number 10000 of it"));
        assert!(b.lines.iter().any(|l| l.contains("not shown in the live view")), "{:?}", b.lines.first());
        assert!(b.lines.iter().any(|l| l.starts_with("cc -o hello")), "the end of the log is shown");
        assert!(!reg.live().matches_stored());
        assert!(took < Duration::from_secs(8), "{took:?}");
        drop(reg);

        // 4. A log larger than the tmpfs of /run/meta (80 MB): the build
        // succeeds, and the beginning and the end of the log come back.
        std::fs::write(src.join("Makefile"), "all:\n\t@echo FIRST LINE; yes 0123456789012345678901234567890123456789012345678901234567890123456789012345678 | head -n 1000000; echo LAST LINE\n\tcc -o hello hello.c\n").unwrap();
        let job = uuid::Uuid::new_v4().to_string();
        let res = run_build(&cfg, &build(&job, &src, &env, &args)).expect("long log build");
        assert_eq!(res.guest_exit, Some(0));
        let log = &res.guest_log;
        eprintln!("long log: {} bytes kept", log.len());
        assert!(log.len() <= 4 * 1024 * 1024 - 4096, "{}", log.len());
        assert!(log.starts_with("FIRST LINE\n"));
        assert!(log.contains("LAST LINE\ncc -o hello"));
        assert!(log.contains("bytes cut from the middle of this log; it was 800"));
        assert!(res.out_dir.join("hello").is_file());
        std::fs::remove_dir_all(&root).ok();
    }

    /// End-to-end build in a real microVM (direct mode). Needs KVM and images:
    /// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS=<rust image> KOVAL_FC_BIN=...
    #[test]
    fn test_direct_vm_builds_hello_world() {
        if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
            eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
            return;
        }
        std::env::set_var("KOVAL_SANDBOX", "direct-dev");
        let mut cfg = Config::from_env().expect("sandbox config");
        let root = std::env::temp_dir().join(format!("koval_fc_test_{}", uuid::Uuid::new_v4()));
        cfg.jobs_dir = root.join("jobs");
        let src = root.join("src");
        std::fs::create_dir_all(src.join("src")).unwrap();
        std::fs::write(
            src.join("Cargo.toml"),
            "[package]\nname = \"hello\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(src.join("src/main.rs"), "fn main() { println!(\"hi\"); }\n").unwrap();
        let env: HashMap<String, String> = [("RUSTFLAGS".to_string(), "-C opt-level=3".to_string())].into();
        let args: Vec<String> = ["build", "--release", "--offline"].iter().map(|s| s.to_string()).collect();
        let tt = crate::timetravel::parse_policy("[time_travel]\nrun = [\"hello\"]\n").unwrap().unwrap();
        let job_id = uuid::Uuid::new_v4().to_string();
        let res = run_build(
            &cfg,
            &VmBuild {
                guest: Guest::Rust,
                job_id: &job_id,
                src: &src,
                vendor: None,
                fetched: None,
                meta_files: vec![],
                env: &env,
                cargo_args: &args,
                collect: Collect::Single("hello".to_string()),
                target: None,
                timeout_secs: 600,
                time_travel: Some(&tt),
                ext_link: None,
                request: None,
            },
        )
        .expect("vm build");
        assert_eq!(res.guest_exit, Some(0), "guest log: {}", res.guest_log);
        let report = crate::timetravel::report_from_outputs(&tt, &res.out_dir).expect("time-travel report");
        assert_eq!(report.verdict, "pass", "guest log: {}", res.guest_log);
        assert!(res.guest_log.contains("clock 2038-01-19T03:15:0"), "guest log: {}", res.guest_log);
        let bin = res.out_dir.join("hello");
        assert!(bin.is_file(), "binary returned");
        let run = std::process::Command::new(&bin).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&run.stdout), "hi\n");
        std::fs::remove_dir_all(&root).ok();
    }
}
