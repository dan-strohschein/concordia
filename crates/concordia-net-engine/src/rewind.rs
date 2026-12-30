//! 22.3c: what each player saw when it raised what the server acts on now, for lag compensation
//! (ADR-0462).
//!
//! A client says with each RPC and input message what its screen showed ([`with_view`]). That is a
//! claim: the server moves it into the range the player's acknowledged snapshots allow
//! ([`Sights`]), records it with the tick's other inputs, and hands it to the simulation through
//! Terra's [`PlayerViews`]. The physics module rewinds queries to it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_core::time::TickRate;
use concordia_net::session::PlayerId;
use concordia_net_wire::{BitReader, BitWriter};
use concordia_scene::builtin::Parent;
use concordia_terra::{Moment, PlayerViews, Seen, World};

use crate::predict::MAX_QUEUED_TICKS;
use crate::{NetEngineError, NetOwner, NetSection};

/// First byte of a message that says what its sender saw (RPCs and inputs start with their
/// version).
const VIEW: u8 = 0xc1;
/// The most bytes [`with_view`] adds.
pub const MAX_VIEW_HEADER: usize = 1 + 10;
/// How much longer ago than its acknowledged snapshots and its delay explain a player may have seen
/// the world, in milliseconds (acks and calls travel apart).
const SLACK_MS: u32 = 100;
/// Packets sent to a player whose ticks are remembered for its acks.
const MAX_SENT: usize = 256;

/// `message` with what its sender saw, if known.
pub fn with_view(view: Option<Moment>, message: &Bytes) -> Bytes {
    let Some(view) = view else {
        return message.clone();
    };
    let mut w = BitWriter::new();
    w.write_bytes(&[VIEW]);
    w.write_varint(view.0);
    w.write_bytes(message);
    Bytes::from(w.finish())
}

/// Splits what the sender says it saw off a message.
pub fn split_view(message: &Bytes) -> Result<(Option<Moment>, Bytes), NetEngineError> {
    if message.first() != Some(&VIEW) {
        return Ok((None, message.clone()));
    }
    let mut r = BitReader::new(message);
    r.read_bytes(1)?;
    let view = Moment(r.read_varint()?);
    let rest = message.slice(message.len() - r.remaining_bits() / 8..);
    Ok((Some(view), rest))
}

/// What the server knows about one connected player's view.
#[derive(Debug, Default)]
struct Sight {
    /// Sequence and tick of the packets sent and not yet acknowledged, oldest first.
    sent: VecDeque<(u64, u64)>,
    /// The newest tick it acknowledged.
    acked: Option<u64>,
    /// What it saw on each client tick whose inputs still wait.
    by_input: BTreeMap<u64, Seen>,
    /// What it saw when it raised what the simulation takes this tick.
    now: Option<Seen>,
}

/// Every connected player's view, bounded.
#[derive(Debug)]
pub(crate) struct Sights {
    /// How far behind its acknowledged snapshot a player may be.
    most_behind: Moment,
    players: BTreeMap<PlayerId, Sight>,
    clamped: u64,
}

impl Sights {
    pub(crate) fn new(section: &NetSection, rate: TickRate) -> Self {
        let ms = u64::from(section.interpolation_ms) + u64::from(SLACK_MS);
        let steps = ms * u64::from(rate.hz()) * Moment::PER_TICK;
        Self {
            most_behind: Moment(steps.div_ceil(1000)),
            players: BTreeMap::new(),
            clamped: 0,
        }
    }

    /// Claims moved into the range the server allows.
    pub(crate) fn clamped(&self) -> u64 {
        self.clamped
    }

    /// Forgets a player's connection.
    pub(crate) fn forget(&mut self, player: PlayerId) {
        self.players.remove(&player);
    }

    /// Packet `sequence` of server tick `tick` was sent.
    pub(crate) fn sent(&mut self, player: PlayerId, sequence: u64, tick: u64) {
        let sent = &mut self.players.entry(player).or_default().sent;
        sent.push_back((sequence, tick));
        if sent.len() > MAX_SENT {
            sent.pop_front();
        }
    }

    /// Packet `sequence` was acknowledged.
    pub(crate) fn acked(&mut self, player: PlayerId, sequence: u64) {
        let Some(sight) = self.players.get_mut(&player) else {
            return;
        };
        if let Ok(at) = sight.sent.binary_search_by_key(&sequence, |(s, _)| *s) {
            let (_, tick) = sight.sent[at];
            sight.sent.drain(..=at);
            sight.acked = sight.acked.max(Some(tick));
        }
    }

    /// An RPC arrived on server tick `now` whose sender claims it saw `view`.
    pub(crate) fn on_rpc(&mut self, player: PlayerId, view: Option<Moment>, now: u64) {
        if let Some(seen) = self.bounded(player, view, now)
            && let Some(sight) = self.players.get_mut(&player)
        {
            sight.now = Some(seen);
        }
    }

    /// The inputs of the `count` client ticks up to `newest` arrived on server tick `now`; the
    /// client claims it saw `view` on the newest. A tick heard of before keeps what it had.
    pub(crate) fn on_inputs(
        &mut self,
        player: PlayerId,
        view: Option<Moment>,
        (newest, count): (u64, usize),
        now: u64,
    ) {
        let Some(seen) = self.bounded(player, view, now) else {
            return;
        };
        let Some(sight) = self.players.get_mut(&player) else {
            return;
        };
        for before in 0..count.min(MAX_QUEUED_TICKS) as u64 {
            let Some(tick) = newest.checked_sub(before) else {
                break;
            };
            sight.by_input.entry(tick).or_insert(Seen {
                at: seen.at.earlier(before),
                newest: seen.newest.saturating_sub(before),
            });
        }
        while sight.by_input.len() > MAX_QUEUED_TICKS {
            sight.by_input.pop_first();
        }
    }

    /// The simulation takes the inputs of client tick `tick`; `acts` when there are any.
    pub(crate) fn on_release(&mut self, player: PlayerId, tick: u64, acts: bool) {
        let Some(sight) = self.players.get_mut(&player) else {
            return;
        };
        let mut from = sight.by_input.split_off(&tick);
        if let Some(seen) = from.remove(&tick).filter(|_| acts) {
            sight.now = Some(seen);
        }
        sight.by_input = from;
    }

    /// What each player saw when it raised what the simulation takes this tick.
    pub(crate) fn take(&mut self) -> Vec<(PlayerId, Seen)> {
        let players = self.players.iter_mut();
        players
            .filter_map(|(player, sight)| Some((*player, sight.now.take()?)))
            .collect()
    }

    /// `view` moved between the oldest the player can have had on screen, by the newest snapshot
    /// it acknowledged, and the present. `None` before it acknowledged one.
    fn bounded(&mut self, player: PlayerId, view: Option<Moment>, now: u64) -> Option<Seen> {
        let newest = self.players.get(&player)?.acked?;
        let view = view?;
        let least = Moment(Moment::at_tick(newest).0.saturating_sub(self.most_behind.0));
        let at = view.clamp(least, Moment::at_tick(now).max(least));
        if at != view {
            self.clamped += 1;
            tracing::debug!(target: "concordia::net", player = player.0, claimed = view.ticks(), taken = at.ticks(), "claimed view out of range");
        }
        Some(Seen { at, newest })
    }
}

/// Names each viewing player's entities: those it owns and all below them, which no query rewinds.
pub(crate) fn name_own(world: &World, views: &PlayerViews) {
    let players = views.players();
    if players.is_empty() {
        return;
    }
    let mut own: BTreeMap<u16, BTreeSet<EntityId>> =
        players.into_iter().map(|p| (p, BTreeSet::new())).collect();
    let owned = world.iter::<NetOwner>().map(|(e, o)| (e, o.player));
    let below = world
        .iter::<Parent>()
        .filter_map(|(e, _)| Some((e, owner_above(world, e)?)));
    for (entity, player) in owned.chain(below) {
        if let Some(own) = own.get_mut(&player) {
            own.insert(entity);
        }
    }
    for (player, own) in own {
        views.set_own(player, own);
    }
}

/// The owner of `entity`, or of the nearest thing it hangs on that has one.
fn owner_above(world: &World, entity: EntityId) -> Option<u16> {
    let mut seen = BTreeSet::new();
    let mut at = entity;
    while seen.insert(at) {
        if let Some(owner) = world.get::<NetOwner>(at) {
            return Some(owner.player);
        }
        at = world.get::<Parent>(at)?.0;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: PlayerId = PlayerId(1);

    /// A player that acknowledged tick 100 (packet 0), with 100 ms of interpolation at 60 Hz.
    fn sights() -> Sights {
        let mut sights = Sights::new(&NetSection::default(), TickRate::HZ_60);
        sights.sent(P, 0, 100);
        sights.acked(P, 0);
        sights
    }

    fn rpc(sights: &mut Sights, view: f64) -> f64 {
        sights.on_rpc(P, Some(Moment::from_ticks(view)), 104);
        sights.take()[0].1.at.ticks()
    }

    #[test]
    fn a_claim_stays_in_what_the_acks_allow() {
        let mut s = sights();
        assert_eq!(rpc(&mut s, 94.25), 94.25);
        assert_eq!(s.clamped(), 0);
        assert_eq!(rpc(&mut s, 0.0), 88.0, "the delay and the slack");
        assert_eq!(rpc(&mut s, 1e15), 104.0, "never the future");
        assert_eq!(s.clamped(), 2);
    }

    #[test]
    fn nothing_acknowledged_is_no_view() {
        let mut s = Sights::new(&NetSection::default(), TickRate::HZ_60);
        s.on_rpc(P, Some(Moment::at_tick(5)), 10);
        s.sent(P, 0, 9);
        s.on_rpc(P, Some(Moment::at_tick(5)), 10);
        s.acked(P, 77);
        s.on_rpc(P, Some(Moment::at_tick(5)), 10);
        assert!(s.take().is_empty());
    }

    #[test]
    fn a_waiting_input_keeps_the_view_it_was_raised_with() {
        let mut s = sights();
        s.on_inputs(P, Some(Moment::at_tick(94)), (7, 3), 104);
        s.on_inputs(P, Some(Moment::at_tick(96)), (8, 4), 104);
        s.on_release(P, 6, false);
        assert!(s.take().is_empty(), "nothing raised");
        s.on_release(P, 7, true);
        assert_eq!(s.take()[0].1.at, Moment::at_tick(94));
        s.on_release(P, 8, true);
        assert_eq!(s.take()[0].1.at, Moment::at_tick(96));
    }

    #[test]
    fn a_view_header_round_trips_and_a_plain_message_passes() {
        let message = Bytes::from_static(&[1, 2, 3]);
        let sent = with_view(Some(Moment(70_000)), &message);
        assert!(sent.len() <= message.len() + MAX_VIEW_HEADER);
        assert_eq!(
            split_view(&sent).unwrap(),
            (Some(Moment(70_000)), message.clone())
        );
        assert_eq!(split_view(&message).unwrap(), (None, message));
        assert!(split_view(&Bytes::from_static(&[VIEW])).is_err());
        assert!(split_view(&Bytes::from_static(&[VIEW, 0xff])).is_err());
    }
}
