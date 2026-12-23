//! `koval probe`: the hardware profile of this machine, measured here or read from a file, for people and,
//! with `--json`, for programs.

use std::sync::atomic::AtomicUsize;
use koval_core::error::{ErrorCode, KovalError};
use schema::HardwareProfile;

/// The command has no Ctrl+C handling of its own: Ctrl+C ends it.
static NO_INTERRUPTS: AtomicUsize = AtomicUsize::new(0);

pub fn measure(level: &str, cache: Option<String>, progress: bool) -> Result<HardwareProfile, KovalError> {
    let level = probe::Level::parse(level)
        .ok_or_else(|| KovalError::new(ErrorCode::UsageGeneric, format!("unknown level '{level}' (quick, standard or full)")))?;
    let options = probe::Options { level, cache: cache.map(Into::into), disk_dir: None };
    let say: fn(&str) = if progress { |line| eprintln!("{line}") } else { |_| {} };
    Ok(probe::run(options, &NO_INTERRUPTS, say))
}

pub fn save(path: &str, profile: &HardwareProfile) -> Result<(), KovalError> {
    let text = serde_json::to_string_pretty(profile).map_err(|e| KovalError::new(ErrorCode::LocalIo, e.to_string()))?;
    std::fs::write(path, text + "\n").map_err(|e| KovalError::new(ErrorCode::LocalIo, format!("cannot write '{path}': {e}")))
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
        _ => "unknown".to_string(),
    }
}

/// Every member the JSON document has and a person can use; the CPU flags only as a count.
pub fn human(p: &HardwareProfile) -> String {
    let mut out = String::new();
    let mut line = |label: &str, text: String| out.push_str(&format!("{label:<13}{}\n", koval_core::text::one_line(&text)));
    let c = &p.cpu;
    let report = p.probe.as_ref();
    if let Some(model) = report.and_then(|r| r.cpu_model.clone()) {
        line("Processor:", model);
    }
    line("CPUs:", format!("{} logical, {} feature flags", c.core_count, c.flags.len()));
    let mhz = |f: Option<u64>| f.map_or_else(|| "unknown".to_string(), |f| format!("{f} MHz"));
    line("Frequency:", format!("base {}, maximum {}", mhz(c.cpu_base_freq_mhz), mhz(c.cpu_max_freq_mhz)));
    match &c.caches {
        Some(caches) => {
            for k in caches {
                let shared = k.shared_cpus.map_or_else(String::new, |n| format!(", shared by {n}"));
                line("Cache:", format!("L{} {} {}{shared}", k.level, k.kind, size(k.size_bytes)));
            }
        }
        None => line("Cache:", "unknown".to_string()),
    }
    if let Some(k) = &c.kernel_version {
        line("Kernel:", k.clone());
    }
    let m = &p.memory;
    line("Memory:", format!("{} total, {} free", size(m.total_bytes), size(m.available_bytes)));
    line("Copy speed:", value(Some(m.bandwidth_mbs), "MiB/s"));
    line(
        "Latency:",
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
    line("Disk:", format!("read {}, write {}{fs}", value(Some(s.read_speed_mbs), "MiB/s"), value(Some(s.write_speed_mbs), "MiB/s")));
    line("I/O:", format!("io_uring {}, O_DIRECT {}", s.io_uring, s.o_direct));
    for d in &p.gpu.devices {
        line("GPU:", format!("{} ({:04x}:{:04x})", d.name, d.vendor_id, d.device_id));
    }
    line("NUMA nodes:", p.numa.node_count.to_string());
    if let Some(r) = report {
        for k in &r.core_kinds {
            line("Core kind:", format!("{} CPUs, L1d {}, L2 {}", k.cpus, k.l1d_bytes.map_or("?".into(), size), k.l2_bytes.map_or("?".into(), size)));
        }
        for b in &r.bandwidth {
            line("Bandwidth:", format!("{:<3} {} thread(s): read {} MiB/s, write {} MiB/s", b.level, b.threads, b.read_mbs, b.write_mbs));
        }
        for s in &r.piece_sizes {
            line("Best piece:", format!("{:<6} {} thread(s): {}", s.job, s.threads, size(s.bytes)));
        }
        for d in &r.disk_reads {
            line("Disk reads:", format!("in {} requests: {} MiB/s", size(d.request_bytes), d.read_mbs));
        }
        line("Measured:", format!("level {}{}", r.level, if r.complete { "" } else { ", not complete" }));
        for s in &r.spread {
            line("Spread:", format!("{}: {} %", s.field, s.pct));
        }
        for u in &r.uncertain {
            line("Uncertain:", format!("{}: {}", u.field, u.reason));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_profile_says_unknown_and_not_zero() {
        let text = human(&HardwareProfile::default());
        assert!(text.contains("Cache:       unknown"), "{text}");
        assert!(text.contains("Copy speed:  unknown") && text.contains("read unknown"), "{text}");
    }
}
