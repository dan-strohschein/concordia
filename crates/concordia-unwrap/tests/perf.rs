//! `unwrap_time_per_100k_triangles` (plan R4): the unwrap's time with all threads against the
//! ≤ 1 s per 100k triangles bar. Reported, never asserted: `#[ignore]`d, run by hand in release
//! on an idle machine (`cargo nextest run -p concordia-unwrap --release --test perf --run-ignored only --no-capture`).

use std::num::NonZeroUsize;
use std::time::Instant;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::corpus::{Corpus, CorpusError};
use concordia_unwrap::{UnwrapInput, UnwrapSettings, unwrap};

/// The bar, in seconds per 100k triangles.
const BAR_S_PER_100K: f64 = 1.0;

/// Runs per mesh; the median is reported.
const RUNS: usize = 5;

/// The corpus's large meshes, where the bar is meaningful.
const LARGE: &[&str] = &["gen_sdf_rock", "canyon_tile", "flight_helmet"];

#[test]
#[ignore = "perf: run by hand in release on an idle machine"]
fn unwrap_time_per_100k_triangles() {
    let threads = std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let jobs = JobSystem::new(threads).unwrap();
    for name in LARGE {
        let mesh = match Corpus::workspace().load(name) {
            Ok(mesh) => mesh,
            Err(e @ CorpusError::Missing { .. }) => {
                eprintln!("{name}: skipped ({e})");
                continue;
            }
            Err(e) => panic!("{name}: {e}"),
        };
        let input = UnwrapInput {
            positions: &mesh.positions,
            indices: &mesh.indices,
        };
        let mut seconds: Vec<f64> = (0..RUNS)
            .map(|_| {
                let start = Instant::now();
                unwrap(&input, &UnwrapSettings::default(), &jobs).unwrap();
                start.elapsed().as_secs_f64()
            })
            .collect();
        seconds.sort_by(f64::total_cmp);
        let median = seconds[RUNS / 2];
        let triangles = mesh.indices.len() / 3;
        let per_100k = median * 100_000.0 / triangles as f64;
        let verdict = if per_100k <= BAR_S_PER_100K {
            "within"
        } else {
            "over"
        };
        eprintln!(
            "{name}: {triangles} triangles, median {median:.3} s on {threads} threads = {per_100k:.3} s per 100k ({verdict} the {BAR_S_PER_100K} s bar; not asserted)"
        );
    }
}
