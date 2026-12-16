//! Fixtures: a hand-built `ReplicationSource`, a seeded loss model and a packet reader that
//! follows the layout documented in `AGENTS.md`.
#![allow(dead_code, missing_docs)]

use bytes::Bytes;
use concordia_net_wire::{BitReader, Quantize};
use concordia_replication::snapshot::{ClientEntity, ClientReplica, FORMAT_VERSION, Replicator};
use concordia_replication::{
    Budget, ConnectionId, NetId, PropertyCondition, PropertyId, Relevance, ReplicatedEntity,
    ReplicatedProperty, ReplicationSource,
};

/// A world held as plain data.
#[derive(Clone, Debug, Default)]
pub struct Fixture {
    pub tick: u64,
    pub entities: Vec<ReplicatedEntity>,
}

impl ReplicationSource for Fixture {
    fn tick(&self) -> u64 {
        self.tick
    }
    fn entities(&self) -> Vec<ReplicatedEntity> {
        self.entities.clone()
    }
}

impl Fixture {
    pub fn new(tick: u64, entities: Vec<ReplicatedEntity>) -> Self {
        Self { tick, entities }
    }

    pub fn entity_mut(&mut self, id: u32) -> &mut ReplicatedEntity {
        self.entities
            .iter_mut()
            .find(|e| e.id == NetId(id))
            .expect("fixture entity")
    }
}

pub fn prop(id: u16, value: &[u8], condition: PropertyCondition) -> ReplicatedProperty {
    ReplicatedProperty {
        id: PropertyId(id),
        value: Bytes::copy_from_slice(value),
        changed_tick: 0,
        condition,
        quantize: Quantize::Exact,
    }
}

pub fn all(id: u16, value: &[u8]) -> ReplicatedProperty {
    prop(id, value, PropertyCondition::All)
}

pub fn entity(
    id: u32,
    position: [f32; 3],
    owner: Option<u32>,
    properties: Vec<ReplicatedProperty>,
) -> ReplicatedEntity {
    ReplicatedEntity {
        id: NetId(id),
        owner: owner.map(ConnectionId),
        position,
        archetype: "Goblin".into(),
        properties,
    }
}

pub fn at_x(x: f32) -> [f32; 3] {
    [x, 0.0, 0.0]
}

pub const C0: ConnectionId = ConnectionId(0);
pub const C1: ConnectionId = ConnectionId(1);

/// A replicator with the given connections, each at the origin with `budget` bytes.
pub fn replicator(connections: &[ConnectionId], budget: u32) -> Replicator {
    let mut r = Replicator::new();
    for &c in connections {
        r.add_connection(c, Budget::new(budget).unwrap(), [0.0; 3])
            .unwrap();
    }
    r
}

/// Builds one packet, applies it to `client` and acks everything the client produced.
pub fn tick_lossless(
    r: &mut Replicator,
    c: ConnectionId,
    client: &mut ClientReplica,
    world: &Fixture,
    relevance: &dyn Relevance,
) -> Vec<u8> {
    let packet = r.build_packet(c, world, relevance).unwrap();
    client.apply(&packet).unwrap();
    for seq in client.take_acks() {
        r.ack(c, seq).unwrap();
    }
    packet
}

/// The client's whole state, cloned for comparison.
pub fn snapshot_of(client: &ClientReplica) -> Vec<(NetId, ClientEntity)> {
    client.entities().map(|(id, e)| (id, e.clone())).collect()
}

/// A tiny seeded generator (SplitMix64) for loss and reordering.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// True with probability `percent` / 100.
    pub fn chance(&mut self, percent: u64) -> bool {
        self.next_u64() % 100 < percent
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
}

/// One decoded record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rec {
    Spawn {
        id: u32,
        archetype: String,
        props: Vec<(u16, Vec<u8>)>,
    },
    Update {
        id: u32,
        props: Vec<(u16, Vec<u8>)>,
    },
    Despawn {
        id: u32,
    },
    /// An update that also clears properties the client must drop (kind 4).
    UpdateClearing {
        id: u32,
        cleared: Vec<u16>,
        props: Vec<(u16, Vec<u8>)>,
    },
}

impl Rec {
    pub fn id(&self) -> u32 {
        match self {
            Rec::Spawn { id, .. }
            | Rec::Update { id, .. }
            | Rec::Despawn { id }
            | Rec::UpdateClearing { id, .. } => *id,
        }
    }
}

/// A decoded packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub sequence: u64,
    pub tick: u64,
    pub records: Vec<Rec>,
}

/// Reads a packet by the documented layout (panics on anything unexpected: test-only).
pub fn decode(bytes: &[u8]) -> Decoded {
    let mut r = BitReader::new(bytes);
    assert_eq!(byte(&mut r), FORMAT_VERSION);
    let sequence = r.read_varint().unwrap();
    let tick = r.read_varint().unwrap();
    let mut records = Vec::new();
    loop {
        match byte(&mut r) {
            0 => break,
            1 => {
                let id = r.read_varint().unwrap() as u32;
                let len = r.read_varint().unwrap() as usize;
                let archetype = String::from_utf8(r.read_bytes(len).unwrap()).unwrap();
                let props = props(&mut r);
                records.push(Rec::Spawn {
                    id,
                    archetype,
                    props,
                });
            }
            2 => {
                let id = r.read_varint().unwrap() as u32;
                let props = props(&mut r);
                records.push(Rec::Update { id, props });
            }
            3 => records.push(Rec::Despawn {
                id: r.read_varint().unwrap() as u32,
            }),
            4 => {
                let id = r.read_varint().unwrap() as u32;
                let n = r.read_varint().unwrap();
                let cleared = (0..n).map(|_| r.read_varint().unwrap() as u16).collect();
                let props = props(&mut r);
                records.push(Rec::UpdateClearing { id, cleared, props });
            }
            k => panic!("unknown record kind {k}"),
        }
    }
    assert_eq!(r.remaining_bits(), 0, "trailing bytes");
    Decoded {
        sequence,
        tick,
        records,
    }
}

fn byte(r: &mut BitReader<'_>) -> u8 {
    r.read_bytes(1).unwrap()[0]
}

fn props(r: &mut BitReader<'_>) -> Vec<(u16, Vec<u8>)> {
    let n = r.read_varint().unwrap();
    (0..n)
        .map(|_| {
            let id = r.read_varint().unwrap() as u16;
            let len = r.read_varint().unwrap() as usize;
            (id, r.read_bytes(len).unwrap())
        })
        .collect()
}

/// The ids of every record of a packet, in order.
pub fn record_ids(bytes: &[u8]) -> Vec<u32> {
    decode(bytes).records.iter().map(Rec::id).collect()
}
