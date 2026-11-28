//! Recording and playing destruction caches in the play world (M8 8.6, ADR-0181). Both live in
//! play-world resources (never hashed); the destruction system plays caches first each tick and
//! records last.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_assets::PieceRenderer;
use concordia_core::id::EntityId;
use concordia_physics::{Collider, ContactReports, RigidBody};
use concordia_scene::builtin::{Transform, Velocity};
use concordia_terra::{EcsError, SimClock, World};

use crate::cache::{Cache, PartState, Recorder};
use crate::prepared::Prepared;
use crate::{Breakable, Fragment, Played};

/// Breakables being recorded, by their (authored) entity.
#[derive(Debug, Clone, Default)]
pub(crate) struct Recordings(pub(crate) BTreeMap<EntityId, Recording>);

/// One recording: the cache so far and the parts it follows.
#[derive(Debug, Clone)]
pub(crate) struct Recording {
    /// The cache's name in the recipe.
    pub(crate) name: String,
    /// The recipe's path.
    pub(crate) recipe: String,
    /// The samples so far.
    pub(crate) recorder: Recorder,
    /// The breakable's parts alive after the last tick recorded.
    pub(crate) alive: BTreeSet<EntityId>,
    /// The replay recorded alongside, if any.
    pub(crate) replay: Option<String>,
    /// The play clock's tick at the first sample.
    pub(crate) first: Option<u64>,
    /// A rebuild's recording: the clock tick of its first sample, and how many it takes.
    pub(crate) armed: Option<(u64, u32)>,
}

/// A rebuild waiting for its replay's play session (engine state, `destruction.rebuild`).
#[derive(Debug, Default)]
pub(crate) struct PendingRebuild(pub(crate) Option<(EntityId, Recording)>);

/// Arms the pending rebuild's recorder in a new play world.
pub(crate) fn arm(pending: &mut PendingRebuild, world: &mut World) {
    let Some((entity, recording)) = pending.0.take() else {
        return;
    };
    let mut all = world.resource::<Recordings>().cloned().unwrap_or_default();
    all.0.insert(entity, recording);
    world.insert_resource(all);
}

/// Breakables playing a cache, by their (authored) entity.
#[derive(Debug, Clone, Default)]
pub(crate) struct Playbacks(pub(crate) BTreeMap<EntityId, Playback>);

/// One playback.
#[derive(Debug, Clone)]
pub(crate) struct Playback {
    /// The cache's name in the recipe.
    pub(crate) name: String,
    /// The cache.
    pub(crate) cache: Arc<Cache>,
    /// The next cache tick to show.
    pub(crate) tick: u32,
    /// The cache tick at which parts become simulated again.
    pub(crate) live_at: Option<u32>,
    /// The breakable as authored (restored on its entity when it goes live whole).
    pub(crate) breakable: Breakable,
    /// Its body, the template for every live part.
    pub(crate) body: RigidBody,
    /// Its renderer, the template for every part shown.
    pub(crate) drawn: Option<PieceRenderer>,
    /// Parts in the play world now.
    pub(crate) shown: BTreeSet<EntityId>,
}

/// Takes `id` out of simulation for playback: its fragment, body and collision go.
pub(crate) fn stop_simulating(world: &mut World, id: EntityId) -> Result<(), EcsError> {
    world.remove::<Fragment>(id)?;
    world.remove::<Collider>(id)?;
    world.remove::<RigidBody>(id)?;
    world.remove::<Velocity>(id)?;
    world.remove::<ContactReports>(id)?;
    world.remove::<Breakable>(id).map(drop)
}

/// Shows each playback's next tick, or switches its parts to live simulation at `live_at`.
pub(crate) fn play(world: &mut World, prepared: &mut dyn FnMut(&str) -> Option<Arc<Prepared>>) {
    let Some(Playbacks(mut all)) = world.resource::<Playbacks>().cloned() else {
        return;
    };
    let mut done = Vec::new();
    for (&origin, playback) in &mut all {
        let result = match playback.live_at == Some(playback.tick) {
            true => {
                done.push(origin);
                go_live(world, origin, playback, prepared)
            }
            false => show(world, playback),
        };
        if let Err(e) = result {
            tracing::warn!(target: "concordia::destruction", %origin, error = %e, "cache playback stopped");
            done.push(origin);
        }
    }
    for origin in done {
        all.remove(&origin);
    }
    world.insert_resource(Playbacks(all));
}

/// The cache tick a playback shows: its next one, held at the last.
fn shown_tick(playback: &Playback) -> u32 {
    playback.tick.min(playback.cache.ticks.saturating_sub(1))
}

/// Places every part the cache holds at the playback's tick; parts it no longer holds go.
fn show(world: &mut World, playback: &mut Playback) -> Result<(), EcsError> {
    let tick = shown_tick(playback);
    let posed = playback.cache.at(tick);
    let now: BTreeSet<EntityId> = posed.iter().map(|p| p.id).collect();
    for gone in playback.shown.difference(&now) {
        if world.contains(*gone) {
            world.despawn(*gone)?;
        }
    }
    for part in &posed {
        if !world.contains(part.id) {
            world.spawn_with_id(part.id)?;
        }
        if !playback.shown.contains(&part.id) || world.get::<PieceRenderer>(part.id).is_none() {
            crate::looks::draw_part(world, part.id, playback.drawn.as_ref(), part.pieces)?;
        }
        world.insert(part.id, part.transform)?;
        world.insert(
            part.id,
            Played {
                cache: playback.name.clone(),
                tick,
            },
        )?;
    }
    playback.shown = now;
    playback.tick = (playback.tick + 1).min(playback.cache.ticks);
    Ok(())
}

/// Makes every part at the playback's tick a live fragment again, with its latest keyframe's
/// velocity and fragment state.
fn go_live(
    world: &mut World,
    origin: EntityId,
    playback: &mut Playback,
    prepared: &mut dyn FnMut(&str) -> Option<Arc<Prepared>>,
) -> Result<(), EcsError> {
    show(world, playback)?;
    let tick = shown_tick(playback);
    for part in playback.cache.at(tick) {
        let Some(key) = playback.cache.keyframe(part.id, tick) else {
            continue;
        };
        let Some(p) = prepared(&key.fragment.recipe) else {
            continue;
        };
        world.remove::<Played>(part.id)?;
        world.insert(part.id, key.velocity)?;
        if part.id == origin {
            world.insert(origin, playback.breakable.clone())?;
        }
        crate::system::attach(
            world,
            part.id,
            &p,
            key.fragment.clone(),
            playback.body.clone(),
        )?;
    }
    Ok(())
}

/// Samples every recording's parts after this tick: the parts it followed, and the parts split
/// off any of them that went (their ids derive from the parent and lowest piece).
pub(crate) fn record(world: &mut World) {
    let Some(Recordings(mut all)) = world.resource::<Recordings>().cloned() else {
        return;
    };
    let fragments = fragments(world);
    let clock = world.resource::<SimClock>().map_or(0, |c| c.tick.0);
    for recording in all.values_mut() {
        if let Some((from, ticks)) = recording.armed
            && (clock < from || recording.recorder.ticks() >= ticks)
        {
            continue;
        }
        recording.first.get_or_insert(clock);
        let gone: Vec<EntityId> = recording
            .alive
            .iter()
            .copied()
            .filter(|id| !fragments.contains_key(id))
            .collect();
        let ours = |id: &EntityId, f: &Fragment| {
            recording.alive.contains(id)
                || gone
                    .iter()
                    .any(|&parent| crate::system::child_id(parent, f.pieces[0]) == *id)
        };
        let parts: Vec<PartState> = fragments
            .iter()
            .filter(|(id, (f, ..))| !f.pieces.is_empty() && ours(id, f))
            .map(|(&id, (f, t, v))| PartState {
                id,
                transform: *t,
                velocity: *v,
                fragment: f.clone(),
            })
            .collect();
        recording.alive = parts.iter().map(|p| p.id).collect();
        recording.recorder.push(parts);
    }
    world.insert_resource(Recordings(all));
}

/// Every fragment with its transform and velocity, by id.
fn fragments(world: &mut World) -> BTreeMap<EntityId, (Fragment, Transform, Velocity)> {
    let mut found = Vec::new();
    if let Ok(mut q) = world.query::<(&Fragment, &Transform)>() {
        q.for_each(world, |id, (f, t)| found.push((id, f.clone(), *t)));
    }
    found
        .into_iter()
        .map(|(id, f, t)| {
            let v = world.get::<Velocity>(id).copied().unwrap_or_default();
            (id, (f, t, v))
        })
        .collect()
}
