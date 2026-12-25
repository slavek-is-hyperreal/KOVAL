//! `koval probe`: the hardware profile of this machine, measured here or read from a file, for people and,
//! with `--json`, for programs.

use std::sync::atomic::AtomicUsize;
use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang;
use koval_client::{text, tr, word};
use schema::HardwareProfile;

use crate::mode::Mode;

/// The command has no Ctrl+C handling of its own: Ctrl+C ends it.
static NO_INTERRUPTS: AtomicUsize = AtomicUsize::new(0);

pub fn measure(level: &str, cache: Option<String>, progress: bool) -> Result<HardwareProfile, KovalError> {
    let level = probe::Level::parse(level)
        .ok_or_else(|| KovalError::new(ErrorCode::UsageGeneric, text!("unknown level '{level}' (quick, standard or full)", level)))?;
    let options = probe::Options { level, cache: cache.map(Into::into), disk_dir: None };
    let say: fn(&str) = if progress { |line| eprintln!("{line}") } else { |_| {} };
    Ok(probe::run(options, &NO_INTERRUPTS, say))
}

/// The profile that `build` and `pgo instrument` send without `--profile`: this machine, measured now.
pub fn this_machine(mode: Mode) -> Result<HardwareProfile, KovalError> {
    if !mode.json {
        eprintln!("{}", tr!("Measuring this machine (for another machine use --profile)..."));
    }
    usable(measure("quick", None, mode.progress)?)
}

/// The probe never fails; a profile without CPU features would build for a machine nobody has.
fn usable(p: HardwareProfile) -> Result<HardwareProfile, KovalError> {
    if p.cpu.flags.is_empty() {
        return Err(KovalError::new(ErrorCode::UsageGeneric, text!("the processor features of this machine cannot be read"))
            .with_hint(text!("Use --profile FILE (written by `koval probe --save FILE` on the target machine).")));
    }
    Ok(p)
}

pub fn save(path: &str, profile: &HardwareProfile) -> Result<(), KovalError> {
    let text = serde_json::to_string_pretty(profile).map_err(|e| KovalError::new(ErrorCode::LocalIo, e.to_string()))?;
    std::fs::write(path, text + "\n").map_err(|e| KovalError::new(ErrorCode::LocalIo, text!("cannot write '{path}': {e}", path, e = lang::io(&e))))
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GiB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{} MiB", b >> 20),
        b => format!("{} KiB", b >> 10),
    }
}

/// A speed or time; 0 and nothing both mean "not measured".
fn value(v: Option<f64>, unit: &str) -> String {
    match v {
        Some(v) if v > 0.0 => format!("{v} {unit}"),
        _ => tr!("unknown"),
    }
}

fn yes_no(b: bool) -> &'static str {
    if b {
        word!("yes")
    } else {
        word!("no")
    }
}

/// Every member the JSON document has and a person can use; the CPU flags only as a count.
pub fn human(p: &HardwareProfile) -> String {
    let mut out = String::new();
    let mut line = |label: &str, text: String| out.push_str(&format!("{label:<12} {}\n", koval_client::text::one_line(&text)));
    let c = &p.cpu;
    let report = p.probe.as_ref();
    if let Some(model) = report.and_then(|r| r.cpu_model.clone()) {
        line(word!("Processor:"), model);
    }
    line(word!("CPUs:"), tr!("{core_count} logical, {count} feature flags", core_count = c.core_count, count = c.flags.len()));
    let mhz = |f: Option<u64>| f.map_or_else(|| tr!("unknown"), |f| format!("{f} MHz"));
    line(word!("Frequency:"), tr!("base {cpu_base_freq_mhz}, maximum {cpu_max_freq_mhz}", cpu_base_freq_mhz = mhz(c.cpu_base_freq_mhz), cpu_max_freq_mhz = mhz(c.cpu_max_freq_mhz)));
    match &c.caches {
        Some(caches) => {
            for k in caches {
                let shared = k.shared_cpus.map_or_else(String::new, |n| tr!(", shared by {n}", n));
                line(word!("Cache:"), format!("L{} {} {}{shared}", k.level, k.kind, size(k.size_bytes)));
            }
        }
        None => line(word!("Cache:"), tr!("unknown")),
    }
    if let Some(k) = &c.kernel_version {
        line(word!("Kernel:"), k.clone());
    }
    let m = &p.memory;
    line(word!("Memory:"), tr!("{total_bytes} total, {available_bytes} free", total_bytes = size(m.total_bytes), available_bytes = size(m.available_bytes)));
    line(word!("Copy speed:"), value(Some(m.bandwidth_mbs), "MiB/s"));
    line(
        word!("Latency:"),
        format!(
            "L1 {}, L2 {}, L3 {}, RAM {}",
            value(m.latency_ns_l1, "ns"),
            value(m.latency_ns_l2, "ns"),
            value(m.latency_ns_l3, "ns"),
            value(m.latency_ns_ram, "ns")
        ),
    );
    let s = &p.storage;
    let fs = report.and_then(|r| r.disk_filesystem.as_deref()).map_or_else(String::new, |f| format!(" ({f})"));
    line(word!("Disk:"), tr!("read {read_speed_mbs}, write {write_speed_mbs}{fs}", read_speed_mbs = value(Some(s.read_speed_mbs), "MiB/s"), write_speed_mbs = value(Some(s.write_speed_mbs), "MiB/s"), fs));
    line("I/O:", format!("io_uring {}, O_DIRECT {}", yes_no(s.io_uring), yes_no(s.o_direct)));
    for d in &p.gpu.devices {
        line(word!("GPU:"), format!("{} ({:04x}:{:04x})", d.name, d.vendor_id, d.device_id));
    }
    line(word!("NUMA nodes:"), p.numa.node_count.to_string());
    if let Some(r) = report {
        for k in &r.core_kinds {
            line(word!("Core kind:"), tr!("{cpus} CPUs, L1d {l1d_bytes}, L2 {l2_bytes}", cpus = k.cpus, l1d_bytes = k.l1d_bytes.map_or("?".into(), size), l2_bytes = k.l2_bytes.map_or("?".into(), size)));
        }
        for b in &r.bandwidth {
            line(word!("Bandwidth:"), tr!("{level} {threads} thread(s): read {read_mbs} MiB/s, write {write_mbs} MiB/s", level = format!("{:<3}", b.level), threads = b.threads, read_mbs = b.read_mbs, write_mbs = b.write_mbs));
        }
        for s in &r.piece_sizes {
            line(word!("Best piece:"), tr!("{job} {threads} thread(s): {bytes}", job = format!("{:<6}", s.job), threads = s.threads, bytes = size(s.bytes)));
        }
        for d in &r.disk_reads {
            line(word!("Disk reads:"), tr!("in {request_bytes} requests: {read_mbs} MiB/s", request_bytes = size(d.request_bytes), read_mbs = d.read_mbs));
        }
        line(word!("Measured:"), tr!("level {level}{title}", level = r.level, title = if r.complete { "" } else { word!(", not complete") }));
        for s in &r.spread {
            line(word!("Spread:"), format!("{}: {} %", s.field, s.pct));
        }
        for u in &r.uncertain {
            line(word!("Uncertain:"), format!("{}: {}", u.field, probe::LANGUAGES.lookup(koval_client::lang::current(), &u.reason).unwrap_or(&u.reason)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measurement_without_cpu_features_is_not_sent() {
        let e = usable(HardwareProfile::default()).unwrap_err();
        assert_eq!(e.code, ErrorCode::UsageGeneric);
        assert!(e.effective_hint().contains("--profile"));
        let mut p = HardwareProfile::default();
        p.cpu.flags = vec!["sse2".into()];
        assert!(usable(p).is_ok());
    }

    #[test]
    fn an_empty_profile_says_unknown_and_not_zero() {
        let text = human(&HardwareProfile::default());
        assert!(text.contains("Cache:       unknown"), "{text}");
        assert!(text.contains("Copy speed:  unknown") && text.contains("read unknown"), "{text}");
    }
}
