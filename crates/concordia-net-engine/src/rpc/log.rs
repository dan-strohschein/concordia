//! Attribution of server RPCs: the bounded `RpcLog` of every call and its outcome, and the
//! `RpcCallers` lookup a handler uses to learn which `player:<n>` raised the signal it reads.

use std::collections::VecDeque;
use std::num::NonZeroUsize;

use concordia_command::Actor;
use concordia_core::id::EntityId;
use concordia_replication::NetId;
use concordia_terra::{SimClock, World};

/// What became of one server RPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcOutcome {
    /// Validated and raised on its target.
    Ok,
    /// Refused, changing nothing, for this reason.
    Refused(String),
}

/// One server RPC as the server saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcLogEntry {
    /// The simulation tick it arrived before (the tick its handler runs in).
    pub tick: u64,
    /// The calling player, `player:<n>`.
    pub actor: Actor,
    /// The RPC type's name.
    pub rpc: String,
    /// The target's network id.
    pub target: NetId,
    /// The op's play-log sequence number (`None` when refused).
    pub seq: Option<u64>,
    /// What happened.
    pub outcome: RpcOutcome,
}

/// The server's most recent RPCs, oldest first (a world resource; the oldest drop when full).
#[derive(Debug, Clone)]
pub struct RpcLog {
    entries: VecDeque<RpcLogEntry>,
    capacity: NonZeroUsize,
    dropped: u64,
}

impl Default for RpcLog {
    fn default() -> Self {
        Self::with_capacity(NonZeroUsize::new(Self::DEFAULT_CAPACITY).unwrap_or(NonZeroUsize::MIN))
    }
}

impl RpcLog {
    /// Entries kept by default.
    pub const DEFAULT_CAPACITY: usize = 1024;

    /// An empty log keeping at most `capacity` entries.
    pub fn with_capacity(capacity: NonZeroUsize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
            dropped: 0,
        }
    }

    /// Appends `entry`, dropping the oldest when full.
    pub fn push(&mut self, entry: RpcLogEntry) {
        while self.entries.len() >= self.capacity.get() {
            self.entries.pop_front();
            self.dropped += 1;
        }
        self.entries.push_back(entry);
    }

    /// The entries, oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &RpcLogEntry> + '_ {
        self.entries.iter()
    }

    /// The refused entries, oldest first.
    pub fn refused(&self) -> impl Iterator<Item = &RpcLogEntry> + '_ {
        self.entries
            .iter()
            .filter(|e| matches!(e.outcome, RpcOutcome::Refused(_)))
    }

    /// Entries kept.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True with no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The most entries kept.
    pub fn capacity(&self) -> NonZeroUsize {
        self.capacity
    }

    /// Entries dropped because the log was full.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// One raised server RPC awaiting its handler.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Raised {
    tick: u64,
    rpc: String,
    target: EntityId,
    actor: Actor,
}

/// Who raised each server RPC signal delivered this tick or the next (a world resource).
#[derive(Debug, Clone, Default)]
pub struct RpcCallers {
    raised: Vec<Raised>,
}

impl RpcCallers {
    /// Records that `actor` raised `rpc` on `target`, delivered in tick `tick`; forgets
    /// records older than the tick before.
    fn record(&mut self, tick: u64, rpc: &str, target: EntityId, actor: Actor) {
        self.raised.retain(|r| r.tick.saturating_add(1) >= tick);
        self.raised.push(Raised {
            tick,
            rpc: rpc.to_owned(),
            target,
            actor,
        });
    }

    /// The player whose call delivered `rpc` on `target` in tick `tick` (the latest, if several).
    pub fn caller(&self, tick: u64, rpc: &str, target: EntityId) -> Option<&Actor> {
        self.raised
            .iter()
            .rev()
            .find(|r| r.tick == tick && r.rpc == rpc && r.target == target)
            .map(|r| &r.actor)
    }
}

/// The player whose server RPC delivered signal `rpc` on `target` this tick: handlers call
/// this to attribute what they change. `None` for a signal raised locally on the server.
pub fn caller(world: &World, tick: u64, rpc: &str, target: EntityId) -> Option<Actor> {
    world
        .resource::<RpcCallers>()?
        .caller(tick, rpc, target)
        .cloned()
}

/// The tick the next delivery runs in (the clock's completed ticks; 0 with no clock).
pub(crate) fn delivery_tick(world: &World) -> u64 {
    world.resource::<SimClock>().map_or(0, |c| c.tick.0)
}

/// Appends `entry` to the world's `RpcLog`, creating it on first use.
pub(crate) fn log(world: &mut World, entry: RpcLogEntry) {
    if world.resource::<RpcLog>().is_none() {
        world.insert_resource(RpcLog::default());
    }
    if let Some(log) = world.resource_mut::<RpcLog>() {
        log.push(entry);
    }
}

/// Records the caller of a raised server RPC, creating `RpcCallers` on first use.
pub(crate) fn record_caller(
    world: &mut World,
    tick: u64,
    rpc: &str,
    target: EntityId,
    actor: Actor,
) {
    if world.resource::<RpcCallers>().is_none() {
        world.insert_resource(RpcCallers::default());
    }
    if let Some(callers) = world.resource_mut::<RpcCallers>() {
        callers.record(tick, rpc, target, actor);
    }
}
