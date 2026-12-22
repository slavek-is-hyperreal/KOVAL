use std::fs;
use std::hint::black_box;
use std::time::Instant;
use schema::CacheInfo;

/// Loads per round. The fastest round counts, because every disturbance only adds time.
const STEPS: usize = 200_000;

/// Bytes to walk so that the loads are answered by the named level; `None`: the level is missing or unknown.
#[derive(Debug, PartialEq, Default)]
struct WorkingSets {
    l1: Option<usize>,
    l2: Option<usize>,
    l3: Option<usize>,
    ram: Option<usize>,
}

/// The geometric mean of a level and the one below it: clearly larger than the lower level, and small enough
/// that other programs in a shared cache and page-table walks disturb little. A level less than four times as
/// large as the one below cannot be told apart by size and is left out.
fn working_sets(caches: &[CacheInfo], available_bytes: u64) -> WorkingSets {
    let size = |level| {
        caches.iter().filter(|c| c.level == level && c.kind != "instruction").map(|c| c.size_bytes).find(|&b| b > 0)
    };
    let (l1, l2, l3) = (size(1), size(2), size(3));
    let above = |own: Option<u64>, below: Option<u64>| own.zip(below).filter(|(b, lower)| *b >= 4 * lower).map(|(b, lower)| (b * lower).isqrt() as usize);
    let last = l3.or(l2).or(l1).unwrap_or(32 << 20);
    // Four times the last level, 64 to 512 MiB; never more than a quarter of the free memory.
    let ram = (4 * last).clamp(64 << 20, 512 << 20);
    WorkingSets {
        l1: l1.map(|b| (b / 2) as usize),
        l2: above(l2, l1),
        l3: above(l3, l2.or(l1)),
        ram: (ram >= 2 * last && (available_bytes == 0 || available_bytes / 4 >= ram)).then_some(ram as usize),
    }
}

/// (`MemTotal`, memory a new program may take) in bytes; 0 when unknown. The second is `MemAvailable`
/// (before Linux 3.14: free plus page cache), and never more than a container's limit leaves.
pub fn ram_sizes() -> (u64, u64) {
    let (total, available) = parse_meminfo(&fs::read_to_string("/proc/meminfo").unwrap_or_default());
    (total, crate::sys::cgroup_free_bytes().map_or(available, |c| c.min(available)))
}

fn parse_meminfo(content: &str) -> (u64, u64) {
    let field = |name: &str| {
        content
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .map(|kib| kib * 1024)
    };
    let available = field("MemAvailable")
        .or_else(|| Some(field("MemFree")? + field("Cached").unwrap_or(0)))
        .unwrap_or(0);
    (field("MemTotal").unwrap_or(0), available)
}

/// Buffers tried per level. L2 and L3 are indexed by physical address: a buffer whose pages happen to fall on
/// the same sets measures them too slow for as long as it lives, so several buffers are tried.
const PLACEMENTS: [usize; 4] = [1, 5, 3, 1];

/// One latency in nanoseconds per load, and how far the median round was from the fastest, percent.
pub type Latency = Option<(f64, f64)>;

/// The four latencies, in the order L1, L2, L3, RAM.
pub fn latencies(caches: &[CacheInfo], available_bytes: u64, line: usize, rounds: usize, stop: &dyn Fn() -> bool) -> [Latency; 4] {
    let w = working_sets(caches, available_bytes);
    let sets = [w.l1, w.l2, w.l3, w.ram];
    std::array::from_fn(|i| sets[i].filter(|_| !stop()).and_then(|b| measure_latency_ns(b, line, STEPS, rounds, PLACEMENTS[i])))
}

pub fn build_pointer_chase_chain(buf: &mut [usize]) -> usize {
    let n = buf.len();
    if n == 0 {
        return 0;
    }
    if n == 1 {
        buf[0] = 0;
        return 1;
    }

    // Create indices 1..n
    let mut indices: Vec<usize> = (1..n).collect();

    // Shuffle with xorshift64*; the upper bits are the good ones, on 32-bit targets too.
    let mut state = 0x517c_c1b7_2722_0a95u64;
    for i in (1..indices.len()).rev() {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let j = ((state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) % (i as u64 + 1)) as usize;
        indices.swap(i, j);
    }

    // Build cycle: 0 -> indices[0] -> indices[1] -> ... -> indices[n-2] -> 0
    buf[0] = indices[0];
    for i in 0..n-2 {
        buf[indices[i]] = indices[i+1];
    }
    buf[indices[n-2]] = 0;

    n
}

/// The chain of nodes, spread out to one per cache line. `None` when there is no memory for it.
fn chain(nodes: usize, line: usize) -> Option<Vec<usize>> {
    let stride = line / std::mem::size_of::<usize>();
    let mut buf: Vec<usize> = Vec::new();
    buf.try_reserve_exact(nodes * stride).ok()?;
    buf.resize(nodes * stride, 0);
    let mut order = Vec::new();
    order.try_reserve_exact(nodes).ok()?;
    order.resize(nodes, 0);
    build_pointer_chase_chain(&mut order);
    for (node, next) in order.iter().enumerate() {
        buf[node * stride] = next * stride;
    }
    Some(buf)
}

/// Time of one dependent load while walking `working_set_bytes` in random order, one load per cache line:
/// the fastest of `rounds` rounds over each of `placements` buffers.
pub fn measure_latency_ns(working_set_bytes: usize, line: usize, steps: usize, rounds: usize, placements: usize) -> Latency {
    let line = if (16..=512).contains(&line) { line } else { 64 };
    let nodes = working_set_bytes / line;
    if nodes == 0 || steps == 0 {
        return None;
    }
    let mut times = Vec::new();
    // Earlier buffers stay, so that each new one gets other pages.
    let mut kept = Vec::new();
    for _ in 0..placements {
        let Some(buf) = chain(nodes, line) else { break };
        // Warm up: one whole round, so that the timed loads find the data where it belongs.
        let mut curr = 0;
        for _ in 0..nodes {
            curr = black_box(buf[curr]);
        }
        for _ in 0..rounds {
            let start = Instant::now();
            for _ in 0..steps {
                curr = buf[curr]; // each load needs the one before; black_box here would add a store to memory
            }
            black_box(curr);
            times.push(start.elapsed().as_nanos() as f64);
        }
        kept.push(buf);
    }
    crate::parallel::fastest(&times).map(|(best, spread)| (best / steps as f64, spread))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_of_new_and_old_kernels() {
        assert_eq!(parse_meminfo("MemTotal:  1000 kB\nMemFree: 100 kB\nMemAvailable:  600 kB\n"), (1_024_000, 614_400));
        assert_eq!(parse_meminfo("MemTotal:  1000 kB\nMemFree: 100 kB\nCached: 200 kB\n"), (1_024_000, 307_200));
        assert_eq!(parse_meminfo(""), (0, 0));
    }

    #[test]
    fn test_build_pointer_chase_chain_length_8() {
        let mut buf = vec![0; 8];
        let chain_length = build_pointer_chase_chain(&mut buf);
        assert_eq!(chain_length, 8);

        let mut visited = [false; 8];
        let mut curr = 0;
        for _ in 0..8 {
            assert!(curr < 8, "Index out of bounds");
            assert!(!visited[curr], "Cycle is smaller than expected, visited index twice");
            visited[curr] = true;
            curr = buf[curr];
        }
        assert_eq!(curr, 0, "Chain did not return to start index 0");
        assert!(visited.iter().all(|&v| v), "Not all elements in buffer were visited");
    }

    #[test]
    fn test_build_pointer_chase_chain_length_1() {
        let mut buf = vec![0; 1];
        let chain_length = build_pointer_chase_chain(&mut buf);
        assert_eq!(chain_length, 1);
        assert_eq!(buf[0], 0, "Self-loop at index 0 failed");
    }

    #[test]
    fn test_measure_latency_ns_sanity() {
        let latency = measure_latency_ns(4096, 64, 10, 2, 3);
        assert!(latency.is_some());
        let val = latency.unwrap();
        assert!(val.0 > 0.0, "Latency must be positive");
        assert!(val.0 < 10000.0, "Latency is unreasonably high (>= 10us)");
    }

    #[test]
    fn test_measure_latency_ns_edge_case() {
        assert_eq!(measure_latency_ns(8, 64, 1, 1, 1), None);
        assert_eq!(measure_latency_ns(4096, 64, 0, 1, 1), None);
    }

    fn cache(level: u8, kind: &str, size_bytes: u64) -> CacheInfo {
        CacheInfo { level, kind: kind.into(), size_bytes, ..Default::default() }
    }
    const GB: u64 = 1 << 30;

    #[test]
    fn working_sets_stay_inside_the_level() {
        // i5-3450: the old fixed 8 MiB for L3 went to RAM on this CPU with 6 MiB.
        let i5 = [cache(1, "data", 32 << 10), cache(1, "instruction", 32 << 10), cache(2, "unified", 256 << 10), cache(3, "unified", 6 << 20)];
        let w = working_sets(&i5, 16 * GB);
        assert_eq!(w, WorkingSets { l1: Some(16 << 10), l2: Some(92681), l3: Some(1_284_238), ram: Some(64 << 20) });
        // Celeron M: no L3.
        let w = working_sets(&i5[..1].iter().cloned().chain([cache(2, "unified", 512 << 10)]).collect::<Vec<_>>(), GB);
        assert_eq!((w.l2, w.l3, w.ram), (Some(128 << 10), None, Some(64 << 20)));
    }

    #[test]
    fn working_sets_leave_out_what_cannot_be_measured() {
        assert_eq!(working_sets(&[], 16 * GB), WorkingSets { ram: Some(128 << 20), ..Default::default() });
        // L2 not larger than L1, and too little free memory.
        let w = working_sets(&[cache(1, "data", 64 << 10), cache(2, "unified", 64 << 10)], 100 << 20);
        assert_eq!((w.l2, w.ram), (None, None));
        // A very large L3: 512 MiB would not leave it.
        assert_eq!(working_sets(&[cache(3, "unified", 384 << 20)], 64 * GB).ram, None);
    }
}
