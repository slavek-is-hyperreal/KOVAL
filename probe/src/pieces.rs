//! Which piece size is fastest for the two kinds of job of cacheparams/SPEC.md section 10. The jobs are
//! small and synthetic: they give a start value for tuning in the program (section 11), not a promise.

use std::hint::black_box;
use schema::PieceSize;
use crate::parallel::{fastest, rounds};

/// The smallest piece tried.
pub const SMALLEST: usize = 4 << 10;

/// Among sizes this close to the fastest, the smallest wins: a piece that is too small costs a few percent,
/// one that is too large much more (SPEC section 10).
const CLOSE: f64 = 1.03;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Job {
    /// Four steps over each piece, read in order.
    Seq,
    /// Per piece a small histogram, then random reads and writes inside the piece.
    Random,
}

fn seq_piece(p: &mut [u32]) -> u32 {
    for x in p.iter_mut() {
        *x = x.wrapping_mul(0x9e37_79b1).wrapping_add(1);
    }
    for x in p.iter_mut() {
        *x ^= *x >> 15;
    }
    let mut sum = 0u32;
    for x in p.iter_mut() {
        sum = sum.wrapping_add(*x);
        *x = sum;
    }
    p.iter().filter(|&&x| x & 1 == 0).count() as u32
}

fn random_piece(p: &mut [u32]) -> u32 {
    let mut hist = [0u32; 1024];
    for &x in p.iter() {
        hist[(x >> 22) as usize] += 1;
    }
    let mask = p.len() - 1; // a power of two
    let mut state = 0x2545_f491u32;
    for _ in 0..p.len() / 2 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let i = state as usize & mask;
        p[i] = p[i].wrapping_add(hist[i & 1023]);
    }
    hist[0]
}

fn run(data: &mut [u32], words: usize, job: Job) {
    let piece = match job {
        Job::Seq => seq_piece,
        Job::Random => random_piece,
    };
    for p in data.chunks_exact_mut(words) {
        black_box(piece(p));
    }
}

/// Powers of two from 4 KiB (with `half_steps` also the sizes half way between, for `seq`).
fn sizes(data_bytes: usize, job: Job, half_steps: bool) -> Vec<usize> {
    let mut out = Vec::new();
    let mut s = SMALLEST;
    while s <= (4 << 20).min(data_bytes / 2) {
        out.push(s);
        // `random` needs a power of two.
        if half_steps && job == Job::Seq && s / 2 * 3 <= data_bytes / 2 {
            out.push(s / 2 * 3);
        }
        s *= 2;
    }
    out
}

fn choose(timed: &[(usize, f64)]) -> Option<(usize, f64)> {
    let best = timed.iter().map(|t| t.1).fold(f64::INFINITY, f64::min);
    let worst = timed.iter().map(|t| t.1).fold(0.0, f64::max);
    timed.iter().find(|t| t.1 <= best * CLOSE).map(|t| (t.0, worst / best))
}

/// The best piece of one job when all of `cpus` work at once. `data_bytes` is what all of them walk together.
/// `None` when not every size could be tried.
pub fn best(job: Job, data_bytes: usize, cpus: &[usize], count: usize, half_steps: bool, stop: &dyn Fn() -> bool) -> Option<PieceSize> {
    let each = data_bytes / cpus.len().max(1);
    let mut timed = Vec::new();
    for bytes in sizes(each, job, half_steps) {
        let words = bytes / 4;
        let make = || {
            let n = each / bytes * words;
            let mut v: Vec<u32> = Vec::new();
            v.try_reserve_exact(n).ok()?;
            v.extend((0..n as u32).map(|i| i.wrapping_mul(0x9e37_79b1)));
            Some(v)
        };
        let t = rounds(cpus, count, make, |v| run(v, words, job), stop);
        let (fast, _) = fastest(&t)?;
        // Per byte: the last partial piece is left out, so larger pieces walk a little less.
        timed.push((bytes, fast / (each / bytes * bytes) as f64));
        if stop() {
            return None;
        }
    }
    let (bytes, ratio) = choose(&timed)?;
    Some(PieceSize {
        job: match job {
            Job::Seq => "seq",
            Job::Random => "random",
        }
        .to_string(),
        threads: cpus.len() as u32,
        bytes: bytes as u64,
        worst_ratio: Some((ratio * 100.0).round() / 100.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_of_the_close_sizes_wins() {
        assert_eq!(choose(&[(4, 1.5), (8, 1.02), (16, 1.0), (32, 2.0)]), Some((8, 2.0)));
        assert_eq!(choose(&[]), None);
    }

    #[test]
    fn sizes_fit_the_data() {
        assert_eq!(sizes(32 << 10, Job::Random, true), [4096, 8192, 16384]);
        assert_eq!(sizes(32 << 10, Job::Seq, true), [4096, 6144, 8192, 12288, 16384]);
        assert!(sizes(4 << 10, Job::Seq, false).is_empty());
    }

    #[test]
    fn a_small_run_gives_a_size() {
        let cpus = &crate::sys::allowed_cpus()[..1];
        for job in [Job::Seq, Job::Random] {
            let p = best(job, 64 << 10, cpus, 1, false, &|| false).unwrap();
            assert!(p.bytes >= 4096 && p.bytes <= 32 << 10, "{p:?}");
        }
        assert!(best(Job::Seq, 64 << 10, cpus, 1, false, &|| true).is_none());
    }
}
