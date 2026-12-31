# M22: Networking and multiplayer (dedicated servers, replication, RPCs, configurable prediction)
Status: **Done 2026-12-31** (the gate and the full regression passed on Linux, the gate also on the author's Mac, and the author passed both checkpoints; see "Closed" under As built). Author decision 2026-12-12; N1–N12 settled with the author; R1–R9 refined waves 3 and 4 on 2026-12-30; ADR-0460 to ADR-0463 Accepted · Depends on: M0 (the fixed-step loop), M2 (scripts, replay), M3 (headless engines, Studio), ADR-0063 (the determinism contract and presentation-only state), ADR-0086 (replay v1), M21 (script access to gameplay, saves, level travel; wave 2 rebases on it), **M19 19.1a (`concordia-runtime`) and 19.3–19.4 (cook and pack) for wave 4's server build** · Detail level: **Refined** (waves 3 and 4: 2026-12-30) · Estimated effort: ~12 weeks of agent time (range 9–16), shortened in wall time by parallel steps

> Added on 2026-12-12 by the author's decision: **co-op play for the reference port in the future** (the port is single-player today). It starts at 4 players and is built to grow to 100+.
>
> **Structure:** four **waves**, each split into **lettered steps** (22.1a, 22.1b, …). The lettered steps of one wave are built in parallel by subagents. Waves run in order. **The full regression runs once, at the end of the final wave.**
>
> **Not test-first.** M22 follows the author's development path (below).
>
> **Nothing blocks it.** M19 and M21 are done, so waves 3 and 4 build on `main`, packaging included.

## Goal & context
Concordia plays a game on one machine. M22 lets several players share one game:
- **A dedicated server is in charge.** It runs the simulation, decides every outcome, and sends each client what it needs.
- **Clients feel instant.** They predict what the game developer configured (movement, ability starts, projectiles, …) and correct themselves when the server disagrees.

**The engine already has the foundations:**
- a fixed-step, deterministic simulation with world hashes (ADR-0063)
- presentation-only state kept out of the simulation: the line between what is replicated and what each machine derives
- replays with an external-input log (`concordia_core::external::ExternalInputs`, ADR-0086)
- attributed changes: every world mutation goes through `concordia-command` with an `Actor`
- reflected components (`concordia-reflect`)
- change ticks in Terra (`World::change_tick`)
- headless engines
- M19's coming runtime split (a server is the player runtime without the renderer)

M22 builds on them; it doesn't build a second simulation path.

## The author's decisions (2026-12-12)
| # | Question | Decision |
|---|---|---|
| N1 | The model | **The server is in charge, with client prediction** (the Unreal model) |
| N2 | Why | **Future co-op for the reference port** (single-player today); a general engine feature for any genre |
| N3 | Topology | **Dedicated servers first.** Player-hosted (listen) servers go to the backlog |
| N4 | Scale | **4 players to start, designed to reach 100+** (relevance and bandwidth budgets from day one) |
| N5 | Prediction | **Configurable by the game developer:** the engine provides predict, correct and replay; each game opts in per thing (movement, ability starts, projectiles, custom) |
| N6 | How game code networks | **Unreal-style RPC functions** (`Server`, `Client`, `Multicast`; reliable or unreliable) plus **replicated properties**. On the server an RPC's world changes still go through `concordia-command` with the calling player's `Actor` |
| N7 | Server platforms | **Linux x86_64** (shipped) and **macOS** (development only). Linux ARM64 and Windows servers go to the backlog |
| N8 | Scale proof | **The gate uses 4 real clients.** A **written test plan** for 100 bot clients is a deliverable; it's built later, once the rest of the engine is complete |
| N9 | Structure | **Waves, each split into lettered steps;** the full regression after the final wave |
| N10 | Join and leave | **Join mid-game** (a full snapshot) and **reconnect** within a grace period |
| N11 | Editor | **Play-test with a local server plus 1–4 client windows in the editor,** with lag and loss controls per client; the same through MCP |
| N12 | Security | **Always encrypted** (QUIC with TLS), **server-issued session tokens**, every RPC validated, clients never trusted. Accounts, matchmaking and anti-cheat are later plugins |

## Refinement decisions (2026-12-30, approved by the author)
| # | Decision |
|---|---|
| R1 | **M22 runs now; M23 pauses at checkpoint 3.** After M22: the rest of M23, M17, Windows (19.7), M25, and M14 last |
| R2 | **A groundwork step (22.3-pre) comes first**, for the gaps found in the code as built |
| R3 | **Prediction is off unless a game opts in**, per entity and per system |
| R4 | **The interpolation delay defaults to 100 ms**, configurable |
| R5 | **The lag-compensation cap defaults to 350 ms**, configurable (200 ms until checkpoint 1; raised by the author on 2026-12-30) |
| R6 | **Projectile prediction is optional and the last part of 22.3b**; it moves to the backlog if it drags |
| R7 | **The sample (22.3e) comes before the editor play-test (22.3d)**; the author plays it with simulated lag (**checkpoint 1**) |
| R8 | **`concordia-server` links no renderer**, so `concordia-runtime` gets a `render` feature (22.4a) |
| R9 | **The full regression at M22's end also covers the merged M23 work**; M23 still runs its own at its end |

## Scope / Non-goals
**Scope**
- **Transport:** QUIC through `quinn` (MIT/Apache) with `rustls`. Reliable ordered streams and unreliable datagrams as channels, heartbeats, timeouts.
- **The wire format:** compact encoding of reflected values (quantization hints, bit-packing), deltas against acknowledged baselines, and a version handshake using the replay build identity (ADR-0072).
- **A link simulator** (latency, jitter, loss, reordering, bandwidth caps) and an in-memory transport for tests.
- **Replication:**
  - network ids for entities
  - spawn and despawn
  - replicated properties with conditions (owner only, skip owner, initial only)
  - change detection from Terra's change ticks
  - per-connection relevance, priority and bandwidth budgets
- **RPCs:** `Server`, `Client` and `Multicast`, reliable or unreliable, from Rust gameplay code and from scripts (guest SDK and WIT). They're validated on the server, and changes run as commands under a new `ActorKind::Player` (`player:<n>`).
- **Roles and authority:** a server, client or standalone role per engine. Systems are tagged server, client or both in the Terra schedule. Ownership of entities.
- **How existing systems network:**
  - Physics runs on the server; clients interpolate.
  - Animation replicates state, not poses.
  - Particles and sounds come from multicast events, as cosmetic presentation.
- **Configurable prediction:**
  - input buffers by tick
  - predicted components and systems marked by the game
  - correction by rewinding the predicted components and re-simulating
  - smoothing
- **Built-in predicted movement** for the physics character controller, and a generic **predicted action** (start now, confirm or reject).
- **Remote entities and lag compensation:** interpolation for remote entities, and server-side history for checking hits.
- **Sessions:** connect, session tokens, join mid-game, reconnect within a grace period, leave. The server's tick rate and client send rate are set in `[net]`.
- **Replays and debugging across the network:**
  - The server records client RPCs as external inputs.
  - Clients record received snapshots.
  - World-hash checkpoints are exchanged so a mismatch is caught.
- **Tools:** the Engine API and MCP tools `net.session.start/stop`, `net.inspect` and `net.stats` (within the per-role tool budget), and a Studio skill.
- **The editor:** multi-client play-testing.
- **The dedicated server binary:** `concordia-server`, plus a packaged Linux server build through M19's cook.
- **An original co-op sample:** `examples/m22-coop`.
- **The 100-bot scale test plan** (written, not built).

**Non-goals**
- **Server hosting:**
  - player-hosted (listen) servers, NAT traversal and relays (Steam Networking relay stays an optional plugin)
  - Linux ARM64 and Windows servers
- **Online services:** accounts, matchmaking, lobbies and anti-cheat, as later plugins.
- **The 100-bot soak, built** (planned here, built later; N8).
- **Rollback of non-predicted state, and lockstep or peer-to-peer models.**
- **Making the port game multiplayer:** that's the port's own later work.
- **Networked destruction** (later-backlog §12) and networked cloth.

## Dependencies (what must already exist, from which milestone)
- **M0 and ADR-0063:** the fixed-step loop, processor phases, world hashes, and presentation-only state.
- **M2 and ADR-0086:** script hosts (native, WASM), replay, `ExternalInputs`.
- **M3:** headless engines, the Engine API, MCP, Studio roles and their tool budgets.
- **M21:** scripts reaching gameplay systems, saves, level travel, and subsystems. **Wave 2 rebases on whatever M21 has merged.**
- **M18:** the editor workspace, for the multi-client play-test.
- **M19 19.1a and 19.3–19.4:** `concordia-runtime`, plus the cook and pack, for wave 4's server binary and server package. All merged (M19 is done).

## Crates, modules & directories (created / touched)
**New crates**
- `crates/concordia-net`: transport (QUIC, channels, sessions, tokens), the link simulator, and the in-memory transport.
- `crates/concordia-net-wire`: the wire format (value codec, quantization, deltas, the version handshake).
- `crates/concordia-replication`: network ids, snapshots and deltas per connection, relevance, priority and budgets. It works against a `ReplicationSource` trait so it can be tested without Terra.
- `crates/concordia-net-engine`: the `[net]` engine module (roles, RPC dispatch, the Terra bridge, prediction and correction, interpolation, lag compensation).
- `crates/concordia-server`: the dedicated server binary.

**Touched**
- `concordia-reflect` and `concordia-reflect-derive`: replication marks (`#[reflect(replicated(...))]`).
- `concordia-terra`: system role tags; change tracking per column read by replication.
- `concordia-command`: `ActorKind::Player`.
- `concordia-script-protocol`, `concordia-script-guest`, the WIT files and the script hosts: replicated script components, RPC declarations and calls.
- `concordia-physics`: character controller prediction hooks.
- `concordia-app` (and `concordia-runtime` once M19 creates it): `[net]`.
- `concordia-api`, `concordia-mcp`, `concordia-studio`: the `net.*` tools and a skill.
- `concordia-cli`: `concordia run --server` / `--connect`, and `concordia package --server`.
- `editor/ui`: multi-client play and net stats.

**Also**
- `examples/m22-coop/`
- `docs/networking/scale-test-plan.md`
- `tests/gates/m22_networking.rs`

## How M22 is built and tested (the author's development path)
For each wave:
1. **Code the whole wave first.** Its lettered steps are built in parallel by subagents, with no file overlap between steps. Then **build** it.
2. **Write the new tests** for the wave's use cases (each step's list below), and **build them**.
3. **Run the new tests.** Fix the failures and **re-run only the failures** until they pass.
4. **Re-run all of the wave's new tests.** Repeat steps 3–4 until they're green.

**After the final wave:**
- Run the **full regression suite**. Fix only the failures and re-run only those, then re-run the whole regression suite once more.
- Close the milestone (gate, Status, As built).
- **Clean up the disk:** prune `build/<hash>`, stale target and artefact folders, and scratch worktrees. Never `cargo clean`.

## Phases
### Wave 1: Foundations (new crates only; can start now)
**22.1a: Transport** (`concordia-net`)
- **What it builds:**
  - QUIC through `quinn` and `rustls`: a reliable ordered stream per channel, and unreliable datagrams.
  - Connection lifecycle, heartbeats, timeouts and MTU handling.
  - A `Transport` trait, so tests swap in memory.
  - Development certificates generated per server; clients pin the certificate the server hands them at join.
- **Tests:**
  - `channels_deliver_reliable_in_order`
  - `datagrams_may_drop_but_never_corrupt`
  - `a_silent_peer_times_out`
  - `traffic_is_encrypted`

**22.1b: The wire format** (`concordia-net-wire`)
- **What it builds:**
  - A codec for reflected values, with optional quantization (positions, rotations, normalized floats) and bit-packing.
  - Deltas against a baseline.
  - A version handshake that refuses a mismatched build identity, with a clear reason.
- **Tests:**
  - `values_round_trip`
  - `quantized_values_stay_within_their_error`
  - `a_delta_against_its_baseline_reconstructs_the_value`
  - `a_mismatched_build_is_refused_with_a_reason`

**22.1c: The link simulator** (`concordia-net`)
- **What it builds:** latency, jitter, loss, duplication, reordering and bandwidth caps, applied to any `Transport`. Seeded, so tests repeat.
- **Tests:**
  - `same_seed_same_link_behaviour`
  - `loss_and_latency_match_their_settings_statistically`

**22.1d: The replication core** (`concordia-replication`)
- **What it builds:**
  - Network ids; spawn and despawn.
  - A snapshot and delta per connection against that connection's last acknowledged baseline.
  - Property conditions.
  - A relevance interface (always, owner only, distance, custom).
  - Priority and accumulated starvation.
  - A byte budget per connection per tick.
  - Written against `ReplicationSource`.
- **Tests:**
  - `a_client_converges_to_the_server_state_under_loss`
  - `only_changed_properties_are_sent`
  - `irrelevant_entities_are_not_sent_and_are_despawned_on_leaving_relevance`
  - `the_budget_is_never_exceeded_and_starved_entities_rise_in_priority`

**22.1e: Sessions and security** (`concordia-net`)
- **What it builds:**
  - The join handshake, and server-issued session tokens.
  - A full snapshot on join mid-game.
  - Reconnect within a grace period, and leave.
  - A cap on players.
- **Tests:**
  - `join_mid_game_gets_a_full_snapshot`
  - `a_dropped_player_reconnects_with_its_token_inside_the_grace_period`
  - `an_expired_or_forged_token_is_refused`
  - `the_player_cap_is_enforced`

### Wave 2: Into the engine (rebases on M21)
**22.2a: Replicated properties**
- **What it builds:**
  - `#[reflect(replicated)]` with conditions and quantization hints on Rust components.
  - The same marks on script-defined components.
  - Dirty detection from Terra's change ticks, per column.
  - Presentation-only components can't be marked replicated; this is checked when the schedule is built.
- **Tests:**
  - `a_marked_field_replicates_and_an_unmarked_one_does_not`
  - `presentation_components_cannot_be_replicated`
  - `script_components_replicate`

**22.2b: RPCs**
- **What it builds:**
  - `Server`, `Client` and `Multicast` functions, reliable or unreliable, declared in Rust (an attribute) and in scripts (guest SDK and WIT).
  - A validation hook per server RPC.
  - A server RPC runs as commands under `ActorKind::Player` (`player:<n>`), so attribution, replays and undo work as before.
  - Calls are ordered within a reliable channel.
- **Tests:**
  - `a_server_rpc_runs_as_the_calling_players_commands`
  - `an_rpc_failing_validation_changes_nothing_and_is_logged`
  - `a_client_cannot_call_another_players_owned_entity`
  - `multicast_reaches_every_relevant_client`

**22.2c: Roles, authority and the `[net]` module** (`concordia-net-engine`)
- **What it builds:**
  - The roles: server, client and standalone.
  - Systems tagged server, client or both in the Terra schedule. A tag that contradicts a system's access is an error.
  - Entity ownership.
  - The physics server simulates and clients interpolate; animation replicates state.
  - Cosmetic particles and sounds play from multicast events.
  - Standalone stays exactly as today: no network module, and the same world hashes.
- **Tests:**
  - `standalone_hashes_are_unchanged`
  - `server_only_systems_never_run_on_clients`
  - `owned_entities_accept_their_owners_input_only`

**22.2d: Relevance and budgets in the engine; tools**
- **What it builds:**
  - Spatial relevance over a grid. Reuse `concordia-terra-crowd`'s grid rather than writing another.
  - Dormancy for still entities.
  - Budgets per connection, from `[net]`.
  - The Engine API and MCP tools `net.session.start/stop`, `net.inspect` (what each client sees, and why) and `net.stats` (bandwidth by entity and property). These stay within the per-role budget.
  - A Studio skill.
- **Tests:**
  - `distance_relevance_follows_the_player`
  - `dormant_entities_cost_nothing`
  - `net_inspect_explains_a_missing_entity`
  - the role tool-budget test

**22.2e: Replays and checking across the network**
- **What it builds:**
  - The server records each client RPC and join as external inputs, so a server replay reproduces the session.
  - Clients record received snapshots.
  - Periodic world-hash checkpoints are exchanged; a mismatch is reported with the first differing component.
- **Tests:**
  - `a_server_replay_reproduces_the_session_hashes`
  - `a_planted_mismatch_is_reported_with_the_component`

### Before wave 3: Groundwork (22.3-pre)
Added at wave 3's refinement (2026-12-30), from checking the plan against `main` as M19, M21 and M23a left it. Four pieces, one PR each.

**22.3-pre-a: Who runs what.**
- **The gap:** only `physics.step` is `server_only`, so AI (all of M23a), navigation, crowds and destruction also run on clients and fight the server's state.
- **What it builds:** a role tag on every engine system that decides an outcome (`concordia-ai`, `concordia-nav`, `concordia-terra-crowd`, `concordia-destruction`, scene velocity, tweens that write simulation state). Systems that only derive presentation stay on both sides. Each crate's `AGENTS.md` lists its tags.
- **Tests:** `ai_and_navigation_never_run_on_clients`; `every_engine_system_states_its_side` (a new system without an entry fails); `standalone_hashes_are_unchanged` stays green.
- **As built (2026-12-30):** `server_only`: every `ai.*`, `nav.*`, `crowd.*` and `traffic.*` system, `destruction.break` and `integrate_velocity`. The committed list is `crates/concordia-app/tests/net_sides.rs`.
- **Differs from the plan:** `anim.tween` stays on both sides. One system runs every tween, so tagging it would stop UI and other local tweens on clients. `anim.properties`, `anim.montage`, `terra.timers`, `vfx.finish` and `audio.playback` do both jobs too, and also stay.
- **Found:** the engine's `Transform` has no replicated fields, so nothing the server moves moves on a client yet: 22.3-pre-d. Script processors can't state a side: 22.3-pre-c. A client doesn't see `destruction.break`'s pieces (networked destruction is a non-goal). A client's `nav.click` does nothing by itself; a game sends the click as a server RPC.

**22.3-pre-b: One character's move.**
- **The gap:** characters move inside the whole physics step, and because a client never steps physics, its Jolt world is empty: a predicted character would have nothing to collide with.
- **What it builds:** the character move as its own function, which the server's step calls unchanged; saving and restoring one character's state; a client-only `physics.follow` that keeps bodies at their replicated poses without simulating them.
- **Tests:** `moving_one_character_matches_the_full_step_bit_for_bit`, `a_restored_character_repeats_its_move`, `a_clients_physics_world_follows_replicated_bodies`, `characters_step_exactly_as_before` (state hashes).
- **As built (2026-12-30):** `PhysicsRuntime::move_character`, `save_character`, `restore_character` and `follow_world`, reached in play through the `PhysicsCharacters` resource. `SystemCtx::role` tells a system its role. 22.3a adds a call that sets a character's velocity and ground from the server's `CharacterState` (ADR-0462, decision 6). Moving platforms may differ slightly between client and server; 22.3b tests that.

**22.3-pre-c: Wave 2's limits.**
- **What it builds:**
  - Relevance and view points use world positions, so children are placed correctly.
  - Server RPCs keep the order they were raised in, across types, within a channel.
  - RPCs raised before the join wait in a bounded queue and are sent on joining; an overflow is refused with a warning.
  - A script processor can state its side (server, client or both; both when it says nothing).
  - `net.session.start` gives the play schedule its role, and `net.session.stop` returns it to standalone.
- **Tests:** `a_child_entity_is_relevant_where_it_stands`, `rpcs_of_two_types_arrive_in_the_order_raised`, `rpcs_raised_before_joining_arrive_after_it`, `a_server_only_script_processor_never_runs_on_a_client`, `a_started_session_skips_server_only_systems_on_clients`.
- **Stays a limit:** level travel restarts a session.
- **As built (2026-12-30):** world positions come from the scene crate's `lod_position`, and the server reads its world once a tick for all connections instead of once per connection. Terra numbers exported signals as they are raised, which also orders client and multicast RPCs. Up to 256 server RPCs wait for the join snapshot; one whose target has no network id then is dropped with a warning. `SimLoop::set_net_role` re-plans between ticks and leaves the role as a world resource, so scripts' end-of-play processors honour it too. `ProcessorDesc.side` crosses WASM as reserved `concordia:net-side` traits (as subsystems do), so no WIT record, protocol version or compiled module changes. Visual graphs can't state a side yet: theirs run on both.

**22.3-pre-d: Real entities on clients.** Added 2026-12-30 after 22.3-pre-a; it is built before 22.3-pre-c.
- **The gap:** wave 2's tests use bare worlds, which hid three problems with a real scene. `Transform` doesn't replicate. A client gives every networked entity a new local entity, so one that is in the scene it also loaded would exist twice. An entity spawned in play arrives with its replicated fields only, so it has no mesh, collider or template.
- **What it builds:**
  - `Transform` replicates (rotation quantized). `Transform` alone doesn't enrol an entity, so scenery costs nothing: an entity replicates if it has another replicated component, or the new `NetReplicated` marker.
  - Each networked entity says where it came from, sent once: the scene (its stable id), a prefab or template, or neither. The client links its own scene entity, instantiates the same prefab or template, or creates a bare entity as today.
  - A scene entity that is despawned on the server, or stops being relevant, is hidden and made inactive on the client rather than lost, so it can come back whole.
  - `Parent` links between networked entities replicate.
- **Tests:** `a_moving_entity_moves_on_the_client`, `scenery_is_not_replicated`, `a_scene_entity_is_linked_not_duplicated`, `a_prefab_spawned_in_play_arrives_whole`, `a_scene_entity_leaving_relevance_comes_back_whole`, `a_child_follows_its_replicated_parent`, all on the engine's real `Transform` with a scene both sides loaded.
- **As built (2026-12-30):** `NetReplicated`, `NetOrigin` (sent once) and `NetParent` in `concordia-net-engine`; `SpawnOrigins` and `fill_prefab` in `concordia-scene`, which script spawns and clients share; `TemplateLibrary` in `concordia-terra-sim`. `Transform` is kept out of the components a client-only system may not write, so cameras and cosmetics still move. The protocol version is 2. Extra tests: `a_bad_origin_falls_back_to_a_bare_entity`, `a_scene_entity_gone_before_the_join_is_inactive_after_it`, and others in `tests/entities.rs`. Limits are in the crate's `AGENTS.md`.

### Wave 3: Prediction and play
**Order:** 22.3a, then 22.3b and 22.3c in parallel, then 22.3e (the sample, **checkpoint 1**), then 22.3d. The sample comes before the editor play-test because it needs only `concordia run`, and it proves prediction on a real game first. ADR-0462 has the design.

**22.3a: Configurable prediction**
- **What it builds:**
  - A `[net.prediction]` section (off by default). The server opts an entity in with `NetPredicted`; processors opt in with `.predicted()`.
  - The world-versus-replica hash check skips predicted and interpolated fields.
  - Input buffers by tick.
  - Clients run predicted systems ahead of the server.
  - On a correction: rewind the predicted components to the server's state, re-simulate the buffered inputs, and smooth the visible difference.
  - Prediction off means pure server state plus interpolation.
- **Tests:**
  - `with_prediction_off_clients_show_only_server_state`
  - `a_predicted_component_reconciles_to_the_server_after_a_correction`
  - `only_configured_things_are_predicted`
  - `corrections_are_smoothed_not_snapped`
- **As built (2026-12-30):** the `predict` module of `concordia-net-engine`, Terra's prediction pass and `PredictedState` hook, `correct_character` in physics (new shim call) and `PresentedOffset` in the scene crate, which the renderer applies. ADR-0462 says how inputs are buffered, compared and corrected. Script processors can be `.predicted()` too. `CharacterState`'s `ground`, `on_floor` and `velocity` replicate, so characters are networked. The protocol version is 3. Replication also had a fault: a value that changed and changed back could leave a client on the one in between; it is now resent until acknowledged. For 22.3b: movement is a `.predicted()` system over `PhysicsCharacters::move_character`; only the seam is tested here. For 22.3c: `bridge::LocalValues` keeps snapshots and checkpoints off interpolated components.

**22.3b: Built-in predicted movement and actions**
- **What it builds:**
  - Prediction for the physics character controller.
  - A generic predicted action: it starts at once on the client (animation, cosmetics); the server confirms or rejects it; on rejection it rolls back cleanly.
  - Projectile prediction as an option.
- **Tests:**
  - `predicted_movement_matches_the_server_within_tolerance_at_150ms`
  - `a_rejected_action_rolls_back_its_effects`
- **As built (2026-12-30):** `CharacterMover` with the input `MoveInput` (system `physics.mover`); `StartAction`, `PredictedActions` and `ActionRejected` for actions; cosmetics of predicted systems play once; `replicated(tolerance = ..)`; `[net.prediction] snap_distance`; `Follow` for cameras. The protocol version is 4. ADR-0462 has the details. Riding a moving platform is corrected nearly every tick, though drawn smoothly. Projectile prediction moved to the backlog (R6; `plans/later-backlog.md`, section 18). The sample (22.3e) should use `CharacterMover`, `StartAction` and `Follow`.

**22.3c: Interpolation and lag compensation** (interpolation 100 ms, rewind cap 350 ms by default)
- **What it builds:**
  - Remote entities shown a configurable delay behind, interpolated between snapshots and extrapolated briefly on loss.
  - A server-side history buffer for rewinding hit checks to what the shooter saw, within a cap.
- **Tests:**
  - `remote_motion_is_smooth_under_jitter`
  - `a_hit_the_client_saw_is_honoured_within_the_cap`
  - `rewinds_past_the_cap_are_refused`
- **As built (2026-12-30):** `[net] interpolation_ms` and `rewind_cap_ms`; the `interp` and `rewind` modules of `concordia-net-engine`; Terra's `PlayerViews`, which carries what each player saw to physics; and `QueryFilter::seen_by` for Rust and scripts. ADR-0462 has the details. The protocol version is 5. The cap covers the round trip and the interpolation delay together, so the first default, 200 ms, refused a round trip over about 60 ms; it is 350 ms since checkpoint 1, which allows about 190 ms (less with jitter). Only `Transform` interpolates.

**22.3d: Multi-client play-testing in the editor**
- **What it builds:**
  - Play starts a local server plus 1–4 client windows, with lag, jitter and loss controls per client.
  - A net stats panel.
  - The same over MCP for agents.
- **Tests:**
  - an editor e2e test: start 2 clients, move one, and the other sees it
  - controls change the link
  - agents start a session over MCP
- **As built (2026-12-30):** the crate `concordia-playtest` with `net.playtest.start`, `.status`, `.link`, `.call` and `.stop`, for the editor and agents alike.
  - **The editor's engine is the server**, so its viewport, inspector and brain watching show the server's world. Each client is a `concordia run --connect` process with its own window. The engine talks to it over its stdin (`--serve-stdio`), and closing that ends it, even if the editor crashes.
  - **Unsaved edits are played**, from a copy of the scene. Every way play ends closes the clients.
  - In the editor: a choice beside Play (in the editor alone, or 1 to 4 client windows), and a Network panel with each client's lag, jitter, loss, state, bandwidth, corrections and delay. Both show only for projects with `[net]`.
  - **Agents can play a client, not change the project through it:** `.call` takes pure queries and a short list of play and inspection methods. "Not mutating" wasn't enough: `scene.save` and `sim.stop` are neither mutating nor pure. Only projects with `[net]` get the methods.
  - Two older editor timing bugs surfaced and are fixed: the scene's tab could come to the front over a tab opened at startup, and a graph constant could keep showing what was typed after a quick undo.
  - Also new: `net.simulate` on a client, the client's connection in `net.stats`, `--pin-file`, and an explicit `net.session.start` now wins over `[net] role`.
  - Not built: reopening a closed client during a play-test, seeing a client's screen from the editor or over MCP, and placing the windows side by side.

**22.3e: The co-op sample**
- **What it builds:** `examples/m22-coop`, an original small arena where up to 4 players fight server-owned enemies and pick up loot. It uses replicated properties, RPCs, predicted movement and a predicted attack. Nothing in it comes from the port.
  - **Simulated lag on a real connection** (found missing on 2026-12-30; checkpoint 1 needs it): `[net.simulate]` with `latency_ms`, `jitter_ms` and `loss`, off by default, wraps the client's QUIC transport in `concordia-net`'s `LinkSimulator`. 22.3d's controls change the same settings while playing.
  - **Its own `rewind_cap_ms`**, high enough for the lag it is played with (see 22.3c).
- **Tests:**
  - `four_clients_play_the_sample_under_simulated_lag`
  - `loot_and_damage_are_server_decided`
  - `simulated_lag_delays_a_real_connection`
- **As built (2026-12-30):** `examples/m22-coop` (`just coop 2 75 10 0.01`: a server and two windows at a 150 ms round trip). `[net.simulate]` is one way and applied both ways, and `NetHandle::simulate` changes it while playing (for 22.3d). `concordia run` gained `--server`, `--connect`, `--no-window`, `--latency-ms`, `--jitter-ms`, `--loss` and `--title`; `concordia-runtime` gained `run_windowless`, which 22.4a can build on. `NetConnection` shows a client's connection to the game. Leaving now frees the slot at once (the goodbye used to be lost when the connection closed), and what a client hung on an entity goes with it. With the sample's `rewind_cap_ms = 350`, hits were checked as seen up to a 190 ms round trip, and none from 200 ms on.

### Wave 4: Dedicated servers, the scale plan and the gate
**22.4a: `concordia-server`**
- **What it builds:**
  - A `render` feature on `concordia-runtime` (on by default, as today): without it no renderer, RHI, UI drawing or window crate is linked. **The gap:** the runtime links them all unconditionally today, and `concordia-package` links the renderer too.
  - A headless binary with no renderer or audio device. It reads a server config (port, tick rate, player cap, budgets) and writes logs to its own folder.
  - Built on `concordia-runtime`. `concordia run --server` and `--connect` do the same from a project during development.
  - Linux x86_64 and macOS.
- **Tests:**
  - `server_links_no_renderer_or_editor_crates`
  - `server_runs_headless_on_linux_ci`
- **As built (2026-12-30, ADR-0463):** `crates/concordia-server` plays packages with `concordia-player`'s `Launch`, built without its new `window` feature. `concordia-runtime`'s `render` feature leaves out the renderer, RHI, shaders, windows, gamepads and the audio device; the renderer's settings types moved to `concordia-render-types`. **Changes from the plan:** the tick rate isn't a server setting (clients predict at the game's `[sim] rate_hz`), and `concordia-ui` stays linked (it does no drawing itself). **Added:** `concordia-player --connect <addr> --server-cert <file>`, because a packaged game had no way to join a server. The lean binary comes only from `cargo build -p concordia-server`: a workspace build joins features.

**22.4b: Packaged server**
- **What it builds:**
  - `concordia package --server` uses M19's cook and pack to build a Linux x86_64 server tarball, with notices.
- **Tests:**
  - `a_packaged_server_runs_from_a_clean_folder`
- **As built (2026-12-31, ADR-0463 D8):** `concordia package --server`, and `server` in `package.build`. The archive holds the server, the game without shaders, a commented `server.toml` and the notices. A server binary with the renderer in it is refused. A game with native code gets its own server, built as its player is.

**22.4c: The 100-bot scale test plan** (written, not built; N8)
- **What it covers:** `docs/networking/scale-test-plan.md`:
  - bot clients driven by scripted input
  - the target hardware
  - bandwidth and CPU budgets per player
  - relevance settings
  - what to measure and the pass lines
  - the engine features it needs first
- **Written 2026-12-31.** Found while writing it: a snapshot is one datagram a tick (1149 bytes at most), and the server packs each connection one after another; both may matter at 100.

**22.4d: The gate and close**
- **What it covers:** the gate test, then the full regression (see the development path), Status, As built and disk cleanup.
- **As built so far (2026-12-31):** `tests/gates/m22_networking.rs` covers gate items 1 to 7; `just gate-tests M22` also runs the server and play-test tests and the editor's `playtest.spec.ts` (item 8). Item 1 runs the real server binary. Items 2 to 7 run in one process, where a checkpoint every tick lets each client compare its state at every tick it acknowledged. **Clarified:** a player who *leaves* gives up their place, so they rejoin as a new player without the token; the token is for a connection that was *cut*. **Fixed on the way:** the sample steered only predicted characters, so with prediction off nobody could move.
- **The full regression (Linux, 2026-12-31; also covers the merged M23 work, R9):** engine 8,339 of 8,339 on the final run, doc tests, editor app, 560 editor unit tests, 69 editor end-to-end tests. The first run had 5 engine failures and none needed an engine change: 3 lacked Lamplight's built script module, and 2 open a real window, fail on the build machine's own desktop and pass on a virtual display (cause not found; the final run used the virtual display). Two editor tests failed: text typed before the last change was answered was lost (fixed for every such box in `useDraft`), and one test clicked before the form had caught up.
- **The regression on GitHub's runners (2026-12-31, run 52919879872),** compared with the last full run from before M22 (52606719173, where about 100 GPU tests already failed on the virtual Mac). It found **a real bug:** once the server fell more than 64 ticks behind a client (a hitch, or a slow machine), it refused that player's input for good. It now takes the client's clock again after 8 server ticks of refusals (ADR-0462). Also fixed: `concordia-playtest` had no tracked `tests/`, and the Mac editor job did not build the samples' script modules. The M23 actor tests time out there (3 to 87 s here). A falling character's speed differed in its last digit on ARM: Jolt is built without fused multiply-add, but `jolt-sys`'s own C++ was not; now it is (#728).
- **On the author's Mac (M3 Pro, 2026-12-31, #728's commit):** the character tests 7 of 7, with the same recorded steps as Linux; `just gate-tests M22` 8 of 8 and its editor test; the editor end-to-end tests 69 passed, 6 skipped. Real-Mac checks run there, not on GitHub's Macs (author decision, 2026-12-31). The gate now builds the editor page its test serves, which a fresh checkout lacks.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate M22`, run on Linux and the author's Mac:
1. **The session.** A dedicated server (`concordia-server`) hosts `examples/m22-coop`. **Four headless clients** connect through the link simulator: 100 ms latency, 20 ms jitter, 2% loss.
2. **Agreement.** Over a scripted session, every client's replicated state matches the server's at each acknowledged tick, and the world-hash checkpoints agree.
3. **Join and reconnect.** A fifth connection is refused by the player cap. One client leaves and **rejoins mid-game** as a new player. A dropped client **reconnects** within the grace period and gets its character back.
4. **Security.** A forged RPC (another player's entity) and an expired token are refused, and nothing changes.
5. **Prediction.** It's honoured as configured: with movement prediction on, local movement responds the same tick and converges after corrections; with it off, clients show only server state.
6. **Replay.** A server replay of the session reproduces its world hashes.
7. **Budget.** Bandwidth per client stays inside the configured budget.
8. **The editor.** The multi-client play-test e2e passes.
9. **By hand.** The author plays the co-op sample in the editor with 4 client windows and 150 ms simulated lag, and judges how it feels.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Prediction mismatches cause visible rubber-banding | Corrections are smoothed; mismatches are logged with the component; prediction is opt-in per thing |
| Physics on clients disagrees with the server | Clients interpolate physics, except the predicted character controller, which reconciles |
| Wave 2 collides with M21's script and module changes | Rebase on M21's merges; the wave 2 steps that touch scripts start last |
| RPCs bypass the command pipe | Server RPC handlers only issue commands; a test proves the changes carry `player:<n>` |
| Bandwidth explodes at scale | Budgets and relevance from wave 1; the 100-bot plan sets the pass lines |
| QUIC or `rustls` add heavy dependencies | `cargo deny` and both Cargo locks checked when they're added, in one early PR |
| Re-simulating is too slow | Only opted-in systems and entities re-run; the number of re-simulated ticks is capped; `net.stats` reports the cost |

## Open questions
None blocking: N1–N12 were settled with the author on 2026-12-12. Each wave's refinement may raise details (tick rates, default budgets, the interpolation delay) and settles them with recommendations.

## ADRs to write (block 0460–0479)
- **0460:** networking architecture: the server is in charge; QUIC; roles and authority; RPCs as validated commands under `player:<n>`; configurable prediction; sessions and security (Proposed with this plan).
- **0461:** the wire format and replication (written at wave 1).
- **0462:** prediction, interpolation and lag compensation (Proposed, 2026-12-30).

## Effort estimate
| Wave | Estimate (agent time) |
|---|---|
| Wave 1: foundations | 3 weeks |
| Wave 2: into the engine | 3–4 weeks |
| Wave 3: prediction and play | 3–4 weeks |
| Wave 4: servers, plan and gate (with the full regression) | 1.5–2 weeks |

The total is ~12 weeks (range 9–16). The lettered steps within each wave run in parallel, so wall time is shorter.

## As built
### Wave 1 (2026-12-12)
Built in parallel by five agents, then tested suite by suite (143 new tests; two real bugs found and fixed on the first run: rotation components now use an even step count so zero components and the identity survive quantization exactly, and a dropped memory endpoint now tells peers it had not polled yet).
- **22.1a** `concordia-net::quic`: one long-lived one-way stream per reliable channel per direction (channel byte, then 4-byte length-prefixed messages), datagrams for unreliable channels (1149-byte cap at QUIC's minimum MTU), TLS 1.3 only, a client accepts only the pinned server certificate (`CertificatePin`, BLAKE3 fingerprint). Each transport owns a 2-thread tokio runtime; `send`/`poll`/`disconnect` never block. `memory`: `MemoryTransport::pair` and `MemoryHub`. `ChannelTable` lives at the crate root.
- **22.1b** `concordia-net-wire`: values travel as `concordia-reflect` canonical wire bytes; `Quantize` packs 1–4 floats (`Range`, `Unit`) or a quaternion (smallest three); the rule's fit to a type is checked once (`ValueShape::of`, `check_rule`). Deltas name their baseline tick and refuse any other baseline. `BuildIdentity::new` hashes sorted fingerprints; `handshake::check` names every differing part. ADR-0461.
- **22.1c** `concordia-net::link`: a clock-driven (no wall clock), seeded link simulator; loss, duplication and reordering touch only unreliable channels.
- **22.1d** `concordia-replication`: `Replicator` (per-connection spawn/live/leaving states with generations, per-property acked baselines of quantized values, at most 256 unacked packets per connection) and `ClientReplica` (applies packets in any order). Packets never exceed the budget; priority is owned bonus plus closeness plus starvation. Values travel as quantized canonical bytes, length-prefixed; true bit-packing of quantized values needs a rule table shared by server and client, which arrives with wave 2's schema.
- **22.1e** `concordia-net::session`: tokens are slot, generation and expiry under a BLAKE3 keyed MAC (compared in constant time); join mid-game snapshots are chunked over the control channel; reconnect within a grace period rotates the token; tokens refresh at half their lifetime; `kick`; time is the caller's `Tick`.

**Known limits carried to wave 2:** quantized values aren't bit-packed yet (rule table); properties that disappear or become hidden aren't removed on the client; the client's despawn tombstones grow for a session; an archetype name of about 40+ bytes can't fit the minimum 64-byte budget; a reliable message sent just before a QUIC disconnect may be lost (add flush-then-close if sessions need it); no backpressure on transport queues.

### Wave 2 (2026-12-13)
Scaffold first (the shared marks and the `concordia-net-engine` skeleton), then five agents in parallel, then about 180 new tests run suite by suite. Three real bugs were found and fixed on the first run: `net.session.start`/`stop` lacked the `actor` param every mutating method takes; a client applied the whole replica on every packet, which hid a local write from the hash check (it now writes only what the packet touched and checks before applying); and the client checked checkpoints after applying the same poll's packets.
- **Marks** (`concordia-reflect::net`): `#[reflect(replicated)]` / `replicated(owner_only, rotation(bits = 16))` on fields, `#[reflect(rpc(server | client | multicast[, unreliable]))]` on signal types (implies `signal`). They reach script types through `TypeDesc`/`FieldDesc` (which now also carry `presentation`), so script components and RPCs need no WIT change. A presentation type with a replicated field or an rpc mark is a compile error; script types are checked at runtime. `ActorKind::Player` (`player:<n>`), refused when an API or MCP client claims it.
- **22.2a** Terra keeps one change tick per archetype column (`World::component_change_tick`, `component_changed_since`; conservative, never hashed); dynamic presentation types are noted like Rust ones. `bridge::PropertyTable` gives every replicated field a stable `PropertyId` (component name, then field order) and its quantize rule, the table server and client share; `TerraSource` implements `ReplicationSource`; `assign_net_ids` (monotonic, in `EntityId` order); `apply_to_world`; `check_presentation`.
- **22.2b** `rpc`: `RpcRegistry` (Rust and script RPC types, validation hooks), a versioned wire format, Terra signal export (`withhold_signals`, `export_signal_copies`; off by default). Server dispatch refuses an unknown type, a wrong channel, an unmapped target, a target the caller doesn't own, bad args or a failed hook, logging every outcome in a bounded `RpcLog`; an accepted call runs as a `PlayLog` play command under `player:<n>`, and handlers find their caller with `rpc::caller`.
- **22.2c** Terra role tags (`NetSide`, `.server_only()` / `.client_only()`, `Schedule::set_net_role`; no role set plans exactly as before) and `ScheduleError::ClientWritesReplicated` when a client-only processor writes a replicated component. `NetServer` and `NetClient` drivers work on a `World` (tests run a server and clients in one process over memory). `NetModule` (`[net]`): standalone adds two idle systems and changes no hash; server or client opens QUIC. `physics.step` is server-only; `PlayCue`, `VfxBurst`, `StopCue` and `VfxReset` are multicast RPCs; animation player and graph state replicate. `concordia new` writes a standalone `[net]`, so the net tools and skill are on offer in every new project.
- **22.2d** `GridRelevance` (XZ grid in `concordia-replication`, owners always see theirs; the crowd grid is crowd-specific, so it wasn't reused), `NetViewer`, dormancy, budgets from `[net]`; wave 1's limits fixed (bit-packing with the shared rule table, clear records for properties no longer sent, bounded tombstones, a 255-byte archetype cap with lone oversized spawns); `Replicator::explain`; `NetStats`; the tools `net.session.start`, `net.session.stop`, `net.inspect`, `net.stats`; the `concordia-networking` skill for the gameplay programmer and QA playtester.
- **22.2e** `record`: joins, leaves and RPCs are recorded per tick as one `net` external input, and a replay feeds them back with no transport (`NetPlayerJoined` / `NetPlayerLeft` signals let gameplay react). `checks`: per-connection checkpoints of the acked baseline (FNV-1a digests); the client compares replica and world and reports the first differing component; the server keeps `NetMismatches`.

**Known limits carried on** (22.3-pre fixes most of them)**:** a client's world-versus-replica check covers values until the server next changes them; positions are local `Transform` translations (children are wrong until a world-position hook); a session started by `net.session.start` on a standalone project has no role tags; level travel restarts a session; RPCs raised before a client joins are dropped; client RPC order holds within one RPC type, not across types.

### Closed (2026-12-31)
- **Checkpoint 2 passed** (gate item 9): the author played the co-op sample from the editor with 4 client windows at a 150 ms round trip. "It felt good - it all worked exceptionally well."
- **The gate** passed on Linux and on the author's Mac, and the full regression on Linux (22.4d has the numbers). The fixes merged after that regression (#726 to #728) were checked with their own and the related tests, not with another full run.
- **Learned:** a new worktree needs `target/toolchain` linked to the main checkout's; without it the client windows quit when they can't compile shaders.
- **Left for later:** the 100-player scale run (its plan is 22.4c's), and co-op in the port.

## References (clean room)
- Public talks and papers on server-authoritative netcode, client-side prediction and lag compensation (for example Valve's public developer wiki on latency compensation, Glenn Fiedler's public articles on networked physics and snapshot interpolation, and GDC talks on networked action games).
- Epic's public Unreal documentation on replication, RPCs, network relevancy and the Replication Graph (concepts only; no engine source).
- The QUIC RFCs (9000, 9001, 9221) and the `quinn` and `rustls` documentation.
