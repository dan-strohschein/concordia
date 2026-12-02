//! `.clip.ron` import (M12 12.10a, R7): bone-track clips become `ClipData` that `AnimPlayer`
//! plays unchanged; clips naming a rig go through an injected `ClipBaker`.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::Project;
use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{
    AnimLibrary, AnimPlayer, BoneTrack, CLIP_VERSION, Clip, ClipBaker, ClipDiagnostic,
    ClipImporter, Key, Pose, add_processors, insert_rest_poses, write_clip,
};
use concordia_assets::{
    Artifact, AssetKind, AssetRef, Channel, ChannelPath, ClipData, Interpolation, Skinned,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_terra::{Schedule, SimLoop, World};

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    concordia_anim::register_types(&mut registry).unwrap();
    registry
}

fn bone_clip(bone: &str) -> Clip {
    let mut bones = BTreeMap::new();
    // Four frames at 4 fps (1 s): x walks 0, 1, 2, 3, 4 along the samples.
    bones.insert(
        bone.to_owned(),
        BoneTrack {
            translation: (0..=4).map(|f| [f as f32, 0.5, 0.0]).collect(),
            rotation: Vec::new(),
            scale: Vec::new(),
        },
    );
    let mut events = BTreeMap::new();
    events.insert("step".to_owned(), vec![2]);
    Clip {
        version: CLIP_VERSION,
        rate: 4,
        frames: 4,
        looping: true,
        rig: None,
        curves: BTreeMap::new(),
        bones,
        events,
    }
}

/// Writes `clip` as `name` in the project and returns its project-relative path.
fn write(project: &Project, name: &str, clip: &Clip) -> PathBuf {
    std::fs::write(project.dir.path().join(name), write_clip(clip).unwrap()).unwrap();
    PathBuf::from(name)
}

#[test]
fn bone_track_clip_imports_and_plays_through_anim_player() {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    let character = project.fbx("skinned.fbx");
    let skin = Project::sub(&character, "skin/0");
    let bone = project.skin(&character).joint_names[1].clone();

    let path = write(&project, "walk.clip.ron", &bone_clip(&bone));
    assert_eq!(project.db.importer_name(&path), Some("clip"));
    let report = project.db.import(&path).unwrap();
    let clip_ref = Project::sub(&report, "clip/walk");
    let data: ClipData = project.db.load(&clip_ref, AssetKind::Clip).unwrap();
    assert_eq!(data.name, "walk");
    assert_eq!(data.duration, 1.0);
    assert_eq!(data.frame_rate, Some(4.0));
    assert_eq!(data.channels.len(), 1);
    let channel = &data.channels[0];
    assert_eq!(
        (
            channel.target_name.as_str(),
            channel.path,
            channel.interpolation
        ),
        (
            bone.as_str(),
            ChannelPath::Translation,
            Interpolation::Linear
        )
    );
    assert_eq!(channel.times, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!(data.events.len(), 1);
    assert_eq!(
        (data.events[0].name.as_str(), data.events[0].time),
        ("step", 0.5)
    );

    // The same player and processors as any imported clip.
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let id: EntityId = world.spawn(&mut ids).unwrap();
    world.insert(id, Skinned { skin: skin.clone() }).unwrap();
    world.insert(id, AnimPlayer::new(clip_ref.clone())).unwrap();
    let (library, problems) = AnimLibrary::load(&mut project.db, &registry(), &mut world).unwrap();
    assert!(problems.problems.is_empty(), "{:?}", problems.problems);
    insert_rest_poses(&library, &mut world);
    let library = Arc::new(library);
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, library.clone());
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap();
    // 15 ticks at 60 Hz: 0.25 s, frame 1.
    sim.step(&mut world, &jobs, 15);
    let joint = library.skeleton(&skin).unwrap().index_of(&bone).unwrap();
    let pose = world.get::<Pose>(id).unwrap();
    let t = pose.bones[joint].translation;
    assert!((t.x - 1.0).abs() < 1e-4 && (t.y - 0.5).abs() < 1e-6, "{t}");
    // 60 more ticks: 1.25 s, which wraps to 0.25 s (frame 1) of the looping clip.
    sim.step(&mut world, &jobs, 60);
    let time = world.get::<AnimPlayer>(id).unwrap().time;
    assert!((time - 0.25).abs() < 1e-4, "the player wrapped: {time}");
    let t = world.get::<Pose>(id).unwrap().bones[joint].translation;
    assert!((t.x - 1.0).abs() < 1e-3, "{t}");
}

fn rig_clip() -> Clip {
    let mut curves = BTreeMap::new();
    curves.insert(
        "hand_r.translation.y".to_owned(),
        vec![
            Key {
                frame: 0,
                value: 0.0,
                interp: Interp::Cubic,
                tangent: Tangent::Auto,
            },
            Key {
                frame: 8,
                value: 1.0,
                interp: Interp::Cubic,
                tangent: Tangent::Auto,
            },
        ],
    );
    Clip {
        version: CLIP_VERSION,
        rate: 8,
        frames: 8,
        looping: false,
        rig: Some(
            "asset:018bcfe5-6800-7000-a424-6c55076b137f"
                .parse()
                .unwrap(),
        ),
        curves,
        bones: BTreeMap::new(),
        events: BTreeMap::new(),
    }
}

/// A baker that records what it was asked and returns one hand-built bone channel.
#[derive(Default)]
struct FakeBaker {
    seen: Mutex<Vec<(String, Option<AssetRef>)>>,
}

impl ClipBaker for FakeBaker {
    fn version(&self) -> u32 {
        1
    }

    fn bake(
        &self,
        name: &str,
        clip: &Clip,
        _dependencies: &BTreeMap<AssetRef, Artifact>,
    ) -> Result<ClipData, Vec<ClipDiagnostic>> {
        self.seen
            .lock()
            .unwrap()
            .push((name.to_owned(), clip.rig.clone()));
        Ok(ClipData {
            name: name.to_owned(),
            duration: clip.duration(),
            frame_rate: Some(clip.rate as f32),
            channels: vec![Channel {
                target: "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap(),
                target_name: "hand".to_owned(),
                path: ChannelPath::Translation,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            }],
            events: Vec::new(),
        })
    }
}

#[test]
fn rig_clip_without_a_baker_is_a_diagnostic() {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    let path = write(&project, "wave.clip.ron", &rig_clip());
    let e = project.db.import(&path).unwrap_err().to_string();
    assert!(
        e.contains("wave.clip.ron") && e.contains("/rig") && e.contains("[rig]"),
        "names the file, the field and the fix: {e}"
    );

    // With a baker injected (the rig module's, in 12.11), the same file imports through it.
    let mut project = Project::new();
    let baker = Arc::new(FakeBaker::default());
    project
        .db
        .register(Arc::new(ClipImporter::with_baker(baker.clone())));
    let path = write(&project, "wave.clip.ron", &rig_clip());
    let report = project.db.import(&path).unwrap();
    let data: ClipData = project
        .db
        .load(&Project::sub(&report, "clip/wave"), AssetKind::Clip)
        .unwrap();
    assert_eq!(data.channels[0].target_name, "hand");
    assert_eq!(
        baker.seen.lock().unwrap().as_slice(),
        &[("wave".to_owned(), rig_clip().rig)]
    );
}
