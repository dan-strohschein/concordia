//! M12's fixture characters (12.0a, R8): the committed `.glb` files are exactly what
//! `concordia_tests::rig_fixtures` makes, and the mannequin has the bones and walk the gate needs.

use concordia_assets::ChannelPath;
use concordia_tests::rig_fixtures::{self, WALK_FPS, WALK_FRAMES};

/// Regenerating every character gives the committed bytes (`just rig-build` rewrites them).
#[test]
fn rig_fixtures_are_deterministic() {
    let project = rig_fixtures::project();
    for (character, bones) in rig_fixtures::characters() {
        assert_eq!(character.bones.len(), bones, "{}", character.name);
        let bytes = character.glb().unwrap();
        assert_eq!(bytes, character.glb().unwrap(), "{}: twice", character.name);
        let path = rig_fixtures::glb_path(&project, &character.name);
        let committed = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (run `just rig-build`)", path.display()));
        assert!(
            bytes == committed,
            "{}: the builder's bytes differ from the committed file; run `just rig-build` and \
             review the change",
            character.name
        );
    }
}

/// The mannequin has the planned 22 bones, and its walk loops: 49 keys at 30 fps whose last
/// equals its first on every channel.
#[test]
fn rig_fixtures_mannequin_has_its_bones_and_a_looping_walk() {
    let mannequin = rig_fixtures::mannequin();
    let mut want = vec!["root", "pelvis", "spine_1", "spine_2", "neck", "head"]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for side in ["l", "r"] {
        for bone in [
            "thigh",
            "shin",
            "foot",
            "upper_arm",
            "forearm",
            "hand",
            "index",
            "thumb",
        ] {
            want.push(format!("{bone}_{side}"));
        }
    }
    let names: Vec<String> = mannequin.bones.iter().map(|b| b.name.clone()).collect();
    assert_eq!(names, want);
    let walk = mannequin
        .clips
        .iter()
        .find(|c| c.name == "walk")
        .expect("a walk");
    assert!(mannequin.clips.iter().any(|c| c.name == "idle"));
    for channel in &walk.channels {
        assert_eq!(channel.times.len() as u32, WALK_FRAMES + 1);
        assert_eq!(
            *channel.times.last().unwrap(),
            WALK_FRAMES as f32 / WALK_FPS as f32
        );
        let width = match channel.path {
            ChannelPath::Rotation => 4,
            _ => 3,
        };
        let (first, last) = (
            &channel.values[..width],
            &channel.values[channel.values.len() - width..],
        );
        assert_eq!(first, last, "joint {} loops", channel.joint);
    }
}
