//! ADR-0421's clip format additions (M20 20.3): existing clips read and write byte for byte,
//! notify tracks and layers validate with pointers, and edits keep notifies and tracks in step.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{
    BoneTrack, Clip, ClipDiagnosticKind, ClipEdit, ControlField, Key, KeyGroup, LayerChannel,
    Notifies, read_clip, write_clip,
};
use concordia_assets::{ClipEvent, NotifyLayout};

fn key(frame: u32, value: f32) -> Key {
    Key {
        frame,
        value,
        interp: Interp::Cubic,
        tangent: Tangent::Auto,
    }
}

/// Every `.clip.ron` under `dir`.
fn clip_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            clip_files(&path, out);
        } else if path.to_string_lossy().ends_with(".clip.ron") {
            out.push(path);
        }
    }
}

#[test]
fn every_example_clip_rewrites_byte_for_byte() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    clip_files(&examples, &mut files);
    assert!(files.len() >= 3, "{files:?}");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let clip = read_clip(&text).unwrap_or_else(|e| panic!("{}: {e:?}", file.display()));
        assert_eq!(write_clip(&clip).unwrap(), text, "{}", file.display());
    }
}

#[test]
fn the_additions_round_trip_and_stay_out_of_the_text_when_empty() {
    let plain = Clip::new(30, 10);
    let text = write_clip(&plain).unwrap();
    for field in ["notifies", "preview_mesh", "source", "layers"] {
        assert!(!text.contains(field), "{field} in {text}");
    }
    let mut full = Clip::new(30, 10);
    full.events.insert("step".into(), vec![2, 8]);
    full.notifies = NotifyLayout {
        tracks: vec!["1".into(), "Feet".into()],
        placed: BTreeMap::from([("step".into(), vec!["Feet".into(), "1".into()])]),
    };
    full.preview_mesh = Some(
        "asset:018bcfe5-6800-7000-a424-6c55076b137f"
            .parse()
            .unwrap(),
    );
    full.source = Some(
        "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/walk"
            .parse()
            .unwrap(),
    );
    // Layers add to parts the clip animates (20.8), so the bone has a rotation track.
    full.bones.insert(
        "arm.l".into(),
        BoneTrack {
            rotation: vec![[0.0, 0.0, 0.0, 1.0]; 11],
            ..BoneTrack::default()
        },
    );
    full.layers
        .insert("arm.l.rotation.z".into(), vec![key(0, 0.0), key(10, 15.0)]);
    let text = write_clip(&full).unwrap();
    assert_eq!(read_clip(&text).unwrap(), full);
    assert_eq!(write_clip(&read_clip(&text).unwrap()).unwrap(), text);
}

#[test]
fn notify_tracks_and_layers_validate_with_pointers() {
    let mut clip = Clip::new(30, 10);
    clip.events.insert("step".into(), vec![2, 8]);
    clip.notifies = NotifyLayout {
        tracks: vec!["A".into(), "A".into(), String::new()],
        placed: BTreeMap::from([
            ("step".into(), vec!["A".into(), "B".into(), "A".into()]),
            ("ghost".into(), vec!["A".into()]),
        ]),
    };
    clip.layers.insert("arm.wobble.z".into(), vec![key(0, 0.0)]);
    clip.layers
        .insert("arm.rotation.x".into(), vec![key(11, f32::NAN)]);
    let paths: Vec<(ClipDiagnosticKind, String)> = clip
        .validate()
        .into_iter()
        .map(|d| (d.kind, d.path))
        .collect();
    for want in [
        (ClipDiagnosticKind::Notify, "/notifies/tracks/1"),
        (ClipDiagnosticKind::Notify, "/notifies/tracks/2"),
        (ClipDiagnosticKind::Notify, "/notifies/placed/step"),
        (ClipDiagnosticKind::Notify, "/notifies/placed/step/1"),
        (ClipDiagnosticKind::Notify, "/notifies/placed/ghost"),
        (ClipDiagnosticKind::Layer, "/layers/arm.wobble.z"),
        (ClipDiagnosticKind::Key, "/layers/arm.rotation.x/0/frame"),
        (ClipDiagnosticKind::Key, "/layers/arm.rotation.x/0/value"),
    ] {
        assert!(
            paths.contains(&(want.0, want.1.to_owned())),
            "{want:?} in {paths:?}"
        );
    }
}

#[test]
fn layer_channels_parse_from_the_right() {
    let c = LayerChannel::parse("spine.01.rotation.z").unwrap();
    assert_eq!(c.bone, "spine.01");
    assert_eq!(c.part, ControlField::Rotation);
    assert_eq!(c.to_string(), "spine.01.rotation.z");
    for bad in [
        "rotation.z",
        ".rotation.z",
        "arm.value.x",
        "arm.rotation.w",
        "arm",
    ] {
        assert!(LayerChannel::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn notifies_convert_both_ways_and_keep_tracks_in_step() {
    let mut clip = Clip::new(30, 10);
    clip.events.insert("step".into(), vec![2, 8]);
    let mut n = Notifies::of_text(&clip);
    n.apply(
        &ClipEdit::AddTrack {
            name: "Feet".into(),
            at: None,
        },
        10.0,
    )
    .unwrap();
    n.apply(
        &ClipEdit::MoveEvent {
            name: "step".into(),
            index: 1,
            frame: Some(1.0),
            track: Some("Feet".into()),
        },
        10.0,
    )
    .unwrap();
    n.into_text(&mut clip).unwrap();
    assert_eq!(clip.events["step"], [1, 2], "frame order");
    assert_eq!(clip.notifies.placed["step"], ["Feet", "1"], "tracks follow");
    assert!(clip.validate().is_empty(), "{:?}", clip.validate());

    let events = [
        ClipEvent {
            time: 0.1,
            name: "a".into(),
        },
        ClipEvent {
            time: 0.05,
            name: "a".into(),
        },
    ];
    let layout = NotifyLayout {
        tracks: vec!["1".into(), "X".into()],
        placed: BTreeMap::from([("a".into(), vec!["X".into(), "1".into()])]),
    };
    let n = Notifies::of_imported(&events, &layout, 30.0);
    assert_eq!(n.firings[0].track, "X", "placed by time order");
    let (back, layout_back) = n.into_imported(30.0);
    assert_eq!(back[0].time, 0.05, "unmoved times stay exact");
    assert_eq!(layout_back, layout);
}

#[test]
fn key_edits_refuse_what_they_cannot_do() {
    let mut clip = Clip::new(30, 10);
    clip.layers
        .insert("arm.rotation.z".into(), vec![key(0, 0.0), key(5, 1.0)]);
    let moved = ClipEdit::MoveKeys {
        on: KeyGroup::layers,
        channel: "arm.rotation.z".into(),
        frames: vec![0],
        by: 5,
    }
    .apply_motion(&mut clip.clone());
    assert_eq!(moved.unwrap_err().pointer, "/by", "onto a key that stays");
    let both = ClipEdit::MoveKeys {
        on: KeyGroup::layers,
        channel: "arm.rotation.z".into(),
        frames: vec![0, 5],
        by: 5,
    }
    .apply_motion(&mut clip);
    assert!(both.unwrap(), "moving a run together is fine");
    let frames: Vec<u32> = clip.layers["arm.rotation.z"]
        .iter()
        .map(|k| k.frame)
        .collect();
    assert_eq!(frames, [5, 10]);
    let missing = ClipEdit::SetKeyShape {
        on: KeyGroup::curves,
        channel: "arm.rotation.z".into(),
        frames: vec![0],
        interp: None,
        tangent: None,
    }
    .apply_motion(&mut clip);
    assert_eq!(
        missing.unwrap_err().pointer,
        "/channel",
        "curves aren't layers"
    );
}
