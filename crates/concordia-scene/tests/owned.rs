//! Ownership (M21 21.45, ADR-0480): `OwnedBy` entities go with their owner, as an Unreal actor's
//! components do: in subtree despawns, plain despawns, the `scene.owned` sweep after any other
//! despawn, and a scene spawned as a prefab, whose hoisted bodies its root owns.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource, SceneId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_reflect::DynReflect;
use concordia_scene::builtin::{
    self, HOISTED_TAG, Name, OwnedBy, Parent, Tags, Transform, despawn_orphaned, orphaned,
    owned_by, subtree,
};
use concordia_scene::{EntityDoc, FORMAT_VERSION, PrefabDoc, SceneDoc, instantiate_prefab};
use concordia_terra::{SimLoop, World};

/// root → child; `body` owned by `child` (as a hoisted body is by the node it left) with its own
/// child `shape`; an unrelated `other`.
fn level(world: &mut World) -> [EntityId; 5] {
    let mut ids = DeterministicIdGen::new(1);
    let mut spawn = |world: &mut World| {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, Transform::default()).unwrap();
        id
    };
    let [root, child, body, shape, other] = std::array::from_fn(|_| spawn(world));
    world.insert(child, Parent(root)).unwrap();
    world.insert(body, OwnedBy(child)).unwrap();
    world.insert(shape, Parent(body)).unwrap();
    [root, child, body, shape, other]
}

fn sorted(mut ids: Vec<EntityId>) -> Vec<EntityId> {
    ids.sort_unstable();
    ids
}

#[test]
fn owned_entities_go_with_tree_and_plain_despawns() {
    let mut world = World::new();
    let [root, child, body, shape, other] = level(&mut world);
    assert_eq!(
        subtree(&world, root),
        sorted(vec![root, child, body, shape]),
        "a subtree takes what its members own, with the owned entity's children"
    );
    assert_eq!(subtree(&world, other), vec![other]);
    assert_eq!(
        owned_by(&world, &[child]),
        sorted(vec![body, shape]),
        "a plain despawn of the owner takes the owned entity and its children"
    );
    assert!(
        owned_by(&world, &[root]).is_empty(),
        "the root owns nothing itself"
    );
    assert!(
        owned_by(&world, &[child, body])
            .iter()
            .all(|id| *id == shape),
        "entities already going are left out"
    );
}

#[test]
fn the_sweep_despawns_what_a_vanished_owner_owned() {
    let mut world = World::new();
    let [root, child, body, shape, other] = level(&mut world);
    assert!(orphaned(&world).is_empty());
    world.despawn(child).unwrap();
    assert_eq!(orphaned(&world), sorted(vec![body, shape]));
    assert_eq!(despawn_orphaned(&mut world), 2);
    assert!(!world.contains(body) && !world.contains(shape));
    assert!(world.contains(root) && world.contains(other));
    assert_eq!(despawn_orphaned(&mut world), 0);

    // `scene.owned` runs first in the headless schedule's PrePhysics.
    let mut world = World::new();
    let [_, child, body, shape, other] = level(&mut world);
    world.despawn(child).unwrap();
    let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap();
    SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world)
        .unwrap()
        .step(&mut world, &jobs, 1);
    assert!(!world.contains(body) && !world.contains(shape));
    assert!(world.contains(other));
}

fn doc(id: EntityId, components: Vec<(&str, Box<dyn DynReflect>)>) -> EntityDoc {
    let components: BTreeMap<String, Box<dyn DynReflect>> = components
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    EntityDoc::new(id, components)
}

/// A scene spawned as a prefab: a hoisted body that names no owner (an import made before
/// 21.45) is owned by the prefab's root; one that names its source parent keeps it; an instance
/// remaps both to the new ids.
#[test]
fn a_prefab_root_owns_its_hoisted_bodies() {
    let mut ids = DeterministicIdGen::new(7);
    let [scene_id, root, holder, old_body, new_body]: [EntityId; 5] =
        std::array::from_fn(|_| ids.next_id().unwrap());
    let hoisted = || Box::new(Tags(vec![HOISTED_TAG.to_owned()])) as Box<dyn DynReflect>;
    let scene = SceneDoc {
        format: FORMAT_VERSION,
        id: SceneId::try_from(scene_id.as_uuid()).unwrap(),
        name: "Pickup".into(),
        entities: vec![
            doc(root, vec![("Name", Box::new(Name("Pickup".into())))]),
            doc(holder, vec![("Parent", Box::new(Parent(root)))]),
            doc(old_body, vec![("Tags", hoisted())]),
            doc(
                new_body,
                vec![("Tags", hoisted()), ("OwnedBy", Box::new(OwnedBy(holder)))],
            ),
        ],
    };
    let prefab = PrefabDoc::from_scene(scene).unwrap();
    let owner = |id: EntityId| {
        let e = prefab.entities.iter().find(|e| e.id == id).unwrap();
        serde_json::from_value::<OwnedBy>(e.components["OwnedBy"].to_json().unwrap()).unwrap()
    };
    assert_eq!(owner(old_body), OwnedBy(root));
    assert_eq!(owner(new_body), OwnedBy(holder));

    let (new_root, ops) = instantiate_prefab(&prefab, &mut DeterministicIdGen::new(9)).unwrap();
    let owners: Vec<serde_json::Value> = ops
        .iter()
        .filter_map(|op| match op {
            concordia_command::EditOp::Spawn { components, .. } => {
                components.get("OwnedBy").cloned()
            }
            _ => None,
        })
        .collect();
    assert_eq!(owners.len(), 2);
    assert!(owners.contains(&serde_json::json!(new_root.to_string())));
    assert!(
        owners
            .iter()
            .all(|o| *o != serde_json::json!(root.to_string())
                && *o != serde_json::json!(holder.to_string())),
        "owners are remapped to the instance's ids"
    );
}
