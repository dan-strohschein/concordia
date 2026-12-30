//! What a client predicted, tick by tick: its predicted entities after each tick the server hasn't
//! confirmed, to compare with the server's state and to go back to.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_net_wire::{Quantize, codec};
use concordia_reflect::DynReflect;
use concordia_replication::NetId;
use concordia_replication::snapshot::{ClientEntity, ClientReplica};
use concordia_terra::{ComponentCodecs, PredictedSignals, PredictedStates, SavedState, World};

use crate::NetEngineError;
use crate::bridge::{ComponentEntry, Property, PropertyTable, encode_fields, write_fields};

/// A component value (`None`: the entity lacked it).
type Value = Option<Box<dyn DynReflect>>;

/// One entity after a predicted tick.
struct Saved {
    components: BTreeMap<&'static str, Value>,
    /// Each [`PredictedStates`] member's state of it.
    others: Vec<Option<SavedState>>,
}

/// Every predicted entity after one tick, and the signals that tick left for the next.
pub(super) struct Record {
    entities: BTreeMap<EntityId, Saved>,
    signals: PredictedSignals,
}

/// What a client predicts now, by network id.
pub(super) type Predicted = BTreeMap<NetId, Own>;

/// An entity a client predicts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Own {
    pub(super) entity: EntityId,
    /// The components predicted systems write on it.
    pub(super) components: BTreeSet<&'static str>,
}

/// The server's values, and how to read them.
#[derive(Clone, Copy)]
pub(super) struct Access<'a> {
    pub(super) table: &'a PropertyTable,
    pub(super) replica: &'a ClientReplica,
}

impl Record {
    /// The predicted entities as they are now.
    pub(super) fn take(world: &World, what: &Predicted, signals: &PredictedSignals) -> Self {
        let save = |own: &Own| Saved {
            components: own
                .components
                .iter()
                .map(|name| {
                    let value = world.get_dyn(own.entity, name).ok();
                    (*name, value.map(|v| v.clone_dyn()))
                })
                .collect(),
            others: states(world)
                .iter()
                .map(|s| s.save(world, own.entity))
                .collect(),
        };
        Self {
            entities: what.values().map(|own| (own.entity, save(own))).collect(),
            signals: signals.clone(),
        }
    }

    /// The signals waiting after this tick.
    pub(super) fn signals(&self) -> PredictedSignals {
        self.signals.clone()
    }

    /// The first predicted component whose value here isn't the replica's.
    pub(super) fn differing(
        &self,
        what: &Predicted,
        access: &Access<'_>,
    ) -> Result<Option<&'static str>, NetEngineError> {
        for (net, own) in what {
            let (Some(saved), Some(remote)) =
                (self.entities.get(&own.entity), access.replica.entity(*net))
            else {
                continue;
            };
            for (name, value) in &saved.components {
                let Some(entry) = access.table.component(name) else {
                    continue;
                };
                if !wrong_fields(value.as_deref(), entry, access.table, remote, Match::Near)?
                    .is_empty()
                {
                    return Ok(Some(name));
                }
            }
        }
        Ok(None)
    }

    /// Puts `entity` back as it was, if it was predicted then.
    pub(super) fn restore(
        &self,
        world: &mut World,
        entity: EntityId,
        codecs: &ComponentCodecs,
    ) -> Result<(), NetEngineError> {
        let Some(saved) = self.entities.get(&entity) else {
            return Ok(());
        };
        for (name, value) in &saved.components {
            put(world, entity, name, value.as_deref(), codecs)?;
        }
        for (state, saved) in states(world).iter().zip(&saved.others) {
            if let Some(saved) = saved {
                state
                    .restore(world, entity, saved)
                    .map_err(NetEngineError::World)?;
            }
        }
        Ok(())
    }
}

/// Sets, inserts or removes one component, if it differs.
fn put(
    world: &mut World,
    entity: EntityId,
    name: &str,
    value: Option<&dyn DynReflect>,
    codecs: &ComponentCodecs,
) -> Result<(), NetEngineError> {
    let failed = |e: concordia_terra::EcsError| {
        NetEngineError::World(format!("putting back {name} of {entity}: {e}"))
    };
    let now = world.get_dyn(entity, name).ok();
    let same = match (now, value) {
        (Some(now), Some(value)) => now.eq_dyn(value),
        (now, value) => now.is_none() && value.is_none(),
    };
    if same {
        return Ok(());
    }
    let Some(value) = value else {
        return world.remove_dyn(entity, name).map(drop).map_err(failed);
    };
    let codec = codecs.get(name).ok_or_else(|| {
        NetEngineError::World(format!("predicted component {name} is not registered"))
    })?;
    codec
        .insert(world, entity, value.clone_dyn())
        .map(drop)
        .map_err(failed)
}

/// How close a value must be to the server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Match {
    /// Within the field's tolerance and the wire's rounding.
    Near,
    /// The very value the server sent.
    Exact,
}

/// Gives `entity` the server's value of every one of `components`' fields, if any of them is
/// further off than `unless` allows; the state outside its components then follows.
pub(super) fn take_servers(
    world: &mut World,
    (net, entity): (NetId, EntityId),
    components: &BTreeSet<&'static str>,
    access: &Access<'_>,
    unless: Match,
) -> Result<(), NetEngineError> {
    let Some(remote) = access.replica.entity(net) else {
        return Ok(());
    };
    let entries: Vec<&ComponentEntry> = components
        .iter()
        .filter_map(|name| access.table.component(name))
        .collect();
    let wrong = |world: &World, entry: &ComponentEntry, matching: Match| {
        let now = world.get_dyn(entity, entry.info.name).ok();
        wrong_fields(now, entry, access.table, remote, matching)
    };
    let mut off = false;
    for entry in &entries {
        off = off || !wrong(world, entry, unless)?.is_empty();
    }
    if !off {
        return Ok(());
    }
    for entry in entries {
        let fields = wrong(world, entry, Match::Exact)?;
        if !fields.is_empty() {
            write_fields(world, entity, entry, &fields)?;
        }
    }
    for state in states(world).iter() {
        state
            .correct(world, entity)
            .map_err(NetEngineError::World)?;
    }
    Ok(())
}

/// Every [`PredictedStates`] member undoes what a re-run tick did to other entities.
pub(super) fn settle(world: &World, dt: f32) {
    for state in states(world).iter() {
        if let Err(e) = state.settle(world, dt) {
            tracing::warn!(target: "concordia::net", "a re-run tick was not settled: {e}");
        }
    }
}

/// The world's [`PredictedStates`] (a cheap copy: they are shared).
fn states(world: &World) -> PredictedStates {
    world
        .resource::<PredictedStates>()
        .cloned()
        .unwrap_or_default()
}

/// The replica's fields of a component that `value` doesn't hold, with the replica's values.
fn wrong_fields(
    value: Option<&dyn DynReflect>,
    entry: &ComponentEntry,
    table: &PropertyTable,
    remote: &ClientEntity,
    matching: Match,
) -> Result<Vec<(Property, Bytes)>, NetEngineError> {
    let sent: Vec<(Property, Bytes)> = table.properties()[entry.first..entry.end]
        .iter()
        .filter_map(|p| Some((*p, remote.property(p.id)?.clone())))
        .collect();
    let Some(value) = value else {
        return Ok(sent);
    };
    let props: Vec<Property> = sent.iter().map(|(p, _)| *p).collect();
    let held = encode_fields(value, entry, &props)?;
    let wrong = sent
        .into_iter()
        .zip(held)
        .filter(|((p, sent), held)| match matching {
            Match::Near => !agrees(held, sent, p),
            Match::Exact => held != sent,
        });
    Ok(wrong.map(|(sent, _)| sent).collect())
}

/// Whether `held` is what the server sent, give or take the field's tolerance and the wire's
/// rounding: the client started from a rounded value itself, so its own may round to the next step.
fn agrees(held: &Bytes, sent: &Bytes, property: &Property) -> bool {
    let rule = property.quantize;
    if held == sent {
        return true;
    }
    if held.len() == sent.len() && property.tolerance > 0.0 && near(held, sent, property.tolerance)
    {
        return true;
    }
    let (Ok(rounded), Ok(half_step)) = (codec::round_trip(held, rule), rule.max_error()) else {
        return false;
    };
    if rounded == sent.as_ref() {
        return true;
    }
    if rule.is_exact() || rounded.len() != sent.len() {
        return false;
    }
    let turned: Vec<u8> = floats(sent).flat_map(|x| (-x).to_le_bytes()).collect();
    // A quaternion and its negative are the same rotation.
    near(&rounded, sent, half_step * STEPS)
        || (matches!(rule, Quantize::Rotation { .. }) && near(&rounded, &turned, half_step * STEPS))
}

/// Whether every number of `a` is within `most` of `b`'s.
fn near(a: &[u8], b: &[u8], most: f32) -> bool {
    floats(a).zip(floats(b)).all(|(a, b)| (a - b).abs() <= most)
}

/// Half steps two values one step apart may differ by, with room for a rebuilt fourth component.
const STEPS: f32 = 4.0;

fn floats(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
}
