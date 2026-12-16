//! Property tracks (M21 21.20, ADR-0443): each interpolation mode against hand-computed values,
//! angle wrap, shortest-arc slerp, reflected writes and their errors, the `.clip.ron` section,
//! and deterministic play on an entity tree with no skeleton.

mod common;

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use common::Project;
use concordia_anim::{
    AnimLibrary, AnimPlayer, BoundProperty, Clip, ClipImporter, FieldCodecs, PropertyTarget,
    PropertyWriteError, add_processors, add_property_writer, insert_rest_poses, read_clip,
    write_clip, write_sample,
};
use concordia_assets::{
    EulerAxis, EulerOrder, Interp, PropertyKey, PropertyTrack, PropertyTrackError, Tangent,
    TrackKind, TrackValue,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_scene::builtin::{Hidden, Name, Parent, Transform};
use concordia_terra::{Schedule, SimLoop, World, WorldHash};

const EPS: f32 = 1e-5;

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    concordia_anim::register_types(&mut registry).unwrap();
    registry
}

fn key(time: f32, value: &[f32]) -> PropertyKey {
    PropertyKey {
        time,
        value: TrackValue::Numbers(value.to_vec()),
        tangents: Vec::new(),
    }
}

fn track(field: &str, kind: TrackKind, interp: Interp, keys: Vec<PropertyKey>) -> PropertyTrack {
    PropertyTrack {
        path: String::new(),
        component: "Transform".into(),
        field: field.into(),
        kind,
        interp,
        wrap: false,
        keys,
    }
}

fn numbers(value: TrackValue) -> Vec<f32> {
    match value {
        TrackValue::Numbers(v) => v,
        other => panic!("numbers expected, got {other:?}"),
    }
}

fn sample(track: &PropertyTrack, time: f32) -> Vec<f32> {
    numbers(BoundProperty::bind(track).unwrap().sample(time))
}

fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

#[test]
fn constant_linear_and_cubic_match_hand_computed_values() {
    let keys = vec![key(0.0, &[0.0, 10.0]), key(2.0, &[4.0, 20.0])];
    let linear = track(
        "/translation",
        TrackKind::Numbers,
        Interp::Linear,
        keys.clone(),
    );
    assert!(close(&sample(&linear, 0.5), &[1.0, 12.5]));
    assert!(
        close(&sample(&linear, -1.0), &[0.0, 10.0]),
        "held before the first key"
    );
    assert!(
        close(&sample(&linear, 9.0), &[4.0, 20.0]),
        "held after the last key"
    );

    let constant = track("/translation", TrackKind::Numbers, Interp::Constant, keys);
    assert!(close(&sample(&constant, 1.99), &[0.0, 10.0]));
    assert!(close(&sample(&constant, 2.0), &[4.0, 20.0]));

    // Hermite over one second from 0 to 1, slopes 2 out of the first key and 0 into the last:
    // h00·0 + h10·2 + h01·1 + h11·0 at s = ½ is 0.125·2 + 0.5 = 0.75.
    let mut cubic = track(
        "/translation/1",
        TrackKind::Numbers,
        Interp::Cubic,
        vec![key(0.0, &[0.0]), key(1.0, &[1.0])],
    );
    cubic.keys[0].tangents = vec![Tangent::User(2.0, 2.0)];
    cubic.keys[1].tangents = vec![Tangent::User(0.0, 0.0)];
    assert!(
        close(&sample(&cubic, 0.5), &[0.75]),
        "{:?}",
        sample(&cubic, 0.5)
    );
    // s = ¼: h10 = 0.140625, h01 = 0.15625 → 0.28125 + 0.15625.
    assert!(
        close(&sample(&cubic, 0.25), &[0.4375]),
        "{:?}",
        sample(&cubic, 0.25)
    );
}

#[test]
fn angles_wrap_the_short_way_round() {
    let keys = vec![key(0.0, &[350.0]), key(1.0, &[10.0])];
    let mut angle = track("/x", TrackKind::Numbers, Interp::Linear, keys);
    assert!(
        close(&sample(&angle, 0.5), &[180.0]),
        "plain numbers go the long way"
    );
    angle.wrap = true;
    let mid = sample(&angle, 0.5)[0];
    assert!(
        (mid.rem_euclid(360.0)).min(360.0 - mid.rem_euclid(360.0)) < 1e-3,
        "{mid}"
    );
    let quarter = sample(&angle, 0.25)[0].rem_euclid(360.0);
    assert!((quarter - 355.0).abs() < 1e-3, "{quarter}");
}

#[test]
fn quaternion_slerp_takes_the_shortest_arc() {
    // The second key is 90° about Y with its sign flipped: the long way is 270°.
    let end = -Quat::from_rotation_y(90f32.to_radians());
    let rotation = track(
        "/rotation",
        TrackKind::Quaternion,
        Interp::Linear,
        vec![
            key(0.0, &Quat::IDENTITY.to_array()),
            key(1.0, &end.to_array()),
        ],
    );
    let v = sample(&rotation, 0.5);
    let q = Quat::from_xyzw(v[0], v[1], v[2], v[3]);
    let want = Quat::from_rotation_y(45f32.to_radians());
    assert!(q.angle_between(want) < 1e-3, "{q} vs {want}");
    assert!((q.length() - 1.0).abs() < EPS, "unit");

    let cubic = PropertyTrack {
        interp: Interp::Cubic,
        ..rotation.clone()
    };
    let v = sample(&cubic, 0.5);
    let q = Quat::from_xyzw(v[0], v[1], v[2], v[3]);
    assert!(
        (q.length() - 1.0).abs() < EPS,
        "cubic rotations are normalized"
    );
    assert!(q.angle_between(want) < 1e-2, "{q}: still the short arc");
}

#[test]
fn invalid_tracks_are_rejected_not_bound() {
    let mut t = track(
        "/x",
        TrackKind::Numbers,
        Interp::Linear,
        vec![key(1.0, &[0.0]), key(1.0, &[1.0])],
    );
    assert_eq!(
        BoundProperty::bind(&t).unwrap_err(),
        PropertyTrackError::Time { key: 1, time: 1.0 }
    );
    t.keys[1] = key(2.0, &[1.0, 2.0]);
    assert!(matches!(
        BoundProperty::bind(&t),
        Err(PropertyTrackError::Value { key: 1, .. })
    ));
    t.keys.clear();
    assert_eq!(
        BoundProperty::bind(&t).unwrap_err(),
        PropertyTrackError::NoKeys
    );
    t.field = "x".into();
    assert!(matches!(
        BoundProperty::bind(&t),
        Err(PropertyTrackError::Field(_))
    ));
    let quaternion = track(
        "/rotation",
        TrackKind::Quaternion,
        Interp::Linear,
        vec![key(0.0, &[0.0])],
    );
    assert!(matches!(
        BoundProperty::bind(&quaternion),
        Err(PropertyTrackError::Value { .. })
    ));
}

fn target(component: &str, field: &str, kind: TrackKind) -> PropertyTarget {
    PropertyTarget {
        path: String::new(),
        component: component.into(),
        field: field.into(),
        kind,
    }
}

#[test]
fn writes_go_through_reflection_and_errors_never_panic() {
    let registry = registry();
    let codecs = FieldCodecs::new(&registry);
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(5);
    let id = world.spawn(&mut ids).unwrap();
    world.insert(id, Transform::default()).unwrap();

    let euler = target("Transform", "/rotation", TrackKind::Euler(EulerOrder::Yxz));
    write_sample(
        &mut world,
        &codecs,
        id,
        &euler,
        &TrackValue::Numbers(vec![0.0, 40.0, 0.0]),
    )
    .unwrap();
    let r = world.get::<Transform>(id).unwrap().rotation;
    assert!(
        r.angle_between(Quat::from_rotation_y(40f32.to_radians())) < 1e-3,
        "{r}"
    );

    // One angle keeps the other two: 30° about X with the 40° about Y.
    let x = target(
        "Transform",
        "/rotation",
        TrackKind::EulerAngle(EulerOrder::Yxz, EulerAxis::X),
    );
    write_sample(
        &mut world,
        &codecs,
        id,
        &x,
        &TrackValue::Numbers(vec![30.0]),
    )
    .unwrap();
    let r = world.get::<Transform>(id).unwrap().rotation;
    let want = EulerOrder::Yxz.quat([30.0, 40.0, 0.0]);
    assert!(r.angle_between(want) < 1e-3, "{r} vs {want}");

    let y = target("Transform", "/translation/1", TrackKind::Numbers);
    write_sample(&mut world, &codecs, id, &y, &TrackValue::Numbers(vec![2.5])).unwrap();
    assert_eq!(
        world.get::<Transform>(id).unwrap().translation,
        Vec3::new(0.0, 2.5, 0.0)
    );

    let hidden = target("Hidden", "", TrackKind::Discrete);
    write_sample(&mut world, &codecs, id, &hidden, &TrackValue::Bool(true)).unwrap();
    assert!(world.get::<Hidden>(id).is_some(), "true adds the component");
    write_sample(&mut world, &codecs, id, &hidden, &TrackValue::Bool(false)).unwrap();
    assert!(world.get::<Hidden>(id).is_none(), "false removes it");

    let n = |v: &[f32]| TrackValue::Numbers(v.to_vec());
    let cases = [
        (target("Nope", "/x", TrackKind::Numbers), n(&[1.0])),
        (target("Hidden", "/x", TrackKind::Numbers), n(&[1.0])),
        (target("Transform", "/nope", TrackKind::Numbers), n(&[1.0])),
        (
            target("Transform", "/translation", TrackKind::Numbers),
            n(&[1.0]),
        ),
        (
            target("Transform", "/translation", TrackKind::Numbers),
            TrackValue::Text("up".into()),
        ),
        (
            target("Transform", "/rotation", TrackKind::Quaternion),
            n(&[1.0, 2.0]),
        ),
        (
            target("Transform", "/scale/0", TrackKind::Numbers),
            n(&[f32::NAN]),
        ),
    ];
    let before = *world.get::<Transform>(id).unwrap();
    for (t, value) in &cases {
        let err = write_sample(&mut world, &codecs, id, t, value);
        assert!(err.is_err(), "{t:?} {value:?} should fail");
    }
    assert_eq!(
        world.get::<Transform>(id).unwrap(),
        &before,
        "failed writes change nothing"
    );
    assert!(matches!(
        write_sample(&mut world, &codecs, id, &cases[0].0, &cases[0].1),
        Err(PropertyWriteError::Unregistered { .. })
    ));
    assert!(matches!(
        write_sample(&mut world, &codecs, id, &cases[1].0, &cases[1].1),
        Err(PropertyWriteError::NoComponent { .. })
    ));
    assert!(matches!(
        write_sample(&mut world, &codecs, id, &cases[2].0, &cases[2].1),
        Err(PropertyWriteError::NoField { .. })
    ));
}

fn property_clip() -> Clip {
    let mut clip = Clip::new(4, 4);
    clip.looping = false;
    let mut spin = track(
        "/rotation",
        TrackKind::EulerAngle(EulerOrder::Yxz, EulerAxis::Y),
        Interp::Linear,
        vec![key(0.0, &[0.0]), key(1.0, &[90.0])],
    );
    spin.path = "Arm".into();
    let lamp = PropertyTrack {
        path: "Lamp".into(),
        component: "Hidden".into(),
        field: String::new(),
        kind: TrackKind::Discrete,
        interp: Interp::Constant,
        wrap: false,
        keys: vec![
            PropertyKey {
                time: 0.0,
                value: TrackValue::Bool(false),
                tangents: Vec::new(),
            },
            PropertyKey {
                time: 0.5,
                value: TrackValue::Bool(true),
                tangents: Vec::new(),
            },
        ],
    };
    clip.properties = vec![spin, lamp];
    clip
}

#[test]
fn clip_ron_round_trips_and_old_clips_are_unchanged() {
    let clip = property_clip();
    let text = write_clip(&clip).unwrap();
    assert!(text.contains("properties"));
    let back = read_clip(&text).unwrap();
    assert_eq!(back, clip);
    assert_eq!(write_clip(&back).unwrap(), text, "canonical");

    let old = Clip::new(4, 4);
    let text = write_clip(&old).unwrap();
    assert!(
        !text.contains("properties"),
        "an empty section is left out:\n{text}"
    );
    assert_eq!(read_clip(&text).unwrap(), old);
}

struct Scene {
    world: World,
    sim: SimLoop,
    root: EntityId,
    arm: EntityId,
    lamp: EntityId,
}

/// A root playing the clip, with children `Arm` and `Lamp` (no skeleton anywhere).
fn scene() -> (Project, Scene) {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    std::fs::write(
        project.dir.path().join("swing.clip.ron"),
        write_clip(&property_clip()).unwrap(),
    )
    .unwrap();
    let report = project.db.import(Path::new("swing.clip.ron")).unwrap();
    let clip = Project::sub(&report, "clip/swing");

    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let mut spawn = |world: &mut World, name: &str, parent: Option<EntityId>| {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, Name(name.into())).unwrap();
        world.insert(id, Transform::default()).unwrap();
        if let Some(p) = parent {
            world.insert(id, Parent(p)).unwrap();
        }
        id
    };
    let root = spawn(&mut world, "Root", None);
    let arm = spawn(&mut world, "Arm", Some(root));
    let lamp = spawn(&mut world, "Lamp", Some(root));
    world.insert(root, AnimPlayer::new(clip)).unwrap();

    let registry = registry();
    let (library, report) = AnimLibrary::load(&mut project.db, &registry, &mut world).unwrap();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    insert_rest_poses(&library, &mut world);
    let library = Arc::new(library);
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, library.clone());
    add_property_writer(&mut schedule, &registry, library);
    let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let scene = Scene {
        world,
        sim,
        root,
        arm,
        lamp,
    };
    (project, scene)
}

fn jobs(threads: usize) -> JobSystem {
    JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap()
}

#[test]
fn a_player_without_a_skeleton_animates_its_entity_tree() {
    let (_project, mut s) = scene();
    let jobs = jobs(2);
    s.sim.step(&mut s.world, &jobs, 15);
    let r = s.world.get::<Transform>(s.arm).unwrap().rotation;
    let want = Quat::from_rotation_y(22.5f32.to_radians());
    assert!(
        r.angle_between(want) < 1e-3,
        "a quarter second: 22.5° about Y, got {r}"
    );
    assert!(s.world.get::<Hidden>(s.lamp).is_none());
    assert_eq!(
        s.world.get::<Transform>(s.root).unwrap(),
        &Transform::default()
    );

    s.sim.step(&mut s.world, &jobs, 30);
    assert!(
        s.world.get::<Hidden>(s.lamp).is_some(),
        "the visibility key at 0.5 s"
    );
    let r = s.world.get::<Transform>(s.arm).unwrap().rotation;
    let want = Quat::from_rotation_y(67.5f32.to_radians());
    assert!(r.angle_between(want) < 1e-3, "{r}");
}

fn hashes(threads: usize) -> Vec<WorldHash> {
    let (_project, mut s) = scene();
    let jobs = jobs(threads);
    [1u32, 20, 50]
        .iter()
        .map(|&n| {
            s.sim.step(&mut s.world, &jobs, n);
            s.world.state_hash().unwrap()
        })
        .collect()
}

#[test]
fn property_playback_is_deterministic() {
    let one = hashes(1);
    assert_eq!(one, hashes(1), "two runs");
    assert_eq!(one, hashes(4), "thread counts");
}

/// 1,000 property tracks (cubic translations, slerped rotations, wrapped angles, held bools)
/// sampled at one time: the per-frame sampling budget is 2 ms in an optimized build; debug
/// builds get 20×.
#[test]
fn a_thousand_property_tracks_sample_within_budget() {
    let tracks: Vec<BoundProperty> = (0..1_000)
        .map(|i| {
            let times = (0..31).map(|k| k as f32 / 30.0);
            let t = match i % 4 {
                0 => track(
                    "/translation",
                    TrackKind::Numbers,
                    Interp::Cubic,
                    times.map(|t| key(t, &[t, t * 2.0, 1.0])).collect(),
                ),
                1 => track(
                    "/rotation",
                    TrackKind::Quaternion,
                    Interp::Linear,
                    times
                        .map(|t| key(t, &Quat::from_rotation_y(t * 3.0).to_array()))
                        .collect(),
                ),
                2 => PropertyTrack {
                    wrap: true,
                    ..track(
                        "/rotation",
                        TrackKind::EulerAngle(EulerOrder::Yxz, EulerAxis::Y),
                        Interp::Linear,
                        times.map(|t| key(t, &[t * 400.0])).collect(),
                    )
                },
                _ => PropertyTrack {
                    component: "Hidden".into(),
                    field: String::new(),
                    kind: TrackKind::Discrete,
                    ..track(
                        "",
                        TrackKind::Discrete,
                        Interp::Constant,
                        times
                            .map(|t| PropertyKey {
                                time: t,
                                value: TrackValue::Bool(t > 0.5),
                                tangents: Vec::new(),
                            })
                            .collect(),
                    )
                },
            };
            BoundProperty::bind(&t).unwrap()
        })
        .collect();
    let frames = 60;
    let start = Instant::now();
    let mut sink = 0usize;
    for f in 0..frames {
        let time = f as f32 / 60.0;
        for t in &tracks {
            sink += match t.sample(time) {
                TrackValue::Numbers(v) => v.len(),
                _ => 1,
            };
        }
    }
    let per_frame = start.elapsed() / frames;
    std::hint::black_box(sink);
    let budget_us = if cfg!(debug_assertions) {
        40_000
    } else {
        2_000
    };
    assert!(
        per_frame.as_micros() < budget_us,
        "1,000 tracks took {per_frame:?} per frame (budget {budget_us} µs)"
    );
}
