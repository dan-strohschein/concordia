//! Component discovery (M1 phase 1.14): `component.add` inserts a type's default value.

mod common;

use std::sync::Arc;

use common::Harness;
use concordia_api::{ApiErrorKind, EngineModule};
use concordia_reflect::{RegistryError, TypeRegistry};
use serde_json::json;

#[test]
fn component_add_inserts_the_default_and_rejects_duplicates_and_unknown_names() {
    let mut h = Harness::new().ready();
    let id = h.spawn("Box", 0.0);

    let added = h.ok(
        "component.add",
        json!({"entity": id, "component": "Velocity"}),
    );
    let zero = json!({"linear": [0.0, 0.0, 0.0], "angular": [0.0, 0.0, 0.0]});
    assert_eq!(added["value"], zero);
    let stored = h.ok(
        "component.get",
        json!({"entity": id, "component": "Velocity"}),
    );
    assert_eq!(stored["value"], zero);

    let duplicate = h.err(
        "component.add",
        json!({"entity": id, "component": "Velocity"}),
    );
    assert_eq!(duplicate.kind, ApiErrorKind::ValueInvalid);
    assert!(
        duplicate.message.contains("already has"),
        "{}",
        duplicate.message
    );
    assert!(
        duplicate
            .data
            .suggestions
            .iter()
            .any(|s| s.contains("component.patch")),
        "{:?}",
        duplicate.data.suggestions
    );

    let unknown = h.err(
        "component.add",
        json!({"entity": id, "component": "Velocty"}),
    );
    assert_eq!(unknown.kind, ApiErrorKind::ComponentNotRegistered);
    assert!(
        unknown
            .data
            .suggestions
            .iter()
            .any(|s| s.contains("\"Velocity\"")),
        "{:?}",
        unknown.data.suggestions
    );

    // Parent has no meaningful default: the error says how to add it instead.
    let no_default = h.err(
        "component.add",
        json!({"entity": id, "component": "Parent"}),
    );
    assert_eq!(no_default.kind, ApiErrorKind::ValueInvalid);
    assert!(
        no_default
            .data
            .suggestions
            .iter()
            .any(|s| s.contains("component.set")),
        "{:?}",
        no_default.data.suggestions
    );

    // One undo step removes the added component.
    h.ok("txn.undo", json!({}));
    let gone = h.err(
        "component.get",
        json!({"entity": id, "component": "Velocity"}),
    );
    assert_eq!(gone.kind, ApiErrorKind::ValueInvalid);
}

#[test]
fn schema_index_lists_core_components_with_category_and_addability() {
    let mut h = Harness::new().ready();
    let index = h.ok("schema.get", json!({}))["schema"].clone();
    let components = index["components"].as_array().expect("components list");
    let row = |name: &str| {
        components
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing from {components:?}"))
            .clone()
    };
    assert_eq!(row("Transform")["category"], "Core");
    assert_eq!(row("Transform")["addable"], true);
    assert_eq!(row("Parent")["addable"], false);
    assert!(row("Velocity")["description"].as_str().unwrap().len() > 10);
    assert!(index["types"].as_array().unwrap().len() > components.len());
}

/// Registers the render components, as `RenderModule` does in a project.
#[derive(Debug)]
struct RenderTypes;

impl EngineModule for RenderTypes {
    fn name(&self) -> &'static str {
        "render-types"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        concordia_render_types::register_components(registry)
    }
}

/// M21 21.114 (ADR-0548): a patch or set runs the component's own validation after the merge,
/// so a Mix bloom over 1 is refused naming `intensity` (its reflect range allows 8 for the other
/// blends) instead of being stored and dropped by the renderer; Additive at 2 is accepted.
#[test]
fn component_patch_and_set_run_the_components_own_validation() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::with_config(dir, |c| c.modules = vec![Arc::new(RenderTypes)]).ready();
    let id = h.spawn("Eye", 0.0);
    h.ok(
        "component.add",
        json!({"entity": id, "component": "Camera"}),
    );
    let get = json!({"entity": id, "component": "Camera"});
    let before = h.ok("component.get", get.clone())["value"].clone();

    let patch = |p| json!({"entity": id, "component": "Camera", "patch": p});
    let bad = h.err(
        "component.patch",
        patch(json!({"bloom": {"intensity": 2.0}})),
    );
    assert_eq!(bad.kind, ApiErrorKind::ValueInvalid, "{bad:?}");
    assert!(
        bad.message.contains("intensity"),
        "names the field: {}",
        bad.message
    );
    assert_eq!(
        h.ok("component.get", get.clone())["value"],
        before,
        "unchanged"
    );

    let mut mix = before.clone();
    mix["bloom"]["intensity"] = json!(2.0);
    let set = json!({"entity": id, "component": "Camera", "value": mix});
    let bad = h.err("component.set", set);
    assert!(bad.message.contains("intensity"), "{}", bad.message);

    let additive = json!({"bloom": {"blend": "Additive", "intensity": 2.0}});
    let done = h.ok("component.patch", patch(additive));
    assert_eq!(done["value"]["bloom"]["intensity"], 2.0, "{done}");
    assert_eq!(done["value"]["bloom"]["blend"], "Additive", "{done}");
}
