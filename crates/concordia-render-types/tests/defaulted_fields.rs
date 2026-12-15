//! M21 21.46 (ADR-0481): every render component builds the same value through reflection (a
//! merge patch, a script's dynamic value) as through serde when an optional field is left out,
//! so a defaulted asset reference (`Environment.map`) round-trips instead of becoming `""`.

use concordia_reflect::{DynamicValue, Shape, TypeRegistry, example_json};
use serde_json::Value;

/// The registry's static struct types whose example value serde accepts, by name.
fn components() -> (TypeRegistry, Vec<&'static str>) {
    let mut registry = TypeRegistry::new();
    concordia_render_types::register_components(&mut registry).unwrap();
    let names = registry
        .names()
        .filter(|name| {
            let r = registry.get_by_name(name).unwrap();
            !r.is_dynamic()
                && matches!(r.info().shape, Shape::Struct { .. })
                && r.from_json(example_json(r.info())).is_ok()
        })
        .collect();
    (registry, names)
}

/// `json` built through serde, then through a dynamic value read back by serde.
fn both_ways(registry: &TypeRegistry, name: &str, json: Value) -> (Value, Result<Value, String>) {
    let r = registry.get_by_name(name).unwrap();
    let by_serde = r.from_json(json.clone()).unwrap().to_json().unwrap();
    let by_reflection = DynamicValue::from_json(r.info(), json)
        .map_err(|e| e.to_string())
        .and_then(|v| serde_json::to_value(&v).map_err(|e| e.to_string()))
        .and_then(|v| r.from_json(v).map_err(|e| e.to_string()))
        .and_then(|v| v.to_json().map_err(|e| e.to_string()));
    (by_serde, by_reflection)
}

#[test]
fn leaving_out_any_optional_field_builds_what_serde_builds() {
    let (registry, names) = components();
    assert!(names.contains(&"Environment"), "{names:?}");
    let mut checked = 0;
    for name in names {
        let r = registry.get_by_name(name).unwrap();
        let Shape::Struct { fields, .. } = &r.info().shape else {
            continue;
        };
        let full = r
            .from_json(example_json(r.info()))
            .unwrap()
            .to_json()
            .unwrap();
        for field in fields.iter().filter(|f| f.optional) {
            let mut json = full.clone();
            if let Some(object) = json.as_object_mut() {
                object.remove(field.name);
            }
            let (by_serde, by_reflection) = both_ways(&registry, name, json);
            assert_eq!(
                by_reflection.as_ref(),
                Ok(&by_serde),
                "{name}.{} left out",
                field.name
            );
            checked += 1;
        }
    }
    assert!(checked > 10, "only {checked} fields checked");
}

#[test]
fn an_imported_sky_environment_takes_a_one_field_merge_patch() {
    let (registry, _) = components();
    let sky = concordia_render_types::Environment::of_sky(
        "asset:01900000-0000-7000-8000-000000000000#material/sky"
            .parse()
            .unwrap(),
        1.0,
        true,
    );
    let mut stored = serde_json::to_value(&sky).unwrap();
    assert!(stored.get("map").is_none(), "{stored}");
    concordia_core::patch::merge_patch(&mut stored, &serde_json::json!({"skybox": false}));
    let (by_serde, by_reflection) = both_ways(&registry, "Environment", stored);
    assert_eq!(by_reflection, Ok(by_serde.clone()));
    assert_eq!(by_serde["skybox"], false);
    assert!(by_serde.get("map").is_none(), "still the sky's: {by_serde}");
}
