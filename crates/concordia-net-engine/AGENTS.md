# concordia-net-engine: agent guide

## Purpose
The `[net]` engine module (M22 wave 2, ADR-0460, ADR-0461). It turns the wave 1 crates
(`concordia-net`, `concordia-net-wire`, `concordia-replication`) into a running session inside the
engine: roles, the Terra replication bridge, RPC dispatch, relevance, the `net.*` tools, network
replays and world-hash checks.

## Public entry points (modules, by the wave 2 step that owns each)
- `config`: `[net]` (`NetSection`, `NetRole`) and the channel layout. Shared.
- `types`: `NetOwner`, `NetReplicated`, `NetEntity`, `NetOrigin`, `NetParent`, `NetMap`. Shared.
- `bridge` (22.2a): property table, `TerraSource`, client apply, presentation check.
- `rpc` (22.2b): RPC registry, encode/decode, dispatch under `player:<n>`.
- `roles`, `driver`, `module` (22.2c): role tags, ownership, the server and client drivers.
- `relevance`, `methods`, `stats` (22.2d): grid relevance, dormancy, `net.*` tools, bandwidth.
- `record`, `checks` (22.2e): network replays and hash checkpoints.
- `predict` (22.3a): client-side prediction and reconciliation.
- `interp`, `rewind` (22.3c): interpolation on clients, what players saw on the server.
- `simulate` (22.3e): `[net.simulate]`, a client's connection made worse on purpose.

## Invariants
- Standalone (no `[net]`, or `role = "standalone"`) adds nothing: same schedule, same hashes.
- Every server-side change an RPC causes is attributed to `player:<n>`.
- Presentation-only components never replicate.

## Common tasks
- **Replicate a component:** register its properties in the `bridge` property table; standalone worlds must still hash exactly as before.
- **Network an entity:** give it any component with a replicated field, or `NetReplicated` to share just its `Transform` and parent. Put it in the scene, or spawn it in play from a prefab or template; one spawned component by component arrives with its replicated fields only.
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
- Server: `assign_net_ids` (ids from the `NetIdCounter` resource, monotonic, never reused; ties go to the lower `EntityId`). `TerraSource` reads `NetMap` order, `NetOwner`, the world position (`concordia_scene`'s `lod_position`) and `World::component_change_tick`; `TerraSource::read` reads the world once a tick (`TickSource`) for every connection.
- Client: `apply_to_world` writes what the last packet touched (links or spawns the local entity, writes only differing fields, puts away or despawns what's gone).
- References: ADR-0461; Glenn Fiedler, "State Synchronization" and "Snapshot Compression" (gafferongames.com).

## 22.3-pre-d: real entities on clients (`bridge::{ids, origin, spawns, apply}`)
- **Who is networked** (`PropertyTable::enrolling_names` and `ids::enrols`): an entity with a component that has replicated fields, or `NetReplicated`. `Transform`, `NetOrigin` and `NetParent` replicate but enrol nothing. `ReplicatedComponents` and `check_role_tags` use the same list, so a client-only system may still write `Transform` (a camera, cosmetics).
- **`Transform`**: translation and scale exact, rotation 16 bits a component. `TerraSource` leaves out a value its rule can't carry (a NaN or zero rotation) with a warning; clients keep the last good one.
- **Origins.** `bridge::note_scene` keeps the ids a play world begins with (spawners' entities included); streamed scenes come from `Level`. `concordia_scene::SpawnOrigins` records prefab and template spawns, only in a world that has the resource (`NetServer::prepare` adds it). On enrolment the server sets `NetOrigin` (`initial_only`): `Scene(id)`, `Spawned(Prefab { prefab, instance, node, at })`, `Spawned(Template(name))`, or no component for a bare entity.
- **Resolving** (`ClientSpawns::claim`): the client's own scene entity; a node of a prefab instance, which the first node to arrive spawns whole through `concordia_scene::fill_prefab` (the scripts' path; ids are name-based on the server's root and the prefab entity); or `CompiledTemplate::spawn` (`TemplateLibrary`). Anything else (unknown, already linked, missing or refused by `PrefabLibrary`) is a logged error and a bare entity. A spawn cut short by the budget waits for its origin (`awaits_origin`).
- **Going away** (`ClientSpawns::lose`): a scene entity, or a node of an instance that still has linked nodes, becomes `Inactive` with what it owns, and comes back on return (what the scene itself has inactive stays so). An instance goes when its last linked node does. `settle_join` puts away the scene's networked entities the join snapshot lacks.
- **Parents.** The server derives `NetParent` from `Parent` each tick: `Root`, `Networked(net id)`, `Scene(id)` or `Local` (clients keep theirs). A child whose parent hasn't arrived waits in `ClientSpawns::orphans`.
- `SpawnOrigins`, `ClientSpawns`, `TemplateLibrary` and the scene ids are resources, never hashed.
- **Limits:** what a script changes on a spawned prefab without a replicated field (overrides, extra components) doesn't reach clients. A child is hidden with a scene parent that is out of sight. A scene entity from a level the client hasn't streamed in yet arrives bare. Toggling `Hidden` or `Inactive` on the server isn't replicated. A prefab whose networked nodes don't include its root doesn't follow the root's moves. Origins are recorded from the session's start on.
- References (concepts only): Epic's public documentation on actor replication, actor relevancy and attachment replication.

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
Step 3 leaves out what `bridge::LocalValues` keeps: predicted components, and a `Transform` interpolation is moving.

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
  (delivered locally and taken by `server_outgoing`). `take_exported_signals` gives every type's
  signals in the order raised, so RPCs keep it across types within a channel. `rpc::prepare(world, rpcs, role)` sets this
  up at session start; the outgoing functions repeat it; `rpc::release` undoes it when a session
  stops. A target without a `NetId` is logged and dropped.
- Before the join snapshot is applied no target has a `NetId`, so a client keeps its server RPCs
  by local entity in `WaitingRpcs` (`MAX_WAITING_RPCS`, 256; one more is refused with a warning
  naming it). They go out in order at the first tick end after the snapshot, before that tick's
  own. One whose target still has no `NetId` then (not networked, or not relevant to this client)
  is dropped with a warning, as after the join. A refused join drops them all.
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
- `net.session.start` re-plans the running play schedule for its role between ticks
  (`Engine::set_play_net_role`, `SimLoop::set_net_role`); a schedule that can't take the role
  refuses the start and changes nothing. `net.session.stop` returns it to standalone and
  `NetDriver::release` gives RPC signals back to local play. A session started before play gives
  the next play session its role. **Limits:** what the session replicated stays in a stopped
  client's world, entities it hid stay inactive, and level travel ends the session.
- References: ADR-0460; server authority and owner-gated input as in Glenn Fiedler's public
  "Networked Physics" and "What Every Programmer Needs To Know About Game Networking" articles.

## 22.2d: relevance, dormancy, budgets, tools and stats
- `relevance::GridRelevance` (`[net] relevance_radius`): XZ distance (height ignored), owners
  always relevant. It reports its radius, so `concordia-replication`'s `Replicator` buckets the
  frame in its `grid::SpatialGrid` and each connection checks only nearby cells (no generic grid
  existed in core or terra; the crowd grid is crowd-specific, so the grid lives in replication;
  see its AGENTS.md).
- Positions are world positions, so a child of a moved parent is relevant where it stands.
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

## 22.3a: prediction (`predict`, ADR-0462)
- **Opting in:** `[net.prediction] enabled` on the client; `NetPredicted` beside `NetOwner` on the entity, set by the server; `#[reflect(rpc(server, predicted))]` on the input; `.predicted()` on the system.
- `Prediction` (client, run by the schedule's `Predictor` through `NetDriver::predict`): `track` (who is predicted; marks them `Predicted`), `reconcile` (compare, correct, or hold past the cap), `run` (one predicted tick and its `Record`). Its `RaisedRpc`s that aren't inputs go out at the tick's end as before.
- `InputFrame` (INPUTS, channel 6): every unprocessed tick with its calls. `InputBuffer` (server, one a player, `NetServer::inputs`): `accept` and one `release` a server tick; the policy is in ADR-0462. Released calls are `NetInput::Predicted { player, tick, call }`, checked and dispatched like any server RPC.
- A SNAPSHOTS message starts with a header (`with_header`, `split_header`): the processed input tick and a digest of the player's predicted entities. An input released on tick S acts on S + 1, so `processed` trails `released` by a tick. `snapshot_budget` leaves room for the header; the join snapshot has none.
- `bridge::LocalValues` (a client world's resource): components the client writes itself. `apply_to_world` doesn't overwrite them and checkpoints don't compare them. Interpolation marks its own there too (`interpolate`).
- `PresentedOffset` (`concordia-scene`) hides a correction while it fades (`predict/smooth.rs`).
- `net.stats` on a client reports corrections, re-run ticks and the component that differed last.
- **Limits:** a predicted system that reads other entities, `SimClock` or random numbers is corrected more often, since a re-run sees the present. Exact float fields must match bit for bit, so machines that round differently correct often (quantize the field or give it a `tolerance`). Inputs and other RPCs don't keep their order between them. Signals predicted systems raise don't reach the client's other systems, except multicast RPCs (22.3b). A cap at or below `input_buffer_ticks` can keep a client from predicting. After a latency drop the server's buffer drains by one tick in 16. Visual graphs can't mark a system or an RPC predicted.
- References (concepts only): Valve's public developer wiki ("Source Multiplayer Networking", "Latency Compensating Methods", "Prediction"); Glenn Fiedler, "Networked Physics" and "State Synchronization" (gafferongames.com); Gabriel Gambetta, "Fast-Paced Multiplayer"; Epic's public documentation on character movement networking. No engine source read.

## 22.3b: movement, actions and cosmetics (`predict/actions.rs`, `predict/cosmetics.rs`, ADR-0462)
- **Movement** is `concordia-physics`' `CharacterMover` and `MoveInput`; nothing here knows about it. `history::Own` holds the components predicted systems write *per entity* (`PredictPass::writes`).
- **Comparing:** `Match::Near` (the field's `tolerance` or the wire's rounding) decides whether to correct; a correction, a hold or leaving prediction then takes the server's values with `Match::Exact`, so checkpoints agree.
- **Actions:** `Unsettled` keeps the actions a first run started, each with the `Record` before its tick. `settle` decides those up to the processed tick against the replica's `PredictedActions`; `undo` restores the record of a refused one, and `tell_rejected` stops its cues and raises `ActionRejected`.
- **Cosmetics:** multicasts raised in the pass are withheld from it (`rpc::withhold_multicasts`), raised in the client's world on a first run, and remembered for 30 ticks past the processed one, so `NetClient::on_rpc` drops the server's copy.
- `PresentedOffset` isn't used for corrections over `snap_distance`.
- **Limits:** a cosmetic must be raised with the same arguments on both sides, or it plays twice. If the server's copy of an unreliable one is lost, the next identical multicast within half a second or so may be dropped. Particles already spawned by a rejected action finish by themselves; a game stops other things on `ActionRejected`. Nothing can be spawned ahead of the server.
- Tests: `tests/predicted_movement.rs` (real physics, `tests/support/walk.rs`), `tests/predicted_actions.rs`. References as for 22.3a.

## 22.3c: interpolation and lag compensation (`interp`, `rewind`, ADR-0462)
- **Client:** `NetClient::with_interpolation(delay_ms, rate)`, which the module calls from `[net] interpolation_ms`. Without the call, or at 0, every value shows at once (what most tests want). `Interpolation`: `begin` (notes what the screen showed), `note` (after each applied packet), `advance` (once a tick, after the packets: moves the clock, writes `Transform`), `take_back` (a prediction ended).
- `interp/clock.rs` estimates the server's tick; `interp/track.rs` keeps one entity's snapshots and says where it is shown. Only moving tracks cost anything per tick. The interpolation maths is `Transform::toward` and `jumps_to` (`concordia-scene`), which the server's rewinds use too.
- One writer per `Transform`: `Prediction::predicts` decides. A predicted entity's track stays current without writing, so it can take over at any tick.
- **Server:** `with_view`/`split_view` put the moment in front of RPC and INPUTS messages (a message without one is still accepted). `Sights` bounds it by the acks and keeps it with each waiting input. `NetInput::Viewed` records it; `PlayerViews` (Terra) hands it to physics. A tick has one view a player: that of its predicted input if there is one, else of its last RPC.
- `net.stats`: `interpolation` on a client, `rewinds` on a server.
- **Limits:** only `Transform` interpolates. A client's `interpolation_ms` above the server's by more than 100 ms makes its claims get clamped. Both sides must tick at the same rate. A predicted character meets others where they are shown, not where the server has them. After a long hold an entity moves to its new place in one step. A child that waited for its parent to arrive starts where it is.
- References (concepts only): Valve's public developer wiki ("Source Multiplayer Networking", "Lag Compensation", "Interpolation"); Glenn Fiedler, "Snapshot Interpolation" (gafferongames.com); Gabriel Gambetta, "Entity Interpolation" and "Lag Compensation"; Epic's public documentation. Written from general knowledge of these; no engine source read.

## 22.3e: simulated lag and the connection's state (`simulate`, `NetConnection`)
- `[net.simulate]` (`SimulateSection`: `latency_ms`, `jitter_ms`, `loss`; all 0 is off) is the client's. **Every number is one way and applies both ways**: `latency_ms = 75` adds 150 ms to the round trip. Off, the real transport is used as it is; on, `ClientLink` puts `concordia_net::link::LinkSimulator` around it, moved on by one tick each `NetClient::receive`, so a message also waits for the next tick.
- Change it while playing with `NetHandle::simulate` (or `NetClient::simulate`); a bad value changes nothing. 22.3d's controls go through it.
- `NetClient::leave_now` (play stops, `net.session.stop`): says goodbye, delivers what the simulator still holds and waits up to 300 ms for the connection to close. Without it QUIC drops the goodbye with the endpoint and the server holds the slot for `reconnect_grace_secs`.
- `NetConnection` on a client world's session entity says `Connecting`, `Joined`, `Refused` or `Lost`, and which player this is. It never replicates and servers have none.
- What a client hangs on a networked entity (`Parent` or `OwnedBy`: shapes from a client-only system) goes when that entity is despawned, except parts that are networked themselves (`bridge::spawns::local_subtree`).
- A client whose connection ended drops what it raises.
- Tests: `tests/simulate.rs` (real QUIC on localhost, real time); the sample's are `coop` in `tests/integration`.
