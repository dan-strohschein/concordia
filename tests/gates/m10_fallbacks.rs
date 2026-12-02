//! M10 gate item 6 (no silent loss): shadowed local lights the CSM fallback leaves unshadowed
//! (S2, VSM masked off) and lights beyond the selection (`[render.vsm] max_local_lights`) are
//! counted in `render.stats.shadows` and logged, on the spell arena's 48 shadowed lights.

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_core::log::{LogRecord, LogRing};
use concordia_tests::shadow_gate::{
    GateScene, Opened, Settings, gpu, skip_on_csm, vsm_unavailable,
};

/// The spell arena's shadowed spot and point lights.
const LIGHTS: u64 = 48;

/// A ring that sees every thread's log records (the renderer logs on its own thread; nextest runs
/// one test per process, so the global default is this test's).
fn global_ring() -> Arc<LogRing> {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(4096).unwrap()));
    let subscriber = tracing_subscriber::layer::SubscriberExt::with(
        tracing_subscriber::registry(),
        ring.layer(),
    );
    tracing::subscriber::set_global_default(subscriber).unwrap();
    ring
}

/// The records whose message holds `message`.
fn logged(ring: &LogRing, message: &str) -> Vec<LogRecord> {
    ring.tail(None)
        .into_iter()
        .filter(|r| r.message.contains(message))
        .collect()
}

/// Where VSM can't run (fragment atomics masked), the spell arena renders CSM: its 48 shadowed
/// local lights are counted as left unshadowed and logged once, with the reason.
#[test]
fn m10_csm_fallback_counts_and_logs_unshadowed_local_lights() {
    if !gpu() {
        return;
    }
    let ring = global_ring();
    let settings = Settings {
        mask: Some(concordia_rhi::CapsMask {
            fragment_atomics: true,
            ..Default::default()
        }),
        ..Settings::default()
    };
    let mut o = Opened::open(GateScene::SpellArena, &settings).unwrap();
    for _ in 0..3 {
        o.frame((320, 180), None, None).unwrap();
    }
    let s = o.shadows().unwrap();
    println!("m10 item 6 fallback: {s}");
    assert_eq!(s["technique"], "csm", "{s}");
    assert!(
        s["reason"].as_str().is_some_and(|r| r.contains("atomics")),
        "{s}"
    );
    assert_eq!(s["local_lights_unshadowed_by_fallback"], LIGHTS, "{s}");
    let records = logged(&ring, "render unshadowed under the CSM fallback");
    assert_eq!(
        records.len(),
        1,
        "logged once over three frames: {records:?}"
    );
    assert_eq!(
        records[0].fields["count"],
        LIGHTS.to_string(),
        "{records:?}"
    );
    assert!(
        records[0].fields["reason"].contains("atomics"),
        "{records:?}"
    );
}

/// With `max_local_lights` 16, 32 of the spell arena's 48 shadowed lights are beyond the
/// selection: counted as dropped and logged once. Where VSM is masked off there is no selection:
/// the 48 are counted unshadowed by the CSM fallback instead.
#[test]
fn m10_lights_beyond_the_selection_are_counted_and_logged() {
    if !gpu() {
        return;
    }
    let ring = global_ring();
    let settings = Settings {
        max_local_lights: Some(16),
        ..Settings::default()
    };
    let mut o = Opened::open(GateScene::SpellArena, &settings).unwrap();
    for _ in 0..3 {
        o.frame((320, 180), None, None).unwrap();
    }
    let s = o.shadows().unwrap();
    println!("m10 item 6 selection: {s}");
    if let Some(reason) = vsm_unavailable() {
        o.assert_csm_fallback(reason);
        assert_eq!(s["local_lights_unshadowed_by_fallback"], LIGHTS, "{s}");
        skip_on_csm("the selection beyond max_local_lights (VSM's)", reason);
        return;
    }
    assert_eq!(s["technique"], "vsm", "{s}");
    assert_eq!(s["local_lights_shadowed"], 16, "{s}");
    assert_eq!(s["local_lights_dropped"], LIGHTS - 16, "{s}");
    let records = logged(&ring, "beyond max_local_lights");
    assert_eq!(
        records.len(),
        1,
        "logged once over three frames: {records:?}"
    );
    assert_eq!(records[0].fields["dropped"], (LIGHTS - 16).to_string());
}
