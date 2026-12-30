//! A client's prediction: runs predicted systems on this tick's inputs, and when a snapshot shows
//! the server had another result for an earlier tick, goes back to it and runs the later ticks again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_net::session::PlayerId;
use concordia_replication::NetId;
use concordia_replication::snapshot::ClientReplica;
use concordia_terra::{
    ComponentCodecs, PredictPass, PredictedSignals, PredictedTick, SystemCtx, World,
};

use super::actions::{Started, Unsettled, asked};
use super::cosmetics::Cosmetics;
use super::header::{Processed, is_predicted_for, processed_matches};
use super::history::{Access, Match, Own, Predicted, Record, settle, take_servers};
use super::input::{InputFrame, MAX_INPUT_TICKS, encode_inputs, fits};
use super::smooth::{Drawn, Fades};
use crate::bridge::{LocalValues, PropertyTable, TRANSFORM};
use crate::config::PredictionSection;
use crate::interp::Interpolation;
use crate::rpc::{
    RaisedRpc, RpcCall, RpcRegistry, address, raise_local, take_raised, withhold_multicasts,
};
use crate::{ActionRejected, NetEngineError, NetMap};

/// What a client's prediction did this session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PredictionStats {
    /// Times the server's state differed and was taken.
    pub corrections: u64,
    /// Ticks run again after corrections.
    pub rerun_ticks: u64,
    /// Corrections with more ticks to run again than the cap, so the server's state was shown.
    pub past_cap: u64,
    /// Predicted actions the server didn't start.
    pub rejected_actions: u64,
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
    records: BTreeMap<u64, Arc<Record>>,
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
    actions: Unsettled,
    cosmetics: Cosmetics,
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
        self.what.values().map(|own| own.entity)
    }

    /// True while too many ticks are unprocessed to predict, so the server's state is shown.
    pub fn is_holding(&self) -> bool {
        self.holding
    }

    /// Whether it writes `entity`'s `component`.
    pub(crate) fn predicts(&self, entity: EntityId, component: &str) -> bool {
        self.what
            .values()
            .any(|own| own.entity == entity && own.components.contains(component))
    }

    /// Client ticks the server hasn't processed.
    pub fn unprocessed(&self) -> usize {
        self.inputs.len()
    }

    /// Whether `call` is the server's copy of a cosmetic already played here (asked once a copy).
    pub(crate) fn already_played(&mut self, call: &RpcCall) -> bool {
        self.cosmetics.take(call)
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
    /// the inputs among `raised`. An entity it no longer predicts goes back to `interpolation`.
    /// Returns the RPCs that are no predicted inputs.
    pub(crate) fn predict(
        &mut self,
        world: &mut World,
        ctx: &SystemCtx<'_>,
        pass: &mut PredictPass<'_>,
        side: &Side<'_>,
        interpolation: &mut Interpolation,
        raised: Vec<RaisedRpc>,
    ) -> Vec<RaisedRpc> {
        self.fades.advance(world, ctx.dt);
        self.track(world, side, interpolation, pass);
        let mut all = std::mem::take(&mut self.late);
        all.extend(raised);
        let (inputs, others) = self.split(side.rpcs, all);
        if self.what.is_empty() {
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
    fn track(
        &mut self,
        world: &mut World,
        side: &Side<'_>,
        interpolation: &mut Interpolation,
        pass: &PredictPass<'_>,
    ) {
        let own = |entity: EntityId| Own {
            entity,
            components: pass.writes(world, entity),
        };
        let now: Predicted = side
            .replica
            .entities()
            .filter(|(_, e)| is_predicted_for(side.player, side.table, e))
            .filter_map(|(net, _)| Some((net, side.map.entity(net)?)))
            .filter(|(_, e)| world.contains(*e))
            .map(|(net, e)| (net, own(e)))
            .collect();
        concordia_terra::set_tagged::<concordia_terra::Predicted>(
            world,
            now.values().map(|own| own.entity),
        );
        let before = std::mem::replace(&mut self.what, now);
        if interpolation.enabled() {
            self.take_over(world, side, &before);
        }
        for (net, was) in before {
            self.give_back(world, side, interpolation, net, &was);
        }
        for own in self.what.values() {
            keep_here(world, own.entity, own.components.clone());
        }
        let predicted: BTreeSet<EntityId> = self.entities().collect();
        self.actions.retain(|e| predicted.contains(&e));
    }

    /// Gives what isn't predicted any more of an entity predicted before the server's values.
    fn give_back(
        &mut self,
        world: &mut World,
        side: &Side<'_>,
        interpolation: &mut Interpolation,
        net: NetId,
        was: &Own,
    ) {
        let still = self.what.get(&net).filter(|now| now.entity == was.entity);
        let left: BTreeSet<&'static str> = match still {
            Some(now) => was
                .components
                .difference(&now.components)
                .copied()
                .collect(),
            None => was.components.clone(),
        };
        let still = still.is_some();
        let drawn = Drawn::of(world, std::iter::once(was.entity));
        if !still {
            self.fades.stop(world, was.entity);
            keep_here(world, was.entity, BTreeSet::new());
        }
        if !left.is_empty() && world.contains(was.entity) {
            let link = (net, was.entity);
            warn_failed(take_servers(
                world,
                link,
                &left,
                &side.access(),
                Match::Exact,
            ));
        }
        let shown_late = interpolation.enabled() && left.contains(TRANSFORM);
        if shown_late && side.replica.entity(net).is_some() {
            interpolation.take_back(world, net);
            self.fade(world, drawn);
        }
    }

    /// Fades out what moved since `drawn`, unless it is a teleport.
    fn fade(&mut self, world: &mut World, drawn: Drawn) {
        let section = &self.section;
        let (seconds, snap) = (section.smoothing_seconds(), section.snap_distance);
        self.fades.start(world, drawn, seconds, snap);
    }

    /// What is predicted now and wasn't `before` starts at the server's newest state, not at the
    /// older one that interpolation showed; the way between is smoothed like a correction.
    fn take_over(&mut self, world: &mut World, side: &Side<'_>, before: &Predicted) {
        let gained = |(net, own): (&NetId, &Own)| {
            let was = before.get(net).filter(|was| was.entity == own.entity);
            let had = |name: &&'static str| was.is_some_and(|w| w.components.contains(name));
            let components: BTreeSet<&'static str> =
                own.components.iter().copied().filter(|n| !had(n)).collect();
            (!components.is_empty()).then_some(((*net, own.entity), components))
        };
        let new: Vec<_> = self.what.iter().filter_map(gained).collect();
        if new.is_empty() {
            return;
        }
        let drawn = Drawn::of(world, new.iter().map(|((_, entity), _)| *entity));
        for (link, components) in &new {
            let access = side.access();
            warn_failed(take_servers(
                world,
                *link,
                components,
                &access,
                Match::Exact,
            ));
        }
        self.fade(world, drawn);
    }

    /// Nothing is predicted: old ticks mean nothing any more.
    fn forget(&mut self) {
        self.inputs.clear();
        self.records.clear();
        self.signals = PredictedSignals::default();
        self.actions = Unsettled::default();
        self.cosmetics = Cosmetics::default();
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
        let before = self.records.range(..tick).next_back();
        let before = before.map(|(_, record)| record.clone());
        let asked = asked(world, &inputs.raised);
        self.signals.scope(world, |world| {
            withhold_multicasts(world, side.rpcs);
            for rpc in &inputs.raised {
                if let Err(e) = raise_local(world, side.rpcs, rpc) {
                    crate::driver::warn("input not applied", &e);
                }
            }
        });
        pass.run(world, inputs.tick, again, &mut self.signals);
        let cosmetics = self
            .signals
            .scope(world, |world| take_raised(world, side.rpcs));
        if again {
            settle(world, inputs.tick.dt);
            self.actions.rebase(tick, before.as_ref());
        } else {
            self.cosmetics.play(world, side, tick, cosmetics);
            self.actions.note(world, tick, asked, before);
        }
        let record = Record::take(world, &self.what, &self.signals);
        self.records.insert(tick, Arc::new(record));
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
            let rejected = self.actions.settle(processed, side);
            self.cosmetics.expire(processed);
            let unknown = !rejected.is_empty() && !self.records.contains_key(&processed);
            if self.holding && past_cap {
                undo(world, side, &rejected);
                self.show_servers(world, side);
            } else if self.holding || self.disagrees(processed, side) || unknown {
                let drawn = Drawn::of(world, self.entities());
                match past_cap {
                    true => {
                        undo(world, side, &rejected);
                        self.hold(world, side);
                    }
                    false => self.correct(world, pass, side, processed..now, &rejected),
                }
                self.fade(world, drawn);
            }
            self.tell_rejected(world, rejected);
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

    /// Goes back to the first of `ticks`, takes the server's state there without what the
    /// `rejected` actions did, and runs the ticks after it again (the end hasn't run yet).
    fn correct(
        &mut self,
        world: &mut World,
        pass: &mut PredictPass<'_>,
        side: &Side<'_>,
        ticks: std::ops::Range<u64>,
        rejected: &[Started],
    ) {
        self.holding = false;
        let record = self.records.remove(&ticks.start);
        if let Some(record) = &record {
            for entity in self.entities().collect::<Vec<_>>() {
                warn_failed(record.restore(world, entity, side.codecs));
            }
        }
        undo(world, side, rejected);
        for (net, own) in &self.what {
            let link = (*net, own.entity);
            let access = side.access();
            warn_failed(take_servers(
                world,
                link,
                &own.components,
                &access,
                Match::Near,
            ));
        }
        // What a rejected action raised for the next tick goes with it.
        self.signals = match rejected.is_empty() {
            true => record.map(|r| r.signals()).unwrap_or_default(),
            false => PredictedSignals::default(),
        };
        self.records.clear();
        let base = Record::take(world, &self.what, &self.signals);
        self.records.insert(ticks.start, Arc::new(base));
        let later: Vec<u64> = self.inputs.range(..ticks.end).map(|(t, _)| *t).collect();
        self.stats.rerun_ticks += later.len() as u64;
        for tick in later {
            self.run(world, pass, side, tick, true);
        }
    }

    /// Stops what `rejected` actions played and tells the client's other systems.
    fn tell_rejected(&mut self, world: &mut World, rejected: Vec<Started>) {
        self.stats.rejected_actions += rejected.len() as u64;
        for started in rejected {
            let (action, key) = (started.request.action, started.request.key);
            tracing::debug!(target: "concordia::net", action, key, "predicted action rejected");
            self.cosmetics.undo(world, started.entity, started.tick);
            world.signal(started.entity, ActionRejected { action, key });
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
        for (net, own) in &self.what {
            let link = (*net, own.entity);
            let access = side.access();
            warn_failed(take_servers(
                world,
                link,
                &own.components,
                &access,
                Match::Exact,
            ));
        }
    }
}

/// Puts entities back to before their first `rejected` action: what it did to state the server
/// doesn't replicate is undone too. The server's values go on top.
fn undo(world: &mut World, side: &Side<'_>, rejected: &[Started]) {
    let mut done = BTreeSet::new();
    for started in rejected {
        if let Some(before) = started
            .before
            .as_ref()
            .filter(|_| done.insert(started.entity))
        {
            warn_failed(before.restore(world, started.entity, side.codecs));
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
