//! Plugin components and systems run on the existing script host (M6 6.2b).

use std::sync::Arc;

use concordia_evolve_api::{Phase, Plugin, PluginId, RegisterError, Registrar};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_script::conformance::Rig;
use concordia_script::{ModuleDesc, ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{Module, RunCtx, describe_type, processor};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Which systems ran, as decimal digits in run order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.demo.Trail", default)]
struct Trail {
    /// One digit per system run.
    digits: u64,
}

/// Declares its systems out of order: the phase and `after` decide the run order.
#[derive(Default)]
struct Demo;

impl Plugin for Demo {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Trail>())?;
        r.system(
            processor("acme.demo.second", Phase::PostPhysics)
                .writes::<Trail>()
                .after("acme.demo.first")
                .build(),
        )?;
        r.system(
            processor("acme.demo.first", Phase::PostPhysics)
                .writes::<Trail>()
                .build(),
        )?;
        r.system(
            processor("acme.demo.early", Phase::PrePhysics)
                .writes::<Trail>()
                .build(),
        )
    }
}

fn desc() -> ModuleDesc {
    let id = PluginId::new("acme.demo").unwrap();
    Registrar::load(id, &Demo).unwrap().desc().module.clone()
}

/// The plugin's systems as a script module (the bodies 6.3 reaches through `ModuleV2`).
struct DemoModule;

impl Module for DemoModule {
    fn describe() -> ModuleDesc {
        desc()
    }

    fn run(processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let digit = match processor {
            "acme.demo.first" => 1,
            "acme.demo.second" => 2,
            "acme.demo.early" => 3,
            other => return Err(format!("unknown system {other}")),
        };
        let mut trails: Vec<Trail> = ctx.read()?;
        for trail in &mut trails {
            trail.digits = trail.digits * 10 + digit;
        }
        ctx.write(&trails)
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<DemoModule>()
        .load(&ModuleSource::Linked("acme.demo".into()))
        .unwrap()
}

#[test]
fn registered_components_appear_in_schema_index() {
    let mut registry = TypeRegistry::default();
    concordia_script::register_module(&mut registry, &desc()).unwrap();
    let index = registry.schema_index();
    let names: Vec<&str> = index["types"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"acme.demo.Trail"), "{names:?}");
    assert_eq!(
        registry.schema_for("acme.demo.Trail").unwrap()["properties"]["digits"]["type"],
        "integer"
    );
}

#[test]
fn systems_run_in_their_declared_phase_and_order() {
    for threads in [1, 8] {
        let mut rig = Rig::build(load, threads, &[], |_| {});
        let entity = rig.spawn(&[("acme.demo.Trail", json!({"digits": 0}))]);
        rig.step(1);
        assert_eq!(
            rig.get(entity, "acme.demo.Trail").unwrap()["digits"],
            312,
            "{threads} threads: early (PrePhysics), then first, then second"
        );
    }
}
