use std::fs;
use schema::{CacheInfo, CoreKind, CpuProfile};

const SYS_CPU: &str = "/sys/devices/system/cpu";

fn read_khz_as_mhz(path: &str) -> Option<u64> {
    let khz = fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()?;
    (khz >= 1000).then_some(khz / 1000)
}

/// The CPU to measure on: the first of the allowed ones whose maximum frequency is within a tenth of the
/// highest, so that a hybrid CPU is measured on a fast core. The first allowed CPU on an ordinary machine.
pub fn measurement_cpu(allowed: &[usize]) -> usize {
    let freq = |c: usize| read_khz_as_mhz(&format!("{SYS_CPU}/cpu{c}/cpufreq/cpuinfo_max_freq"));
    let best = allowed.iter().filter_map(|&c| freq(c)).max();
    allowed
        .iter()
        .find(|&&c| best.is_none_or(|b| freq(c).is_some_and(|f| f * 10 >= b * 9)))
        .or(allowed.first())
        .copied()
        .unwrap_or(0)
}

/// Facts about `cpu`; the calling thread should already run on it (CPUID answers for the current CPU).
/// `core_count` is read by the caller before it pins itself.
pub fn collect(cpu: usize, core_count: usize) -> CpuProfile {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let dir = format!("{SYS_CPU}/cpu{cpu}");
    let caches = collect_caches(&format!("{dir}/cache"));
    let cache_line_size = fs::read_to_string(format!("{dir}/cache/index0/coherency_line_size"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .or_else(|| caches.as_ref()?.iter().find_map(|c| c.line_size));
    CpuProfile {
        flags: parse_flags(&cpuinfo),
        cache_topology: collect_cache_topology(&format!("{dir}/cache")),
        core_count,
        cache_line_size,
        kernel_version: fs::read_to_string("/proc/version").ok().and_then(|s| kernel_release(&s)),
        cpu_base_freq_mhz: read_khz_as_mhz(&format!("{dir}/cpufreq/base_frequency"))
            .or_else(cpuid_base_mhz)
            .or_else(|| brand_string().as_deref().and_then(mhz_in_brand)),
        cpu_max_freq_mhz: read_khz_as_mhz(&format!("{dir}/cpufreq/cpuinfo_max_freq")),
        caches,
    }
}

fn parse_flags(cpuinfo: &str) -> Vec<String> {
    cpuinfo
        .lines()
        .filter(|l| l.starts_with("flags") || l.starts_with("Features"))
        .find_map(|l| l.split_once(':'))
        .map(|(_, v)| v.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// `Linux version 6.1.0-18-686 (builder@host) (gcc ...) #1` -> `Linux version 6.1.0-18-686`: the rest names
/// whoever built the kernel and their machine.
fn kernel_release(proc_version: &str) -> Option<String> {
    let words: Vec<&str> = proc_version.split_whitespace().take(3).collect();
    (words.len() == 3).then(|| words.join(" "))
}

/// Name of the processor, for telling machines apart: the CPUID brand string, else what the kernel says.
pub fn model_name() -> Option<String> {
    if let Some(b) = brand_string() {
        return Some(b);
    }
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let field = |name: &str| {
        cpuinfo.lines().filter(|l| l.starts_with(name)).find_map(|l| l.split_once(':')).map(|(_, v)| v.trim().to_string())
    };
    field("model name").or_else(|| {
        let parts: Vec<String> = ["CPU implementer", "CPU part", "CPU revision"].iter().filter_map(|n| field(n)).collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    })
}

/// Frequency named in an Intel brand string (`... CPU @ 3.10GHz`, `... processor 900MHz`): the base frequency.
fn mhz_in_brand(brand: &str) -> Option<u64> {
    brand.split_whitespace().rev().find_map(|w| {
        let (num, mul) = w.strip_suffix("GHz").map(|n| (n, 1000.0)).or_else(|| w.strip_suffix("MHz").map(|n| (n, 1.0)))?;
        let mhz = num.parse::<f64>().ok()? * mul;
        (100.0..20_000.0).contains(&mhz).then(|| mhz.round() as u64)
    })
}

/// CPUs that differ in cache sizes or maximum frequency. Empty when all are alike or sysfs cannot tell.
pub fn core_kinds(allowed: &[usize]) -> Vec<CoreKind> {
    group_kinds(allowed.iter().map(|c| {
        let caches = read_sysfs_caches(&format!("{SYS_CPU}/cpu{c}/cache"));
        let size = |level| caches.iter().find(|x| x.level == level && x.kind != "instruction").map(|x| x.size_bytes);
        CoreKind {
            cpus: 1,
            l1d_bytes: size(1),
            l2_bytes: size(2),
            max_freq_mhz: read_khz_as_mhz(&format!("{SYS_CPU}/cpu{c}/cpufreq/cpuinfo_max_freq")),
        }
    }))
}

/// Same caches and a maximum frequency within a tenth: one kind (favoured cores differ by a few percent).
/// The kind carries the highest frequency of its CPUs.
fn group_kinds(cpus: impl Iterator<Item = CoreKind>) -> Vec<CoreKind> {
    let close = |a: Option<u64>, b: Option<u64>| match (a, b) {
        (Some(a), Some(b)) => a.min(b) * 10 >= a.max(b) * 9,
        (a, b) => a == b,
    };
    let mut kinds: Vec<CoreKind> = Vec::new();
    for c in cpus {
        match kinds.iter_mut().find(|k| (k.l1d_bytes, k.l2_bytes) == (c.l1d_bytes, c.l2_bytes) && close(k.max_freq_mhz, c.max_freq_mhz)) {
            Some(k) => {
                k.cpus += 1;
                k.max_freq_mhz = k.max_freq_mhz.max(c.max_freq_mhz);
            }
            None => kinds.push(c),
        }
    }
    if kinds.len() > 1 { kinds } else { Vec::new() }
}

fn collect_cache_topology(cache_dir: &str) -> String {
    let mut topology = Vec::new();
    for index in 0..8 {
        let rd = |f: &str| fs::read_to_string(format!("{cache_dir}/index{index}/{f}")).ok();
        if let (Some(level), Some(ty), Some(size)) = (rd("level"), rd("type"), rd("size")) {
            let ty_short = match ty.trim() {
                "Data" => "d",
                "Instruction" => "i",
                _ => "",
            };
            topology.push(format!("L{}{}:{}", level.trim(), ty_short, size.trim()));
        }
    }
    if topology.is_empty() { "Unknown".to_string() } else { topology.join(", ") }
}

/// Structured caches: sysfs first, CPUID (x86) when sysfs has none.
fn collect_caches(sysfs_dir: &str) -> Option<Vec<CacheInfo>> {
    let v = read_sysfs_caches(sysfs_dir);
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

/// L1 data cache named by a one-byte descriptor of CPUID leaf 2 (Intel SDM, "Encoding of CPUID Leaf 2
/// Descriptors"): (KiB, ways, line). Only the L1 data descriptors; L2 is read from leaf 0x80000006.
fn leaf2_l1d(descriptor: u8) -> Option<(u64, u32, u64)> {
    match descriptor {
        0x0a => Some((8, 2, 32)),
        0x0c => Some((16, 4, 32)),
        0x0d => Some((16, 4, 64)),
        0x0e => Some((24, 6, 64)),
        0x2c => Some((32, 8, 64)),
        0x60 => Some((16, 8, 64)),
        0x66 => Some((8, 4, 64)),
        0x67 => Some((16, 4, 64)),
        0x68 => Some((32, 4, 64)),
        _ => None,
    }
}

fn simple_cache(level: u8, kind: &str, kib: u64, ways: Option<u32>, line: u64) -> Option<CacheInfo> {
    (kib > 0).then(|| CacheInfo {
        level,
        kind: kind.to_string(),
        size_bytes: kib * 1024,
        line_size: (line > 0).then_some(line),
        associativity: ways,
        shared_cpus: None,
    })
}

/// Caches from the older leaves, for CPUs without leaf 4 / 0x8000001D. `leaf2` are the registers of leaf 2
/// (Intel), `l1` is ECX of 0x80000005 (AMD), `l2` and `l3` ECX and EDX of 0x80000006.
fn decode_old_caches(amd: bool, leaf2: [u32; 4], l1: u32, l2: u32, l3: u32) -> Vec<CacheInfo> {
    let l1d = if amd {
        let ways = Some((l1 >> 16) & 0xff).filter(|&w| w != 0 && w != 0xff);
        simple_cache(1, "data", (l1 >> 24) as u64, ways, (l1 & 0xff) as u64)
    } else {
        leaf2
            .iter()
            .enumerate()
            // A register with the top bit set holds nothing; the low byte of EAX is a count.
            .filter(|(_, reg)| **reg & 0x8000_0000 == 0)
            .flat_map(|(i, reg)| reg.to_le_bytes().into_iter().skip((i == 0) as usize))
            .find_map(leaf2_l1d)
            .and_then(|(kib, ways, line)| simple_cache(1, "data", kib, Some(ways), line))
    };
    let l2 = simple_cache(2, "unified", (l2 >> 16) as u64, None, (l2 & 0xff) as u64);
    let l3 = if amd { simple_cache(3, "unified", (l3 >> 18) as u64 * 512, None, (l3 & 0xff) as u64) } else { None };
    [l1d, l2, l3].into_iter().flatten().collect()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(unused_unsafe)] // `__cpuid_count` is a safe function since newer Rust versions, unsafe before
fn cpuid(leaf: u32, sub: u32) -> [u32; 4] {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::__cpuid_count;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::__cpuid_count;
    // SAFETY: CPUID exists on every x86 CPU Koval runs on (Pentium and later).
    let r = unsafe { __cpuid_count(leaf, sub) };
    [r.eax, r.ebx, r.ecx, r.edx]
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn cpuid(_: u32, _: u32) -> [u32; 4] {
    [0; 4]
}

fn cpuid_caches() -> Vec<CacheInfo> {
    let [max, b, c, d] = cpuid(0, 0);
    if max == 0 {
        return Vec::new();
    }
    let vendor = [b, d, c];
    let amd = vendor == [u32::from_le_bytes(*b"Auth"), u32::from_le_bytes(*b"enti"), u32::from_le_bytes(*b"cAMD")];
    let intel = vendor == [u32::from_le_bytes(*b"Genu"), u32::from_le_bytes(*b"ineI"), u32::from_le_bytes(*b"ntel")];
    let extended = cpuid(0x8000_0000, 0)[0];
    let leaf = if intel && max >= 4 {
        Some(4)
    } else if amd && extended >= 0x8000_001d {
        Some(0x8000_001d)
    } else {
        None
    };
    let mut out = Vec::new();
    if let Some(leaf) = leaf {
        for sub in 0..16 {
            let [a, b, c, _] = cpuid(leaf, sub);
            match decode_cpuid_cache(a, b, c) {
                Some(c) => out.push(c),
                None => break,
            }
        }
    }
    if out.is_empty() && (amd || intel) {
        let ext = |l: u32| if extended >= l { cpuid(l, 0) } else { [0; 4] };
        let leaf2 = if intel && max >= 2 { cpuid(2, 0) } else { [0; 4] };
        let six = ext(0x8000_0006);
        out = decode_old_caches(amd, leaf2, ext(0x8000_0005)[2], six[2], six[3]);
    }
    // CPUID gives the largest number of IDs that could share; a machine has no more than it has CPUs.
    // SAFETY: a plain query.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as u32;
    for c in &mut out {
        c.shared_cpus = c.shared_cpus.map(|n| n.min(online));
    }
    out
}

/// Base frequency of leaf 0x16 (Intel since Skylake).
fn cpuid_base_mhz() -> Option<u64> {
    if cpuid(0, 0)[0] < 0x16 {
        return None;
    }
    let mhz = (cpuid(0x16, 0)[0] & 0xffff) as u64;
    (mhz > 0).then_some(mhz)
}

fn brand_string() -> Option<String> {
    if cpuid(0x8000_0000, 0)[0] < 0x8000_0004 {
        return None;
    }
    let bytes: Vec<u8> = (0x8000_0002..=0x8000_0004).flat_map(|l| cpuid(l, 0)).flat_map(u32::to_le_bytes).collect();
    let s = String::from_utf8_lossy(&bytes).replace('\0', " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

/// `true` when the CPU says it runs under a hypervisor; `None` where it cannot be asked.
pub fn virtualized() -> Option<bool> {
    (cpuid(0, 0)[0] >= 1).then(|| cpuid(1, 0)[2] & (1 << 31) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn kernel_version_keeps_the_release_only() {
        assert_eq!(
            kernel_release("Linux version 5.15.0-72-generic (someone@somehost) (gcc 11) #79 SMP\n"),
            Some("Linux version 5.15.0-72-generic".to_string())
        );
        assert_eq!(kernel_release(""), None);
    }

    #[test]
    fn flags_of_x86_and_arm() {
        assert_eq!(parse_flags("processor : 0\nflags : sse sse2\nflags : avx\n"), ["sse", "sse2"]);
        assert_eq!(parse_flags("Features\t: half thumb\n"), ["half", "thumb"]);
        assert!(parse_flags("").is_empty());
    }

    #[test]
    fn favoured_cores_are_one_kind_and_small_cores_another() {
        let cpu = |l2: u64, mhz| CoreKind { cpus: 1, l1d_bytes: Some(32 << 10), l2_bytes: Some(l2), max_freq_mhz: Some(mhz) };
        assert!(group_kinds([cpu(1 << 20, 4700), cpu(1 << 20, 4800), cpu(1 << 20, 4700)].into_iter()).is_empty());
        let hybrid = group_kinds([cpu(2 << 20, 5200), cpu(2 << 20, 5100), cpu(4 << 20, 3900), cpu(4 << 20, 3900)].into_iter());
        assert_eq!(hybrid.iter().map(|k| (k.cpus, k.max_freq_mhz)).collect::<Vec<_>>(), [(2, Some(5200)), (2, Some(3900))]);
        assert_eq!(group_kinds([cpu(1, 3000), cpu(1, 2000)].into_iter()).len(), 2);
    }

    #[test]
    fn brand_string_frequencies() {
        assert_eq!(mhz_in_brand("Intel(R) Core(TM) i5-3450 CPU @ 3.10GHz"), Some(3100));
        assert_eq!(mhz_in_brand("Intel(R) Celeron(R) M processor 900MHz"), Some(900));
        assert_eq!(mhz_in_brand("AMD EPYC 9354P 32-Core Processor"), None);
    }

    /// Registers as a Celeron M (Dothan) gives them: leaf 2 names a 32 KiB L1 data cache (0x2c).
    #[test]
    fn old_leaves_of_intel_and_amd() {
        let v = decode_old_caches(false, [0x02b3_b001, 0x0000_00f0, 0, 0x2c04_307d], 0, 0x0200_8040, 0);
        assert_eq!((v[0].level, v[0].size_bytes, v[0].line_size), (1, 32 << 10, Some(64)));
        assert_eq!((v[1].level, v[1].size_bytes, v[1].line_size), (2, 512 << 10, Some(64)));
        assert_eq!(v.len(), 2);
        // AMD K8: L1d 64 KiB 2-way, L2 1 MiB, no L3.
        let v = decode_old_caches(true, [0; 4], 0x4002_0140, 0x0400_8140, 0);
        assert_eq!((v[0].size_bytes, v[0].associativity), (64 << 10, Some(2)));
        assert_eq!(v[1].size_bytes, 1 << 20);
        assert!(decode_old_caches(false, [0x8000_0000; 4], 0, 0, 0).is_empty());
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
