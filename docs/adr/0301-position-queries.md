# ADR-0301: Position queries
- Status: Proposed (M23a 23a.0, 2026-12-29)
- Date: 2026-12-29

## Context
A brain can walk to a point it already has, but can't ask where to stand. Flanking, taking cover, keeping a clear view and finding a quiet seat are the same question: make some candidate points, drop the bad ones, score the rest.

## Decision
1. A `.query.ron` file holds one **generator** (`Ring`, `Grid`, `NavPoints`, `HiddenFrom`), then **filters**, then **scores** (distance, line of sight, path length, angle to the target's facing, distance from group members). Scores use the existing `Curve` and the same way of combining factors as utility options (`utility.rs`); there is no second scoring system. A score names its own measure, because a `Consideration` reads only constants and blackboard keys. Distance from group members comes with groups (23a.3).
2. `FindPosition { query, key }` runs one and writes the best point to `key`. It runs over ticks and fails if no point is left. Dropping the task drops the query.
3. The `ai.query` processor has a fixed budget a tick, **counted in points**, never in milliseconds, and shares it among queries in entity order from a rotating start. Tests run cheapest first; rays and paths only for points still in.
4. A query copies the positions of the asker, target and group when it starts, so points tested on different ticks are compared fairly. The world may have moved on; the brain asks again if it cares.
5. Equal scores go to the lower point index. Results are the same at 1 and 8 threads.
6. `ai.query_run` runs a query once and returns every point with its scores, or the filter that dropped it.

## Consequences
- An answer can be some ticks old. With 50 actors and the budget unmeasured, how many is unknown; 23a.7 measures it.
- Queries read physics and the navmesh, and change nothing except their key.

## Alternatives considered
- **A budget in milliseconds:** replays would differ between machines.
- **Fixed tasks such as `Flank` and `TakeCover`:** each game would want its own version.
- **Finishing every query in its first tick:** simpler, but 50 actors asking together would make one long frame.

References: Zielinski, "Asking the Environment Smart Questions", and Jack, "Tactical Position Selection" (*Game AI Pro*, 2013); Unreal's public documentation on environment queries, for expectations only.
