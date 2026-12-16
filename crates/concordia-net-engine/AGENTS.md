# concordia-net-engine: agent guide

## Purpose
The `[net]` engine module (M22 wave 2, ADR-0460, ADR-0461). It turns the wave 1 crates
(`concordia-net`, `concordia-net-wire`, `concordia-replication`) into a running session inside the
engine: roles, the Terra replication bridge, RPC dispatch, relevance, the `net.*` tools, network
replays and world-hash checks.

## Public entry points (modules, by the wave 2 step that owns each)
- `config`: `[net]` (`NetSection`, `NetRole`) and the channel layout. Shared.
- `types`: `NetOwner`, `NetEntity`, `NetMap`. Shared.
- `bridge` (22.2a): property table, `TerraSource`, client apply, presentation check.
- `rpc` (22.2b): RPC registry, encode/decode, dispatch under `player:<n>`.
- `roles`, `driver`, `module` (22.2c): role tags, ownership, the server and client drivers.
- `relevance`, `methods`, `stats` (22.2d): grid relevance, dormancy, `net.*` tools, bandwidth.
- `record`, `checks` (22.2e): network replays and hash checkpoints.

## Invariants
- Standalone (no `[net]`, or `role = "standalone"`) adds nothing: same schedule, same hashes.
- Every server-side change an RPC causes is attributed to `player:<n>`.
- Presentation-only components never replicate.

## Common tasks
- **Replicate a component:** register its properties in the `bridge` property table; standalone worlds must still hash exactly as before.
- **Add an RPC:** register it in the `rpc` registry; the server applies it as `player:<n>`.
- **Check a networked run:** record with `record` and compare hash checkpoints with `checks`.

## How to test
`cargo nextest run -p concordia-net-engine`. Tests run a server and clients in one process over
`concordia_net::memory`.

## Don'ts
- Don't change a standalone world's schedule or hashes.
- Don't apply an RPC's effects under any actor but `player:<n>`.

## Status
M22 wave 2 (22.2a–22.2e) built (ADR-0460, ADR-0461 Proposed).

## References (clean room)
See ADR-0460 and ADR-0461 and the wave 1 crates' `AGENTS.md`.

## 22.2a: replicated properties (`bridge`)
- `PropertyTable::build` gives a `PropertyId` to every replicated field of every registered component (not signals), sorted by component name then declaration order; maps `NetCondition`/`NetQuantize` to replication's and the wire crate's types and checks each rule against the field's `ValueShape`. Server and client build it identically, so the spawn archetype is the entity's comma-joined table indices (short; checked on decode; `archetype_names` turns it back into names).
- A property value is the field's canonical `concordia_reflect::wire` bytes: sliced from the component's encoding when it has no arena, else through JSON. Rust and script components take the same path (`ReflectComponent` and `JsonBuilder` from the registry).
- Server: `assign_net_ids` (ids from the `NetIdCounter` resource, monotonic, never reused; ties go to the lower `EntityId`). `TerraSource` reads `NetMap` order, `NetOwner`, the `Transform` translation and `World::component_change_tick`.
- Client: `apply_to_world` reconciles the whole replica (spawn with a name-based id per `NetId`, write only differing fields, despawn what's gone).
- References: ADR-0461; Glenn Fiedler, "State Synchronization" and "Snapshot Compression" (gafferongames.com).

## 22.2e: network replays and checks
**Server replays.** `record::server_inputs(world, tick, live)` is the only door network input
takes into a server world. Live, it calls `live`, logs the tick's inputs in `ExternalInputs` under
source `"net"` (one record per tick, JSON with RPC args as lowercase hex; empty ticks record
nothing) and returns them. In a replay (`ExternalInputs::playing`) it returns the recorded inputs
and never calls `live`. The driver then applies the returned list in order: `record::announce`
(joins and leaves raise `NetPlayerJoined`/`NetPlayerLeft` on the session entity, a fixed
name-based id with `NetSession`) and `rpc::server_dispatch` for RPCs. Requirements for a replay to
reproduce the session's hashes:
- Nothing from the transport reaches the world except through `server_inputs` (no timing, peer
  ids, acks or relevance in components).
- The server driver runs at the same schedule point with or without a transport; in playback it
  still calls `server_inputs`, `announce`, `server_dispatch` and `assign_net_ids`.
- `assign_net_ids` hands ids out in `EntityId` order from the `NetIdCounter` world resource.
- `NetMismatches`, `SnapshotLog` and `ExternalInputs` are resources, which world hashes skip.

**Client snapshots.** `record::log_snapshot` keeps the newest packets (`SnapshotLog`, 256 by
default) for inspection. Client replays do not re-apply them.

**Checkpoints.** Client and server worlds never hash alike (relevance, quantization, latency), so
the checks compare what a connection acknowledged rather than whole worlds:
1. Every `checkpoint_every` ticks the server sends each connection (CHECKS) its acknowledged
   baseline: per (NetId, PropertyId), the packet the value was acknowledged in and an FNV-1a 64
   digest of its quantized bytes.
2. The client checks its replica: a value from the same packet must have the same digest; a value
   from a newer packet (or a clear) is skipped; a missing value or entity is a mismatch unless a
   newer despawn explains it. Acknowledged packets are always applied before their ack, so every
   entry is checkable when it arrives.
3. The client checks its world against its replica, reading replicated fields back through
   `TerraSource` (raw, or quantized like the wire). This catches apply bugs and local writes to
   server-owned state. Call it after the tick's packets were applied.
4. The first difference (lowest NetId, then PropertyId) goes back as a report naming the
   component, the kind and how many properties differed. The server logs it and keeps it in
   `NetMismatches` (64 by default).
Limits: interpolated or predicted fields (wave 3) will need excluding from step 3.

References: the replay external-input log (ADR-0086, D8); FNV-1a (Fowler, Noll and Vo, public
domain); acknowledged-baseline deltas as in Glenn Fiedler's public articles on snapshot
compression.

## 22.2b: RPCs
- `RpcRegistry::from_registry` collects every type with `TypeInfo.rpc` (Rust and script); an rpc
  type that isn't a signal, or has no `ReflectComponent` or wire layout, is a `Marks` error.
  Rebuild it after a script reload. Hooks: `validate_with(name, RpcValidator)` (any
  `Fn(&World, &Actor, EntityId, &DynamicValue) -> Result<(), String>`) or `validate_typed::<T>`;
  server RPCs only.
- Wire (`rpc/wire.rs`): version byte `1`, flags byte (bit 0 reliable, others refused), varint
  name length (1–256) + UTF-8, varint target `NetId` (u32), varint args length (≤ 64 KiB) + the
  signal's canonical reflect wire bytes; no trailing bytes.
- Signals leave a world through Terra's signal export (`World::withhold_signals`,
  `export_signal_copies`, `take_exported_signals`): a client withholds server RPC types (never
  delivered locally, taken by `client_outgoing`); a server copies client and multicast types
  (delivered locally and taken by `server_outgoing`). `rpc::prepare(world, rpcs, role)` sets this
  up at session start; the outgoing functions repeat it. A target without a `NetId` is logged
  and dropped.
- `server_dispatch` checks, in order: known and Server kind, declared channel matches `reliable`,
  target mapped and alive, `roles::owns`, args are one canonical value of the type, the hook.
  A refusal changes nothing, is logged (`tracing` and `RpcLog`) and returns `NetEngineError::Rpc`;
  the driver logs it and goes on. Calls are dispatched in the order given (arrival order).
- Attribution: a validated call is applied as a `RaiseRpc` `PlayOp` through the world's
  `RpcPlays` (`concordia-command`'s `PlayLog`) under `player:<n>`: stamped with seq, tick and
  actor, replayable with `PlayLog::replay` (recording is off by default; network replays turn it
  on). `RpcLog` (bounded, default 1024) keeps every call and its outcome. Handlers learn their
  caller with `rpc::caller(world, ctx.tick, rpc_name, target)` (`RpcCallers`, keyed by delivery
  tick, rpc and target; kept for two ticks).
- References: ADR-0460/0461; the engine's own signal queue, wire codec and `PlayLog`. RPC
  concepts (server/client/multicast, reliable flag, owner-only server calls, server-side
  validation) from Epic's public "RPCs" networking documentation and Godot's public
  `@rpc`/`MultiplayerAPI` class reference, behaviour only. No engine source read.

## 22.2c: roles, authority, drivers and the module
- Terra role tags (`concordia-terra/src/net_side.rs`): `NetSide` on `ProcessorDecl` and on
  exclusive systems (`.server_only()`, `.client_only()`, `System::net_side`), and a schedule
  `NetRunRole` (`Schedule::set_net_role`, applied at plan time; `append` hands a role to a
  standalone schedule, so the module's role reaches the whole play schedule). A constraint naming
  a node the role skips is ignored. No role set: the same plan as before.
- `Schedule::add_tick_end_system`: exclusive systems after the clock advances (before the
  read-only `TickEnd` hooks); `net.send` runs there, `net.receive` first in `PrePhysics` (the
  module is first in `modules_for`).
- `roles::check_role_tags(schedule, table)`: a client-only processor writing a component in the
  property table is an error naming both. `roles::owns` reads `NetOwner`.
- `NetServer`: join and reconnect get a full snapshot (the replicator's first packet for a fresh
  connection, built with a 64 MiB budget, then the `[net]` budget, capped to the SNAPSHOTS
  datagram); a join never writes the world. Drops and leaves remove the replication connection (a
  reconnect starts over). Joins, leaves and RPCs go through `record::server_inputs`; acks and
  check reports apply at once. Viewers follow each player's lowest-id owned entity.
- `NetClient`: applies the join snapshot and SNAPSHOTS, delivers RPCs, checks CHECKS after the
  poll's packets; sends server RPCs then acks (ACKS: up to 128 little-endian `u64`s a message).
- `NetModule`: QUIC from `bind`/`connect`; the server writes its certificate to `pin_file`, which
  a client pins. `BuildIdentity`: engine version, `PROTOCOL`, every module's fingerprints (the
  replay header's code identity, without the manifest hash, which differs by role).
  `NetHandle` (engine state and play state) shares the driver and the project's `[net]`
  (`section()`) with the tools. With `[net]` present the module always adds `net.receive` and
  `net.send`; they do nothing until a driver is installed (standalone, `net.session.start`
  installs one later), so standalone hashes are unchanged.
- References: ADR-0460; server authority and owner-gated input as in Glenn Fiedler's public
  "Networked Physics" and "What Every Programmer Needs To Know About Game Networking" articles.

## 22.2d: relevance, dormancy, budgets, tools and stats
- `relevance::GridRelevance` (`[net] relevance_radius`): XZ distance (height ignored), owners
  always relevant. It reports its radius, so `concordia-replication`'s `Replicator` buckets the
  frame in its `grid::SpatialGrid` and each connection checks only nearby cells (no generic grid
  existed in core or terra; the crowd grid is crowd-specific, so the grid lives in replication;
  see its AGENTS.md).
- View point: a player's owned entity with the `NetViewer` marker, else its lowest-id owned
  entity with a `Transform` (`relevance::viewer_of`, `update_viewers`).
- `relevance::replicator_for(section, table)`: dormancy from `dormant_after_ticks`, values
  bit-packed by the property table's rules; `replica_for(table)` for clients. Budgets per
  connection come from `budget_bytes_per_tick` (the driver caps them to the datagram size).
- `stats::NetStats`: per connection, the last tick's and the session's bytes, packets, RPCs, and
  bytes per entity and per property, recorded from `Replicator::last_breakdown`.
- `methods`: `net.session.start`/`stop` (mutating), `net.inspect` (server; `Replicator::explain`
  turned into a plain-words reason with the fix), `net.stats` (server; top-N entities,
  `Component.field` properties and RPC types). They reach the driver through `NetHandle`.
- References (concepts only): Epic's public Unreal documentation on relevancy, dormancy and
  replication graphs; Glenn Fiedler's "State Synchronization".
