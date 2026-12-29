# ADR-0303: Behavior profiles and variants
- Status: Accepted (M23a 23a.6, 2026-12-29)
- Date: 2026-12-29

## Context
How an actor behaves is spread over its brain, `ai.Perceiver`, `ai.Faction`, `NavAgent` and scripts. A new kind of actor means repeating all of them, and nothing can be changed in one place during play. The author wants a small file per kind that points to a shared brain, and changes to it that scripts can put on and take off.

## Decision
1. **A `.profile.ron`** has a `format`, a `brain`, `settings` and named `variants`. Settings and variants are the same type, and every field in it is optional: `side`, `moves`, `senses`, `interests`, `lost_sight`, `give_up`, `calls`, `pools`, `keys`, `actions`, and `brain`, so a variant can change the brain. (`roles` was dropped: groups already hand them out, ADR-0300.)
2. **`ai.Agent { profile, variants, overrides, enabled }`** gives an actor its profile.
3. **Layers, lowest first:** engine defaults, the profile, its variants in the order they were put on, then `overrides` from the scene or a script. (Author, 2026-12-29: variants stack, and the script wins.)
   - A layer changes only the settings it names. `interests`, `pools`, `keys`, `calls.answers` and `actions` are maps by name, so a layer can change one entry.
   - A choice such as `lost_sight: Search(..)` is replaced whole, never mixed with another choice.
   - A layer can't remove an entry, but can set `enabled: false`.
   - `overrides` stay through variant and profile changes until the script clears them.
4. **AI components are filled from the result.** If a script edited one directly, the edit is found by comparing with what the old layers gave, and is kept as an override. It never disappears silently.
5. **Interests** name what an actor tracks. Each fills `<name>` and `<name>_position` on the blackboard. Without a profile, `ai.Perceiver` fills `target` as today.
6. **Losing sight.** By default a follower goes to where it last sensed the target, stops when its memory fades, and the tree goes on to its other branches (author, 2026-12-29). `Stop` and `Search { seconds, radius }` are the other choices. `give_up` limits a chase by time or distance from home; both are `Never` by default.
7. **Off and on.** `enabled: false` aborts the task, clears the walking goal, gives back turns and stops sensing and answering calls. The blackboard and memory stay, and memories fade as usual. Switched on again, the actor decides from the top of its tree (author, 2026-12-29). A script can clear the memory.
8. **A new profile in play** follows the same steps as off and on. Blackboard values whose name and type the new brain declares are kept. Profiles and brains that may be used later are listed in `[ai] preload`, so nothing is read from disk during play.
9. **Actions** are names with a range band, weight, cooldown and an optional turn. The brain picks among those allowed now, and `Act` hands the choice to the game (ADR-0302).

10. **Everyone's variants** (`ai.Variants` on any entity) come after the profile and before the actor's own: difficulty, say.
11. **Edits during play** (author, 2026-12-29): in development, actors follow a saved profile at once and keep their memory and overrides; one with a mistake changes nothing. Shipped games never read a file in play.
12. **Choosing an action** (author, 2026-12-29): at random by weight, and a cooldown counts from the action's end, however it ended.
13. **After giving up** (author, 2026-12-29), an actor leaves that target alone for a rest, 5 seconds by default. Being hurt by the target ends the rest at once.
14. **Home** (author, 2026-12-29) is where an actor first appeared; a script can move it.

## Consequences
- A value on the entity that equals the engine's default can't be told from one nobody set, so the profile fills it. `overrides` can force it.
- "Hard", "night", "frightened" and a boss's second phase are the same feature.
- The order of variants matters. `ai.inspect` shows each setting's value and the layer it came from.
- A script override outlives the profile it was written for. That is the author's choice; `ai.inspect` makes it visible.

## Checked by a spike
Six profiles (`crates/concordia-ai/tests/profiles/`: swarmer, brute, archer, caller, guard and a peaceful goat) load with `concordia_scene::read_document`. Layering, one variant over another, and the override rule held. A misspelt setting is refused with its line, place and the allowed names. Optional values may be written without `Some(..)`. The spike program is not kept; 23a.6 builds the real types with tests over these files.

**Not checked:** that the six say enough for real brains, which don't exist yet.

## Alternatives considered
- **A JSON merge of layers:** two choices such as `Search` and `At` would mix into one invalid value.
- **One variant at a time:** every combination would need its own.
- **The latest change wins over scripts:** a script's special case could vanish when the profile changes.
