//! The client's log of received replication packets, for inspection. A bounded world resource
//! (not hashed). Client replays don't re-apply it: a client's world is the server's projection,
//! and a client replay would need the log stored in the replay file (not done in wave 2).

use std::collections::VecDeque;

use bytes::Bytes;
use concordia_replication::snapshot::AppliedPacket;
use concordia_terra::World;

use crate::NetEngineError;

/// Packets a client keeps by default.
pub const DEFAULT_SNAPSHOT_LOG: usize = 256;

/// One received packet.
#[derive(Debug, Clone, PartialEq)]
pub struct LoggedSnapshot {
    /// The client's tick when it applied the packet.
    pub local_tick: u64,
    /// The packet's sequence number.
    pub sequence: u64,
    /// The server tick it was built on.
    pub server_tick: u64,
    /// The packet as received.
    pub bytes: Bytes,
}

/// The newest packets a client applied, oldest first.
#[derive(Debug, Clone)]
pub struct SnapshotLog {
    entries: VecDeque<LoggedSnapshot>,
    capacity: usize,
}

impl Default for SnapshotLog {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            capacity: DEFAULT_SNAPSHOT_LOG,
        }
    }
}

impl SnapshotLog {
    /// A log keeping the newest `capacity` packets; errors on zero.
    pub fn new(capacity: usize) -> Result<Self, NetEngineError> {
        if capacity == 0 {
            return Err(NetEngineError::Config(
                "a snapshot log must keep at least one packet".into(),
            ));
        }
        Ok(Self {
            entries: VecDeque::new(),
            capacity,
        })
    }

    /// Logs one applied packet, dropping the oldest beyond the capacity.
    pub fn record(&mut self, local_tick: u64, applied: AppliedPacket, bytes: Bytes) {
        self.entries.push_back(LoggedSnapshot {
            local_tick,
            sequence: applied.sequence,
            server_tick: applied.tick,
            bytes,
        });
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    /// Every logged packet, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &LoggedSnapshot> {
        self.entries.iter()
    }

    /// How many packets are logged.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if nothing is logged.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The most packets kept.
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// Client: logs an applied packet in the world's `SnapshotLog` (created when missing).
pub fn log_snapshot(world: &mut World, local_tick: u64, applied: AppliedPacket, bytes: Bytes) {
    if world.resource::<SnapshotLog>().is_none() {
        world.insert_resource(SnapshotLog::default());
    }
    if let Some(log) = world.resource_mut::<SnapshotLog>() {
        log.record(local_tick, applied, bytes);
    }
}
