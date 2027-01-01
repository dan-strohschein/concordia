//! The inactive state's simulation side (M21 21.6, ADR-0442): processors' views skip every
//! entity tagged [`InactiveInHierarchy`], a whole archetype at a time. The tag is derived from
//! the authored `Inactive` and the hierarchy by `concordia-scene` (`builtin::propagate_activity`);
//! concepts from Unreal's public Actor tick-enable documentation only.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::component::Component;
use crate::world::World;

/// Derived: the entity or an ancestor is `Inactive`; processors skip it. Never author it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(deny_unknown_fields)]
pub struct InactiveInHierarchy {}

/// Tags exactly the living entities of `wanted` with [`InactiveInHierarchy`], in id order (dead
/// ids are skipped); returns how many entities gained or lost the tag.
pub fn set_inactive_in_hierarchy(
    world: &mut World,
    wanted: impl IntoIterator<Item = EntityId>,
) -> usize {
    set_tagged::<InactiveInHierarchy>(world, wanted)
}

/// Tags exactly the living entities of `wanted` with the empty tag `T`, in id order (dead ids
/// are skipped); returns how many entities gained or lost it. Derived hierarchy tags use it.
pub fn set_tagged<T: Component + Default>(
    world: &mut World,
    wanted: impl IntoIterator<Item = EntityId>,
) -> usize {
    let wanted = sorted_ids(wanted);
    let tagged = sorted_ids(world.entities_with::<T>());
    let missing = |list: &[EntityId], id: &EntityId| list.binary_search(id).is_err();
    let mut changed = 0;
    for id in tagged.iter().filter(|id| missing(&wanted, id)) {
        changed += usize::from(matches!(world.remove::<T>(*id), Ok(Some(_))));
    }
    for id in wanted.iter().filter(|id| missing(&tagged, id)) {
        changed += usize::from(world.insert(*id, T::default()).is_ok());
    }
    changed
}

/// `ids` sorted, without repeats: entities found archetype by archetype
/// ([`World::entities_with`]), of one component or of any of several, in a deterministic order.
pub fn sorted_ids(ids: impl IntoIterator<Item = EntityId>) -> Vec<EntityId> {
    let mut out: Vec<EntityId> = ids.into_iter().collect();
    out.sort_unstable();
    out.dedup();
    out
}
