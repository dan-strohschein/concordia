//! `GroundProbe` through a `RigWorld` (12.4b, R11): the physics adapter hits a play session's
//! floor; a frame without a world never hits.

mod support;

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_core::math::Vec3;
use concordia_physics::{LayerMask, PhysicsModule, PhysicsQueries, PhysicsSettings};
use concordia_rig::format::Value;
use concordia_rig::program::{RigEvent, RigFrame, RigProgram, compile};
use concordia_rig::unit::BuiltinUnits;
use concordia_rig::world::PhysicsRigWorld;
use serde_json::json;
use support::arm::{at, rig, skeleton};

/// A play session with a static floor whose top is at y = 0.5, stepped so queries see it.
fn floor_queries(dir: &tempfile::TempDir) -> PhysicsQueries {
    let mut config = EngineConfig::new(dir.path());
    config.deterministic_ids = Some(3);
    config.threads = NonZeroUsize::MIN;
    config.journal.sync = false;
    config.modules = vec![Arc::new(PhysicsModule::new(PhysicsSettings::default()))];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let mut call = |method: &str, params: serde_json::Value| {
        engine
            .call(session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"));
    };
    call(
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    call(
        "scene.new",
        json!({"path": "scenes/p.scene.ron", "name": "P"}),
    );
    call(
        "entity.spawn",
        json!({"components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "RigidBody": {"kind": "Static"},
            "Collider": {"shape": {"Box": {"half_extents": [20.0, 0.5, 20.0]}}},
        }}),
    );
    call("sim.step", json!({"ticks": 2}));
    let play = engine.world(WorldSel::play).expect("a play world");
    play.resource::<PhysicsQueries>()
        .expect("physics queries in play")
        .clone()
}

/// A probe straight down from the `from` control, its outputs stored in controls.
fn probe_rig() -> RigProgram {
    let rig = rig(r#"controls: {
            "from": Control(value: Vec3),
            "hit": Control(value: Bool),
            "ground": Control(value: Vec3),
            "normal": Control(value: Vec3),
        },
        units: {
            "probe": GroundProbe(from: Control("from"), direction: Lit(Vec3((0.0, -1.0, 0.0))), max_distance: Lit(F32(10.0))),
            "store_hit": SetControl(control: "hit", value: Out("probe", "hit")),
            "store_ground": SetControl(control: "ground", value: Out("probe", "position")),
            "store_normal": SetControl(control: "normal", value: Out("probe", "normal")),
        },
        forward: ["store_hit", "store_ground", "store_normal"]"#);
    compile(&rig, &skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"))
}

/// The probe's (hit, position, normal) from `from`, in component space.
fn probe(program: &RigProgram, frame: &mut RigFrame, from: Vec3) -> (bool, Vec3, Vec3) {
    let slot = |name: &str| program.control(name).expect("a control");
    frame.set_control(slot("from"), Value::Vec3(from)).unwrap();
    program.evaluate(RigEvent::Forward, frame).unwrap();
    let vec3 = |v| match v {
        Some(Value::Vec3(v)) => v,
        other => panic!("{other:?}"),
    };
    let hit = matches!(frame.control(slot("hit")), Some(Value::Bool(true)));
    (
        hit,
        vec3(frame.control(slot("ground"))),
        vec3(frame.control(slot("normal"))),
    )
}

#[test]
fn ground_probe_hits_the_physics_floor_and_misses_without_physics() {
    let program = probe_rig();
    let mut frame = program.frame();

    // No world: never a hit, zero position and normal.
    let missed = probe(&program, &mut frame, Vec3::new(0.0, 3.0, 0.0));
    assert_eq!(missed, (false, Vec3::ZERO, Vec3::ZERO));

    let dir = tempfile::tempdir().unwrap();
    frame.set_rig_world(Some(Arc::new(PhysicsRigWorld::new(floor_queries(&dir)))));
    let (hit, ground, normal) = probe(&program, &mut frame, Vec3::new(1.0, 3.0, -2.0));
    assert!(hit, "the floor is 2.5 m below");
    assert!(
        ground.abs_diff_eq(Vec3::new(1.0, 0.5, -2.0), 1e-4),
        "{ground}"
    );
    assert!(normal.abs_diff_eq(Vec3::Y, 1e-4), "{normal}");

    // Component space sits 2 m up in the world: the probe casts from world y = 3 and reports
    // the floor at component y = -1.5.
    frame.set_world(at(0.0, 2.0, 0.0)).unwrap();
    let (hit, ground, _) = probe(&program, &mut frame, Vec3::new(0.0, 1.0, 0.0));
    assert!(hit);
    assert!(
        ground.abs_diff_eq(Vec3::new(0.0, -1.5, 0.0), 1e-4),
        "{ground}"
    );

    // Out of reach (10 m) misses.
    let (hit, ground, _) = probe(&program, &mut frame, Vec3::new(0.0, 20.0, 0.0));
    assert!(!hit && ground == Vec3::ZERO);

    // Layers: a mask without the floor's layer sees nothing.
    let queries = floor_queries(&tempfile::tempdir().unwrap());
    frame.set_rig_world(Some(Arc::new(
        PhysicsRigWorld::new(queries).with_layers(LayerMask(0)),
    )));
    assert!(!probe(&program, &mut frame, Vec3::new(0.0, 1.0, 0.0)).0);

    // Taking the world away again: no hit.
    frame.set_rig_world(None);
    assert!(!probe(&program, &mut frame, Vec3::new(0.0, 1.0, 0.0)).0);
}
