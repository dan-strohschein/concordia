//! `vfx.triggers`: the Presentation-phase system that turns `VfxEffect` changes and `VfxBurst`
//! signals into each instance's `VfxRuntime`, and advances the particle clock.
//!
//! It is exclusive (as `cloth.step`): a declared Presentation processor may receive signals
//! (ADR-0063 rule 4 restricts only component and resource access) but gets no command buffer,
//! so it couldn't give a new effect its `VfxRuntime`. It writes nothing but `VfxRuntime`.
//! Being exclusive, it skips inactive effects itself (`InactiveInHierarchy`, ADR-0442): their
//! runtime is kept but doesn't advance, and bursts sent to them are dropped.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_terra::{InactiveInHierarchy, QueryFilter, SystemCtx, Without, World};

use crate::engine::clock::VfxPlay;
use crate::engine::component::{PendingBurst, VfxBurst, VfxEffect, VfxReset, VfxRuntime};
use crate::engine::reload::KernelGenerations;

/// The system's name.
pub const TRIGGERS: &str = "vfx.triggers";

/// What the system last saw of an effect, to tell restarts and changes.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    effect: AssetRef,
    seed: Option<u64>,
    playing: bool,
}

impl Seen {
    fn of(effect: &VfxEffect) -> Self {
        Self {
            effect: effect.effect.clone(),
            seed: effect.seed,
            playing: effect.playing,
        }
    }

    /// Whether going from `self` to `now` restarts the instance.
    fn restarts(&self, now: &Seen) -> bool {
        self.effect != now.effect || self.seed != now.seed || (!self.playing && now.playing)
    }
}

/// Every effect passing `F`, with what the system sees of it, in id order.
fn effects<F: QueryFilter>(world: &mut World) -> Vec<(EntityId, Seen)> {
    let mut out = Vec::new();
    if let Ok(mut q) = world.query_filtered::<&VfxEffect, F>() {
        q.for_each(world, |id, e| out.push((id, Seen::of(e))));
    }
    out.sort_by_key(|(id, _)| *id);
    out
}

/// The system's state between ticks (outside the world).
#[derive(Debug)]
pub(crate) struct Triggers {
    play: VfxPlay,
    session_seed: u64,
    kernels: KernelGenerations,
    seen: BTreeMap<EntityId, Seen>,
}

impl Triggers {
    pub(crate) fn new(play: VfxPlay, session_seed: u64, kernels: KernelGenerations) -> Self {
        Self {
            play,
            session_seed,
            kernels,
            seen: BTreeMap::new(),
        }
    }

    /// One tick: delivered bursts join their active instances, then the clock and every active
    /// instance's time advance by the scaled step (nothing advances while frozen).
    pub(crate) fn tick(&mut self, world: &mut World, ctx: &SystemCtx<'_>) {
        let all = effects::<()>(world);
        self.kernels
            .set_in_play(all.iter().map(|(_, s)| s.effect.clone()).collect());
        self.drop_gone(world, &all);
        let effects = effects::<Without<InactiveInHierarchy>>(world);
        let resets: std::collections::BTreeSet<EntityId> = world
            .signals::<VfxReset>()
            .iter()
            .map(|(id, _)| *id)
            .collect();
        let mut bursts: BTreeMap<EntityId, Vec<VfxBurst>> = BTreeMap::new();
        for (id, burst) in world.signals::<VfxBurst>() {
            bursts.entry(*id).or_default().push(burst.clone());
        }
        let next = self.play.next_step();
        let step = self.play.advance(ctx.tick.0, ctx.dt);
        let keep_after = self
            .play
            .steps()
            .saturating_sub(u64::from(self.play.max_catch_up_ticks().get()));
        let mut updates = Vec::with_capacity(effects.len());
        for (id, now) in effects {
            let mut runtime = world
                .get::<VfxRuntime>(id)
                .cloned()
                .unwrap_or_else(|| VfxRuntime {
                    session_seed: self.session_seed,
                    ..VfxRuntime::default()
                });
            let before = self.seen.get(&id);
            let reset = now.playing && resets.contains(&id);
            if reset || before.is_some_and(|before| before.restarts(&now)) {
                runtime = VfxRuntime {
                    generation: runtime.generation.wrapping_add(1),
                    session_seed: self.session_seed,
                    ..VfxRuntime::default()
                };
            }
            if now.playing {
                runtime
                    .bursts
                    .extend(bursts.get(&id).into_iter().flatten().map(|b| PendingBurst {
                        emitter: b.emitter.clone(),
                        count: b.count,
                        step: next,
                    }));
            }
            runtime.bursts.retain(|b| b.step > keep_after);
            if let Some(step) = step {
                runtime.local_time += f64::from(step.dt);
            }
            self.seen.insert(id, now);
            updates.push((id, runtime));
        }
        for (id, runtime) in updates {
            if let Err(e) = world.insert(id, runtime) {
                tracing::warn!(target: "concordia::vfx", entity = %id, error = %e, "effect runtime not written");
            }
        }
    }

    /// Removes the runtime of entities whose `VfxEffect` is gone.
    fn drop_gone(&mut self, world: &mut World, effects: &[(EntityId, Seen)]) {
        let mut stale = Vec::new();
        if let Ok(mut q) = world.query::<&VfxRuntime>() {
            q.for_each(world, |id, _| stale.push(id));
        }
        for id in stale {
            if effects.binary_search_by_key(&id, |(e, _)| *e).is_err() {
                let _ = world.remove::<VfxRuntime>(id);
                self.seen.remove(&id);
            }
        }
    }
}
