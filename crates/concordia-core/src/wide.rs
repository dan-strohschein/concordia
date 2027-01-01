//! Per-item work of a frame shared among cores (M7 7.7): one pool of its own, used once there are
//! enough items to be worth it. Results never depend on how many threads there are.

use std::num::NonZeroUsize;
use std::sync::OnceLock;

use crate::jobs::JobSystem;

/// Items a job takes at least; fewer than two jobs' worth stay on the calling thread.
const CHUNK: NonZeroUsize = NonZeroUsize::new(2048).unwrap();

/// Most threads the pool takes: the game's own jobs run beside it.
const MOST: usize = 12;

/// The pool, for `n` items; `None`: too few, or no second core.
fn pool(n: usize) -> Option<&'static JobSystem> {
    static POOL: OnceLock<Option<JobSystem>> = OnceLock::new();
    if n < 2 * CHUNK.get() {
        return None;
    }
    let make = || {
        let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let threads = NonZeroUsize::new((cores / 2).min(MOST)).filter(|t| t.get() > 1)?;
        JobSystem::new(threads).ok()
    };
    POOL.get_or_init(make).as_ref()
}

/// Both, for work on `n` items: `b` on a thread of its own where there are enough, else after `a`.
/// Not a job of the pool: a job waiting for others may run one of them, and `b` can wait for a lock
/// that `a` holds over its jobs.
pub fn both<A, B: Send>(n: usize, a: impl FnOnce() -> A, b: impl FnOnce() -> B + Send) -> (A, B) {
    if pool(n).is_none() {
        let a = a();
        return (a, b());
    }
    std::thread::scope(|scope| {
        let b = scope.spawn(b);
        let a = a();
        match b.join() {
            Ok(b) => (a, b),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// `f(0)` to `f(n - 1)`.
pub fn collect<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
    let mut out = Vec::new();
    fill(&mut out, n, f);
    out
}

/// [`collect`] into `out`, reusing its memory.
pub fn fill<T: Send>(out: &mut Vec<T>, n: usize, f: impl Fn(usize) -> T + Sync + Send) {
    match pool(n) {
        Some(jobs) => jobs.par_fill(out, n, CHUNK, f),
        None => {
            out.clear();
            out.extend((0..n).map(f));
        }
    }
}

/// What `f(0)` to `f(n - 1)` give, in order.
pub fn filter_map<T: Send>(n: usize, f: impl Fn(usize) -> Option<T> + Sync + Send) -> Vec<T> {
    match pool(n) {
        Some(jobs) => jobs.par_filter_map(n, CHUNK, f),
        None => (0..n).filter_map(f).collect(),
    }
}

/// Sets each item of `out` to `f` of its index.
pub fn set<T: Send>(out: &mut [T], f: impl Fn(usize) -> T + Sync) {
    update(out, |i, to| *to = f(i));
}

/// Calls `f` with each item of `out` and its index.
pub fn update<T: Send>(out: &mut [T], f: impl Fn(usize, &mut T) + Sync) {
    match pool(out.len()) {
        Some(jobs) => jobs.par_chunks_mut(out, CHUNK, |at, part| {
            let first = at * CHUNK.get();
            part.iter_mut().zip(first..).for_each(|(to, i)| f(i, to));
        }),
        None => out.iter_mut().zip(0..).for_each(|(to, i)| f(i, to)),
    }
}

/// Whether `f` holds for 0 to `n - 1`.
pub fn all(n: usize, f: impl Fn(usize) -> bool + Sync) -> bool {
    let parts: Vec<_> = ranges(n).collect();
    match pool(n) {
        Some(jobs) => {
            let whole = |part: &[std::ops::Range<usize>]| part.iter().cloned().flatten().all(&f);
            jobs.par_map_reduce(&parts, NonZeroUsize::MIN, whole, |a, b| a && b)
                .unwrap_or(true)
        }
        None => (0..n).all(f),
    }
}

/// Sorts `items` by `order`, equal ones staying in order.
pub fn sort_by<T: Send>(items: &mut [T], order: impl Fn(&T, &T) -> std::cmp::Ordering + Sync) {
    match pool(items.len()) {
        Some(jobs) => jobs.par_sort_by(items, order),
        None => items.sort_by(order),
    }
}

/// Calls `f` with each item of `parts`, of `n` items' work in all.
pub fn each<T: Send>(parts: &mut [T], n: usize, f: impl Fn(&mut T) + Sync) {
    match pool(n) {
        Some(jobs) => {
            jobs.par_chunks_mut(parts, NonZeroUsize::MIN, |_, p| p.iter_mut().for_each(&f))
        }
        None => parts.iter_mut().for_each(f),
    }
}

/// `f` of each of `parts`, of `n` items' work in all.
pub fn map<P: Sync, T: Send>(parts: &[P], n: usize, f: impl Fn(&P) -> T + Sync + Send) -> Vec<T> {
    let mut out = Vec::new();
    match pool(n) {
        Some(jobs) => jobs.par_fill(&mut out, parts.len(), NonZeroUsize::MIN, |i| f(&parts[i])),
        None => out.extend(parts.iter().map(f)),
    }
    out
}

/// The ranges `n` items are shared out in.
pub fn ranges(n: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    (0..n)
        .step_by(CHUNK.get())
        .map(move |a| a..(a + CHUNK.get()).min(n))
}

#[cfg(test)]
mod tests {
    #[test]
    fn items_are_set_by_their_index_on_one_thread_or_many() {
        for n in [3, 10_000] {
            let mut out = vec![0; n];
            super::set(&mut out, |i| i + 1);
            assert!(out.into_iter().eq(1..=n));
        }
    }

    #[test]
    fn all_finds_the_one_that_differs_on_one_thread_or_many() {
        for n in [3, 10_000] {
            assert!(super::all(n, |i| i < n));
            assert!(!super::all(n, |i| i != n - 1));
        }
        assert!(super::all(0, |_| false));
    }

    #[test]
    fn sorting_keeps_equal_items_in_order_on_one_thread_or_many() {
        for n in [3, 10_000] {
            let mut items: Vec<(usize, usize)> = (0..n).map(|i| (i * 7 % 5, i)).collect();
            let mut want = items.clone();
            want.sort();
            super::sort_by(&mut items, |a, b| a.0.cmp(&b.0));
            assert_eq!(items, want);
        }
    }

    #[test]
    fn both_give_what_each_gives() {
        use super::{both, collect};
        for n in [1, 1 << 16] {
            let sum = || collect(n, |i| i as u64).iter().sum::<u64>();
            let most = || collect(n, |i| i).into_iter().max();
            assert_eq!(both(n, sum, most), (sum(), most()), "{n} items");
        }
    }
}
