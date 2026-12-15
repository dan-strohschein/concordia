//! M21 21.46 (ADR-0481): a batch of runtime-described types registers in any declaration
//! order, a cycle is a clear error, a failed batch is put back, and serde field defaults are the
//! reflected fields' defaults.

use concordia_reflect::{
    DynamicValue, Reflect, RegistryError, TypeDesc, TypeRegistry, dependency_order,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A struct type named `name` whose fields name the types in `refs`, field by field.
fn refers(name: &str, refs: &[&str]) -> TypeDesc {
    let fields: Vec<Value> = refs
        .iter()
        .enumerate()
        .map(|(i, r)| json!({"name": format!("f{i}"), "ty": {"Named": r}}))
        .collect();
    serde_json::from_value(json!({
        "name": name,
        "shape": {"Struct": {"fields": fields, "deny_unknown": true}},
    }))
    .unwrap()
}

/// A type naming another inside a list: `Vec<other>`.
fn lists(name: &str, other: &str) -> TypeDesc {
    serde_json::from_value(json!({
        "name": name,
        "shape": {"Struct": {"fields": [
            {"name": "items", "ty": {"Structural": {"List": {"Named": other}}}},
        ], "deny_unknown": true}},
    }))
    .unwrap()
}

fn names(descs: &[&TypeDesc]) -> Vec<String> {
    descs.iter().map(|d| d.name.clone()).collect()
}

#[test]
fn types_naming_later_ones_are_ordered_after_them() {
    // The reference port's shape: an action naming one declared after it, through a list too.
    let action = refers("sc.SkillTreeAction", &["sc.LoomAction", "f32"]);
    let tree = lists("sc.SkillTree", "sc.SkillTreeAction");
    let loom = refers("sc.LoomAction", &["String"]);
    let free = refers("sc.Free", &["u32"]);
    let batch = [&tree, &action, &free, &loom];
    let ordered = dependency_order(&batch).unwrap();
    assert_eq!(
        names(&ordered),
        [
            "sc.Free",
            "sc.LoomAction",
            "sc.SkillTreeAction",
            "sc.SkillTree"
        ],
        "each after what it names; ties keep declaration order"
    );
    let mut reg = TypeRegistry::new();
    for desc in &ordered {
        reg.register_dynamic(desc).unwrap();
    }
    let tree = reg
        .from_json(
            "sc.SkillTree",
            json!({"items": [{"f0": {"f0": "weave"}, "f1": 2.0}]}),
        )
        .unwrap();
    assert_eq!(tree.to_json().unwrap()["items"][0]["f0"]["f0"], "weave");

    // Declared order alone fails, as before: the order is what fixes it.
    let mut fresh = TypeRegistry::new();
    let err = fresh.register_dynamic(&action).unwrap_err();
    assert!(err.to_string().contains("\"sc.LoomAction\""), "{err}");
}

#[test]
fn a_type_missing_from_the_batch_still_fails_by_name() {
    let uses = refers("sc.Uses", &["sc.Missing"]);
    let ordered = dependency_order(&[&uses]).unwrap();
    let mut reg = TypeRegistry::new();
    let err = reg.register_dynamic(ordered[0]).unwrap_err();
    assert!(
        matches!(&err, RegistryError::UnknownType { name, referenced_by } if name == "sc.Missing" && referenced_by == "sc.Uses"),
        "{err:?}"
    );
}

#[test]
fn cycles_are_named_errors() {
    let a = refers("sc.A", &["sc.B"]);
    let b = lists("sc.B", "sc.A");
    let c = refers("sc.C", &[]);
    let err = dependency_order(&[&c, &a, &b]).unwrap_err();
    assert_eq!(
        err,
        RegistryError::Cycle {
            cycle: vec!["sc.A".into(), "sc.B".into(), "sc.A".into()]
        }
    );
    let message = err.to_string();
    assert!(message.contains("sc.A -> sc.B -> sc.A"), "{message}");
    assert!(message.contains("EntityId"), "the remedy: {message}");

    let node = lists("sc.Node", "sc.Node");
    assert_eq!(
        dependency_order(&[&node]).unwrap_err(),
        RegistryError::Cycle {
            cycle: vec!["sc.Node".into(), "sc.Node".into()]
        },
        "a type naming itself"
    );
}

#[test]
fn a_restored_snapshot_unregisters_new_types_and_brings_back_old_versions() {
    let mut reg = TypeRegistry::new();
    let v1 = refers("sc.Kept", &["f32"]);
    reg.register_dynamic(&v1).unwrap();
    let before = reg.get_by_name("sc.Kept").unwrap().info();
    let snapshot = reg.dynamic_snapshot(["sc.Kept", "sc.New", "Vec3"]);

    let v2 = refers("sc.Kept", &["f32", "u32"]);
    reg.register_dynamic(&v2).unwrap();
    reg.register_dynamic(&refers("sc.New", &[])).unwrap();
    assert!(!std::ptr::eq(
        reg.get_by_name("sc.Kept").unwrap().info(),
        before
    ));

    reg.restore_dynamic(snapshot);
    assert!(reg.get_by_name("sc.New").is_none(), "a new name goes");
    assert!(
        std::ptr::eq(reg.get_by_name("sc.Kept").unwrap().info(), before),
        "a known name gets its exact earlier version back"
    );
    assert!(
        !reg.schema_index().to_string().contains("sc.New"),
        "nothing stale is listed"
    );
    // It registers again afterwards.
    reg.register_dynamic(&refers("sc.New", &[])).unwrap();
    assert!(reg.get_by_name("sc.New").is_some());
}

fn black() -> String {
    "builtin:texture/black".to_owned()
}

fn is_black(s: &String) -> bool {
    *s == black()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
struct Sky {
    #[serde(default = "black", skip_serializing_if = "is_black")]
    map: String,
    #[serde(default)]
    count: u32,
    #[serde(default)]
    tint: Option<f32>,
    skybox: bool,
}

#[test]
fn serde_field_defaults_are_reflected_defaults() {
    let info = Sky::type_info();
    let field = |name: &str| {
        let concordia_reflect::Shape::Struct { fields, .. } = &info.shape else {
            panic!("a struct")
        };
        fields.iter().find(|f| f.name == name).unwrap()
    };
    assert_eq!(field("map").default.map(|d| d.get()), Some(json!(black())));
    assert_eq!(field("count").default.map(|d| d.get()), Some(json!(0)));
    assert!(
        field("tint").default.is_none(),
        "a missing Option is None already"
    );
    assert!(field("skybox").default.is_none());

    // The merge-patch round trip: serde skips `map`, the dynamic value fills it from the default.
    let sky = Sky {
        map: black(),
        count: 3,
        tint: None,
        skybox: true,
    };
    let mut stored = serde_json::to_value(&sky).unwrap();
    assert!(stored.get("map").is_none(), "{stored}");
    stored["skybox"] = json!(false);
    let built = DynamicValue::from_json(info, stored).unwrap();
    let back: Sky = serde_json::from_value(serde_json::to_value(&built).unwrap()).unwrap();
    assert_eq!(
        back,
        Sky {
            skybox: false,
            ..sky
        }
    );
}
