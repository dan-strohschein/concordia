//! Translated scripts attach through their units (M5 5.8): a script whose unit names the
//! component it became lowers to that component, with the node's exported values, node
//! references as entity ids, and a bound autoload as a named entity in every scene.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use concordia_core::id::EntityId;
use concordia_interchange::*;
use concordia_reflect::{Reflect, TypeRegistry};
use serde::{Deserialize, Serialize};
use serde_json::json;

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

/// What a translated door script became.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "test.Door", default)]
struct Door {
    speed: f64,
    label: String,
    open: bool,
    target: Option<EntityId>,
    panel: Option<EntityId>,
    state: Option<EntityId>,
}

/// An engine component a translation needs beside its own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "test.Watch", default)]
struct Watch {
    names: Vec<String>,
    every: u32,
}

/// What the `GameState` autoload became.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "test.State", default)]
struct State {
    score: i64,
}

fn registry() -> TypeRegistry {
    let mut reg = common::registry();
    concordia_terra::register_component::<Door>(&mut reg).unwrap();
    concordia_terra::register_component::<State>(&mut reg).unwrap();
    concordia_terra::register_component::<Watch>(&mut reg).unwrap();
    reg
}

fn script(unit: &str, singleton: Option<&str>, values: serde_json::Value) -> IxScriptRef {
    IxScriptRef {
        unit_id: unit.into(),
        language: IxScriptLanguage::GdScript,
        source_path: unit.into(),
        field_values: serde_json::from_value(values).unwrap(),
        singleton: singleton.map(str::to_owned),
    }
}

/// A level with a scripted door (a panel under it, a lamp beside it) and the GameState autoload.
fn level() -> IxDocument {
    let mut d = doc();
    let door = script(
        "scripts/door.gd",
        None,
        json!({
            "speed": 4.0,
            "label": "front",
            "target": {"node": "lamp"},
            "loot": {"godot": "ExtResource(\"2_loot\")"},
        }),
    );
    d.scenes.push(scene(
        "godot:level",
        vec![
            node("root", None),
            with(node("door", Some("root")), IxComponent::Script(door)),
            node("panel", Some("door")),
            with(node("lamp", Some("root")), point_light(800.0)),
        ],
    ));
    d.scripts = vec![
        script("scripts/door.gd", None, json!({})),
        script("scripts/game_state.gd", Some("GameState"), json!({})),
    ];
    d
}

fn bound(reg: &TypeRegistry, component: &str, nodes: &[(&str, &str)]) -> ScriptAttachment {
    let with: BTreeMap<String, serde_json::Value> = match component {
        "test.Door" => BTreeMap::from([
            ("test.Watch".to_owned(), json!({"names": ["open"]})),
            ("test.Missing".to_owned(), json!({})),
        ]),
        _ => BTreeMap::new(),
    };
    ScriptAttachment {
        builder: reg.get_by_name(component).map(|r| r.json_builder()),
        with: with
            .keys()
            .map(|k| (k.clone(), reg.get_by_name(k).map(|r| r.json_builder())))
            .collect(),
        binding: ScriptBinding {
            component: component.into(),
            nodes: nodes
                .iter()
                .map(|(f, p)| ((*f).to_owned(), (*p).to_owned()))
                .collect(),
            with,
        },
    }
}

fn options(reg: &TypeRegistry, door_nodes: &[(&str, &str)]) -> LowerOptions {
    let mut o = opts(DEST, Path::new("/src"));
    o.scripts = BTreeMap::from([
        (
            "scripts/door.gd".to_owned(),
            bound(reg, "test.Door", door_nodes),
        ),
        (
            "scripts/game_state.gd".to_owned(),
            bound(reg, "test.State", &[]),
        ),
    ]);
    o
}

fn entity_id(o: &LowerOptions, node: &str) -> EntityId {
    o.namespace
        .derive("entity", &format!("godot:level/{node}"))
        .unwrap()
}

fn scene_doc(plan: &ImportPlan, reg: &TypeRegistry) -> concordia_scene::SceneDoc {
    concordia_scene::read_scene(text(plan, SCENE), reg)
        .unwrap_or_else(|e| panic!("the scene reads back: {e}\n{}", text(plan, SCENE)))
}

fn named<'s>(s: &'s concordia_scene::SceneDoc, name: &str) -> &'s concordia_scene::EntityDoc {
    s.entities
        .iter()
        .find(|e| e.components.get("Name").and_then(|c| c.to_json().ok()) == Some(json!(name)))
        .unwrap_or_else(|| panic!("no entity named {name}"))
}

fn value(e: &concordia_scene::EntityDoc, component: &str) -> serde_json::Value {
    e.components
        .get(component)
        .unwrap_or_else(|| panic!("no {component}"))
        .to_json()
        .unwrap()
}

#[test]
fn bound_scripts_lower_to_their_component_with_values_and_entities() {
    let reg = registry();
    let o = options(&reg, &[("panel", "panel"), ("state", "/root/GameState")]);
    let plan = lower(&level(), &o).unwrap();
    let s = scene_doc(&plan, &reg);
    let state = named(&s, "GameState");
    assert_eq!(value(state, "test.State"), json!({"score": 0}));
    assert!(
        !state.components.contains_key("Parent"),
        "an autoload is a root"
    );
    assert_eq!(
        value(named(&s, "door"), "test.Door"),
        json!({
            "speed": 4.0,
            "label": "front",
            "open": false,
            "target": entity_id(&o, "lamp").to_string(),
            "panel": entity_id(&o, "panel").to_string(),
            "state": state.id.to_string(),
        })
    );
    assert_eq!(
        value(named(&s, "door"), "test.Watch"),
        json!({"names": ["open"], "every": 0}),
        "a component the translation needs beside its own, defaults filled"
    );
    let door = plan
        .report
        .entries
        .iter()
        .filter(|e| e.source_ref.object == "door")
        .collect::<Vec<_>>();
    assert!(
        door.iter()
            .all(|e| !(e.feature == "Script" && e.severity == Severity::NeedsAgent)),
        "an attached script is no longer work to do: {door:?}"
    );
    let loot = door
        .iter()
        .find(|e| e.feature == "Script.loot")
        .expect("the value with no engine form is reported");
    assert_eq!(loot.severity, Severity::NeedsAgent);
    assert!(loot.message.contains("test.Door"), "{}", loot.message);
    let missing = door
        .iter()
        .find(|e| e.feature == "Script.with.test.Missing")
        .expect("a component the registry lacks is reported");
    assert!(
        missing.message.contains("not registered"),
        "{}",
        missing.message
    );
    let still_work: Vec<&str> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "script" && e.severity == Severity::NeedsAgent)
        .map(|e| e.source_ref.object.as_str())
        .collect();
    assert!(
        still_work.is_empty(),
        "bound units are not reported as untranslated: {still_work:?}"
    );
    // Deterministic: a second lowering is identical.
    assert_eq!(plan, lower(&level(), &o).unwrap());
}

/// A binding whose component isn't registered, or whose node paths don't resolve or name no
/// field, is reported, never guessed: the script stays work to do.
#[test]
fn unusable_bindings_are_reported() {
    let reg = registry();
    let mut o = options(&reg, &[("panel", "nowhere"), ("missing", "panel")]);
    let plan = lower(&level(), &o).unwrap();
    let s = scene_doc(&plan, &reg);
    assert_eq!(value(named(&s, "door"), "test.Door")["panel"], json!(null));
    let features: Vec<(&str, Severity)> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.source_ref.object == "door")
        .map(|e| (e.feature.as_str(), e.severity))
        .collect();
    assert!(
        features.contains(&("Script.panel", Severity::NeedsAgent)),
        "{features:?}"
    );
    assert!(
        features.contains(&("Script.missing", Severity::NeedsAgent)),
        "{features:?}"
    );

    o.scripts.get_mut("scripts/door.gd").unwrap().builder = None;
    let plan = lower(&level(), &o).unwrap();
    let s = scene_doc(&plan, &reg);
    assert!(!named(&s, "door").components.contains_key("test.Door"));
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "door" && e.feature == "Script")
        .unwrap();
    assert_eq!(entry.severity, Severity::NeedsAgent);
    assert!(
        entry.message.contains("test.Door") && entry.message.contains("not registered"),
        "{}",
        entry.message
    );
}

/// A `with` value that isn't an object, and a bound autoload whose component isn't registered,
/// are reported, never silently defaulted or dropped.
#[test]
fn with_values_and_autoloads_that_cannot_attach_are_reported() {
    let reg = registry();
    let mut o = options(&reg, &[]);
    let door = o.scripts.get_mut("scripts/door.gd").unwrap();
    door.binding
        .with
        .insert("test.Watch".to_owned(), json!(["open"]));
    o.scripts.get_mut("scripts/game_state.gd").unwrap().builder = None;
    let plan = lower(&level(), &o).unwrap();
    let s = scene_doc(&plan, &reg);
    assert!(
        !named(&s, "door").components.contains_key("test.Watch"),
        "a value that isn't an object attaches nothing"
    );
    let watch = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "door" && e.feature == "Script.with.test.Watch")
        .expect("a with value that isn't an object is reported");
    assert_eq!(watch.severity, Severity::NeedsAgent);
    assert!(watch.message.contains("object"), "{}", watch.message);
    assert!(!named(&s, "GameState").components.contains_key("test.State"));
    let state = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "Script" && e.message.contains("GameState"))
        .expect("an autoload bound to an unregistered component is reported");
    assert_eq!(state.severity, Severity::NeedsAgent);
    assert!(
        state.message.contains("test.State") && state.message.contains("not registered"),
        "{}",
        state.message
    );
}

/// Without a binding nothing changes: the script is reported for translation and the autoload
/// adds no entity.
#[test]
fn unbound_scripts_stay_translation_work() {
    let reg = registry();
    let plan = lower(&level(), &opts(DEST, Path::new("/src"))).unwrap();
    let s = scene_doc(&plan, &reg);
    assert!(s.entities.iter().all(
        |e| e.components.get("Name").and_then(|c| c.to_json().ok()) != Some(json!("GameState"))
    ));
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == "door"
                && e.feature == "Script"
                && e.severity == Severity::NeedsAgent)
    );
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == "scripts/door.gd" && e.feature == "script"),
        "an unbound unit is still reported as work"
    );
}

/// Collision layer pairs are reported with the exact `[physics] layer_pairs` value (M5 5.8); since
/// M21 21.25 the import writes it into `concordia.toml` itself, so the entry is `Info`.
#[test]
fn layer_pairs_are_reported_with_the_value_to_set() {
    let mut d = level();
    d.physics.layer_pairs = vec![[0, 1], [1, 3]];
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "manifest:physics.layer_pairs")
        .expect("layer pairs are reported");
    assert_eq!(entry.severity, Severity::Info);
    assert!(
        entry
            .message
            .contains("[physics] layer_pairs = [[0, 1], [1, 3]]"),
        "{}",
        entry.message
    );
}

/// A door that is a body (so lowering hoists it out of its cart to the root), with a field the
/// component lacks, beside the cart's lamp.
fn hoisted_level() -> IxDocument {
    let mut d = level();
    let door = script(
        "scripts/door.gd",
        None,
        json!({"speed": 2.0, "colour": 3, "label": {"godot": "tr(\"Door\")"}}),
    );
    let body = IxComponent::RigidBody(IxBody {
        kind: IxBodyKind::Static,
        mass: None,
        linear_damping: 0.0,
        angular_damping: 0.0,
        gravity_scale: 1.0,
        ccd: false,
        lock_translation: [false; 3],
        lock_rotation: [false; 3],
        inertia: None,
    });
    d.scenes[0] = scene(
        "godot:level",
        vec![
            node("root", None),
            node("cart", Some("root")),
            with(
                with(node("door", Some("cart")), body),
                IxComponent::Script(door),
            ),
            node("panel", Some("door")),
            with(node("lamp", Some("cart")), point_light(800.0)),
        ],
    );
    d
}

/// `..` follows the source parent, even of a body lowering hoisted to the root; a value for a
/// field the component lacks, or one with no engine form, is reported, never passed through
/// (the component still attaches); and an autoload's binding
/// attaches its `with` components like a node's (M5 5.8).
#[test]
fn parent_paths_unknown_fields_and_autoload_companions() {
    let reg = registry();
    let mut o = options(&reg, &[("target", "../lamp"), ("panel", "panel")]);
    let state = o.scripts.get_mut("scripts/game_state.gd").unwrap();
    state
        .binding
        .with
        .insert("test.Watch".to_owned(), json!({"names": ["score"]}));
    state.with.insert(
        "test.Watch".to_owned(),
        reg.get_by_name("test.Watch").map(|r| r.json_builder()),
    );
    let plan = lower(&hoisted_level(), &o).unwrap();
    let s = scene_doc(&plan, &reg);
    let door = value(named(&s, "door"), "test.Door");
    assert_eq!(
        door["target"],
        json!(entity_id(&o, "lamp").to_string()),
        "`..` from the hoisted door is its cart: {door}"
    );
    assert_eq!(door["panel"], json!(entity_id(&o, "panel").to_string()));
    assert_eq!(door["speed"], json!(2.0));
    assert_eq!(
        door["label"],
        json!(""),
        "a value with no engine form keeps the default"
    );
    let label = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "door" && e.feature == "Script.label")
        .expect("a value with no engine form is reported");
    assert!(
        label.message.contains("no engine value"),
        "{}",
        label.message
    );
    let colour = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "door" && e.feature == "Script.colour")
        .expect("a value for a field the component lacks is reported");
    assert!(colour.message.contains("not a field"), "{}", colour.message);
    assert_eq!(
        value(named(&s, "GameState"), "test.Watch"),
        json!({"names": ["score"], "every": 0}),
        "the autoload's companion component attaches"
    );
}

/// Autoloads join scenes, never prefabs: a prefab instanced into a scene would otherwise bring a
/// second `GameState` with it.
#[test]
fn prefabs_get_no_autoload_entities() {
    let reg = registry();
    let o = options(&reg, &[]);
    let mut d = level();
    d.prefabs.push(IxPrefab {
        id: id("godot:crate.tscn"),
        name: "crate".into(),
        nodes: vec![node("Crate", None)],
        variant_of: None,
        overrides: Vec::new(),
        removed_components: Vec::new(),
        added_nodes: Vec::new(),
    });
    let plan = lower(&d, &o).unwrap();
    let prefab = text(&plan, "imported/level1/prefabs/crate.prefab.ron");
    assert!(prefab.contains("Crate"), "{prefab}");
    assert!(!prefab.contains("GameState"), "{prefab}");
    let s = scene_doc(&plan, &reg);
    named(&s, "GameState");
}

/// A node reference is exactly `{"node": "<non-empty id>"}`; any other object is a raw value.
#[test]
fn node_references_are_single_key_objects_with_an_id() {
    assert_eq!(
        IxScriptRef::node_ref(&json!({"node": "lamp"})),
        Some(IxId::new("lamp"))
    );
    assert_eq!(IxScriptRef::node_ref(&json!({"node": ""})), None);
    assert_eq!(
        IxScriptRef::node_ref(&json!({"node": "lamp", "godot": "x"})),
        None
    );
}

/// The severities and messages of the door script's two entries (the node's and the unit's),
/// lowered with `progress` recorded for its unit (M21 21.63).
fn door_entries(progress: Option<UnitProgress>) -> Vec<(Severity, String)> {
    let mut o = opts(DEST, Path::new("/src"));
    if let Some(p) = progress {
        o.progress.insert("scripts/door.gd".into(), p);
    }
    let plan = lower(&level(), &o).unwrap();
    let out: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| {
            (e.source_ref.object == "door" && e.feature == "Script")
                || (e.source_ref.object == "scripts/door.gd" && e.feature == "script")
        })
        .map(|e| (e.severity, e.message.clone()))
        .collect();
    assert_eq!(out.len(), 2, "{out:?}");
    out
}

fn at(status: UnitStatus, reason: Option<&str>) -> Option<UnitProgress> {
    Some(UnitProgress {
        status,
        reason: reason.map(str::to_owned),
    })
}

#[test]
fn translated_and_verified_units_are_reported_as_info() {
    for status in [UnitStatus::Translated, UnitStatus::Verified] {
        for (severity, message) in door_entries(at(status, None)) {
            assert_eq!(severity, Severity::Info, "{status:?}: {message}");
            assert!(
                message.contains(&format!("translated (unit status {status:?})")),
                "{message}"
            );
        }
    }
}

#[test]
fn excluded_units_are_reported_as_dropped_with_the_reason() {
    for (severity, message) in door_entries(at(UnitStatus::Excluded, Some("editor-only tool"))) {
        assert_eq!(severity, Severity::Dropped, "{message}");
        assert!(message.contains("editor-only tool"), "{message}");
    }
}

#[test]
fn untranslated_and_scaffolded_units_stay_translation_work() {
    for progress in [
        at(UnitStatus::Untranslated, None),
        at(UnitStatus::Scaffolded, None),
        None,
    ] {
        let entries = door_entries(progress.clone());
        assert!(
            entries.iter().all(|(s, _)| *s == Severity::NeedsAgent),
            "{progress:?}: {entries:?}"
        );
    }
}

/// A translated script with vector, colour and list fields (M21 21.72).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "test.Tell", default)]
struct Tell {
    afterburn: [f64; 2],
    tint: [f32; 4],
    offset: concordia_core::math::Vec3,
    path: Vec<[f64; 2]>,
    cells: Vec<[i32; 2]>,
    size: [f64; 2],
    speed: f64,
}

/// M21 21.72: exported vectors, colours and arrays of them (plain JSON arrays from the importer)
/// fill `[f64; N]`, `[f32; N]`, glam and `Vec<..>` fields; a value of the wrong shape is
/// reported by its field, which keeps its default, and the component still attaches.
#[test]
fn vector_values_fill_typed_fields() {
    let mut reg = registry();
    concordia_terra::register_component::<Tell>(&mut reg).unwrap();
    let mut o = opts(DEST, Path::new("/src"));
    o.scripts = BTreeMap::from([("scripts/tell.gd".to_owned(), bound(&reg, "test.Tell", &[]))]);
    let tell = script(
        "scripts/tell.gd",
        None,
        json!({
            "afterburn": [5.0, 8.0],
            "tint": [1.2, 0.5, 0.0, 1.0],
            "offset": [1.0, 2.0, 3.0],
            "path": [[0.0, 1.0], [2.0, 3.0]],
            "cells": [[1, 2], [3, 4]],
            "size": [1.0, 2.0, 3.0],
            "speed": 4.0,
        }),
    );
    let mut d = doc();
    d.scenes.push(scene(
        "godot:level",
        vec![
            node("root", None),
            with(node("teller", Some("root")), IxComponent::Script(tell)),
        ],
    ));
    d.scripts = vec![script("scripts/tell.gd", None, json!({}))];
    let plan = lower(&d, &o).unwrap();
    let s = scene_doc(&plan, &reg);
    assert_eq!(
        value(named(&s, "teller"), "test.Tell"),
        json!({
            "afterburn": [5.0, 8.0],
            "tint": [1.2f32, 0.5, 0.0, 1.0],
            "offset": [1.0, 2.0, 3.0],
            "path": [[0.0, 1.0], [2.0, 3.0]],
            "cells": [[1, 2], [3, 4]],
            "size": [0.0, 0.0],
            "speed": 4.0,
        })
    );
    let size = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "Script.size")
        .expect("a vector of the wrong length is reported");
    assert_eq!(size.severity, Severity::NeedsAgent);
    assert!(
        size.message.contains("[1.0,2.0,3.0]") && size.message.contains("doesn't fit"),
        "{}",
        size.message
    );
    assert!(
        plan.report
            .entries
            .iter()
            .all(|e| e.feature != "Script.value"),
        "the component is built without the misfit"
    );
}
