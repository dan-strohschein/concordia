//! Baking (12.11) on the gate's mannequin (`examples/m12-rig`): its wave bakes at import into a
//! skeleton clip equal to live evaluation, cached and re-baked when its rig changes; skeleton
//! clips bake back to control curves; and key reduction stays within its tolerance.

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_anim::{
    BoundClip, Clip, ClipCurves, ClipImporter, Key, Pose, Skeleton, load_skeleton,
    matrix_transform, read_clip,
};
use concordia_assets::{AssetDb, AssetKind, AssetRef, ChannelPath, ClipData, ImportReport};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::Quat;
use concordia_import_gltf::GltfImporter;
use concordia_reflect::TypeRegistry;
use concordia_rig::bake::{BakeError, bake_bones, bake_controls, frame_time, reduce_keys};
use concordia_rig::engine::{BoundRig, RigClip, RigClipBaker, RigInstance, RigModule};
use concordia_rig::unit::BuiltinUnits;
use concordia_rig::{read_rig_with, rig_skeleton};
use concordia_scene::builtin::Transform;
use proptest::prelude::*;
use support::mannequin::{skeleton, walk};

/// The example project's files a bake reads (with their sidecars).
const FILES: [&str; 3] = [
    "assets/characters/mannequin.glb",
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/clips/wave.clip.ron",
];
const RIG: &str = FILES[1];
const WAVE: &str = FILES[2];
/// The wave's baked artifact, as its committed sidecars name it.
const WAVE_CLIP: &str = "asset:01a238a6-4c21-7c42-9f1b-2e4d6a8c0f31#clip/wave";
/// The rig's reference.
const RIG_REF: &str = "asset:01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10";
/// The mannequin's skin.
const SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";
/// 12.5's per-bone tolerances (metres, radians).
const POSITION: f32 = 1e-4;
const ROTATION: f32 = 1e-4;

/// A copy of the example's mannequin, rig and wave with an asset database importing them as a
/// project with `[rig]` does: the rig module's importer and clip baker.
struct Project {
    dir: tempfile::TempDir,
    db: AssetDb,
}

impl Project {
    fn new() -> Self {
        Self::with(RigModule::new())
    }

    fn with(module: RigModule) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig");
        for file in FILES {
            for name in [file.to_owned(), format!("{file}.import.ron")] {
                let to = dir.path().join(&name);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(from.join(&name), to).unwrap();
            }
        }
        let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(9))).unwrap();
        db.register(Arc::new(GltfImporter));
        db.register(module.importer());
        db.register(Arc::new(ClipImporter::with_baker(module.clip_baker())));
        db.scan().unwrap();
        Self { dir, db }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn import(&mut self, file: &str) -> ImportReport {
        self.db
            .import(Path::new(file))
            .unwrap_or_else(|e| panic!("{file}: {e}"))
    }

    /// The wave's baked skeleton clip (importing it if needed).
    fn baked(&mut self) -> ClipData {
        self.db
            .load(&reference(WAVE_CLIP), AssetKind::Clip)
            .unwrap_or_else(|e| panic!("the baked wave: {e}"))
    }

    /// The baked artifact's bytes.
    fn baked_bytes(&mut self) -> Vec<u8> {
        self.db.load_artifact(&reference(WAVE_CLIP)).unwrap().1
    }

    /// The mannequin's skeleton as the engine loads it.
    fn skeleton(&mut self) -> Skeleton {
        let mut registry = TypeRegistry::new();
        concordia_scene::builtin::register(&mut registry).unwrap();
        concordia_assets::register_types(&mut registry).unwrap();
        load_skeleton(&mut self.db, &registry, &reference(SKIN)).unwrap()
    }

    /// The rig file as it now stands, bound to the mannequin.
    fn bound(&mut self) -> BoundRig {
        let text = std::fs::read_to_string(self.path(RIG)).unwrap();
        let rig = read_rig_with(&text, None, &BuiltinUnits).unwrap();
        BoundRig::compile(&rig, Arc::new(self.skeleton()), &BuiltinUnits).unwrap()
    }

    /// The wave's text clip.
    fn wave(&self) -> Clip {
        read_clip(&std::fs::read_to_string(self.path(WAVE)).unwrap()).unwrap()
    }
}

fn reference(text: &str) -> AssetRef {
    text.parse().unwrap()
}

/// The pose a live rig gives `seconds` into `clip`: what `rig.clip` then `rig.solve` compute for
/// a character at the origin with no animation (rest input, the clip's controls at full weight).
fn live(bound: &BoundRig, clip: &RigClip, seconds: f32) -> Pose {
    let mut instance = RigInstance::new(reference(RIG_REF));
    instance.controls = clip
        .controls_at(seconds, bound.animatable_controls(), 1.0)
        .into_iter()
        .collect();
    let rest = bound.skeleton().rest_pose();
    bound
        .solve(&rest, &Transform::default(), &instance, None)
        .unwrap()
}

/// A part of a transform as floats.
fn part(t: &Transform, path: ChannelPath) -> Vec<f32> {
    match path {
        ChannelPath::Translation => t.translation.to_array().to_vec(),
        ChannelPath::Rotation => t.rotation.to_array().to_vec(),
        ChannelPath::Scale => t.scale.to_array().to_vec(),
        ChannelPath::Weights => Vec::new(),
    }
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// The angle between two rotations, accurate near 0.
fn turn(a: Quat, b: Quat) -> f32 {
    let d = a.inverse() * b;
    2.0 * d.xyz().length().atan2(d.w.abs())
}

/// The baked clip sampled at `seconds` the way `AnimPlayer` plays it.
fn played(clip: &BoundClip, skeleton: &Skeleton, seconds: f32) -> Pose {
    let mut pose = skeleton.rest_pose();
    clip.sample(seconds, &mut pose).unwrap();
    pose
}

#[test]
fn baked_clip_equals_live_evaluation_at_every_frame() {
    let mut project = Project::new();
    let baked = project.baked();
    let (bound, wave) = (project.bound(), project.wave());
    let skeleton = bound.skeleton().clone();
    let clip = RigClip::new(&wave).unwrap();
    let player = BoundClip::bind(&baked, &skeleton).unwrap();
    assert_eq!(baked.duration, wave.duration());
    let names: Vec<&str> = skeleton.joints().iter().map(|j| j.name.as_str()).collect();
    let mut moving = 0;
    for f in 0..=wave.frames {
        let seconds = frame_time(f, wave.rate);
        let want = live(&bound, &clip, seconds);
        let rest = skeleton.rest_pose();
        for (j, name) in names.iter().enumerate() {
            for path in [
                ChannelPath::Translation,
                ChannelPath::Rotation,
                ChannelPath::Scale,
            ] {
                let width = part(&rest.bones[j], path).len();
                let live_part = part(&want.bones[j], path);
                let channel = baked
                    .channels
                    .iter()
                    .find(|c| c.target_name == *name && c.path == path);
                let stored = match channel {
                    Some(c) => {
                        assert_eq!(c.times[f as usize], seconds, "{name} key {f}'s time");
                        moving += 1;
                        c.values[f as usize * width..(f as usize + 1) * width].to_vec()
                    }
                    None => part(&rest.bones[j], path),
                };
                assert_eq!(
                    bits(&stored),
                    bits(&live_part),
                    "frame {f}: {name} {path:?}: baked {stored:?}, live {live_part:?}"
                );
            }
        }
        // Played back at the frame's time: translations and scales bit for bit; rotations as
        // `BoundClip` normalizes them.
        let got = played(&player, &skeleton, seconds);
        for (j, name) in names.iter().enumerate() {
            let (a, b) = (&got.bones[j], &want.bones[j]);
            assert_eq!(
                bits(&a.translation.to_array()),
                bits(&b.translation.to_array()),
                "frame {f}: {name}"
            );
            assert_eq!(
                bits(&a.scale.to_array()),
                bits(&b.scale.to_array()),
                "frame {f}: {name}"
            );
            assert!(
                turn(a.rotation, b.rotation) <= 1e-6,
                "frame {f}: {name} plays turned"
            );
        }
    }
    assert!(moving > 0, "the wave moves some bone");
}

/// The local pose at `seconds` as a list of (translation, rotation) per bone.
fn locals(pose: &Pose) -> Vec<(concordia_core::math::Vec3, Quat)> {
    pose.bones
        .iter()
        .map(|b| (b.translation, b.rotation))
        .collect()
}

#[test]
fn baked_clip_between_frames_is_within_interpolation_tolerance() {
    let mut project = Project::new();
    let baked = project.baked();
    let (bound, wave) = (project.bound(), project.wave());
    let skeleton = bound.skeleton().clone();
    let clip = RigClip::new(&wave).unwrap();
    let player = BoundClip::bind(&baked, &skeleton).unwrap();
    let at = |frame: f32| locals(&live(&bound, &clip, frame / wave.rate as f32));
    let frames: Vec<_> = (0..=wave.frames).map(|f| at(f as f32)).collect();
    let mut interpolated = 0;
    for f in 0..wave.frames as usize {
        let mid = (f as f32 + 0.5) / wave.rate as f32;
        let want = locals(&live(&bound, &clip, mid));
        let got = locals(&played(&player, &skeleton, mid));
        // Linear interpolation's midpoint error is an eighth of the second difference; allow half
        // of the larger one beside this segment, plus rounding.
        let around = [f.checked_sub(1), Some(f), Some(f + 1), Some(f + 2)];
        for j in 0..want.len() {
            let mut bound_t: f32 = 0.0;
            let mut bound_r: f32 = 0.0;
            for w in around.windows(3) {
                let (Some(a), Some(b), Some(c)) = (w[0], w[1], w[2]) else {
                    continue;
                };
                if c > wave.frames as usize {
                    continue;
                }
                let (ta, tb, tc) = (frames[a][j].0, frames[b][j].0, frames[c][j].0);
                bound_t = bound_t.max((ta - 2.0 * tb + tc).length());
                let (qa, qb, mut qc) = (frames[a][j].1, frames[b][j].1, frames[c][j].1);
                let qa = if qa.dot(qb) < 0.0 { -qa } else { qa };
                if qc.dot(qb) < 0.0 {
                    qc = -qc;
                }
                bound_r = bound_r.max(2.0 * (qa - qb * 2.0 + qc).length());
            }
            let moved = got[j].0.distance(want[j].0);
            let turned = turn(got[j].1, want[j].1);
            assert!(
                moved <= 0.5 * bound_t + 1e-6 && turned <= 0.5 * bound_r + 1e-5,
                "bone {} at frame {f}.5: {moved} m (bound {}) and {turned} rad (bound {})",
                skeleton.joints()[j].name,
                0.5 * bound_t,
                0.5 * bound_r
            );
            if turned > 0.0 || moved > 0.0 {
                interpolated += 1;
            }
        }
    }
    assert!(
        interpolated > 0,
        "some mid-frame sample differs from live (the check means something)"
    );
}

#[test]
fn bake_is_cached_and_deterministic() {
    let mut project = Project::new();
    let first = project.import(WAVE);
    let bytes = project.baked_bytes();
    let again = project.import(WAVE);
    assert!(again.cached, "the second import is a cache hit");
    assert_eq!(first.key, again.key, "same artifact key");
    assert_eq!(project.baked_bytes(), bytes);
    let mut fresh = Project::new();
    let other = fresh.import(WAVE);
    assert!(!other.cached, "a fresh project bakes");
    assert_eq!(other.key, first.key, "same key from the same files");
    assert_eq!(fresh.baked_bytes(), bytes, "byte-identical bake");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig");
    for file in [RIG, WAVE] {
        let sidecar = format!("{file}.import.ron");
        assert_eq!(
            std::fs::read_to_string(project.path(&sidecar)).unwrap(),
            std::fs::read_to_string(example.join(&sidecar)).unwrap(),
            "importing leaves the committed {sidecar} as it is"
        );
    }
}

#[test]
fn changing_the_rig_rebakes_its_clips() {
    let mut project = Project::new();
    let before = project.import(WAVE);
    let old = project.baked();
    let text = std::fs::read_to_string(project.path(RIG)).unwrap();
    // Halve the right upper arm's FK, so the wave's arm rises half as far.
    let changed = text.replacen(
        "value: Control(\"upper_arm_r_fk\"),\n            weight: Lit(F32(1.0)),",
        "value: Control(\"upper_arm_r_fk\"),\n            weight: Lit(F32(0.5)),",
        1,
    );
    assert_ne!(changed, text, "the rig edit applies");
    std::fs::write(project.path(RIG), changed).unwrap();
    let reloaded = project.db.on_files_changed(&[project.path(RIG)]);
    assert!(
        reloaded.contains(&before.id),
        "the wave re-imports: {reloaded:?}"
    );
    let new = project.baked();
    assert_ne!(new, old, "the bake follows the rig");
    let (bound, wave) = (project.bound(), project.wave());
    let clip = RigClip::new(&wave).unwrap();
    let player = BoundClip::bind(&new, bound.skeleton()).unwrap();
    for f in [0, 12, 30] {
        let seconds = frame_time(f, wave.rate);
        let want = live(&bound, &clip, seconds);
        let got = played(&player, bound.skeleton(), seconds);
        for (a, b) in got.bones.iter().zip(&want.bones) {
            assert_eq!(a.translation, b.translation);
            assert!(turn(a.rotation, b.rotation) <= 1e-6);
        }
    }
    assert_ne!(project.import(WAVE).key, before.key, "a new key");
}

#[test]
fn bake_key_includes_the_custom_units() {
    let plain = Project::new().import_key();
    let module = RigModule::new()
        .with_units([support::crane::couple(1)])
        .unwrap();
    let custom = Project::with(module).import_key();
    assert_ne!(
        plain, custom,
        "a custom unit's fingerprint reaches the clip's import key"
    );
    let bumped = RigModule::new()
        .with_units([support::crane::couple(2)])
        .unwrap();
    assert_ne!(
        Project::with(bumped).import_key(),
        custom,
        "the same unit at a new version changes the key"
    );
}

impl Project {
    fn import_key(mut self) -> concordia_core::ddc::DdcKey {
        self.import(WAVE).key
    }
}

#[test]
fn the_rig_stores_its_bound_skeleton_for_bakers() {
    let mut project = Project::new();
    project.import(RIG);
    let stored: Skeleton = project
        .db
        .load(
            &rig_skeleton(&reference(RIG_REF)).unwrap(),
            AssetKind::Skeleton,
        )
        .unwrap();
    assert_eq!(
        stored,
        project.skeleton(),
        "what the engine loads for the skin"
    );
    assert_eq!(
        stored.mesh(),
        project.skeleton().mesh(),
        "with its bind mesh"
    );
}

#[test]
fn a_rig_clip_whose_skeleton_isnt_imported_is_a_diagnostic() {
    let mut project = Project::new();
    std::fs::remove_file(project.path("assets/characters/mannequin.glb.import.ron")).unwrap();
    std::fs::remove_file(project.path("assets/characters/mannequin.glb")).unwrap();
    project.db.scan().unwrap();
    let err = project.db.import(Path::new(WAVE)).unwrap_err().to_string();
    assert!(
        err.contains("skeleton") && err.contains("isn't imported"),
        "{err}"
    );
}

/// Every bone of `got` within 12.5's tolerances of `want`, compared in component space.
fn assert_same_pose(skeleton: &Skeleton, want: &Pose, got: &Pose, context: &str) {
    let a = skeleton.model_space(want).unwrap();
    let b = skeleton.model_space(got).unwrap();
    for (j, (a, b)) in a.into_iter().zip(b).enumerate() {
        let (a, b) = (matrix_transform(a), matrix_transform(b));
        let moved = a.translation.distance(b.translation);
        let turned = turn(a.rotation, b.rotation);
        assert!(
            moved <= POSITION && turned <= ROTATION,
            "{context}: bone {} is {moved} m and {turned} rad off",
            skeleton.joints()[j].name
        );
    }
}

#[test]
fn bake_to_controls_then_forward_reproduces_the_source_clip() {
    let mut project = Project::new();
    let bound = project.bound();
    let (rate, frames) = (30, 48);
    let source = walk();
    let poses: Vec<Pose> = (0..=frames)
        .map(|f| played(&source, &skeleton(), frame_time(f, rate)))
        .collect();
    let curves = bake_controls(&bound, &poses, 1e-4).unwrap();
    assert!(!curves.is_empty(), "the walk keys controls");
    let samples = curves.values().map(Vec::len).sum::<usize>();
    assert!(
        samples < curves.len() * (frames as usize + 1),
        "reduction drops keys: {samples} keys over {} channels",
        curves.len()
    );
    let clip = Clip {
        version: concordia_anim::CLIP_VERSION,
        rate,
        frames,
        looping: true,
        rig: Some(reference(RIG_REF)),
        curves,
        bones: Default::default(),
        events: Default::default(),
    };
    let text = concordia_anim::write_clip(&clip).unwrap();
    let clip = RigClip::new(&read_clip(&text).unwrap()).unwrap();
    for f in 0..frames {
        let got = live(&bound, &clip, frame_time(f, rate));
        assert_same_pose(
            bound.skeleton(),
            &poses[f as usize],
            &got,
            &format!("walk frame {f}"),
        );
    }
}

#[test]
fn bake_to_controls_refuses_bad_tolerances() {
    let mut project = Project::new();
    let bound = project.bound();
    let rest = vec![bound.skeleton().rest_pose()];
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            bake_controls(&bound, &rest, bad),
            Err(BakeError::Tolerance(_))
        ));
    }
    assert!(
        bake_controls(&bound, &rest, 1e-4).unwrap().is_empty(),
        "the rest pose keys nothing: every control stays at its initial value"
    );
}

/// `keys` sampled at every frame through the clip curves playback uses.
fn sampled(keys: &[Key], frames: usize) -> Vec<f32> {
    let clip = Clip {
        version: concordia_anim::CLIP_VERSION,
        rate: 30,
        frames: frames.max(1) as u32,
        looping: false,
        rig: Some(reference(RIG_REF)),
        curves: [("c.value".to_owned(), keys.to_vec())].into(),
        bones: Default::default(),
        events: Default::default(),
    };
    let curves = ClipCurves::new(&clip).unwrap();
    (0..frames)
        .map(|f| curves.sample_frame("c.value", f as f32).unwrap())
        .collect()
}

proptest! {
    #[test]
    fn key_reduction_stays_within_tolerance(
        samples in prop::collection::vec(-100.0f32..100.0, 1..120),
        smooth in any::<bool>(),
        tolerance in 1e-4f32..1.0,
    ) {
        let samples: Vec<f32> = match smooth {
            // A smooth signal from the same numbers: the case reduction is for.
            true => (0..samples.len()).map(|i| samples[0] * (i as f32 * 0.2).sin() + samples[i] * 0.01).collect(),
            false => samples,
        };
        let keys = reduce_keys(&samples, tolerance).unwrap();
        prop_assert!(!keys.is_empty());
        prop_assert!(keys.windows(2).all(|w| w[0].frame < w[1].frame));
        for k in &keys {
            prop_assert_eq!(k.value, samples[k.frame as usize], "keys are samples");
        }
        let got = sampled(&keys, samples.len());
        for (f, (g, s)) in got.iter().zip(&samples).enumerate() {
            prop_assert!((g - s).abs() <= tolerance, "frame {}: {} vs {} (tolerance {})", f, g, s, tolerance);
        }
    }
}

#[test]
fn key_reduction_drops_the_keys_a_cubic_reproduces() {
    let samples: Vec<f32> = (0..=48)
        .map(|f| 30.0 * (f as f32 / 48.0 * std::f32::consts::TAU).sin())
        .collect();
    let keys = reduce_keys(&samples, 0.05).unwrap();
    assert!(keys.len() < 20, "{} keys for a sine", keys.len());
    let line: Vec<f32> = (0..10).map(|f| 2.0 + 0.0 * f as f32).collect();
    assert_eq!(
        reduce_keys(&line, 1e-4).unwrap().len(),
        1,
        "a constant is one key"
    );
    assert!(matches!(reduce_keys(&[], 1e-4), Err(BakeError::Samples(_))));
    assert!(matches!(
        reduce_keys(&[f32::NAN], 1e-4),
        Err(BakeError::Samples(_))
    ));
    assert!(matches!(
        reduce_keys(&[1.0], 0.0),
        Err(BakeError::Tolerance(_))
    ));
}

// Mutation follow-up (the lead's 12.11 run).

#[test]
fn bake_bones_keeps_events_and_tracks_only_moving_bones() {
    let mut project = Project::new();
    let bound = project.bound();
    let mut wave = project.wave();
    wave.events = [("hello".to_owned(), vec![6, 30])].into();
    let baked = bake_bones(&bound, &wave).unwrap();
    assert_eq!(baked.events, wave.events, "events survive the bake");
    assert!(
        !baked.bones.contains_key("thigh_l"),
        "a still bone gets no track"
    );
    assert!(baked.bones.contains_key("upper_arm_r"));
    for (bone, track) in &baked.bones {
        assert_ne!(
            *track,
            concordia_anim::BoneTrack::default(),
            "{bone}'s track is empty"
        );
    }
}

/// The walk's poses at 30 fps, frames 0..=48.
fn walk_poses() -> Vec<Pose> {
    let source = walk();
    (0..=48)
        .map(|f| played(&source, &skeleton(), frame_time(f, 30)))
        .collect()
}

/// `curves` played through `bound` at `frame`, as `rig.clip` then `rig.solve` would.
fn played_curves(
    bound: &BoundRig,
    curves: &std::collections::BTreeMap<String, Vec<Key>>,
    frame: u32,
) -> Pose {
    let clip = Clip {
        version: concordia_anim::CLIP_VERSION,
        rate: 30,
        frames: 48,
        looping: false,
        rig: Some(reference(RIG_REF)),
        curves: curves.clone(),
        bones: Default::default(),
        events: Default::default(),
    };
    live(bound, &RigClip::new(&clip).unwrap(), frame_time(frame, 30))
}

#[test]
fn control_bakes_keep_the_pose_whatever_the_value_tolerance() {
    let mut project = Project::new();
    let bound = project.bound();
    let poses = walk_poses();
    // A loose value tolerance (5 cm, 0.05°) alone would let the feet and pelvis drift.
    let curves = bake_controls(&bound, &poses, 0.05).unwrap();
    for f in 0..=48 {
        let got = played_curves(&bound, &curves, f);
        assert_same_pose(
            bound.skeleton(),
            &poses[f as usize],
            &got,
            &format!("walk frame {f}"),
        );
    }
}

/// A root and one bone `b` resting at `degrees` about z, rigged with an FK control `turn` (root
/// space) that setup and backward read from `b` and forward writes.
fn spinner(degrees: f32) -> BoundRig {
    let joint = |name: &str, parent: Option<usize>, rest: Transform| concordia_anim::Joint {
        name: name.into(),
        parent,
        offset: concordia_core::math::Mat4::IDENTITY,
        rest,
        inverse_bind: concordia_core::math::Mat4::IDENTITY,
    };
    let rest = Transform {
        rotation: Quat::from_rotation_z(degrees.to_radians()),
        ..Transform::default()
    };
    let skeleton = Skeleton::new(vec![
        joint("root", None, Transform::default()),
        joint("b", Some(0), rest),
    ])
    .unwrap();
    let rig = concordia_rig::read_rig(&format!(
        "Rig(version: 1, skeleton: \"{SKIN}\", \
         controls: {{\"turn\": (value: Transform, space: Bone(\"root\"))}}, \
         units: {{\"read\": SetControlFromBone(control: \"turn\", bone: \"b\"), \
                 \"write\": SetBone(bone: \"b\", space: Component, value: Control(\"turn\"), weight: Lit(F32(1.0)), propagate: true)}}, \
         setup: [\"read\"], forward: [\"write\"], backward: [\"read\"])"
    ))
    .unwrap();
    BoundRig::compile(&rig, Arc::new(skeleton), &BuiltinUnits).unwrap()
}

/// The spinner's pose with `b` at `degrees` about z.
fn spun(bound: &BoundRig, degrees: f32) -> Pose {
    let mut pose = bound.skeleton().rest_pose();
    pose.bones[1].rotation = Quat::from_rotation_z(degrees.to_radians());
    pose
}

#[test]
fn rotation_channels_unwrap_across_the_half_turn() {
    let bound = spinner(170.0);
    let poses: Vec<Pose> = (0..=20).map(|f| spun(&bound, 170.0 + f as f32)).collect();
    let curves = bake_controls(&bound, &poses, 1e-3).unwrap();
    let keys = &curves["turn.rotation.z"];
    assert!(
        keys.windows(2).all(|k| k[1].value > k[0].value),
        "keys climb through 180°: {keys:?}"
    );
    assert!(
        (keys.last().unwrap().value - 190.0).abs() < 1e-2,
        "ends at 190°, not -170°: {keys:?}"
    );
    assert!(keys.len() <= 4, "a steady turn needs few keys: {keys:?}");
}

#[test]
fn a_channel_a_whole_turn_from_its_initial_value_is_left_out() {
    // At rest just under +180°; posed just past it, which decomposes to just over -180°.
    let bound = spinner(179.9999);
    let poses: Vec<Pose> = (0..=4).map(|_| spun(&bound, 180.0001)).collect();
    let curves = bake_controls(&bound, &poses, 1e-3).unwrap();
    assert!(
        curves.is_empty(),
        "the rotation equals the initial one: {curves:?}"
    );
}

#[test]
fn key_reduction_slopes_follow_the_samples_at_the_ends() {
    let ramp: Vec<f32> = (0..=10).map(|f| 2.0 * f as f32).collect();
    let keys = reduce_keys(&ramp, 1e-3).unwrap();
    assert_eq!(keys.len(), 2, "a line is its two ends: {keys:?}");
    assert_eq!(
        keys[0].tangent,
        concordia_anim::curve::Tangent::User(2.0, 2.0)
    );
    assert_eq!(
        keys[1].tangent,
        concordia_anim::curve::Tangent::User(2.0, 2.0)
    );
}

#[test]
fn key_reduction_handles_samples_whose_slopes_overflow() {
    let wild = [f32::MAX, -f32::MAX, f32::MAX];
    let keys = reduce_keys(&wild, 1.0).unwrap();
    assert_eq!(keys.len(), 3, "every frame keyed");
    assert!(
        keys.iter()
            .all(|k| k.tangent == concordia_anim::curve::Tangent::Flat)
    );
}

#[test]
fn the_baker_refuses_an_artifact_of_the_wrong_kind() {
    use concordia_anim::ClipBaker;
    let mut project = Project::new();
    let wave = project.wave();
    let rig_bytes = project.db.load_artifact(&reference(RIG_REF)).unwrap().1;
    let deps = [(
        reference(RIG_REF),
        concordia_assets::Artifact {
            kind: AssetKind::Clip,
            bytes: rig_bytes,
        },
    )]
    .into();
    let baker = RigClipBaker::new(Arc::new(Default::default()));
    let err = baker.bake("wave", &wave, &deps).unwrap_err();
    assert!(
        err.iter()
            .any(|d| d.message.contains("is a Clip, not a Rig")),
        "{err:?}"
    );
}

#[test]
fn a_rig_without_a_recorded_skeleton_id_gets_one() {
    let mut project = Project::new();
    let sidecar = project.path(&format!("{RIG}.import.ron"));
    let text = std::fs::read_to_string(&sidecar).unwrap();
    let start = text.find("sub_assets: {").unwrap();
    let bare = format!("{}sub_assets: {{}},\n)\n", &text[..start]);
    std::fs::write(&sidecar, bare).unwrap();
    project.db.scan().unwrap();
    project.import(RIG);
    assert_eq!(
        std::fs::read_to_string(&sidecar).unwrap(),
        text,
        "the import records the skeleton's id in the sidecar"
    );
}

#[test]
fn a_control_within_the_value_tolerance_still_keys_when_the_pose_misses() {
    let bound = spinner(30.0);
    // `b` 2 cm along x (and turned no further): inside a 5 cm value tolerance, beyond 12.5's 0.1 mm.
    let poses: Vec<Pose> = (0..=4)
        .map(|_| {
            let mut pose = spun(&bound, 30.0);
            pose.bones[1].translation.x = 0.02;
            pose
        })
        .collect();
    let curves = bake_controls(&bound, &poses, 0.05).unwrap();
    assert!(curves.contains_key("turn.translation.x"), "{curves:?}");
    let clip = Clip {
        version: concordia_anim::CLIP_VERSION,
        rate: 30,
        frames: 4,
        looping: false,
        rig: Some(reference(RIG_REF)),
        curves,
        bones: Default::default(),
        events: Default::default(),
    };
    let clip = RigClip::new(&clip).unwrap();
    for f in 0..=4 {
        let got = live(&bound, &clip, frame_time(f, 30));
        let moved = got.bones[1]
            .translation
            .distance(poses[f as usize].bones[1].translation);
        assert!(moved <= POSITION, "frame {f}: b is {moved} m off");
    }
}
