# ADR-0123: Logic translation workflow
- Status: Proposed (M5 refinement, 2026-12-03; completed by steps 5.7 and 5.12)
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

## Consequences
TDD is the agent's path: scaffolds start red. The tools work with no API key in the environment, and a test checks that.
