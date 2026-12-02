//! One case per validation rule: the kind, the exact path and the suggestion (12.1).

mod support;

use concordia_rig::unit::{
    BuiltinUnits, FieldType, InputDesc, OutputDesc, PinRange, PinType, Purity, TypeBound,
    UnitCatalog, UnitDescriptor,
};
use concordia_rig::{RigDiagnostic, RigDiagnosticKind as Kind, read_rig, read_rig_with};
use support::{EXAMPLE, mannequin};

/// The example with one more entry at the start of the `section: {` map.
fn with(section: &str, name: &str, value: &str) -> String {
    let open = format!("{section}: {{");
    assert!(EXAMPLE.contains(&open), "{section}");
    EXAMPLE.replacen(&open, &format!("{open}\n    \"{name}\": {value},"), 1)
}

fn with_unit(name: &str, unit: &str) -> String {
    with("units", name, unit)
}

fn with_control(name: &str, control: &str) -> String {
    with("controls", name, control)
}

fn replace(from: &str, to: &str) -> String {
    assert!(EXAMPLE.contains(from), "{from}");
    EXAMPLE.replace(from, to)
}

fn check(text: &str, catalog: &dyn UnitCatalog) -> Vec<RigDiagnostic> {
    match read_rig_with(text, Some(&mannequin()), catalog) {
        Ok(_) => Vec::new(),
        Err(problems) => problems,
    }
}

/// A rule case: the rig text, the diagnostic it must give, and paths that must stay clean.
struct Case {
    label: &'static str,
    text: String,
    kind: Kind,
    path: &'static str,
    suggestion: Option<&'static str>,
    absent: &'static [&'static str],
}

fn case(label: &'static str, text: String, kind: Kind, path: &'static str) -> Case {
    Case {
        label,
        text,
        kind,
        path,
        suggestion: None,
        absent: &[],
    }
}

impl Case {
    fn suggesting(mut self, s: &'static str) -> Self {
        self.suggestion = Some(s);
        self
    }

    fn without(mut self, paths: &'static [&'static str]) -> Self {
        self.absent = paths;
        self
    }

    fn run(&self, catalog: &dyn UnitCatalog) {
        let found = check(&self.text, catalog);
        let d = found
            .iter()
            .find(|d| d.path == self.path && d.kind == self.kind)
            .unwrap_or_else(|| {
                panic!(
                    "{}: no {:?} at {:?} in {found:#?}",
                    self.label, self.kind, self.path
                )
            });
        if let Some(s) = self.suggestion {
            assert_eq!(d.suggestion.as_deref(), Some(s), "{}", self.label);
        }
        for path in self.absent {
            assert!(
                found.iter().all(|d| d.path != *path),
                "{}: unexpected diagnostic at {path}: {found:#?}",
                self.label
            );
        }
    }
}

#[test]
fn each_rule_reports_its_kind_path_and_fix() {
    let pole = "pole: Control(\"knee_l_pole\")";
    let cases = [
        // Names.
        case("empty name", with_control("", "Control(value: Vec3)"), Kind::InvalidName, "/controls/"),
        case("dash kept in the fix", with_control("look-at target", "Control(value: Vec3)"), Kind::InvalidName, "/controls/look-at target")
            .suggesting("rename it `look-at_target`"),
        case("slash escaped in the pointer", with_control("a/b", "Control(value: Vec3)"), Kind::InvalidName, "/controls/a~1b")
            .suggesting("rename it `a_b`"),
        // Rotation literals.
        case("short rotation", with("params", "r", "Rotation((0.0, 0.0, 0.0, 0.5))"), Kind::Range, "/params/r")
            .suggesting("normalize the quaternion (x, y, z, w)"),
        case("slightly long rotation", with("params", "r", "Rotation((0.0, 0.0, 0.0, 1.01))"), Kind::Range, "/params/r"),
        // Lists and literal ranges.
        case("too many weights", replace("weights: [0.2, 0.3, 0.5]", "weights: [0.2, 0.3, 0.4, 0.1]"), Kind::Range, "/units/head_look/LookAt/weights")
            .suggesting("give one weight per chain bone"),
        case("weight above one", replace("weights: [0.2, 0.3, 0.5]", "weights: [0.2, 0.3, 1.5]"), Kind::Range, "/units/head_look/LookAt/weights/2"),
        case("one-bone FABRIK chain", with_unit("f", "FabrikIk(chain: [\"head\"], target: Control(\"look_target\"), tolerance: 0.001, max_iterations: 10, weight: Lit(F32(1.0)))"), Kind::Range, "/units/f/FabrikIk/chain"),
        case("weight above its range", with_unit("s", "SetBone(bone: \"head\", space: Local, value: Bone(\"neck\"), weight: Lit(F32(2.0)), propagate: true)"), Kind::Range, "/units/s/SetBone/weight")
            .suggesting("use a value from 0 to 1"),
        case("stretch below one", replace("max_stretch: Lit(F32(1.0))", "max_stretch: Lit(F32(0.5))"), Kind::Range, "/units/leg_l/TwoBoneIk/max_stretch")
            .suggesting("use a value from 1 to 10"),
        case("stretch above ten", replace("max_stretch: Lit(F32(1.0))", "max_stretch: Lit(F32(50.0))"), Kind::Range, "/units/leg_l/TwoBoneIk/max_stretch"),
        // Outputs.
        case("misspelt output", with_unit("w", "GetParam(param: \"ik_weight\")").replace(pole, "pole: Out(\"w\", \"valu\")"), Kind::UnknownName, "/units/leg_l/TwoBoneIk/pole")
            .suggesting("did you mean `value`?"),
        case("output of a mutating unit", replace(pole, "pole: Out(\"foot_l_from_bone\", \"x\")"), Kind::UnknownName, "/units/leg_l/TwoBoneIk/pole")
            .suggesting("`foot_l_from_bone` is a mutating unit with no outputs; list it in an event"),
        // Kinds.
        case("parameter kind through GetParam", with_unit("w", "GetParam(param: \"ik_weight\")").replace(pole, "pole: Out(\"w\", \"value\")"), Kind::TypeMismatch, "/units/leg_l/TwoBoneIk/pole"),
        case("a bone is a transform", replace(pole, "pole: Bone(\"neck\")"), Kind::TypeMismatch, "/units/leg_l/TwoBoneIk/pole"),
        case("orientation takes no Vec3", with_unit("rc", "RotationConstraint(bone: \"head\", target: Control(\"knee_l_pole\"), weight: Lit(F32(1.0)), maintain_offset: false)"), Kind::TypeMismatch, "/units/rc/RotationConstraint/target"),
        case("the variable binds only in its bound", with_unit("sum", "Add(a: Lit(Bool(true)), b: Lit(F32(1.0)))"), Kind::TypeMismatch, "/units/sum/Add/a")
            .without(&["/units/sum/Add/b"]),
        case("bone names match exactly", replace("tip: \"foot_l\"", "tip: \"foot\""), Kind::MissingBone, "/units/leg_l/TwoBoneIk/tip"),
        // Controls.
        case("space cycle", with_control("ca", "Control(value: Vec3, space: Control(\"cb\"))").replace("controls: {", "controls: {\n    \"cb\": Control(value: Vec3, space: Control(\"ca\")),"), Kind::Cycle, "/controls/ca/space"),
        case("limits on a rotation", with_control("rot", "Control(value: Rotation, limits: (min: Rotation((0.0, 0.0, 0.0, 1.0)), max: Rotation((0.0, 0.0, 0.0, 1.0))))"), Kind::WrongControlKind, "/controls/rot/limits"),
        case("a limit of the wrong kind", with_control("lim", "Control(value: F32, limits: (min: Vec3((0.0, 0.0, 0.0)), max: F32(1.0)))"), Kind::WrongControlKind, "/controls/lim/limits/min"),
        case("initial value outside the limits", with_control("lim", "Control(value: F32, initial: F32(5.0), limits: (min: F32(0.0), max: F32(1.0)))"), Kind::Range, "/controls/lim/initial"),
        // Events.
        case("unknown unit in backward", replace("backward: [\"foot_l_from_bone\"]", "backward: [\"foot_l_from_bon\"]"), Kind::UnknownName, "/backward/0")
            .suggesting("did you mean `foot_l_from_bone`?"),
        case("pure unit in setup", with_unit("w", "GetParam(param: \"ik_weight\")").replace("setup: [\"foot_l_from_bone\"]", "setup: [\"w\"]"), Kind::PureInEvent, "/setup/0")
            .suggesting("remove it from `setup`"),
        // Cycles.
        case("a cycle is named from its smallest unit", with_unit("a", "Add(a: Out(\"b\", \"result\"), b: Lit(F32(1.0)))").replace("units: {", "units: {\n    \"b\": Mul(a: Out(\"c\", \"result\"), b: Lit(F32(2.0))),\n    \"c\": Sub(a: Out(\"a\", \"result\"), b: Lit(F32(0.5))),"), Kind::Cycle, "/units/a"),
        case("a cycle reports only the cycle", with_unit("a", "Add(a: Out(\"b\", \"result\"), b: Lit(F32(1.0)))").replace("units: {", "units: {\n    \"b\": Add(a: Out(\"a\", \"result\"), b: Out(\"a\", \"result\")),"), Kind::Cycle, "/units/a")
            .without(&["/units/b/Add/a", "/units/b/Add/b"]),
        case("no cycle through a mutating unit", with_unit("m", "SetControl(control: \"look_target\", value: Out(\"p\", \"result\"))").replace("units: {", "units: {\n    \"p\": Normalize(value: Out(\"m\", \"x\")),"), Kind::UnknownName, "/units/p/Normalize/value")
            .without(&["/units/m", "/units/p"]),
    ];
    for c in &cases {
        c.run(&BuiltinUnits);
    }
}

#[test]
fn rules_accept_their_edge_cases() {
    let valid = [
        ("limits min equal to max, initial at the bound", with_control("lim", "Control(value: F32, initial: F32(0.0), limits: (min: F32(0.0), max: F32(0.0)))")),
        ("a weight of exactly one", replace("weights: [0.2, 0.3, 0.5]", "weights: [0.0, 0.0, 1.0]")),
        ("a two-bone FABRIK chain", with_unit("f", "FabrikIk(chain: [\"neck\", \"head\"], target: Control(\"look_target\"), tolerance: 0.001, max_iterations: 10, weight: Lit(F32(1.0)))")),
        ("a rotation parameter feeds a rotation", with_unit("d", "DistributeRotation(chain: [\"neck\", \"head\"], rotation: Param(\"r\"), weights: [0.5, 0.5])").replace("params: {", "params: { \"r\": Rotation((0.0, 0.0, 0.0, 1.0)),")),
        ("a Bool control is read and written", with_unit("g", "GetControl(control: \"flag\")").replace("units: {", "units: {\n    \"s\": SetControl(control: \"flag\", value: Out(\"g\", \"value\")),").replace("controls: {", "controls: {\n    \"flag\": Control(value: Bool),")),
    ];
    for (label, text) in valid {
        let found = check(&text, &BuiltinUnits);
        assert!(found.is_empty(), "{label}: {found:#?}");
    }
}

#[test]
fn diagnostics_are_sorted_by_path() {
    let text = replace("tip: \"foot_l\"", "tip: \"fot_l\"")
        .replace("Param(\"ik_weight\")", "Param(\"nope\")")
        .replace(
            "forward: [\"leg_l\", \"head_look\"]",
            "forward: [\"leg_l\", \"leg_l\"]",
        )
        .replace("backward: [\"foot_l_from_bone\"]", "backward: [\"x\"]");
    let found = check(&text, &BuiltinUnits);
    let paths: Vec<_> = found.iter().map(|d| d.path.as_str()).collect();
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    assert!(paths.len() >= 4, "{paths:?}");
    assert_eq!(paths, sorted);
}

#[test]
fn shape_problems_stop_the_read_and_keep_their_paths() {
    // One shape problem alone is still fatal, with its own path.
    let one = replace("shape: (kind: Box,", "shap: (kind: Box,");
    let found = read_rig(&one).expect_err("an unknown field");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].path, "/controls/foot_l_ik/shap");

    let version = read_rig(&replace("version: 1", "version: 2")).expect_err("version 2");
    assert_eq!(
        (version[0].kind, version[0].path.as_str()),
        (Kind::Schema, "/version")
    );
    assert_eq!(
        version[0].suggestion.as_deref(),
        Some("use a value from 1 to 1")
    );

    // A value of the wrong type, from the text converter.
    let wrong = read_rig(&replace("size: 0.12", "size: \"big\"")).expect_err("a string size");
    assert_eq!(
        wrong[0].path, "/controls/foot_l_ik/shape/size",
        "{wrong:#?}"
    );

    // A missing field says which to add.
    let missing = read_rig(&replace(
        "Control(value: Vec3, space: World,",
        "Control(space: World,",
    ))
    .expect_err("no value");
    assert_eq!(
        missing[0].path, "/controls/look_target/value",
        "{missing:#?}"
    );
    assert_eq!(missing[0].suggestion.as_deref(), Some("add `value: ..`"));
}

#[test]
fn read_rig_validates_well_shaped_rigs() {
    let text = with_unit("w", "GetParam(param: \"ik_weight\")")
        .replace("forward: [\"leg_l\", \"head_look\"]", "forward: [\"w\"]");
    let found = read_rig(&text).expect_err("a pure unit in an event");
    assert_eq!(found[0].kind, Kind::PureInEvent);
}

/// One project unit, `crane/coupling`: a generic gain, a ranged amount, an output of either kind.
struct Crane;

impl UnitCatalog for Crane {
    fn custom(&self, name: &str) -> Option<UnitDescriptor> {
        (name == "crane/coupling").then(|| UnitDescriptor {
            name: name.into(),
            doc: "Couples two joints.".into(),
            purity: Purity::Pure,
            invertible: false,
            inputs: vec![
                InputDesc {
                    name: "gain".into(),
                    ty: FieldType::Pin {
                        ty: PinType::Var(TypeBound::Numeric),
                        range: None,
                        optional: false,
                    },
                    doc: "The gain.".into(),
                },
                InputDesc {
                    name: "amount".into(),
                    ty: FieldType::Pin {
                        ty: PinType::Is(concordia_rig::format::ControlValue::F32),
                        range: Some(PinRange { min: 0.0, max: 1.0 }),
                        optional: false,
                    },
                    doc: "How much.".into(),
                },
            ],
            outputs: vec![OutputDesc {
                name: "out".into(),
                ty: PinType::OneOf(TypeBound::Numeric),
                doc: "The coupled value.".into(),
            }],
        })
    }
}

fn coupling(name: &str, args: &str) -> String {
    with_unit(
        "c",
        &format!("Custom(unit: \"{name}\", args: {{ {args} }})"),
    )
}

#[test]
fn custom_units_are_checked_against_their_registered_descriptor() {
    let ok = "\"gain\": Lit(F32(1.0)), \"amount\": Lit(F32(0.5))";
    // An output of either kind is unchecked downstream, even with the variable bound to F32.
    let text = coupling("crane/coupling", ok).replace(
        "pole: Control(\"knee_l_pole\")",
        "pole: Out(\"c\", \"out\")",
    );
    let found = check(&text, &Crane);
    assert!(found.is_empty(), "{found:#?}");

    let cases = [
        case(
            "undeclared argument",
            coupling("crane/coupling", &format!("{ok}, \"gian\": Lit(F32(1.0))")),
            Kind::UnknownName,
            "/units/c/Custom/args/gian",
        )
        .suggesting("did you mean `gain`?")
        .without(&["/units/c/Custom/args/gain"]),
        case(
            "argument out of range",
            coupling(
                "crane/coupling",
                "\"gain\": Lit(F32(1.0)), \"amount\": Lit(F32(2.0))",
            ),
            Kind::Range,
            "/units/c/Custom/args/amount",
        ),
        case(
            "missing argument",
            coupling("crane/coupling", "\"gain\": Lit(F32(1.0))"),
            Kind::Schema,
            "/units/c/Custom/args/amount",
        )
        .suggesting("add `amount: ..`"),
        case(
            "half a name",
            coupling("crane/", ok),
            Kind::InvalidName,
            "/units/c/Custom/unit",
        ),
        case(
            "unregistered",
            coupling("crane/winch", ok),
            Kind::UnknownName,
            "/units/c/Custom/unit",
        ),
    ];
    for c in &cases {
        c.run(&Crane);
    }
}
