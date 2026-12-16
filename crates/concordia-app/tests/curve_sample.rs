//! `anim.curve_sample` (M20 20.7): the curve editor's samples are playback's. Keys sampled here
//! match `anim.key_get` on the saved clip at fractional frames; bad input is refused with a pointer.

use std::time::Instant;

use serde_json::{Value, json};

use super::anim_project::{Stage, WAVE, pointer};

const CHANNEL: &str = "forearm_r_fk.rotation.z";

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

#[test]
fn samples_match_playback_at_fractional_frames() {
    let mut s = Stage::new();
    let clip = s.ok("anim.clip_get", json!({"clip": WAVE}));
    let keys = clip["curves"][CHANNEL].clone();
    assert!(keys.as_array().unwrap().len() >= 2, "{keys}");
    let frames: Vec<f64> = (0..=96).map(|i| f64::from(i) * 0.5).collect();
    let drawn = s.ok("anim.curve_sample", json!({"keys": keys, "frames": frames}));
    let played = s.ok(
        "anim.key_get",
        json!({"path": WAVE, "channel": CHANNEL, "frames": frames}),
    );
    let played: Vec<f64> = played["channels"][0]["samples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["value"].as_f64().unwrap())
        .collect();
    let drawn = floats(&drawn["values"]);
    assert_eq!(drawn.len(), frames.len());
    for (i, (d, p)) in drawn.iter().zip(&played).enumerate() {
        assert!((d - p).abs() < 1e-5, "frame {}: {d} vs {p}", frames[i]);
    }
}

#[test]
fn unsaved_keys_sample_with_their_interpolation_and_hold_outside() {
    let mut s = Stage::new();
    let keys = json!([
        {"frame": 0, "value": 0.0, "interp": "Linear"},
        {"frame": 10, "value": 10.0, "interp": "Constant"},
        {"frame": 20, "value": 30.0},
    ]);
    let out = s.ok(
        "anim.curve_sample",
        json!({"keys": keys, "frames": [-5.0, 0.0, 5.0, 10.0, 15.0, 19.99, 20.0, 99.0]}),
    );
    assert_eq!(
        floats(&out["values"]),
        vec![0.0, 0.0, 5.0, 10.0, 10.0, 10.0, 30.0, 30.0]
    );
}

#[test]
fn bad_input_is_refused_with_a_pointer() {
    let mut s = Stage::new();
    let one = json!([{"frame": 0, "value": 1.0}]);
    let cases = [
        (json!({"keys": [], "frames": [0.0]}), "/keys"),
        (
            json!({"keys": [{"frame": 5, "value": 0.0}, {"frame": 5, "value": 1.0}], "frames": [0.0]}),
            "/keys",
        ),
        (
            json!({"keys": [{"frame": 9, "value": 0.0}, {"frame": 2, "value": 1.0}], "frames": [0.0]}),
            "/keys",
        ),
        (json!({"keys": one, "frames": vec![0.0; 65_537]}), "/frames"),
    ];
    for (params, want) in cases {
        let e = s.err("anim.curve_sample", params);
        assert_eq!(pointer(&e), want, "{}", e.message);
    }
    let fine = s.ok("anim.curve_sample", json!({"keys": one, "frames": []}));
    assert_eq!(fine["values"], json!([]));
}

/// The curve editor samples a few thousand points per redraw; the most a call allows stays quick.
#[test]
fn the_largest_sample_stays_quick() {
    let mut s = Stage::new();
    let keys: Vec<Value> = (0..200)
        .map(|i| json!({"frame": i * 5, "value": f64::from(i % 7)}))
        .collect();
    let frames: Vec<f64> = (0..65_536)
        .map(|i| f64::from(i) * 995.0 / 65_536.0)
        .collect();
    let start = Instant::now();
    let out = s.ok("anim.curve_sample", json!({"keys": keys, "frames": frames}));
    let took = start.elapsed();
    eprintln!("65,536 samples over 200 keys: {took:?}");
    assert_eq!(out["values"].as_array().unwrap().len(), 65_536);
    assert!(took.as_millis() < 2_000, "{took:?}");
}
