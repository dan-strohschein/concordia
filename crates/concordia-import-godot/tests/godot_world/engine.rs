//! Loading lowered files back through the engine's own readers.
#![allow(dead_code)]

use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{ImportPlan, ReportEntry, Severity};
use concordia_scene::{EntityDoc, SceneDoc};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::support::DEST;

/// Every engine type an imported world scene may hold.
pub fn registry() -> concordia_reflect::TypeRegistry {
    let mut reg = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut reg).unwrap();
    concordia_render_types::register_components(&mut reg).unwrap();
    concordia_api::EngineModule::register_types(
        &concordia_physics::PhysicsModule::new(Default::default()),
        &mut reg,
    )
    .unwrap();
    concordia_assets::register_types(&mut reg).unwrap();
    concordia_nav::register_types(&mut reg).unwrap();
    concordia_ui::register_types(&mut reg).unwrap();
    concordia_audio::register_types(&mut reg).unwrap();
    concordia_sparx::engine::register_types(&mut reg).unwrap();
    reg
}

/// The text of planned file `path`.
pub fn text<'p>(plan: &'p ImportPlan, path: &str) -> &'p str {
    let file = plan
        .files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| {
            let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
            panic!("no planned file {path}; files: {paths:#?}")
        });
    match &file.content {
        PlannedContent::Text(t) | PlannedContent::TextIfAbsent(t) => t,
        PlannedContent::Copy(from) => panic!("{path} is a copy of {}", from.display()),
    }
}

/// The planned files whose path ends with `suffix`, sorted.
pub fn paths_ending(plan: &ImportPlan, suffix: &str) -> Vec<String> {
    plan.files
        .iter()
        .filter(|f| f.path.ends_with(suffix))
        .map(|f| f.path.clone())
        .collect()
}

/// Scene `name` read back with every engine type registered.
pub fn read_scene(plan: &ImportPlan, name: &str) -> SceneDoc {
    let path = format!("{DEST}/scenes/{name}.scene.ron");
    concordia_scene::read_scene(text(plan, &path), &registry())
        .unwrap_or_else(|e| panic!("{path} reads back: {e}\n{}", text(plan, &path)))
}

/// The entity named `name`.
pub fn entity<'s>(scene: &'s SceneDoc, name: &str) -> &'s EntityDoc {
    scene
        .entities
        .iter()
        .find(|e| {
            e.components
                .get("Name")
                .and_then(|c| c.to_json().ok())
                .is_some_and(|v| v == json!(name))
        })
        .unwrap_or_else(|| panic!("no entity named {name}"))
}

/// Whether the entity has component `type_name`.
pub fn has(e: &EntityDoc, type_name: &str) -> bool {
    e.components.contains_key(type_name)
}

/// Component `type_name` of `e`, as its engine type.
pub fn get<T: DeserializeOwned>(e: &EntityDoc, type_name: &str) -> T {
    let json: Value = e
        .components
        .get(type_name)
        .unwrap_or_else(|| {
            let names: Vec<&String> = e.components.keys().collect();
            panic!("no {type_name}; the entity has {names:?}")
        })
        .to_json()
        .unwrap();
    serde_json::from_value(json.clone()).unwrap_or_else(|err| panic!("{type_name} {json}: {err}"))
}

/// The asset id the sidecar of planned asset `path` gets.
pub fn asset_id(plan: &ImportPlan, path: &str) -> concordia_core::id::AssetId {
    plan.files
        .iter()
        .find(|f| f.path == path)
        .and_then(|f| f.asset.as_ref())
        .unwrap_or_else(|| panic!("{path} is not a planned asset"))
        .id
}

/// The asset path an engine `AssetRef` names (`asset:<id>`), among the planned files.
pub fn path_of(plan: &ImportPlan, r: &concordia_assets::AssetRef) -> String {
    let concordia_assets::AssetRef::Asset { id, .. } = r else {
        panic!("{r:?} is not a project asset");
    };
    plan.files
        .iter()
        .find(|f| f.asset.as_ref().is_some_and(|a| a.id == *id))
        .unwrap_or_else(|| panic!("no planned asset has id {id}"))
        .path
        .clone()
}

/// Whether some entry about `object` has `feature` (or a feature starting with it, given a
/// trailing `*`) at `severity`.
pub fn reported(entries: &[ReportEntry], object: &str, feature: &str, severity: Severity) -> bool {
    entries.iter().any(|e| {
        e.source_ref.object == object
            && e.severity == severity
            && match feature.strip_suffix('*') {
                Some(prefix) => e.feature.starts_with(prefix),
                None => e.feature == feature,
            }
    })
}

/// Panics listing the entries about `object` unless one matches.
pub fn assert_reported(entries: &[ReportEntry], object: &str, feature: &str, severity: Severity) {
    if !reported(entries, object, feature, severity) {
        let about: Vec<String> = entries
            .iter()
            .filter(|e| e.source_ref.object == object)
            .map(|e| format!("{:?} {} ({})", e.severity, e.feature, e.message))
            .collect();
        panic!("no {severity:?} entry {feature} about {object}; entries: {about:#?}");
    }
}

pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-5
}
