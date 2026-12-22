//! Bytes per second from each cache level and from RAM, for one core and for all of them.

use std::hint::black_box;
use std::time::Instant;
use schema::{CacheInfo, LevelBandwidth};
use crate::parallel::{fastest, rounds};

const WORD: usize = std::mem::size_of::<u64>();

fn buffer(bytes: usize) -> Option<Vec<u64>> {
    let n = bytes / WORD;
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 1u64);
    (n >= 8).then_some(v)
}

/// Eight separate sums, so that the compiler can use the vector registers every target of the probe has.
#[inline(never)]
fn read(b: &[u64]) -> u64 {
    let mut acc = [0u64; 8];
    for c in b.as_chunks::<8>().0 {
        for (a, x) in acc.iter_mut().zip(c) {
            *a = a.wrapping_add(*x);
        }
    }
    acc.iter().fold(0, |s, x| s.wrapping_add(*x))
}

/// Different values side by side, so that the loop is not replaced by `memset`, which writes its own way.
#[inline(never)]
fn write(b: &mut [u64], v: u64) {
    for c in b.as_chunks_mut::<8>().0 {
        for (i, x) in c.iter_mut().enumerate() {
            *x = v.wrapping_add(i as u64);
        }
    }
}

#[inline(never)]
fn copy(dst: &mut [u64], src: &[u64]) {
    for (d, s) in dst.as_chunks_mut::<8>().0.iter_mut().zip(src.as_chunks::<8>().0) {
        *d = *s;
    }
}

/// Passes over `bytes` that take about `seconds`, found on the calling CPU.
fn passes_for(bytes: usize, seconds: f64) -> usize {
    let Some(b) = buffer(bytes) else { return 1 };
    let mut n = 1usize;
    loop {
        let t = Instant::now();
        for _ in 0..n {
            black_box(read(black_box(&b)));
        }
        let took = t.elapsed().as_secs_f64();
        if took > 0.002 || n >= 1 << 24 {
            return ((n as f64 * seconds / took.max(1e-9)) as usize).clamp(1, 1 << 24);
        }
        n *= 4;
    }
}

/// The copy measurement behind `memory.bandwidth_mbs` (with its spread): MiB/s of one thread copying a buffer larger than the
/// last cache level, bytes read and written counted together. 0.0 when it cannot be measured.
pub fn copy_mbs(cpu: usize, last_cache: u64, available: u64, count: usize, stop: &dyn Fn() -> bool) -> (f64, Option<f64>) {
    let Some(bytes) = copy_buffer_bytes(last_cache, available) else { return (0.0, None) };
    let t = rounds(&[cpu], count, || Some((buffer(bytes)?, buffer(bytes)?)), |(s, d)| copy(black_box(d), black_box(s)), stop);
    fastest(&t).map_or((0.0, None), |(best, spread)| (2.0 * mib(bytes) / best, Some(spread)))
}

/// Four times the last cache level, 32 to 256 MiB, and two of them never more than a quarter of the free
/// memory. `None` when that would not leave the cache.
pub fn copy_buffer_bytes(last_cache: u64, available: u64) -> Option<usize> {
    let mut b = last_cache.saturating_mul(4).clamp(32 << 20, 256 << 20);
    if available > 0 {
        b = b.min(available / 8);
    }
    (b >= 2 * last_cache && b >= 4 << 20).then_some(b as usize)
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn level_size(caches: &[CacheInfo], level: u8) -> Option<(u64, Option<u32>)> {
    caches.iter().find(|c| c.level == level && c.kind != "instruction" && c.size_bytes > 0).map(|c| (c.size_bytes, c.shared_cpus))
}

/// How much of a level one of `threads` threads has for itself.
fn share(caches: &[CacheInfo], level: u8, threads: u32) -> Option<u64> {
    let (size, shared) = level_size(caches, level)?;
    // Unknown sharing: L1 and L2 are taken as private, L3 as shared by all.
    let shared = shared.unwrap_or(if level >= 3 { u32::MAX } else { 1 });
    Some(size / shared.min(threads).max(1) as u64)
}

pub fn last_level(caches: &[CacheInfo]) -> u64 {
    (1..=4).rev().find_map(|l| level_size(caches, l)).map_or(32 << 20, |(s, _)| s)
}

/// (name, buffer of each thread) of every level that can be told apart from the one below it by size.
pub fn plan(caches: &[CacheInfo], available: u64, threads: u32) -> Vec<(&'static str, usize)> {
    let mut out = Vec::new();
    let mut below = 0u64;
    for (level, name) in [(1u8, "l1"), (2, "l2"), (3, "l3")] {
        let Some(own) = share(caches, level, threads) else { continue };
        let bytes = own / 2;
        if bytes >= below + below / 2 && bytes >= 2048 {
            out.push((name, bytes as usize));
        }
        below = own;
    }
    // All threads together, four times all the last-level caches they use.
    let llc = last_level(caches);
    let instances = level_size(caches, 3).or_else(|| level_size(caches, 2)).map_or(1, |(_, s)| threads.div_ceil(s.unwrap_or(threads).max(1)));
    let mut total = (4 * llc * instances as u64).clamp(64 << 20, 512 << 20);
    if available > 0 {
        total = total.min(available / 4);
    }
    if total >= 2 * llc * instances as u64 {
        out.push(("ram", (total / threads.max(1) as u64) as usize));
    }
    out
}

/// One entry per level, all of `cpus` working at once, each on its own buffer.
pub fn levels(caches: &[CacheInfo], available: u64, cpus: &[usize], count: usize, stop: &dyn Fn() -> bool) -> Vec<LevelBandwidth> {
    let threads = cpus.len() as u32;
    let mut out = Vec::new();
    for (name, bytes) in plan(caches, available, threads) {
        if stop() {
            break;
        }
        let bytes = bytes / 64 * 64;
        let passes = passes_for(bytes, 0.02);
        // L2 and L3 are indexed by physical address: several sets of pages are tried (see memory.rs).
        let placements = if name == "l2" || name == "l3" { 3 } else { 1 };
        let (mut reads, mut writes) = (Vec::new(), Vec::new());
        for k in 0..placements {
            // The buffers in front are kept only so that the one used gets other pages.
            let make = || {
                let front = (0..k).map(|_| buffer(bytes)).collect::<Option<Vec<_>>>()?;
                Some((front, buffer(bytes)?))
            };
            let each = count.div_ceil(placements);
            reads.extend(rounds(cpus, each, make, |(_, b)| {
                for _ in 0..passes {
                    black_box(read(black_box(b)));
                }
            }, stop));
            writes.extend(rounds(cpus, each, make, |(_, b)| {
                for i in 0..passes {
                    write(black_box(b), i as u64);
                }
            }, stop));
        }
        let (Some((r, spread)), Some((w, _))) = (fastest(&reads), fastest(&writes)) else { continue };
        let total = mib(bytes) * passes as f64 * threads as f64;
        out.push(LevelBandwidth {
            level: name.to_string(),
            threads,
            bytes: bytes as u64,
            read_mbs: (total / r).round(),
            write_mbs: (total / w).round(),
            spread_pct: Some((spread * 10.0).round() / 10.0),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(level: u8, size: u64, shared: u32) -> CacheInfo {
        CacheInfo { level, kind: "unified".into(), size_bytes: size, shared_cpus: Some(shared), ..Default::default() }
    }

    #[test]
    fn kernels_do_the_work() {
        assert_eq!(read(&[2u64; 16]), 32);
        let mut a = [0u64; 16];
        write(&mut a, 7);
        let mut b = [0u64; 16];
        copy(&mut b, &a);
        assert_eq!(b, a);
        assert_eq!((a[0], a[7], a[8]), (7, 14, 7));
    }

    #[test]
    fn plan_of_an_i5_and_of_a_celeron() {
        let i5 = [cache(1, 32 << 10, 1), cache(2, 256 << 10, 1), cache(3, 6 << 20, 4)];
        let gb = 1u64 << 30;
        assert_eq!(plan(&i5, 16 * gb, 1), [("l1", 16 << 10), ("l2", 128 << 10), ("l3", 3 << 20), ("ram", 64 << 20)]);
        // Four threads share the L3: each gets a quarter, still well above its L2.
        assert_eq!(plan(&i5, 16 * gb, 4), [("l1", 16 << 10), ("l2", 128 << 10), ("l3", 768 << 10), ("ram", 16 << 20)]);
        let celeron = [cache(1, 32 << 10, 1), cache(2, 512 << 10, 1)];
        assert_eq!(plan(&celeron, gb, 1), [("l1", 16 << 10), ("l2", 256 << 10), ("ram", 64 << 20)]);
        // Nothing known about the caches: RAM only. Too little memory: not even that.
        assert_eq!(plan(&[], gb, 1), [("ram", 128 << 20)]);
        assert!(plan(&[], 16 << 20, 1).is_empty());
    }

    #[test]
    fn copy_buffer_leaves_the_cache() {
        assert_eq!(copy_buffer_bytes(6 << 20, 8 << 30), Some(32 << 20));
        assert_eq!(copy_buffer_bytes(32 << 20, 8 << 30), Some(128 << 20));
        assert_eq!(copy_buffer_bytes(32 << 20, 64 << 20), None);
    }
}
