//! Every ranged literal in a rig accepts its exact bounds as written and refuses the next
//! representable value outside them (12.1b).

mod support;

use concordia_rig::read_rig_with;
use concordia_rig::unit::BuiltinUnits;
use support::{EXAMPLE, mannequin};

/// A ranged field: where it goes (`{}` is the value) and its bounds as an author writes them.
struct Ranged {
    label: &'static str,
    unit: &'static str,
    min: &'static str,
    max: &'static str,
}

const F32_FIELDS: &[Ranged] = &[
    Ranged {
        label: "FABRIK tolerance",
        unit: "FabrikIk(chain: [\"neck\", \"head\"], target: Control(\"look_target\"), tolerance: {}, max_iterations: 10, weight: Lit(F32(1.0)))",
        min: "0.000001",
        max: "1.0",
    },
    Ranged {
        label: "CCD tolerance",
        unit: "CcdIk(chain: [\"neck\", \"head\"], target: Control(\"look_target\"), tolerance: {}, max_iterations: 10, damping_deg: 0.0, weight: Lit(F32(1.0)))",
        min: "0.000001",
        max: "1.0",
    },
    Ranged {
        label: "CCD damping",
        unit: "CcdIk(chain: [\"neck\", \"head\"], target: Control(\"look_target\"), tolerance: 0.001, max_iterations: 10, damping_deg: {}, weight: Lit(F32(1.0)))",
        min: "0.0",
        max: "180.0",
    },
    Ranged {
        label: "SetBone weight",
        unit: "SetBone(bone: \"head\", space: Local, value: Bone(\"neck\"), weight: Lit(F32({})), propagate: true)",
        min: "0.0",
        max: "1.0",
    },
    Ranged {
        label: "two-bone stretch",
        unit: "TwoBoneIk(root: \"thigh_l\", mid: \"shin_l\", tip: \"foot_l\", target: Control(\"foot_l_ik\"), pole: Control(\"knee_l_pole\"), max_stretch: Lit(F32({})), weight: Lit(F32(1.0)))",
        min: "1.0",
        max: "10.0",
    },
    Ranged {
        label: "look-at limit",
        unit: "LookAt(chain: [\"neck\", \"head\"], weights: [0.5, 0.5], target: Control(\"look_target\"), aim_axis: PosZ, up_axis: PosY, limit_deg: Lit(F32({})))",
        min: "0.0",
        max: "180.0",
    },
    Ranged {
        label: "look-at weight",
        unit: "LookAt(chain: [\"neck\", \"head\"], weights: [0.5, {}], target: Control(\"look_target\"), aim_axis: PosZ, up_axis: PosY, limit_deg: Lit(F32(70.0)))",
        min: "0.0",
        max: "1.0",
    },
    Ranged {
        label: "swing limit",
        unit: "LimitRotation(bone: \"neck\", swing_deg: Lit(F32({})), twist_deg: Lit(F32(30.0)))",
        min: "0.0",
        max: "180.0",
    },
    Ranged {
        label: "twist limit",
        unit: "LimitRotation(bone: \"neck\", swing_deg: Lit(F32(30.0)), twist_deg: Lit(F32({})))",
        min: "0.0",
        max: "180.0",
    },
    Ranged {
        label: "probe distance",
        unit: "GroundProbe(from: Lit(Vec3((0.0, 1.0, 0.0))), direction: Lit(Vec3((0.0, -1.0, 0.0))), max_distance: Lit(F32({})))",
        min: "0.0",
        max: "10000.0",
    },
];

/// The example with unit `u` added, or with the foot control's shape size set.
fn rig_with_unit(unit: &str) -> String {
    EXAMPLE.replacen("units: {", &format!("units: {{\n    \"u\": {unit},"), 1)
}

fn accepts(text: &str) -> Result<(), String> {
    read_rig_with(text, Some(&mannequin()), &BuiltinUnits)
        .map(|_| ())
        .map_err(|e| format!("{e:#?}"))
}

fn check(label: &str, text_for: impl Fn(&str) -> String, min: &str, max: &str) {
    for bound in [min, max] {
        accepts(&text_for(bound)).unwrap_or_else(|e| panic!("{label} refuses {bound}: {e}"));
    }
    let below = min.parse::<f32>().unwrap().next_down();
    let above = max.parse::<f32>().unwrap().next_up();
    for out in [below, above] {
        let written = format!("{out}");
        assert!(
            accepts(&text_for(&written)).is_err(),
            "{label} accepts {written}, outside [{min}, {max}]"
        );
    }
}

#[test]
fn ranged_f32_literals_accept_their_exact_bounds() {
    for r in F32_FIELDS {
        check(
            r.label,
            |v| rig_with_unit(&r.unit.replace("{}", v)),
            r.min,
            r.max,
        );
    }
    check(
        "shape size",
        |v| EXAMPLE.replacen("size: 0.12", &format!("size: {v}"), 1),
        "0.001",
        "100.0",
    );
}

#[test]
fn ranged_integers_accept_their_exact_bounds() {
    let unit = |v: &str| {
        rig_with_unit(&format!(
            "FabrikIk(chain: [\"neck\", \"head\"], target: Control(\"look_target\"), tolerance: 0.001, max_iterations: {v}, weight: Lit(F32(1.0)))"
        ))
    };
    for ok in ["1", "1000"] {
        accepts(&unit(ok)).unwrap_or_else(|e| panic!("max_iterations refuses {ok}: {e}"));
    }
    for out in ["0", "1001"] {
        assert!(accepts(&unit(out)).is_err(), "max_iterations accepts {out}");
    }
}
