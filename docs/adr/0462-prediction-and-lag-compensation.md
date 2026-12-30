# ADR-0462: Prediction, interpolation and lag compensation
- Status: Proposed (M22 wave 3; defaults approved by the author 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0460 (networking architecture), ADR-0461 (wire format and replication), ADR-0063 (determinism, presentation-only state)

## Context
A client that shows only what the server sent feels late by a full round trip. ADR-0460 says prediction is configured by the game. This ADR says how, and how remote entities and hit checks deal with the same delay.

Three facts about the engine shape it:
- Processors declare what they read and write, so the schedule knows what a predicted system touches.
- Clients skip `physics.step`, so a client needs its own way to move one character against the world.
- Presentation-only state never enters world hashes, so smoothing belongs there.

## Decision (proposed)
1. **Off by default, opted into twice.** The server marks an entity `NetPredicted`, and a processor is registered with `.predicted()`. Only entities the local player owns are predicted. A predicted processor runs normally on the server and standalone. On a client it runs only in the prediction pass.
2. **The prediction pass sees only predicted entities.** Its queries also require a client-local marker, so a predicted system can't change a remote entity.
3. **Inputs are RPCs with a tick.** A server RPC marked `predicted` is stamped with the client's tick, sent, applied locally at once, and kept until the server has processed it. The server tells each client the last input tick it processed, with the snapshot.
4. **Correction.** The client keeps its predicted components for each unprocessed tick. If the server's state for a tick equals the client's (after quantization), nothing happens. If it differs, the client restores the server's state, re-runs the predicted systems for each buffered input, and logs the component that differed. The number of re-run ticks is capped; past the cap the client takes the server's state.
5. **Smoothing is presentation.** The difference a correction causes fades out over `smoothing_ms` in presentation-only state. The simulation holds the corrected value at once.
6. **Characters.** Physics exposes one character's move and its saved state. The server's step uses the same function, so both sides compute the same move.
   - The saved state isn't in any component, and the server's Jolt state isn't replicated. A correction therefore restores the client's own saved state for that tick, then sets position, velocity and ground from the server's replicated `Transform` and `CharacterState`.
   - Bodies a predicted character pushes gain velocity but don't move on the client, so they are put back between re-run ticks. Predictions while pushing are corrected more often.
7. **Predicted actions.** An action starts at once on the client under a key. The server confirms or rejects the key. On rejection the client undoes its predicted state and stops the cosmetics it started. Entities an action spawns are matched to the server's by key. Projectiles are an option built on this.
8. **Remote entities are interpolated** between two snapshots, `interpolation_ms` behind (default 100). When snapshots are late they are extrapolated for a short, capped time, then held.
9. **Lag compensation.** The server keeps recent poses of entities marked for it. A hit check may ask for the poses a player saw, from their acknowledged tick and interpolation delay. A request older than `rewind_cap_ms` (default 200) is refused and logged. The rewind affects the query only; the world never moves back.
10. **Replays.** Input ticks are part of the recorded RPC, so a server replay still reproduces the session.

## Consequences
- A game with prediction off pays nothing and shows exactly the server's state.
- Predicted systems must be deterministic given their declared inputs. One that reads unpredicted state is corrected more often, and the log names the component.
- The world-versus-replica check (ADR-0461's checkpoints) skips predicted and interpolated fields.
- The protocol version rises, since snapshots carry the last processed input tick.

## References (concepts only)
Valve's public developer wiki on latency compensation and prediction; Glenn Fiedler's public articles on networked physics and snapshot interpolation; Epic's public documentation on character movement networking. No engine source read.
