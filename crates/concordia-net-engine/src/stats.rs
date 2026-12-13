//! 22.2d: bandwidth statistics by connection, entity and property, for the last tick and the
//! whole session, plus packet and RPC counts. The drivers record; `net.stats` reads.

use std::collections::BTreeMap;

use concordia_replication::snapshot::PacketBreakdown;
use concordia_replication::{ConnectionId, NetId, PropertyId};

/// Every connection's traffic.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetStats {
    connections: BTreeMap<ConnectionId, ConnectionStats>,
}

/// One connection's traffic: the last tick's and the session's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnectionStats {
    /// The tick `last_tick` covers.
    pub tick: Option<u64>,
    /// What was sent on that tick.
    pub last_tick: Tally,
    /// What was sent since the connection's first record.
    pub total: Tally,
}

/// Bytes and counts over some span of ticks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tally {
    /// Replication bytes (whole packets).
    pub bytes: u64,
    /// Replication packets.
    pub packets: u64,
    /// RPC bytes.
    pub rpc_bytes: u64,
    /// RPCs sent.
    pub rpcs: u64,
    /// Replication bytes per entity.
    pub entities: BTreeMap<NetId, EntityTally>,
    /// RPC bytes and calls per RPC type.
    pub rpc_types: BTreeMap<String, RpcTally>,
}

/// One entity's replication bytes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntityTally {
    /// Its archetype as last sent.
    pub archetype: String,
    /// Its records' bytes.
    pub bytes: u64,
    /// Its records.
    pub records: u64,
    /// Bytes per property value carried.
    pub properties: BTreeMap<PropertyId, u64>,
}

/// One RPC type's traffic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RpcTally {
    /// Calls sent.
    pub calls: u64,
    /// Their bytes.
    pub bytes: u64,
}

impl NetStats {
    /// Empty statistics.
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts one replication packet to `connection`, by entity and property.
    pub fn record_packet(&mut self, connection: ConnectionId, breakdown: &PacketBreakdown) {
        let stats = self.at_tick(connection, breakdown.tick);
        for tally in [&mut stats.last_tick, &mut stats.total] {
            tally.add_packet(breakdown);
        }
    }

    /// Counts one packet of `bytes` without a breakdown (e.g. what a client received).
    pub fn record_bytes(&mut self, connection: ConnectionId, tick: u64, bytes: usize) {
        let stats = self.at_tick(connection, tick);
        for tally in [&mut stats.last_tick, &mut stats.total] {
            tally.bytes += bytes as u64;
            tally.packets += 1;
        }
    }

    /// Counts one RPC of type `rpc` and `bytes` sent to `connection` on `tick`.
    pub fn record_rpc(&mut self, connection: ConnectionId, tick: u64, rpc: &str, bytes: usize) {
        let stats = self.at_tick(connection, tick);
        for tally in [&mut stats.last_tick, &mut stats.total] {
            tally.rpc_bytes += bytes as u64;
            tally.rpcs += 1;
            let t = tally.rpc_types.entry(rpc.to_owned()).or_default();
            t.calls += 1;
            t.bytes += bytes as u64;
        }
    }

    /// Forgets a connection (it left).
    pub fn remove(&mut self, connection: ConnectionId) {
        self.connections.remove(&connection);
    }

    /// One connection's traffic.
    pub fn connection(&self, connection: ConnectionId) -> Option<&ConnectionStats> {
        self.connections.get(&connection)
    }

    /// Every connection's traffic, in id order.
    pub fn connections(&self) -> impl Iterator<Item = (ConnectionId, &ConnectionStats)> {
        self.connections.iter().map(|(c, s)| (*c, s))
    }

    /// The connection's stats, starting a new last-tick tally when `tick` moved on.
    fn at_tick(&mut self, connection: ConnectionId, tick: u64) -> &mut ConnectionStats {
        let stats = self.connections.entry(connection).or_default();
        if stats.tick != Some(tick) {
            stats.tick = Some(tick);
            stats.last_tick = Tally::default();
        }
        stats
    }
}

impl Tally {
    fn add_packet(&mut self, breakdown: &PacketBreakdown) {
        self.bytes += u64::from(breakdown.total_bytes);
        self.packets += 1;
        for record in &breakdown.entities {
            let e = self.entities.entry(record.id).or_default();
            if !record.archetype.is_empty() {
                e.archetype.clone_from(&record.archetype);
            }
            e.bytes += u64::from(record.bytes);
            e.records += 1;
            for p in &record.properties {
                *e.properties.entry(p.id).or_default() += u64::from(p.bytes);
            }
        }
    }

    /// Bytes per property across every entity, in id order.
    pub fn by_property(&self) -> BTreeMap<PropertyId, u64> {
        let mut out = BTreeMap::new();
        for e in self.entities.values() {
            for (id, bytes) in &e.properties {
                *out.entry(*id).or_default() += bytes;
            }
        }
        out
    }
}
