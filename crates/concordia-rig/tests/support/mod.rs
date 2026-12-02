//! Shared fixtures for the rig tests: the example rigs and a mannequin's bone names.

#![allow(dead_code)]

use concordia_rig::{BoneSet, Rig, read_rig};

/// The example rigs, by file name.
pub const EXAMPLES: [(&str, &str); 3] = [
    ("example", include_str!("../fixtures/example.rig.ron")),
    ("leg_ik", include_str!("../fixtures/leg_ik.rig.ron")),
    ("look_at", include_str!("../fixtures/look_at.rig.ron")),
];

/// The phase's example rig text.
pub const EXAMPLE: &str = EXAMPLES[0].1;

/// The phase's example, parsed.
pub fn example() -> Rig {
    read_rig(EXAMPLE).expect("the phase's example is valid")
}

/// A mannequin's bones: the skeleton the example rigs are written for.
pub fn mannequin() -> BoneSet {
    BoneSet::new([
        "root",
        "pelvis",
        "spine_0",
        "spine_1",
        "spine_2",
        "neck",
        "head",
        "clavicle_l",
        "upper_arm_l",
        "lower_arm_l",
        "hand_l",
        "clavicle_r",
        "upper_arm_r",
        "lower_arm_r",
        "hand_r",
        "thigh_l",
        "shin_l",
        "foot_l",
        "ball_l",
        "thigh_r",
        "shin_r",
        "foot_r",
        "ball_r",
    ])
}

pub mod arm;
pub mod crane;
pub mod mannequin;
