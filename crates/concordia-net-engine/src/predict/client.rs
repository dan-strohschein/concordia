//! A client's prediction: runs predicted systems on this tick's inputs, and when a snapshot shows
//! the server had another result for an earlier tick, goes back to it and runs the later ticks again.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_net::session::PlayerId;
use concordia_replication::snapshot::ClientReplica;
use concordia_terra::{
    ComponentCodecs, PredictPass, PredictedSignals, PredictedTick, SystemCtx, World,
};

use super::header::{Processed, is_predicted_for, processed_matches};
use super::history::{Access, Predicted, Record, settle, take_servers};
use super::input::{InputFrame, MAX_INPUT_TICKS, encode_inputs, fits};
use super::smooth::{Drawn, Fades};
use crate::bridge::{LocalValues, PropertyTable};
use crate::config::PredictionSection;
use crate::rpc::{RaisedRpc, RpcCall, RpcRegistry, address, raise_input};
use crate::{NetEngineError, NetMap};

/// What a client's prediction did this session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PredictionStats {
    /// Times the server's state differed and was taken.
    pub corrections: u64,
    /// Ticks run again after corrections.
    pub rerun_ticks: u64,
    /// Corrections with more ticks to run again than the cap, so the server's state was shown.
    pub past_cap: u64,
    /// The component that differed last.
    pub last_component: Option<&'static str>,
}

/// The parts of the client prediction works with.
#[derive(Clone, Copy)]
pub(crate) struct Side<'a> {
    pub(crate) player: PlayerId,
    pub(crate) replica: &'a ClientReplica,
    pub(crate) table: &'a PropertyTable,
    pub(crate) codecs: &'a ComponentCodecs,
    pub(crate) map: &'a NetMap,
    pub(crate) rpcs: &'a RpcRegistry,
    /// The most bytes an INPUTS message may take.
    pub(crate) max_message: usize,
}

impl<'a> Side<'a> {
    fn access(&self) -> Access<'a> {
        Access {
            table: self.table,
            replica: self.replica,
        }
    }
}

/// One tick's inputs: as raised here, and as sent.
struct TickInputs {
    tick: PredictedTick,
    raised: Vec<RaisedRpc>,
    calls: Vec<RpcCall>,
}

/// A client's prediction state.
#[derive(Default)]
pub struct Prediction {
    section: PredictionSection,
    what: Predicted,
    /// The ticks the server hasn't processed, up to the current one.
    inputs: BTreeMap<u64, TickInputs>,
    /// The state after each predicted tick, from the last processed one on.
    records: BTreeMap<u64, Record>,
    /// Signals the last predicted tick left for the next.
    signals: PredictedSignals,
    /// Inputs raised after this tick's prediction, for the next.
    late: Vec<RaisedRpc>,
    /// The newest packet's sequence and header, and whether it was compared yet.
    header: Option<(u64, Option<Processed>)>,
    fresh: bool,
    /// Too many ticks behind: the server's state is shown until it catches up.
    holding: bool,
    fades: Fades,
    stats: PredictionStats,
}

impl Prediction {
    /// Prediction as `section` says (off by default).
    pub fn new(section: PredictionSection) -> Self {
        Self {
            section,
            ..Self::default()
        }
    }

    /// What it did so far.
    pub fn stats(&self) -> &PredictionStats {
        &self.stats
    }

    /// The entities it predicts now.
    pub fn entities(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.what.entities.values().copied()
    }

    /// True while too many ticks are unprocessed to predict, so the server's state is shown.
    pub fn is_holding(&self) -> bool {
        self.holding
    }

    /// Client ticks the server hasn't processed.
    pub fn unprocessed(&self) -> usize {
        self.inputs.len()
    }

    /// Whether prediction is on.
    pub(crate) fn enabled(&self) -> bool {
        self.section.enabled
    }

    /// Notes the header of applied packet `sequence`.
    pub(crate) fn on_header(&mut self, sequence: u64, header: Option<Processed>) {
        // An older packet arriving late may still complete the state the newest header is about.
        self.fresh = true;
        if self.header.is_none_or(|(newest, _)| sequence > newest) {
            self.header = Some((sequence, header));
        }
    }

    /// Keeps the predicted inputs among `raised` for the next tick; returns the rest.
    pub(crate) fn keep_late(
        &mut self,
        rpcs: &RpcRegistry,
        raised: Vec<RaisedRpc>,
    ) -> Vec<RaisedRpc> {
        let (inputs, others) = self.split(rpcs, raised);
        self.late.extend(inputs);
        others
    }

    /// This tick: updates what is predicted, corrects past ticks, and runs the predicted systems on
    /// the inputs among `raised`. Returns the RPCs that are no predicted inputs.
    pub(crate) fn predict(
        &mut self,
        world: &mut World,
        ctx: &SystemCtx<'_>,
        pass: &mut PredictPass<'_>,
        side: &Side<'_>,
        raised: Vec<RaisedRpc>,
    ) -> Vec<RaisedRpc> {
        self.fades.advance(world, ctx.dt);
        self.track(world, side, pass.writes());
        let mut all = std::mem::take(&mut self.late);
        all.extend(raised);
        let (inputs, others) = self.split(side.rpcs, all);
        if self.what.entities.is_empty() {
            self.forget();
            return others;
        }
        let tick = PredictedTick {
            tick: ctx.tick,
            dt: ctx.dt,
            dt_exact: ctx.dt_exact,
        };
        self.push(world, side, tick, inputs);
        self.reconcile(world, pass, side, ctx.tick.0);
        if !self.holding {
            self.run(world, pass, side, ctx.tick.0, false);
        }
        others
    }

    /// The INPUTS message for this tick, if anything is predicted.
    pub(crate) fn message(&self, max: usize) -> Option<Result<Bytes, NetEngineError>> {
        let (&newest, _) = self.inputs.last_key_value()?;
        let ticks = self.inputs.values().map(|i| i.calls.clone()).collect();
        Some(encode_inputs(&InputFrame { newest, ticks }, max))
    }

    /// Stops predicting everything in `world` (the session ended).
    pub(crate) fn release(world: &mut World) {
        concordia_terra::set_tagged::<concordia_terra::Predicted>(world, []);
        let faded: Vec<EntityId> = world
            .entities_with::<concordia_scene::builtin::PresentedOffset>()
            .collect();
        for entity in faded {
            let _ = world.remove::<concordia_scene::builtin::PresentedOffset>(entity);
        }
        world.remove_resource::<LocalValues>();
    }

    /// Splits off the calls that are inputs of a predicted entity.
    fn split(
        &self,
        rpcs: &RpcRegistry,
        raised: Vec<RaisedRpc>,
    ) -> (Vec<RaisedRpc>, Vec<RaisedRpc>) {
        let targets: BTreeSet<EntityId> = self.entities().collect();
        raised.into_iter().partition(|r| {
            let marked = rpcs.get(r.rpc).is_some_and(|e| e.rpc().predicted);
            marked && targets.contains(&r.target)
        })
    }

    /// Brings the predicted set up to date with what the server lets this player predict. An
    /// entity that leaves it gets the server's values again.
    fn track(&mut self, world: &mut World, side: &Side<'_>, components: BTreeSet<&'static str>) {
        let entities: BTreeMap<_, _> = side
            .replica
            .entities()
            .filter(|(_, e)| is_predicted_for(side.player, side.table, e))
            .filter_map(|(net, _)| Some((net, side.map.entity(net)?)))
            .filter(|(_, e)| world.contains(*e))
            .collect();
        concordia_terra::set_tagged::<concordia_terra::Predicted>(
            world,
            entities.values().copied(),
        );
        let now = Predicted {
            entities,
            components,
        };
        let before = std::mem::replace(&mut self.what, now);
        for (net, entity) in before.entities {
            if self.what.entities.get(&net) != Some(&entity) {
                self.fades.stop(world, entity);
                keep_here(world, entity, BTreeSet::new());
                if world.contains(entity) {
                    warn_failed(take_servers(
                        world,
                        (net, entity),
                        &before.components,
                        &side.access(),
                    ));
                }
            }
        }
        for entity in self.what.entities.values().copied().collect::<Vec<_>>() {
            keep_here(world, entity, self.what.components.clone());
        }
    }

    /// Nothing is predicted: old ticks mean nothing any more.
    fn forget(&mut self) {
        self.inputs.clear();
        self.records.clear();
        self.signals = PredictedSignals::default();
        self.holding = false;
    }

    /// Adds this tick's inputs; one that can't be sent is refused here too.
    fn push(
        &mut self,
        world: &World,
        side: &Side<'_>,
        tick: PredictedTick,
        raised: Vec<RaisedRpc>,
    ) {
        let mut now = TickInputs {
            tick,
            raised: Vec::new(),
            calls: Vec::new(),
        };
        for rpc in raised.into_iter().filter(|r| world.contains(r.target)) {
            let Some(call) = address(&rpc, side.map) else {
                continue;
            };
            now.calls.push(call);
            match fits(&now.calls, side.max_message) {
                Ok(true) => now.raised.push(rpc),
                Ok(false) => {
                    now.calls.pop();
                    tracing::warn!(target: "concordia::net", rpc = rpc.rpc, "input dropped: one tick's inputs must fit one message");
                }
                Err(e) => {
                    now.calls.pop();
                    crate::driver::warn("input not encoded", &e);
                }
            }
        }
        self.inputs.insert(tick.tick.0, now);
        while self.inputs.len() > MAX_INPUT_TICKS {
            self.inputs.pop_first();
        }
    }

    /// Runs the predicted systems on `tick`'s inputs and keeps the result.
    fn run(
        &mut self,
        world: &mut World,
        pass: &mut PredictPass<'_>,
        side: &Side<'_>,
        tick: u64,
        again: bool,
    ) {
        let Some(inputs) = self.inputs.get(&tick) else {
            return;
        };
        self.signals.scope(world, |world| {
            for rpc in &inputs.raised {
                if let Err(e) = raise_input(world, side.rpcs, rpc) {
                    crate::driver::warn("input not applied", &e);
                }
            }
        });
        pass.run(world, inputs.tick, again, &mut self.signals);
        if again {
            settle(world, inputs.tick.dt);
        }
        let record = Record::take(world, &self.what, &self.signals);
        self.records.insert(tick, record);
    }

    /// Compares the state after the input tick the server processed last with what was predicted
    /// for it, and corrects the ticks since when they differ. `now` hasn't run yet.
    fn reconcile(
        &mut self,
        world: &mut World,
        pass: &mut PredictPass<'_>,
        side: &Side<'_>,
        now: u64,
    ) {
        if let Some(processed) = self.take_processed(side, now) {
            self.inputs.retain(|tick, _| *tick > processed);
            self.records.retain(|tick, _| *tick >= processed);
            // Every tick up to `now`, which hasn't run.
            let behind = self.inputs.len().saturating_sub(1);
            let past_cap = behind > self.section.max_rerun_ticks as usize;
            if self.holding && past_cap {
                self.show_servers(world, side);
            } else if self.holding || self.disagrees(processed, side) {
                let drawn = Drawn::of(world, self.entities());
                match past_cap {
                    true => self.hold(world, side),
                    false => self.correct(world, pass, side, processed, now),
                }
                self.fades
                    .start(world, drawn, self.section.smoothing_seconds());
            }
        }
        if !self.holding && self.inputs.len() >= MAX_INPUT_TICKS {
            tracing::warn!(target: "concordia::net", "the server processed no input for {MAX_INPUT_TICKS} ticks; showing its state");
            self.hold(world, side);
        }
    }

    /// The newest input tick the server processed, once its whole state is here and before `now`.
    fn take_processed(&mut self, side: &Side<'_>, now: u64) -> Option<u64> {
        if !self.fresh {
            return None;
        }
        let (_, header) = self.header?;
        let processed = header?;
        if processed.tick >= now
            || !processed_matches(processed, side.player, side.table, side.replica)
        {
            return None;
        }
        self.fresh = false;
        Some(processed.tick)
    }

    /// Whether the server's state differs from what was predicted for `tick`; logs and counts it.
    fn disagrees(&mut self, tick: u64, side: &Side<'_>) -> bool {
        let Some(record) = self.records.get(&tick) else {
            return false;
        };
        match record.differing(&self.what, &side.access()) {
            Ok(None) => false,
            Ok(Some(component)) => {
                tracing::debug!(target: "concordia::net", tick, component, "prediction corrected");
                self.stats.corrections += 1;
                self.stats.last_component = Some(component);
                true
            }
            Err(e) => {
                crate::driver::warn("prediction not compared", &e);
                false
            }
        }
    }

    /// Goes back to `from`, takes the server's state there, and runs the ticks up to `now` again.
    fn correct(
        &mut self,
        world: &mut World,
        pass: &mut PredictPass<'_>,
        side: &Side<'_>,
        from: u64,
        now: u64,
    ) {
        self.holding = false;
        let record = self.records.remove(&from);
        for (net, entity) in self.what.entities.clone() {
            if let Some(record) = &record {
                warn_failed(record.restore(world, entity, side.codecs));
            }
            let link = (net, entity);
            warn_failed(take_servers(
                world,
                link,
                &self.what.components,
                &side.access(),
            ));
        }
        self.signals = record.map(|r| r.signals()).unwrap_or_default();
        self.records.clear();
        let base = Record::take(world, &self.what, &self.signals);
        self.records.insert(from, base);
        let later: Vec<u64> = self.inputs.range(..now).map(|(tick, _)| *tick).collect();
        self.stats.rerun_ticks += later.len() as u64;
        for tick in later {
            self.run(world, pass, side, tick, true);
        }
    }

    /// Stops predicting and shows the server's state until it is within the cap again.
    fn hold(&mut self, world: &mut World, side: &Side<'_>) {
        self.stats.past_cap += 1;
        self.holding = true;
        self.records.clear();
        self.signals = PredictedSignals::default();
        self.show_servers(world, side);
    }

    fn show_servers(&self, world: &mut World, side: &Side<'_>) {
        for (net, entity) in &self.what.entities {
            let link = (*net, *entity);
            warn_failed(take_servers(
                world,
                link,
                &self.what.components,
                &side.access(),
            ));
        }
    }
}

/// Keeps `components` of `entity` from being overwritten by snapshots.
fn keep_here(world: &mut World, entity: EntityId, components: BTreeSet<&'static str>) {
    if let Some(local) = LocalValues::of(world) {
        local.keep(entity, components);
    }
}

fn warn_failed(result: Result<(), NetEngineError>) {
    if let Err(e) = result {
        crate::driver::warn("predicted state not written", &e);
    }
}
