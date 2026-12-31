# ADR-0462: Prediction, interpolation and lag compensation
- Status: Accepted (M22 gate, 2026-12-31; proposed M22 wave 3; defaults approved by the author 2026-12-30)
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
9. **Lag compensation.** The server keeps recent poses of everything that moves (first planned: of entities marked for it; no mark turned out to be needed, see below). A hit check may ask for the poses a player saw, from their acknowledged tick and interpolation delay. A request older than `rewind_cap_ms` (default 350; 200 until the author's play-test on 2026-12-30) is refused and logged. The rewind affects the query only; the world never moves back.
10. **Replays.** Input ticks are part of the recorded RPC, so a server replay still reproduces the session.

## Decisions 1–6 and 10 as built (22.3a)
- **Opt-ins.** `[net.prediction] enabled` is the client's switch. `NetPredicted { on }` goes to the owner only, so the server can also turn an entity's prediction off in play. An entity is predicted while its replica says `on` and its `NetOwner` is the local player.
- **The pass** runs on a client between `PrePhysics` and `Physics`, so an input raised in `PrePhysics` acts in the same tick; one raised later acts in the next. Predicted systems keep their phase order within it. They get signals of their own: the tick's inputs, and what predicted systems raised the tick before. Their commands may only edit predicted entities; spawns and despawns are dropped. A predicted system can't be in `Presentation`.
- **Inputs on the wire.** Each tick the client sends every tick the server hasn't processed, with its inputs, on an unreliable channel (at most 256 ticks, and what fits one message; the oldest go first). Repeating them replaces retransmission. An RPC marked `predicted` on an entity that isn't predicted goes as an ordinary server RPC.
- **The server's input buffer.** One client tick is taken per server tick, in order.
  - *Late:* the server goes on without input and doesn't guess one. The tick acts when it arrives.
  - *Bursts and early ticks:* they wait. While more than `input_buffer_ticks` (3) wait, two are taken in one server tick, but only as often as the server went without input before (at most 32 ticks' credit), and one more every 16 ticks for clock drift. So a client can't act faster than time passes. At most 32 ticks wait; older ones are dropped.
  - *Forged:* a tick may lead the server ticks passed since the last message by at most 64. Further ahead is refused, logged and counted. When every new message has been too far ahead for 8 server ticks, the next one is taken and the lead starts afresh: the server fell behind the client (a hitch, or a slow machine), and refusing on would lock the player out for good. This gives a cheat nothing, since one client tick a server tick is still all that acts. Ticks already received are ignored.
- **Replays** record each input when the simulation takes it, with its client tick, not when it arrives. A replay needs no buffer.
- **What a snapshot says.** The processed tick is the newest one whose inputs the state includes. A packet can leave changes out (the byte budget), so the header also has a digest of the player's predicted entities. The client compares only when its copy matches the digest.
- **Comparing.** Predicted components are the ones predicted systems declare writing. Values are compared as they come off the wire, and one rounding step of a quantized field is allowed, because the client itself started from a rounded value. An exact field must be equal.
- **Past the cap** (`max_rerun_ticks`, 30), the client shows the server's state and stops predicting until the server is within the cap again. Its inputs still go out.
- **State outside components** is saved, restored, corrected and settled through Terra's `PredictedState`. The physics module registers its characters there, so the network module doesn't know physics. `CharacterState`'s `ground`, `on_floor` and `velocity` replicate, so every character is now networked.
- **Smoothing** is `PresentedOffset`, a presentation-only component the renderer adds to an entity's `Transform` (children follow). It fades linearly over `smoothing_ms` (100). Picking, UI and audio use the simulated place.

## Decisions 5–7 as built (22.3b)
- **Predicted movement** is `CharacterMover { max_speed, jump_speed }` on a character, steered by the input `MoveInput { direction, jump }` (raise it every tick).
  - *One mover.* The system `physics.mover` only sets `CharacterMotion` and `CharacterLaunch`. On the server and standalone the physics step then moves the character, as ever. On a client, which never steps, `physics.mover` makes the move in the prediction pass. A character without `CharacterMover` isn't predicted by the engine, and one that never gets a `MoveInput` keeps the `CharacterMotion` a game writes.
  - *The speed bound.* An input says what the player wants, not how far to go. Its direction is cut to length 1 and to the horizontal, times the server's `max_speed`; one that isn't finite is ignored. However many inputs arrive in a tick, on whichever channel, the character moves once. A jump needs ground.
  - *Lost inputs.* The last input holds for 0.25 s, then the character stands still.
- **What a system writes can depend on the entity** (`FnSystem::only_with::<C>()`), so `physics.mover` doesn't take `Transform` from the server on predicted entities without a `CharacterMover`.
- **Tolerance.** `replicated(tolerance = ..)` says how far a prediction may be off before it is corrected: 0.01 m for `Transform.translation`, 0.05 m/s for `CharacterState.velocity`. It changes nothing on the wire and nothing but this comparison. A correction takes all of the entity's values exactly, so errors don't add up.
- **Teleports.** A correction that moves something more than `snap_distance` (3 m) is shown at once.
- **Cameras.** A camera's `Transform` is simulated state that scripts write, so it stays simulated: `Follow { target, offset }` puts it at the target's simulated place at the end of each tick, and drawing adds the target's fading offset. Hashes don't see the offset. A script that moves its own camera still works, but shows a correction as a jump.
- **Predicted actions.** The owner raises `StartAction { action, key, aim }` with `PredictedActions::next_key()`. The game's predicted system decides and calls `PredictedActions::start(key)`, which is true once a key. `PredictedActions` (the newest key and which of the 32 before it started) goes to the owner, so no extra message confirms or rejects.
  - An action the client started is settled when the server has processed its tick. If the server's list lacks the key, it is rejected: the entity goes back to its state before the action, unreplicated predicted fields included, the server's values go on top, and later ticks run again.
  - The client then gets the signal `ActionRejected`, and a `StopCue` for each cue the action played.
- **Cosmetics.** A multicast RPC raised by a predicted system (`PlayCue`, `VfxBurst`, a game's own) reaches the client's other systems on the next tick, the first time its tick runs and never on a re-run. The server's copy (same RPC, target and arguments) is dropped once. One the client didn't predict plays when it arrives.
- **Platforms.** A client sees a moving platform where the server had it a trip ago, so riding a lift is corrected nearly every tick (0.1 m on a lift at 1 m/s with a 150 ms round trip). The view stays smooth. Fixing it needs platforms predicted from a shared clock.
- **Projectiles** and other spawned entities aren't predicted (backlog).
- The protocol version is 4 (5 with 22.3c).

## Decisions 8 and 9 as built (22.3c)
- **The interpolated value is the client's `Transform`**, not a presentation offset. A client doesn't simulate remote entities, so nothing else needs the newest value there (the replica still has it). Bodies, children, animation, picking and queries then agree with the screen by themselves. With an offset, only the renderer would. Snapshots and checkpoints leave a `Transform` alone while it is on its way; at rest it is exactly the server's and is checked again.
- **What interpolates:** `Transform`, on every entity whose `Transform` the client doesn't predict. Other replicated fields show their newest value. An opt-in mark for them isn't built.
- **The clock.** Each newest snapshot gives a sample of the server's clock minus the client's. The estimate goes 1/32 of the way to a sample, by at most 0.05 ticks a tick, so what is shown runs at most 5% fast or slow. A difference over 250 ms is taken at once. The moment shown is the estimate less `interpolation_ms`.
- **Between and past snapshots.** Translation and scale go linearly, rotation by the shorter arc. After a rest, motion starts one delay before the first new snapshot, not when the rest began. Past an entity's newest snapshot it goes on as it moved for up to 100 ms (`MAX_EXTRAPOLATION_MS`), then holds.
- **Not smeared.** A change faster than 100 m/s since the last snapshot that arrived (`TELEPORT_SPEED`) is one step. A spawn, or a return into sight, stands at its first place. A reparented entity goes on from where it was shown in the world.
- **Handover.** An entity that starts being predicted starts at the server's newest state; one that stops goes back to the interpolated place. Both ways the difference fades out like a correction.
- **What a player saw.** Each RPC and input message says which moment the client's screen showed when that client tick began. The server moves the claim into the range that player's acknowledged snapshots allow: no older than the newest acknowledged one less the server's `interpolation_ms` and 100 ms, and never in the future. An input keeps the view it was raised with while it waits. Later in play the view moves on with the server's clock.
- **The cap covers everything** between the screen and the hit check: the round trip, the interpolation delay, up to 3 or 4 ticks of processing, and the input buffer. With the defaults (100 and 350 ms) that leaves a round trip of about 190 ms on a steady link (measured with the co-op sample: 190 ms works, 200 ms is refused), and less with jitter. The first default, 200 ms, left only about 60 ms. The price of a higher cap is that a player can be hit a little longer after reaching cover. A game for slower links raises `rewind_cap_ms`. Past the cap the query fails with the reason, and the game decides (query the present, or count a miss).
- **The query.** `QueryFilter::seen_by` names the player, for Rust and scripts alike. Every moving body and character is recorded at the end of each tick, for the cap's time and at most 262,144 poses. A rewound query looks in the live Jolt world without them, and for them in a second, never stepped world put at the poses of that moment. So nothing live moves, wakes or touches.
- **Who isn't rewound:** the player's own entities and all below them. Static bodies are found where they are. What is gone now isn't hit, and the query goes on to what is behind it. What spawned after the moment is hit where it spawned if the player had heard of it.
- **Replays** record the bounded view with the tick's inputs. The poses follow from the simulation.

## Consequences
- A game with prediction off pays nothing and shows exactly the server's state.
- Predicted systems must be deterministic given their declared inputs. One that reads unpredicted state is corrected more often, and the log names the component.
- The world-versus-replica check (ADR-0461's checkpoints) skips predicted and interpolated fields.
- The protocol version rises, since snapshots carry the last processed input tick, and RPCs and inputs what the player saw.

## References (concepts only)
Valve's public developer wiki on latency compensation and prediction; Glenn Fiedler's public articles on networked physics and snapshot interpolation; Gabriel Gambetta's public "Fast-Paced Multiplayer" articles (client-side prediction and server reconciliation); Epic's public documentation on character movement networking. No engine source read.
