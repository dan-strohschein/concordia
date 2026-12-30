//! The inactive state (M21 21.6, ADR-0442): `Hidden` and `Inactive` applied through the
//! hierarchy. A marked entity's whole subtree is hidden or inactive, as with Unreal's hidden and
//! tick-disabled actors and Godot's `visible` and `process_mode` (public docs only).

use std::collections::HashSet;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::{Component, EcsError, SystemCtx, World, set_inactive_in_hierarchy};

use super::{Hidden, Inactive, OwnedBy, Parent};

/// Name of the system that derives `InactiveInHierarchy` each tick.
pub const ACTIVITY: &str = "scene.activity";

/// Which entities aren't drawn and which aren't simulated, with the hierarchy applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Activity {
    /// Hidden or inactive, itself or an ancestor; sorted.
    hidden: Vec<EntityId>,
    /// Inactive, itself or an ancestor; sorted.
    inactive: Vec<EntityId>,
}

impl Activity {
    /// One pass over `world`; with no entity marked, no hierarchy index is built.
    pub fn of(world: &World) -> Self {
        let (inactive, hidden) = (marked::<Inactive>(world), marked::<Hidden>(world));
        if inactive.is_empty() && hidden.is_empty() {
            return Self::default();
        }
        let tree = Tree::of(world);
        let inactive = tree.subtrees(inactive);
        let mut hidden = tree.subtrees(hidden);
        hidden.extend_from_slice(&inactive);
        hidden.sort_unstable();
        hidden.dedup();
        Self { hidden, inactive }
    }

    /// Whether `id` is drawn (neither it nor an ancestor is hidden or inactive).
    pub fn is_drawn(&self, id: EntityId) -> bool {
        self.hidden.binary_search(&id).is_err()
    }

    /// Whether `id` is simulated (neither it nor an ancestor is inactive).
    pub fn is_simulated(&self, id: EntityId) -> bool {
        self.inactive.binary_search(&id).is_err()
    }

    /// The inactive entities, inherited ones included, in id order.
    pub fn inactive(&self) -> &[EntityId] {
        &self.inactive
    }

    /// Whether every entity is drawn and simulated.
    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty()
    }
}

/// Whether `id` is drawn, walking up its parents (one entity; [`Activity::of`] for many).
pub fn is_drawn(world: &World, id: EntityId) -> bool {
    let marked = |e| world.get::<Hidden>(e).is_some() || world.get::<Inactive>(e).is_some();
    !((stores::<Hidden>(world) || stores::<Inactive>(world)) && ancestry(world, id).any(marked))
}

/// Whether `id` is simulated, walking up its parents (one entity; [`Activity::of`] for many).
pub fn is_simulated(world: &World, id: EntityId) -> bool {
    let marked = |e| world.get::<Inactive>(e).is_some();
    !(stores::<Inactive>(world) && ancestry(world, id).any(marked))
}

/// The `scene.activity` system (first in `PrePhysics`): tags the inactive subtrees with
/// `InactiveInHierarchy`, so processors skip them this tick.
/// The hierarchy pass runs only when the inactive roots or the parent links changed.
pub fn propagate_activity(world: &mut World, _: &SystemCtx<'_>) {
    super::pause::derive_pause(world);
    let roots = marked::<Inactive>(world);
    if roots.is_empty() {
        world.remove_resource::<Inputs>();
        set_inactive_in_hierarchy(world, Vec::new());
        return;
    }
    let same = world
        .resource::<Inputs>()
        .is_some_and(|last| last.roots == roots && link_iter(world).eq(last.links.iter().copied()));
    if same {
        return;
    }
    set_inactive_in_hierarchy(world, Tree::of(world).subtrees(roots));
    // Read back after tagging: moving entities between archetypes reorders the columns.
    let inputs = Inputs {
        roots: marked::<Inactive>(world),
        links: links(world),
    };
    world.insert_resource(inputs);
}

/// What `scene.activity` last derived from: a world resource, never hashed (a cache).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Inputs {
    roots: Vec<EntityId>,
    links: Vec<(EntityId, EntityId)>,
}

/// Whether `world` ever stored `C` (a cheap guard before walking parents).
pub(super) fn stores<C: Reflect>(world: &World) -> bool {
    world.stores(C::type_info().name)
}

/// `id`, then its parents up to a root (a cycle ends the walk).
pub(super) fn ancestry(world: &World, id: EntityId) -> impl Iterator<Item = EntityId> + '_ {
    let mut seen = HashSet::new();
    std::iter::successors(Some(id), |e| world.get::<Parent>(*e).map(|p| p.0))
        .take_while(move |e| seen.insert(*e))
}

/// `root` and every descendant through `Parent`, with what they own (`OwnedBy`, M21 21.45),
/// sorted (a cycle is visited once; M21 21.37's subtree despawns).
pub fn subtree(world: &World, root: EntityId) -> Vec<EntityId> {
    Tree::with_owned(world).subtrees(vec![root])
}

/// Whether `ancestor` is `id` itself or one of its parents (parenting `ancestor` under `id`
/// would make a cycle).
pub fn is_self_or_ancestor(world: &World, ancestor: EntityId, id: EntityId) -> bool {
    ancestry(world, id).any(|e| e == ancestor)
}

/// Parents `child` under `parent`; refuses a missing parent and a cycle (`parent` under `child`).
pub fn set_parent(world: &mut World, child: EntityId, parent: EntityId) -> Result<(), EcsError> {
    if is_self_or_ancestor(world, child, parent) {
        return Err(EcsError::InvalidValue {
            what: "parent",
            expected: "not the entity or one of its descendants",
            value: parent.to_string(),
        });
    }
    if !world.contains(parent) {
        return Err(EcsError::NoSuchEntity(parent));
    }
    world.insert(child, Parent(parent)).map(drop)
}

/// Every entity with `C`.
pub(super) fn marked<C: Component>(world: &World) -> Vec<EntityId> {
    world.entities_with::<C>().collect()
}

/// Every (parent, child) link, read straight from the columns.
pub(super) fn links(world: &World) -> Vec<(EntityId, EntityId)> {
    link_iter(world).collect()
}

/// [`links`], lazily.
fn link_iter(world: &World) -> impl Iterator<Item = (EntityId, EntityId)> + '_ {
    world
        .iter::<Parent>()
        .map(|(child, parent)| (parent.0, child))
}

/// The hierarchy as (parent, child) links sorted by parent.
pub(super) struct Tree(Vec<(EntityId, EntityId)>);

impl Tree {
    pub(super) fn of(world: &World) -> Self {
        Self::from_links(links(world))
    }

    /// The hierarchy with each owner linked to what it owns, as if a parent (despawns).
    pub(super) fn with_owned(world: &World) -> Self {
        let mut all = links(world);
        all.extend(
            world
                .iter::<OwnedBy>()
                .map(|(owned, owner)| (owner.0, owned)),
        );
        Self::from_links(all)
    }

    fn from_links(mut links: Vec<(EntityId, EntityId)>) -> Self {
        links.sort_unstable();
        Self(links)
    }

    fn children(&self, id: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        let start = self.0.partition_point(|(p, _)| *p < id);
        self.0[start..]
            .iter()
            .take_while(move |(p, _)| *p == id)
            .map(|(_, c)| *c)
    }

    /// The roots and all their descendants, sorted (a cycle is visited once).
    pub(super) fn subtrees(&self, roots: Vec<EntityId>) -> Vec<EntityId> {
        let mut seen: HashSet<EntityId> = HashSet::with_capacity(roots.len());
        let mut stack = roots;
        let mut out = Vec::with_capacity(stack.len());
        while let Some(id) = stack.pop() {
            if seen.insert(id) {
                out.push(id);
                stack.extend(self.children(id));
            }
        }
        out.sort_unstable();
        out
    }
}
