//! The inactive state in audio (M21 21.6, ADR-0442), by hand as in `engine.rs` (48 kHz, 60 Hz,
//! 800 frames a tick, DC 0.5 sounds): an emitter made inactive before tick 3 ramps out from
//! frame 2400 like one turned off, and stays silent; active again before tick 6, it sounds 0.5
//! from frame 4800, like one turned back on.
//! A hidden emitter is still heard.

#[path = "rig/mod.rs"]
mod rig;

use concordia_audio::Backend;
use rig::{Rig, close};
use serde_json::json;

#[test]
fn an_inactive_emitter_falls_silent() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.looped.clone();
    let e = rig.spawn(json!({"AudioEmitter": {"cue": cue}}));
    rig.steps(3);
    close(&rig.left(), &[0.5; 2400]);
    rig.set_play(&e, "Inactive", json!({}));
    rig.steps(1);
    let off: Vec<f32> = (0..800)
        .map(|k| {
            if k < 240 {
                0.5 * (240 - k) as f32 / 240.0
            } else {
                0.0
            }
        })
        .collect();
    close(&rig.left()[2400..3200], &off);
    rig.steps(2);
    assert!(
        rig.left()[3200..].iter().all(|s| *s == 0.0),
        "silent while inactive"
    );
    assert!(rig.audio().lock().playing().is_empty());
    rig.remove_play(&e, "Inactive");
    rig.steps(1);
    close(&rig.left()[4800..5600], &[0.5; 800]);
    assert!(!rig.audio().lock().playing().is_empty(), "heard again");
}

#[test]
fn a_hidden_emitter_is_still_heard() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.looped.clone();
    rig.spawn(json!({"AudioEmitter": {"cue": cue}, "Hidden": {}}));
    rig.steps(2);
    close(&rig.left(), &[0.5; 1600]);
}
