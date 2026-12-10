//! `anim.properties`: after `anim.sample`, writes every active posed entity's property values to
//! the entities its tracks name. A path resolves from the posed entity, else from its nearest
//! ancestor where it exists (a player on a skinned mesh plays tracks written from its scene's
//! root); resolutions are cached while their entity lives. Failures are logged once per entity
//! and track and the value is skipped.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use concordia_assets::TrackValue;
use concordia_core::id::EntityId;
use concordia_reflect::TypeRegistry;
use concordia_scene::builtin::{Name, Parent};
use concordia_terra::{InactiveInHierarchy, Phase, Schedule, SystemCtx, Without, World, system};

use super::bound::PropertyTarget;
use super::field::FieldCodecs;
use super::write::{PropertyWriteError, apply_field, component_json, store, write_sample};
use crate::library::AnimLibrary;
use crate::pose::Pose;
use crate::processors::SAMPLE;

/// `anim.properties`: writes sampled property values (an exclusive system, after `anim.sample`).
pub const PROPERTIES: &str = "anim.properties";

/// Adds `anim.properties` to `FrameEnd`, after `anim.sample`; `library` maps track keys back to
/// their targets.
pub fn add_property_writer(
    schedule: &mut Schedule,
    registry: &TypeRegistry,
    library: Arc<AnimLibrary>,
) {
    let codecs = FieldCodecs::new(registry);
    let mut writer = Writer::default();
    schedule.add_in(
        Phase::FrameEnd,
        system(PROPERTIES, move |world: &mut World, _: &SystemCtx<'_>| {
            writer.write_all(&library, &codecs, world);
        })
        .after_if_present(SAMPLE),
    );
}

/// The writer's memory between ticks.
#[derive(Debug, Default)]
struct Writer {
    /// (posed entity, track key) → the entity the track's path names.
    resolved: HashMap<(EntityId, u64), EntityId>,
    /// (posed entity, track key) pairs whose failure was already logged.
    reported: BTreeSet<(EntityId, u64)>,
}

/// One value to write: where, what, and which posed entity and track it came from.
struct Pending<'a> {
    entity: EntityId,
    target: &'a PropertyTarget,
    value: TrackValue,
    from: (EntityId, u64),
}

impl Writer {
    /// Writes every active posed entity's property values, in entity order.
    fn write_all(&mut self, library: &AnimLibrary, codecs: &FieldCodecs, world: &mut World) {
        let posed = posed(world);
        if posed.is_empty() {
            return;
        }
        let mut children = None;
        let mut pending = Vec::new();
        for (owner, samples) in posed {
            for s in samples {
                let Some(target) = library.property_target(s.key) else {
                    continue;
                };
                match self.resolve(world, &mut children, (owner, s.key), &target.path) {
                    Some(entity) => pending.push(Pending {
                        entity,
                        target,
                        value: s.value,
                        from: (owner, s.key),
                    }),
                    None => self.report(
                        (owner, s.key),
                        PropertyWriteError::NoEntity {
                            path: target.path.clone(),
                        },
                    ),
                }
            }
        }
        pending
            .sort_by(|a, b| (a.entity, &a.target.component).cmp(&(b.entity, &b.target.component)));
        for group in pending
            .chunk_by(|a, b| a.entity == b.entity && a.target.component == b.target.component)
        {
            self.write_group(codecs, world, group);
        }
    }

    /// Writes one entity's values for one component: its fields in one read and one write,
    /// presence tracks on their own.
    fn write_group(&mut self, codecs: &FieldCodecs, world: &mut World, group: &[Pending<'_>]) {
        let (presence, fields): (Vec<&Pending<'_>>, Vec<&Pending<'_>>) =
            group.iter().partition(|p| p.target.field.is_empty());
        for p in presence {
            if let Err(e) = write_sample(world, codecs, p.entity, p.target, &p.value) {
                self.report(p.from, e);
            }
        }
        let Some(first) = fields.first() else {
            return;
        };
        let component = &first.target.component;
        let mut json = match component_json(world, codecs, first.entity, component) {
            Ok(json) => json,
            Err(e) => {
                fields.iter().for_each(|p| self.report(p.from, e.clone()));
                return;
            }
        };
        let mut wrote = false;
        for p in &fields {
            match apply_field(&mut json, p.target, &p.value) {
                Ok(()) => wrote = true,
                Err(e) => self.report(p.from, e),
            }
        }
        if wrote && let Err(e) = store(world, codecs, first.entity, component, json) {
            fields.iter().for_each(|p| self.report(p.from, e.clone()));
        }
    }

    /// The entity `path` names from the posed entity `key.0` or its nearest ancestor where it
    /// exists.
    fn resolve(
        &mut self,
        world: &mut World,
        children: &mut Option<Children>,
        key: (EntityId, u64),
        path: &str,
    ) -> Option<EntityId> {
        let owner = key.0;
        if let Some(found) = self.resolved.get(&key).filter(|e| world.contains(**e)) {
            return Some(*found);
        }
        let index = children.get_or_insert_with(|| Children::of(world));
        let mut from = Some(owner);
        while let Some(start) = from {
            if let Some(found) = index.descend(world, start, path) {
                self.resolved.insert(key, found);
                return Some(found);
            }
            from = world.get::<Parent>(start).map(|p| p.0);
        }
        None
    }

    /// Logs `error` for (posed entity, track) the first time it happens.
    fn report(&mut self, from: (EntityId, u64), error: PropertyWriteError) {
        if self.reported.insert(from) {
            tracing::warn!(target: "concordia::anim", entity = %from.0, track = from.1, %error, "property track value not written");
        }
    }
}

/// Every active entity's pose property values, in entity order.
fn posed(world: &mut World) -> Vec<(EntityId, Vec<super::PropertySample>)> {
    let mut out = Vec::new();
    if let Ok(mut query) = world.query_filtered::<&Pose, Without<InactiveInHierarchy>>() {
        query.for_each(world, |id, pose| {
            if !pose.properties.is_empty() {
                out.push((id, pose.properties.clone()));
            }
        });
    }
    out.sort_unstable_by_key(|(id, _)| *id);
    out
}

/// Each entity's named children, built once per tick when a path isn't cached.
struct Children(BTreeMap<EntityId, Vec<(String, EntityId)>>);

impl Children {
    fn of(world: &mut World) -> Self {
        let mut map: BTreeMap<EntityId, Vec<(String, EntityId)>> = BTreeMap::new();
        if let Ok(mut query) = world.query::<(&Parent, &Name)>() {
            query.for_each(world, |id, (parent, name)| {
                map.entry(parent.0).or_default().push((name.0.clone(), id));
            });
        }
        map.values_mut().for_each(|c| c.sort());
        Self(map)
    }

    /// The entity `path` names from `start` (`.` stays, `..` goes up, a name goes down).
    fn descend(&self, world: &World, start: EntityId, path: &str) -> Option<EntityId> {
        let mut at = start;
        for segment in path.split('/').filter(|s| !s.is_empty()) {
            at = match segment {
                "." => at,
                ".." => world.get::<Parent>(at)?.0,
                name => self
                    .0
                    .get(&at)?
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, id)| *id)?,
            };
        }
        Some(at)
    }
}
