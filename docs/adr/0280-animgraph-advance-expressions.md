# ADR-0280: Advance expressions in animation graphs
- Status: Proposed (stub from M13's refinement, approved by the author 2026-12-03; written in full by step 13.5a)
- Date: 2026-12-03
- Builds on: ADR-0017 (M13), ADR-0063 (determinism), ADR-0074 (animation runtime)

## Context
Godot's `AnimationNodeStateMachineTransition.advance_expression` runs a GDScript `Expression` against a node's properties. A Concordia graph has only its typed parameters, and agents must be able to read and check every condition at import.

## Decision (from the refinement; 13.5a fills in the details and the as-built grammar)
1. **Grammar:**
   - literals (bool, int, float), parameter names, `+ - * /`, unary `-`, `== != < <= > >=`, `&& || !`, parentheses;
   - no calls, members or assignment;
   - at most 256 characters, nesting depth at most 32.
2. **Types:**
   - bool parameters and triggers are bool, and a trigger means "fired this tick";
   - int is i32 with wrapping arithmetic, float is f32, and int op float promotes to float;
   - int/int truncates toward zero;
   - bools appear only in `&& || !` and `== !=`.
3. **Checked at import:** errors name the node, the transition index and the 1-based column.
4. **At run time:** int ÷ 0 makes the expression false for that tick, and `anim.inspect` reports `expression_error`, like a failed Godot `execute`. An `Auto` transition needs both its `condition` and its `expression`.

## Consequences
To be written by 13.5a (the module, its API) and 13.5b (wiring into state-machine transitions).

## Alternatives considered
- **Godot's full `Expression` (GDScript subset):** that is a scripting language, and anything richer belongs in gameplay scripts that set parameters.
- **Conditions only (no expressions):** M5's import would then report every advance expression as unmapped.
