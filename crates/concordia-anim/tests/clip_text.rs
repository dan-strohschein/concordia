//! The `.clip.ron` text model (M12 12.10a, ADR-0264): canonical text, validation with paths and
//! suggestions, and sampling control curves at clip times.

use std::collections::BTreeMap;

use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{
    BoneTrack, CLIP_VERSION, Clip, ClipCurves, ClipDiagnostic, ClipDiagnosticKind, Key, read_clip,
    write_clip,
};
use concordia_assets::AssetRef;
use proptest::prelude::*;

const RIG: &str = "asset:018bcfe5-6800-7000-a424-6c55076b137f";

fn rig() -> Option<AssetRef> {
    Some(RIG.parse().unwrap())
}

fn k(frame: u32, value: f32, interp: Interp, tangent: Tangent) -> Key {
    Key {
        frame,
        value,
        interp,
        tangent,
    }
}

/// The phase 12.10 example, plus a rotation channel, a bone track and events.
fn wave() -> Clip {
    let mut curves = BTreeMap::new();
    curves.insert(
        "foot_l_ik.translation.y".to_owned(),
        vec![
            k(0, 0.0, Interp::Cubic, Tangent::Auto),
            k(12, 0.25, Interp::Cubic, Tangent::Auto),
            k(24, 0.0, Interp::Linear, Tangent::Flat),
        ],
    );
    curves.insert(
        "hand_r.rotation.z".to_owned(),
        vec![
            k(0, -30.0, Interp::Constant, Tangent::User(0.5, -1.25)),
            k(48, 45.0, Interp::Cubic, Tangent::Auto),
        ],
    );
    let mut bones = BTreeMap::new();
    bones.insert(
        "spine".to_owned(),
        BoneTrack {
            translation: Vec::new(),
            rotation: (0..=48).map(|_| [0.0, 0.0, 0.0, 1.0]).collect(),
            scale: Vec::new(),
        },
    );
    let mut events = BTreeMap::new();
    events.insert("footstep".to_owned(), vec![6, 30]);
    Clip {
        version: CLIP_VERSION,
        rate: 30,
        frames: 48,
        looping: true,
        rig: rig(),
        curves,
        bones,
        events,
    }
}

#[test]
fn clip_roundtrips_canonically() {
    let text = write_clip(&wave()).unwrap();
    insta::assert_snapshot!("wave_canonical", text);
    assert_eq!(read_clip(&text).unwrap(), wave());
    assert_eq!(write_clip(&read_clip(&text).unwrap()).unwrap(), text);

    // The phase 12.10 example as written in the plan (field order and spacing are its own) reads
    // and is rewritten canonically.
    let example = r#"Clip(
      version: 1, rate: 30, frames: 48, looping: true,
      rig: Some("asset:018bcfe5-6800-7000-a424-6c55076b137f"),
      curves: {
        "foot_l_ik.translation.y": [
          (frame: 0, value: 0.0, interp: Cubic, tangent: Auto),
          (frame: 12, value: 0.25, interp: Cubic, tangent: Auto),
          (frame: 24, value: 0.0, interp: Linear, tangent: Flat),
        ],
      },
      bones: {},
      events: {},
    )"#;
    let read = read_clip(example).unwrap();
    assert_eq!(read.curves["foot_l_ik.translation.y"].len(), 3);
    let canonical = write_clip(&read).unwrap();
    assert_ne!(canonical, example);
    assert_eq!(
        write_clip(&read_clip(&canonical).unwrap()).unwrap(),
        canonical
    );

    // Interpolation and tangent may be left out: Cubic and Auto.
    let short = example.replace(", interp: Cubic, tangent: Auto", "");
    assert_eq!(read_clip(&short).unwrap(), read);
}

#[test]
fn looping_clip_samples_frame_0_at_the_end() {
    let channel = "foot_l_ik.translation.y";
    let mut clip = wave();
    clip.curves.insert(
        channel.to_owned(),
        vec![
            k(0, 0.0, Interp::Linear, Tangent::Auto),
            k(24, 1.0, Interp::Linear, Tangent::Auto),
            k(48, 0.5, Interp::Linear, Tangent::Auto),
        ],
    );
    let duration = clip.duration();
    assert_eq!(duration, 48.0 / 30.0);
    let looping = ClipCurves::new(&clip).unwrap();
    assert_eq!(looping.sample(channel, 0.0), Some(0.0));
    assert_eq!(looping.sample(channel, 24.0 / 30.0), Some(1.0));
    assert_eq!(
        looping.sample(channel, duration),
        Some(0.0),
        "the end of a looping clip is frame 0"
    );
    assert_eq!(looping.sample(channel, duration + 24.0 / 30.0), Some(1.0));
    let near_end = looping.sample(channel, 47.0 / 30.0).unwrap();
    assert!(
        (near_end - (1.0 - 0.5 * 23.0 / 24.0)).abs() < 1e-5,
        "{near_end}"
    );

    clip.looping = false;
    let once = ClipCurves::new(&clip).unwrap();
    assert_eq!(
        once.sample(channel, duration),
        Some(0.5),
        "a one-shot holds its end"
    );
    assert_eq!(once.sample(channel, duration * 3.0), Some(0.5));
    assert_eq!(once.sample("nope.value", 0.0), None);
}

fn kinds(problems: &[ClipDiagnostic]) -> Vec<(ClipDiagnosticKind, &str)> {
    problems.iter().map(|d| (d.kind, d.path.as_str())).collect()
}

#[test]
fn unknown_channel_suggests_the_nearest_control() {
    let mut clip = wave();
    let keys = clip.curves["foot_l_ik.translation.y"].clone();
    clip.curves.insert("foot_l_ikk.rotation.x".to_owned(), keys);
    let controls = ["foot_l_ik", "foot_r_ik", "hand_r"];
    let problems = clip.validate_against(controls);
    assert_eq!(
        kinds(&problems),
        vec![(
            ClipDiagnosticKind::UnknownControl,
            "/curves/foot_l_ikk.rotation.x"
        )]
    );
    let fix = problems[0].suggestion.as_deref().unwrap_or_default();
    assert!(fix.contains("foot_l_ik.rotation.x"), "{fix}");
    assert!(
        problems[0].message.contains("foot_l_ikk"),
        "{}",
        problems[0]
    );
    assert!(
        wave().validate_against(controls).is_empty(),
        "every channel of the example names a control"
    );
}

#[test]
fn validation_collects_every_problem_with_a_path() {
    let mut clip = wave();
    clip.version = 2;
    clip.rate = 0;
    clip.curves.insert(
        "foot_l_ik.rotate.x".to_owned(),
        vec![k(0, 0.0, Interp::Cubic, Tangent::Auto)],
    );
    clip.curves.insert(
        "hand_r.translation.y".to_owned(),
        vec![
            k(10, 0.0, Interp::Cubic, Tangent::Auto),
            k(10, 1.0, Interp::Cubic, Tangent::Auto),
            k(60, f32::NAN, Interp::Cubic, Tangent::Auto),
        ],
    );
    clip.bones.get_mut("spine").unwrap().rotation.pop();
    clip.events.insert("hit".to_owned(), vec![49]);
    let problems = clip.validate();
    assert_eq!(
        kinds(&problems),
        vec![
            (ClipDiagnosticKind::Bones, "/bones/spine/rotation"),
            (
                ClipDiagnosticKind::ChannelName,
                "/curves/foot_l_ik.rotate.x"
            ),
            (
                ClipDiagnosticKind::Key,
                "/curves/hand_r.translation.y/1/frame"
            ),
            (
                ClipDiagnosticKind::Key,
                "/curves/hand_r.translation.y/2/frame"
            ),
            (
                ClipDiagnosticKind::Key,
                "/curves/hand_r.translation.y/2/value"
            ),
            (ClipDiagnosticKind::Event, "/events/hit/0"),
            (ClipDiagnosticKind::Header, "/rate"),
            (ClipDiagnosticKind::Header, "/version"),
        ],
        "{problems:#?}"
    );
    let rotate = &problems[1];
    assert_eq!(rotate.suggestion.as_deref(), Some("foot_l_ik.rotation.x"));

    let mut no_rig = wave();
    no_rig.rig = None;
    assert_eq!(
        kinds(&no_rig.validate()),
        vec![(ClipDiagnosticKind::Header, "/rig")],
        "control curves need a rig"
    );

    // Reading reports shape problems with their paths too.
    let text = write_clip(&wave())
        .unwrap()
        .replace("frames: 48", "frames: -1");
    let problems = read_clip(&text).unwrap_err();
    assert_eq!(problems[0].kind, ClipDiagnosticKind::Schema, "{problems:?}");
    assert!(problems[0].path.contains("frames"), "{problems:?}");
    assert!(write_clip(&clip).is_err(), "an invalid clip isn't written");
}

/// One edit an agent could make to a clip, kept valid.
#[derive(Debug, Clone)]
enum Edit {
    SetKey {
        channel: usize,
        frame: u32,
        value: f32,
        interp: Interp,
        tangent: Tangent,
    },
    DeleteKey {
        channel: usize,
        index: usize,
    },
    Event {
        name: usize,
        frame: u32,
    },
    Retime {
        rate: u32,
        frames: u32,
        looping: bool,
    },
}

const CHANNELS: [&str; 4] = [
    "foot_l_ik.translation.y",
    "hand_r.rotation.z",
    "hip.scale.x",
    "blink.value",
];

fn interp() -> impl Strategy<Value = Interp> {
    prop_oneof![
        Just(Interp::Constant),
        Just(Interp::Linear),
        Just(Interp::Cubic)
    ]
}

fn tangent() -> impl Strategy<Value = Tangent> {
    prop_oneof![
        Just(Tangent::Auto),
        Just(Tangent::Flat),
        (-1e3f32..1e3, -1e3f32..1e3).prop_map(|(i, o)| Tangent::User(i, o)),
    ]
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0..4usize, 0..=48u32, -1e4f32..1e4, interp(), tangent()).prop_map(
            |(channel, frame, value, interp, tangent)| Edit::SetKey {
                channel,
                frame,
                value,
                interp,
                tangent
            }
        ),
        (0..4usize, 0..4usize).prop_map(|(channel, index)| Edit::DeleteKey { channel, index }),
        (0..3usize, 0..=48u32).prop_map(|(name, frame)| Edit::Event { name, frame }),
        (1..=120u32, 48..=96u32, any::<bool>()).prop_map(|(rate, frames, looping)| Edit::Retime {
            rate,
            frames,
            looping
        }),
    ]
}

/// Applies `edit` as `anim.key_set` / `key_delete` would: keys stay sorted, one per frame.
fn apply(clip: &mut Clip, edit: &Edit) {
    match edit.clone() {
        Edit::SetKey {
            channel,
            frame,
            value,
            interp,
            tangent,
        } => {
            let keys = clip.curves.entry(CHANNELS[channel].to_owned()).or_default();
            keys.retain(|k| k.frame != frame);
            keys.push(k(frame, value, interp, tangent));
            keys.sort_by_key(|k| k.frame);
        }
        Edit::DeleteKey { channel, index } => {
            if let Some(keys) = clip.curves.get_mut(CHANNELS[channel])
                && index < keys.len()
                && keys.len() > 1
            {
                keys.remove(index);
            }
        }
        Edit::Event { name, frame } => {
            let frames = clip
                .events
                .entry(["hit", "step", "wave"][name].to_owned())
                .or_default();
            frames.push(frame);
            frames.sort_unstable();
            frames.dedup();
        }
        Edit::Retime {
            rate,
            frames,
            looping,
        } => {
            clip.rate = rate;
            clip.looping = looping;
            clip.frames = frames;
            for track in clip.bones.values_mut() {
                track
                    .rotation
                    .resize((frames + 1) as usize, [0.0, 0.0, 0.0, 1.0]);
            }
        }
    }
}

proptest! {
    #[test]
    fn clip_text_is_canonical_after_any_edit(edits in prop::collection::vec(edit(), 1..12)) {
        let mut clip = wave();
        for e in &edits {
            apply(&mut clip, e);
            prop_assert!(clip.validate().is_empty(), "{:?} after {:?}", clip.validate(), e);
            let text = write_clip(&clip).unwrap();
            let read = read_clip(&text).unwrap();
            prop_assert_eq!(&read, &clip);
            prop_assert_eq!(write_clip(&read).unwrap(), text);
        }
    }
}
