//! M10 gate item 2 (caching), in the lantern hall: while its lanterns stand still and its 32
//! walkers move (`Movable`, drawn into dynamic pages), VSM redraws no page of a still caster; and
//! with two views alternating (the scene camera and a second one, as a second editor viewport or
//! a capture), neither view's cache is cleared (per-view caching, 10.6). Headless captures share
//! one view today, so the alternation only moves the camera until 10.6 gives a capture its own.

use concordia_tests::shadow_gate::{GateScene, Opened, Settings, gpu, needs, view};
use serde_json::Value;

/// The frames' size.
const SIZE: (u32, u32) = (320, 180);
/// Frames before the cache is warm.
const WARMUP: u32 = 3;
/// Frames of the still phase (walkers moving, lanterns still).
const STILL: u32 = 30;
/// Frames of the two-view phase.
const ALTERNATING: u32 = 20;
/// Most of a frame's resident pages that may be new once both views are warm (newly visible
/// surfaces behind moving walkers).
const NEW_SHARE: f64 = 0.05;

fn count(s: &Value, key: &str) -> u64 {
    s[key].as_u64().unwrap_or(u64::MAX)
}

/// The second view: down the hall's last aisle from its east end.
fn second_view() -> Value {
    view([23.0, 1.7, 9.0], [0.0, 1.0, 9.0], 57.0)
}

/// Still lanterns and moving walkers redraw no still caster's pages; two views alternating keep
/// both caches.
#[test]
fn m10_still_lights_redraw_no_pages_for_still_casters_with_two_views() {
    if !gpu() {
        return;
    }
    let mut o = Opened::open(GateScene::LanternHall, &Settings::default()).unwrap();
    let mut failed = Vec::new();
    for k in 0..WARMUP + STILL {
        o.script(k).unwrap();
        o.frame(SIZE, None, None).unwrap();
        let s = o.shadows().unwrap();
        if k < WARMUP {
            continue;
        }
        if count(&s, "pages_invalidated") != 0 || count(&s, "static_hint_moved") != 0 {
            failed.push(format!(
                "still phase frame {k}: a still caster's page was redrawn: {s}"
            ));
        }
        if k == WARMUP + STILL - 1 {
            println!("m10 item 2 still phase, last frame: {s}");
        }
    }
    let second = second_view();
    let mut resets = Vec::new();
    for k in 0..ALTERNATING {
        o.script(WARMUP + STILL + k).unwrap();
        let shown = (k % 2 == 1).then_some(&second);
        o.frame(SIZE, shown, None).unwrap();
        let s = o.shadows().unwrap();
        let (new, allocated) = (count(&s, "pages_new"), count(&s, "pages_allocated"));
        println!("m10 item 2 two views, frame {k}: {new} new of {allocated} resident");
        if k >= 2 && new as f64 > NEW_SHARE * allocated as f64 {
            resets.push(format!(
                "frame {k}: {new} of {allocated} pages new ({})",
                s["cache_reset"]
            ));
        }
    }
    if !resets.is_empty() {
        failed.push(needs(
            "10.6",
            &format!("a second view clears the first view's cache: {resets:?}"),
        ));
    }
    // Headless captures all draw into one view (history 0), so the alternation above moves the
    // camera but never switches the cached view: a real second view is 10.6's to give a capture.
    failed.push(needs(
        "10.6",
        "headless captures share one view; alternate two real views (a capture's own) here",
    ));
    assert!(failed.is_empty(), "{failed:#?}");
}
