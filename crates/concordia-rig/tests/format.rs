//! The `.rig.ron` format: canonical round trips, unknown fields and the reflected schema (12.1).

mod support;

use concordia_reflect::{Reflect, schema_for};
use concordia_rig::format::{Control, ControlValue, Input, Space, Unit, Value};
use concordia_rig::{Rig, RigDiagnosticKind, read_rig, read_rig_shape, write_rig};
use proptest::prelude::*;
use support::{EXAMPLE, EXAMPLES, example};

#[test]
fn rig_roundtrips_canonically() {
    for (name, text) in EXAMPLES {
        let rig = read_rig(text).unwrap_or_else(|e| panic!("{name}: {e:#?}"));
        let canonical = write_rig(&rig).expect("writes");
        insta::assert_snapshot!(format!("{name}_canonical"), canonical);
        let back = read_rig(&canonical).expect("reads back");
        assert_eq!(back, rig, "{name}");
        assert_eq!(write_rig(&back).expect("writes"), canonical, "{name}");
    }
}

#[test]
fn schema_snapshot_of_rig_types() {
    insta::assert_json_snapshot!("rig_schema", schema_for(Rig::type_info()));
}

#[test]
fn unknown_fields_are_errors_with_their_path() {
    let text = EXAMPLE
        .replace("shape: (kind: Box,", "shap: (kind: Box,")
        .replace(
            "pole: Control(\"knee_l_pole\")",
            "pol: Control(\"knee_l_pole\")",
        );
    let problems = read_rig(&text).expect_err("unknown fields are errors");
    let find = |path: &str| {
        problems
            .iter()
            .find(|d| d.path == path)
            .unwrap_or_else(|| panic!("no diagnostic at {path}: {problems:#?}"))
    };
    let control = find("/controls/foot_l_ik/shap");
    assert_eq!(control.kind, RigDiagnosticKind::Schema);
    assert!(
        control.message.contains("unknown field `shap`"),
        "{control:?}"
    );
    assert_eq!(control.suggestion.as_deref(), Some("did you mean `shape`?"));
    let unit = find("/units/leg_l/TwoBoneIk/pol");
    assert!(unit.message.contains("unknown field `pol`"), "{unit:?}");
    assert_eq!(unit.suggestion.as_deref(), Some("did you mean `pole`?"));
}

/// One edit an author or agent might make to a rig.
#[derive(Debug, Clone)]
enum Edit {
    Param(String, f32),
    Control(String, Space),
    DropUnit(usize),
    AddMath(String, f32),
    Reorder(usize),
    Weight(f32),
}

fn edit() -> impl Strategy<Value = Edit> {
    let name = "[a-z][a-z0-9_]{0,8}";
    prop_oneof![
        (name, -1.0e6f32..1.0e6).prop_map(|(n, v)| Edit::Param(n, v)),
        (
            name,
            prop_oneof![
                Just(Space::World),
                Just(Space::Root),
                Just(Space::Bone("head".into()))
            ]
        )
            .prop_map(|(n, s)| Edit::Control(n, s)),
        (0usize..4).prop_map(Edit::DropUnit),
        (name, -100.0f32..100.0).prop_map(|(n, v)| Edit::AddMath(n, v)),
        (0usize..3).prop_map(Edit::Reorder),
        (0.0f32..=1.0).prop_map(Edit::Weight),
    ]
}

fn apply(rig: &mut Rig, edit: &Edit) {
    match edit {
        Edit::Param(name, v) => {
            rig.params.insert(name.clone(), Value::F32(*v));
        }
        Edit::Control(name, space) => {
            rig.controls.insert(
                format!("c_{name}"),
                Control {
                    value: ControlValue::Vec3,
                    space: space.clone(),
                    initial: None,
                    limits: None,
                    shape: None,
                    animatable: true,
                },
            );
        }
        Edit::DropUnit(i) => {
            if let Some(name) = rig.units.keys().nth(*i).cloned() {
                rig.units.remove(&name);
            }
        }
        Edit::AddMath(name, v) => {
            rig.units.insert(
                format!("m_{name}"),
                Unit::Add {
                    a: Input::Lit(Value::F32(*v)),
                    b: Input::Param("ik_weight".into()),
                },
            );
        }
        Edit::Reorder(i) => {
            if *i < rig.forward.len() {
                let moved = rig.forward.remove(*i);
                rig.forward.push(moved);
            }
        }
        Edit::Weight(w) => {
            if let Some(Unit::TwoBoneIk { weight, .. }) = rig.units.get_mut("leg_l") {
                *weight = Input::Lit(Value::F32(*w));
            }
        }
    }
}

proptest! {
    #[test]
    fn rig_text_is_canonical_after_any_edit(edits in prop::collection::vec(edit(), 1..6)) {
        let mut rig = example();
        for e in &edits {
            apply(&mut rig, e);
        }
        let text = write_rig(&rig).expect("writes");
        // An edit may break a reference (a dropped unit); the text stays canonical regardless.
        let back = read_rig_shape(&text).expect("an edited rig reads back");
        prop_assert_eq!(&back, &rig);
        prop_assert_eq!(write_rig(&back).expect("writes"), text);
    }
}
