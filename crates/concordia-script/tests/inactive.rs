//! Scripts skip inactive entities (M21 21.6, ADR-0442): `Inactive` on an entity, or on an
//! ancestor, keeps its rows out of every script batch; removing it resumes them exactly.

use std::sync::Arc;

use concordia_scene::builtin::{ACTIVITY, Hidden, Inactive, Parent, propagate_activity};
use concordia_script::conformance::Rig;
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_terra::{Phase, system};
use serde_json::json;

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<conformance_guest::Conformance>()
        .load(&ModuleSource::Linked("conformance".into()))
        .expect("the conformance module is linked")
}

fn rig() -> Rig {
    Rig::build(load, 2, &[], |schedule| {
        schedule.add_in(Phase::PrePhysics, system(ACTIVITY, propagate_activity));
    })
}

fn x(rig: &Rig, id: concordia_core::id::EntityId) -> f64 {
    rig.get(id, "conf.Position").unwrap()["x"].as_f64().unwrap()
}

#[test]
fn an_inactive_entity_and_its_children_are_not_scripted_and_resume_exactly() {
    let mut rig = rig();
    let mover = |rig: &mut Rig| {
        rig.spawn(&[
            ("conf.Position", json!({"x": 0.0, "y": 0.0})),
            ("conf.Velocity", json!({"x": 60.0, "y": 0.0})),
        ])
    };
    let (parent, child, other, hidden) = (
        mover(&mut rig),
        mover(&mut rig),
        mover(&mut rig),
        mover(&mut rig),
    );
    rig.world.insert(child, Parent(parent)).unwrap();
    rig.world.insert(parent, Inactive {}).unwrap();
    rig.world.insert(hidden, Hidden {}).unwrap();
    rig.step(3);
    assert_eq!(
        (x(&rig, parent), x(&rig, child)),
        (0.0, 0.0),
        "inactive: no script runs"
    );
    assert!((x(&rig, other) - 3.0).abs() < 1e-4);
    assert!(
        (x(&rig, hidden) - 3.0).abs() < 1e-4,
        "a hidden entity's script still runs"
    );
    rig.world.remove::<Inactive>(parent).unwrap();
    rig.step(2);
    assert!(
        (x(&rig, parent) - 2.0).abs() < 1e-4,
        "resumes where it stopped"
    );
    assert!((x(&rig, child) - 2.0).abs() < 1e-4);
}

#[test]
fn toggling_replays_identically_across_thread_counts() {
    let run = |threads: usize| {
        let mut rig = Rig::build(load, threads, &[], |schedule| {
            schedule.add_in(Phase::PrePhysics, system(ACTIVITY, propagate_activity));
        });
        let ids: Vec<_> = (0..64)
            .map(|i| {
                rig.spawn(&[
                    ("conf.Position", json!({"x": 0.0, "y": 0.0})),
                    ("conf.Velocity", json!({"x": i, "y": 1.0})),
                ])
            })
            .collect();
        for tick in 0..6usize {
            for (i, id) in ids.iter().enumerate() {
                if (i + tick) % 3 == 0 {
                    rig.world.insert(*id, Inactive {}).unwrap();
                } else {
                    rig.world.remove::<Inactive>(*id).unwrap();
                }
            }
            rig.step(1);
        }
        rig.hash()
    };
    assert_eq!(run(1), run(8));
}
