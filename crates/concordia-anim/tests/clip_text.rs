//! The `.clip.ron` text model (M12 12.10a, ADR-0264): canonical text, validation with paths and
//! suggestions, and sampling control curves at clip times.

use std::collections::BTreeMap;

use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{
    Axis, BoneTrack, CLIP_VERSION, ChannelName, Clip, ClipCurves, ClipDiagnostic,
    ClipDiagnosticKind, ControlField, Key, read_clip, write_clip,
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
        ..Clip::new(30, 48)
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

/// A small valid clip: 4 frames at 4 fps, one curve, one bone track, one event.
fn small() -> Clip {
    Clip {
        version: CLIP_VERSION,
        rate: 4,
        frames: 4,
        looping: false,
        rig: rig(),
        curves: BTreeMap::from([(
            "hip.translation.y".to_owned(),
            vec![
                k(0, 0.0, Interp::Cubic, Tangent::Auto),
                k(4, 1.0, Interp::Cubic, Tangent::Auto),
            ],
        )]),
        bones: BTreeMap::from([(
            "spine".to_owned(),
            BoneTrack {
                translation: vec![[0.0; 3]; 5],
                rotation: vec![[0.0, 0.0, 0.0, 1.0]; 5],
                scale: Vec::new(),
            },
        )]),
        events: BTreeMap::from([("step".to_owned(), vec![2])]),
        ..Clip::new(4, 4)
    }
}

type Rule = (
    &'static str,
    fn(&mut Clip),
    ClipDiagnosticKind,
    &'static str,
    Option<&'static str>,
);

#[test]
fn each_validation_rule_reports_its_kind_path_and_fix() {
    use ClipDiagnosticKind::{Bones, ChannelName as Name, Event, Header, Key as KeyKind};
    let rules: [Rule; 15] = [
        (
            "old version",
            |c| c.version = 0,
            Header,
            "/version",
            Some("1"),
        ),
        ("zero rate", |c| c.rate = 0, Header, "/rate", Some("30")),
        ("zero frames", |c| c.frames = 0, Header, "/frames", None),
        (
            "key past the end",
            |c| c.curves.get_mut("hip.translation.y").unwrap()[1].frame = 5,
            KeyKind,
            "/curves/hip.translation.y/1/frame",
            None,
        ),
        (
            "no keys",
            |c| c.curves.get_mut("hip.translation.y").unwrap().clear(),
            KeyKind,
            "/curves/hip.translation.y",
            None,
        ),
        (
            "one bad slope",
            |c| {
                c.curves.get_mut("hip.translation.y").unwrap()[0].tangent =
                    Tangent::User(f32::NAN, 1.0)
            },
            KeyKind,
            "/curves/hip.translation.y/0/tangent",
            None,
        ),
        (
            "zero rotation",
            |c| c.bones.get_mut("spine").unwrap().rotation[2] = [0.0; 4],
            Bones,
            "/bones/spine/rotation/2",
            None,
        ),
        (
            "one non-finite component",
            |c| c.bones.get_mut("spine").unwrap().translation[1][0] = f32::INFINITY,
            Bones,
            "/bones/spine/translation/1",
            None,
        ),
        (
            "empty bone name",
            |c| {
                c.bones.insert(String::new(), BoneTrack::default());
            },
            Bones,
            "/bones/",
            None,
        ),
        (
            "repeated event frame",
            |c| {
                c.events.insert("step".to_owned(), vec![2, 2]);
            },
            Event,
            "/events/step/1",
            None,
        ),
        (
            "empty event name",
            |c| {
                c.events.insert(String::new(), vec![1]);
            },
            Event,
            "/events/",
            None,
        ),
        (
            "slash in a channel",
            |c| {
                c.curves.insert(
                    "hip/x.value".to_owned(),
                    vec![k(0, 0.0, Interp::Cubic, Tangent::Auto)],
                );
            },
            Name,
            "/curves/hip~1x.value",
            None,
        ),
        (
            "tilde in a channel",
            |c| {
                c.curves.insert(
                    "hip~x.value".to_owned(),
                    vec![k(0, 0.0, Interp::Cubic, Tangent::Auto)],
                );
            },
            Name,
            "/curves/hip~0x.value",
            None,
        ),
        (
            "transform without an axis",
            |c| {
                c.curves.insert(
                    "hip.scale".to_owned(),
                    vec![k(0, 1.0, Interp::Cubic, Tangent::Auto)],
                );
            },
            Name,
            "/curves/hip.scale",
            Some("hip.scale.x"),
        ),
        (
            "misspelt field",
            |c| {
                c.curves.insert(
                    "hip.rotaton.z".to_owned(),
                    vec![k(0, 1.0, Interp::Cubic, Tangent::Auto)],
                );
            },
            Name,
            "/curves/hip.rotaton.z",
            Some("hip.rotation.z"),
        ),
    ];
    assert!(small().validate().is_empty(), "{:?}", small().validate());
    for (rule, edit, kind, path, fix) in rules {
        let mut clip = small();
        edit(&mut clip);
        let problems = clip.validate();
        let found = problems.iter().find(|d| d.path == path);
        let Some(d) = found else {
            panic!("{rule}: no problem at {path}: {problems:#?}");
        };
        assert_eq!(d.kind, kind, "{rule}");
        assert_eq!(d.suggestion.as_deref(), fix, "{rule}");
    }

    // Allowed: zero scale (hiding a part), dashes in control names.
    let mut clip = small();
    clip.bones.get_mut("spine").unwrap().scale = vec![[0.0; 3]; 5];
    clip.curves.insert(
        "foot-l_ik.value".to_owned(),
        vec![k(0, 1.0, Interp::Cubic, Tangent::Auto)],
    );
    assert!(clip.validate().is_empty(), "{:?}", clip.validate());
}

#[test]
fn channel_names_parse_every_field_and_axis() {
    let ok = [
        (
            "foot_l-ik.translation.x",
            ControlField::Translation,
            Some(Axis::X),
        ),
        ("hip.rotation.y", ControlField::Rotation, Some(Axis::Y)),
        ("hip.scale.z", ControlField::Scale, Some(Axis::Z)),
        ("blink.value", ControlField::Value, None),
        ("aim.value.z", ControlField::Value, Some(Axis::Z)),
    ];
    for (name, field, axis) in ok {
        let parsed = ChannelName::parse(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((parsed.field, parsed.axis), (field, axis), "{name}");
        assert_eq!(parsed.to_string(), name, "round trip");
    }
    assert_eq!(ChannelName::parse("hip.rotation.y").unwrap().control, "hip");
    let bad = [
        (".value", None),
        ("hip", None),
        ("a.b.c.d", None),
        ("hip.translation", Some("hip.translation.x")),
        ("hip.rotation.w", None),
        ("hip.rotaton.x", Some("hip.rotation.x")),
        ("h p.value", None),
    ];
    for (name, fix) in bad {
        let e = ChannelName::parse(name).expect_err(name);
        assert_eq!(e.suggestion.as_deref(), fix, "{name}");
        assert!(e.message.contains(name), "{name}: {}", e.message);
    }
}

#[test]
fn read_write_and_sampling_refuse_invalid_clips() {
    let text = write_clip(&small()).unwrap().replace("rate: 4", "rate: 0");
    let problems = read_clip(&text).unwrap_err();
    assert_eq!(
        kinds(&problems),
        vec![(ClipDiagnosticKind::Header, "/rate")]
    );
    let mut clip = small();
    clip.rate = 0;
    assert_eq!(
        kinds(&write_clip(&clip).unwrap_err()),
        vec![(ClipDiagnosticKind::Header, "/rate")]
    );
    assert!(ClipCurves::new(&clip).is_err());
    assert_eq!(clip.duration(), 0.0, "no rate, no length");
    clip.rate = 1;
    assert_eq!(clip.duration(), 4.0);
}

#[test]
fn validate_against_sorts_control_problems_with_the_rest() {
    let mut clip = small();
    clip.version = 9;
    let problems = clip.validate_against(["spine"]);
    assert_eq!(
        kinds(&problems),
        vec![
            (
                ClipDiagnosticKind::UnknownControl,
                "/curves/hip.translation.y"
            ),
            (ClipDiagnosticKind::Header, "/version"),
        ]
    );
}

#[test]
fn clip_curves_keep_each_keys_tangent_and_hold_non_finite_times_at_frame_0() {
    let mut clip = small();
    // Not an extremum, so Auto would give slope 0.5 at frame 2; Flat gives 0.
    clip.curves.insert(
        "hip.translation.y".to_owned(),
        vec![
            k(0, 0.0, Interp::Cubic, Tangent::Flat),
            k(2, 1.0, Interp::Cubic, Tangent::Flat),
            k(4, 2.0, Interp::Cubic, Tangent::Flat),
        ],
    );
    let curves = ClipCurves::new(&clip).unwrap();
    // Frame 1, span 2, s = 1/2, both slopes 0: 0.5·0 + 0.5·1.
    assert_eq!(curves.sample_frame("hip.translation.y", 1.0), Some(0.5));
    assert_eq!(curves.frame_at(f32::NAN), 0.0);
    assert_eq!(curves.frame_at(f32::INFINITY), 0.0, "not the end");
    assert_eq!(curves.sample("hip.translation.y", f32::INFINITY), Some(0.0));
    assert_eq!(
        curves.channels().collect::<Vec<_>>(),
        vec!["hip.translation.y"]
    );
}

/// 21.88: a bone kept at its source keys (stepped rotation, linear translation) and an exact
/// length round-trip, play as keyed channels for that length, and are validated.
#[test]
fn keyed_bones_and_an_exact_length_roundtrip_play_and_validate() {
    use concordia_anim::{KeyedBone, PartKeys};
    use concordia_assets::Interpolation;
    let mut clip = Clip::new(60, 1);
    clip.looping = false;
    clip.length = Some(0.001);
    clip.keyed.insert(
        "hand".to_owned(),
        KeyedBone {
            values: BoneTrack {
                translation: vec![[0.0; 3], [1.0, 0.0, 0.0]],
                rotation: vec![[0.0, 0.0, 0.0, 1.0]],
                scale: Vec::new(),
            },
            translation: PartKeys {
                times: vec![0.0, 0.0123],
                step: false,
            },
            rotation: PartKeys {
                times: vec![0.0005],
                step: true,
            },
            scale: PartKeys::default(),
        },
    );
    let text = write_clip(&clip).unwrap();
    assert_eq!(read_clip(&text).unwrap(), clip);
    assert_eq!(clip.duration(), 0.001);
    let target = "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap();
    let data = clip.bone_clip("hit", target).unwrap();
    assert_eq!(data.duration, 0.001);
    let parts: Vec<_> = data
        .channels
        .iter()
        .map(|c| (c.interpolation, c.times.clone(), c.values.len()))
        .collect();
    assert_eq!(
        parts,
        [
            (Interpolation::Linear, vec![0.0, 0.0123], 6),
            (Interpolation::Step, vec![0.0005], 4),
        ]
    );

    let mut bad = clip.clone();
    bad.length = Some(0.02);
    bad.keyed.get_mut("hand").unwrap().translation.times = vec![0.0123, 0.0];
    bad.bones.insert("hand".to_owned(), BoneTrack::default());
    assert_eq!(
        kinds(&bad.validate()),
        vec![
            (ClipDiagnosticKind::Bones, "/keyed/hand"),
            (ClipDiagnosticKind::Bones, "/keyed/hand/translation/times"),
            (ClipDiagnosticKind::Header, "/length"),
        ]
    );
}
