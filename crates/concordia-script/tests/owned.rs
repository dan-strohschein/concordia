//! A script's plain despawn takes what the entity owns (M21 21.45, ADR-0480): an entity whose
//! script despawns it (`ctx.despawn`) goes with its `OwnedBy` entities and their children in the
//! same phase, as an Unreal actor's components go with it; an unrelated entity stays. The same
//! at 1 and 8 threads.

use std::sync::Arc;

use concordia_scene::builtin::{OwnedBy, Parent};
use concordia_script::conformance::{Rig, mover_template};
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use serde_json::json;

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<conformance_guest::Conformance>()
        .load(&ModuleSource::Linked("conformance".into()))
        .expect("the conformance module is linked")
}

fn run(threads: usize) -> concordia_terra::WorldHash {
    let mut rig = Rig::build(load, threads, &[mover_template()], |_| {});
    let request = rig.spawn(&[("conf.SpawnRequest", json!({"template": "mover"}))]);
    let body = rig.spawn(&[("conf.Counter", json!({"n": 1}))]);
    let shape = rig.spawn(&[("conf.Counter", json!({"n": 2}))]);
    let other = rig.spawn(&[("conf.Counter", json!({"n": 3}))]);
    rig.world.insert(body, OwnedBy(request)).unwrap();
    rig.world.insert(shape, Parent(body)).unwrap();
    rig.step(1);
    assert!(!rig.world.contains(request), "the guest despawned itself");
    assert!(
        !rig.world.contains(body) && !rig.world.contains(shape),
        "what it owned went in the same phase"
    );
    assert!(rig.world.contains(other));
    rig.hash()
}

#[test]
fn a_scripted_despawn_takes_the_entitys_owned_entities() {
    assert_eq!(run(1), run(8));
}
