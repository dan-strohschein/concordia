//! Bisection of a monotone fit test that evaluates several levels of the bisection tree at once, in parallel.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;

/// Most bisection levels evaluated per round (15 midpoints).
const MAX_LEVELS: u32 = 4;

/// After `steps` bisection steps of `[lo, hi]` (a fitting midpoint raises `lo`, a failing one lowers `hi`), the last
/// fitting midpoint and its result; `None` if none fit.
///
/// Each round tests every midpoint the next few steps could reach, one per worker, then follows the path the
/// sequential loop would take. Same midpoints, same arithmetic: the answer never depends on the thread count.
pub(crate) fn bisect<T, F>(
    mut lo: f64,
    mut hi: f64,
    steps: u32,
    jobs: &JobSystem,
    fit: F,
) -> Option<(f64, T)>
where
    T: Send,
    F: Fn(f64) -> Option<T> + Sync,
{
    let levels = levels_per_round(jobs.threads().get());
    let mut best = None;
    let mut remaining = steps;
    while remaining > 0 {
        let k = levels.min(remaining);
        let mut tests: Vec<(f64, Option<T>)> = midpoint_tree(lo, hi, k)
            .into_iter()
            .map(|mid| (mid, None))
            .collect();
        jobs.par_chunks_mut(&mut tests, NonZeroUsize::MIN, |_, chunk| {
            for (mid, result) in chunk {
                *result = fit(*mid);
            }
        });
        let mut node = 0;
        for _ in 0..k {
            let (mid, result) = (tests[node].0, tests[node].1.take());
            if let Some(t) = result {
                lo = mid;
                best = Some((mid, t));
                node = 2 * node + 2;
            } else {
                hi = mid;
                node = 2 * node + 1;
            }
        }
        remaining -= k;
    }
    best
}

/// The deepest complete tree of midpoints the workers can test at once: `2^k - 1 ≤ threads`, at most [`MAX_LEVELS`].
fn levels_per_round(threads: usize) -> u32 {
    let mut k = 1;
    while k < MAX_LEVELS && (1usize << (k + 1)) - 1 <= threads {
        k += 1;
    }
    k
}

/// The midpoints of `levels` bisection steps from `[lo, hi]` in heap order: node `i`'s children are `2i + 1` (it
/// failed: `[lo, mid]`) and `2i + 2` (it fit: `[mid, hi]`).
fn midpoint_tree(lo: f64, hi: f64, levels: u32) -> Vec<f64> {
    let count = (1usize << levels) - 1;
    let mut bounds = Vec::with_capacity(count);
    let mut mids = Vec::with_capacity(count);
    bounds.push((lo, hi));
    for i in 0..count {
        let (l, h) = bounds[i];
        let mid = 0.5 * (l + h);
        mids.push(mid);
        if 2 * i + 2 < count {
            bounds.push((l, mid));
            bounds.push((mid, h));
        }
    }
    mids
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn levels_per_round_fit_the_threads() {
        let pinned = [
            (1, 1),
            (2, 1),
            (3, 2),
            (6, 2),
            (7, 3),
            (14, 3),
            (15, 4),
            (24, 4),
            (31, 4),
            (1000, 4),
        ];
        for (threads, levels) in pinned {
            assert_eq!(levels_per_round(threads), levels, "{threads} threads");
        }
    }

    #[test]
    fn a_short_last_round_takes_only_the_steps_left() {
        // Seven steps on 7 threads: rounds of 3, 3 and 1 levels, so 7 + 7 + 1 = 15 tests.
        let calls = AtomicU32::new(0);
        let fit = |s: f64| (s < 0.3).then_some(s.to_bits());
        let got = bisect(0.0, 1.0, 7, &jobs(7), |s| {
            calls.fetch_add(1, Ordering::Relaxed);
            fit(s)
        });
        assert_eq!(calls.load(Ordering::Relaxed), 15);
        assert_eq!(
            got.map(|(s, t)| (s.to_bits(), t)),
            sequential(0.0, 1.0, 7, fit).map(|(s, t)| (s.to_bits(), t))
        );
    }
}
