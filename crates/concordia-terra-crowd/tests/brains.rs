//! Crowd agents driven by `concordia-ai`'s behavior trees: one brain to a group, and agents that
//! keep a brain of their own (M7 7.7).

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{Level, Rig, idle};
use concordia_ai::{
    AiConfig, BbType, BbValue, BehaviorTree, Blackboard, Brain, NodeKind, Spec, TaskKind, Trees,
    add_ai_processors, insert_ai_resources,
};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_core::rng::SimRng;
use concordia_nav::{CrowdGroup, CrowdMember, CrowdMind};
use concordia_reflect::TypeRegistry;
use concordia_terra_sim::{Template, TemplateLibrary};
use serde_json::json;

/// Goes to `to`, notes `done`, then waits for good.
fn march(to: Vec3) -> BehaviorTree {
    let task = |kind| Spec::new(NodeKind::Task(kind));
    let set = |key: &str, value| {
        task(TaskKind::SetBlackboard {
            key: key.into(),
            value,
        })
    };
    let go = task(TaskKind::MoveTo {
        key: "goal".into(),
        follow: false,
        pace: Default::default(),
    });
    let steps = vec![
        set("goal", BbValue::Vec3(to.to_array())),
        go,
        set("done", BbValue::Bool(true)),
        task(TaskKind::Wait { seconds: 1e6 }),
    ];
    let keys = BTreeMap::from([
        ("goal".to_owned(), BbType::Vec3),
        ("done".to_owned(), BbType::Bool),
    ]);
    BehaviorTree::build(keys, Spec::new(NodeKind::Sequence).children(steps)).unwrap()
}

fn done(rig: &Rig, id: EntityId) -> bool {
    let bb = rig.world.get::<Blackboard>(id).unwrap();
    bb.get("done") == Some(&BbValue::Bool(true))
}

#[test]
fn behavior_from_runtime_ai_drives_terra_agents() {
    // 50 agents share the "captain" mind; one more has a brain of its own and goes elsewhere.
    let mut level = Level::floor(25.0, 12.0);
    let mut registry = TypeRegistry::new();
    concordia_terra::register_component::<Brain>(&mut registry).unwrap();
    let brain = [("ai.Brain", json!({ "tree": "march" }))];
    let captain = Template::new("captain", "Leads a group.", brain)
        .compile(&registry)
        .unwrap();
    let library = BTreeMap::from([("captain".to_owned(), Arc::new(captain))]);
    level
        .world
        .insert_resource(TemplateLibrary(Arc::new(library)));
    let mind = CrowdMind {
        template: "captain".into(),
        group_size: 100,
    };
    let crowd: Vec<EntityId> = (0..50)
        .map(|i| {
            let at = Vec3::new(-20.0 + (i % 10) as f32, 0.0, (i / 10) as f32);
            let id = level.crowd_agent(at, idle());
            level.world.insert(id, mind.clone()).unwrap();
            id
        })
        .collect();
    let hero = level.crowd_agent(Vec3::new(-15.0, 0.0, -8.0), idle());
    let tree = "hero".to_owned();
    level.world.insert(hero, Brain { tree }).unwrap();
    level.world.insert_resource(SimRng::new(3));
    level.world.insert_resource(Trees::from_trees([
        ("march".to_owned(), march(Vec3::new(15.0, 0.0, 2.0))),
        ("hero".to_owned(), march(Vec3::new(-15.0, 0.0, 8.0))),
    ]));
    insert_ai_resources(&mut level.world);
    let mut rig = Rig::with(level, 3, |schedule| {
        add_ai_processors(schedule, AiConfig::default());
    });
    rig.step(20);
    let brains: Vec<EntityId> = {
        let mut out = Vec::new();
        let mut query = rig.world.query::<&Brain>().unwrap();
        query.for_each(&mut rig.world, |id, _| out.push(id));
        out
    };
    assert_eq!(brains.len(), 2, "one for the 50, one for the hero");
    let group = rig.world.get::<CrowdMember>(crowd[0]).unwrap().group;
    assert!(brains.contains(&group) && brains.contains(&hero));
    assert!(!done(&rig, group));
    rig.step(1200);
    assert!(done(&rig, group), "the group's brain heard it arrive");
    assert!(done(&rig, hero));
    for id in &crowd {
        assert!(rig.pos(*id).x > 5.0, "{}", rig.pos(*id));
    }
    assert!(rig.pos(hero).distance(Vec3::new(-15.0, 0.2, 8.0)) < 0.5);
    assert_eq!(rig.world.get::<CrowdGroup>(group).unwrap().members, 50);
}
