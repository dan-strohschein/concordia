//! The world: entities with stable ids, their components and resources.

use std::any::TypeId;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_core::id::{EntityId, IdSource};
use concordia_reflect::{DynReflect, DynamicValue};

use crate::component::{Component, ComponentId, ComponentIndex};
use crate::entity::{Entity, EntityTable, Location};
use crate::error::{EcsError, QueryError};
use crate::query::{QueryData, QueryFilter, QueryState};
use crate::resource::{Resource, Resources};
use crate::storage::archetype::Archetypes;
use crate::storage::column::{Column, downcast, dynamic_mut, typed, typed_mut};
use crate::storage::kind::StorageKind;

static NEXT_WORLD: AtomicU64 = AtomicU64::new(1);

/// Entities, components and resources. Every entity has a stable [`EntityId`].
pub struct World {
    pub(crate) uid: u64,
    pub(crate) entities: EntityTable,
    pub(crate) archetypes: Archetypes,
    pub(crate) components: ComponentIndex,
    pub(crate) resources: Resources,
    pub(crate) changes: ChangeLog,
    /// Presentation-only component types: never hashed (ADR-0063).
    pub(crate) presentation: std::collections::HashSet<&'static str>,
    /// Signals raised and delivered (ADR-0069).
    pub(crate) signals: crate::signal::SignalQueue,
    /// Adds and removals of observed component types (ADR-0069).
    pub(crate) structural: crate::observer::StructuralLog,
    /// Shared and tag component values (ADR-0069).
    pub(crate) shared: crate::storage::shared::SharedStore,
}

/// The world's change clock and recent despawns.
#[derive(Clone, Default)]
pub(crate) struct ChangeLog {
    tick: u64,
    despawned: std::collections::VecDeque<(u64, EntityId)>,
    /// Changes at or before this tick may be missing from `despawned`.
    floor: u64,
}

impl ChangeLog {
    pub(crate) fn bump(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }
}

/// What changed in a world since a tick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Entities spawned or changed (component added, replaced, removed or mutably borrowed), in id order.
    pub changed: Vec<EntityId>,
    /// Entities despawned, oldest first.
    pub despawned: Vec<EntityId>,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for World {
    /// Deep copy (used for play worlds). The copy gets its own identity for query caches.
    fn clone(&self) -> Self {
        Self {
            uid: next_uid(),
            entities: self.entities.clone(),
            archetypes: self.archetypes.clone(),
            components: self.components.clone(),
            resources: self.resources.clone(),
            changes: self.changes.clone(),
            presentation: self.presentation.clone(),
            signals: self.signals.clone(),
            structural: self.structural.clone(),
            shared: self.shared.clone(),
        }
    }
}

fn next_uid() -> u64 {
    NEXT_WORLD.fetch_add(1, Ordering::Relaxed)
}

/// Builder returned by spawning, for chaining inserts.
pub struct EntityWorldMut<'w> {
    world: &'w mut World,
    id: EntityId,
}

impl std::fmt::Debug for EntityWorldMut<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntityWorldMut")
            .field("id", &self.id)
            .finish()
    }
}

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("World")
            .field("entities", &self.len())
            .field("archetypes", &self.archetype_count())
            .finish_non_exhaustive()
    }
}

impl EntityWorldMut<'_> {
    /// The entity's id.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// Inserts a component on this entity.
    pub fn insert<C: Component>(&mut self, component: C) -> Result<&mut Self, EcsError> {
        self.world.insert(self.id, component)?;
        Ok(self)
    }
}

impl World {
    /// An empty world.
    pub fn new() -> Self {
        Self {
            uid: next_uid(),
            entities: EntityTable::default(),
            archetypes: Archetypes::new(),
            components: ComponentIndex::default(),
            resources: Resources::default(),
            changes: ChangeLog::default(),
            presentation: std::collections::HashSet::new(),
            signals: crate::signal::SignalQueue::default(),
            structural: crate::observer::StructuralLog::default(),
            shared: crate::storage::shared::SharedStore::default(),
        }
    }

    /// Records `T` as presentation-only if its type says so (`#[reflect(presentation)]`).
    pub(crate) fn note_presentation<T: Component>(&mut self) {
        let info = T::type_info();
        if info.presentation {
            self.presentation.insert(info.name);
        }
    }

    /// Declares `T` presentation-only: never part of the world hash, and off limits to simulation
    /// processors (ADR-0063).
    pub fn register_presentation<T: Component>(&mut self) {
        self.presentation.insert(T::type_info().name);
    }

    /// Records the (possibly runtime-described) type `info` as presentation-only if it says so.
    pub fn note_presentation_type(&mut self, info: &'static concordia_reflect::TypeInfo) {
        if info.presentation {
            self.presentation.insert(info.name);
        }
    }

    /// Whether component `name` is presentation-only (never hashed; ADR-0063).
    pub fn is_presentation(&self, name: &str) -> bool {
        self.presentation.contains(name)
    }

    /// Despawns remembered for [`World::changes_since`].
    pub const DESPAWN_HISTORY: usize = 4096;

    /// This world's identity (a clone gets a new one), for caches keyed by world.
    pub fn identity(&self) -> u64 {
        self.uid
    }

    /// The current change tick: pass it to [`World::changes_since`] later.
    pub fn change_tick(&self) -> u64 {
        self.changes.tick
    }

    /// What changed after `tick`; `None` if `tick` predates the despawn history (re-read everything).
    pub fn changes_since(&self, tick: u64) -> Option<Changes> {
        let despawned = self.despawned_since(tick)?;
        let bulk = |a: usize| self.archetypes.list[a].changed;
        Some(Changes {
            changed: self.entities.changed_since(tick, bulk),
            despawned,
        })
    }

    /// True if `id` is alive and changed after `tick`, as [`World::changes_since`] tells it.
    pub fn entity_changed_since(&self, id: EntityId, tick: u64) -> bool {
        self.entities
            .slot_tick(id)
            .is_some_and(|(at, own)| own.max(self.archetypes.list[at.archetype].changed) > tick)
    }

    /// Entities despawned after `tick`, oldest first; `None` if `tick` predates the history.
    pub(crate) fn despawned_since(&self, tick: u64) -> Option<Vec<EntityId>> {
        let recent = self.changes.despawned.iter().filter(|(t, _)| *t > tick);
        (tick >= self.changes.floor).then(|| recent.map(|(_, id)| *id).collect())
    }

    /// Marks `id` changed now; returns the tick.
    pub(crate) fn touch(&mut self, id: EntityId) -> u64 {
        let tick = self.changes.bump();
        self.entities.touch(id, tick);
        tick
    }

    /// The last change tick of `id`'s component `name` (conservative: never older than its last
    /// write); `None` if `id` is dead or lacks the component. Comparable with
    /// [`World::change_tick`]; never hashed.
    pub fn component_change_tick(&self, id: EntityId, name: &str) -> Option<u64> {
        let (loc, own) = self.entities.slot_tick(id)?;
        let cid = self.components.by_name(name)?;
        let arch = &self.archetypes.list[loc.archetype];
        let column = match arch.column_index(cid) {
            Some(col) => arch.column_tick(col),
            None => {
                arch.shared_value(cid)?;
                arch.changed
            }
        };
        Some(own.max(column))
    }

    /// True if `id`'s component `name` may have changed after `tick`: never false when it did
    /// (a dead entity or a missing component counts as changed if the entity changed).
    pub fn component_changed_since(&self, id: EntityId, name: &str, tick: u64) -> bool {
        if let Some(changed) = self.component_change_tick(id, name) {
            return changed > tick;
        }
        match self.entities.slot_tick(id) {
            Some((loc, own)) => own.max(self.archetypes.list[loc.archetype].changed) > tick,
            None => true,
        }
    }

    /// Number of entities.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// True if there are no entities.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// True if `id` is alive.
    pub fn contains(&self, id: EntityId) -> bool {
        self.entities.contains(id)
    }

    /// The fast handle for `id`.
    pub fn entity(&self, id: EntityId) -> Option<Entity> {
        self.entities.handle(id)
    }

    /// The id behind a handle, or `None` if the handle is stale.
    pub fn id_of(&self, entity: Entity) -> Option<EntityId> {
        self.entities.id_of(entity)
    }

    /// All entity ids, ascending.
    pub fn entity_ids_sorted(&self) -> Vec<EntityId> {
        self.entities.ids().collect()
    }

    /// Every entity with `C`, archetype by archetype (sort them for a deterministic order); a
    /// scan of the archetypes, not the entities.
    pub fn entities_with<C: Component>(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.iter::<C>().map(|(id, _)| id)
    }

    /// Every entity with `C`, ascending: what to walk each tick in place of
    /// [`World::entity_ids_sorted`], whose cost grows with every entity there is.
    pub fn sorted_with<C: Component>(&self) -> Vec<EntityId> {
        crate::active::sorted_ids(self.entities_with::<C>())
    }

    /// Every entity with `C` and its value, archetype by archetype, read straight from the
    /// columns (no entity lookups); sort for a deterministic order.
    pub fn iter<C: Component>(&self) -> impl Iterator<Item = (EntityId, &C)> + '_ {
        let cid = self.components.id_of(TypeId::of::<C>());
        let shared = &self.shared;
        let none: &[C] = &[];
        self.archetypes.list.iter().flat_map(move |a| {
            let (dense, one) = match cid {
                None => (none, None),
                Some(c) => match a.column_index(c) {
                    Some(col) => (typed::<C>(&*a.table.columns[col]).as_slice(), None),
                    None => (none, a.shared_value(c).and_then(|v| shared.get::<C>(c, v))),
                },
            };
            let ids = if one.is_some() || !dense.is_empty() {
                &a.table.ids[..]
            } else {
                &[]
            };
            ids.iter().enumerate().map(move |(row, &id)| match one {
                Some(value) => (id, value),
                None => (id, &dense[row]),
            })
        })
    }

    /// Every entity with the component named `name` (any storage kind), archetype by archetype;
    /// sort for a deterministic order.
    pub fn entities_named(&self, name: &str) -> impl Iterator<Item = EntityId> + '_ {
        let cid = self.components.by_name(name);
        self.archetypes
            .list
            .iter()
            .filter(move |a| cid.is_some_and(|c| a.has(c)))
            .flat_map(|a| a.table.ids.iter().copied())
    }

    /// Number of archetypes (distinct component sets ever seen, including the empty one).
    pub fn archetype_count(&self) -> usize {
        self.archetypes.list.len()
    }

    /// Spawns an entity with a fresh id from `ids`.
    pub fn spawn(&mut self, ids: &mut impl IdSource) -> Result<EntityId, EcsError> {
        let id = ids.next_id()?;
        self.spawn_with_id(id)?;
        Ok(id)
    }

    /// Spawns an entity with no components and the given id.
    pub fn spawn_with_id(&mut self, id: EntityId) -> Result<EntityWorldMut<'_>, EcsError> {
        if self.contains(id) {
            return Err(EcsError::DuplicateId(id));
        }
        let table = &mut self.archetypes.list[Archetypes::EMPTY].table;
        let location = Location {
            archetype: Archetypes::EMPTY,
            row: table.ids.len(),
        };
        self.entities.alloc(id, location)?;
        table.ids.push(id);
        self.touch(id);
        Ok(EntityWorldMut { world: self, id })
    }

    /// Despawns `id`, dropping its components.
    pub fn despawn(&mut self, id: EntityId) -> Result<(), EcsError> {
        let loc = self.entities.location(id)?;
        if !self.structural.is_idle() {
            for c in self.archetypes.list[loc.archetype].all_components() {
                let name = self.components.info(c).name;
                self.structural.record(name, id, false);
            }
        }
        let swapped = self.archetypes.remove_row(loc.archetype, loc.row);
        if let Some(moved) = swapped {
            self.entities.set_location(moved, loc);
        }
        self.entities.free(id);
        let tick = self.changes.bump();
        let log = &mut self.changes;
        log.despawned.push_back((tick, id));
        if log.despawned.len() > Self::DESPAWN_HISTORY
            && let Some((dropped, _)) = log.despawned.pop_front()
        {
            log.floor = dropped;
        }
        Ok(())
    }

    /// Inserts or replaces a component; returns the previous value.
    pub fn insert<C: Component>(
        &mut self,
        id: EntityId,
        component: C,
    ) -> Result<Option<C>, EcsError> {
        let loc = self.entities.location(id)?;
        let cid = self.components.register::<C>()?;
        self.note_presentation::<C>();
        if self.components.info(cid).kind != StorageKind::Dense {
            return self.insert_shared(id, loc, cid, component);
        }
        Ok(self.insert_dense(id, loc, cid, component, typed_mut::<C>))
    }

    /// Inserts or replaces a value of a runtime-described (script) type; returns the previous
    /// value. Types with no data are tags.
    pub fn insert_dynamic(
        &mut self,
        id: EntityId,
        value: DynamicValue,
    ) -> Result<Option<DynamicValue>, EcsError> {
        let loc = self.entities.location(id)?;
        let cid = self.components.register_dynamic(value.info())?;
        self.note_presentation_type(value.info());
        if self.components.info(cid).kind == StorageKind::Tag {
            let index = self.shared.intern_dynamic(cid, value, true)?;
            let old = self.archetypes.list[loc.archetype].shared_value(cid);
            let previous = old.and_then(|v| self.shared.get_dynamic(cid, v).cloned());
            self.set_shared(id, loc, cid, index, old);
            return Ok(previous);
        }
        Ok(self.insert_dense(id, loc, cid, value, dynamic_mut))
    }

    /// Stores a dense value, replacing in place or moving `id` to the archetype that has it.
    fn insert_dense<V>(
        &mut self,
        id: EntityId,
        loc: Location,
        cid: ComponentId,
        value: V,
        values: fn(&mut dyn Column) -> &mut Vec<V>,
    ) -> Option<V> {
        let tick = self.touch(id);
        if let Some(col) = self.archetypes.list[loc.archetype].column_index(cid) {
            let arch = &mut self.archetypes.list[loc.archetype];
            arch.mark_column(col, tick);
            let column = &mut *arch.table.columns[col];
            return Some(std::mem::replace(&mut values(column)[loc.row], value));
        }
        let dst = self
            .archetypes
            .with_added(loc.archetype, cid, &self.components);
        let new_loc = self.relocate(id, loc, dst, None);
        self.structural
            .record(self.components.info(cid).name, id, true);
        let col = self.archetypes.list[dst]
            .column_index(cid)
            .expect("destination has the component");
        self.archetypes.list[dst].mark_column(col, tick);
        values(&mut *self.archetypes.list[dst].table.columns[col]).push(value);
        debug_assert_eq!(new_loc.row + 1, self.archetypes.list[dst].table.ids.len());
        None
    }

    /// Removes a component; returns it, or `None` if the entity did not have it.
    pub fn remove<C: Component>(&mut self, id: EntityId) -> Result<Option<C>, EcsError> {
        let Some(cid) = self.components.id_of(TypeId::of::<C>()) else {
            self.entities.location(id)?;
            return Ok(None);
        };
        self.remove_component(id, cid)?
            .map(downcast::<C>)
            .transpose()
    }

    /// Borrows a component.
    pub fn get<C: Component>(&self, id: EntityId) -> Option<&C> {
        // Type first: a type the world never stored needs no entity lookup.
        let cid = self.components.id_of(TypeId::of::<C>())?;
        let loc = self.entities.location(id).ok()?;
        let arch = &self.archetypes.list[loc.archetype];
        match arch.column_index(cid) {
            Some(col) => typed::<C>(&*arch.table.columns[col]).get(loc.row),
            None => self.shared.get::<C>(cid, arch.shared_value(cid)?),
        }
    }

    /// Mutably borrows a dense component (`None` for a shared or tag one: insert a new value).
    pub fn get_mut<C: Component>(&mut self, id: EntityId) -> Option<&mut C> {
        let (loc, col) = self.column_of(id, TypeId::of::<C>())?;
        let tick = self.touch(id);
        let arch = &mut self.archetypes.list[loc.archetype];
        arch.mark_column(col, tick);
        typed_mut::<C>(&mut *arch.table.columns[col]).get_mut(loc.row)
    }

    /// Stable names of `id`'s components, sorted; `None` if `id` is not alive.
    pub fn component_names(&self, id: EntityId) -> Option<Vec<&'static str>> {
        let loc = self.entities.location(id).ok()?;
        let arch = &self.archetypes.list[loc.archetype];
        Some(
            arch.by_name
                .iter()
                .map(|&slot| self.components.info(arch.component_at(slot)).name)
                .collect(),
        )
    }

    /// A typed query over entities with all of `D`'s components.
    pub fn query<D: QueryData>(&self) -> Result<QueryState<D>, QueryError> {
        self.check_writes::<D>()?;
        QueryState::new()
    }

    /// A typed query with a `With`/`Without` filter.
    pub fn query_filtered<D: QueryData, F: QueryFilter>(
        &self,
    ) -> Result<QueryState<D, F>, QueryError> {
        self.check_writes::<D>()?;
        QueryState::new()
    }

    /// Shared and tag components can't be written through a query.
    fn check_writes<D: QueryData>(&self) -> Result<(), QueryError> {
        for e in D::elems().iter().filter(|e| e.mutable) {
            let kind = self
                .components
                .id_of(e.type_id)
                .map(|c| self.components.info(c).kind);
            if matches!(kind, Some(StorageKind::Shared | StorageKind::Tag)) {
                return Err(QueryError::SharedReadOnly { component: e.name });
            }
        }
        Ok(())
    }

    /// Inserts a resource; returns the previous value.
    pub fn insert_resource<R: Resource + Clone>(&mut self, value: R) -> Option<R> {
        self.resources.insert(value)
    }

    /// Borrows a resource.
    pub fn resource<R: Resource>(&self) -> Option<&R> {
        self.resources.get()
    }

    /// Mutably borrows a resource.
    pub fn resource_mut<R: Resource>(&mut self) -> Option<&mut R> {
        self.resources.get_mut()
    }

    /// Removes a resource.
    pub fn remove_resource<R: Resource>(&mut self) -> Option<R> {
        self.resources.remove()
    }

    /// Takes resource `R` out, runs `f` with the world and the resource, then puts it back.
    pub fn resource_scope<R: Resource + Clone, T>(
        &mut self,
        f: impl FnOnce(&mut World, &mut R) -> T,
    ) -> Option<T> {
        let mut resource = self.remove_resource::<R>()?;
        let out = f(self, &mut resource);
        self.insert_resource(resource);
        Some(out)
    }

    /// Checks storage invariants (column lengths, locations); for tests and debugging.
    pub fn validate_storage(&self) -> Result<(), String> {
        let mut rows = 0;
        for (a, arch) in self.archetypes.list.iter().enumerate() {
            let n = arch.table.ids.len();
            rows += n;
            if let Some(bad) = arch.table.columns.iter().position(|c| c.len() != n) {
                return Err(format!(
                    "archetype {a}: column {bad} has {} rows, ids has {n}",
                    arch.table.columns[bad].len()
                ));
            }
            for (row, &id) in arch.table.ids.iter().enumerate() {
                let loc = self.entities.location(id).map_err(|e| e.to_string())?;
                if loc != (Location { archetype: a, row }) {
                    return Err(format!("{id}: recorded at {loc:?}, stored at ({a}, {row})"));
                }
            }
        }
        match rows == self.len() {
            true => Ok(()),
            false => Err(format!("{rows} stored rows but {} entities", self.len())),
        }
    }

    pub(crate) fn remove_component(
        &mut self,
        id: EntityId,
        cid: ComponentId,
    ) -> Result<Option<Box<dyn DynReflect>>, EcsError> {
        let loc = self.entities.location(id)?;
        self.touch(id);
        let Some(col) = self.archetypes.list[loc.archetype].column_index(cid) else {
            return Ok(self.remove_shared(id, loc, cid));
        };
        let value =
            self.archetypes.list[loc.archetype].table.columns[col].swap_remove_boxed(loc.row);
        let dst = self
            .archetypes
            .with_removed(loc.archetype, cid, &self.components);
        self.relocate(id, loc, dst, Some(col));
        let name = self.components.info(cid).name;
        self.structural.record(name, id, false);
        Ok(Some(value))
    }

    /// Moves `id` from `loc` to archetype `dst`, fixing up the entity swapped into its old row.
    fn relocate(
        &mut self,
        id: EntityId,
        loc: Location,
        dst: usize,
        skip: Option<usize>,
    ) -> Location {
        let (swapped, row) = self.archetypes.move_row(loc.archetype, loc.row, dst, skip);
        let new_loc = Location {
            archetype: dst,
            row,
        };
        self.entities.set_location(id, new_loc);
        if let Some(moved) = swapped {
            self.entities.set_location(moved, loc);
        }
        new_loc
    }

    /// Sets shared or tag `component` on `id`, moving it to the archetype for that value.
    fn insert_shared<C: Component>(
        &mut self,
        id: EntityId,
        loc: Location,
        cid: ComponentId,
        component: C,
    ) -> Result<Option<C>, EcsError> {
        let value = self.shared.intern(cid, component)?;
        let old = self.archetypes.list[loc.archetype].shared_value(cid);
        let previous = old.and_then(|v| self.shared.get::<C>(cid, v).cloned());
        self.set_shared(id, loc, cid, value, old);
        Ok(previous)
    }

    /// Points `id`'s shared or tag `cid` at stored value `value` (it had `old`).
    fn set_shared(
        &mut self,
        id: EntityId,
        loc: Location,
        cid: ComponentId,
        value: u32,
        old: Option<u32>,
    ) {
        self.touch(id);
        if old != Some(value) {
            let dst = self
                .archetypes
                .with_shared(loc.archetype, cid, value, &self.components);
            self.relocate(id, loc, dst, None);
        }
        if old.is_none() {
            self.structural
                .record(self.components.info(cid).name, id, true);
        }
    }

    /// Removes shared or tag `cid` from `id`, returning a copy of its value.
    fn remove_shared(
        &mut self,
        id: EntityId,
        loc: Location,
        cid: ComponentId,
    ) -> Option<Box<dyn DynReflect>> {
        let value = self.archetypes.list[loc.archetype].shared_value(cid)?;
        let copy = self.shared.get_reflect(cid, value).clone_dyn();
        let dst = self
            .archetypes
            .with_removed(loc.archetype, cid, &self.components);
        self.relocate(id, loc, dst, None);
        let name = self.components.info(cid).name;
        self.structural.record(name, id, false);
        Some(copy)
    }

    /// `id`'s component `cid` in any storage kind, reflected.
    pub(crate) fn reflect_of(&self, loc: Location, cid: ComponentId) -> Option<&dyn DynReflect> {
        let arch = &self.archetypes.list[loc.archetype];
        match arch.column_index(cid) {
            Some(col) => Some(arch.table.columns[col].get_reflect(loc.row)),
            None => Some(self.shared.get_reflect(cid, arch.shared_value(cid)?)),
        }
    }

    pub(crate) fn column_of(&self, id: EntityId, type_id: TypeId) -> Option<(Location, usize)> {
        let loc = self.entities.location(id).ok()?;
        let cid = self.components.id_of(type_id)?;
        Some((loc, self.archetypes.list[loc.archetype].column_index(cid)?))
    }
}
