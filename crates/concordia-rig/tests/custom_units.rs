//! Custom units and the unit catalogue (12.7, R5, R6): registration on the rig module, the same
//! validation and compile path as built-ins, replay fingerprints and `concordia://rig/units`.

mod support;

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule, Fingerprint};
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::{Reflect, Shape};
use concordia_rig::engine::{RigModule, UNIT_CATALOGUE_URI};
use concordia_rig::format::{ControlValue, Unit, Value};
use concordia_rig::program::{RigEvent, compile};
use concordia_rig::unit::{
    CustomUnit, FieldType, InputDesc, OutputDesc, PinRange, PinType, Purity, UnitRegistry,
    builtins, catalogue,
};
use concordia_rig::{RigDiagnostic, RigDiagnosticKind as Kind, read_rig_with};
use serde_json::{Value as Json, json};
use support::arm::{rig_text, skeleton};
use support::crane::{COUPLE, couple, couple_descriptor, with_descriptor};

/// The rig module with the crane's coupling registered.
fn crane_module(version: u32) -> RigModule {
    RigModule::new()
        .with_units([couple(version)])
        .expect("the coupling registers")
}

/// A rig whose `couple` unit (with `args`) drives the rotation control `jib`.
fn coupled_rig(args: &str) -> String {
    rig_text(&format!(
        r#"controls: {{ "boom": Control(value: F32), "jib": Control(value: Rotation) }},
        units: {{
            "couple": Custom(unit: "{COUPLE}", args: {{ {args} }}),
            "drive": SetControl(control: "jib", value: Out("couple", "rotation")),
        }},
        forward: ["drive"]"#
    ))
}

const GOOD_ARGS: &str =
    r#""angle": Control("boom"), "ratio": Lit(F32(0.5)), "axis": Lit(Vec3((0.0, 0.0, 2.0)))"#;

#[test]
fn custom_unit_plugs_in_without_compiler_changes() {
    let module = crane_module(1);
    let rig = read_rig_with(&coupled_rig(GOOD_ARGS), None, module.units())
        .unwrap_or_else(|e| panic!("{e:#?}"));
    let program = compile(&rig, &skeleton(), module.units()).unwrap_or_else(|e| panic!("{e}"));
    let mut frame = program.frame();
    let boom = program.control("boom").expect("boom");
    frame
        .set_control(boom, Value::F32(60.0))
        .expect("a finite angle");
    program
        .evaluate(RigEvent::Forward, &mut frame)
        .expect("evaluates");
    let Some(Value::Rotation(jib)) = frame.control(program.control("jib").expect("jib")) else {
        panic!("jib is a rotation");
    };
    let expected = Quat::from_axis_angle(Vec3::Z, 30f32.to_radians());
    assert!(jib.dot(expected).abs() > 1.0 - 1e-6, "{jib} != {expected}");
    assert_eq!(
        frame.stats().units_run,
        2,
        "the coupling ran once, then the write"
    );

    // Without the registration the same rig is an unknown unit: nothing else knows the name.
    let bare = RigModule::new();
    let unknown = read_rig_with(&coupled_rig(GOOD_ARGS), None, bare.units()).unwrap_err();
    assert_eq!(unknown[0].kind, Kind::UnknownName);
    assert_eq!(unknown[0].path, "/units/couple/Custom/unit");
}

fn problems(text: &str, module: &RigModule) -> Vec<RigDiagnostic> {
    read_rig_with(text, None, module.units()).expect_err("an invalid rig")
}

fn input(name: &str, ty: FieldType, doc: &str) -> InputDesc {
    InputDesc {
        name: name.into(),
        ty,
        doc: doc.into(),
    }
}

fn f32_pin(range: Option<PinRange>) -> FieldType {
    FieldType::Pin {
        ty: PinType::Is(ControlValue::F32),
        range,
        optional: false,
    }
}

#[test]
fn custom_unit_descriptor_is_validated_like_a_builtin() {
    // The descriptor itself: what the built-in table guarantees, a registration must too.
    let one = NonZeroU32::MIN;
    let bad =
        |label: &str, change: &dyn Fn(&mut concordia_rig::unit::UnitDescriptor), names: &str| {
            let mut desc = couple_descriptor();
            change(&mut desc);
            let error = CustomUnit::new(with_descriptor(desc), one)
                .err()
                .unwrap_or_else(|| panic!("{label} is refused"));
            let message = error.to_string();
            assert!(
                message.contains(names),
                "{label}: {message:?} names {names:?}"
            );
        };
    bad(
        "a name without its module",
        &|d| d.name = "couple".into(),
        "couple",
    );
    bad(
        "a name with a space",
        &|d| d.name = "crane/co uple".into(),
        "co uple",
    );
    bad("no doc", &|d| d.doc = " ".into(), COUPLE);
    bad(
        "an input without a doc",
        &|d| d.inputs[1].doc.clear(),
        "ratio",
    );
    bad(
        "an output without a doc",
        &|d| d.outputs[0].doc.clear(),
        "rotation",
    );
    bad(
        "a bone field (custom arguments are inputs)",
        &|d| d.inputs.push(input("joint", FieldType::Bone, "A joint.")),
        "joint",
    );
    bad(
        "an input twice",
        &|d| d.inputs.push(input("angle", f32_pin(None), "Again.")),
        "angle",
    );
    bad(
        "an output twice",
        &|d| {
            let again = d.outputs[0].clone();
            d.outputs.push(again);
        },
        "rotation",
    );
    bad(
        "an input named badly",
        &|d| d.inputs[0].name = "an gle".into(),
        "an gle",
    );
    bad(
        "a crossed range",
        &|d| {
            d.inputs[1].ty = f32_pin(Some(PinRange {
                min: 1.0,
                max: -1.0,
            }))
        },
        "ratio",
    );
    bad(
        "a range that isn't finite",
        &|d| {
            d.inputs[1].ty = f32_pin(Some(PinRange {
                min: f32::NAN,
                max: 1.0,
            }))
        },
        "ratio",
    );
    bad(
        "a pure unit with no outputs",
        &|d| d.outputs.clear(),
        COUPLE,
    );
    let twice = RigModule::new().with_units([couple(1), couple(2)]);
    assert!(
        twice.is_err_and(|e| e.to_string().contains(COUPLE)),
        "a name registered twice"
    );
    let mutating = {
        let mut desc = couple_descriptor();
        desc.purity = Purity::Mutating;
        desc.outputs = vec![OutputDesc {
            name: "done".into(),
            ty: PinType::Is(ControlValue::Bool),
            doc: "Whether it wrote.".into(),
        }];
        desc
    };
    assert!(
        CustomUnit::new(with_descriptor(mutating), one).is_ok(),
        "a mutating unit may have outputs, as the format allows"
    );

    // A rig that uses it: the same diagnostics, at the same kind of path, as a built-in's.
    let module = crane_module(1);
    let cases = [
        (
            r#""angle": Lit(Vec3((1.0, 0.0, 0.0))), "ratio": Lit(F32(0.5)), "axis": Lit(Vec3((0.0, 0.0, 1.0)))"#,
            Kind::TypeMismatch,
            "/units/couple/Custom/args/angle",
        ),
        (
            r#""angle": Control("boom"), "ratio": Lit(F32(20.0)), "axis": Lit(Vec3((0.0, 0.0, 1.0)))"#,
            Kind::Range,
            "/units/couple/Custom/args/ratio",
        ),
        (
            r#""angle": Control("bom"), "ratio": Lit(F32(0.5)), "axis": Lit(Vec3((0.0, 0.0, 1.0)))"#,
            Kind::UnknownName,
            "/units/couple/Custom/args/angle",
        ),
        (
            r#""angle": Control("boom"), "ratio": Lit(F32(0.5)), "axis": Lit(Vec3((0.0, 0.0, 1.0))), "gain": Lit(F32(1.0))"#,
            Kind::UnknownName,
            "/units/couple/Custom/args/gain",
        ),
    ];
    for (args, kind, path) in cases {
        let found = problems(&coupled_rig(args), &module);
        assert!(
            found.iter().any(|d| d.kind == kind && d.path == path),
            "{kind:?} at {path}: {found:#?}"
        );
    }
    // The built-in counterparts of the first two cases.
    let builtin = |unit: &str| {
        rig_text(&format!(
            r#"controls: {{ "jib": Control(value: Rotation) }},
            units: {{ "q": {unit}, "drive": SetControl(control: "jib", value: Out("q", "result")) }},
            forward: ["drive"]"#
        ))
    };
    let wrong_kind = problems(
        &builtin(
            "QuatFromAxisAngle(axis: Lit(Vec3((0.0, 0.0, 1.0))), degrees: Lit(Vec3((1.0, 0.0, 0.0))))",
        ),
        &module,
    );
    assert_eq!(wrong_kind[0].kind, Kind::TypeMismatch);
    assert_eq!(wrong_kind[0].path, "/units/q/QuatFromAxisAngle/degrees");
}

#[test]
fn custom_unit_is_fingerprinted_for_replay() {
    let hash = couple(1).fingerprint();
    assert_eq!(hash.len(), 64);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{hash}");
    assert_eq!(hash, couple(1).fingerprint(), "stable");
    assert_ne!(hash, couple(2).fingerprint(), "the declared version counts");
    let mut edited = couple_descriptor();
    edited.inputs[1].ty = f32_pin(Some(PinRange {
        min: -5.0,
        max: 5.0,
    }));
    let edited = CustomUnit::new(with_descriptor(edited), NonZeroU32::MIN).unwrap();
    assert_ne!(hash, edited.fingerprint(), "the descriptor counts");

    // BLAKE3 of a domain tag, the descriptor's JSON and the version (little-endian).
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"concordia-rig/custom-unit/1\0");
    hasher.update(&serde_json::to_vec(&couple_descriptor()).unwrap());
    hasher.update(&1u32.to_le_bytes());
    assert_eq!(hash, hasher.finalize().to_hex().as_str());

    assert_eq!(
        crane_module(1).fingerprints(),
        [Fingerprint {
            module: "rig".into(),
            name: COUPLE.into(),
            kind: "linked".into(),
            hash,
        }]
    );
    assert!(
        RigModule::new().fingerprints().is_empty(),
        "built-ins are the engine's own code"
    );
}

/// The catalogue's entries by name.
fn entries(catalogue: &Json) -> Vec<&Json> {
    catalogue["units"]
        .as_array()
        .expect("a unit list")
        .iter()
        .collect()
}

fn documented(entry: &Json) -> bool {
    let has_doc = |v: &Json| v["doc"].as_str().is_some_and(|d| !d.trim().is_empty());
    let all = |list: &str| {
        entry[list]
            .as_array()
            .is_some_and(|l| l.iter().all(has_doc))
    };
    has_doc(entry) && all("inputs") && all("outputs")
}

#[test]
fn every_builtin_unit_has_a_descriptor_with_docs() {
    let Shape::Enum { variants } = &Unit::type_info().shape else {
        panic!("Unit is an enum");
    };
    let listed = catalogue(&UnitRegistry::default());
    let units = entries(&listed);
    for variant in variants.iter().filter(|v| v.name != "Custom") {
        let entry = units
            .iter()
            .find(|u| u["name"] == variant.name)
            .unwrap_or_else(|| panic!("{} is in the catalogue", variant.name));
        assert_eq!(entry["source"], "builtin", "{}", variant.name);
        assert!(
            documented(entry),
            "{} is documented: {entry:#}",
            variant.name
        );
        assert!(entry["version"].is_null(), "{}", variant.name);
    }
    assert_eq!(units.len(), builtins().count());
    assert_eq!(units.len(), variants.len() - 1);
}

#[test]
fn unit_catalogue_resource_lists_every_unit() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = vec![Arc::new(crane_module(3)) as Arc<dyn EngineModule>];
    let mut engine = Engine::new(config).expect("an engine with the rig module");
    let session = engine.open_session();
    engine
        .call(
            session,
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        )
        .expect("a session");
    let read = engine
        .call(session, "resource.read", json!({"uri": UNIT_CATALOGUE_URI}))
        .expect("the catalogue");
    assert_eq!(read["mime_type"], "application/json");
    let listed: Json = serde_json::from_str(read["text"].as_str().unwrap()).unwrap();
    let units = entries(&listed);

    let names: Vec<&str> = units.iter().map(|u| u["name"].as_str().unwrap()).collect();
    let expected: BTreeSet<String> = builtins()
        .map(|d| d.name.clone())
        .chain([COUPLE.to_owned()])
        .collect();
    assert_eq!(
        names,
        expected.iter().map(String::as_str).collect::<Vec<_>>(),
        "every unit, by name"
    );
    assert!(units.iter().all(|u| documented(u)), "every unit has docs");

    let custom = units.iter().find(|u| u["name"] == COUPLE).unwrap();
    assert_eq!(custom["source"], "custom");
    assert_eq!(custom["version"], 3);
    assert_eq!(custom["fingerprint"], couple(3).fingerprint());
    assert_eq!(custom["purity"], "Pure");
    let inputs: Vec<&str> = custom["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(inputs, ["angle", "ratio", "axis"]);
    assert_eq!(
        custom["inputs"][1]["ty"]["Pin"]["range"],
        json!({"min": -10.0, "max": 10.0})
    );
    assert_eq!(
        listed,
        catalogue(crane_module(3).units()),
        "the resource is the catalogue, generated from descriptors"
    );
}
