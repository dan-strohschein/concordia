//! Opaque components: a missing plugin's components are kept and re-emitted byte for byte
//! (M6 6.5a, ADR-0142).

mod common;

use std::collections::{BTreeMap, HashMap};

use common::{canonical_fixtures, fixture, registry};
use concordia_command::{EditOp, OpaqueTable};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_evolve_api::PluginId;
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_scene::{
    OpaqueComponent, OpaqueValue, ReadOptions, SceneError, instantiate_prefab, load_into_world,
    read_prefab, read_prefab_with, read_scene, read_scene_with, rehydrate_opaque, snapshot_world,
    write_prefab, write_scene,
};
use concordia_terra::{World, register_dynamic_component};
use serde::{Deserialize, Serialize};

fn known(ids: &[&str]) -> ReadOptions {
    ReadOptions::new(ids.iter().map(|id| PluginId::new(id).unwrap()))
}

fn plugins() -> ReadOptions {
    known(&["acme.hello", "acme.extra"])
}

fn id(text: &str) -> EntityId {
    text.parse().unwrap()
}

/// A one-entity scene with `components` (already indented for the components map).
fn one_entity(components: &str) -> String {
    format!(
        "// Concordia scene, format 1. Canonical form: `concordia fmt` rewrites this file.\n\
         Scene(\n    format: 1,\n    id: \"0193a1c2-7e40-7000-8000-0000000000e0\",\n    name: \"One\",\n    entities: [\n        Entity(\n            id: \"0193a1c2-7e40-7000-8000-0000000000e1\",\n            components: {{\n{components}            }},\n        ),\n    ],\n)\n"
    )
}

#[test]
fn scene_with_missing_plugin_components_roundtrips_byte_identical() {
    let text = fixture("opaque/plugins.scene.ron");
    let doc = read_scene_with(&text, &registry(), &plugins()).unwrap();
    let turret = &doc.entities[0];
    assert_eq!(
        turret.components.keys().collect::<Vec<_>>(),
        ["Name"],
        "registered components stay typed"
    );
    let spinner = &turret.opaque["acme.hello.Spinner"];
    assert_eq!(spinner.name(), "acme.hello.Spinner");
    assert_eq!(spinner.plugin().as_str(), "acme.hello");
    assert_eq!(
        doc.entities[1].opaque["acme.extra.Stats"].plugin().as_str(),
        "acme.extra"
    );
    assert_eq!(write_scene(&doc).unwrap(), text, "document round trip");

    let mut world = World::new();
    load_into_world(&doc, &mut world, &registry()).unwrap();
    let back = snapshot_world(&doc.meta(), &world).unwrap();
    assert_eq!(back, doc, "the world keeps the opaque entries");
    assert_eq!(write_scene(&back).unwrap(), text, "world round trip");

    let prefab = fixture("opaque/plugins.prefab.ron");
    let prefab_doc = read_prefab_with(&prefab, &registry(), &plugins()).unwrap();
    assert_eq!(
        write_prefab(&prefab_doc).unwrap(),
        prefab,
        "prefab round trip"
    );
}

#[test]
fn opaque_number_tokens_and_field_order_are_kept_verbatim() {
    let text = one_entity(
        "                \"acme.hello.Odd\": (\n                    z: 1e-7,\n                    a: 0x1F,\n                ),\n",
    );
    let doc = read_scene_with(&text, &registry(), &plugins()).unwrap();
    assert_eq!(write_scene(&doc).unwrap(), text);
}

#[test]
fn unknown_non_plugin_component_is_still_an_error() {
    let cases = [
        ("Gadgt", Some("Gadget")),
        ("acme.other.Thing", None),
        ("acme.hello", None),
        ("acme.hello.", None),
        ("acme.hellox.Thing", None),
    ];
    for (name, hint) in cases {
        let text = one_entity(&format!("                {name:?}: 1,\n"));
        let err = read_scene_with(&text, &registry(), &plugins()).unwrap_err();
        let SceneError::UnknownComponent {
            name: found,
            did_you_mean,
            line,
            ..
        } = err
        else {
            panic!("{name}: expected UnknownComponent, got {err:?}");
        };
        assert_eq!(found, name);
        assert_eq!(line, 10, "{name}");
        if let Some(hint) = hint {
            assert_eq!(did_you_mean.as_deref(), Some(hint), "{name}");
        }
    }
}

#[test]
fn the_longest_known_plugin_id_owns_a_component() {
    let text = one_entity("                \"acme.hello.extra.Thing\": 1,\n");
    let options = known(&["acme.hello", "acme.hello.extra"]);
    let doc = read_scene_with(&text, &registry(), &options).unwrap();
    let thing = &doc.entities[0].opaque["acme.hello.extra.Thing"];
    assert_eq!(thing.plugin().as_str(), "acme.hello.extra");
}

#[test]
fn no_known_plugins_reader_is_unchanged() {
    let reg = registry();
    let none = ReadOptions::default();
    assert!(none.known_plugins().next().is_none());
    for (name, text) in canonical_fixtures() {
        let old = read_scene(&text, &reg).unwrap();
        let new = read_scene_with(&text, &reg, &none).unwrap();
        assert_eq!(new, old, "{name}");
        assert!(new.entities.iter().all(|e| e.opaque.is_empty()), "{name}");
        assert_eq!(write_scene(&new).unwrap(), text, "{name}");
    }
    let prefab = fixture("crates.prefab.ron");
    let new = read_prefab_with(&prefab, &reg, &none).unwrap();
    assert_eq!(new, read_prefab(&prefab, &reg).unwrap());
    assert_eq!(write_prefab(&new).unwrap(), prefab);

    let plugin_scene = fixture("opaque/plugins.scene.ron");
    let old = read_scene(&plugin_scene, &reg).unwrap_err();
    let new = read_scene_with(&plugin_scene, &reg, &none).unwrap_err();
    assert_eq!(
        new, old,
        "without known plugins, plugin components are unknown"
    );
    assert!(
        matches!(new, SceneError::UnknownComponent { .. }),
        "{new:?}"
    );

    let mut world = World::new();
    load_into_world(
        &read_scene(&fixture("gadget.scene.ron"), &reg).unwrap(),
        &mut world,
        &reg,
    )
    .unwrap();
    assert!(
        world.resource::<OpaqueTable>().is_none(),
        "no opaque entries, no side table"
    );
}

/// The shape a plugin registers for `acme.hello.Speed` once it is enabled again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct Speed {
    rate: f32,
    tags: Vec<String>,
}

fn registry_with_speed() -> TypeRegistry {
    let mut reg = registry();
    let mut desc = Speed::type_info().to_desc();
    desc.name = "acme.hello.Speed".into();
    register_dynamic_component(&mut reg, &desc).unwrap();
    reg
}

#[test]
fn reenabled_plugin_component_becomes_typed_again() {
    let text = one_entity(
        "                \"acme.hello.Note\": \"kept\",\n                \"acme.hello.Speed\": (\n                    rate: 2.5,\n                    tags: [\n                        \"a\",\n                    ],\n                ),\n",
    );
    let disabled = read_scene_with(&text, &registry(), &plugins()).unwrap();
    assert!(disabled.entities[0].opaque.contains_key("acme.hello.Speed"));
    assert_eq!(write_scene(&disabled).unwrap(), text);

    let reg = registry_with_speed();
    let enabled = read_scene_with(&text, &reg, &plugins()).unwrap();
    let entity = &enabled.entities[0];
    assert!(
        entity.components.contains_key("acme.hello.Speed"),
        "a registered type wins over the opaque path"
    );
    assert!(!entity.opaque.contains_key("acme.hello.Speed"));
    assert!(entity.opaque.contains_key("acme.hello.Note"));
    assert_eq!(
        entity.components["acme.hello.Speed"].to_json().unwrap(),
        serde_json::json!({"rate": 2.5, "tags": ["a"]})
    );
    assert_eq!(
        write_scene(&enabled).unwrap(),
        text,
        "typed and opaque merge sorted"
    );

    let bad = text.replace("rate: 2.5", "rate: \"fast\"");
    let err = read_scene_with(&bad, &reg, &plugins()).unwrap_err();
    assert!(
        matches!(&err, SceneError::InvalidValue { component, .. } if component == "acme.hello.Speed"),
        "the value is validated before it becomes typed: {err:?}"
    );
}

/// One entity with an opaque-or-typed `acme.hello.Speed` and an opaque `acme.hello.Note`.
fn speed_and_note() -> String {
    one_entity(
        "                \"acme.hello.Note\": \"kept\",\n                \"acme.hello.Speed\": (\n                    rate: 2.5,\n                    tags: [\n                        \"a\",\n                    ],\n                ),\n",
    )
}

#[test]
fn a_component_both_typed_and_opaque_is_a_write_error() {
    let text = speed_and_note();
    let disabled = read_scene_with(&text, &registry(), &plugins()).unwrap();
    let mut both = read_scene_with(&text, &registry_with_speed(), &plugins()).unwrap();
    both.entities[0].opaque = disabled.entities[0].opaque.clone();
    let err = write_scene(&both).unwrap_err();
    assert!(
        matches!(&err, SceneError::InvalidOpaque { component, .. } if component == "acme.hello.Speed"),
        "an error, not a panic or a silent pick: {err:?}"
    );
}

#[test]
fn opaque_values_of_an_active_plugin_become_typed_in_the_world() {
    let text = speed_and_note();
    let doc = read_scene_with(&text, &registry(), &plugins()).unwrap();
    let mut world = World::new();
    load_into_world(&doc, &mut world, &registry()).unwrap();
    let reg = registry_with_speed();
    let entity = id("0193a1c2-7e40-7000-8000-0000000000e1");

    let inactive = plugins().with_inactive([PluginId::new("acme.hello").unwrap()]);
    assert!(rehydrate_opaque(&mut world, &reg, &inactive).is_empty());
    assert!(
        world.get_json(entity, "acme.hello.Speed").is_err(),
        "an inactive plugin's stay opaque"
    );

    let left = rehydrate_opaque(&mut world, &reg, &plugins());
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        world.get_json(entity, "acme.hello.Speed").unwrap(),
        serde_json::json!({"rate": 2.5, "tags": ["a"]})
    );
    let table = world.resource::<OpaqueTable>().unwrap();
    assert_eq!(
        table.of(entity).unwrap().keys().collect::<Vec<_>>(),
        ["acme.hello.Note"],
        "an unregistered type stays opaque"
    );
    let back = snapshot_world(&doc.meta(), &world).unwrap();
    assert_eq!(write_scene(&back).unwrap(), text, "the same bytes");
}

#[test]
fn an_opaque_value_that_does_not_fit_its_type_stays_opaque() {
    let text = speed_and_note().replace("rate: 2.5", "rate: \"fast\"");
    let doc = read_scene_with(&text, &registry(), &plugins()).unwrap();
    let mut world = World::new();
    load_into_world(&doc, &mut world, &registry()).unwrap();
    let left = rehydrate_opaque(&mut world, &registry_with_speed(), &plugins());
    assert!(
        matches!(left.as_slice(), [SceneError::InvalidValue { component, .. }] if component == "acme.hello.Speed"),
        "{left:?}"
    );
    let back = snapshot_world(&doc.meta(), &world).unwrap();
    assert_eq!(write_scene(&back).unwrap(), text, "kept as it was");
}

#[test]
fn prefab_opaque_components_are_copied_with_remapped_references() {
    let prefab = read_prefab_with(
        &fixture("opaque/plugins.prefab.ron"),
        &registry(),
        &plugins(),
    )
    .unwrap();
    let (root, ops) = instantiate_prefab(&prefab, &mut DeterministicIdGen::new(5)).unwrap();
    let spawned: Vec<EntityId> = ops
        .iter()
        .filter_map(|op| match op {
            EditOp::Spawn { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(spawned[0], root, "the root's spawn stays first");
    let barrel = spawned[1];
    let opaque: BTreeMap<(EntityId, String), OpaqueComponent> = ops
        .iter()
        .filter_map(|op| match op {
            EditOp::Opaque {
                id,
                component,
                value: Some(value),
            } => Some((
                (*id, component.clone()),
                serde_json::from_value(value.clone()).unwrap(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(opaque.len(), 2, "{opaque:?}");
    let spinner = &opaque[&(root, "acme.hello.Spinner".to_owned())];
    assert!(
        spinner
            .value()
            .to_ron()
            .contains(&format!("Some({:?})", barrel.to_string())),
        "the target follows the copy: {}",
        spinner.value().to_ron()
    );
    assert!(opaque.contains_key(&(barrel, "acme.hello.Tags".to_owned())));
}

#[test]
fn opaque_value_remap_mirrors_json_remap() {
    let old = id("0193a1c2-7e40-7000-8000-0000000000c1");
    let new = id("0193a1c2-7e40-7000-8000-0000000000f1");
    let mapping = HashMap::from([(old.to_string(), new)]);
    let value = OpaqueValue::Map(vec![(
        OpaqueValue::Str(old.to_string()),
        OpaqueValue::List(vec![
            OpaqueValue::Str(old.to_string()),
            OpaqueValue::Num("1".into()),
        ]),
    )]);
    let remapped = value.remap(&mapping);
    assert_eq!(
        remapped,
        OpaqueValue::Map(vec![(
            OpaqueValue::Str(old.to_string()),
            OpaqueValue::List(vec![
                OpaqueValue::Str(new.to_string()),
                OpaqueValue::Num("1".into()),
            ]),
        )]),
        "values are remapped, map keys are not (as `remap` on JSON)"
    );
}

#[test]
fn opaque_component_checks_its_name_and_value() {
    let plugin = PluginId::new("acme.hello").unwrap();
    let ok = OpaqueComponent::new(
        "acme.hello.Spin",
        plugin.clone(),
        OpaqueValue::Num("1".into()),
    );
    assert!(ok.is_ok());
    for name in ["acme.other.Spin", "acme.hello", "acme.hello."] {
        let err = OpaqueComponent::new(name, plugin.clone(), OpaqueValue::Num("1".into()));
        assert!(err.is_err(), "{name}");
    }
    let forged = OpaqueValue::Num("1),\n    evil: (".into());
    assert!(OpaqueComponent::new("acme.hello.Spin", plugin.clone(), forged).is_err());
    let json = serde_json::json!({
        "name": "acme.hello.Spin",
        "plugin": "acme.hello",
        "value": {"Ident": "not an ident!"},
    });
    assert!(serde_json::from_value::<OpaqueComponent>(json).is_err());
}

#[test]
fn opaque_json_with_an_extra_field_or_another_name_is_refused() {
    let good = serde_json::json!({
        "name": "acme.hello.Spin",
        "plugin": "acme.hello",
        "value": {"Num": "1"},
    });
    assert!(OpaqueComponent::from_json("acme.hello.Spin", good.clone()).is_ok());
    let mut extra = good.clone();
    extra["extra"] = serde_json::json!(true);
    assert!(serde_json::from_value::<OpaqueComponent>(extra).is_err());
    let err = OpaqueComponent::from_json("acme.hello.Other", good).unwrap_err();
    assert!(
        matches!(&err, SceneError::InvalidOpaque { component, .. } if component == "acme.hello.Other"),
        "{err:?}"
    );
}

#[test]
fn a_duplicate_opaque_name_is_refused() {
    let text =
        one_entity("                \"acme.hello.X\": 1,\n                \"acme.hello.X\": 2,\n");
    let err = read_scene_with(&text, &registry(), &plugins()).unwrap_err();
    assert!(
        matches!(&err, SceneError::Parse { message, line: 11, .. } if message.contains("appears twice")),
        "{err:?}"
    );
}

#[test]
fn entity_docs_that_differ_only_in_opaque_components_are_unequal() {
    let read = |value: &str| {
        let text = one_entity(&format!("                \"acme.hello.X\": {value},\n"));
        read_scene_with(&text, &registry(), &plugins()).unwrap()
    };
    assert_eq!(read("1"), read("1"));
    assert_ne!(read("1"), read("2"));
    let mut without = read("1");
    without.entities[0].opaque.clear();
    assert_ne!(without, read("1"));
}

#[test]
fn templates_refuse_plugin_components() {
    let text = "Template(\n    format: 1,\n    description: \"t\",\n    traits: {},\n    components: {\n        \"acme.hello.X\": 1,\n    },\n)\n";
    let err = concordia_scene::read_template(text, &registry()).unwrap_err();
    assert!(
        matches!(&err, SceneError::UnknownComponent { name, .. } if name == "acme.hello.X"),
        "templates read no opaque components: {err:?}"
    );
}

#[test]
fn a_registered_non_component_type_does_not_hide_a_plugin_component() {
    let mut reg = registry();
    let mut desc = Speed::type_info().to_desc();
    desc.name = "acme.hello.Speed".into();
    reg.register_dynamic(&desc).unwrap();
    let text = one_entity("                \"acme.hello.Speed\": 1,\n");
    let doc = read_scene_with(&text, &reg, &plugins()).unwrap();
    assert!(
        doc.entities[0].opaque.contains_key("acme.hello.Speed"),
        "a type that is not a component leaves the name to the missing plugin"
    );
    let err = read_scene(&text, &reg).unwrap_err();
    assert!(
        matches!(err, SceneError::UnknownComponent { .. }),
        "{err:?}"
    );
}

#[test]
fn a_one_item_unnamed_tuple_keeps_the_positional_layout() {
    // `Some(x)` and newtype variants wrap a multi-line payload at the same indent; an unnamed
    // one-item tuple puts it on its own line, as the typed writer does.
    let text = one_entity(
        "                \"acme.hello.Short\": (5),\n                \"acme.hello.Wrap\": (\n                    (\n                        a: 1,\n                    ),\n                ),\n",
    );
    let doc = read_scene_with(&text, &registry(), &plugins()).unwrap();
    assert_eq!(write_scene(&doc).unwrap(), text);
}
