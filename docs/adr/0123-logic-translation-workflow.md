# ADR-0123: Logic translation workflow
- Status: Accepted (M5 done, 2026-12-04); was Proposed (M5 refinement, 2026-12-03; completed by steps 5.7 and 5.12)
- Date: 2026-12-03
- Replaces: the reserved, never-written ADR-0065

## Context
Game logic (GDScript, Blueprints, and C# in M17) must be ported by the user's own agents. The engine never calls an LLM (ADR-0002).

## Decision
- `concordia-translate` serves agents structure, not translations:
  - a stable, versioned AST and structure output of our own
  - the dependency graph and slice closure
  - API and idiom map tables in text (`maps/*.map.ron`), checked against reflect, WIT and the graph node registry
  - scaffolds that fail first (one test per source suite label, and module skeletons)
  - trace → replay and assertion conversion
- **Translation units** (`port/units/*.unit.ron`) replace M2's port ledger. Their statuses are `untranslated → scaffolded → translated → verified`, with `reopen` and a reason. Every change needs an actor, and `verified` needs green oracles with parity.
- The surface is `translate.list|inspect|map|scaffold|verify|mark|oracle` (MCP `translate_*`, CLI `concordia translate`). M2's `port.*` names are retired.

### As built (5.7, 2026-12-04)
- **Front end:** `tree-sitter` 0.25 and `tree-sitter-gdscript` 6.1 (both MIT) as crates.io dependencies; `cargo deny` checks their licences. `gdscript::structure` returns our own `Structure` (`STRUCTURE_VERSION` 1, serde JSON), never raw nodes. API calls resolve by declared type, own class and ancestors, static class, global function, or a member name unique in the map; anything else is `Unresolved`.
- **Graph:** `GodotProject::scan` links scripts (extends, preload, load, `class_name` uses, autoload uses) and scenes and resources (`ext_resource`, resolved through `UidIndex`); the closure of `port/slice.ron`'s entries is deterministic.
- **Maps:** `maps/godot-api.map.ron` (entries with `Component`, `Wit` or `Rust` targets) and `maps/idioms.ron`. Components are checked against the reflect registry and WIT names against `wit/concordia-game/world.wit`; `Mapped` needs a checked target, except global functions, which map to Rust's own. Examples are compiled as doc tests through the generated `maps/examples.md`.
- **Units:** `TranslateUnits` is the import module's `UnitWriter` (it reads 5.4's stub units too). `translate.mark` writes through `write_text`, so changes are undoable and logged with their actor. `Verified` needs every linked suite's harness results green with at least the baseline's assertion count.
- **Oracle:** `concordia-translate-harness` is a real crate (the template is a dependency, not copied text): the runner's assertions and message format, zero assertions fail, error logs fail unless allowed, per-label JSON results under `port/oracle/results/` (`CONCORDIA_ORACLE_RESULTS`), and `GodotRng`. Traces become a `concordia-replay` replay (inputs) plus a playtest (assertions) and an `.expected.ron` sidecar for diffs; `assert.eval`'s witness now reports range checks' shared left side.
- **Singletons:** a unit marked `singleton` translates to an ECS resource, or one named entity holding the state as components (the `autoload` idiom).
- **Agents:** the `concordia-port-gdscript` skill on the Gameplay Programmer role; `docs/guides/porting-from-godot.md`.

## Consequences
TDD is the agent's path: scaffolds start red. The tools work with no API key in the environment, and a test checks that.
