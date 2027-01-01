//! Data-parallel jobs on an owned thread pool with deterministic chunking.
//!
//! Chunk size is always chosen by the caller, never derived from the thread
//! count, and reductions combine in chunk-index order, so results are
//! bit-identical for any number of threads.

use std::num::NonZeroUsize;

use rayon::prelude::*;

/// Errors from creating a job system.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// The OS refused to create worker threads.
    #[error("failed to build job thread pool: {0}")]
    Pool(#[from] rayon::ThreadPoolBuildError),
}

/// A thread pool owned by the engine (never rayon's global pool).
///
/// ```
/// use std::num::NonZeroUsize;
/// use concordia_core::jobs::JobSystem;
/// let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap())?;
/// let chunk = NonZeroUsize::new(2).unwrap();
/// let sum = jobs.par_map_reduce(&[1, 2, 3, 4, 5], chunk, |c| c.iter().sum::<i32>(), |a, b| a + b);
/// assert_eq!(sum, Some(15));
/// # Ok::<(), concordia_core::jobs::JobError>(())
/// ```
#[derive(Debug)]
pub struct JobSystem {
    pool: rayon::ThreadPool,
    threads: NonZeroUsize,
}

impl JobSystem {
    /// Creates a pool with exactly `threads` workers.
    pub fn new(threads: NonZeroUsize) -> Result<Self, JobError> {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.get())
            .thread_name(|i| format!("concordia-job-{i}"))
            .build()?;
        Ok(Self { pool, threads })
    }

    /// Number of worker threads.
    pub fn threads(&self) -> NonZeroUsize {
        self.threads
    }

    /// Calls `f(chunk_index, chunk)` for each `chunk`-sized slice of `data`, in parallel.
    pub fn par_chunks_mut<T, F>(&self, data: &mut [T], chunk: NonZeroUsize, f: F)
    where
        T: Send,
        F: Fn(usize, &mut [T]) + Sync,
    {
        self.pool.install(|| {
            data.par_chunks_mut(chunk.get())
                .enumerate()
                .for_each(|(index, slice)| f(index, slice));
        });
    }

    /// `f(0)` to `f(n - 1)` in `out` (cleared first), in order; `chunk` or more calls to a job.
    pub fn par_fill<T, F>(&self, out: &mut Vec<T>, n: usize, chunk: NonZeroUsize, f: F)
    where
        T: Send,
        F: Fn(usize) -> T + Sync + Send,
    {
        let each = (0..n).into_par_iter().with_min_len(chunk.get()).map(f);
        self.pool.install(|| each.collect_into_vec(out));
    }

    /// What `f(0)` to `f(n - 1)` give, in order; `chunk` or more calls to a job.
    pub fn par_filter_map<T, F>(&self, n: usize, chunk: NonZeroUsize, f: F) -> Vec<T>
    where
        T: Send,
        F: Fn(usize) -> Option<T> + Sync + Send,
    {
        let starts = (0..n).into_par_iter().step_by(chunk.get());
        self.pool.install(|| {
            let parts: Vec<Vec<T>> = starts
                .map(|a| (a..n.min(a + chunk.get())).filter_map(&f).collect())
                .collect();
            joined(parts)
        })
    }

    /// Sorts `items` by `order`, equal ones staying in order.
    pub fn par_sort_by<T, F>(&self, items: &mut [T], order: F)
    where
        T: Send,
        F: Fn(&T, &T) -> std::cmp::Ordering + Sync,
    {
        let order = &order;
        self.pool.install(|| items.par_sort_by(order));
    }

    /// Maps each chunk in parallel, then reduces the results in chunk order; `None` if `data` is empty.
    pub fn par_map_reduce<T, A, M, R>(
        &self,
        data: &[T],
        chunk: NonZeroUsize,
        map: M,
        reduce: R,
    ) -> Option<A>
    where
        T: Sync,
        A: Send,
        M: Fn(&[T]) -> A + Sync,
        R: Fn(A, A) -> A,
    {
        let partials: Vec<A> = self
            .pool
            .install(|| data.par_chunks(chunk.get()).map(&map).collect());
        partials.into_iter().reduce(reduce)
    }
}

/// `parts` one after another, moved by the current pool's threads.
fn joined<T: Send>(parts: Vec<Vec<T>>) -> Vec<T> {
    let total = parts.iter().map(Vec::len).sum();
    let mut out = Vec::with_capacity(total);
    let mut rest = &mut out.spare_capacity_mut()[..total];
    let mut places = Vec::with_capacity(parts.len());
    for part in parts {
        let (to, after) = rest.split_at_mut(part.len());
        places.push((to, part));
        rest = after;
    }
    places.into_par_iter().for_each(|(to, part)| {
        to.iter_mut().zip(part).for_each(|(to, item)| {
            to.write(item);
        });
    });
    // SAFETY: the parts' lengths add up to `total`, and each of its places was written above.
    unsafe { out.set_len(total) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filled_and_filtered_results_keep_their_order_on_any_number_of_threads() {
        for threads in [1, 3] {
            let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
            let chunk = NonZeroUsize::new(7).unwrap();
            let mut out = vec![9];
            jobs.par_fill(&mut out, 100, chunk, |i| i * 2);
            assert!(out.iter().copied().eq((0..100).map(|i| i * 2)));
            let odd = jobs.par_filter_map(100, chunk, |i| (i % 2 == 1).then_some(i));
            assert!(odd.into_iter().eq((0..100).filter(|i| i % 2 == 1)));
        }
    }
}
