//! Rounds of the same work on several CPUs at once, timed together.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Barrier;
use std::thread;
use std::time::Instant;

/// Seconds of each round in which every CPU of `cpus` ran `work` on its own state at the same time.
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
    thread::scope(|s| {
        for &cpu in cpus {
            let (start, end, failed, over, make, work) = (&start, &end, &failed, &over, &make, &work);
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
                    if let Some(st) = state.as_mut() {
                        work(st);
                    }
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
            start.wait();
            let t = Instant::now();
            end.wait();
            times.push(t.elapsed().as_secs_f64());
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

    #[test]
    fn fastest_and_spread() {
        assert_eq!(fastest(&[2.0, 1.0, 4.0]), Some((1.0, 50.0)));
        assert_eq!(fastest(&[]), None);
    }
}
