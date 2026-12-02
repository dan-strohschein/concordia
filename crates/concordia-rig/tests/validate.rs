//! Rig validation: every problem collected, each with a path and a fix (12.1).

mod support;

use std::collections::BTreeSet;

use concordia_reflect::{Reflect, Shape, VariantShape};
use concordia_rig::format::Unit;
use concordia_rig::unit::{BuiltinUnits, builtin, builtins};
use concordia_rig::{RigDiagnostic, RigDiagnosticKind, read_rig_with};
use support::{EXAMPLE, EXAMPLES, mannequin};

/// Every problem in `text` checked against the mannequin.
fn problems(text: &str) -> Vec<RigDiagnostic> {
    read_rig_with(text, Some(&mannequin()), &BuiltinUnits).expect_err("the rig has problems")
}

fn at<'a>(problems: &'a [RigDiagnostic], path: &str) -> &'a RigDiagnostic {
    problems
        .iter()
        .find(|d| d.path == path)
        .unwrap_or_else(|| panic!("no diagnostic at {path}: {problems:#?}"))
}

/// The example with one more unit, `name: unit`.
fn with_unit(name: &str, unit: &str) -> String {
    EXAMPLE.replace("units: {", &format!("units: {{\n    \"{name}\": {unit},"))
}

#[test]
fn example_rigs_validate_against_the_mannequin() {
    for (name, text) in EXAMPLES {
        if let Err(e) = read_rig_with(text, Some(&mannequin()), &BuiltinUnits) {
            panic!("{name}: {e:#?}");
        }
    }
}

#[test]
fn every_rig_error_is_reported_not_just_the_first() {
    let text = EXAMPLE
        .replace("tip: \"foot_l\"", "tip: \"fot_l\"")
        .replace("Param(\"ik_weight\")", "Param(\"ik_wieght\")")
        .replace(
            "forward: [\"leg_l\", \"head_look\"]",
            "forward: [\"leg_l\", \"leg_l\", \"head_lok\"]",
        )
        .replace("\"look_target\": Control", "\"look target\": Control");
    let found = problems(&text);
    let kinds: BTreeSet<_> = found.iter().map(|d| format!("{:?}", d.kind)).collect();
    for want in [
        "MissingBone",
        "UnknownName",
        "DuplicateInEvent",
        "InvalidName",
    ] {
        assert!(kinds.contains(want), "no {want} in {found:#?}");
    }
    at(&found, "/units/leg_l/TwoBoneIk/tip");
    at(&found, "/units/leg_l/TwoBoneIk/weight");
    at(&found, "/forward/1");
    at(&found, "/forward/2");
    at(&found, "/controls/look target");
    // The look-at's target now names a missing control too.
    at(&found, "/units/head_look/LookAt/target");
}

#[test]
fn unknown_bone_suggests_the_nearest_name() {
    let found = problems(&EXAMPLE.replace("root: \"thigh_l\"", "root: \"thigh_lf\""));
    let d = at(&found, "/units/leg_l/TwoBoneIk/root");
    assert_eq!(d.kind, RigDiagnosticKind::MissingBone);
    assert!(d.message.contains("thigh_lf"), "{d:?}");
    assert_eq!(d.suggestion.as_deref(), Some("did you mean `thigh_l`?"));

    // Chains and spaces name bones too.
    let found = problems(
        &EXAMPLE
            .replace(
                "[\"spine_2\", \"neck\", \"head\"]",
                "[\"spine_2\", \"nek\", \"head\"]",
            )
            .replace(
                "space: Bone(\"root\"), shape: (kind: Sphere",
                "space: Bone(\"rot\"), shape: (kind: Sphere",
            ),
    );
    assert_eq!(
        at(&found, "/units/head_look/LookAt/chain/1")
            .suggestion
            .as_deref(),
        Some("did you mean `neck`?")
    );
    assert_eq!(
        at(&found, "/controls/knee_l_pole/space/Bone")
            .suggestion
            .as_deref(),
        Some("did you mean `root`?")
    );
}

#[test]
fn input_type_mismatch_names_the_unit_input_and_expected_type() {
    // The pole wants a Vec3; `foot_l_ik` is a Transform.
    let found = problems(&EXAMPLE.replace(
        "pole: Control(\"knee_l_pole\")",
        "pole: Control(\"foot_l_ik\")",
    ));
    let d = at(&found, "/units/leg_l/TwoBoneIk/pole");
    assert_eq!(d.kind, RigDiagnosticKind::TypeMismatch);
    for part in ["leg_l", "TwoBoneIk", "pole", "Vec3", "Transform"] {
        assert!(d.message.contains(part), "{part} missing from {d:?}");
    }

    // Through an edge: a Dot (F32) feeding the pole.
    let text = with_unit(
        "d",
        "Dot(a: Lit(Vec3((1.0, 0.0, 0.0))), b: Control(\"knee_l_pole\"))",
    )
    .replace(
        "pole: Control(\"knee_l_pole\")",
        "pole: Out(\"d\", \"result\")",
    );
    let d = at(&problems(&text), "/units/leg_l/TwoBoneIk/pole").clone();
    assert!(
        d.message.contains("F32") && d.message.contains("Vec3"),
        "{d:?}"
    );

    // A type variable: Add's operands must agree.
    let text = with_unit("sum", "Add(a: Lit(F32(1.0)), b: Control(\"knee_l_pole\"))");
    let d = at(&problems(&text), "/units/sum/Add/b").clone();
    assert_eq!(d.kind, RigDiagnosticKind::TypeMismatch);
    assert!(d.message.contains("F32"), "{d:?}");
}

#[test]
fn pure_unit_in_an_event_list_is_an_error() {
    let text = with_unit("w", "GetParam(param: \"ik_weight\")").replace(
        "forward: [\"leg_l\", \"head_look\"]",
        "forward: [\"leg_l\", \"w\", \"head_look\"]",
    );
    let d = at(&problems(&text), "/forward/1").clone();
    assert_eq!(d.kind, RigDiagnosticKind::PureInEvent);
    assert!(d.message.contains("GetParam"), "{d:?}");
}

#[test]
fn a_unit_twice_in_one_event_is_an_error_but_may_appear_in_several_events() {
    // The example lists `foot_l_from_bone` in setup and backward: fine.
    let text = EXAMPLE.replace(
        "setup: [\"foot_l_from_bone\"]",
        "setup: [\"foot_l_from_bone\", \"foot_l_from_bone\"]",
    );
    let found = problems(&text);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        at(&found, "/setup/1").kind,
        RigDiagnosticKind::DuplicateInEvent
    );
}

#[test]
fn pure_data_cycle_is_an_error_naming_the_cycle() {
    let text = with_unit("a", "Add(a: Out(\"b\", \"result\"), b: Lit(F32(1.0)))")
        .replace("units: {", "units: {\n    \"b\": Mul(a: Out(\"c\", \"result\"), b: Lit(F32(2.0))),\n    \"c\": Sub(a: Out(\"a\", \"result\"), b: Lit(F32(0.5))),");
    let found = problems(&text);
    let cycles: Vec<_> = found
        .iter()
        .filter(|d| d.kind == RigDiagnosticKind::Cycle)
        .collect();
    assert_eq!(cycles.len(), 1, "one cycle, reported once: {found:#?}");
    assert!(
        cycles[0].message.contains("a → b → c → a"),
        "{:?}",
        cycles[0]
    );
}

#[test]
fn control_of_the_wrong_kind_is_an_error() {
    let found = problems(
        &with_unit(
            "from_bone",
            "SetControlFromBone(control: \"tilt\", bone: \"head\")",
        )
        .replace(
            "controls: {",
            "controls: {\n    \"tilt\": Control(value: F32),",
        ),
    );
    let d = at(&found, "/units/from_bone/SetControlFromBone/control");
    assert_eq!(d.kind, RigDiagnosticKind::WrongControlKind);

    let found = problems(&EXAMPLE.replace(
        "\"look_target\": Control(value: Vec3,",
        "\"look_target\": Control(value: Vec3, initial: F32(1.0),",
    ));
    assert_eq!(
        at(&found, "/controls/look_target/initial").kind,
        RigDiagnosticKind::WrongControlKind
    );
}

#[test]
fn literals_outside_their_unit_range_and_mismatched_weights_are_errors() {
    let text = EXAMPLE
        .replace("limit_deg: Lit(F32(70.0))", "limit_deg: Lit(F32(270.0))")
        .replace("weights: [0.2, 0.3, 0.5]", "weights: [0.2, 0.3]");
    let found = problems(&text);
    assert_eq!(
        at(&found, "/units/head_look/LookAt/limit_deg").kind,
        RigDiagnosticKind::Range
    );
    assert_eq!(
        at(&found, "/units/head_look/LookAt/weights").kind,
        RigDiagnosticKind::Range
    );
}

#[test]
fn an_unregistered_custom_unit_is_an_unknown_name() {
    let text = with_unit("spring", "Custom(unit: \"crane/coupling\", args: {})");
    let d = at(&problems(&text), "/units/spring/Custom/unit").clone();
    assert_eq!(d.kind, RigDiagnosticKind::UnknownName);
}

#[test]
fn every_builtin_unit_variant_has_a_descriptor_matching_its_fields() {
    let Shape::Enum { variants } = &Unit::type_info().shape else {
        panic!("Unit is an enum");
    };
    let mut described = 0;
    for variant in variants.iter().filter(|v| v.name != "Custom") {
        let d =
            builtin(variant.name).unwrap_or_else(|| panic!("no descriptor for {}", variant.name));
        let VariantShape::Struct(fields) = &variant.shape else {
            panic!("{} is a struct variant", variant.name);
        };
        let names: Vec<_> = fields.iter().map(|f| f.name).collect();
        let inputs: Vec<_> = d.inputs.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(inputs, names, "{}", variant.name);
        assert!(!d.doc.is_empty(), "{} has docs", variant.name);
        assert!(
            d.inputs.iter().all(|i| !i.doc.is_empty()),
            "{} inputs have docs",
            variant.name
        );
        assert!(
            d.outputs.iter().all(|o| !o.doc.is_empty()),
            "{} outputs have docs",
            variant.name
        );
        assert_eq!(
            d.is_pure(),
            !d.outputs.is_empty(),
            "{}: pure units have outputs",
            variant.name
        );
        described += 1;
    }
    assert_eq!(builtins().count(), described);
    assert_eq!(described, 33);
}
