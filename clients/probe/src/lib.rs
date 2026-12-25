//! `koval-probe`: describes the machine it runs on as a Koval hardware profile
//! (docs/hardware-profile.md). Used by the probe binary and by `koval probe`.

mod bandwidth;
mod cpu;
mod gpu;
mod memory;
mod numa;
mod parallel;
mod pieces;
mod saved;
mod storage;
mod sys;

use koval_lang::{known, tr, word};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use schema::{HardwareProfile, MemoryProfile, ProbeReport, Spread, StorageProfile, Uncertain};

pub use saved::VERSION as MEASUREMENT_VERSION;

koval_lang::languages!("pl");

/// Reason given for values measured while other programs were running.
pub const BUSY: &str = known!("other programs were using the processor");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Level {
    /// A few seconds.
    #[default]
    Quick,
    /// About half a minute: bandwidths and piece sizes.
    Standard,
    /// At most five minutes: more rounds and sizes, disk reads of several sizes.
    Full,
}

impl Level {
    pub fn parse(s: &str) -> Option<Level> {
        match s {
            "quick" => Some(Level::Quick),
            "standard" => Some(Level::Standard),
            "full" => Some(Level::Full),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Quick => "quick",
            Level::Standard => "standard",
            Level::Full => "full",
        }
    }

    /// Seconds after which no new measurement starts.
    fn soft_limit(self) -> u64 {
        match self {
            Level::Quick => 20,
            Level::Standard => 45,
            Level::Full => 240,
        }
    }

    /// Seconds after which the profile is written with what there is, whatever still runs.
    fn hard_limit(self) -> u64 {
        match self {
            Level::Quick => 60,
            Level::Standard => 90,
            Level::Full => 290,
        }
    }

    /// What to expect, for the progress lines.
    pub fn expected_seconds(self) -> u64 {
        match self {
            Level::Quick => 3,
            Level::Standard => 20,
            Level::Full => 70,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub level: Level,
    /// File in which the result is kept and from which it is taken again.
    pub cache: Option<PathBuf>,
    /// Directory for the disk test instead of the default.
    pub disk_dir: Option<PathBuf>,
}

struct Shared {
    profile: Mutex<HardwareProfile>,
    /// Everything of the quick level is in `profile`.
    quick_done: std::sync::atomic::AtomicBool,
}

/// Runs the probe. `interrupts` counts Ctrl+C: after the first one the longer measurements are dropped (the
/// quick ones are finished), after the second the profile is returned as it is. `say` gets progress lines.
pub fn run(options: Options, interrupts: &'static AtomicUsize, say: fn(&str)) -> HardwareProfile {
    let level = options.level;
    let started = Instant::now();
    let shared = Arc::new(Shared { profile: Mutex::new(HardwareProfile::default()), quick_done: Default::default() });
    let (done, finished) = mpsc::channel();
    let worker = shared.clone();
    let work_options = options.clone();
    // The measurements run beside this thread, so that the limit holds even when one of them hangs (a
    // driver, a network disk).
    std::thread::spawn(move || {
        Probe { options: work_options, shared: worker, interrupts, say, started }.measure();
        let _ = done.send(());
    });
    loop {
        match finished.recv_timeout(Duration::from_millis(50)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let stops = interrupts.load(Ordering::SeqCst);
        if stops >= 2 || (stops == 1 && shared.quick_done.load(Ordering::SeqCst)) || started.elapsed().as_secs() >= level.hard_limit() {
            break;
        }
    }
    let profile = match shared.profile.lock() {
        Ok(p) => p.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    if let (Some(path), true) = (&options.cache, profile.probe.as_ref().is_some_and(|p| p.complete)) {
        if let Err(e) = saved::store(path, &profile) {
            say(&tr!("the result could not be kept: {e}", e));
        }
    }
    profile
}

struct Probe {
    options: Options,
    shared: Arc<Shared>,
    interrupts: &'static AtomicUsize,
    say: fn(&str),
    started: Instant,
}

impl Probe {
    fn update(&self, f: impl FnOnce(&mut HardwareProfile)) {
        if let Ok(mut p) = self.shared.profile.lock() {
            f(&mut p);
        }
    }

    fn report(&self, f: impl FnOnce(&mut ProbeReport)) {
        self.update(|p| {
            if let Some(r) = p.probe.as_mut() {
                f(r)
            }
        });
    }

    fn doubt(&self, fields: &[&str], reason: &str) {
        self.report(|r| {
            for f in fields {
                if !r.uncertain.iter().any(|u| u.field == *f && u.reason == reason) {
                    r.uncertain.push(Uncertain { field: f.to_string(), reason: reason.to_string() });
                }
            }
        });
    }

    fn spread(&self, field: &str, pct: Option<f64>) {
        if let Some(pct) = pct {
            self.report(|r| r.spread.push(Spread { field: field.to_string(), pct: (pct * 10.0).round() / 10.0 }));
        }
    }

    fn stage(&self, what: &str) {
        let left = self.options.level.expected_seconds().saturating_sub(self.started.elapsed().as_secs()).max(1);
        (self.say)(&tr!("measuring {what} (about {left} s left)", what, left));
    }

    /// Ctrl+C or the time of the level is up: no further measurement starts.
    fn stop(&self) -> bool {
        self.interrupts.load(Ordering::SeqCst) > 0 || self.started.elapsed().as_secs() >= self.options.level.soft_limit()
    }

    fn measure(&self) {
        let level = self.options.level;
        let core_count = std::thread::available_parallelism().map_or(1, |n| n.get());
        let allowed = sys::allowed_cpus();
        let cpu = cpu::measurement_cpu(&allowed);
        // Threads for "all cores": as many as the process may really use (CPU set and quota).
        let all: Vec<usize> = if allowed.is_empty() { vec![cpu] } else { allowed.iter().copied().take(core_count).collect() };
        sys::pin(&[cpu]);

        // Facts first: they cost nothing and make even an interrupted result useful.
        let cpu_profile = cpu::collect(cpu, core_count);
        let (total, available) = memory::ram_sizes();
        let report = ProbeReport {
            version: saved::VERSION,
            level: level.name().to_string(),
            cpu_model: cpu::model_name(),
            virtualized: cpu::virtualized(),
            core_kinds: cpu::core_kinds(&allowed),
            ..Default::default()
        };
        let caches = cpu_profile.caches.clone().unwrap_or_default();
        let line = cpu_profile.cache_line_size.unwrap_or(64) as usize;
        self.update(|p| {
            p.cpu = cpu_profile;
            p.memory = MemoryProfile { total_bytes: total, available_bytes: available, ..Default::default() };
            p.storage = StorageProfile { io_uring: storage::io_uring_works(), ..Default::default() };
            p.numa = numa::collect();
            p.probe = Some(report);
        });

        if let Some(old) = self.options.cache.as_deref().and_then(saved::load) {
            let mut taken = false;
            self.update(|p| taken = saved::reuse(&old, p, level.name()));
            if taken {
                (self.say)(word!("using the result measured earlier on this machine"));
                self.update(|p| p.gpu = gpu::collect());
                return;
            }
        }

        // The first Ctrl+C does not cut the quick measurements short.
        let quick_stop = || self.interrupts.load(Ordering::SeqCst) > 1;
        self.stage(word!("memory latency and bandwidth"));
        let others = sys::Others::start();
        warm_up();
        let first = memory::latencies(&caches, available, line, 5, &quick_stop);
        let (bw, bw_spread) = bandwidth::copy_mbs(cpu, bandwidth::last_level(&caches), available, 8, &quick_stop);
        // Once more, later and on other buffers: disturbances only add time.
        sys::pin(&[cpu]);
        let lat = faster(first, memory::latencies(&caches, available, line, 5, &quick_stop));
        if level == Level::Full {
            self.spread("memory.bandwidth_mbs", bw_spread);
        }
        self.update(|p| {
            p.memory.latency_ns_l1 = lat[0].map(|x| round2(x.0));
            p.memory.latency_ns_l2 = lat[1].map(|x| round2(x.0));
            p.memory.latency_ns_l3 = lat[2].map(|x| round2(x.0));
            p.memory.latency_ns_ram = lat[3].map(|x| round2(x.0));
            p.memory.bandwidth_mbs = bw.round();
        });
        let memory_busy = others.busy();
        if memory_busy {
            self.doubt(&["memory.bandwidth_mbs", "memory.latency_ns_l1", "memory.latency_ns_l2", "memory.latency_ns_l3", "memory.latency_ns_ram"], BUSY);
        }

        self.stage(word!("the disk"));
        let disk = storage::measure(self.options.disk_dir.as_deref(), 16 << 20, false, &quick_stop);
        let virtualized = cpu::virtualized() == Some(true);
        self.update(|p| {
            p.storage.o_direct = disk.o_direct;
            p.storage.read_speed_mbs = disk.read_mbs.round();
            p.storage.write_speed_mbs = disk.write_mbs.round();
        });
        self.report(|r| r.disk_filesystem = disk.filesystem.clone());
        let doubt = disk.doubt.clone().or_else(|| virtualized.then(|| known!("a virtual disk may be cached by the host").to_string()));
        if let Some(why) = doubt {
            self.doubt(&["storage.o_direct", "storage.read_speed_mbs", "storage.write_speed_mbs"], &why);
        }

        self.update(|p| p.gpu = gpu::collect());
        self.shared.quick_done.store(true, Ordering::SeqCst);

        if level > Level::Quick {
            self.longer(&caches, line, cpu, &all, available);
        }
        let complete = !self.stop() || level == Level::Quick && !quick_stop();
        self.report(|r| r.complete = complete);
    }

    fn longer(&self, caches: &[schema::CacheInfo], line: usize, cpu: usize, all: &[usize], available: u64) {
        let full = self.options.level == Level::Full;
        let rounds = if full { 15 } else { 5 };
        let stop = || self.stop();
        let one = [cpu];
        let sets: Vec<&[usize]> = if all.len() > 1 { vec![&one, all] } else { vec![&one] };
        for cpus in &sets {
            if stop() {
                return;
            }
            self.stage(&tr!("bandwidth of every level, {count} thread(s)", count = cpus.len()));
            let others = sys::Others::start();
            let entries = bandwidth::levels(caches, available, cpus, rounds, &stop);
            if others.busy() {
                self.doubt(&["probe.bandwidth"], BUSY);
            }
            self.report(|r| r.bandwidth.extend(entries));
        }
        let data = (4 * bandwidth::last_level(caches)).clamp(16 << 20, 64 << 20).min((available / 8).max(1 << 20)) as usize;
        for cpus in &sets {
            for job in [pieces::Job::Seq, pieces::Job::Random] {
                if stop() {
                    return;
                }
                self.stage(&tr!("piece sizes, {count} thread(s)", count = cpus.len()));
                let others = sys::Others::start();
                let best = pieces::best(job, data, cpus, if full { 7 } else { 3 }, full, &stop);
                if others.busy() {
                    self.doubt(&["probe.piece_sizes"], BUSY);
                }
                if best.as_ref().is_some_and(|b| b.bytes == pieces::SMALLEST as u64) {
                    self.doubt(&["probe.piece_sizes"], known!("a best size is the smallest one tried: a smaller one may be better"));
                }
                self.report(|r| r.piece_sizes.extend(best));
            }
        }
        if !full || stop() {
            return;
        }
        self.stage(word!("memory latency again, with more rounds"));
        sys::pin(&one);
        let others = sys::Others::start();
        let lat = memory::latencies(caches, available, line, 25, &stop);
        let busy = others.busy();
        for (name, value) in ["l1", "l2", "l3", "ram"].iter().zip(lat) {
            self.spread(&format!("memory.latency_ns_{name}"), value.map(|x| x.1));
        }
        self.update(|p| {
            let m = &mut p.memory;
            let old = [m.latency_ns_l1, m.latency_ns_l2, m.latency_ns_l3, m.latency_ns_ram];
            let new: [Option<f64>; 4] = lat.map(|x| x.map(|x| round2(x.0)));
            let best: [Option<f64>; 4] = std::array::from_fn(|i| min_of(old[i], new[i]));
            [m.latency_ns_l1, m.latency_ns_l2, m.latency_ns_l3, m.latency_ns_ram] = best;
        });
        if busy {
            self.doubt(&["memory.latency_ns_l3", "memory.latency_ns_ram"], BUSY);
        }
        if stop() {
            return;
        }
        self.stage(word!("disk reads of several sizes"));
        let disk = storage::measure(self.options.disk_dir.as_deref(), 256 << 20, true, &stop);
        self.spread("storage.read_speed_mbs", disk.read_spread);
        self.report(|r| r.disk_reads = disk.reads);
    }
}

fn min_of(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    }
}

/// The faster of two measurements of each level.
fn faster(a: [memory::Latency; 4], b: [memory::Latency; 4]) -> [memory::Latency; 4] {
    std::array::from_fn(|i| match (a[i], b[i]) {
        (Some(x), Some(y)) => Some(if y.0 < x.0 { y } else { x }),
        (x, y) => x.or(y),
    })
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A processor at rest runs at a low clock; give the frequency governor something to react to.
fn warm_up() {
    let start = Instant::now();
    let mut x = 1u64;
    while start.elapsed() < Duration::from_millis(100) {
        for _ in 0..1000 {
            x = std::hint::black_box(x.wrapping_mul(3).wrapping_add(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_have_names_and_limits_under_five_minutes() {
        for l in [Level::Quick, Level::Standard, Level::Full] {
            assert_eq!(Level::parse(l.name()), Some(l));
            assert!(l.soft_limit() < l.hard_limit() && l.hard_limit() < 300);
        }
        assert_eq!(Level::parse("Full"), None);
        assert_eq!(Level::parse(""), None);
    }

    #[test]
    fn the_faster_measurement_wins() {
        let l = |x| Some((x, 0.0));
        assert_eq!(faster([l(2.0), l(1.0), None, None], [l(1.0), l(3.0), l(4.0), None]), [l(1.0), l(1.0), l(4.0), None]);
        assert_eq!(min_of(Some(2.0), None), Some(2.0));
    }

    #[test]
    fn a_quick_run_and_two_interrupts() {
        static NONE: AtomicUsize = AtomicUsize::new(0);
        static TWICE: AtomicUsize = AtomicUsize::new(2);
        let dir = std::env::temp_dir().join(format!("koval_run_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let options = Options { level: Level::Quick, cache: Some(dir.join("probe.json")), disk_dir: Some(dir.clone()) };
        let p = run(options.clone(), &NONE, |_| {});
        assert!(p.cpu.core_count >= 1 && !p.cpu.flags.is_empty() && p.memory.total_bytes > 0);
        assert!(p.probe.as_ref().unwrap().complete);
        assert!(dir.join("probe.json").exists());
        // Interrupted twice: returns at once with a profile that still reads.
        let started = Instant::now();
        let q = run(Options { level: Level::Full, cache: None, ..options }, &TWICE, |_| {});
        assert!(started.elapsed() < Duration::from_secs(20));
        let json = serde_json::to_string(&q).unwrap();
        assert!(serde_json::from_str::<HardwareProfile>(&json).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
