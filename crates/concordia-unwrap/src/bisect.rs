//! Bisection of a monotone fit test that evaluates several levels of the bisection tree at once, in parallel.

use concordia_core::jobs::JobSystem;

/// After `steps` bisection steps of `[lo, hi]` (a fitting midpoint raises `lo`, a failing one lowers `hi`), the last
/// fitting midpoint and its result; `None` if none fit.
///
/// The same midpoints in the same arithmetic as the sequential loop, so the answer never depends on the thread count.
pub(crate) fn bisect<T, F>(lo: f64, hi: f64, steps: u32, jobs: &JobSystem, fit: F) -> Option<(f64, T)>
where
    T: Send,
    F: Fn(f64) -> Option<T> + Sync,
{
    let _ = (lo, hi, steps, jobs, fit);
    None
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// The loop `bisect` replaces.
    fn sequential<T>(
        mut lo: f64,
        mut hi: f64,
        steps: u32,
        fit: impl Fn(f64) -> Option<T>,
    ) -> Option<(f64, T)> {
        let mut best = None;
        for _ in 0..steps {
            let mid = 0.5 * (lo + hi);
            match fit(mid) {
                Some(t) => {
                    lo = mid;
                    best = Some((mid, t));
                }
                None => hi = mid,
            }
        }
        best
    }

    fn jobs(threads: usize) -> JobSystem {
        JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap()
    }

    #[test]
    fn bisection_matches_the_sequential_loop_at_any_thread_count() {
        let pools: Vec<JobSystem> = [1, 2, 3, 8, 24].into_iter().map(jobs).collect();
        for threshold in [-1.0, 0.0, 0.1, 1.0 / 3.0, 0.5, 0.77, 0.999, 1.0, 2.0] {
            let fit = |s: f64| (s <= threshold).then(|| s.to_bits() ^ 0x5a5a);
            for steps in 0..=11 {
                let want = sequential(0.0, 1.0, steps, fit);
                for pool in &pools {
                    let got = bisect(0.0, 1.0, steps, pool, fit);
                    assert_eq!(
                        got.map(|(s, t)| (s.to_bits(), t)),
                        want.map(|(s, t)| (s.to_bits(), t)),
                        "threshold {threshold}, {steps} steps, {} threads",
                        pool.threads()
                    );
                }
            }
        }
    }

    #[test]
    fn one_thread_tests_only_the_sequential_midpoints() {
        let calls = AtomicU32::new(0);
        let got = bisect(1.0, 9.0, 8, &jobs(1), |s| {
            calls.fetch_add(1, Ordering::Relaxed);
            (s < 4.0).then_some(())
        });
        assert_eq!(calls.load(Ordering::Relaxed), 8);
        assert!(got.is_some_and(|(s, ())| s < 4.0 && s > 3.9));
    }

    #[test]
    fn more_threads_take_fewer_rounds() {
        // Eight steps on 3 threads: two levels per round, so 3 + 3 + 3 + 3 = 12 tests.
        let calls = AtomicU32::new(0);
        bisect(0.0, 1.0, 8, &jobs(3), |s| {
            calls.fetch_add(1, Ordering::Relaxed);
            (s < 0.3).then_some(())
        });
        assert_eq!(calls.load(Ordering::Relaxed), 12);
    }
}
