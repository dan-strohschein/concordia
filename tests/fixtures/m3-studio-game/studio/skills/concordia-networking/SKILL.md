---
name: concordia-networking
description: "Networks gameplay: marks replicated fields and RPCs on components and signals, plays it with several clients on this machine with net_playtest_start, starts a server or client session with net_session_start and net_session_stop, reads what each client sees with net_inspect and where the bandwidth goes with net_stats, and debugs an entity missing on a client."
when_to_use: "Use when a task involves multiplayer or co-op: a field clients must see, an action a client asks the server to do, an effect every client plays, a session to test, or an entity that shows on the server but not on a client."
user-invocable: false
---
# Networking

The **server is in charge**. It runs the simulation and decides every outcome; each client holds only what the server replicated to it, plus its own presentation (particles, sounds, UI). Players are numbered (`player:1`, `player:2`, …); a player's RPCs act as that player.

## Mark what replicates
Only marked fields cross the network. On a Rust component field:
- `#[reflect(replicated)]`: every client the entity is relevant to.
- `#[reflect(replicated(owner_only))]`: only the owning player (ammo, cooldowns, inventory).
- `#[reflect(replicated(skip_owner))]`: everyone but the owner (the owner predicts it).
- `#[reflect(replicated(initial_only))]`: sent once, when the entity first reaches a client (a colour, a seed).
- Squeeze numbers to save bandwidth: `replicated(range(min = 0.0, max = 100.0, bits = 10))`, `replicated(unit(bits = 12))` for directions, `replicated(rotation(bits = 16))` for quaternions. Combine with a condition: `replicated(owner_only, range(min = 0.0, max = 1.0, bits = 8))`.

Script components take the same marks in their description. A **presentation-only** component can never be replicated: play refuses to start and names it.

An entity crosses the network if one of its components has a replicated field. To share only where it stands (its `Transform` and parent), add `NetReplicated {}`. Scenery with just a `Transform` costs nothing.

**Where an entity comes from decides how whole it arrives.** One in the scene both sides load, or spawned in play from a prefab or a template, arrives with its mesh, collider and everything else. One spawned component by component arrives with its replicated fields only, so spawn networked things from prefabs or templates.

Ownership: an entity with `NetOwner {"player": 2}` belongs to player 2. Only its owner's server RPCs may act on it, and its owner always receives it. The owner views the world from its `NetViewer` entity, or else from its lowest-id owned entity with a `Transform`.

## Mark RPCs
An RPC is a signal type with a mark:
- `#[reflect(rpc(server))]`: a client asks, the server runs it as that player's commands, after validation. A call on an entity the player doesn't own is refused and logged; nothing changes.
- `#[reflect(rpc(client))]`: the server tells the owning client.
- `#[reflect(rpc(multicast))]`: the server tells every client the entity is relevant to (cosmetic effects: hits, sounds).
- Add `unreliable` for things that may drop (footsteps, sparks): `rpc(multicast, unreliable)`. Reliable RPCs arrive in order.

Gameplay code sends the signal as usual; the network layer carries it. Server RPCs of different types arrive in the order they were raised (reliable and unreliable ones each keep their own order). Those a client raises before it has joined wait (up to 256) and go out on joining; one on an entity the server never sent that client is dropped with a warning.

## Choose a side for each script processor
Script processors run on the server and on every client. State a side where that is wrong:
- `processor("rules.score", Phase::PostPhysics).server_only()`: decides an outcome (damage, score, spawns, AI). Clients get the result by replication.
- `.client_only()`: local presentation or input. It may not write a component with replicated fields; play refuses and names it.

- `.predicted()`: see below.

Standalone play runs all of them. Changing a side needs a new play session, not just a reload.

## Predict what the player controls
Off by default. Turned on, a player's own actions show at once instead of after a round trip, and the server still decides:
1. On clients, `[net.prediction]` `enabled = true` in `concordia.toml` (also `max_rerun_ticks`, `smoothing_ms`, `snap_distance`; `input_buffer_ticks` on the server).
2. On the server, add `NetPredicted {}` to the player's entity (beside its `NetOwner`).
3. Mark the input `#[reflect(rpc(server, predicted))]` and send it every tick it matters, before the physics phase.
4. Mark the system that acts on it `.predicted()`. It runs on the server as usual, and on the owning client over predicted entities only. After a wrong guess it runs again for past ticks, so it must depend only on its declared components, its inputs and the tick's `dt`: no clock, random numbers or other entities.

Predicted systems can't spawn or despawn on a client. `net_stats` on a client counts corrections and names the component that differed last; a steady count means a predicted system reads something only the server knows (or the player rides a moving platform). Give a float field some slack with `replicated(tolerance = 0.01)`.

### Walking and jumping, built in
Give the player's character a `CharacterMover {"max_speed": 5.0, "jump_speed": 4.5}` beside its `CharacterController`, `NetOwner` and `NetPredicted`. Every tick, before the physics phase, raise `MoveInput {direction, jump}` on it: the direction is a wish (up to length 1), so the server decides the speed. Don't write `CharacterMotion` or `Transform` for it as well. To turn it to face its way, write a `.predicted()` system that reads `MoveInput` and sets the rotation. Games that move characters with their own scripts stay as they are.

A camera should follow with `Follow {target, offset}`: corrections then never jerk the view. Corrections longer than `snap_distance` (3 m, `[net.prediction]`) are teleports and show at once.

### Actions: attack, dash, use
1. Add `PredictedActions {}` to the player's entity. To act, raise `StartAction {action, key, aim}` with `key` = its `next_key()`.
2. Write one `.predicted()` system that reads `StartAction`, checks that the action is allowed (cooldown, stamina), and only if `actions.start(key)` returns true applies the effects and raises `PlayCue`, `VfxBurst` or your own multicast RPC.
3. The player sees it at once. If the server doesn't start that key, everything the system wrote is undone, its cues stop, and the client gets the signal `ActionRejected {action, key}`: stop anything else you began there.

Multicast RPCs raised in a predicted system play once, on re-runs and when the server's copy arrives too; raise them with the same arguments on both sides. Leave damage to others to a `.server_only()` system. Projectiles are the server's to spawn; play the shot's sound and flash in the action.

## Show remote things smoothly, and judge shots fairly
A client shows what it doesn't predict `[net] interpolation_ms` (100) behind the server, so uneven arrival doesn't show. Its `Transform` is that shown value. 0 shows every value at once. Set the same number on the server and every client.

So a player aims at where things were. On the server, check a shot as its player saw the world: set `seen_by` in the query's filter, `QueryFilter { seen_by: Some(player), ..Default::default() }` (Rust `PhysicsQueries`, and scripts' traces, sweeps and overlaps). Moving bodies and characters are found where that player saw them, except the player's own. Nothing in the world moves.
- Do it in the `server_only` or `predicted` system that handles the player's RPC. Standalone and on a client the same code queries the present.
- It fails when the player saw the world longer ago than `[net] rewind_cap_ms` (350). That time is the round trip plus `interpolation_ms` plus a few ticks: raise the cap for slow links. On an error, query again without `seen_by`, or count a miss.
- `mcp__concordia__net_stats {}`: on a client `interpolation` (many `extrapolated_ticks` or `held_ticks`: raise `interpolation_ms`); on the server `rewinds` (`used`, `refused`, `clamped`).

## Play with several clients on this machine
Use this to test a networked feature. This engine becomes the server; each client is a program of its own.
1. `mcp__concordia__net_playtest_start {"clients": 2, "latency_ms": 75, "jitter_ms": 10, "loss": 0.01, "windows": false}`: lag is one way, so the round trip gets twice it. The open scene plays as it is, saved or not.
2. Ask `mcp__concordia__net_playtest_status {}` until every client's `state` is `joined`. `failed` and `refused` say why in `error`.
3. Play one: `mcp__concordia__net_playtest_call {"client": 1, "method": "input.inject", "params": {"events": [{"event": {"Key": {"key": "D", "pressed": true}}}]}}`.
4. See what another player sees: `mcp__concordia__net_playtest_call {"client": 2, "method": "query.run", "params": {"with": ["NetOwner"], "world": "play"}}`. Compare with `query_run` here, the server.
5. Change a connection while it plays: `mcp__concordia__net_playtest_link {"client": 2, "latency_ms": 150}`.
6. Status counts each client's `prediction.corrections` and how far behind it shows others. `net_stats` here has the bandwidth and the rewinds.
7. `mcp__concordia__net_playtest_stop {}` ends the clients and play. `sim_stop` does the same.

It runs in real time, so poll for a result instead of counting ticks.

## Start a session by hand
1. Start the server first (it writes the certificate clients pin): `mcp__concordia__net_session_start {"role": "server", "bind": "127.0.0.1:7777"}`.
2. In each client engine: `mcp__concordia__net_session_start {"role": "client", "connect": "127.0.0.1:7777"}`.
3. Run the simulation (`sim_step`); the session ticks with it. A client's play stops running server-only systems and processors.
4. Stop with `mcp__concordia__net_session_stop {}` (a client leaves; a server drops everyone); play goes on as standalone.

Without `role`, the `[net]` section of `concordia.toml` decides; `role = "standalone"` (the default) means no network at all, exactly as single-player.

## See what a client sees
On the server: `mcp__concordia__net_inspect {"player": 1, "entity": "0190a2b4-0000-7000-8000-00000000000a"}`. `seen` is one of:
- `sent`: the client has it and gets its changes.
- `not_relevant`: too far from the player's view point; `distance` and `radius` say how far. Move closer, raise `[net] relevance_radius`, or make the player its owner.
- `dormant`: the client has it, but it hasn't changed for `[net] dormant_after_ticks` ticks, so it costs nothing until it changes.
- `starved`: its changes wait behind higher-priority entities in the per-tick budget. Its `priority` rises every tick, so it goes out soon; if it stays starved, raise `[net] budget_bytes_per_tick` or cut what fills it.
- `over_budget`: its next record is bigger than the whole budget and can never be sent. Raise the budget, or replicate fewer or quantized fields.
- `not_replicated`: it has no replicated field. Mark the fields clients need, or add `NetReplicated`.
- `unknown`: created or despawned since the last tick; step and ask again.

`reason` says the same in plain words, with what to change.

## Find where the bandwidth goes
`mcp__concordia__net_stats {}` lists each player's bytes and packets on the last tick and for the whole session, the costliest entities and properties (`Component.field`), and RPC traffic per RPC type. `{"player": 2, "top": 5}` narrows it. A property near the top of the list is the first to quantize, make `owner_only`, or replicate less often.

## Debug an entity missing on a client
1. Confirm it exists on the server: `query_run` in the play world.
2. `net_inspect` it for that player and follow `reason`.
3. `not_replicated`: add `#[reflect(replicated)]` to the field the client needs, rebuild, play again.
4. `not_relevant`: check the player's view point (its `NetViewer`, or the owned entity with a `Transform`) and the distance.
5. `starved` or `over_budget`: `net_stats` for that player shows what fills the budget.
6. It arrived without its mesh or collider: it was spawned component by component. Spawn it from a prefab or template.
7. Still missing with `sent`: the client received it. The problem is on the client side (its presentation or a script); check `log_tail` there.
