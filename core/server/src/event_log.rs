//! Writing the event log (`docs/log.md`): four classes in their own files,
//! forced to disk where it matters, repaired after a crash, rotated and thinned
//! out, with room kept back for a full disk. The form of a line, the masking
//! and the check are in `koval_log`; only this server process writes.
//!
//! One lock on the folder keeps a second process out, one mutex keeps the
//! threads of this one in order. A failed `fsync` is never tried again and
//! called a success: the class is closed until the log is opened anew, which
//! looks at what is really there.

use koval_log::event::*;
use koval_log::mask::Masker;
use koval_log::read::{self, Lines};
use koval_log::record::{Head, Record};
use koval_log::{first_prev, Class, MAX_LINE};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::net::IpAddr;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const DAY_MS: i64 = 86_400_000;
/// A plugin's own lines per run.
pub const SAYS_PER_RUN: u64 = 200;
/// Core lines of one run; above this the run is to be stopped.
pub const CORE_LINES_PER_RUN: u64 = 5_000;
pub const REFUSALS_A_MINUTE: u32 = 60;
pub const REFUSALS_A_DAY: u32 = 1_000;
/// Different addresses counted in one minute; the rest go into one number.
const ADDRESSES_A_MINUTE: usize = 4_096;
/// How often other lines reach the disk at the latest.
const SYNC_MS: i64 = 1_000;

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Numbers are proposals; root sets them.
#[derive(Clone)]
pub struct Config {
    pub dir: PathBuf,
    pub file_max: u64,
    /// Most bytes of a class; `None` never loses a file. Order of [`Class::ALL`].
    pub room: [Option<u64>; 4],
    /// Days a finished file is kept.
    pub keep_days: [Option<i64>; 4],
    /// Bytes laid aside for a full disk.
    pub reserve: u64,
    /// With less free space than this, nothing new is started.
    pub free_floor: u64,
    /// Bytes a day of the counts of unknown callers: their share of `address`.
    pub count_bytes_a_day: u64,
    /// Milliseconds since 1970, and a clock that never jumps.
    pub wall: Clock,
    pub steady: Clock,
}

impl Config {
    pub fn new(dir: PathBuf) -> Config {
        const MIB: u64 = 1 << 20;
        let start = Instant::now();
        Config {
            dir,
            file_max: 64 * MIB,
            room: [None, Some(512 * MIB), Some(1024 * MIB), Some(256 * MIB)],
            keep_days: [None, Some(730), Some(90), Some(30)],
            reserve: 64 * MIB,
            free_floor: 128 * MIB,
            count_bytes_a_day: 64 * MIB / 30,
            wall: Arc::new(|| crate::clock::now().as_millisecond()),
            steady: Arc::new(move || start.elapsed().as_millis() as i64),
        }
    }
}

#[derive(Debug)]
pub enum LogError {
    /// No room, and this may not happen without its line.
    Full,
    Disk(io::Error),
}

impl From<io::Error> for LogError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => LogError::Full,
            _ => LogError::Disk(e),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Written {
    /// The id of the line; `None` when it was only counted or is lost.
    pub id: Option<LineId>,
    pub lost: bool,
    /// This run made too many lines: stop it.
    pub stop_run: bool,
}

/// An act that was announced and has no ending yet. Dropping it writes
/// nothing: the next start asks the database.
#[must_use = "an act that began needs done or not_done"]
#[derive(Debug, Clone, PartialEq)]
pub struct Begun {
    pub act: Act,
    /// `None`: the disk had no room even for this (only stopping and blocking).
    pub id: Option<LineId>,
    pub object: Option<String>,
    pub target: Option<u64>,
    /// The snapshot or list it is about; finds the wish of a dangerous act.
    pub sha384: Option<String>,
}

struct Finished {
    path: PathBuf,
    name: String,
    first: u64,
    last: u64,
    digest: String,
    bytes: u64,
    /// `time` of its last line.
    until: String,
}

struct Chain {
    file: Option<File>,
    name: String,
    day: String,
    first: u64,
    bytes: u64,
    until: String,
    head: Head,
    synced: i64,
    dirty: bool,
    poisoned: bool,
    finished: Vec<Finished>,
}

#[derive(Default)]
struct Run {
    says: u64,
    dropped: u64,
    core: u64,
}

#[derive(Default)]
struct Person {
    minute: i64,
    day: i64,
    in_minute: u32,
    in_day: u32,
    counted: u64,
}

#[derive(Default)]
struct Minutes {
    minute: i64,
    unknown: BTreeMap<IpAddr, u64>,
    unknown_more: u64,
    polls: u64,
    day: i64,
    count_bytes: u64,
}

struct Inner {
    config: Config,
    disk: Disk,
    masker: Arc<Masker>,
    chains: [Chain; 4],
    reserve_held: bool,
    lost: u64,
    runs: HashMap<String, Run>,
    persons: HashMap<u64, Person>,
    minutes: Minutes,
    /// Set at the stop.
    closed: bool,
    /// (wall, steady) at the opening, to see the wall clock jump.
    started: (i64, i64),
}

pub struct EventLog {
    inner: Mutex<Inner>,
    /// Holds the lock on the folder.
    _lock: File,
}

/// The file operations, so that tests can make them fail at any byte.
#[derive(Default, Clone)]
struct Disk {
    #[cfg(test)]
    fault: Option<Arc<tests::Fault>>,
}

impl Disk {
    /// How many of `n` bytes may be written, and the error for the rest.
    fn allow(&self, n: usize) -> (usize, Option<io::Error>) {
        #[cfg(test)]
        if let Some(f) = &self.fault {
            return f.allow(n);
        }
        (n, None)
    }

    fn alive(&self) -> io::Result<()> {
        #[cfg(test)]
        if let Some(f) = &self.fault {
            return f.alive();
        }
        Ok(())
    }

    fn create(&self, path: &Path) -> io::Result<File> {
        self.alive()?;
        OpenOptions::new().read(true).write(true).create(true).truncate(true).mode(0o640).custom_flags(libc::O_NOFOLLOW).open(path)
    }

    fn write(&self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
        let (n, then) = self.allow(bytes.len());
        file.write_all(&bytes[..n])?;
        then.map_or(Ok(()), Err)
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        self.alive()?;
        // The tests' deaths are simulated, so nothing needs a real flush
        // there; thousands of them would take minutes.
        #[cfg(test)]
        if let Some(f) = &self.fault {
            return f.synced();
        }
        file.sync_all()
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        self.alive()?;
        #[cfg(test)]
        if self.fault.is_some() {
            return Ok(());
        }
        File::open(dir)?.sync_all()
    }

    fn truncate(&self, file: &File, len: u64) -> io::Result<()> {
        self.alive()?;
        file.set_len(len)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.alive()?;
        #[cfg(test)]
        if let Some(f) = &self.fault {
            f.freed(fs::metadata(path).map_or(0, |m| m.len()));
        }
        fs::remove_file(path)
    }

    /// Free bytes for an ordinary user on the folder's filesystem.
    fn free(&self, dir: &Path) -> u64 {
        #[cfg(test)]
        if let Some(f) = &self.fault {
            return f.free();
        }
        let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return u64::MAX };
        // SAFETY: a NUL-terminated path and a zeroed struct the call fills.
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
            return u64::MAX;
        }
        (s.f_bavail as u64).saturating_mul(s.f_frsize as u64)
    }
}

fn random_bytes(out: &mut [u8]) {
    static URANDOM: std::sync::OnceLock<Mutex<File>> = std::sync::OnceLock::new();
    let f = URANDOM.get_or_init(|| Mutex::new(File::open("/dev/urandom").expect("a Linux has it")));
    f.lock().unwrap_or_else(|e| e.into_inner()).read_exact(out).expect("urandom does not end");
}

fn random_hex() -> String {
    let mut b = [0u8; 16];
    random_bytes(&mut b);
    koval_log::hex(&b)
}

fn day_of(time: &str) -> String {
    time.chars().take(10).filter(char::is_ascii_digit).collect()
}

fn file_name(class: Class, first: u64, day: &str) -> String {
    format!("{}-{first:016}-{day}.jsonl", class.name())
}

/// (first seq, day) of a name of ours.
fn parse_name(class: Class, name: &str) -> Option<(u64, String)> {
    let rest = name.strip_prefix(class.name())?.strip_prefix('-')?.strip_suffix(".jsonl")?;
    let (seq, day) = rest.split_once('-')?;
    Some((seq.parse().ok()?, day.to_string()))
}

/// The last complete line of a file, where the complete lines end, and what
/// follows them. Reads only as much of the end as it takes.
fn tail(path: &Path) -> io::Result<(Option<Vec<u8>>, u64, Vec<u8>)> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut window = 3 * MAX_LINE as u64;
    loop {
        let from = len.saturating_sub(window);
        f.seek(SeekFrom::Start(from))?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        // A power cut can leave more behind than one line: look further back
        // until the whole last line is in.
        if from > 0 && buf.iter().filter(|&&b| b == b'\n').take(2).count() < 2 {
            window *= 2;
            continue;
        }
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else {
            return Ok((None, from, buf));
        };
        let start = buf[..end].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        return Ok((Some(buf[start..end].to_vec()), from + end as u64 + 1, buf[end + 1..].to_vec()));
    }
}

/// What the lines of `lasting` say was recorded.
#[derive(Default)]
struct Recorded {
    closed: HashSet<String>,
    deleted: HashSet<String>,
    recovered: HashSet<String>,
    /// Highest closed or deleted line of each class.
    reached: [Option<Head>; 4],
    begun: Vec<Begun>,
}

impl Recorded {
    fn learn(&mut self, r: &Record) {
        let file = r.file.clone().unwrap_or_default();
        match r.event.as_str() {
            "file.closed" => {
                self.closed.insert(file);
            }
            "file.deleted" => {
                self.deleted.insert(file);
            }
            "recovered" => {
                self.recovered.insert(file);
            }
            "act.begun" => {
                if let (Some(act), Some(id)) = (r.act.as_deref().and_then(Act::of_word), LineId::parse(&r.id)) {
                    self.begun.push(Begun { act, id: Some(id), object: r.what.clone(), target: r.target, sha384: r.sha384.clone() });
                }
            }
            "act.done" | "act.not_done" => self.begun.retain(|b| b.id.as_ref().map(LineId::as_str) != r.of.as_deref()),
            _ => {}
        }
        if let (Some(c), Some(seq), Some(digest)) = (r.of_class.as_deref().and_then(Class::of_name), r.last, &r.last_digest) {
            let head = &mut self.reached[c.index()];
            if head.as_ref().is_none_or(|h| h.seq < seq) {
                *head = Some(Head { seq, digest: digest.clone() });
            }
        }
    }
}

fn new_chain() -> Chain {
    Chain {
        file: None,
        name: String::new(),
        day: String::new(),
        first: 0,
        bytes: 0,
        until: String::new(),
        head: Head { seq: 0, digest: first_prev() },
        synced: 0,
        dirty: false,
        poisoned: false,
        finished: Vec::new(),
    }
}

/// How long [`take`] waits.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// Takes the lock of the folder. It belongs to the open file (flock(2)), and a
/// program that is being started holds a copy of every open file until its
/// exec: so a log closed a moment ago can look taken. Hence a short wait.
fn take(lock: &File) -> Result<(), LogError> {
    let begun = Instant::now();
    while lock.try_lock().is_err() {
        if begun.elapsed() >= LOCK_WAIT {
            return Err(LogError::Disk(io::Error::new(io::ErrorKind::WouldBlock, "another process writes this log")));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

impl EventLog {
    /// Opens and repairs the log. The acts without an ending come back: look
    /// each up in the database and call [`EventLog::finish`].
    pub fn open(config: Config, masker: Masker) -> Result<(EventLog, Vec<Begun>), LogError> {
        Self::open_on(config, masker, Disk::default())
    }

    fn open_on(config: Config, masker: Masker, disk: Disk) -> Result<(EventLog, Vec<Begun>), LogError> {
        let dir = config.dir.clone();
        fs::create_dir_all(dir.join("torn"))?;
        // The collector reads as a member of the group; nobody else.
        // A group bit set by root stays; and a mode that is right is not set
        // again, which would drop that bit for a group we are not in.
        let mode = fs::metadata(&dir)?.permissions().mode() & 0o7777;
        let want = (mode & 0o2000) | 0o750;
        if mode != want {
            fs::set_permissions(&dir, fs::Permissions::from_mode(want))?;
        }
        let lock = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(dir.join("lock"))?;
        take(&lock)?;
        let started = ((config.wall)(), (config.steady)());
        let mut inner = Inner {
            config,
            disk,
            masker: Arc::new(masker),
            chains: std::array::from_fn(|_| new_chain()),
            reserve_held: false,
            lost: 0,
            runs: HashMap::new(),
            persons: HashMap::new(),
            minutes: Minutes::default(),
            closed: false,
            started,
        };
        // Half made by a process that died.
        let _ = fs::remove_file(inner.reserve_path().with_extension("new"));
        inner.reserve_held = inner.lay_reserve();

        let mut torn_now = Vec::new();
        for class in Class::ALL {
            inner.load(class, &mut torn_now)?;
        }
        let mut recorded = Recorded::default();
        for path in read::files(&dir)? {
            if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("lasting-")) {
                for line in Lines::open(&path)? {
                    if let Some(r) = read::record(&line?.bytes) {
                        recorded.learn(&r);
                    }
                }
            }
        }
        inner.reconcile(&recorded, torn_now)?;
        Ok((EventLog { inner: Mutex::new(inner), _lock: lock }, recorded.begun))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A secret the server knows, never to be written.
    pub fn learn(&self, secret: &str) {
        Arc::make_mut(&mut self.lock().masker).learn(secret);
    }

    /// For strangers' words ([`Foreign`]), the job's log and the messages.
    pub fn masker(&self) -> Arc<Masker> {
        self.lock().masker.clone()
    }

    pub fn record(&self, entry: &Entry, event: Event) -> Result<Written, LogError> {
        self.lock().record(entry, &event)
    }

    /// A line and, beside it in `address`, the network address it came from.
    pub fn record_from(&self, entry: &Entry, event: Event, address: IpAddr) -> Result<Written, LogError> {
        let mut inner = self.lock();
        let written = inner.record(entry, &event)?;
        if let Some(of) = written.id.clone() {
            inner.record(&Entry::default(), &Event::Address { of, address })?;
        }
        Ok(written)
    }

    /// Before the database commits: on disk when this returns, or an error and
    /// no change.
    pub fn begun(&self, entry: &Entry, act: Act, factor: Factor, object: Option<Ident>, target: Option<u64>, listed: Option<(Option<u64>, Digest)>) -> Result<Begun, LogError> {
        let name = object.as_ref().map(|o| o.as_str().to_string());
        let (count, sha384) = listed.map_or((None, None), |(n, d)| (n, Some(d)));
        let snapshot = sha384.as_ref().map(|d| d.as_str().to_string());
        let written = self.record(entry, Event::ActBegun { act, factor, object, target, count, sha384 })?;
        Ok(Begun { act, id: written.id, object: name, target, sha384: snapshot })
    }

    /// The ending. A lost ending is found again at the next start, so it is no
    /// error for the change that was made.
    pub fn finish(&self, entry: &Entry, begun: Begun, done: bool) -> bool {
        let Some(of) = begun.id else { return false };
        let act = begun.act;
        let event = if done { Event::ActDone { act, of } } else { Event::ActNotDone { act, of } };
        self.record(entry, event).is_ok_and(|w| !w.lost)
    }

    /// A plugin's own words: masked as a whole, cut into lines, at most
    /// [`SAYS_PER_RUN`] per run.
    pub fn says(&self, entry: &Entry, output: &str) -> Result<(), LogError> {
        let run = entry.run.as_ref().map(|r| r.as_str().to_string()).unwrap_or_default();
        let (masker, left) = {
            let mut inner = self.lock();
            let said = inner.runs.entry(run.clone()).or_default().says;
            (inner.masker.clone(), SAYS_PER_RUN.saturating_sub(said))
        };
        // Masking a long output takes a while: not while the others wait.
        let (lines, mut more) = Foreign::says(&masker, output, left as usize);
        let mut inner = self.lock();
        let state = inner.runs.entry(run).or_default();
        let take = lines.len().min(SAYS_PER_RUN.saturating_sub(state.says) as usize);
        more += (lines.len() - take) as u64;
        state.says += take as u64;
        state.dropped += more;
        for foreign in lines.into_iter().take(take) {
            inner.record(&Entry { foreign, ..entry.clone() }, &Event::Says {})?;
        }
        Ok(())
    }

    /// Ends the counting of a run; writes "N more dropped".
    pub fn run_ended(&self, entry: &Entry) -> Result<(), LogError> {
        let mut inner = self.lock();
        let Some(run) = entry.run.as_ref().map(Uid::as_str) else { return Ok(()) };
        let dropped = inner.runs.get(run).map_or(0, |state| state.dropped);
        let written = if dropped > 0 { inner.record(entry, &Event::Dropped { count: dropped }).map(drop) } else { Ok(()) };
        // Last: writing the line counts it for the run again.
        inner.runs.remove(run);
        written
    }

    /// A caller without a valid identity: only a number per address and minute.
    pub fn unknown_caller(&self, address: IpAddr) {
        // One host usually has a whole /64 of IPv6.
        let address = match address.to_canonical() {
            IpAddr::V6(v6) => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
            v4 => v4,
        };
        let mut inner = self.lock();
        inner.turn_minute();
        let m = &mut inner.minutes;
        let room = m.unknown.len() < ADDRESSES_A_MINUTE;
        match m.unknown.get_mut(&address) {
            Some(n) => *n += 1,
            None if room => {
                m.unknown.insert(address, 1);
            }
            None => m.unknown_more += 1,
        }
    }

    pub fn status_poll(&self) {
        let mut inner = self.lock();
        inner.turn_minute();
        inner.minutes.polls += 1;
    }

    /// Call about once a second.
    pub fn tick(&self) {
        // The reserve first: what was lost is said into the room it gives back.
        let lay = {
            let inner = self.lock();
            if inner.closed {
                return;
            }
            (!inner.reserve_held && inner.room_for_reserve()).then(|| (inner.disk.clone(), inner.reserve_path(), inner.config.reserve))
        };
        if let Some((disk, path, size)) = lay {
            let aside = path.with_extension("new");
            let made = write_reserve(&disk, &aside, size);
            let mut inner = self.lock();
            inner.reserve_held = made && fs::rename(&aside, &path).is_ok();
        }
        let mut inner = self.lock();
        inner.turn_minute();
        inner.flush_persons(false);
        for class in Class::ALL {
            inner.thin(class);
        }
        inner.say_lost();
        let now = (inner.config.steady)();
        let due = inner.unsynced(|c| now - c.synced >= SYNC_MS);
        let disk = inner.disk.clone();
        drop(inner);
        // To the disk without holding up those who write or ask.
        self.flush(&disk, due, now);
    }

    fn flush(&self, disk: &Disk, due: Vec<(Class, File, u64)>, now: i64) {
        for (class, file, seq) in due {
            let done = disk.sync(&file);
            let mut inner = self.lock();
            let c = &mut inner.chains[class.index()];
            match done {
                Ok(()) => {
                    c.synced = now;
                    c.dirty = c.head.seq != seq;
                }
                Err(_) => c.poisoned = true,
            }
        }
    }

    /// A line for something that has already happened, kept by the caller
    /// until it is written: no gate, no limit, and a failure is not counted
    /// as a lost line.
    pub fn keep(&self, entry: &Entry, event: &Event) -> Result<LineId, LogError> {
        let mut inner = self.lock();
        let mut result = inner.append(entry, event);
        if let Err(e) = &result {
            let full = matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded);
            if full && matches!(event.need(), Need::Reserve | Need::Always) && inner.release_reserve() {
                result = inner.append(entry, event);
            }
        }
        LineId::parse(&result?).ok_or(LogError::Full)
    }

    /// Every five minutes. All classes reach the disk first, so that a power
    /// cut does not leave this line pointing past an end.
    pub fn still_here(&self) -> Result<Written, LogError> {
        let inner = self.lock();
        let now = (inner.config.steady)();
        let due = inner.unsynced(|_| true);
        // The ends as they are now; what comes later is not promised.
        let mut heads: BTreeMap<String, Head> = Class::ALL
            .into_iter()
            .filter(|c| inner.chains[c.index()].head.seq > 0)
            .map(|c| (c.name().to_string(), inner.chains[c.index()].head.clone()))
            .collect();
        let disk = inner.disk.clone();
        drop(inner);
        self.flush(&disk, due, now);
        let mut inner = self.lock();
        heads.retain(|name, _| Class::of_name(name).is_some_and(|c| !inner.chains[c.index()].poisoned));
        inner.record(&Entry::default(), &Event::StillHere { heads })
    }

    /// Whether something that needs a line may start at all (PACZKA 7).
    pub fn may_start(&self, need: Need) -> bool {
        let mut inner = self.lock();
        match need {
            Need::Gate => inner.gate(),
            Need::Reserve => inner.reserve_held || inner.disk.free(&inner.config.dir) > 0,
            Need::Always | Need::After => true,
        }
    }

    /// The head of a class, for the database to remember (`lasting`).
    pub fn head(&self, class: Class) -> Head {
        self.lock().chains[class.index()].head.clone()
    }

    /// Bytes of a class on disk; `lasting` warns from 1 GiB.
    pub fn bytes(&self, class: Class) -> u64 {
        let inner = self.lock();
        let c = &inner.chains[class.index()];
        c.finished.iter().map(|f| f.bytes).sum::<u64>() + c.bytes
    }

    /// At a clean stop: the counts still held, then everything to disk.
    /// Nothing is added afterwards, so the end of the process cuts no line.
    pub fn close(&self) {
        self.close_with(None);
    }

    /// [`EventLog::close`] with the line that is to be the last one.
    pub fn close_with(&self, last: Option<Event>) {
        let mut inner = self.lock();
        inner.flush_minute();
        inner.flush_persons(true);
        inner.say_lost();
        if let Some(event) = last {
            let _ = inner.record(&Entry::default(), &event);
        }
        for class in Class::ALL {
            inner.sync(class);
        }
        inner.closed = true;
    }
}

impl Inner {
    /// Copies of the files that have something for the disk and are `due`.
    fn unsynced(&self, due: impl Fn(&Chain) -> bool) -> Vec<(Class, File, u64)> {
        Class::ALL
            .into_iter()
            .filter_map(|class| {
                let c = &self.chains[class.index()];
                let file = c.file.as_ref().filter(|_| c.dirty && !c.poisoned && due(c))?;
                Some((class, file.try_clone().ok()?, c.head.seq))
            })
            .collect()
    }

    fn reserve_path(&self) -> PathBuf {
        self.config.dir.join("reserve")
    }

    fn lay_reserve(&mut self) -> bool {
        let path = self.reserve_path();
        reserve_there(&path, self.config.reserve)
            || (self.room_for_reserve() && write_reserve(&self.disk, &path, self.config.reserve))
    }

    /// Never on a disk that is nearly full: writing it there would take, for a
    /// while, the very room that was given back.
    fn room_for_reserve(&self) -> bool {
        self.disk.free(&self.config.dir) >= self.config.reserve.saturating_add(self.config.free_floor)
    }

    fn release_reserve(&mut self) -> bool {
        let released = self.reserve_held && self.disk.remove(&self.reserve_path()).is_ok();
        if released {
            self.reserve_held = false;
        }
        released
    }

    /// Only looks: nothing is written while a request waits.
    fn gate(&mut self) -> bool {
        !self.closed
            && self.reserve_held
            && self.disk.free(&self.config.dir) >= self.config.free_floor
            && !self.chains[Class::Lasting.index()].poisoned
            && !self.chains[Class::Ordinary.index()].poisoned
    }

    /// Reads the head of a class and repairs its newest file.
    fn load(&mut self, class: Class, torn_now: &mut Vec<(Class, String, u64)>) -> Result<(), LogError> {
        let dir = self.config.dir.clone();
        let mut names: Vec<(u64, String, PathBuf)> = read::files(&dir)?
            .into_iter()
            .filter_map(|p| {
                let name = p.file_name()?.to_str()?.to_string();
                let (first, _) = parse_name(class, &name)?;
                Some((first, name, p))
            })
            .collect();
        names.sort();
        let count = names.len();
        for (i, (first, name, path)) in names.into_iter().enumerate() {
            let newest = i + 1 == count;
            let (last, end, torn) = tail(&path)?;
            if newest && !torn.is_empty() {
                let saved = self.set_aside(&name, end, &torn)?;
                let f = OpenOptions::new().write(true).custom_flags(libc::O_NOFOLLOW).open(&path)?;
                self.disk.truncate(&f, end)?;
                self.disk.sync(&f)?;
                torn_now.push((class, saved, torn.len() as u64));
            }
            let Some(last) = last else {
                // Made and never written: a crash between the two.
                if newest && end == 0 {
                    self.disk.remove(&path)?;
                }
                continue;
            };
            let ours = read::record(&last).filter(|r| {
                r.v >= 1 && r.class == class.name() && r.seq >= first && !r.id.is_empty() && Digest::parse(&r.prev).is_some()
            });
            let Some(r) = ours else {
                // Not ours to mend; the check names it. Nothing is added to it.
                self.chains[class.index()].poisoned = true;
                continue;
            };
            let head = Head { seq: r.seq, digest: koval_log::digest(&last) };
            self.chains[class.index()].head = head.clone();
            self.chains[class.index()].finished.push(Finished {
                path,
                name: name.clone(),
                first,
                last: head.seq,
                digest: head.digest,
                bytes: end,
                until: r.time,
            });
        }
        Ok(())
    }

    /// Saves half a line under a name that a repeated repair finds again.
    fn set_aside(&mut self, file: &str, offset: u64, torn: &[u8]) -> Result<String, LogError> {
        let dir = self.config.dir.join("torn");
        let mut name = format!("{file}.{offset}");
        let mut n = 1;
        // Another half at the same place, from another crash, is kept too.
        while fs::read(dir.join(&name)).is_ok_and(|old| !torn.starts_with(&old)) {
            n += 1;
            name = format!("{file}.{offset}.{n}");
        }
        let save = |disk: &Disk| -> io::Result<()> {
            let mut f = disk.create(&dir.join(&name))?;
            disk.write(&mut f, torn)?;
            disk.sync(&f)?;
            disk.sync_dir(&dir)
        };
        if let Err(e) = save(&self.disk) {
            // Kept in the file: without a copy the next start tries again.
            let e = LogError::from(e);
            if !(matches!(e, LogError::Full) && self.release_reserve()) {
                return Err(e);
            }
            save(&self.disk)?;
        }
        Ok(name)
    }

    /// Completes what a crash left between two steps.
    fn reconcile(&mut self, recorded: &Recorded, torn_now: Vec<(Class, String, u64)>) -> Result<(), LogError> {
        for class in Class::ALL {
            let c = &mut self.chains[class.index()];
            if let Some(h) = &recorded.reached[class.index()] {
                if h.seq > c.head.seq {
                    c.head = h.clone();
                }
            }
            // The newest file goes on, unless its end is already recorded.
            if let Some(f) = c.finished.pop_if(|f| !recorded.closed.contains(&f.name) && !recorded.deleted.contains(&f.name)) {
                let (_, day) = parse_name(class, &f.name).expect("listed by it");
                (c.name, c.day, c.first, c.bytes, c.until) = (f.name, day, f.first, f.bytes, f.until);
                c.file = Some(OpenOptions::new().append(true).custom_flags(libc::O_NOFOLLOW).open(&f.path)?);
                // What the last process wrote may not be on disk yet.
                c.dirty = true;
                self.sync(class);
            }
        }
        let mut torn: Vec<(Class, String, u64)> = torn_now;
        for e in fs::read_dir(self.config.dir.join("torn"))? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let class = Class::ALL.into_iter().find(|c| name.starts_with(c.name()));
            if let Some(class) = class {
                if !recorded.recovered.contains(&name) && !torn.iter().any(|t| t.1 == name) {
                    torn.push((class, name, e.metadata()?.len()));
                }
            }
        }
        for (of_class, name, bytes) in torn {
            if let Some(file) = Ident::new(&name) {
                let _ = self.record(&Entry::default(), &Event::Recovered { of_class, file, bytes });
            }
        }
        for class in Class::ALL {
            // A deletion that was recorded is completed.
            let finished = std::mem::take(&mut self.chains[class.index()].finished);
            for f in finished {
                if recorded.deleted.contains(&f.name) {
                    self.disk.remove(&f.path)?;
                    self.disk.sync_dir(&self.config.dir)?;
                    continue;
                }
                if class != Class::Lasting && !recorded.closed.contains(&f.name) {
                    let _ = self.record(&Entry::default(), &closed_event(class, &f));
                }
                self.chains[class.index()].finished.push(f);
            }
        }
        Ok(())
    }

    fn sync(&mut self, class: Class) {
        let now = (self.config.steady)();
        let c = &mut self.chains[class.index()];
        if let (Some(f), true, false) = (&c.file, c.dirty, c.poisoned) {
            match self.disk.sync(f) {
                Ok(()) => (c.dirty, c.synced) = (false, now),
                Err(_) => c.poisoned = true,
            }
        }
    }

    /// Finishes the current file of a class and records its end.
    fn rotate(&mut self, class: Class) -> io::Result<()> {
        self.sync(class);
        let dir = self.config.dir.clone();
        let c = &mut self.chains[class.index()];
        if c.poisoned {
            return Err(io::Error::other("the class is closed after a failed write"));
        }
        c.file = None;
        let done = Finished {
            path: dir.join(&c.name),
            name: std::mem::take(&mut c.name),
            first: c.first,
            last: c.head.seq,
            digest: c.head.digest.clone(),
            bytes: std::mem::take(&mut c.bytes),
            until: c.until.clone(),
        };
        let event = closed_event(class, &done);
        c.finished.push(done);
        // A failure here is made good at the next start.
        if class != Class::Lasting {
            let _ = self.record(&Entry::default(), &event);
        }
        self.thin(class);
        Ok(())
    }

    /// One line at the end of its class: all of it, or nothing.
    fn append(&mut self, entry: &Entry, event: &Event) -> io::Result<String> {
        if self.closed {
            return Err(io::Error::other("the log is closed"));
        }
        let class = event.class();
        let millis = (self.config.wall)();
        let id = random_hex();
        let nonce = random_hex();
        let today = day_of(&stamp(millis));
        loop {
            let c = &self.chains[class.index()];
            if c.poisoned {
                return Err(io::Error::other("the class is closed after a failed write"));
            }
            let seq = c.head.seq + 1;
            let line = encode(&self.masker, entry, event, &Place { seq, id: &id, millis, prev: &c.head.digest, nonce: &nonce });
            let size = line.len() as u64 + 1;
            // A clock that went back stays in the newer file.
            if c.file.is_some() && (c.bytes + size > self.config.file_max || today > c.day) {
                // The end record may itself move `lasting` on; build anew.
                self.rotate(class)?;
                continue;
            }
            let dir = self.config.dir.clone();
            let c = &mut self.chains[class.index()];
            if c.file.is_none() {
                let day = today.clone().max(c.day.clone());
                let name = file_name(class, seq, &day);
                let path = dir.join(&name);
                drop(self.disk.create(&path)?);
                let file = OpenOptions::new().append(true).custom_flags(libc::O_NOFOLLOW).open(&path)?;
                file.set_permissions(fs::Permissions::from_mode(0o640))?;
                self.disk.sync_dir(&dir)?;
                (c.file, c.name, c.day, c.first, c.bytes) = (Some(file), name, day, seq, 0);
            }
            let file = c.file.as_mut().expect("made above");
            let mut bytes = line.into_bytes();
            bytes.push(b'\n');
            if let Err(e) = self.disk.write(file, &bytes) {
                if self.disk.truncate(file, c.bytes).is_err() {
                    c.poisoned = true;
                }
                return Err(e);
            }
            let now = (self.config.steady)();
            // Only `lasting` waits for the disk here; the others go with the
            // next tick, so that no build and no request waits for them.
            if class == Class::Lasting {
                if let Err(e) = self.disk.sync(file) {
                    c.poisoned = true;
                    return Err(e);
                }
                (c.dirty, c.synced) = (false, now);
            } else {
                c.dirty = true;
            }
            c.bytes += bytes.len() as u64;
            c.until = stamp(millis);
            c.head = Head { seq, digest: koval_log::digest(&bytes[..bytes.len() - 1]) };
            return Ok(id);
        }
    }

    fn record(&mut self, entry: &Entry, event: &Event) -> Result<Written, LogError> {
        let mut written = Written::default();
        if let Some(run) = &entry.run {
            if !matches!(event, Event::Says {}) {
                let state = self.runs.entry(run.as_str().to_string()).or_default();
                state.core += 1;
                written.stop_run = state.core > CORE_LINES_PER_RUN;
            }
        } else if self.too_many_refusals(entry, event) {
            return Ok(written);
        }
        let need = event.need();
        if need == Need::Gate && !self.gate() {
            return Err(LogError::Full);
        }
        let mut result = self.append(entry, event);
        if let Err(e) = &result {
            let full = matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded);
            if full && matches!(need, Need::Reserve | Need::Always) && self.release_reserve() {
                result = self.append(entry, event);
            }
        }
        match result {
            Ok(id) => written.id = LineId::parse(&id),
            Err(e) if matches!(need, Need::Gate | Need::Reserve) => return Err(e.into()),
            Err(_) => {
                self.lost += 1;
                written.lost = true;
            }
        }
        Ok(written)
    }

    /// The number of lost lines, once there is room again.
    fn say_lost(&mut self) {
        if self.lost > 0 && self.reserve_held {
            let count = std::mem::take(&mut self.lost);
            if self.append(&Entry::default(), &Event::LinesLost { count }).is_err() {
                self.lost += count;
            }
        }
    }

    /// Refusals of one person above the limit are only counted.
    fn too_many_refusals(&mut self, entry: &Entry, event: &Event) -> bool {
        use Event::*;
        let By::Person(person) = entry.by else { return false };
        if !matches!(event, Refused { .. } | SendRefused { .. } | SignRefused { .. } | ActDenied { .. } | FactorDenied { .. } | Access { allowed: false, .. }) {
            return false;
        }
        let now = (self.config.wall)();
        let (minute, day) = (now.div_euclid(60_000), now.div_euclid(DAY_MS));
        let p = self.persons.entry(person).or_default();
        if p.day != day {
            (p.day, p.in_day) = (day, 0);
        }
        if p.minute != minute {
            (p.minute, p.in_minute) = (minute, 0);
        }
        if p.in_minute >= REFUSALS_A_MINUTE || p.in_day >= REFUSALS_A_DAY {
            p.counted += 1;
            return true;
        }
        p.in_minute += 1;
        p.in_day += 1;
        false
    }

    /// Writes the numbers of the refusals of minutes that are over.
    fn flush_persons(&mut self, all: bool) {
        let now = (self.config.wall)();
        let (minute, day) = (now.div_euclid(60_000), now.div_euclid(DAY_MS));
        let mut due = Vec::new();
        for (&person, p) in &mut self.persons {
            if p.counted > 0 && (all || p.minute != minute) {
                due.push((person, std::mem::take(&mut p.counted)));
            }
        }
        self.persons.retain(|_, p| p.day == day || p.counted > 0);
        for (person, count) in due {
            let entry = Entry { by: By::Person(person), ..Entry::default() };
            let _ = self.append(&entry, &Event::RefusalsCounted { count }).map_err(|_| self.lost += 1);
        }
    }

    fn turn_minute(&mut self) {
        if (self.config.wall)().div_euclid(60_000) != self.minutes.minute {
            self.flush_minute();
            self.minutes.minute = (self.config.wall)().div_euclid(60_000);
        }
    }

    fn flush_minute(&mut self) {
        let minute = Minute(self.minutes.minute);
        let unknown = std::mem::take(&mut self.minutes.unknown);
        let mut more = std::mem::take(&mut self.minutes.unknown_more);
        let polls = std::mem::take(&mut self.minutes.polls);
        let day = self.minutes.minute.div_euclid(1_440);
        if day != self.minutes.day {
            (self.minutes.day, self.minutes.count_bytes) = (day, 0);
        }
        for (address, count) in unknown {
            if self.minutes.count_bytes >= self.config.count_bytes_a_day {
                more += count;
                continue;
            }
            let before = self.chains[Class::Address.index()].bytes;
            let _ = self.record(&Entry::default(), &Event::UnknownCallers { address: Some(address), count, minute });
            self.minutes.count_bytes += self.chains[Class::Address.index()].bytes.saturating_sub(before);
        }
        if more > 0 {
            let _ = self.record(&Entry::default(), &Event::UnknownCallers { address: None, count: more, minute });
        }
        if polls > 0 {
            let _ = self.record(&Entry::default(), &Event::StatusPolls { count: polls, minute });
        }
    }

    /// Deletes the oldest finished files of a class that is over its room or
    /// whose lines are older than it keeps them. The record comes first.
    fn thin(&mut self, class: Class) {
        let i = class.index();
        loop {
            let c = &self.chains[i];
            let Some(oldest) = c.finished.first() else { return };
            let total = c.finished.iter().map(|f| f.bytes).sum::<u64>() + c.bytes;
            let over = self.config.room[i].is_some_and(|room| total > room);
            // A wall clock that leapt forward would age everything at once:
            // until the next start, age deletes nothing.
            let leapt = ((self.config.wall)() - self.started.0) - ((self.config.steady)() - self.started.1) > DAY_MS;
            let old = !leapt
                && self.config.keep_days[i].is_some_and(|days| oldest.until < stamp((self.config.wall)().saturating_sub(days.saturating_mul(DAY_MS))));
            if class == Class::Lasting || !(over || old) {
                return;
            }
            let Some(file) = Ident::new(&oldest.name) else { return };
            let (path, first, last) = (oldest.path.clone(), oldest.first, oldest.last);
            let Some(last_digest) = Digest::parse(&oldest.digest) else { return };
            let event = Event::FileDeleted { of_class: class, file, first, last, last_digest };
            if !self.record(&Entry::default(), &event).is_ok_and(|w| !w.lost) {
                return;
            }
            if self.disk.remove(&path).is_err() || self.disk.sync_dir(&self.config.dir).is_err() {
                return;
            }
            self.chains[i].finished.remove(0);
        }
    }
}

/// An ordinary file of the whole size; never a link.
fn reserve_there(path: &Path, size: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == size)
}

/// Lays the kept-back room down, in bytes no filesystem can shrink. Whether
/// ZFS or btrfs then really give that room back is not checked.
fn write_reserve(disk: &Disk, path: &Path, size: u64) -> bool {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) && disk.remove(path).is_err() {
        return false;
    }
    let made = (|| {
        let mut f = disk.create(path)?;
        let mut block = vec![0u8; 1 << 16];
        let mut left = size;
        while left > 0 {
            let n = left.min(block.len() as u64) as usize;
            random_bytes(&mut block[..n]);
            disk.write(&mut f, &block[..n])?;
            left -= n as u64;
        }
        disk.sync(&f)
    })();
    if made.is_err() {
        let _ = disk.remove(path);
    }
    made.is_ok()
}

fn closed_event(class: Class, f: &Finished) -> Event {
    Event::FileClosed {
        of_class: class,
        file: Ident::new(&f.name).expect("a name of ours"),
        first: f.first,
        last: f.last,
        last_digest: Digest::parse(&f.digest).expect("made by us"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use koval_log::check::check;
    use koval_log::schema;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::SeqCst};

    /// A disk that fills up, or a process that dies, at a chosen byte.
    pub struct Fault {
        left: AtomicU64,
        crash: AtomicBool,
        dead: AtomicBool,
        sync_fails: AtomicBool,
        /// Milliseconds every flush takes.
        slow: AtomicU64,
        free: AtomicU64,
        written: AtomicU64,
    }

    impl Fault {
        fn new() -> Arc<Fault> {
            Arc::new(Fault {
                left: AtomicU64::new(u64::MAX),
                crash: AtomicBool::new(false),
                dead: AtomicBool::new(false),
                sync_fails: AtomicBool::new(false),
                slow: AtomicU64::new(0),
                free: AtomicU64::new(u64::MAX),
                written: AtomicU64::new(0),
            })
        }
        fn set(&self, left: u64, crash: bool) {
            self.left.store(left, SeqCst);
            self.crash.store(crash, SeqCst);
        }
        pub fn alive(&self) -> io::Result<()> {
            if self.dead.load(SeqCst) {
                return Err(io::Error::other("dead"));
            }
            Ok(())
        }
        pub fn synced(&self) -> io::Result<()> {
            std::thread::sleep(std::time::Duration::from_millis(self.slow.load(SeqCst)));
            if self.sync_fails.load(SeqCst) {
                return Err(io::Error::other("fsync"));
            }
            Ok(())
        }
        pub fn allow(&self, n: usize) -> (usize, Option<io::Error>) {
            if let Err(e) = self.alive() {
                return (0, Some(e));
            }
            let left = self.left.load(SeqCst);
            let k = left.min(n as u64);
            self.left.store(left - k, SeqCst);
            self.written.fetch_add(k, SeqCst);
            if k == n as u64 {
                return (n, None);
            }
            if self.crash.load(SeqCst) {
                self.dead.store(true, SeqCst);
                return (k as usize, Some(io::Error::other("crash")));
            }
            (k as usize, Some(io::Error::from(io::ErrorKind::StorageFull)))
        }
        pub fn freed(&self, bytes: u64) {
            let left = self.left.load(SeqCst);
            self.left.store(left.saturating_add(bytes), SeqCst);
        }
        pub fn free(&self) -> u64 {
            self.free.load(SeqCst)
        }
    }

    /// A folder, both clocks and the faults.
    #[derive(Clone)]
    struct World {
        dir: PathBuf,
        wall: Arc<AtomicI64>,
        steady: Arc<AtomicI64>,
        fault: Arc<Fault>,
        config: Config,
    }

    const START: i64 = 1_800_000_000_000;

    impl World {
        fn new(name: &str) -> World {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("koval-eventlog-{name}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
            let _ = fs::remove_dir_all(&dir);
            let wall = Arc::new(AtomicI64::new(START));
            let steady = Arc::new(AtomicI64::new(0));
            let mut config = Config::new(dir.clone());
            let (w, s) = (wall.clone(), steady.clone());
            config.wall = Arc::new(move || w.load(SeqCst));
            config.steady = Arc::new(move || s.load(SeqCst));
            config.reserve = 4096;
            config.free_floor = 100;
            World { dir, wall, steady, fault: Fault::new(), config }
        }
        fn pass(&self, ms: i64) {
            self.wall.fetch_add(ms, SeqCst);
            self.steady.fetch_add(ms, SeqCst);
        }
        fn try_open(&self, masker: Masker) -> Result<(EventLog, Vec<Begun>), LogError> {
            EventLog::open_on(self.config.clone(), masker, Disk { fault: Some(self.fault.clone()) })
        }
        fn open(&self) -> EventLog {
            self.try_open(Masker::new()).unwrap().0
        }
        /// The same folder after the process died, with a sound disk.
        fn after(&self) -> World {
            World { fault: Fault::new(), ..self.clone() }
        }
        fn copy(&self) -> World {
            let mut to = World::new("copy");
            to.wall.store(self.wall.load(SeqCst), SeqCst);
            fs::create_dir_all(to.dir.join("torn")).unwrap();
            for d in ["", "torn"] {
                for e in fs::read_dir(self.dir.join(d)).unwrap() {
                    let e = e.unwrap();
                    if e.path().is_file() {
                        fs::copy(e.path(), to.dir.join(d).join(e.file_name())).unwrap();
                    }
                }
            }
            to.config = Config { dir: to.dir.clone(), wall: to.config.wall.clone(), steady: to.config.steady.clone(), ..self.config.clone() };
            to
        }
        /// Whole chains, every line fits the schema, no id twice.
        #[track_caller]
        fn sound(&self) -> Vec<Record> {
            let report = check(&self.dir, &[]).unwrap();
            assert!(report.is_whole() && report.unfinished.is_empty(), "{:?} {:?}", report.broken, report.unfinished);
            let mut all = Vec::new();
            let mut ids = HashSet::new();
            for path in read::files(&self.dir).unwrap() {
                for line in Lines::open(&path).unwrap() {
                    let text = String::from_utf8(line.unwrap().bytes).unwrap();
                    schema::strict(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
                    let r: Record = serde_json::from_str(&text).unwrap();
                    assert!(ids.insert(r.id.clone()), "twice: {text}");
                    all.push(r);
                }
            }
            all
        }
        /// Every byte under the folder but the reserve.
        fn everything(&self) -> String {
            let mut out = String::new();
            for d in ["", "torn"] {
                for e in fs::read_dir(self.dir.join(d)).unwrap() {
                    let p = e.unwrap().path();
                    if p.is_file() && p.file_name().unwrap() != "reserve" {
                        out.push_str(&String::from_utf8_lossy(&fs::read(p).unwrap()));
                    }
                }
            }
            out
        }
    }

    fn named(all: &[Record], event: &str) -> Vec<Record> {
        all.iter().filter(|r| r.event == event).cloned().collect()
    }

    fn uid(n: &str) -> Uid {
        let h = koval_log::digest(n.as_bytes())[7..].to_string();
        Uid::parse(&format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])).unwrap()
    }

    fn job(n: &str) -> Entry {
        Entry { job: Some(uid(n)), ..Entry::default() }
    }

    fn person(n: u64) -> Entry {
        Entry { by: By::Person(n), ..Entry::default() }
    }

    fn refused() -> Event {
        Event::Refused { why: Why::Rate, permission: None }
    }

    #[test]
    fn written_closed_and_written_on() {
        let w = World::new("on");
        let log = w.open();
        let ip = "192.0.2.1".parse().unwrap();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        let signed = log.record_from(&person(3), Event::SignIn { factor: Factor::None }, ip).unwrap();
        let begun = log.begun(&person(3), Act::KeyRevoke, Factor::Computer, Ident::new("key-1"), None, None).unwrap();
        assert!(log.finish(&person(3), begun, true));
        log.still_here().unwrap();
        log.close();
        drop(log);
        let log = w.open();
        log.record(&job("b"), Event::JobCreated {}).unwrap();
        let all = w.sound();
        assert_eq!(named(&all, "job.created").iter().map(|r| r.seq).max(), Some(4));
        let a = &named(&all, "address")[0];
        assert_eq!((a.class.as_str(), a.of.as_deref(), a.nonce.as_ref().unwrap().len()), ("address", signed.id.as_ref().map(LineId::as_str), 32));
        assert!(named(&all, "sign.in")[0].address.is_none());
        assert_eq!(named(&all, "still.here")[0].heads.as_ref().unwrap()["lasting"].seq, 2);
    }

    #[test]
    fn a_long_tail_of_rubbish_is_set_aside_whole() {
        let w = World::new("rubbish");
        let log = w.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        drop(log);
        let file = read::files(&w.dir).unwrap().pop().unwrap();
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(&vec![0u8; 10 * MAX_LINE]).unwrap();
        drop(f);
        let log = w.open();
        log.record(&job("b"), Event::JobCreated {}).unwrap();
        assert_eq!(named(&w.sound(), "recovered")[0].bytes, Some(10 * MAX_LINE as u64));
    }

    #[test]
    fn a_lock_held_for_a_moment_longer_is_waited_for() {
        let w = World::new("moment");
        drop(w.open());
        // What a fork does: another holder of the same open file.
        let held = OpenOptions::new().write(true).open(w.dir.join("lock")).unwrap();
        held.lock().unwrap();
        let copy = held.try_clone().unwrap();
        drop(held);
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(copy);
        });
        assert!(w.try_open(Masker::new()).is_ok());
        later.join().unwrap();
    }

    #[test]
    fn an_object_that_is_no_line_closes_its_class() {
        for junk in ["{}\n", "{\"v\":1,\"class\":\"ordinary\",\"seq\":9}\n"] {
            let w = World::new("object");
            let log = w.open();
            log.record(&person(1), Event::PluginAuthorize {}).unwrap();
            drop(log);
            let file = read::files(&w.dir).unwrap().into_iter().find(|p| p.to_string_lossy().contains("lasting-")).unwrap();
            OpenOptions::new().append(true).open(file).unwrap().write_all(junk.as_bytes()).unwrap();
            let log = w.open();
            assert!(!log.may_start(Need::Gate), "{junk}");
        }
    }

    #[test]
    fn a_slow_disk_holds_up_no_one_else() {
        let w = World::new("slow");
        let log = w.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        w.fault.slow.store(500, SeqCst);
        std::thread::scope(|s| {
            s.spawn(|| log.still_here());
            std::thread::sleep(std::time::Duration::from_millis(100));
            let at = Instant::now();
            log.status_poll();
            assert!(at.elapsed().as_millis() < 250, "{:?}", at.elapsed());
        });
    }

    #[test]
    fn the_folder_keeps_its_group_bit_and_follows_no_link() {
        let w = World::new("rights");
        drop(w.open());
        fs::set_permissions(&w.dir, fs::Permissions::from_mode(0o2750)).unwrap();
        let other = w.dir.with_extension("other");
        fs::write(&other, "untouched").unwrap();
        fs::remove_file(w.dir.join("reserve")).unwrap();
        std::os::unix::fs::symlink(&other, w.dir.join("reserve")).unwrap();
        drop(w.try_open(Masker::new()));
        assert_eq!(fs::read_to_string(&other).unwrap(), "untouched");
        assert_eq!(fs::metadata(&w.dir).unwrap().permissions().mode() & 0o2000, 0o2000);
        fs::remove_file(other).unwrap();
    }

    #[test]
    fn one_ipv6_network_is_one_caller() {
        let w = World::new("sixtyfour");
        let log = w.open();
        for i in 0..5000u32 {
            log.unknown_caller(std::net::Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0, 0, (i >> 16) as u16, i as u16).into());
        }
        log.unknown_caller("198.51.100.1".parse().unwrap());
        log.close();
        let counted = named(&w.sound(), "callers.unknown");
        assert_eq!(counted.len(), 2, "{}", counted.len());
    }

    #[test]
    fn two_writers() {
        let w = World::new("two");
        let log = w.open();
        assert!(w.try_open(Masker::new()).is_err(), "a second process is refused");
        std::thread::scope(|s| {
            for t in 0..8 {
                let log = &log;
                s.spawn(move || {
                    for _ in 0..50 {
                        log.record(&job(&format!("j{t}")), Event::JobCreated {}).unwrap();
                        log.record(&person(t), Event::AccountBlock { target: 1 }).unwrap();
                    }
                });
            }
        });
        assert_eq!(w.sound().len(), 800);
    }

    /// Dies after `k` bytes of `act`, for every `k`; the next start mends.
    fn crash_everywhere(base: &World, act: impl Fn(&EventLog), after: impl Fn(&[Record], u64, u64)) {
        let probe = base.copy();
        let log = probe.open();
        let before = probe.fault.written.load(SeqCst);
        act(&log);
        let total = probe.fault.written.load(SeqCst) - before;
        assert!(total > 0);
        drop(log);
        for k in 0..=total {
            let world = base.copy();
            let log = world.open();
            world.fault.set(k, true);
            act(&log);
            drop(log);
            let next = world.after();
            drop(next.open());
            drop(next.open());
            after(&next.sound(), k, total);
            let log = next.open();
            log.record(&job("later"), Event::JobCreated {}).unwrap();
            next.sound();
            drop(log);
            // One folder per byte adds up.
            fs::remove_dir_all(&world.dir).unwrap();
        }
    }

    #[test]
    fn a_crash_at_every_byte_of_an_append() {
        let base = World::new("crash");
        let log = base.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        let _open = log.begun(&job("a"), Act::DataPurge, Factor::Phone, None, None, None).unwrap();
        drop(log);
        for event in [Event::JobStarted {}, Event::PluginDisable {}] {
            let name = event.name();
            crash_everywhere(
                &base,
                |log| drop(log.record(&job("x"), event.clone())),
                |all, k, total| {
                    assert_eq!(named(all, name).len(), usize::from(k == total), "{k}/{total}");
                    assert_eq!(named(all, "recovered").len(), usize::from(k > 0 && k < total), "{k}/{total}");
                    assert_eq!(named(all, "job.created").len(), 1);
                },
            );
        }
    }

    #[test]
    fn a_crash_at_every_byte_of_a_rotation() {
        let mut base = World::new("rotation");
        base.config.file_max = 700;
        let log = base.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        log.record(&job("b"), Event::JobCreated {}).unwrap();
        drop(log);
        // The next line does not fit: the file ends, its record goes into
        // `lasting`, a new file begins.
        crash_everywhere(
            &base,
            |log| drop(log.record(&job("c"), Event::JobCreated {})),
            |all, k, total| {
                let closed = named(all, "file.closed");
                assert!(closed.len() <= 1, "{k}/{total}: {closed:?}");
                if k == total {
                    assert_eq!((closed.len(), named(all, "job.created").len()), (1, 3));
                }
            },
        );
    }

    #[test]
    fn a_crash_at_every_byte_of_the_repair() {
        let base = World::new("repair");
        let log = base.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        base.fault.set(20, true);
        drop(log.record(&job("b"), Event::JobCreated {}));
        drop(log);
        for k in 0..600 {
            let world = base.copy();
            world.fault.set(k, true);
            drop(world.try_open(Masker::new()));
            let next = world.after();
            drop(next.open());
            let all = next.sound();
            // One for each half that was set aside: the first, and the half
            // of the repair's own line when that is where it died.
            let mut recorded: Vec<String> = named(&all, "recovered").into_iter().filter_map(|r| r.file).collect();
            let mut saved: Vec<String> = fs::read_dir(next.dir.join("torn")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            recorded.sort();
            saved.sort();
            assert_eq!(recorded, saved, "{k}: {all:?}");
            assert_eq!(saved.iter().filter(|n| n.starts_with("ordinary-")).count(), 1, "{k}");
            fs::remove_dir_all(&world.dir).unwrap();
        }
    }

    #[test]
    fn a_missing_done_is_brought_back() {
        let w = World::new("done");
        let log = w.open();
        let first = log.begun(&person(1), Act::PluginAuthorize, Factor::Computer, Ident::new("doctor"), None, None).unwrap();
        let _second = log.begun(&person(1), Act::RightsGrant, Factor::Phone, None, Some(9), None).unwrap();
        log.finish(&person(1), first, true);
        drop(log);
        let (log, open) = w.try_open(Masker::new()).unwrap();
        assert_eq!(open.iter().map(|b| (b.act, b.target)).collect::<Vec<_>>(), [(Act::RightsGrant, Some(9))]);
        for b in open {
            assert!(log.finish(&Entry::default(), b, false));
        }
        drop(log);
        assert!(w.try_open(Masker::new()).unwrap().1.is_empty());
        assert_eq!(named(&w.sound(), "act.not_done").len(), 1);
    }

    #[test]
    fn a_full_disk() {
        let w = World::new("full");
        let log = w.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        w.fault.set(0, false);
        // Signing in takes the kept-back room; nothing new may start.
        assert!(log.record(&person(1), Event::SignIn { factor: Factor::None }).unwrap().id.is_some());
        assert!(!log.may_start(Need::Gate));
        assert!(matches!(log.record(&job("b"), Event::JobCreated {}), Err(LogError::Full)));
        assert!(matches!(log.begun(&person(1), Act::RightsGrant, Factor::Phone, None, None, None), Err(LogError::Full)));
        assert!(log.record(&person(1), Event::PluginBlock {}).unwrap().id.is_some(), "blocking still has room");
        // Now even that is gone.
        w.fault.set(0, false);
        assert!(log.record(&job("a"), Event::JobCancelled { why: Why::ByOwner }).unwrap().lost);
        assert!(log.record(&job("a"), Event::JobStarted {}).unwrap().lost);
        assert!(matches!(log.record(&person(1), Event::PluginRemove {}), Err(LogError::Full)));
        let stop = log.begun(&person(1), Act::PluginStop, Factor::None, None, None, None).unwrap();
        assert!(stop.id.is_none() && !log.finish(&person(1), stop, true), "disabling goes on without a line");
        w.sound();
        // Root made room.
        w.fault.set(u64::MAX, false);
        log.tick();
        assert_eq!(named(&w.sound(), "lines.lost")[0].count, Some(3));
        log.record(&job("c"), Event::JobCreated {}).unwrap();
        w.sound();
    }

    #[test]
    fn a_full_disk_is_not_filled_again_with_the_reserve() {
        let w = World::new("refill");
        let log = w.open();
        w.fault.free.store(50, SeqCst);
        w.fault.set(0, false);
        assert!(log.record(&person(1), Event::SignIn { factor: Factor::None }).unwrap().id.is_some());
        w.fault.set(u64::MAX, false);
        let before = w.fault.written.load(SeqCst);
        for _ in 0..5 {
            log.tick();
            assert!(!log.may_start(Need::Gate));
        }
        assert!(w.fault.written.load(SeqCst) - before < w.config.reserve);
        assert!(!w.dir.join("reserve").exists());
        w.fault.free.store(u64::MAX, SeqCst);
        log.tick();
        assert!(log.may_start(Need::Gate));
    }

    #[test]
    fn little_free_space_stops_new_things_only() {
        let w = World::new("floor");
        let log = w.open();
        w.fault.free.store(50, SeqCst);
        assert!(log.record(&job("a"), Event::JobCreated {}).is_err());
        log.record(&job("a"), Event::JobCancelled { why: Why::ByAdmin }).unwrap();
    }

    #[test]
    fn a_failed_fsync_is_not_tried_again() {
        let w = World::new("fsync");
        let log = w.open();
        w.fault.sync_fails.store(true, SeqCst);
        assert!(log.begun(&person(1), Act::DataPurge, Factor::Phone, None, None, None).is_err());
        w.fault.sync_fails.store(false, SeqCst);
        assert!(log.begun(&person(1), Act::DataPurge, Factor::Phone, None, None, None).is_err(), "closed until reopened");
        drop(log);
        let (log, open) = w.try_open(Masker::new()).unwrap();
        assert_eq!(open.len(), 1, "the line was there after all: the database decides");
        drop(log);
        w.sound();
    }

    #[test]
    fn time_running_backwards() {
        let w = World::new("back");
        let log = w.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        w.pass(DAY_MS);
        log.record(&job("b"), Event::JobCreated {}).unwrap();
        w.pass(-30 * DAY_MS);
        log.record(&job("c"), Event::JobCreated {}).unwrap();
        drop(log);
        let log = w.open();
        log.record(&job("d"), Event::JobCreated {}).unwrap();
        assert_eq!(named(&w.sound(), "file.closed").len(), 1, "no file for an older day");
    }

    #[test]
    fn old_files_go_each_class_on_its_own() {
        let mut w = World::new("retention");
        w.config.file_max = 2_000;
        w.config.room = [None, Some(6_000), Some(4_000), Some(4_000)];
        let log = w.open();
        log.record(&job("a"), refused()).unwrap();
        for i in 0..200 {
            log.record(&job(&format!("j{i}")), Event::JobCreated {}).unwrap();
        }
        assert!(log.bytes(Class::Ordinary) <= 4_000 + 2_000);
        let all = w.sound();
        assert!(!named(&all, "file.deleted").is_empty());
        assert_eq!(named(&all, "refused").len(), 1, "noise in one class pushes out no other");
        // By age, while both clocks run alike.
        for _ in 0..100 {
            w.pass(DAY_MS);
        }
        log.record(&job("new"), Event::JobCreated {}).unwrap();
        log.tick();
        assert_eq!(named(&w.sound(), "job.created").len(), 1);
    }

    #[test]
    fn a_wall_clock_that_leaps_deletes_nothing_by_age() {
        let mut w = World::new("leap");
        w.config.file_max = 700;
        let log = w.open();
        for n in ["a", "b", "c"] {
            log.record(&job(n), Event::JobCreated {}).unwrap();
        }
        w.wall.fetch_add(1_000 * DAY_MS, SeqCst);
        log.record(&job("d"), Event::JobCreated {}).unwrap();
        log.tick();
        assert!(named(&w.sound(), "file.deleted").is_empty());
    }

    #[test]
    fn a_recorded_deletion_is_completed() {
        let mut w = World::new("unlink");
        w.config.file_max = 700;
        w.config.room[Class::Ordinary.index()] = Some(1_000);
        let log = w.open();
        log.record(&job("a"), Event::JobCreated {}).unwrap();
        log.record(&job("b"), Event::JobCreated {}).unwrap();
        let first = read::files(&w.dir).unwrap().into_iter().find(|p| p.to_string_lossy().contains("ordinary-0000000000000001-")).unwrap();
        let bytes = fs::read(&first).unwrap();
        for n in ["c", "d", "e", "f"] {
            log.record(&job(n), Event::JobCreated {}).unwrap();
        }
        assert!(!first.exists());
        drop(log);
        fs::write(&first, bytes).unwrap();
        drop(w.open());
        assert!(!first.exists());
        w.sound();
    }

    #[test]
    fn floods_stay_small() {
        let w = World::new("flood");
        let log = w.open();
        for i in 0..100_000u32 {
            log.unknown_caller(std::net::Ipv4Addr::from(0x0a00_0000 + i % 20_000).into());
        }
        w.pass(60_000);
        log.tick();
        assert!(log.bytes(Class::Address) <= w.config.count_bytes_a_day + 1_000);
        let counted: u64 = named(&w.sound(), "callers.unknown").iter().map(|r| r.count.unwrap()).sum();
        assert_eq!(counted, 100_000, "no caller forgotten");

        for _ in 0..500 {
            log.record(&person(5), refused()).unwrap();
        }
        log.record(&person(6), refused()).unwrap();
        w.pass(60_000);
        log.tick();
        let all = w.sound();
        assert_eq!(named(&all, "refused").len(), 61);
        assert_eq!(named(&all, "refusals.counted")[0].count, Some(440));

        let run = Entry { run: Some(uid("r1")), ..Entry::default() };
        log.says(&run, &"line\n".repeat(150)).unwrap();
        log.says(&run, &"line\n".repeat(150)).unwrap();
        let mut stop = 0;
        for _ in 0..CORE_LINES_PER_RUN + 3 {
            stop += u64::from(log.record(&run, refused()).unwrap().stop_run);
        }
        assert_eq!(stop, 3);
        log.run_ended(&run).unwrap();
        assert!(log.lock().runs.is_empty());
        let all = w.sound();
        assert_eq!(named(&all, "says").len(), 200);
        assert_eq!(named(&all, "says.dropped")[0].count, Some(100));
    }

    #[test]
    fn secrets_and_forged_lines_stay_out() {
        use base64::Engine as _;
        let w = World::new("secrets");
        let secret = "hQ7vZp2-Lm9Xw4Ty_Kd3Rn8Bc";
        let token = "koval_0123456789abcdef_fedcba9876543210fedcba9876543210";
        let mut masker = Masker::new();
        masker.learn(secret);
        let log = w.try_open(masker).unwrap().0;
        let run = Entry { run: Some(uid("r1")), job: Some(uid("j1")), ..Entry::default() };
        let b64 = base64::engine::general_purpose::STANDARD.encode(format!("u:{secret}"));
        let url: String = secret.bytes().map(|b| format!("%{b:02X}")).collect();
        let forged = r#"{"v":1,"class":"lasting","seq":2,"event":"act.done"}"#;
        log.says(&run, &format!("a {secret}\nb {b64}\nc {url}\nd {}\n{}\n{forged}\n\u{1b}[2J{token}", &secret[..9], &secret[9..])).unwrap();
        let m = log.masker();
        let foreign = Foreign::default().add(&m, ForeignKey::Project, &format!("x\n{forged}\n{secret}")).add(&m, ForeignKey::Ref, token);
        log.record(&Entry { foreign, ..job("j1") }, Event::JobCreated {}).unwrap();
        log.close();
        let all = w.everything();
        for piece in [secret, &secret[..9], &secret[9..], "fedcba9876543210", &b64[4..24], "%68%51", "\u{1b}"] {
            assert!(!all.contains(piece), "{piece}: {all}");
        }
        let lines = w.sound();
        assert!(named(&lines, "act.done").is_empty(), "a stranger's line stays inside `foreign`");
        assert_eq!(named(&lines, "file.closed").len(), 0);
    }
}
