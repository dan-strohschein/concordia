# ADR-0302: Game actions, and combat outside the engine
- Status: Proposed (M23a 23a.0, 2026-12-29)
- Date: 2026-12-29

## Context
`CastSkill` raises a signal and succeeds in the same tick, and a `Custom` task always fails. A brain therefore can't tell when an attack, a greeting or a door opening ends, or that it was interrupted. The author wants wind-ups, warnings, interrupts and boss phases in M23, but in the sample game, not the engine (D3).

## Decision
1. **`Act { action, target_key, limit_seconds }`** is a task that the game carries out.
   - It raises `ai.ActStarted { act, action, target }` and runs.
   - The game answers `ai.ActDone { act, success }`, and the task succeeds or fails.
   - When the tree drops it, or the actor is switched off, it raises `ai.ActAborted { act, action }` once.
   - `act` is a number that only grows for each actor, so a late answer to an old action is ignored.
2. After `limit_seconds` without an answer (default 10; 0 for no limit) the task fails, raises `ai.ActAborted`, and logs a warning that names the action.
3. The engine has no health, damage, cooldown rules, attack timing or ground warnings. `ai.Damaged` stays: it only tells a brain that something hurt it.
4. `Dodge` reads `ai.Danger`, an area the game raises. The engine doesn't know what causes it. An actor notices it after 0.2 to 0.3 s unless `ai.Moves` says otherwise (author, 2026-12-29).
5. **Moves report, brains decide.** A cornered `Flee` fails, and the behavior says what comes next (author, 2026-12-29).
6. **Facing.** An actor with `ai.Moves` faces where it walks, or what its move watches; `face_travel: false` leaves it to the game (author, 2026-12-29). Actors without the component turn as before, so existing games and replays don't change.
7. `CastSkill` and `RunGraph` keep today's behaviour, so existing brains and replays don't change. The guide points new brains to `Act`.

## Consequences
- One task covers a bite, a conversation and a lever.
- Boss phases are variants (ADR-0303) that a script puts on; they need nothing of their own.
- A game that never answers sees its actors wait up to 10 s and gets a warning that names the action.

## Alternatives considered
- **An engine combat module,** which I recommended: the author ruled it out, as Concordia serves games without combat too.
- **Making `Custom` wait for an answer:** it has no target, limit or abort, and changing it would alter existing trees.
