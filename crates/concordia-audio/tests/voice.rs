//! Per-play pitch and bus (M21 21.60, ADR-0495; Unreal's `PitchMultiplier` and Sound Class
//! override, Godot's player `pitch_scale` and `bus`). Expected values, by hand (48 kHz, 60 Hz,
//! so 800 frames a tick; sounds are DC 0.5; `once` is 100 frames on SFX, `looped` loops on SFX):
//! - Pitch 0.5 reads `once` at half speed: 200 frames of 0.5 (the last one interpolates
//!   towards the end, so frames 0..198 are checked), then silence from frame 202.
//! - Pitch 2 reads it at double speed: 50 frames, silence from frame 52.
//! - A looping emitter overridden onto Music follows Music's gain: −6.0206 dB raised on tick 1
//!   applies from tick 2 (0.25); SFX turned down to −40 dB changes nothing.
//! - A `PlayCue` overridden onto a muted Music is silent; the same play on its cue's bus sounds.
//! - `AudioPlayback` follows the multiplied pitch: a loop at pitch 0.5 started on tick 0 is
//!   2 × (1/60) × 0.5 = 1/60 s in after tick 2.
//! - A live pitch change (M21 21.61; Unreal's `SetPitchMultiplier`) on a playing loop at pitch 1:
//!   the next tick still runs at 1 (1/60 s), the one after at 2 (2/60 s), so the position moves
//!   3/60 s over the two ticks, and the voice's multiplier is 2.
//! - The same on a `PlayCue` one-shot (M21 21.62, `SetCuePitch`): a looping cue played on tick
//!   0 sounds from tick 1; retuned to 2 on tick 2, delivered on tick 3, it moves 3/60 s over
//!   ticks 3 and 4, and its voice's multiplier is 2.

#[path = "rig/mod.rs"]
mod rig;

use concordia_audio::Backend;
use rig::Rig;
use serde_json::json;

fn level(left: &[f32], tick: usize) -> f32 {
    left[tick * 800..(tick + 1) * 800]
        .iter()
        .map(|v| v.abs())
        .fold(0.0f32, f32::max)
}

fn assert_level(frames: &[f32], value: f32, what: &str) {
    for (i, f) in frames.iter().enumerate() {
        assert!(
            (f - value).abs() < 1e-4,
            "{what}: frame {i} is {f}, not {value}"
        );
    }
}

fn one_shot_at_pitch(pitch: f32) -> Vec<f32> {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.once.clone();
    rig.spawn(json!({"AudioEmitter": {"cue": cue, "pitch": pitch}}));
    rig.steps(1);
    rig.left()
}

#[test]
fn an_emitter_pitch_stretches_or_squeezes_its_sound() {
    let slow = one_shot_at_pitch(0.5);
    assert_level(&slow[..198], 0.5, "pitch 0.5");
    assert_level(&slow[202..800], 0.0, "after pitch 0.5");
    let fast = one_shot_at_pitch(2.0);
    assert_level(&fast[..48], 0.5, "pitch 2");
    assert_level(&fast[52..800], 0.0, "after pitch 2");
}

#[test]
fn an_emitter_plays_on_its_bus_override() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.looped.clone();
    rig.spawn(json!({"AudioEmitter": {"cue": cue, "bus": "Music"}}));
    let half = -20.0 * 2f32.log10();
    rig.spawn(json!({"test.Fader": {"bus": "Music", "gain_db": half, "at": 1}}));
    rig.spawn(json!({"test.Fader": {"bus": "SFX", "gain_db": -40.0, "at": 1}}));
    rig.steps(3);
    let left = rig.left();
    assert!(
        (level(&left, 0) - 0.5).abs() < 1e-5,
        "tick 0: {}",
        level(&left, 0)
    );
    let end = left[3 * 800 - 1];
    assert!((end - 0.25).abs() < 1e-4, "end of tick 2: {end}");
    let audio = rig.audio();
    let core = audio.lock();
    let buses: Vec<&str> = core.playing().values().map(|v| v.bus.as_str()).collect();
    assert_eq!(buses, ["Music"]);
}

#[test]
fn a_play_cue_takes_its_own_pitch_and_bus() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.once.clone();
    rig.spawn(json!({"test.Muter": {"bus": "Music", "mute": true, "at": 0}}));
    rig.spawn(json!({"test.Bell": {"cue": cue, "at": [2], "pitch": 2.0, "bus": "Music"}}));
    rig.spawn(json!({"test.Bell": {"cue": cue, "at": [4], "pitch": 2.0}}));
    rig.steps(6);
    let left = rig.left();
    assert_level(&left[..4000], 0.0, "the play on muted Music");
    assert_level(&left[4000..4048], 0.5, "the play on SFX at pitch 2");
    assert_level(&left[4052..4800], 0.0, "after the play on SFX");
}

#[test]
fn playback_follows_the_multiplied_pitch() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.looped.clone();
    let e = rig.spawn(json!({"AudioEmitter": {"cue": cue, "pitch": 0.5}, "AudioPlayback": {}}));
    rig.steps(3);
    let playback = rig.ok(
        "component.get",
        json!({"entity": e, "component": "AudioPlayback", "world": "play"}),
    )["value"]
        .clone();
    assert_eq!(playback["pitch"].as_f64(), Some(0.5), "{playback}");
    let position = playback["position"].as_f64().unwrap();
    assert!((position - 1.0 / 60.0).abs() < 1e-6, "{playback}");
}

fn playback_of(rig: &mut Rig, e: &str) -> serde_json::Value {
    rig.ok(
        "component.get",
        json!({"entity": e, "component": "AudioPlayback", "world": "play"}),
    )["value"]
        .clone()
}

#[test]
fn a_playing_emitter_follows_a_live_pitch_change() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.looped.clone();
    let e = rig.spawn(json!({"AudioEmitter": {"cue": cue}, "AudioPlayback": {}}));
    rig.steps(2);
    let before = playback_of(&mut rig, &e)["position"].as_f64().unwrap();
    rig.patch_play(&e, "AudioEmitter", json!({"pitch": 2.0}));
    rig.steps(2);
    let after = playback_of(&mut rig, &e);
    assert_eq!(after["pitch"].as_f64(), Some(2.0), "{after}");
    let moved = after["position"].as_f64().unwrap() - before;
    assert!((moved - 3.0 / 60.0).abs() < 1e-5, "moved {moved}: {after}");
    let audio = rig.audio();
    let core = audio.lock();
    let pitches: Vec<f32> = core.playing().values().map(|v| v.pitch.1).collect();
    assert_eq!(pitches, [2.0], "the voice plays at the new multiplier");
}

#[test]
fn a_playing_one_shot_follows_a_live_pitch_change() {
    let mut rig = Rig::new(1, Backend::Offline);
    let cue = rig.cues.looped.clone();
    let e = rig.spawn(json!({
        "AudioPlayback": {},
        "test.Bell": {"cue": cue, "at": [0], "retune": [2, 2.0]},
    }));
    rig.steps(3);
    let before = playback_of(&mut rig, &e)["position"].as_f64().unwrap();
    rig.steps(2);
    let after = playback_of(&mut rig, &e);
    assert_eq!(after["pitch"].as_f64(), Some(2.0), "{after}");
    let moved = after["position"].as_f64().unwrap() - before;
    assert!((moved - 3.0 / 60.0).abs() < 1e-5, "moved {moved}: {after}");
    let audio = rig.audio();
    let core = audio.lock();
    let pitches: Vec<f32> = core.playing().values().map(|v| v.pitch.1).collect();
    assert_eq!(
        pitches,
        [2.0],
        "the one-shot's voice plays at the new multiplier"
    );
}
