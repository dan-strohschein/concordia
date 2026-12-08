//! The animation editor's edits (M20 20.3): `anim.clip_apply` on text clips (every edit kind),
//! notify edits on imported clips (written to the model's `.import.ron`), all or nothing, one
//! undo step per call, and refusals with pointers.

use std::time::Instant;

use serde_json::{Value, json};

use super::anim_project::{RAISE, Stage, WALK, WAVE, WAVE_ASSET, pointer};

const ACTOR: &str = "agent:test";
const CURVE: &str = "forearm_r_fk.rotation.z";
const SIDECAR: &str = "assets/characters/mannequin.glb.import.ron";

fn apply(s: &mut Stage, clip: &str, edits: Value) -> Value {
    s.ok(
        "anim.clip_apply",
        json!({"clip": clip, "edits": edits, "actor": ACTOR}),
    )
}

fn refused(s: &mut Stage, clip: &str, edits: Value) -> String {
    let e = s.err(
        "anim.clip_apply",
        json!({"clip": clip, "edits": edits, "actor": ACTOR}),
    );
    pointer(&e)
}

fn get(s: &mut Stage, clip: &str) -> Value {
    s.ok("anim.clip_get", json!({"clip": clip}))
}

/// (name, index, frame, track) of every firing.
fn firings(clip: &Value) -> Vec<(String, u64, f64, String)> {
    clip["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["name"].as_str().unwrap().to_owned(),
                e["index"].as_u64().unwrap(),
                e["frame"].as_f64().unwrap(),
                e["track"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn key_frames(clip: &Value, group: &str, channel: &str) -> Vec<u64> {
    clip[group][channel]
        .as_array()
        .map(|keys| keys.iter().map(|k| k["frame"].as_u64().unwrap()).collect())
        .unwrap_or_default()
}

#[test]
fn every_motion_edit_kind_changes_a_text_clip() {
    let mut s = Stage::new();
    let before = key_frames(&get(&mut s, WAVE), "curves", CURVE);
    assert!(before.len() >= 2 && !before.contains(&20), "{before:?}");
    let out = apply(
        &mut s,
        WAVE,
        json!([
            {"SetHeader": {"looping": false, "preview_mesh": super::anim_project::MODEL}},
            {"SetKeys": {"on": "curves", "channel": CURVE, "keys": [
                {"frame": 20, "value": 45.0}
            ]}},
            {"SetKeyShape": {"on": "curves", "channel": CURVE, "frames": [20],
                "interp": "Linear", "tangent": "Flat"}},
            {"MoveKeys": {"on": "curves", "channel": CURVE, "frames": [20], "by": 2}},
        ]),
    );
    assert_eq!(out["path"], WAVE);
    assert_eq!(out["written"], true);
    let clip = get(&mut s, WAVE);
    assert_eq!(clip["looping"], false);
    assert_eq!(clip["preview_mesh"], super::anim_project::MODEL);
    let frames = key_frames(&clip, "curves", CURVE);
    assert!(frames.contains(&22) && !frames.contains(&20), "{frames:?}");
    let moved = clip["curves"][CURVE]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["frame"] == 22)
        .unwrap();
    assert_eq!(moved["value"], json!(45.0));
    assert_eq!(moved["interp"], "Linear");
    assert_eq!(moved["tangent"], "Flat");
    apply(
        &mut s,
        WAVE,
        json!([{"DeleteKeys": {"on": "curves", "channel": CURVE, "frames": [22]}}]),
    );
    assert_eq!(key_frames(&get(&mut s, WAVE), "curves", CURVE), before);

    // Layers add to bone tracks (20.8 refuses them on parts a clip doesn't animate), so they're
    // edited on a copy of the walk.
    let copy = "assets/anim/clips/walk_edits.clip.ron";
    s.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": copy, "actor": ACTOR}),
    );
    apply(
        &mut s,
        copy,
        json!([
            {"SetKeys": {"on": "layers", "channel": "upper_arm_r.rotation.z", "keys": [
                {"frame": 0, "value": 0.0}, {"frame": 24, "value": 30.0}
            ]}},
            {"SetKeys": {"on": "layers", "channel": "forearm_r.rotation.y", "keys": [
                {"frame": 10, "value": 5.0}
            ]}},
        ]),
    );
    assert_eq!(
        key_frames(&get(&mut s, copy), "layers", "upper_arm_r.rotation.z"),
        [0, 24]
    );
    apply(
        &mut s,
        copy,
        json!([{"RemoveLayers": {"bones": ["forearm_r"]}}]),
    );
    let clip = get(&mut s, copy);
    let layers: Vec<&String> = clip["layers"].as_object().unwrap().keys().collect();
    assert_eq!(layers, ["upper_arm_r.rotation.z"]);
    apply(&mut s, copy, json!([{"RemoveLayers": {}}]));
    assert_eq!(get(&mut s, copy)["layers"], json!({}));
    assert!(
        !s.read(copy).unwrap().contains("layers"),
        "an empty field stays out of the text"
    );
}

#[test]
fn notify_edits_place_events_on_tracks_in_a_text_clip() {
    let mut s = Stage::new();
    let clip = get(&mut s, RAISE);
    assert_eq!(clip["tracks"], json!(["1"]));
    assert_eq!(
        firings(&clip),
        [
            ("clap".into(), 0, 0.0, "1".into()),
            ("step".into(), 0, 1.0, "1".into()),
            ("clap".into(), 1, 2.0, "1".into()),
        ]
    );
    apply(
        &mut s,
        RAISE,
        json!([
            {"AddTrack": {"name": "Feet"}},
            {"AddTrack": {"name": "Hands", "at": 0}},
            {"AddEvent": {"name": "land", "frame": 2, "track": "Feet"}},
            {"MoveEvent": {"name": "step", "index": 0, "track": "Feet"}},
            {"MoveEvent": {"name": "clap", "index": 1, "frame": 1}},
            {"RenameEvent": {"name": "clap", "to": "snap"}},
            {"RenameTrack": {"name": "Feet", "to": "Legs"}},
        ]),
    );
    let clip = get(&mut s, RAISE);
    assert_eq!(clip["tracks"], json!(["Hands", "1", "Legs"]));
    assert_eq!(
        firings(&clip),
        [
            ("snap".into(), 0, 0.0, "1".into()),
            ("snap".into(), 1, 1.0, "1".into()),
            ("step".into(), 0, 1.0, "Legs".into()),
            ("land".into(), 0, 2.0, "Legs".into()),
        ]
    );
    let text = s.read(RAISE).unwrap();
    assert!(text.contains("notifies:"), "{text}");
    apply(
        &mut s,
        RAISE,
        json!([
            {"RemoveEvent": {"name": "snap", "index": 0}},
            {"RemoveTrack": {"name": "Legs"}},
        ]),
    );
    let clip = get(&mut s, RAISE);
    assert_eq!(clip["tracks"], json!(["Hands", "1"]));
    assert_eq!(firings(&clip), [("snap".into(), 0, 1.0, "1".into())]);
}

#[test]
fn notify_edits_on_an_imported_clip_land_in_the_model_sidecar() {
    let mut s = Stage::new();
    let walk = get(&mut s, WALK);
    assert_eq!(walk["read_only"], true);
    assert_eq!(walk["events"], json!([]));
    let last = walk["frames"].as_f64().unwrap();
    let out = apply(
        &mut s,
        WALK,
        json!([
            {"AddTrack": {"name": "Feet"}},
            {"AddEvent": {"name": "footstep_l", "frame": 3, "track": "Feet"}},
            {"AddEvent": {"name": "footstep_r", "frame": last, "track": "Feet"}},
            {"AddEvent": {"name": "breath", "frame": 1.5}},
        ]),
    );
    assert_eq!(out["path"], SIDECAR);
    let sidecar = s.read(SIDECAR).unwrap();
    for needle in ["clip_events", "clip_notify_tracks", "footstep_l", "Feet"] {
        assert!(sidecar.contains(needle), "{needle} in {sidecar}");
    }
    let walk = get(&mut s, WALK);
    assert_eq!(walk["tracks"], json!(["1", "Feet"]));
    let got = firings(&walk);
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!((got[0].0.as_str(), got[0].3.as_str()), ("breath", "1"));
    assert!(
        (got[0].2 - 1.5).abs() < 1e-4,
        "fractional frames on imported clips"
    );
    assert_eq!(
        (got[1].0.as_str(), got[1].3.as_str()),
        ("footstep_l", "Feet")
    );
    assert!(
        (got[2].2 - last).abs() < 1e-3,
        "the last frame is inside the clip"
    );

    let motion = refused(
        &mut s,
        WALK,
        json!([{"AddEvent": {"name": "x", "frame": 0}}, {"SetHeader": {"looping": true}}]),
    );
    assert_eq!(motion, "/edits/1");
    assert_eq!(
        firings(&get(&mut s, WALK)).len(),
        3,
        "nothing of a refused call lands"
    );

    s.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(
        get(&mut s, WALK)["events"],
        json!([]),
        "one undo, re-imported"
    );
    assert!(!s.read(SIDECAR).unwrap().contains("clip_events"));
}

#[test]
fn a_call_is_all_or_nothing_and_one_undo_step() {
    let mut s = Stage::new();
    let original = s.read(WAVE).unwrap();
    let p = refused(
        &mut s,
        WAVE,
        json!([
            {"AddEvent": {"name": "ok", "frame": 1}},
            {"DeleteKeys": {"on": "curves", "channel": CURVE, "frames": [999]}},
        ]),
    );
    assert_eq!(p, "/edits/1/frames/0");
    assert_eq!(s.read(WAVE).unwrap(), original, "nothing written");

    apply(
        &mut s,
        WAVE,
        json!([
            {"AddEvent": {"name": "a", "frame": 1}},
            {"AddEvent": {"name": "b", "frame": 2}},
            {"SetHeader": {"looping": false}},
        ]),
    );
    apply(
        &mut s,
        WAVE,
        json!([{"AddEvent": {"name": "c", "frame": 3}}]),
    );
    let two = s.read(WAVE).unwrap();
    s.ok("txn.undo", json!({"actor": ACTOR}));
    let one = s.read(WAVE).unwrap();
    assert!(one.contains("\"b\"") && !one.contains("\"c\""), "{one}");
    s.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(
        s.read(WAVE).unwrap(),
        original,
        "each call is one undo step"
    );
    s.ok("txn.redo", json!({"actor": ACTOR}));
    s.ok("txn.redo", json!({"actor": ACTOR}));
    assert_eq!(s.read(WAVE).unwrap(), two);
    let by_asset = apply(
        &mut s,
        WAVE_ASSET,
        json!([{"RemoveEvent": {"name": "c", "index": 0}}]),
    );
    assert_eq!(
        by_asset["path"], WAVE,
        "an asset reference edits the text clip"
    );
    let same = apply(&mut s, WAVE, json!([{"SetHeader": {"looping": false}}]));
    assert_eq!(same["written"], false, "no change, no edit");
}

#[test]
fn bad_edits_are_refused_with_pointers() {
    let mut s = Stage::new();
    let cases = [
        (json!([]), "/edits"),
        (
            json!([{"DeleteKeys": {"on": "curves", "channel": "forearm_r_fk.rotation.q", "frames": [0]}}]),
            "/edits/0/channel",
        ),
        (
            json!([{"MoveKeys": {"on": "curves", "channel": CURVE, "frames": [0], "by": -1}}]),
            "/edits/0/by",
        ),
        (
            json!([{"SetKeys": {"on": "layers", "channel": "upper_arm_r.wobble.z", "keys": [{"frame": 0, "value": 1.0}]}}]),
            "/edits/0",
        ),
        (
            json!([{"SetKeys": {"on": "layers", "channel": "upper_arm_r.rotation.z", "keys": [{"frame": 999, "value": 1.0}]}}]),
            "/edits/0",
        ),
        (
            json!([{"AddEvent": {"name": "x", "frame": 1.5}}]),
            "/edits/0/frame",
        ),
        (
            json!([{"AddEvent": {"name": "", "frame": 1}}]),
            "/edits/0/name",
        ),
        (
            json!([{"AddEvent": {"name": "x", "frame": 1, "track": "Nope"}}]),
            "/edits/0/track",
        ),
        (
            json!([{"MoveEvent": {"name": "nope", "index": 0, "frame": 1}}]),
            "/edits/0/name",
        ),
        (json!([{"RemoveTrack": {"name": "1"}}]), "/edits/0/name"),
        (json!([{"AddTrack": {"name": "1"}}]), "/edits/0/name"),
        (json!([{"AddTrack": {"name": "x", "at": 5}}]), "/edits/0/at"),
        (
            json!([{"RemoveLayers": {"bones": ["hand_r"]}}]),
            "/edits/0/bones/0",
        ),
        (json!([{"SetHeader": {"frames": 0}}]), "/edits/0"),
    ];
    let original = s.read(WAVE).unwrap();
    for (edits, want) in cases {
        assert_eq!(refused(&mut s, WAVE, edits.clone()), want, "{edits}");
    }
    assert_eq!(s.read(WAVE).unwrap(), original);
    let e = s.err(
        "anim.clip_apply",
        json!({"clip": "assets/nope.clip.ron", "edits": [{"RemoveLayers": {}}], "actor": ACTOR}),
    );
    assert_eq!(pointer(&e), "/clip");
    let notify = refused(
        &mut s,
        RAISE,
        json!([{"RemoveEvent": {"name": "clap", "index": 2}}]),
    );
    assert_eq!(notify, "/edits/0/index");
}

#[test]
fn an_edit_of_the_largest_fixture_clip_is_quick() {
    let mut s = Stage::new();
    s.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": "assets/anim/clips/walk.clip.ron", "actor": ACTOR}),
    );
    let started = Instant::now();
    apply(
        &mut s,
        "assets/anim/clips/walk.clip.ron",
        json!([{"AddEvent": {"name": "step", "frame": 4}}]),
    );
    let took = started.elapsed();
    let budget = if cfg!(debug_assertions) { 2000 } else { 200 };
    assert!(took.as_millis() < budget, "{took:?}");
}
