//! `.clip.ron` import (M12 12.10a, R7): bone-track clips become `ClipData` that `AnimPlayer`
//! plays unchanged; clips naming a rig go through an injected `ClipBaker`.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::Project;
use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{
    AnimLibrary, AnimPlayer, BoneTrack, CLIP_VERSION, Clip, ClipBaker, ClipDiagnostic,
    ClipImporter, ClipLibrary, Key, Pose, add_clip_lengths, add_processors, insert_rest_poses,
    write_clip,
};
use concordia_assets::{
    Artifact, AssetKind, AssetRef, Channel, ChannelPath, ClipData, Importer, Interpolation, Skinned,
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
        ..Clip::new(4, 4)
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

/// M21 21.68 (gap 99): `anim.clip_lengths` gives a `ClipLibrary` the length of each clip play
/// loaded, by name, so a script reads it; a name it lacks has none.
#[test]
fn clip_library_reads_its_clips_lengths_in_play() {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    let character = project.fbx("skinned.fbx");
    let skin = Project::sub(&character, "skin/0");
    let bone = project.skin(&character).joint_names[1].clone();
    let path = write(&project, "walk.clip.ron", &bone_clip(&bone));
    let clip_ref = Project::sub(&project.db.import(&path).unwrap(), "clip/walk");
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let id: EntityId = world.spawn(&mut ids).unwrap();
    world.insert(id, Skinned { skin }).unwrap();
    let library = ClipLibrary {
        clips: [("walk".to_owned(), clip_ref)].into(),
        ..ClipLibrary::default()
    };
    world.insert(id, library).unwrap();
    let (library, problems) = AnimLibrary::load(&mut project.db, &registry(), &mut world).unwrap();
    assert!(problems.problems.is_empty(), "{:?}", problems.problems);
    let mut schedule = Schedule::new();
    add_clip_lengths(&mut schedule, Arc::new(library));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap();
    sim.step(&mut world, &jobs, 1);
    let lib = world.get::<ClipLibrary>(id).unwrap();
    assert_eq!(lib.length("walk"), Some(1.0));
    assert_eq!(lib.length("run"), None);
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
        ..Clip::new(8, 8)
    }
}

/// A baker that records what it was asked and returns one hand-built bone channel (with
/// decreasing key times when `broken`).
#[derive(Default)]
struct FakeBaker {
    seen: Mutex<Vec<(String, Option<AssetRef>)>>,
    version: u32,
    extra: Vec<AssetRef>,
    broken: bool,
}

impl ClipBaker for FakeBaker {
    fn version(&self) -> u32 {
        self.version
    }

    fn dependencies(&self, _clip: &Clip) -> Vec<AssetRef> {
        self.extra.clone()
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
                times: if self.broken {
                    vec![1.0, 0.5]
                } else {
                    vec![0.0, 1.0]
                },
                values: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            }],
            events: Vec::new(),
            properties: Vec::new(),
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

const SKIN: &str = "asset:018bcfe5-6800-7000-a424-6c55076b1380#skin/0";

#[test]
fn bone_clip_times_events_and_paths_follow_the_rate() {
    // 6 frames at 4 fps (frames ≠ rate), rotation and scale tracks, events named against time order.
    let mut clip = bone_clip("arm");
    clip.frames = 6;
    clip.bones.insert(
        "arm".to_owned(),
        BoneTrack {
            translation: Vec::new(),
            rotation: (0..=6).map(|_| [0.0, 0.0, 0.0, 1.0]).collect(),
            scale: (0..=6).map(|f| [1.0 + f as f32, 1.0, 1.0]).collect(),
        },
    );
    clip.events = BTreeMap::from([("a".to_owned(), vec![3]), ("b".to_owned(), vec![1, 5])]);
    let target: EntityId = "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap();
    let data = clip.bone_clip("arm_wave", target).unwrap();
    assert_eq!(data.duration, 1.5);
    let paths: Vec<_> = data.channels.iter().map(|c| c.path).collect();
    assert_eq!(paths, vec![ChannelPath::Rotation, ChannelPath::Scale]);
    for c in &data.channels {
        assert_eq!(c.times, vec![0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5]);
        assert_eq!(c.target, target);
    }
    assert_eq!(data.channels[1].values[..6], [1.0, 1.0, 1.0, 2.0, 1.0, 1.0]);
    let events: Vec<_> = data
        .events
        .iter()
        .map(|e| (e.name.as_str(), e.time))
        .collect();
    assert_eq!(
        events,
        vec![("b", 0.25), ("a", 0.75), ("b", 1.25)],
        "sorted by time"
    );

    clip.rate = 0;
    let problems = clip.bone_clip("arm_wave", target).unwrap_err();
    assert_eq!(problems[0].path, "/rate", "an invalid clip isn't converted");
}

#[test]
fn importer_version_and_dependencies_include_the_bakers() {
    assert_eq!(ClipImporter::default().version(), 2);
    let rig: AssetRef = rig_clip().rig.unwrap();
    let skin: AssetRef = SKIN.parse().unwrap();
    let baker = Arc::new(FakeBaker {
        version: 3,
        extra: vec![skin.clone()],
        ..FakeBaker::default()
    });
    let importer = ClipImporter::with_baker(baker);
    assert_eq!(
        importer.version(),
        2 + 3 * 256,
        "own version plus the baker's, shifted"
    );
    let text = write_clip(&rig_clip()).unwrap();
    let mut deps = importer.dependencies(Path::new("wave.clip.ron"), text.as_bytes());
    deps.sort();
    let mut want = vec![rig.clone(), skin];
    want.sort();
    assert_eq!(deps, want, "the rig and the baker's own");
    assert_eq!(
        ClipImporter::default().dependencies(Path::new("wave.clip.ron"), text.as_bytes()),
        vec![rig]
    );
}

#[test]
fn a_baked_clip_that_cannot_play_is_an_import_error() {
    let mut project = Project::new();
    let baker = Arc::new(FakeBaker {
        broken: true,
        ..FakeBaker::default()
    });
    project
        .db
        .register(Arc::new(ClipImporter::with_baker(baker)));
    let path = write(&project, "wave.clip.ron", &rig_clip());
    let e = project.db.import(&path).unwrap_err().to_string();
    assert!(e.contains("baked clip is invalid"), "{e}");
}

#[test]
fn only_clip_ron_files_import_named_by_their_stem_in_any_case() {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    assert_eq!(ClipImporter::default().extensions(), &["clip.ron"]);
    assert_eq!(project.db.importer_name(Path::new("notes.ron")), None);
    let path = write(&project, "Run.Clip.RON", &bone_clip("arm"));
    assert_eq!(project.db.importer_name(&path), Some("clip"));
    let report = project.db.import(&path).unwrap();
    assert!(
        report.sub_assets.contains_key("clip/Run"),
        "{:?}",
        report.sub_assets.keys()
    );
}

#[test]
fn import_errors_list_every_problem() {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    let text = write_clip(&bone_clip("arm"))
        .unwrap()
        .replace("rate: 4", "rate: 0")
        .replace("version: 1", "version: 7");
    std::fs::write(project.dir.path().join("bad.clip.ron"), text).unwrap();
    let e = project
        .db
        .import(Path::new("bad.clip.ron"))
        .unwrap_err()
        .to_string();
    assert!(e.contains("/rate") && e.contains("/version"), "{e}");
}

/// Two byte-identical clips (two scenes sampling one animation) each import as their own clip,
/// named for their file and targeting their own asset (M21 21.5b: the second played nothing).
#[test]
fn identical_clips_in_two_files_import_as_their_own() {
    let mut project = Project::new();
    project.db.register(Arc::new(ClipImporter::default()));
    let clip = bone_clip("hand");
    let (a, b) = (
        write(&project, "walk.clip.ron", &clip),
        write(&project, "run.clip.ron", &clip),
    );
    let (a, b) = (
        project.db.import(&a).unwrap(),
        project.db.import(&b).unwrap(),
    );
    for (report, name) in [(&a, "walk"), (&b, "run")] {
        let data: ClipData = project
            .db
            .load(
                &Project::sub(report, &format!("clip/{name}")),
                AssetKind::Clip,
            )
            .unwrap();
        assert_eq!(data.name, name);
        let own = EntityId::try_from(report.id.as_uuid()).unwrap();
        assert!(
            data.channels.iter().all(|c| c.target == own),
            "{name} targets its own asset"
        );
    }
}
