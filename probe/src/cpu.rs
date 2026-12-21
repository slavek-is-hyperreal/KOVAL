use std::fs;
use std::thread;
use schema::{CacheInfo, CpuProfile};

pub fn collect() -> CpuProfile {
    let core_count = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let flags = collect_cpu_flags();
    let cache_topology = collect_cache_topology();

    let cache_line_size = read_cache_line_size("/sys/devices/system/cpu/cpu0/cache/index0/coherency_line_size");
    let kernel_version = read_kernel_version("/proc/version");
    let cpu_base_freq_mhz = read_cpu_base_freq(
        "/sys/devices/system/cpu/cpu0/cpufreq/base_frequency",
        "/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_min_freq",
    );
    let cpu_max_freq_mhz = read_cpu_max_freq("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq");

    CpuProfile {
        flags,
        cache_topology,
        core_count,
        cache_line_size,
        kernel_version,
        cpu_base_freq_mhz,
        cpu_max_freq_mhz,
        caches: collect_caches(),
    }
}

fn collect_cpu_flags() -> Vec<String> {
    let mut flags = Vec::new();
    if let Ok(content) = fs::read_to_string("/proc/cpuinfo") {
        for line in content.lines() {
            if line.starts_with("flags") || line.starts_with("Features") {
                if let Some(pos) = line.find(':') {
                    let parts = line[pos + 1..]
                        .split_whitespace()
                        .map(|s| s.to_string())
                        .collect::<Vec<_>>();
                    flags = parts;
                    break;
                }
            }
        }
    }
    flags
}

fn collect_cache_topology() -> String {
    let mut topology = Vec::new();
    for index in 0..4 {
        let cache_dir = format!("/sys/devices/system/cpu/cpu0/cache/index{}", index);
        let level_path = format!("{}/level", cache_dir);
        let type_path = format!("{}/type", cache_dir);
        let size_path = format!("{}/size", cache_dir);

        if let (Ok(level), Ok(ty), Ok(size)) = (
            fs::read_to_string(level_path),
            fs::read_to_string(type_path),
            fs::read_to_string(size_path),
        ) {
            let level = level.trim();
            let ty = ty.trim();
            let size = size.trim();
            let ty_short = match ty {
                "Data" => "d",
                "Instruction" => "i",
                _ => "",
            };
            topology.push(format!("L{}{}:{}", level, ty_short, size));
        }
    }

    if topology.is_empty() {
        "Unknown".to_string()
    } else {
        topology.join(", ")
    }
}

/// Structured caches of CPU 0: sysfs first, CPUID (x86) when sysfs has none.
fn collect_caches() -> Option<Vec<CacheInfo>> {
    let v = read_sysfs_caches("/sys/devices/system/cpu/cpu0/cache");
    if !v.is_empty() {
        return Some(v);
    }
    let v = cpuid_caches();
    if v.is_empty() { None } else { Some(v) }
}

/// `32K`, `1024K`, `32M`, `16384` (bytes) -> bytes.
fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mul) = match s.chars().last()? {
        'K' | 'k' => (&s[..s.len() - 1], 1024),
        'M' | 'm' => (&s[..s.len() - 1], 1024 * 1024),
        'G' | 'g' => (&s[..s.len() - 1], 1024 * 1024 * 1024),
        _ => (s, 1),
    };
    num.parse::<u64>().ok()?.checked_mul(mul)
}

/// Number of CPUs in a kernel list such as `0-1,4,6-7`.
fn count_cpu_list(s: &str) -> Option<u32> {
    let mut n = 0u32;
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        n += match part.split_once('-') {
            Some((a, b)) => b.parse::<u32>().ok()?.checked_sub(a.parse::<u32>().ok()?)? + 1,
            None => { part.parse::<u32>().ok()?; 1 }
        };
    }
    if n == 0 { None } else { Some(n) }
}

fn read_sysfs_caches(dir: &str) -> Vec<CacheInfo> {
    let mut out = Vec::new();
    for index in 0..16 {
        let d = format!("{}/index{}", dir, index);
        let rd = |f: &str| fs::read_to_string(format!("{}/{}", d, f)).ok().map(|s| s.trim().to_string());
        let (Some(level), Some(ty), Some(size)) = (rd("level"), rd("type"), rd("size")) else { continue };
        let (Ok(level), Some(size_bytes)) = (level.parse::<u8>(), parse_size(&size)) else { continue };
        let kind = match ty.as_str() {
            "Data" => "data",
            "Instruction" => "instruction",
            "Unified" => "unified",
            _ => continue,
        };
        out.push(CacheInfo {
            level,
            kind: kind.to_string(),
            size_bytes,
            line_size: rd("coherency_line_size").and_then(|s| s.parse().ok()),
            associativity: rd("ways_of_associativity").and_then(|s| s.parse().ok()).filter(|&w| w > 0),
            shared_cpus: rd("shared_cpu_list").and_then(|s| count_cpu_list(&s)),
        });
    }
    out
}

/// One cache from the registers of CPUID leaf 4 (Intel) or 0x8000001D (AMD),
/// both laid out the same way. `None` for the end marker or a bad entry.
fn decode_cpuid_cache(eax: u32, ebx: u32, ecx: u32) -> Option<CacheInfo> {
    let kind = match eax & 0x1f {
        1 => "data",
        2 => "instruction",
        3 => "unified",
        _ => return None,
    };
    let line = (ebx & 0xfff) as u64 + 1;
    let parts = ((ebx >> 12) & 0x3ff) as u64 + 1;
    let ways = (ebx >> 22) as u64 + 1;
    let sets = ecx as u64 + 1;
    Some(CacheInfo {
        level: ((eax >> 5) & 7) as u8,
        kind: kind.to_string(),
        size_bytes: ways * parts * line * sets,
        line_size: Some(line),
        associativity: Some(ways as u32),
        shared_cpus: Some(((eax >> 14) & 0xfff) + 1),
    })
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(unused_unsafe)] // `__cpuid_count` is a safe function since newer Rust versions, unsafe before
fn cpuid_caches() -> Vec<CacheInfo> {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::__cpuid_count as cpuid;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::__cpuid_count as cpuid;
    // SAFETY: CPUID exists on every x86 CPU Koval runs on (Pentium and later).
    let (max, vendor) = unsafe {
        let r = cpuid(0, 0);
        (r.eax, [r.ebx, r.edx, r.ecx])
    };
    let amd = vendor == [u32::from_le_bytes(*b"Auth"), u32::from_le_bytes(*b"enti"), u32::from_le_bytes(*b"cAMD")];
    let intel = vendor == [u32::from_le_bytes(*b"Genu"), u32::from_le_bytes(*b"ineI"), u32::from_le_bytes(*b"ntel")];
    let leaf = if intel && max >= 4 {
        4
    } else if amd && unsafe { cpuid(0x8000_0000, 0).eax } >= 0x8000_001d {
        0x8000_001d
    } else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for sub in 0..16 {
        let r = unsafe { cpuid(leaf, sub) };
        match decode_cpuid_cache(r.eax, r.ebx, r.ecx) {
            Some(c) => out.push(c),
            None => break,
        }
    }
    out
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn cpuid_caches() -> Vec<CacheInfo> {
    Vec::new()
}

fn read_cache_line_size(path: &str) -> Option<u64> {
    let content = fs::read_to_string(path).ok()?;
    content.trim().parse::<u64>().ok()
}

fn read_kernel_version(path: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    content.lines().next().map(|line| line.trim().to_string())
}

fn read_cpu_base_freq(base_path: &str, fallback_path: &str) -> Option<u64> {
    if let Ok(content) = fs::read_to_string(base_path) {
        if let Ok(khz) = content.trim().parse::<u64>() {
            return Some(khz / 1000);
        }
    }
    if let Ok(content) = fs::read_to_string(fallback_path) {
        if let Ok(khz) = content.trim().parse::<u64>() {
            return Some(khz / 1000);
        }
    }
    None
}

fn read_cpu_max_freq(path: &str) -> Option<u64> {
    let content = fs::read_to_string(path).ok()?;
    let khz = content.trim().parse::<u64>().ok()?;
    Some(khz / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_temp_file(name: &str, content: &str) -> String {
        let temp_dir = std::env::temp_dir().join("koval_tests");
        let _ = fs::create_dir_all(&temp_dir);
        let file_path = temp_dir.join(name);
        fs::write(&file_path, content).unwrap();
        file_path.to_string_lossy().to_string()
    }

    #[test]
    fn test_read_cache_line_size() {
        // Valid
        let path = write_temp_file("coherency_line_size_valid", "64\n");
        assert_eq!(read_cache_line_size(&path), Some(64));

        // Invalid
        let path_invalid = write_temp_file("coherency_line_size_invalid", "abc\n");
        assert_eq!(read_cache_line_size(&path_invalid), None);

        // Missing
        assert_eq!(read_cache_line_size("/non/existing/path/cache_line"), None);
    }

    #[test]
    fn test_read_kernel_version() {
        // Valid
        let path = write_temp_file("version_valid", "Linux version 5.15.0-72-generic (buildd@boszo) (gcc version 11.3.0) #79-Ubuntu SMP \nAnother line");
        assert_eq!(read_kernel_version(&path), Some("Linux version 5.15.0-72-generic (buildd@boszo) (gcc version 11.3.0) #79-Ubuntu SMP".to_string()));

        // Missing
        assert_eq!(read_kernel_version("/non/existing/path/version"), None);
    }

    #[test]
    fn test_read_cpu_base_freq() {
        let path_base = write_temp_file("base_freq", "2400000\n");
        let path_fallback = write_temp_file("min_freq", "1000000\n");

        // Both present: uses base
        assert_eq!(read_cpu_base_freq(&path_base, &path_fallback), Some(2400));

        // Base missing, fallback present: uses fallback
        assert_eq!(read_cpu_base_freq("/non/existing/base", &path_fallback), Some(1000));

        // Base invalid, fallback present: uses fallback
        let path_invalid_base = write_temp_file("invalid_base_freq", "invalid\n");
        assert_eq!(read_cpu_base_freq(&path_invalid_base, &path_fallback), Some(1000));

        // Both missing
        assert_eq!(read_cpu_base_freq("/non/existing/base", "/non/existing/min"), None);
    }

    #[test]
    fn test_read_cpu_max_freq() {
        // Valid
        let path = write_temp_file("max_freq_valid", "4200000\n");
        assert_eq!(read_cpu_max_freq(&path), Some(4200));

        // Invalid
        let path_invalid = write_temp_file("max_freq_invalid", "xyz\n");
        assert_eq!(read_cpu_max_freq(&path_invalid), None);

        // Missing
        assert_eq!(read_cpu_max_freq("/non/existing/path/max_freq"), None);
    }

    fn fixture(name: &str, caches: &[(&str, &str, &str, &str, &str, &str)]) -> String {
        let root = std::env::temp_dir().join("koval_tests").join(name);
        let _ = fs::remove_dir_all(&root);
        for (i, (level, ty, size, line, ways, shared)) in caches.iter().enumerate() {
            let d = root.join(format!("index{}", i));
            fs::create_dir_all(&d).unwrap();
            for (f, v) in [("level", level), ("type", ty), ("size", size), ("coherency_line_size", line),
                           ("ways_of_associativity", ways), ("shared_cpu_list", shared)] {
                if !v.is_empty() { fs::write(d.join(f), format!("{}\n", v)).unwrap(); }
            }
        }
        root.to_string_lossy().to_string()
    }

    #[test]
    fn sysfs_intel_layout() {
        let dir = fixture("sysfs_intel", &[
            ("1", "Data", "48K", "64", "12", "0-1"),
            ("1", "Instruction", "32K", "64", "8", "0-1"),
            ("2", "Unified", "1280K", "64", "10", "0-1"),
            ("3", "Unified", "24576K", "64", "12", "0-15,32-47"),
        ]);
        let v = read_sysfs_caches(&dir);
        assert_eq!(v.len(), 4);
        assert_eq!(v[0], CacheInfo { level: 1, kind: "data".into(), size_bytes: 48 * 1024, line_size: Some(64), associativity: Some(12), shared_cpus: Some(2) });
        assert_eq!(v[1].kind, "instruction");
        assert_eq!(v[2].size_bytes, 1280 * 1024);
        assert_eq!(v[3].shared_cpus, Some(32));
    }

    #[test]
    fn sysfs_amd_layout_with_megabytes_and_missing_levels() {
        // AMD: L3 in M, no ways file on L1i; no L2 directory at all (index gap).
        let dir = fixture("sysfs_amd", &[
            ("1", "Data", "32K", "64", "8", "0,16"),
            ("1", "Instruction", "32K", "64", "", "0,16"),
            ("3", "Unified", "32M", "64", "16", "0-7,16-23"),
        ]);
        let v = read_sysfs_caches(&dir);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].associativity, None);
        assert_eq!(v[2].size_bytes, 32 * 1024 * 1024);
        assert_eq!(v[2].shared_cpus, Some(16));
        assert_eq!(v[0].shared_cpus, Some(2));
    }

    #[test]
    fn sysfs_missing_or_broken() {
        assert!(read_sysfs_caches("/non/existing/cache").is_empty());
        let dir = fixture("sysfs_broken", &[("x", "Data", "32K", "64", "8", "0"), ("1", "Trace", "32K", "", "", ""), ("2", "Unified", "oops", "", "", "")]);
        assert!(read_sysfs_caches(&dir).is_empty());
    }

    #[test]
    fn size_and_cpu_list_parsing() {
        assert_eq!(parse_size("32K\n"), Some(32768));
        assert_eq!(parse_size("2M"), Some(2 << 20));
        assert_eq!(parse_size("512"), Some(512));
        assert_eq!(parse_size(""), None);
        assert_eq!(count_cpu_list("0"), Some(1));
        assert_eq!(count_cpu_list("0-3,8"), Some(5));
        assert_eq!(count_cpu_list("3-1"), None);
        assert_eq!(count_cpu_list(""), None);
    }

    #[test]
    fn cpuid_decoding_intel_and_amd() {
        // Intel leaf 4: L1d 32K 8-way, 64 sets, 64 B line, shared by 2 logical CPUs.
        let c = decode_cpuid_cache(1 | (1 << 5) | (1 << 14), 63 | (7 << 22), 63).unwrap();
        assert_eq!((c.level, c.kind.as_str(), c.size_bytes, c.line_size, c.associativity, c.shared_cpus),
                   (1, "data", 32768, Some(64), Some(8), Some(2)));
        // AMD 0x8000001D: L3 unified 32 MiB, 16-way, 32768 sets, 16 sharing CPUs.
        let c = decode_cpuid_cache(3 | (3 << 5) | (15 << 14), 63 | (15 << 22), 32767).unwrap();
        assert_eq!((c.level, c.kind.as_str(), c.size_bytes, c.shared_cpus), (3, "unified", 32 << 20, Some(16)));
        // Type 0 ends the list.
        assert!(decode_cpuid_cache(0, 0, 0).is_none());
    }
}
