//! M12 gate (`just gate-tests M12`, plan §4): the rigging items 1–7 and 9 on `examples/m12-rig`
//! (mannequin, strider, reed, crane, crowd). Item 8 (scale) is `m12_rig_perf.rs`.
//!
//! Written at 12.0a as shells: the scenes load and every character binds (passing), and each item
//! asserts what it still lacks (methods, rig, clip and pose files, goldens), so it fails naming the
//! missing piece. 12.15 replaces each shell's body with the item's checks. The file names the
//! items expect are 12.0a's proposal; the steps that create them may rename them here. Rigs
//! live in `assets/anim/rigs/` (12.5), clips in `assets/anim/clips/` (12.11) and pose libraries
//! in `assets/anim/poses/` (12.12), the folders `concordia new` makes for them.

use concordia_tests::rig_gate::{
    GateScene, RigGate, SCENES, missing_files, missing_repo_files, require,
};
use serde_json::{Value, json};

/// The rig files items 1–4 and 9 need, one per character.
const RIGS: [&str; 4] = [
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/rigs/strider.rig.ron",
    "assets/anim/rigs/reed.rig.ron",
    "assets/anim/rigs/crane.rig.ron",
];

/// The entity of `scene`'s first skinned row.
fn first_skinned(gate: &mut RigGate, scene: &GateScene) -> Value {
    let rows = gate.rows("edit", &["Skinned"]);
    assert_eq!(
        rows.len(),
        scene.skinned,
        "{}: skinned entities",
        scene.file
    );
    rows[0]["id"].clone()
}

/// Every scene opens headless with a camera and a sun, and once playing, each character's
/// skeleton binds with its bone count (12.0a).
#[test]
fn m12_gate_scenes_load_headless() {
    let mut gate = RigGate::open();
    for scene in SCENES {
        gate.scene(&scene);
        assert_eq!(
            gate.rows("edit", &["Camera"]).len(),
            1,
            "{}: a camera",
            scene.file
        );
        assert_eq!(
            gate.rows("edit", &["DirectionalLight"]).len(),
            1,
            "{}: a sun",
            scene.file
        );
        let entity = first_skinned(&mut gate, &scene);
        gate.ok("sim.step", json!({"ticks": 1}));
        let report = gate.ok("anim.inspect", json!({"entity": entity}));
        let bones = report["bones"].as_array().map_or(0, Vec::len);
        assert_eq!(
            bones, scene.bones,
            "{}: {}'s skeleton binds with {} bones: {report}",
            scene.file, scene.character, scene.bones
        );
        if scene.file == "strider" {
            let colliders = gate.rows("edit", &["Collider", "RigidBody"]).len();
            assert!(
                colliders >= 5,
                "the strider's stepped floor: {colliders} colliders"
            );
        }
    }
}

/// Item 1: every rig, clip and pose library round-trips canonically and validates cleanly.
#[test]
fn m12_rig_formats_round_trip_and_validate() {
    let gate = RigGate::open();
    let mut files = RIGS.to_vec();
    files.extend([
        "assets/anim/clips/wave.clip.ron",
        "assets/anim/poses/hand.poselib.ron",
    ]);
    require(
        "1 (format; 12.1, 12.10a, 12.12)",
        &gate.missing_methods(&["rig.validate"]),
        &missing_files(&files),
    );
}

/// Item 2: the analytic two-bone table and the FABRIK and CCD properties hold on the fixtures'
/// chains (the mannequin's legs, the reed, the crane).
#[test]
fn m12_rig_solvers_hold_on_the_fixture_chains() {
    let gate = RigGate::open();
    require(
        "2 (solvers; 12.3, 12.4b, 12.9)",
        &gate.missing_methods(&["rig.evaluate"]),
        &missing_files(&RIGS),
    );
}

/// Item 3: forward of backward and backward of forward stay within 12.5's tolerances on the
/// mannequin.
#[test]
fn m12_rig_forward_and_backward_round_trip_on_the_mannequin() {
    let gate = RigGate::open();
    require(
        "3 (setup and backward solve; 12.5)",
        &gate.missing_methods(&["rig.evaluate"]),
        &missing_files(&["assets/anim/rigs/mannequin.rig.ron"]),
    );
}

/// Item 4: the strider's 600-tick hashes match at 1 and 8 threads and under replay; the reed
/// changes no hash; a changed strider rig refuses the replay by fingerprint.
#[test]
fn m12_rig_strider_is_deterministic_and_the_reed_changes_no_hash() {
    let gate = RigGate::open();
    let manifest = std::fs::read_to_string(gate.root().join("concordia.toml")).unwrap();
    let mut files = missing_files(&[
        "assets/anim/rigs/strider.rig.ron",
        "assets/anim/rigs/reed.rig.ron",
    ]);
    if !manifest.lines().any(|l| l.trim() == "[rig]") {
        files.push("concordia.toml [rig] (12.6b)");
    }
    require(
        "4 (determinism; 12.6b)",
        &gate.missing_methods(&["rig.evaluate"]),
        &files,
    );
}

/// Item 5: a scripted MCP session builds the leg IK with `rig.apply`, keys a 48-frame wave,
/// applies and mirrors a hand pose, every step journaled with its actor; undoing all of it
/// restores every file byte for byte.
#[test]
fn m12_rig_authoring_session_is_journaled_and_undoes_byte_identical() {
    let gate = RigGate::open();
    require(
        "5 (authoring; 12.9, 12.10b, 12.12, 12.8)",
        &gate.missing_methods(&[
            "rig.apply",
            "anim.key_set",
            "anim.key_get",
            "anim.key_delete",
        ]),
        &missing_files(&[
            "assets/anim/rigs/mannequin.rig.ron",
            "assets/anim/poses/hand.poselib.ron",
        ]),
    );
}

/// Item 6: the baked wave equals live evaluation at every frame, bit for bit, and plays on
/// instances without a `RigInstance`.
#[test]
fn m12_rig_baked_wave_equals_live_evaluation() {
    let gate = RigGate::open();
    require(
        "6 (baking; 12.11)",
        &gate.missing_methods(&["rig.bake", "rig.evaluate"]),
        &missing_files(&["assets/anim/clips/wave.clip.ron"]),
    );
}

/// Item 7: each scene at fixed ticks matches its blessed goldens within mean FLIP 0.01
/// (`tests/golden/m12_rig/`, R12).
#[test]
fn m12_rig_scenes_match_their_goldens() {
    let goldens: Vec<String> = SCENES
        .iter()
        .map(|s| format!("tests/golden/m12_rig/{}.png", s.file))
        .collect();
    let goldens: Vec<&str> = goldens.iter().map(String::as_str).collect();
    let gate = RigGate::open();
    require(
        "7 (images; 12.13a, then the author's blessing)",
        &gate.missing_methods(&["rig.evaluate"]),
        &missing_repo_files(&goldens),
    );
}

/// Item 9: unreachable targets, iteration caps and degenerate poles are reported in `RigStats`
/// and `rig.evaluate`, never as NaN.
#[test]
fn m12_rig_reports_failures_and_never_nan() {
    let gate = RigGate::open();
    require(
        "9 (no silent failure; 12.2, 12.4b, 12.9)",
        &gate.missing_methods(&["rig.evaluate"]),
        &missing_files(&RIGS),
    );
}
