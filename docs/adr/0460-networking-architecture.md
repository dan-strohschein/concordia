# ADR-0460: Networking architecture: dedicated servers in charge, replication, RPCs and configurable prediction
- Status: Accepted (M22 gate, 2026-12-31; proposed M22, author decision 2026-12-12)
- Date: 2026-12-12
- Amends: `plans/later-backlog.md` §2 "Multiplayer and replication" (moved into M22); `docs/design.md` "Later: multiplayer/replication"
- Builds on: ADR-0063 (the determinism contract, presentation-only state), ADR-0072 and ADR-0086 (replay, build identity, external inputs), ADR-0400 (the player runtime)

## Context
Concordia plays a game on one machine. The reference port is single-player today, but it is meant to gain co-op play, and the engine should support multiplayer for any genre.

The engine already has most of the foundations:
- a deterministic fixed-step simulation with world hashes
- presentation state kept out of the simulation
- replays with an external-input log
- reflected components
- every world change made through attributed commands

## Decision (proposed)
1. **The server is in charge.** A dedicated server runs the simulation and decides every outcome. Clients send intentions and receive state. Player-hosted servers, lockstep and peer-to-peer are out of scope for now.
2. **Transport.** QUIC through `quinn` with `rustls`: always encrypted, with reliable ordered streams and unreliable datagrams as channels. A `Transport` trait lets tests use memory and a seeded link simulator.
3. **Replication.**
   - Entities get network ids.
   - Reflected components and fields marked `replicated` (with conditions: owner only, skip owner, initial only) are sent as deltas against each connection's acknowledged baseline.
   - Each connection has relevance, priority and a byte budget per tick, so 4 players and 100+ use the same design.
   - Presentation-only components are never replicated; each machine derives them.
4. **RPCs.** `Server`, `Client` and `Multicast` functions, reliable or unreliable, are declared in Rust and in scripts. Each server RPC is validated and runs its world changes as commands under a new `ActorKind::Player` (`player:<n>`), so attribution, replays and undo stay unchanged.
5. **Roles and authority.** Each engine runs as server, client or standalone. Systems are tagged server, client or both. Entities have owners, and a client may act only on what it owns. Standalone stays exactly as before, with the same world hashes.
6. **Prediction is configured by the game.** The engine provides input buffers by tick, prediction for components and systems marked `predicted`, correction by rewinding the predicted components and re-simulating, and smoothing. It ships predicted movement for the character controller and a generic predicted action. Remote entities are interpolated; hits use server-side lag compensation within a cap.
7. **Sessions and security.**
   - Server-issued session tokens, join mid-game with a full snapshot, reconnect within a grace period, and a player cap.
   - A build-identity handshake.
   - Every RPC validated; clients never trusted.
   - Accounts, matchmaking and anti-cheat are later plugins.
8. **Servers.** A headless `concordia-server` built on the player runtime (ADR-0400), shipped for Linux x86_64 and run on macOS for development. A packaged server comes from M19's cook.
9. **Replays across the network.** The server records client RPCs and joins as external inputs, so a server replay reproduces a session. World-hash checkpoints are exchanged so a mismatch is reported with its first differing component.

## Consequences
- Every mutation still goes through `concordia-command`; networking adds a new kind of actor, not a second path.
- Game code networks the way Unreal developers expect (replicated properties and RPCs), in Rust and in scripts.
- Prediction costs only what a game opts into.
- Multiplayer sessions can be tested headless in CI with simulated lag and loss, and replayed.
- New dependencies (`quinn`, `rustls`) are checked by `cargo deny` in both Cargo locks.
