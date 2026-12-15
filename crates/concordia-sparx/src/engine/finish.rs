//! `vfx.finish` (M21 21.40, ADR-0455): the FrameEnd-phase system that restarts effects a
//! `VfxReset` names (turning them on) and ends finite effects the
//! way Niagara completes a system (deactivating it, or destroying it with `bAutoDestroy`) and
//! Godot's `one_shot` turns `emitting` off. An effect's age is simulation data (`VfxAge`, game
//! seconds while it plays) and its length is [`effect_duration`] of the effect asset with the
//! instance's overrides, never a GPU read-back, so a finish lands on the same tick in every run
//! and gameplay reads "alive" as `VfxEffect.playing`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use concordia_assets::{AssetKind, AssetRef, AssetSource, decode};
use concordia_core::id::EntityId;
use concordia_terra::{InactiveInHierarchy, SystemCtx, Without, World};

use crate::engine::component::{EffectFinish, VfxAge, VfxEffect, VfxReset};
use crate::engine::duration::{EffectDuration, effect_duration};
use crate::format::Effect;

/// The system's name.
pub const FINISH: &str = "vfx.finish";

/// The effect assets `vfx.finish` measures, loaded outside the tick by the module (after each
/// advance) from the asset database; `None` marks one that failed to load.
#[derive(Debug, Clone, Default)]
pub struct EffectLibrary(Arc<Mutex<BTreeMap<AssetRef, Option<Arc<Effect>>>>>);

impl EffectLibrary {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<AssetRef, Option<Arc<Effect>>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The effect `reference` names, once loaded.
    pub fn get(&self, reference: &AssetRef) -> Option<Arc<Effect>> {
        self.lock().get(reference).cloned().flatten()
    }

    /// Adds `effect` under `reference` (tests and hosts without a database).
    pub fn insert(&self, reference: AssetRef, effect: Effect) {
        self.lock().insert(reference, Some(Arc::new(effect)));
    }

    /// Loads, from `source` (the asset database, with the play world's transient effects in
    /// front), every effect in `wanted` not tried before.
    pub fn load_missing(&self, wanted: &[AssetRef], source: &mut dyn AssetSource) {
        let mut known = self.lock();
        for reference in wanted {
            if known.contains_key(reference) {
                continue;
            }
            let effect = source
                .artifact(reference, AssetKind::VfxEffect)
                .and_then(|bytes| decode::<Effect>(&bytes).map_err(|e| e.to_string()))
                .inspect_err(|e| {
                    tracing::warn!(target: "concordia::vfx", effect = %reference, error = %e, "an effect with a finish couldn't be loaded; it won't finish");
                })
                .ok()
                .map(Arc::new);
            known.insert(reference.clone(), effect);
        }
    }
}

/// The effects with a `finish` other than `Keep` in `world` (their assets, for loading).
pub fn finishing_effects(world: &World) -> Vec<AssetRef> {
    let mut out: Vec<AssetRef> = world
        .entities_with::<VfxEffect>()
        .filter_map(|id| world.get::<VfxEffect>(id))
        .filter(|e| !e.finish.is_keep())
        .map(|e| e.effect.clone())
        .collect();
    out.sort_by_key(ToString::to_string);
    out.dedup();
    out
}

/// One tick: every active effect with a `finish` ages by the tick's game seconds while it plays
/// (from zero after a restart) and, once past its duration, stops or is despawned.
pub(crate) fn tick(world: &mut World, ctx: &SystemCtx<'_>, library: &EffectLibrary) {
    let resets = reset(world);
    let mut effects: Vec<(EntityId, VfxEffect)> = Vec::new();
    if let Ok(mut q) = world.query_filtered::<&VfxEffect, Without<InactiveInHierarchy>>() {
        q.for_each(world, |id, e| {
            if !e.finish.is_keep() {
                effects.push((id, e.clone()));
            }
        });
    }
    effects.sort_by_key(|(id, _)| *id);
    let mut despawn = Vec::new();
    for (id, effect) in effects {
        let before = world.get::<VfxAge>(id).cloned().unwrap_or_default();
        let restarted = resets.binary_search(&id).is_ok();
        let age = match restarted {
            true => aged(&VfxAge::default(), true, ctx.dt_exact),
            false => aged(&before, effect.playing, ctx.dt_exact),
        };
        let done = age.playing && is_finished(&effect, age.seconds, library);
        match (done, effect.finish) {
            (true, EffectFinish::Despawn) => despawn.push(id),
            (true, _) => {
                if let Some(e) = world.get_mut::<VfxEffect>(id) {
                    e.playing = false;
                }
                set_age(world, id, &before, VfxAge::default());
            }
            (false, _) => set_age(world, id, &before, age),
        }
    }
    for root in despawn {
        for id in concordia_scene::builtin::subtree(world, root)
            .into_iter()
            .rev()
        {
            let _ = world.despawn(id);
        }
    }
}

/// Turns on every effect a `VfxReset` names (`vfx.triggers` restarts it from the beginning
/// this tick); the ids, sorted.
fn reset(world: &mut World) -> Vec<EntityId> {
    let mut ids: Vec<EntityId> = world
        .signals::<VfxReset>()
        .iter()
        .map(|(id, _)| *id)
        .collect();
    ids.sort();
    ids.dedup();
    for id in &ids {
        if let Some(e) = world.get_mut::<VfxEffect>(*id)
            && !e.playing
        {
            e.playing = true;
        }
    }
    ids
}

/// The age after a tick of `dt` seconds: zero on the tick it starts playing.
fn aged(before: &VfxAge, playing: bool, dt: f64) -> VfxAge {
    match (playing, before.playing) {
        (false, _) => VfxAge::default(),
        (true, false) => VfxAge {
            seconds: 0.0,
            playing: true,
        },
        (true, true) => VfxAge {
            seconds: before.seconds + dt.max(0.0),
            playing: true,
        },
    }
}

/// Whether `effect`, `seconds` old, is past its finite duration (unknown or endless: never); a
/// prewarmed effect started its warmup's seconds in.
fn is_finished(effect: &VfxEffect, seconds: f64, library: &EffectLibrary) -> bool {
    let Some(asset) = library.get(&effect.effect) else {
        return false;
    };
    let warmed = match effect.prewarm {
        true => warmup_seconds(&asset),
        false => 0.0,
    };
    matches!(effect_duration(&asset, &effect.params), Ok(EffectDuration::Finite(d)) if seconds + warmed >= d)
}

/// The seconds an effect's warmup simulates (its steps times their length).
pub fn warmup_seconds(effect: &Effect) -> f64 {
    crate::format::warmup_steps(effect.warmup).map_or(0.0, |(n, dt)| f64::from(n) * f64::from(dt))
}

/// Writes `age` when it changed (an unchanged component isn't rewritten).
fn set_age(world: &mut World, id: EntityId, before: &VfxAge, age: VfxAge) {
    if *before != age || world.get::<VfxAge>(id).is_none() {
        let _ = world.insert(id, age);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_starts_at_zero_and_counts_while_playing() {
        let start = aged(&VfxAge::default(), true, 0.5);
        assert_eq!(start.seconds, 0.0);
        let later = aged(&start, true, 0.5);
        assert_eq!(later.seconds, 0.5);
        assert_eq!(aged(&later, false, 0.5), VfxAge::default());
    }
}
