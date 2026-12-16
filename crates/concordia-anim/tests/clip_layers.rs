//! Bone layers at import (M20 20.8, ADR-0421): `bone_clip` folds layers into the tracks, so a
//! layered clip imports to the same channels as a plain one and plays at the same cost.

use std::time::Instant;

use concordia_anim::{BoneTrack, Clip, Key, sample_channel};
use concordia_core::id::EntityId;

const BONES: usize = 30;
const FRAMES: u32 = 120;

fn plain() -> Clip {
    let mut clip = Clip::new(30, FRAMES);
    let n = FRAMES as usize + 1;
    for b in 0..BONES {
        let wave = |f: usize| (f as f32 * 0.1 + b as f32).sin();
        clip.bones.insert(
            format!("b{b}"),
            BoneTrack {
                translation: (0..n).map(|f| [wave(f), 0.0, 0.0]).collect(),
                rotation: (0..n)
                    .map(|f| {
                        let a = wave(f) * 0.5;
                        [0.0, (a / 2.0).sin(), 0.0, (a / 2.0).cos()]
                    })
                    .collect(),
                scale: vec![[1.0; 3]; n],
            },
        );
    }
    clip
}

fn key(frame: u32, value: f32) -> Key {
    Key {
        frame,
        value,
        interp: Default::default(),
        tangent: Default::default(),
    }
}

/// `plain()` with a layer on every axis of every part of every bone.
fn layered() -> Clip {
    let mut clip = plain();
    for b in 0..BONES {
        for part in ["translation", "rotation", "scale"] {
            let rest = if part == "scale" { 1.0 } else { 0.0 };
            for axis in ["x", "y", "z"] {
                clip.layers.insert(
                    format!("b{b}.{part}.{axis}"),
                    vec![key(0, rest), key(60, rest + 0.3), key(FRAMES, rest)],
                );
            }
        }
    }
    clip
}

#[test]
fn layers_fold_into_the_same_channels_and_cost_nothing_extra_to_play() {
    let target: EntityId = "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap();
    let start = Instant::now();
    let with = layered().bone_clip("layered", target).unwrap();
    eprintln!(
        "importing {BONES} layered bones x {FRAMES} frames: {:?}",
        start.elapsed()
    );
    let without = plain().bone_clip("plain", target).unwrap();
    assert_eq!(
        with.channels.len(),
        without.channels.len(),
        "no extra channels"
    );
    assert!(
        with.channels
            .iter()
            .zip(&without.channels)
            .any(|(a, b)| a.values != b.values),
        "the layers change the motion"
    );
    let times: Vec<f32> = (0..2000).map(|i| i as f32 * 4.0 / 2000.0).collect();
    let cost = |data: &concordia_assets::ClipData| {
        (0..5)
            .map(|_| {
                let start = Instant::now();
                for c in &data.channels {
                    std::hint::black_box(sample_channel(c, &times));
                }
                start.elapsed().as_secs_f64()
            })
            .fold(f64::INFINITY, f64::min)
    };
    let (a, b) = (cost(&with), cost(&without));
    eprintln!("sampling: layered {a:.6}s, plain {b:.6}s ({:.2}x)", a / b);
    assert!(a <= b * 1.5, "layered {a}s vs plain {b}s");
}

#[test]
fn a_layer_folds_by_the_adr_rules() {
    let mut clip = plain();
    let base = clip.bones["b0"].clone();
    for (name, value) in [
        ("b0.translation.y", 2.0),
        ("b0.rotation.x", 90.0),
        ("b0.scale.z", 3.0),
    ] {
        clip.layers.insert(name.into(), vec![key(0, value)]);
    }
    let folded = &clip.layered_bones(None)["b0"];
    for f in [0, 37, 120] {
        let t = folded.translation[f];
        assert_eq!(t, [base.translation[f][0], 2.0, 0.0], "translation adds");
        assert_eq!(folded.scale[f], [1.0, 1.0, 3.0], "scale multiplies");
        let q = concordia_core::math::Quat::from_array(base.rotation[f])
            * concordia_core::math::Quat::from_rotation_x(90f32.to_radians());
        let got = concordia_core::math::Quat::from_array(folded.rotation[f]);
        assert!(
            got.dot(q).abs() > 0.99999,
            "rotation applies after the track's"
        );
    }
    let only = clip.layered_bones(Some(&["b1".into()]));
    assert_eq!(only["b0"], base, "a bone left out keeps its track");
}
