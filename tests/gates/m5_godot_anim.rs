//! M5 gate item 3 (`just gate-tests M5`, the plan's "Milestone gate (amended)"): the Godot
//! sample's imported `AnimationTree`, played by `concordia-anim`, matches Godot 4.7.2's poses
//! (`tests/fixtures/godot/oracle/anim_tree.json`) within 1e-4. 5.5's check
//! (`godot_anim::judge_imported_tree`): exact before the first parameter change, and the whole run
//! and the aligned steady walk judged by `known_gap::judge` against 5.5's recorded differences
//! (`tests/fixtures/godot/anim_tree_known_differences.ron`, ADR-0282).

#[test]
fn m5_godot_anim_tree_matches_godot_poses_within_1e_4() {
    let lines = crate::godot_anim::judge_imported_tree();
    assert_eq!(
        lines.len(),
        2,
        "the whole run and the steady walk: {lines:?}"
    );
    for line in lines {
        println!("{line}");
    }
}
