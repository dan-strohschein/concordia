//! M7 gate item 3, the simulation's half: 100,000 pedestrians with simulation LOD tick at 60 Hz.
//! Release builds only, on a quiet machine; the engine runs in the test, because the gates' MCP
//! server is always a debug build. The drawn half is the perf scene `m7-crowd`.

use std::time::Instant;

use concordia_tests::quarry;
use serde_json::{Value, json};

use crate::m7_crowd::CROWD;

/// One 60 Hz tick, ms.
const BUDGET_MS: f64 = 1000.0 / 60.0;
/// Ticks in a measurement.
const TICKS: u32 = 120;

#[test]
fn m7_perf_a_hundred_thousand_walkers_tick_at_60_hz() {
    if cfg!(debug_assertions) {
        eprintln!("skipped: timings mean something in release only");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    concordia_tests::copy_example("m7-crowd", dir.path()).unwrap();
    let (mut engine, session) = quarry::engine(dir.path());
    let mut call = |method: &str, params: Value| engine.call(session, method, params).unwrap();
    call("scene.open", json!({"path": "scenes/crowd.scene.ron"}));
    call("sim.play", json!({}));
    call("sim.pause", json!({}));
    // Everyone has a path by then.
    call("sim.step", json!({"ticks": 300}));
    let stats = call("terra.stats", json!({"world": "play"}));
    assert!(stats["entities"].as_u64().unwrap() > CROWD, "{stats}");
    let mut timed = |ticks: u32| {
        let start = Instant::now();
        call("sim.step", json!({"ticks": ticks}));
        start.elapsed().as_secs_f64() * 1000.0
    };
    // A step hashes the world once however long it is, so two lengths tell a tick's own time.
    let each = (0..3).map(|_| {
        let once = timed(1);
        (timed(TICKS + 1) - once) / f64::from(TICKS)
    });
    let best = each.fold(f64::INFINITY, f64::min);
    eprintln!("{best:.2} ms a tick");
    assert!(
        best <= BUDGET_MS,
        "{best:.2} ms a tick, {BUDGET_MS:.2} allowed"
    );
}
