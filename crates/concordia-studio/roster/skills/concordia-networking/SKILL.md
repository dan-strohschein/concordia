---
name: concordia-networking
description: "Networks gameplay: marks replicated fields and RPCs on components and signals, starts a server or client session with net_session_start and net_session_stop, reads what each client sees with net_inspect and where the bandwidth goes with net_stats, and debugs an entity missing on a client."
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

Ownership: an entity with `NetOwner {"player": 2}` belongs to player 2. Only its owner's server RPCs may act on it, and its owner always receives it. The owner views the world from its `NetViewer` entity, or else from its lowest-id owned entity with a `Transform`.

## Mark RPCs
An RPC is a signal type with a mark:
- `#[reflect(rpc(server))]`: a client asks, the server runs it as that player's commands, after validation. A call on an entity the player doesn't own is refused and logged; nothing changes.
- `#[reflect(rpc(client))]`: the server tells the owning client.
- `#[reflect(rpc(multicast))]`: the server tells every client the entity is relevant to (cosmetic effects: hits, sounds).
- Add `unreliable` for things that may drop (footsteps, sparks): `rpc(multicast, unreliable)`. Reliable RPCs arrive in order.

Gameplay code sends the signal as usual; the network layer carries it.

## Start a session
1. Start the server first (it writes the certificate clients pin): `mcp__concordia__net_session_start {"role": "server", "bind": "127.0.0.1:7777"}`.
2. In each client engine: `mcp__concordia__net_session_start {"role": "client", "connect": "127.0.0.1:7777"}`.
3. Run the simulation (`sim_step`); the session ticks with it.
4. Stop with `mcp__concordia__net_session_stop {}` (a client leaves; a server drops everyone).

Without `role`, the `[net]` section of `concordia.toml` decides; `role = "standalone"` (the default) means no network at all, exactly as single-player.

## See what a client sees
On the server: `mcp__concordia__net_inspect {"player": 1, "entity": "0190a2b4-0000-7000-8000-00000000000a"}`. `seen` is one of:
- `sent`: the client has it and gets its changes.
- `not_relevant`: too far from the player's view point; `distance` and `radius` say how far. Move closer, raise `[net] relevance_radius`, or make the player its owner.
- `dormant`: the client has it, but it hasn't changed for `[net] dormant_after_ticks` ticks, so it costs nothing until it changes.
- `starved`: its changes wait behind higher-priority entities in the per-tick budget. Its `priority` rises every tick, so it goes out soon; if it stays starved, raise `[net] budget_bytes_per_tick` or cut what fills it.
- `over_budget`: its next record is bigger than the whole budget and can never be sent. Raise the budget, or replicate fewer or quantized fields.
- `not_replicated`: it has no replicated field. Mark the fields clients need.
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
6. Still missing with `sent`: the client received it. The problem is on the client side (its presentation or a script); check `log_tail` there.
