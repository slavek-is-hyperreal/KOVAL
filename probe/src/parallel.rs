//! Rounds of the same work on several CPUs at once, timed together.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Barrier;
use std::thread;
use std::time::Instant;

/// Seconds of each round in which every CPU of `cpus` ran `work` on its own state at the same time: from the
/// first one to begin to the last one to end, read by the threads themselves (the calling thread may be
/// scheduled late).
/// Empty when the state could not be made (not enough memory) or `stop` said so before the first round.
pub fn rounds<S>(
    cpus: &[usize],
    count: usize,
    make: impl Fn() -> Option<S> + Sync,
    work: impl Fn(&mut S) + Sync,
    stop: &dyn Fn() -> bool,
) -> Vec<f64> {
    let start = Barrier::new(cpus.len() + 1);
    let end = Barrier::new(cpus.len() + 1);
    let failed = AtomicBool::new(false);
    let over = AtomicBool::new(false);
    let mut times = Vec::new();
    let base = Instant::now();
    let first = AtomicU64::new(u64::MAX);
    let last = AtomicU64::new(0);
    let now = move || base.elapsed().as_nanos() as u64;
    thread::scope(|s| {
        for &cpu in cpus {
            let (start, end, failed, over, make, work) = (&start, &end, &failed, &over, &make, &work);
            let (first, last) = (&first, &last);
            s.spawn(move || {
                crate::sys::pin(&[cpu]);
                let mut state = make();
                if state.is_none() {
                    failed.store(true, Ordering::SeqCst);
                }
                // Once outside the timing, so that pages are mapped and the data is where it belongs.
                if let Some(st) = state.as_mut() {
                    work(st);
                }
                loop {
                    start.wait();
                    if over.load(Ordering::SeqCst) {
                        break;
                    }
                    first.fetch_min(now(), Ordering::SeqCst);
                    if let Some(st) = state.as_mut() {
                        work(st);
                    }
                    last.fetch_max(now(), Ordering::SeqCst);
                    end.wait();
                }
            });
        }
        for i in 0..=count {
            if i == count || failed.load(Ordering::SeqCst) || stop() {
                over.store(true, Ordering::SeqCst);
                start.wait();
                break;
            }
            first.store(u64::MAX, Ordering::SeqCst);
            last.store(0, Ordering::SeqCst);
            start.wait();
            end.wait();
            times.push(last.load(Ordering::SeqCst).saturating_sub(first.load(Ordering::SeqCst)) as f64 * 1e-9);
        }
    });
    if failed.load(Ordering::SeqCst) {
        times.clear();
    }
    times
}

/// Fastest time, and how far the median is from it in percent of the median. Other programs, interrupts and a
/// slow clock only add time, so the fastest round is the closest to what the machine can do.
pub fn fastest(times: &[f64]) -> Option<(f64, f64)> {
    let mut t: Vec<f64> = times.iter().copied().filter(|&x| x > 0.0).collect();
    t.sort_by(f64::total_cmp);
    let best = *t.first()?;
    let median = t[t.len() / 2];
    Some((best, (median - best) / median * 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cpu_works_in_every_round() {
        let n = std::sync::atomic::AtomicUsize::new(0);
        let cpus = crate::sys::allowed_cpus();
        let t = rounds(&cpus, 3, || Some(()), |_| { n.fetch_add(1, Ordering::SeqCst); }, &|| false);
        assert_eq!(t.len(), 3);
        assert_eq!(n.load(Ordering::SeqCst), 4 * cpus.len()); // three rounds and the warm-up
        assert!(rounds(&cpus, 3, || None::<()>, |_| {}, &|| false).is_empty());
        assert!(rounds(&cpus, 3, || Some(()), |_| {}, &|| true).is_empty());
    }

    /// The caller and a worker share one CPU: the time is still the worker's.
    #[test]
    fn a_late_caller_does_not_shorten_a_round() {
        let cpus = &crate::sys::allowed_cpus()[..1];
        let sleep = |_: &mut ()| std::thread::sleep(std::time::Duration::from_millis(5));
        for t in rounds(cpus, 3, || Some(()), sleep, &|| false) {
            assert!(t >= 0.005, "{t}");
        }
    }

    #[test]
    fn fastest_and_spread() {
        assert_eq!(fastest(&[2.0, 1.0, 4.0]), Some((1.0, 50.0)));
        assert_eq!(fastest(&[]), None);
    }
}
