//! M21 21.44: a gameplay module drives the environment lighting controls at run time, as a
//! day/night cycle does: each tick it patches the world's `Environment` (ambient light and the
//! background colour), `HeightFog` (density, sky affect, the volumetric switch) and the sun's
//! `DirectionalLight` (angular size, cascade softness, blending and splits), and the patched
//! values are what the components hold. A value of the wrong type is refused and changes nothing.

use std::sync::Arc;

use concordia_reflect::{Reflect, TypeRegistry};
use concordia_render_types::{
    AmbientSource, CascadeDistribution, DirectionalLight, Environment, HeightFog,
};
use concordia_script::conformance::Rig;
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{Module, ModuleDesc, Phase, RunCtx, describe_type, processor};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The day's clock and the entities it lights.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "day.Clock", default)]
struct Clock {
    /// Ticks run.
    ticks: u32,
    /// The entity with the environment and height fog.
    world: Option<concordia_core::id::EntityId>,
    /// The sun.
    sun: Option<concordia_core::id::EntityId>,
    /// Errors the SDK returned.
    errors: Vec<String>,
}

/// Dusk on tick 0, night on tick 1; tick 2 sends a density that is not a number.
struct Day;

impl Module for Day {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "day".into(),
            version: 1,
            components: vec![describe_type::<Clock>()],
            processors: vec![
                processor("day.cycle", Phase::PrePhysics)
                    .writes::<Clock>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut clocks: Vec<Clock> = ctx.read()?;
        for clock in &mut clocks {
            let (Some(world), Some(sun)) = (clock.world, clock.sun) else {
                continue;
            };
            let results = match clock.ticks {
                0 => vec![
                    ctx.patch(
                        world,
                        "Environment",
                        &json!({
                            "background": [0.2, 0.1, 0.05],
                            "ambient": {"source": "Color", "color": [1.0, 0.5, 0.25], "intensity": 800.0},
                        }),
                    ),
                    ctx.patch(
                        world,
                        "HeightFog",
                        &json!({"density": 0.05, "sky_affect": 0.5, "volumetric": true}),
                    ),
                    ctx.patch(
                        sun,
                        "DirectionalLight",
                        &json!({
                            "angular_radius": 0.01,
                            "shadows": {"softness": 2.0, "transition": 0.2, "distribution": {"Exponent": 2.0}},
                        }),
                    ),
                ],
                1 => vec![
                    ctx.patch(world, "Environment", &json!({"ambient": {"source": "Disabled"}})),
                    ctx.patch(world, "HeightFog", &json!({"volumetric": false})),
                ],
                2 => vec![ctx.patch(world, "HeightFog", &json!({"density": "thick"}))],
                _ => Vec::new(),
            };
            clock
                .errors
                .extend(results.into_iter().filter_map(Result::err));
            clock.ticks += 1;
        }
        ctx.write(&clocks)
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Day>()
        .load(&ModuleSource::Linked("day".into()))
        .unwrap()
}

/// A uniform white sky.
fn sky() -> Environment {
    Environment {
        map: "builtin:texture/white".parse().unwrap(),
        intensity: 1000.0,
        skybox: true,
        material: None,
        background: None,
        ambient: Default::default(),
    }
}

fn rig() -> Rig {
    let mut registry = TypeRegistry::default();
    concordia_terra_sim::register(&mut registry).unwrap();
    concordia_render_types::register_components(&mut registry).unwrap();
    Rig::with_host_in(load(), registry, 1, &[], |_| {})
}

#[test]
fn a_module_drives_the_lighting_controls_at_run_time() {
    let mut rig = rig();
    let world = rig.spawn(&[
        ("Environment", serde_json::to_value(sky()).unwrap()),
        ("HeightFog", json!({})),
    ]);
    let sun = rig.spawn(&[(
        "DirectionalLight",
        serde_json::to_value(DirectionalLight {
            shadows: Some(Default::default()),
            ..Default::default()
        })
        .unwrap(),
    )]);
    rig.spawn(&[("day.Clock", json!({"world": world, "sun": sun}))]);
    let read = |rig: &Rig, id, name: &str| rig.get(id, name).unwrap_or_else(|| panic!("{name}"));

    rig.step(1);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let env: Environment = serde_json::from_value(read(&rig, world, "Environment")).unwrap();
    assert_eq!(env.background, Some([0.2, 0.1, 0.05]));
    assert_eq!(env.ambient.source, AmbientSource::Color);
    assert_eq!(env.ambient.intensity, Some(800.0));
    let fog: HeightFog = serde_json::from_value(read(&rig, world, "HeightFog")).unwrap();
    assert_eq!(
        (fog.density, fog.sky_affect, fog.volumetric),
        (0.05, 0.5, true)
    );
    let light: DirectionalLight =
        serde_json::from_value(read(&rig, sun, "DirectionalLight")).unwrap();
    assert_eq!(light.angular_radius, 0.01);
    let shadows = light.shadows.unwrap();
    assert_eq!((shadows.softness, shadows.transition), (2.0, 0.2));
    assert_eq!(
        shadows.distribution,
        Some(CascadeDistribution::Exponent(2.0))
    );
    assert_eq!(shadows.cascades, 3, "the rest of the settings kept");

    rig.step(1);
    let env: Environment = serde_json::from_value(read(&rig, world, "Environment")).unwrap();
    assert_eq!(env.ambient.source, AmbientSource::Disabled);
    assert_eq!(
        env.ambient.color,
        [1.0, 0.5, 0.25],
        "a merge, not a replace"
    );
    let fog: HeightFog = serde_json::from_value(read(&rig, world, "HeightFog")).unwrap();
    assert!(!fog.volumetric, "volumetric fog switched off at run time");

    rig.step(1);
    let fog: HeightFog = serde_json::from_value(read(&rig, world, "HeightFog")).unwrap();
    assert_eq!(
        fog.density, 0.05,
        "a density that is not a number is refused"
    );
}
