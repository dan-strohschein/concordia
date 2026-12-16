//! 22.2e: world-hash checkpoints across the network, and mismatch reports naming the first
//! differing component.
//!
//! A client's world is a late, quantized, relevance-filtered projection of the server's, so the
//! whole-world hashes never agree. Instead the server sends a connection what that connection
//! acknowledged (per property: the packet and a digest of the quantized value). The client checks
//! its replica against it, skipping values it has from newer packets and entities despawned since,
//! and checks its world against its replica (read back through the property table, which catches
//! apply bugs and local writes to server-owned state). The first difference goes back on CHECKS.

mod compare;
mod wire;

use std::collections::VecDeque;

use bytes::Bytes;
use concordia_net::session::PlayerId;
use concordia_replication::snapshot::{ClientReplica, Replicator};
use concordia_replication::{ConnectionId, PropertyId};
use concordia_terra::World;

use crate::bridge::PropertyTable;
use crate::{NetEngineError, NetMap};

pub use wire::{
    CHECKS_VERSION, CheckEntry, Checkpoint, MAX_COMPONENT_NAME, MismatchKind, MismatchReport,
    decode_checkpoint, decode_report, encode_checkpoint, encode_report,
};

/// Mismatch reports the server keeps by default.
pub const DEFAULT_MISMATCHES: usize = 64;

/// FNV-1a 64 of `bytes` (the checkpoint digest; stable across builds and platforms).
pub fn digest(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes
        .iter()
        .fold(OFFSET, |h, &b| (h ^ u64::from(b)).wrapping_mul(PRIME))
}

/// True on ticks a checkpoint is due (`every` 0 turns checkpoints off).
pub fn is_due(tick: u64, every: u32) -> bool {
    every != 0 && tick.is_multiple_of(u64::from(every))
}

/// Server: the checkpoint for `connection` on `tick`, when one is due and it has acknowledged
/// anything; send it on CHECKS.
pub fn checkpoint_for(
    replicator: &Replicator,
    connection: ConnectionId,
    tick: u64,
    every: u32,
) -> Result<Option<Bytes>, NetEngineError> {
    if !is_due(tick, every) {
        return Ok(None);
    }
    let entries: Vec<CheckEntry> = replicator
        .acked_baseline(connection)?
        .into_iter()
        .map(|(entity, property, sequence, value)| CheckEntry {
            entity,
            property,
            sequence,
            digest: digest(&value),
        })
        .collect();
    if entries.is_empty() {
        return Ok(None);
    }
    encode_checkpoint(&Checkpoint { tick, entries }).map(Some)
}

/// Client: checks a received checkpoint; returns the report to send back on CHECKS, if anything
/// differed. Call it after this tick's packets were applied to the replica and the world.
pub fn on_checkpoint(
    world: &World,
    replica: &ClientReplica,
    table: &PropertyTable,
    map: &NetMap,
    bytes: &[u8],
) -> Result<Option<Bytes>, NetEngineError> {
    let checkpoint = decode_checkpoint(bytes)?;
    let mut found = compare::against_checkpoint(replica, &checkpoint);
    found.extend(compare::against_world(world, table, map, replica));
    let Some(first) = found.iter().min().copied() else {
        return Ok(None);
    };
    let report = MismatchReport {
        tick: checkpoint.tick,
        kind: first.kind,
        entity: first.entity,
        property: first.property,
        component: component_name(table, first.property),
        differing: u32::try_from(found.len()).unwrap_or(u32::MAX),
    };
    tracing::warn!(target: "concordia::net", ?report, "this client's state differs from the server's");
    encode_report(&report).map(Some)
}

/// Server: stores and logs a client's mismatch report; errors on malformed bytes.
pub fn on_report(world: &mut World, player: PlayerId, bytes: &[u8]) -> Result<(), NetEngineError> {
    let report = decode_report(bytes)?;
    tracing::warn!(
        target: "concordia::net",
        player = player.0,
        tick = report.tick,
        kind = ?report.kind,
        entity = report.entity.0,
        component = %report.component,
        differing = report.differing,
        "a client's state differs from the server's"
    );
    if world.resource::<NetMismatches>().is_none() {
        world.insert_resource(NetMismatches::default());
    }
    if let Some(log) = world.resource_mut::<NetMismatches>() {
        log.push(MismatchRecord { player, report });
    }
    Ok(())
}

/// The component a property belongs to, for a report.
fn component_name(table: &PropertyTable, property: PropertyId) -> String {
    table.property(property).map_or_else(
        || format!("property {}", property.0),
        |p| p.component.to_owned(),
    )
}

/// One client's report, as the server received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MismatchRecord {
    /// The reporting player.
    pub player: PlayerId,
    /// What it found.
    pub report: MismatchReport,
}

/// The server's newest mismatch reports (a world resource, not hashed).
#[derive(Debug, Clone)]
pub struct NetMismatches {
    records: VecDeque<MismatchRecord>,
    capacity: usize,
    total: u64,
}

impl Default for NetMismatches {
    fn default() -> Self {
        Self {
            records: VecDeque::new(),
            capacity: DEFAULT_MISMATCHES,
            total: 0,
        }
    }
}

impl NetMismatches {
    /// A log keeping the newest `capacity` reports; errors on zero.
    pub fn new(capacity: usize) -> Result<Self, NetEngineError> {
        if capacity == 0 {
            return Err(NetEngineError::Config(
                "the mismatch log must keep at least one report".into(),
            ));
        }
        Ok(Self {
            capacity,
            ..Self::default()
        })
    }

    /// Adds a report, dropping the oldest beyond the capacity.
    pub fn push(&mut self, record: MismatchRecord) {
        self.records.push_back(record);
        self.total = self.total.saturating_add(1);
        while self.records.len() > self.capacity {
            self.records.pop_front();
        }
    }

    /// The kept reports, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &MismatchRecord> {
        self.records.iter()
    }

    /// Reports received this session, including dropped ones.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// True if no report was ever received.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }
}
