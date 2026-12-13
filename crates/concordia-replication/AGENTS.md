# concordia-replication: agent guide

## Purpose
The replication core (M22 22.1d, ADR-0460). On the server it decides, per connection and per
tick, which entities and properties to send: spawns, despawns and deltas against what that
connection has acknowledged, filtered by relevance, ordered by priority and cut to a byte budget.
On the client it applies those packets in any order and produces acks. It reads the world only
through `ReplicationSource`, so it has no dependency on Terra (wave 2 adds that source).
Each tick every value is quantized once with `concordia_net_wire::codec::round_trip`. Baselines
compare and store those quantized bytes, and the wire carries them as length-prefixed canonical bytes.

## Public entry points
- `snapshot::Replicator`: `add_connection`, `remove_connection`, `set_viewer`, `set_budget`,
  `build_packet(conn, &dyn ReplicationSource, &dyn Relevance)`, `build_all`, `ack(conn, seq)`,
  `relevant_entities`.
- `snapshot::ClientReplica`: `apply(&[u8]) -> AppliedPacket`, `take_acks`, `entity`, `entities`.
- `relevance`: `AlwaysRelevant`, `OwnerOnly`, `Distance::new(radius)` (owner always relevant),
  `AnyOf`, `CustomRelevance` (closure).
- `priority`: `PriorityWeights` (owned bonus, closeness, starvation per tick), `Candidate`,
  `order_by_priority`.
- Shared types (`types.rs`): `NetId`, `ConnectionId`, `PropertyId`, `PropertyCondition`,
  `ReplicatedEntity`, `ReplicatedProperty`, `ReplicationSource`, `Relevance`, `Budget`.

## Packet layout (`snapshot/packet.rs`)
Byte-aligned, varints from `BitWriter::write_varint`:
`version u8 (=1) | sequence varint | tick varint | record* | 0u8`.
Records: spawn `1 | net_id | archetype_len | archetype | n | prop*`,
update `2 | net_id | n | prop*`, despawn `3 | net_id`; prop `property_id | len | bytes`.

## Invariants
- A packet never exceeds the connection's `Budget::bytes_per_tick`. Records go in priority order;
  a record that doesn't fit drops trailing properties, or waits for the next tick.
- Priority = owned bonus + closeness + starvation (ticks since last sent) x weight. Ties go to
  the lower `NetId`.
- Identical inputs give identical bytes: only `BTreeMap`/`BTreeSet` and sorted `Vec`s.
- Server per entity per connection: `Spawning` (spawn resent until acked) -> `Live` (deltas
  against the acked baseline) -> `Leaving` (despawn resent until acked). Each relevance period
  has a generation, so acks from earlier periods are ignored.
- Lost packets are never retransmitted as such: the next packet resends whatever still differs
  from the acked baseline, so the client converges under loss.
- Conditions: `OwnerOnly` goes only to the owner, `SkipOwner` to everyone but the owner, and
  `InitialOnly` in the spawn, or until delivered once if the spawn was truncated.
- Client: a property takes the value from the highest sequence that carried it. Spawns and
  updates older than the entity's newest despawn are ignored. A despawn older than the entity's
  newest spawn is ignored. Applying a packet twice changes nothing.
- Malformed packets return `ReplicationError::Packet` and change nothing; decoding never panics.
- Values are quantized (`codec::round_trip`) before they are compared, sent or stored as a
  baseline, so a quantized property only resends when its quantized value changes.
- No `unsafe`.

## Known limits (follow-ups)
- Properties that become invisible (ownership change) or are removed stay on the client.
- The client's despawn tombstones grow with the number of despawns in a session.
- A truncated update always keeps its lowest `PropertyId`s first.
- Values travel as canonical bytes of the quantized value, not bit-packed: the client has no
  per-property rule table yet. Once wave 2 gives both sides the schema, switch the prop body to
  `codec::encode_value`/`decode_value` (or `delta::write_delta` per entity).
- Ack transport (encoding acks on the wire) belongs to `concordia-net`.

## How to test
`cargo nextest run -p concordia-replication`

## References (concepts only)
- Glenn Fiedler, Gaffer On Games: "Snapshot Compression", "State Synchronization" (priority
  accumulator) and "Reliability and Congestion Avoidance over UDP" (sequence numbers and acks).
- The Quake 3 networking model (delta against the last acknowledged snapshot), as described
  publicly by Fabien Sanglard and others.
- Tim Ford, "Overwatch Gameplay Architecture and Netcode" (GDC 2017).
- Epic Games' public Unreal Engine documentation on actor relevancy, priority and replication
  conditions (concepts only; no code).
