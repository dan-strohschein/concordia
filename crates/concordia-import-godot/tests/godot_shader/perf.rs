//! Speed: a project's worth of shaders (74, the reference port's count) translates in well under
//! a second in a release build; the bound here is loose enough for debug builds on CI.

use std::time::{Duration, Instant};

use crate::support::{fixtures, run};

/// The stated budget for 74 shaders, debug build.
const BUDGET: Duration = Duration::from_secs(5);

#[test]
fn seventy_four_shaders_translate_within_the_budget() {
    let corpus = fixtures();
    let shaders: Vec<&String> = corpus.iter().map(|(_, c)| c).cycle().take(74).collect();
    let start = Instant::now();
    let translated = shaders.iter().filter(|c| run(c).is_complete()).count();
    let took = start.elapsed();
    eprintln!("74 shaders ({translated} complete) translated in {took:?}");
    assert!(took < BUDGET, "74 shaders took {took:?}");
}
