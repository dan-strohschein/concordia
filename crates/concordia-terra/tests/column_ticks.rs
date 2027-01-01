//! Per-column change ticks (M22 22.2a): writes mark only the columns they touch, answers are
//! conservative, and ticks never feed hashes. Plus presentation-only runtime-described types.

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_reflect::{DynamicValue, Reflect, TypeInfo, TypeRegistry};
use concordia_terra::{
    Phase, Schedule, SimLoop, SystemCtx, View, World, processor, register_dynamic_component,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Hp {
    value: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Speed {
    value: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Extra {
    value: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Team {
    id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Reflect, Serialize, Deserialize)]
#[reflect(default)]
struct Glow {
    level: f32,
}

fn world_with(n: usize) -> (World, Vec<EntityId>) {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(7);
    let mut out = Vec::new();
    for i in 0..n {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, Hp { value: i as f32 }).unwrap();
        world.insert(id, Speed { value: 1.0 }).unwrap();
        out.push(id);
    }
    (world, out)
}

/// A runtime-described copy of `T` named `name`, optionally presentation-only.
fn dynamic_type<T: Reflect>(name: &str, presentation: bool) -> &'static TypeInfo {
    let mut desc = T::type_info().to_desc();
    desc.name = name.to_owned();
    desc.presentation = presentation;
    let mut registry = TypeRegistry::new();
    register_dynamic_component(&mut registry, &desc).unwrap()
}

#[test]
fn a_mutable_query_marks_only_the_columns_it_writes() {
    let (mut world, ids) = world_with(3);
    let t = world.change_tick();
    world
        .query::<(&mut Hp, &Speed)>()
        .unwrap()
        .for_each(&mut world, |_, (hp, _)| hp.value += 1.0);
    for &id in &ids {
        assert!(world.component_changed_since(id, "Hp", t));
        assert!(!world.component_changed_since(id, "Speed", t));
    }
    // The per-entity view still counts every visited entity as changed.
    assert_eq!(world.changes_since(t).unwrap().changed, {
        let mut sorted = ids.clone();
        sorted.sort();
        sorted
    });
}

#[test]
fn a_read_only_query_marks_nothing() {
    let (mut world, ids) = world_with(2);
    let t = world.change_tick();
    world
        .query::<&Hp>()
        .unwrap()
        .for_each(&mut world, |_, _| {});
    assert_eq!(world.change_tick(), t);
    assert!(!world.component_changed_since(ids[0], "Hp", t));
}

#[test]
fn get_mut_and_insert_mark_their_component() {
    let (mut world, ids) = world_with(2);
    let t = world.change_tick();
    world.get_mut::<Hp>(ids[0]).unwrap().value = 9.0;
    assert!(world.component_changed_since(ids[0], "Hp", t));
    let t2 = world.change_tick();
    world.insert(ids[1], Speed { value: 3.0 }).unwrap();
    assert!(world.component_changed_since(ids[1], "Speed", t2));
    let tick = world.component_change_tick(ids[1], "Speed").unwrap();
    assert!(tick > t2 && tick <= world.change_tick());
}

#[test]
fn moving_archetypes_never_hides_an_earlier_write() {
    let (mut world, ids) = world_with(2);
    let t = world.change_tick();
    world
        .query::<&mut Hp>()
        .unwrap()
        .for_each(&mut world, |_, hp| hp.value += 1.0);
    // Moves ids[0] to an archetype whose Hp column was never written.
    world.insert(ids[0], Extra { value: 1 }).unwrap();
    assert!(world.component_changed_since(ids[0], "Hp", t));
    assert!(world.component_changed_since(ids[0], "Extra", t));
}

#[test]
fn processor_writes_count_as_changes() {
    let (mut world, ids) = world_with(4);
    let mut schedule = Schedule::new();
    schedule.add_processor(processor("heal", Phase::PostPhysics).writes::<Hp>().run(
        |view: &mut View<'_>, _: &SystemCtx<'_>| {
            view.query::<&mut Hp>()
                .unwrap()
                .for_each(|_, hp| hp.value += 1.0);
        },
    ));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let t = world.change_tick();
    let jobs = JobSystem::new(std::num::NonZeroUsize::new(2).unwrap()).unwrap();
    sim.step(&mut world, &jobs, 1);
    for &id in &ids {
        assert!(world.component_changed_since(id, "Hp", t));
    }
}

#[test]
fn dynamic_writes_mark_their_column() {
    let info = dynamic_type::<Hp>("ScriptHp", false);
    let (mut world, ids) = world_with(1);
    world
        .insert_dynamic(
            ids[0],
            DynamicValue::from_json(info, json!({"value": 1.0})).unwrap(),
        )
        .unwrap();
    let t = world.change_tick();
    assert!(!world.component_changed_since(ids[0], "ScriptHp", t));
    world
        .insert_dynamic(
            ids[0],
            DynamicValue::from_json(info, json!({"value": 2.0})).unwrap(),
        )
        .unwrap();
    assert!(world.component_changed_since(ids[0], "ScriptHp", t));
}

#[test]
fn dead_entities_and_removed_components_count_as_changed() {
    let (mut world, ids) = world_with(2);
    let t = world.change_tick();
    world.remove::<Hp>(ids[0]).unwrap();
    assert_eq!(world.component_change_tick(ids[0], "Hp"), None);
    assert!(world.component_changed_since(ids[0], "Hp", t));
    world.despawn(ids[1]).unwrap();
    assert_eq!(world.component_change_tick(ids[1], "Hp"), None);
    assert!(world.component_changed_since(ids[1], "Hp", t));
    assert!(world.component_changed_since(ids[1], "NoSuchComponent", t));
}

#[test]
fn shared_components_follow_value_changes() {
    let (mut world, ids) = world_with(2);
    world.register_shared::<Team>().unwrap();
    for &id in &ids {
        world.insert(id, Team { id: 1 }).unwrap();
    }
    let t = world.change_tick();
    assert!(!world.component_changed_since(ids[0], "Team", t));
    world.insert(ids[0], Team { id: 2 }).unwrap();
    assert!(world.component_changed_since(ids[0], "Team", t));
    assert!(world.component_change_tick(ids[1], "Team").is_some());
}

#[test]
fn change_ticks_never_feed_the_hash() {
    let (mut a, ids) = world_with(3);
    let mut b = a.clone();
    for _ in 0..5 {
        a.query::<&mut Hp>()
            .unwrap()
            .for_each(&mut a, |_, hp| hp.value += 0.0);
        let _ = a.get_mut::<Speed>(ids[1]).unwrap();
    }
    b.insert(ids[2], Speed { value: 1.0 }).unwrap();
    assert_ne!(a.change_tick(), b.change_tick());
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn dynamic_presentation_types_are_noted_and_never_hashed() {
    let glow = dynamic_type::<Glow>("ScriptGlow", true);
    let plain = dynamic_type::<Glow>("ScriptPlainGlow", false);
    let (mut world, ids) = world_with(1);
    let before = world.state_hash();
    world
        .insert_dynamic(
            ids[0],
            DynamicValue::from_json(glow, json!({"level": 1.0})).unwrap(),
        )
        .unwrap();
    assert!(world.is_presentation("ScriptGlow"));
    assert_eq!(world.state_hash(), before);
    world
        .insert_dynamic(
            ids[0],
            DynamicValue::from_json(plain, json!({"level": 1.0})).unwrap(),
        )
        .unwrap();
    assert!(!world.is_presentation("ScriptPlainGlow"));
    assert_ne!(world.state_hash(), before);
}

#[test]
fn note_presentation_type_ignores_simulation_types() {
    let mut world = World::new();
    world.note_presentation_type(Hp::type_info());
    assert!(!world.is_presentation("Hp"));
    world.note_presentation_type(dynamic_type::<Glow>("NotedGlow", true));
    assert!(world.is_presentation("NotedGlow"));
}

#[test]
fn simulation_processors_cannot_write_dynamic_presentation_types() {
    let glow = dynamic_type::<Glow>("SimGlow", true);
    let (mut world, ids) = world_with(1);
    world
        .insert_dynamic(
            ids[0],
            DynamicValue::from_json(glow, json!({"level": 1.0})).unwrap(),
        )
        .unwrap();
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("brighten", Phase::PostPhysics)
            .writes_named("SimGlow")
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    assert!(SimLoop::new(TickRate::HZ_60, schedule, &mut world).is_err());
}

#[test]
fn entities_named_finds_rust_and_dynamic_components() {
    let info = dynamic_type::<Extra>("ScriptExtra", false);
    let (mut world, ids) = world_with(3);
    world
        .insert_dynamic(
            ids[1],
            DynamicValue::from_json(info, json!({"value": 4})).unwrap(),
        )
        .unwrap();
    let mut hp: Vec<EntityId> = world.entities_named("Hp").collect();
    hp.sort();
    let mut all = ids.clone();
    all.sort();
    assert_eq!(hp, all);
    assert_eq!(
        world.entities_named("ScriptExtra").collect::<Vec<_>>(),
        vec![ids[1]]
    );
    assert_eq!(world.entities_named("Missing").count(), 0);
}

/// A reader following one component is told apart a write to it alone, to what else it reads,
/// and to nothing it reads (M7 7.7).
#[test]
fn a_reader_is_told_what_was_only_written() {
    use concordia_terra::Inputs;
    let (mut world, ids) = world_with(3);
    world.insert(ids[1], Extra { value: 1 }).unwrap();
    world.insert(ids[2], Speed { value: 1.0 }).unwrap();
    let inputs = Inputs {
        read: &["Extra"],
        entangled: &["Extra"],
    };
    let since = world.change_tick();
    world
        .query::<&mut Speed>()
        .unwrap()
        .for_each(&mut world, |_, s| s.value = 2.0);
    let quiet = world.changes_for::<Hp>(since, inputs).unwrap();
    assert!(
        quiet.changed.is_empty() && quiet.written.is_empty(),
        "{quiet:?}"
    );
    world
        .query::<&mut Hp>()
        .unwrap()
        .for_each(&mut world, |_, h| h.value += 10.0);
    let moved = world.changes_for::<Hp>(since, inputs).unwrap();
    assert_eq!(moved.changed, [ids[1]], "Extra decides what its Hp means");
    assert_eq!(
        moved.written.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [ids[0], ids[2]]
    );
    assert_eq!(moved.written[1].1.value, 12.0, "the value now");
    world.get_mut::<Hp>(ids[0]).unwrap().value = 0.0;
    let one = world.changes_for::<Hp>(since, inputs).unwrap();
    assert_eq!(
        one.changed,
        [ids[0], ids[1]],
        "a write to one entity is a whole change"
    );
    world.despawn(ids[0]).unwrap();
    assert_eq!(
        world.changes_for::<Hp>(since, inputs).unwrap().despawned,
        [ids[0]]
    );
}

/// A scheduled processor marks only the columns its queries write, as a world query does (M7
/// 7.0d): a crowd's movers must not look like they changed its meshes.
#[test]
fn a_processor_marks_only_what_it_writes() {
    let (mut world, ids) = world_with(2);
    let mut schedule = Schedule::new();
    let speed_up = processor("speed_up", Phase::PostPhysics);
    schedule.add_processor(speed_up.reads::<Hp>().writes::<Speed>().run(
        |view: &mut View<'_>, _: &SystemCtx<'_>| {
            let query = view.query::<(&Hp, &mut Speed)>().unwrap();
            query.for_each(|_, (_, s)| s.value += 1.0);
        },
    ));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(std::num::NonZeroUsize::new(2).unwrap()).unwrap();
    let before = world.change_tick();
    sim.step(&mut world, &jobs, 1);
    let tick = |name| world.component_change_tick(ids[0], name).unwrap();
    assert!(tick("Speed") > before, "written");
    assert!(tick("Hp") <= before, "only read");
}
