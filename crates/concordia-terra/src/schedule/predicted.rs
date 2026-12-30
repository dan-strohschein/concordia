//! The prediction pass (M22 22.3a, ADR-0462): a client's [`Predictor`] runs the `.predicted()`
//! nodes when it wants to, over predicted entities only, with signals of their own.

use std::collections::BTreeSet;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::Tick;

use super::{Node, PhasePlan, Schedule, SystemCtx, flush};
use crate::command::CommandBuffer;
use crate::net_side::{NetRunRole, NetSide, Predicted, PredictedRun};
use crate::processor::Phase;
use crate::signal::SignalQueue;
use crate::world::World;

/// Decides what a client predicts and when: called once a tick on a client, after `PrePhysics`
/// (so this tick's inputs are raised) and before `Physics`.
pub trait Predictor: Send {
    /// Predicts this tick, re-running earlier ones with `pass` as needed.
    fn predict(&mut self, world: &mut World, ctx: &SystemCtx<'_>, pass: &mut PredictPass<'_>);
}

/// One tick of the prediction pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredictedTick {
    /// The client's tick.
    pub tick: Tick,
    /// Its simulated seconds.
    pub dt: f32,
    /// The same, at full precision.
    pub dt_exact: f64,
}

/// Signals of the prediction pass, apart from the world's: what predicted systems raise reaches
/// them in the next predicted tick and nobody else.
#[derive(Clone, Default)]
pub struct PredictedSignals(SignalQueue);

impl std::fmt::Debug for PredictedSignals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PredictedSignals")
    }
}

impl PredictedSignals {
    /// Runs `f` on `world` with these signals in place of its own: raise a tick's inputs here.
    pub fn scope<T>(&mut self, world: &mut World, f: impl FnOnce(&mut World) -> T) -> T {
        std::mem::swap(&mut world.signals, &mut self.0);
        let out = f(world);
        std::mem::swap(&mut world.signals, &mut self.0);
        out
    }
}

/// Runs a schedule's predicted nodes, for a [`Predictor`].
pub struct PredictPass<'a> {
    schedule: &'a mut Schedule,
    phases: &'a [PhasePlan],
    jobs: &'a JobSystem,
}

impl PredictPass<'_> {
    /// The simulation components predicted nodes may write on `entity`, by stable name.
    pub fn writes(&self, world: &World, entity: EntityId) -> BTreeSet<&'static str> {
        let touches = |node: &&Node| {
            let needs = node.predicted_needs();
            needs.is_none_or(|name| world.get_dyn(entity, name).is_ok())
        };
        let predicted = self.schedule.nodes.iter();
        predicted
            .filter(|n| n.side() == NetSide::Predicted)
            .filter(touches)
            .flat_map(Node::declared_writes)
            .collect()
    }

    /// Runs every predicted node once, in phase order, over entities with [`Predicted`];
    /// `again` says this tick was predicted before. `signals` raised since the last tick are
    /// delivered. Commands that spawn, despawn or touch other entities are dropped.
    pub fn run(
        &mut self,
        world: &mut World,
        tick: PredictedTick,
        again: bool,
        signals: &mut PredictedSignals,
    ) {
        let ctx = SystemCtx {
            jobs: self.jobs,
            tick: tick.tick,
            dt: tick.dt,
            dt_exact: tick.dt_exact,
            role: NetRunRole::Client,
            predicted: match again {
                true => PredictedRun::Again,
                false => PredictedRun::First,
            },
        };
        signals.scope(world, |world| {
            world.signals.deliver(&world.entities);
            for phase in self.phases {
                self.schedule.run_predicted_phase(world, phase, &ctx);
            }
            world.signals.enter_phase(None, &world.entities);
        });
    }
}

impl Schedule {
    /// Sets who predicts on a client (nothing does without one, or as another role).
    pub fn set_predictor(&mut self, predictor: impl Predictor + 'static) -> &mut Self {
        self.predictor = Some(Box::new(predictor));
        self
    }

    /// Runs the predictor, if this is a client that has one.
    pub(super) fn run_predictor(
        &mut self,
        world: &mut World,
        ctx: &SystemCtx<'_>,
        phases: &[PhasePlan],
    ) {
        if self.role != NetRunRole::Client {
            return;
        }
        let Some(mut predictor) = self.predictor.take() else {
            return;
        };
        let mut pass = PredictPass {
            schedule: self,
            phases,
            jobs: ctx.jobs,
        };
        predictor.predict(world, ctx, &mut pass);
        self.predictor = Some(predictor);
    }

    fn run_predicted_phase(&mut self, world: &mut World, phase: &PhasePlan, ctx: &SystemCtx<'_>) {
        world
            .signals
            .enter_phase(Some(phase.phase), &world.entities);
        let mut buffers = Vec::new();
        for wave in &phase.waves {
            self.run_wave(world, wave, ctx, &mut buffers);
        }
        buffers.sort_by_key(|(node, _)| phase.order.iter().position(|o| o == node));
        let kept: Vec<CommandBuffer> = buffers
            .into_iter()
            .map(|(_, buffer)| buffer.only_on(|id| is_predicted(world, id)))
            .collect();
        // Spawns were dropped, so no id is ever taken.
        let mut ids = DeterministicIdGen::new(ctx.tick.0);
        flush(world, kept.into_iter(), &mut ids);
    }
}

fn is_predicted(world: &World, id: EntityId) -> bool {
    world.get::<Predicted>(id).is_some()
}

/// The phases a predicted node may run in: presentation derives from the predicted state.
pub(super) fn allowed_in(phase: Phase) -> bool {
    phase != Phase::Presentation
}
