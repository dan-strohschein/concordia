//! 22.3c: a client shows what it doesn't predict a little behind the server, between two snapshots,
//! so that uneven arrival doesn't show (ADR-0462).
//!
//! The client's `Transform` holds the shown value: bodies, children, animation and queries then
//! agree with the screen. The newest value stays in the replica. While an entity moves, its
//! `Transform` is in [`LocalValues`], so snapshots and checkpoints leave it alone; at rest it is
//! exactly the server's again.

mod clock;
mod track;

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::time::TickRate;
use concordia_replication::NetId;
use concordia_replication::snapshot::{AppliedPacket, ClientReplica};
use concordia_scene::builtin::{Parent, Transform};
use concordia_terra::{Moment, World};

use crate::NetMap;
use crate::bridge::{LocalValues, PropertyTable, TRANSFORM};
use clock::SnapshotClock;
use track::{Shown, Track, View};

/// The longest a client goes on moving what no snapshot has told it about, in milliseconds. Then
/// it stands still until one does.
pub const MAX_EXTRAPOLATION_MS: u32 = 100;

/// What a client's interpolation did this session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InterpolationStats {
    /// Ticks on which something was shown past its newest snapshot.
    pub extrapolated_ticks: u64,
    /// Ticks on which something waited because its newest snapshot was too old for that.
    pub held_ticks: u64,
}

/// A client's interpolation.
#[derive(Debug, Default)]
pub struct Interpolation {
    delay_ms: u32,
    /// The delay in ticks (0: off).
    delay: f64,
    /// [`MAX_EXTRAPOLATION_MS`] in ticks.
    ahead: f64,
    /// Seconds in a tick.
    dt: f64,
    clock: SnapshotClock,
    tracks: BTreeMap<NetId, Track>,
    /// The tracks that aren't at rest.
    moving: BTreeSet<NetId>,
    /// What the screen showed when this tick began.
    on_screen: Option<Moment>,
    stats: InterpolationStats,
}

/// What an applied packet is looked up in.
#[derive(Clone, Copy)]
pub(crate) struct Applied<'a> {
    pub(crate) packet: AppliedPacket,
    pub(crate) replica: &'a ClientReplica,
    pub(crate) table: &'a PropertyTable,
    pub(crate) map: &'a NetMap,
}

impl Interpolation {
    /// Shows entities `delay_ms` behind (0: their newest value, at once) at `rate`.
    pub(crate) fn new(delay_ms: u32, rate: TickRate) -> Self {
        let ticks = |ms: u32| f64::from(ms) * f64::from(rate.hz()) / 1000.0;
        Self {
            delay_ms,
            delay: ticks(delay_ms),
            ahead: ticks(MAX_EXTRAPOLATION_MS),
            dt: 1.0 / f64::from(rate.hz()),
            clock: SnapshotClock::new(rate),
            ..Self::default()
        }
    }

    /// What it did so far.
    pub fn stats(&self) -> InterpolationStats {
        self.stats
    }

    /// The delay asked for, in milliseconds.
    pub fn delay_ms(&self) -> u32 {
        self.delay_ms
    }

    /// How far what is shown is behind the newest snapshot now, in milliseconds (negative while
    /// snapshots are late).
    pub fn behind_ms(&self) -> Option<f64> {
        let view = self.view()?;
        Some((view.newest - view.at) * self.dt * 1000.0)
    }

    /// Whether anything is interpolated.
    pub(crate) fn enabled(&self) -> bool {
        self.delay > 0.0
    }

    /// The moment on the server's clock that the screen showed when this tick began: what the
    /// player's inputs of this tick react to.
    pub fn on_screen(&self) -> Option<Moment> {
        self.on_screen
    }

    /// The moment shown now.
    fn view(&self) -> Option<View> {
        let newest = self.clock.newest()? as f64;
        let at = match self.enabled() {
            true => self.clock.now()? - self.delay,
            false => newest,
        };
        Some(View {
            at,
            newest,
            delay: self.delay,
            ahead: self.ahead,
        })
    }

    /// A tick begins, before its snapshots are applied.
    pub(crate) fn begin(&mut self) {
        self.on_screen = self
            .view()
            .map(|v| Moment::from_ticks(v.at.min(v.newest + self.ahead)));
    }

    /// Takes in what an applied packet changed (after it was written to `world`).
    pub(crate) fn note(&mut self, world: &mut World, applied: &Applied<'_>) {
        let before = self.clock.newest();
        self.clock.heard(applied.packet.tick);
        if !self.enabled() {
            return;
        }
        let changes = applied.replica.last_changes();
        for net in &changes.despawned {
            self.moving.remove(net);
            if let Some(track) = self.tracks.remove(net) {
                keep_shown(world, track.entity(), false);
            }
        }
        for net in changes.spawned.iter().chain(&changes.updated) {
            self.note_entity(world, applied, *net, before);
        }
    }

    fn note_entity(
        &mut self,
        world: &World,
        applied: &Applied<'_>,
        net: NetId,
        before: Option<u64>,
    ) {
        let Some(entity) = applied.map.entity(net).filter(|e| world.contains(*e)) else {
            return;
        };
        let parent = world.get::<Parent>(entity).map(|p| p.0);
        let Some((value, fresh)) = sample(applied, net) else {
            return;
        };
        let at = applied.packet.tick as f64;
        let shown_at = self.view().map_or(at, |v| v.at).min(at - 1.0);
        match self.tracks.get_mut(&net).filter(|t| t.entity() == entity) {
            Some(track) if track.parent() != parent => {
                track.reparent(world, parent, shown_at);
                track.push(at, value, shown_at, self.dt);
            }
            Some(_) if !fresh => return,
            Some(track) => {
                let still_until = before.map_or(at, |b| b as f64);
                track.push(at, value, still_until, self.dt);
            }
            None => {
                self.tracks
                    .insert(net, Track::new(entity, parent, at, value));
            }
        }
        self.moving.insert(net);
    }

    /// Once this tick's packets are in: moves the clock on and shows every entity where it was at
    /// the new moment, but for the ones whose `Transform` is `predicted`.
    pub(crate) fn advance(&mut self, world: &mut World, predicted: impl Fn(EntityId) -> bool) {
        self.clock.advance();
        let Some(view) = self.view().filter(|_| self.enabled()) else {
            return;
        };
        let mut extrapolated = false;
        let mut held = false;
        for net in std::mem::take(&mut self.moving) {
            let Some(track) = self.tracks.get_mut(&net) else {
                continue;
            };
            if !world.contains(track.entity()) {
                self.tracks.remove(&net);
                continue;
            }
            let parent = world.get::<Parent>(track.entity()).map(|p| p.0);
            if track.parent() != parent {
                track.restart(parent);
            }
            let shown = track.show(&view);
            let hidden = predicted(track.entity());
            extrapolated |= !hidden && shown == Shown::Extrapolated;
            held |= !hidden && shown == Shown::Held;
            write(world, track, !hidden && shown != Shown::AtRest, hidden);
            if shown != Shown::AtRest {
                self.moving.insert(net);
            }
        }
        self.stats.extrapolated_ticks += u64::from(extrapolated);
        self.stats.held_ticks += u64::from(held);
    }

    /// Shows `net` where interpolation has it now: its prediction just ended.
    pub(crate) fn take_back(&mut self, world: &mut World, net: NetId) {
        let (Some(view), Some(track)) = (self.view(), self.tracks.get_mut(&net)) else {
            return;
        };
        let shown = track.show(&view);
        write(world, track, shown != Shown::AtRest, false);
        self.moving.insert(net);
    }
}

/// Writes what `track` shows (unless a prediction writes it) and says who writes it from now on.
fn write(world: &mut World, track: &Track, keep: bool, hidden: bool) {
    let entity = track.entity();
    keep_shown(world, entity, keep);
    if !hidden && world.get::<Transform>(entity) != Some(track.shown()) {
        let _ = world.insert(entity, *track.shown());
    }
}

/// Whether snapshots and checkpoints leave `entity`'s `Transform` to interpolation.
fn keep_shown(world: &mut World, entity: EntityId, keep: bool) {
    if let Some(local) = LocalValues::of(world) {
        local.interpolate(entity, keep.then_some(TRANSFORM));
    }
}

/// `net`'s `Transform` in the replica, and whether the packet brought a part of it.
fn sample(applied: &Applied<'_>, net: NetId) -> Option<(Transform, bool)> {
    let remote = applied.replica.entity(net)?;
    let entry = applied.table.component(TRANSFORM)?;
    let mut value = Transform::default();
    let mut fresh = false;
    for p in &applied.table.properties()[entry.first..entry.end] {
        let Some(bytes) = remote.property(p.id) else {
            // A spawn cut short by the budget: the place follows.
            match p.field {
                "translation" => return None,
                _ => continue,
            }
        };
        fresh |= remote.property_sequence(p.id) == Some(applied.packet.sequence);
        let floats = bytes.as_chunks::<4>().0.iter();
        let floats: Vec<f32> = floats.map(|b| f32::from_le_bytes(*b)).collect();
        match (p.field, floats.as_slice()) {
            ("translation", &[x, y, z]) => value.translation = [x, y, z].into(),
            ("rotation", &[x, y, z, w]) => {
                value.rotation = concordia_core::math::Quat::from_xyzw(x, y, z, w);
            }
            ("scale", &[x, y, z]) => value.scale = [x, y, z].into(),
            _ => return None,
        }
    }
    let finite = value.translation.is_finite() && value.scale.is_finite();
    (finite && value.rotation.is_finite()).then_some((value, fresh))
}
