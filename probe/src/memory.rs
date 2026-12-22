use std::fs;
use std::hint::black_box;
use std::time::Instant;
use schema::{CacheInfo, MemoryProfile};

/// Loads per round; the fastest of [`ROUNDS`] counts, because every disturbance only adds time.
const STEPS: usize = 200_000;
const ROUNDS: usize = 5;
/// One load per cache line: with neighbours in the same line most loads would hit L1.
const NODE_BYTES: usize = 64;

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

pub fn collect(caches: &[CacheInfo]) -> MemoryProfile {
    let (total_bytes, available_bytes) = collect_ram_sizes();
    let bandwidth_mbs = measure_ram_bandwidth();

    let w = working_sets(caches, available_bytes);
    let latency_ns_l1 = w.l1.and_then(|b| measure_latency_ns(b, STEPS));
    let latency_ns_l2 = w.l2.and_then(|b| measure_latency_ns(b, STEPS));
    let latency_ns_l3 = w.l3.and_then(|b| measure_latency_ns(b, STEPS));
    let latency_ns_ram = w.ram.and_then(|b| measure_latency_ns(b, STEPS));

    MemoryProfile {
        total_bytes,
        available_bytes,
        bandwidth_mbs,
        latency_ns_l1,
        latency_ns_l2,
        latency_ns_l3,
        latency_ns_ram,
    }
}

fn collect_ram_sizes() -> (u64, u64) {
    let mut total = 0;
    let mut available = 0;

    if let Ok(content) = fs::read_to_string("/proc/meminfo") {
        for line in content.lines() {
            if line.starts_with("MemTotal:") {
                total = parse_meminfo_line(line);
            } else if line.starts_with("MemAvailable:") {
                available = parse_meminfo_line(line);
            }
        }
    }

    (total, available)
}

fn parse_meminfo_line(line: &str) -> u64 {
    // Format: "MemTotal:       32800364 kB"
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.len() >= 2 {
        if let Ok(kb) = parts[1].parse::<u64>() {
            return kb * 1024; // convert to bytes
        }
    }
    0
}

fn measure_ram_bandwidth() -> f64 {
    // Benchmark memory copy: allocate 32MB (4,194,304 of u64s)
    let size = 4 * 1024 * 1024;
    let src = vec![1u64; size];
    let mut dest = vec![0u64; size];

    let start = Instant::now();
    let iterations = 50;

    for _ in 0..iterations {
        // Copy using std::hint::black_box to prevent compiler optimization
        let s = black_box(&src[..]);
        let d = black_box(&mut dest[..]);
        d.copy_from_slice(s);
    }

    let elapsed = start.elapsed().as_secs_f64();
    if elapsed == 0.0 {
        return 0.0;
    }

    // Total bytes transferred: read 32MB + write 32MB = 64MB per iteration
    let bytes_transferred = (size * 8 * 2 * iterations) as f64;
    let mb_transferred = bytes_transferred / (1024.0 * 1024.0);

    mb_transferred / elapsed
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

    // Shuffle indices using a simple LCG-based random generator
    struct SimpleRng {
        state: u64,
    }
    impl SimpleRng {
        fn next_u64(&mut self) -> u64 {
            self.state = self.state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.state
        }
        fn gen_range(&mut self, limit: usize) -> usize {
            if limit == 0 {
                return 0;
            }
            (self.next_u64() as usize) % limit
        }
    }

    let mut rng = SimpleRng { state: 0x517cc1b727220a95u64 };
    for i in (1..indices.len()).rev() {
        let j = rng.gen_range(i + 1);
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

/// Time of one dependent load while walking `working_set_bytes` in random order (mean of the fastest round).
pub fn measure_latency_ns(working_set_bytes: usize, steps: usize) -> Option<f64> {
    let nodes = working_set_bytes / NODE_BYTES;
    if nodes == 0 || steps == 0 {
        return None;
    }
    let mut order = vec![0; nodes];
    build_pointer_chase_chain(&mut order);
    // The chain of nodes, spread out to one per cache line.
    let stride = NODE_BYTES / std::mem::size_of::<usize>();
    let mut buf = vec![0usize; nodes * stride];
    for (node, next) in order.iter().enumerate() {
        buf[node * stride] = next * stride;
    }
    drop(order);

    // Warm up: one whole round, so that the timed loads find the data where it belongs.
    let mut curr = 0;
    for _ in 0..nodes {
        curr = black_box(buf[curr]);
    }
    let mut best = f64::INFINITY;
    for _ in 0..ROUNDS {
        let start = Instant::now();
        for _ in 0..steps {
            curr = buf[curr]; // each load needs the one before; black_box here would add a store to memory
        }
        black_box(curr);
        best = best.min(start.elapsed().as_nanos() as f64);
    }
    (best > 0.0).then(|| best / steps as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let latency = measure_latency_ns(4096, 10);
        assert!(latency.is_some());
        let val = latency.unwrap();
        assert!(val > 0.0, "Latency must be positive");
        assert!(val < 10000.0, "Latency is unreasonably high (>= 10us)");
    }

    #[test]
    fn test_measure_latency_ns_edge_case() {
        assert_eq!(measure_latency_ns(8, 1), None);
        assert_eq!(measure_latency_ns(4096, 0), None);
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
