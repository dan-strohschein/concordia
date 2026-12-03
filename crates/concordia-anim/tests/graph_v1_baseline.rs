//! Version 1 graphs keep their poses (M13 13.1, ADR-0281): each v1 `.animgraph.ron` is played on
//! its own character by a fixed parameter script, and every bone's TRS at fixed ticks must match
//! the baseline recorded from the v1 evaluator (`tests/fixtures/anim/v1-baseline/*.json`) within
//! 1e-6. The baseline was recorded before version 2 existed and re-recorded once on purpose by
//! M13 13.1b for Unreal's blend semantics (ADR-0282 point 9: nlerp, fade shapes, `AtEnd` timing),
//! with the differences reviewed; never re-record it to pass.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_anim::{AnimGraphPlayer, BoundClip, BoundGraph, Pose, Skeleton};
use concordia_assets::{
    AssetDb, AssetKind, AssetRef, ClipData, ImportReport, SkinData, read_animgraph,
};
use concordia_core::id::DeterministicIdGen;
use concordia_import_fbx::FbxImporter;
use concordia_import_gltf::GltfImporter;
use serde::{Deserialize, Serialize};

/// Ticks played (60 Hz) and the step between recorded ticks.
const TICKS: u32 = 300;
const EVERY: u32 = 4;
const TOLERANCE: f32 = 1e-6;

/// One parameter change applied before a tick's evaluation.
#[derive(Debug, Clone, Copy)]
enum Act {
    Travel(&'static str, &'static str),
    Trigger(&'static str),
    Float(&'static str, f32),
    Int(&'static str, i32),
    Bool(&'static str, bool),
}

/// A v1 graph, the character it plays on, and its script.
#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    graph: &'static str,
    model: &'static str,
    script: &'static [(u32, Act)],
}

/// The fixture character: travel to walk, attack (AtEnd back to idle), walk, hurt (Auto into hit,
/// AtEnd back), death.
const CHARACTER: &[(u32, Act)] = &[
    (10, Act::Travel("moves", "walk")),
    (70, Act::Travel("moves", "attack")),
    (140, Act::Travel("moves", "walk")),
    (160, Act::Trigger("hurt")),
    (230, Act::Travel("moves", "death")),
];

/// Lamplighter: the blend moves, the filtered reach fires, the startle fires over it, both again
/// on one tick.
const LAMPLIGHTER: &[(u32, Act)] = &[
    (10, Act::Float("walk_amount", 0.3)),
    (20, Act::Trigger("light_now")),
    (90, Act::Float("walk_amount", 0.8)),
    (100, Act::Trigger("startle_now")),
    (130, Act::Trigger("light_now")),
    (200, Act::Trigger("startle_now")),
    (200, Act::Trigger("light_now")),
    (260, Act::Float("walk_amount", 0.0)),
];

/// Townsfolk: the blend moves and the startle fires twice.
const TOWNSFOLK: &[(u32, Act)] = &[
    (10, Act::Float("walk_amount", 0.6)),
    (40, Act::Trigger("startle_now")),
    (120, Act::Float("walk_amount", 1.0)),
    (150, Act::Trigger("startle_now")),
    (155, Act::Trigger("startle_now")),
];

/// The loop fixture: AtEnd from looping states, a one-shot of a looping clip, a transition node
/// switching from a looping input to a clip that ends.
const LOOPS: &[(u32, Act)] = &[
    (5, Act::Bool("go", true)),
    (20, Act::Trigger("wave_now")),
    (130, Act::Int("which", 1)),
    (150, Act::Bool("go", false)),
    (150, Act::Bool("back", true)),
    (200, Act::Trigger("wave_now")),
    (230, Act::Int("which", 0)),
];

const CASES: &[Case] = &[
    Case {
        name: "character",
        graph: "tests/fixtures/character/character.animgraph.ron",
        model: "tests/fixtures/character/character.fbx",
        script: CHARACTER,
    },
    Case {
        name: "lamplighter",
        graph: "tests/fixtures/anim/v1/lamplighter.animgraph.ron",
        model: "examples/m2-lamplight/assets/characters/lamplighter.glb",
        script: LAMPLIGHTER,
    },
    Case {
        name: "townsfolk",
        graph: "tests/fixtures/anim/v1/townsfolk.animgraph.ron",
        model: "examples/m2-lamplight/assets/characters/townsfolk.glb",
        script: TOWNSFOLK,
    },
    Case {
        name: "loops",
        graph: "tests/fixtures/anim/v1-baseline/loops.animgraph.ron",
        model: "tests/fixtures/character/character.fbx",
        script: LOOPS,
    },
];

/// The poses at the recorded ticks: tick → bone name → [t.xyz, r.xyzw, s.xyz].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Baseline {
    graph: String,
    ticks: BTreeMap<u32, BTreeMap<String, [f32; 10]>>,
}

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn baseline_path(case: &Case) -> PathBuf {
    repo(&format!(
        "tests/fixtures/anim/v1-baseline/{}.json",
        case.name
    ))
}

/// A project holding the case's model and its sidecar (fixed asset id), imported.
fn import(model: &str) -> (tempfile::TempDir, AssetDb, ImportReport) {
    let dir = tempfile::tempdir().unwrap();
    let source = repo(model);
    let file = source.file_name().unwrap().to_owned();
    std::fs::copy(&source, dir.path().join(&file)).unwrap();
    let sidecar = format!("{}.import.ron", file.to_string_lossy());
    std::fs::copy(source.with_file_name(&sidecar), dir.path().join(&sidecar)).unwrap();
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(9))).unwrap();
    db.register(Arc::new(GltfImporter));
    db.register(Arc::new(FbxImporter));
    let report = db.import(Path::new(&file)).unwrap();
    (dir, db, report)
}

/// Plays `case` and records the pose every `EVERY` ticks.
fn play(case: &Case) -> Baseline {
    let (_dir, mut db, report) = import(case.model);
    let skin_ref: AssetRef = format!("asset:{}#skin/0", report.id).parse().unwrap();
    let skin: SkinData = db.load(&skin_ref, AssetKind::Skin).unwrap();
    let prefab = concordia_import_model::load_prefab_doc(&mut db, &report).unwrap();
    let skeleton = Skeleton::from_skin(&skin, &prefab).unwrap();
    let text = std::fs::read_to_string(repo(case.graph)).unwrap();
    let graph = read_animgraph(&text).unwrap();
    let bound = BoundGraph::bind(&graph, &skeleton, &mut |r| {
        let data: ClipData = db.load(r, AssetKind::Clip)?;
        BoundClip::bind(&data, &skeleton)
    })
    .unwrap();
    let graph_ref: AssetRef = "asset:00000000-0000-7000-8000-000000000000"
        .parse()
        .unwrap();
    let mut player = AnimGraphPlayer::new(graph_ref);
    let mut state = bound.initial_state();
    let mut pose = skeleton.rest_pose();
    let mut ticks = BTreeMap::new();
    for tick in 0..=TICKS {
        for (_, act) in case.script.iter().filter(|(t, _)| *t == tick) {
            apply(&mut player, *act);
        }
        bound
            .evaluate(
                1.0 / 60.0,
                &concordia_anim::GraphSeed::new(
                    [0; 32],
                    "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap(),
                ),
                &mut player,
                &mut state,
                &skeleton,
                &mut pose,
            )
            .unwrap();
        if tick % EVERY == 0 {
            ticks.insert(tick, bones(&skeleton, &pose));
        }
    }
    Baseline {
        graph: case.graph.to_owned(),
        ticks,
    }
}

fn apply(player: &mut AnimGraphPlayer, act: Act) {
    match act {
        Act::Travel(machine, to) => {
            player.travel.insert(machine.to_owned(), to.to_owned());
        }
        Act::Trigger(name) => player.triggers.push(name.to_owned()),
        Act::Float(name, v) => {
            player.floats.insert(name.to_owned(), v);
        }
        Act::Int(name, v) => {
            player.ints.insert(name.to_owned(), v);
        }
        Act::Bool(name, v) => {
            player.bools.insert(name.to_owned(), v);
        }
    }
}

fn bones(skeleton: &Skeleton, pose: &Pose) -> BTreeMap<String, [f32; 10]> {
    skeleton
        .joints()
        .iter()
        .zip(&pose.bones)
        .map(|(joint, b)| {
            let (t, r, s) = (b.translation, b.rotation, b.scale);
            (
                joint.name.clone(),
                [t.x, t.y, t.z, r.x, r.y, r.z, r.w, s.x, s.y, s.z],
            )
        })
        .collect()
}

/// Asserts `case` plays the poses its baseline recorded, within 1e-6.
fn assert_matches_baseline(case: &Case) {
    let text = std::fs::read_to_string(baseline_path(case))
        .unwrap_or_else(|e| panic!("{}: no baseline ({e})", case.name));
    let expected: Baseline = serde_json::from_str(&text).unwrap();
    let actual = play(case);
    assert_eq!(
        expected.ticks.keys().collect::<Vec<_>>(),
        actual.ticks.keys().collect::<Vec<_>>(),
        "{}: recorded ticks",
        case.name
    );
    for (tick, bones) in &expected.ticks {
        for (bone, want) in bones {
            let got = actual.ticks[tick]
                .get(bone)
                .unwrap_or_else(|| panic!("{}: tick {tick}: no bone {bone}", case.name));
            for (k, (w, g)) in want.iter().zip(got).enumerate() {
                assert!(
                    (w - g).abs() <= TOLERANCE,
                    "{}: tick {tick}, bone {bone}, component {k}: baseline {w}, now {g}",
                    case.name
                );
            }
        }
    }
}

#[test]
fn v1_graphs_keep_their_sampled_poses() {
    for case in CASES {
        let text = std::fs::read_to_string(repo(case.graph)).unwrap();
        assert!(
            !text.contains("version:"),
            "{} is a version 1 input",
            case.graph
        );
        assert_matches_baseline(case);
    }
}

/// The Lamplight game's own graphs, rewritten at version 2 (M13 13.6c), play the poses their
/// frozen version 1 inputs recorded: the migration is exact.
#[test]
fn v2_game_graphs_sample_the_v1_baseline() {
    for (name, graph) in [
        (
            "lamplighter",
            "examples/m2-lamplight/anim/lamplighter.animgraph.ron",
        ),
        (
            "townsfolk",
            "examples/m2-lamplight/anim/townsfolk.animgraph.ron",
        ),
    ] {
        let frozen = CASES.iter().find(|c| c.name == name).unwrap();
        let text = std::fs::read_to_string(repo(graph)).unwrap();
        assert!(text.contains("version: 2"), "{graph} is version 2");
        assert_matches_baseline(&Case { graph, ..*frozen });
    }
}

/// Writes the baseline. Run on the v1 evaluator (13.1's first commit) and once by 13.1b (ADR-0282 point 9):
/// `cargo nextest run -p concordia-anim --run-ignored only -E 'test(record_v1_baseline)'`.
#[test]
#[ignore = "records the v1 baseline; never re-record it to make a change pass"]
fn record_v1_baseline() {
    for case in CASES {
        let mut text = serde_json::to_string(&play(case)).unwrap();
        text.push('\n');
        std::fs::write(baseline_path(case), text).unwrap();
    }
}
