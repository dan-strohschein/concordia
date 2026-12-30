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
  `relevant_entities`; since 22.2d `with_rules`, `with_dormancy`/`set_dormancy`,
  `explain(conn, net_id, &dyn Relevance) -> Visibility`, `last_breakdown(conn)` (bytes by
  entity and property of the last packet), `acked_baseline(conn)`, `viewer`, `budget`.
- `snapshot::ClientReplica`: `apply(&[u8]) -> AppliedPacket`, `take_acks`, `entity`, `entities`;
  since 22.2d `with_rules`, `last_changes` (spawned/updated/despawned ids of the last packet),
  `despawned_at`, `tombstones`. `ClientEntity::property_sequence` (set or cleared).
- `RuleTable` (`PropertyId -> Quantize`), `grid::SpatialGrid` (uniform XZ grid of `NetId`s).
- `relevance`: `AlwaysRelevant`, `OwnerOnly`, `Distance::new(radius)` (owner always relevant),
  `AnyOf`, `CustomRelevance` (closure).
- `priority`: `PriorityWeights` (owned bonus, closeness, starvation per tick), `Candidate`,
  `order_by_priority`.
- Shared types (`types.rs`): `NetId`, `ConnectionId`, `PropertyId`, `PropertyCondition`,
  `ReplicatedEntity`, `ReplicatedProperty`, `ReplicationSource`, `Relevance`, `Budget`.

## Packet layout (`snapshot/packet.rs`)
Byte-aligned, varints from `BitWriter::write_varint`:
`version u8 (=2) | sequence varint | tick varint | record* | 0u8`.
Records: spawn `1 | net_id | archetype_len | archetype | n | prop*`,
update `2 | net_id | n | prop*`, despawn `3 | net_id`,
clearing update `4 | net_id | n_cleared | property_id* | n | prop*`; prop
`property_id | len | bytes` (canonical quantized bytes), or `property_id | packed` for a property
with a non-`Exact` rule in the shared `RuleTable` (`codec::encode_value`, padded to a byte,
self-delimiting so no length).

## Invariants
- A packet never exceeds the connection's `Budget::bytes_per_tick`. Records go in priority order;
  a record that doesn't fit drops trailing properties, or waits for the next tick. The one
  exception: a spawn whose id and archetype alone can't fit an empty packet goes out bare and
  alone when it is first in priority order (archetypes are capped at `MAX_ARCHETYPE_BYTES` = 255,
  refused at capture with an error, so the overshoot is bounded).
- A property the client may hold but that is no longer sent to it (condition, ownership change,
  removed component) is cleared with a kind-4 record, resent until acknowledged; its baseline is
  dropped when the clear goes out, so a property that returns is always resent.
- Dormancy (off by default; `[net] dormant_after_ticks` in the engine): an entity whose digest
  (owner, position, archetype, properties) hasn't changed for N ticks is dormant. A dormant entity
  whose last diff for a connection was empty costs that connection one lookup: no priority, no
  diff, no starvation. Any change wakes it. Relevance is still checked, so it can still spawn
  for a newcomer or despawn when the viewer leaves.
- With a rule that has a `Relevance::radius`, each frame builds a `SpatialGrid` (cells the
  radius wide) and a connection checks only nearby cells, its owned entities and its tracked
  ones. Grid decision (22.2d): no generic grid exists in core or terra, and
  `concordia-terra-crowd`'s grid is crowd-specific (entries from nav agents and characters, a
  crate depending on nav and physics), so a small grid keyed by `NetId` lives here, following
  the crowd grid's pattern (XZ cells, a square query returning a superset).
- `explain` reads only what the last build recorded (starved and over-budget sets per
  connection, positions per entity), so it costs nothing per tick beyond those sets.
- Priority = owned bonus + closeness + starvation (ticks since last sent) x weight. Ties go to
  the lower `NetId`.
- Identical inputs give identical bytes: only `BTreeMap`/`BTreeSet` and sorted `Vec`s.
- Server per entity per connection: `Spawning` (spawn resent until acked) -> `Live` (deltas
  against the acked baseline) -> `Leaving` (despawn resent until acked). Each relevance period
  has a generation, so acks from earlier periods are ignored.
- Lost packets are never retransmitted as such: the next packet resends whatever still differs
  from the acked baseline, so the client converges under loss. A value that changed and changed back
  is resent until a packet with it is acked: the client may hold the one in between.
- Conditions: `OwnerOnly` goes only to the owner, `SkipOwner` to everyone but the owner, and
  `InitialOnly` in the spawn, or until delivered once if the spawn was truncated.
- Client: a packet more than `STALE_WINDOW` (1024) sequences behind the newest is ignored and not
  acknowledged; despawn tombstones older than the window are forgotten, so they stay bounded.
- Client: a property takes the value (or the clear) from the highest sequence that carried it. Spawns and
  updates older than the entity's newest despawn are ignored. A despawn older than the entity's
  newest spawn is ignored. Applying a packet twice changes nothing.
- Malformed packets return `ReplicationError::Packet` and change nothing; decoding never panics.
- Values are quantized (`codec::round_trip`) before they are compared, sent or stored as a
  baseline, so a quantized property only resends when its quantized value changes.
- No `unsafe`.

## Known limits (follow-ups)
- A truncated update always keeps its lowest `PropertyId`s first.
- Packed values are padded to a byte each (up to 7 bits lost per value) to keep records
  byte-aligned.
- A spawn resent before its ack doesn't clear properties an earlier unacknowledged spawn carried
  (they are cleared once the entity is live).
- The world is still read and digested once per tick in full (`ReplicationSource::entities`);
  dormancy saves the per-connection work, not the capture.
- Ack transport (encoding acks on the wire) belongs to `concordia-net`.

## Common tasks
- **Feed a new world:** implement `ReplicationSource` (the server's read side) and `Relevance`; the replicator never touches Terra itself.
- **Debug what a connection gets:** `Replicator::explain(conn, net_id, &relevance)` for visibility, `last_breakdown(conn)` for bytes by entity and property.
- **Tune bandwidth:** `set_budget` per connection, rules with `with_rules`, dormancy with `with_dormancy`/`set_dormancy`.

## How to test
`cargo nextest run -p concordia-replication`

## Don'ts
- Don't depend on Terra; read the world only through `ReplicationSource`.
- Don't send unquantized values; every value goes through `round_trip` once per tick.

## Status
M22 22.1d built; 22.2d added relevance, dormancy, budgets and explain (ADR-0460 Proposed).

## References (concepts only)
- Glenn Fiedler, Gaffer On Games: "Snapshot Compression", "State Synchronization" (priority
  accumulator) and "Reliability and Congestion Avoidance over UDP" (sequence numbers and acks).
- The Quake 3 networking model (delta against the last acknowledged snapshot), as described
  publicly by Fabien Sanglard and others.
- Tim Ford, "Overwatch Gameplay Architecture and Netcode" (GDC 2017).
- Epic Games' public Unreal Engine documentation on actor relevancy, priority and replication
  conditions (concepts only; no code).

## 22.2d (relevance, dormancy, budgets, wave 1 limits, explain, breakdowns)
References (concepts only): Epic's public Unreal documentation on network relevancy, actor
dormancy and the Replication Graph's spatial grid; Glenn Fiedler's "State Synchronization"
(priority accumulator); the FNV-1a hash (public domain).

