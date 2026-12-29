# ADR-0300: Actor intelligence: the concept, groups, turn-taking and calls
- Status: Proposed (M23a 23a.0, 2026-12-29)
- Date: 2026-12-29

## Context
`concordia-ai` gives one actor a brain. It has no way for actors to act together, and nothing says where the engine stops and the game begins. The author settled the second point on 2026-12-29: the engine lets a developer make actors intelligent, and the game decides who, how, what, when and where, or uses none at all.

## Decision
1. **The rule for every feature.** Could a game with no combat use it, and could a game that doesn't want it ignore it? If not, it belongs in the game. No engine type, method or node is named after enemies or combat. Anything an actor does by itself is a setting with a written default that can be switched off. Without `[ai]`, no AI processor runs and no AI component is stored.
2. **Groups.** `ai.Group` is a component on an entity: a shared blackboard and the roles it hands out. `ai.Member { group, role }` puts an actor in one group. Scenes, scripts or a call may add members. Only what a brain shares reaches the others (author, 2026-12-29). When a holder despawns or is switched off, the role's own setting decides (author, 2026-12-29): `PassOn` (the default) gives it to the nearest member without a role, `StayVacant` leaves it empty.
3. **Turn-taking.** A pool is a named limit on an entity: `ai.TurnPools` holds `name -> { limit, order, hold_seconds }`. The `TakeTurn { pool, cost }` decorator asks the pool on the entity in its target key.
   - Turns are handed out in one step per tick, outside the parallel brain loop, from requests sorted by the pool's order and then by entity id. The held cost never passes the limit.
   - `order` belongs to the pool, not to those waiting: they would otherwise disagree. `Fair` (the default) is a strict queue, so a costly turn is not passed over for ever by cheap ones. `Nearest` prefers whoever is closest.
   - While an actor waits, `TakeTurn` fails, so a later branch of the same selector runs. The turn interrupts that branch when it comes. An actor stays in the queue only while its tree still asks.
   - A turn returns when its branch ends or is dropped, when the holder despawns or is switched off (which is how a game tells the engine that an actor died), when the pool's entity despawns, and after `hold_seconds` (default 10).
   - A cost above the limit is never granted; `ai.profile_check` and a warning in play name it.
   - A pool nobody declared has no limit and warns once in development builds.
4. **Places around something.** `TakePlace { around, radius, key }` shares out spots on a circle, so that the total walk is short and nobody crosses the circle. The same tool serves a pack and a crowd round a fire.
5. **Calls.** `Call { topic }` raises `ai.Called { topic, position, about }`. Walls don't stop it (author, 2026-12-29). An actor hears it within the caller's range and answers if its own profile lists the topic, after a delay drawn from `SimRng`. A hearer passes it on only if its profile says so (default: no). It learns where the caller last saw whom the call is about, not where they are now (author, 2026-12-29).

## Consequences
- "Help", "dinner" and "strike" are only names; the engine never reads them.
- Pools on different entities are separate, so several players each have their own limits (D13).
- Granting a turn costs a tick: a brain asks in one and starts in the next.
- A strict queue can leave part of a limit unused while a costly turn waits. Games that dislike this use `Nearest` or lower costs.

## Alternatives considered
- **A combat director in the engine** that picks attackers: it would bring combat into the engine.
- **Order set by each waiter's profile** (the plan's first wording): two waiters could ask for different orders in one pool.
- **An error for an undeclared pool:** a brain would stop working in a scene that simply has no limit to set.

References: Dawe, "Beyond the Kung-Fu Circle" (*Game AI Pro*, 2013).
