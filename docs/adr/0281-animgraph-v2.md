# ADR-0281: `.animgraph.ron` version 2
- Status: Accepted (M13 step 13.1, 2026-12-03)
- Date: 2026-12-03
- Builds on: ADR-0017 (M13), ADR-0074 (the `.animgraph.ron` contract), ADR-0264 (the one curve module, R16)

## Context
`.animgraph.ron` had no version field (`AnimGraph { parameters, nodes, root }`); only the importer's `version()` returned 1. M13 adds Godot fields whose defaults differ from 2.4.3's behavior: 2.4.3 ends a looping state, one-shot or transition input at every wrap, which is Godot's `break_loop_at_end = true`, while Godot's default is `false`. Unreal has no such flag: its automatic transition rule measures the time left in the current cycle, so a looping state ends at every wrap.

## Decision (as built in 13.1)
1. **A top-level `version: u32`** (`ANIMGRAPH_VERSION = 2`, as `CLIP_VERSION` does for `.clip.ron`). Text without it is version 1; any other version is a parse error naming it. `deny_unknown_fields` stays, and `AnimNode` gains it too, so a version 2 one-shot with v1's `curve` is an error. `AnimGraphImporter::version()` is 2, so cached v1 imports re-import. In memory a graph is always version 2: `validate` rejects any other value, and `AnimGraph::default()` is version 2.
2. **Version 1 text migrates on read** (`anim_graph_migrate.rs`). The RON is converted to JSON (`document_json`), rewritten, then checked against the reflected schema and deserialized:
   - every `OneShot` gets `break_loop_at_end: true`, and its `curve` (default `Linear`) becomes both `fade_in_curve` and `fade_out_curve`;
   - every `Transition` input gets `break_loop_at_end: true`;
   - every state transition gets `break_loop_at_end: true` (it matters only for `AtEnd`);
   - a v1 file that uses a version 2 field (`fade_in_curve`, `fade_out_curve`, `break_loop_at_end`) is an error asking for `version: 2`.
   `write_animgraph` always writes version 2. There is one evaluator path, and version 1 behavior is kept by data: `v1_graphs_keep_their_sampled_poses` replays the fixture character's graph, both Lamplight graphs (their version 1 text frozen in `tests/fixtures/anim/v1/` since M13 13.6c rewrote the game's own files at version 2, which `v2_game_graphs_sample_the_v1_baseline` holds to the same poses) and a loop fixture against bone poses recorded from the v1 evaluator before any change (`tests/fixtures/anim/v1-baseline/`, within 1e-6).
3. **Fade curves:** `FadeCurve::Curve(Vec<CurvePoint { x, y, left, right }>)` is plain data in `concordia-assets` (`left`/`right` default to 0, Godot's default). `FadeCurve` is `Clone + PartialEq` (no longer `Copy + Eq`). Validation: at least one point, all values finite, x in 0..=1 and strictly increasing. Errors name the node and the field (`fade_in_curve`, `fade_out_curve`, `curve`), plus the point index. `BoundGraph::bind` turns the points into a `concordia_anim::curve::Curve` (`Interp::Cubic`, `Tangent::User(left, right)`), and `BoundFade::weight` samples it (13.1b; before it, `shape()`). No second Hermite exists. Godot's `Curve` samples a Bézier with control values `y₀ + h·m₀/3` and `y₁ − h·m₁/3`, which is the same cubic as M12's Hermite with slopes scaled by the span `h`. Tangents are slopes (dy/dx), as Godot stores them in `.tres` (Q12; 13.0's oracle confirms this).
4. **`break_loop_at_end` defaults to `true`** on `OneShot`, `TransitionInput` and `StateTransition` (author 2026-12-03: match Unreal; Unreal's automatic rule ends a looping state at each cycle). This is also v1's behavior, so migration and the default agree. `false` is Godot's default, kept as an option that M5's AnimationTree importer writes explicitly.
5. **Split one-shot curves:** a one-shot's weight is `fade_in_curve(w_in)` when `w_in ≤ w_out`, else `fade_out_curve(w_out)`. Here `w_in = elapsed / fade_in` and `w_out = remaining / fade_out`, each clamped to 0..=1. With equal curves this is exactly v1's `curve(min(w_in, w_out))`.
6. **Loop ends:** `Playback` gains `looping`. A playback's end *counts* (`Playback::ends`) when it reached the end of a clip that doesn't loop, or when it wrapped and the consumer's `break_loop_at_end` is true.
   - A one-shot's shot ends, and its fade-out counts down, only at an end that counts. A looping shot without the flag has infinite remaining time, so it never fades out or ends on its own.
   - A state machine `AtEnd` transition fires on an end that counts, using that transition's flag. `NodeState` gains `looping` to carry it to the next tick.
   - A transition input's flag is bound (`Input::break_loop_at_end`) for 13.4's auto-advance. A transition node passes its input's looping playback up unchanged, as Godot does.
7. **`AnimGraphError::Transition { node, index, reason }`** (G10) covers every state transition error: unknown state, a transition to itself, condition type, xfade and curve. `node()` returns the machine.
8. **Added by 13.1b (ADR-0282):**
   - `FadeCurve` gains Unreal's `EAlphaBlendOption` shapes beside `Linear`, `Smooth` and `Curve`: `HermiteCubic` (the same shape as `Smooth`, which stays), `Cubic`, `Sinusoidal`, `QuadraticInOut`, `CubicInOut`, `QuarticInOut`, `QuinticInOut`, `CircularIn`, `CircularOut`, `CircularInOut`, `ExpIn`, `ExpOut` and `ExpInOut` (closed forms in ADR-0282 point 4). A `Curve` is read on 0..1 with its output clamped to 0..1.
   - `StateTransition.trigger_time: Option<f32>` (default none): an `AtEnd` transition fires when at most this many seconds are left in the state's cycle; none or negative means `xfade` (`StateTransition::trigger_seconds`). It must be finite and is allowed only on `AtEnd` transitions (`AnimGraphError::Transition` names the machine and the index). It is a version 2 field: a v1 file using it is refused.
   - `NodeState.remaining: Option<f32>` carries the state's time left in its cycle to the next tick's `AtEnd` check.

## Consequences
- Every `.animgraph.ron` keeps working without edits: v1 files read as before and play the same poses. Writing one through the engine (any `write_animgraph`) upgrades it to version 2 text, with the migrated fields explicit.
- Canonical text gains `version: 2` and the new defaulted fields (`break_loop_at_end`, the two fade curves). The `character_canonical` snapshot was re-accepted after review. The editor's generated `AnimGraph`/`AnimNode`/`FadeCurve`/`NodeState` types drift until `just editor-schemas` runs.
- Text that omits `break_loop_at_end` behaves as v1 and Unreal do: a loop ends at each wrap. Godot graphs need `break_loop_at_end: false` written, which M5's importer does. Rust code that builds a `StateTransition`, `TransitionInput` or `OneShot` literal sets the field explicitly.
- `NodeState` (hashed simulation state) gains `looping`, so graph state hashes differ from before 13.1. Replays recorded before 13.1 that hash graph states won't match.
- Later steps add their fields to version 2 (13.2 one-shot requests and autorestart, 13.3b `mix`, 13.4 transition extras, 13.5b `expression`, 13.7 `TimeSeek`). Each is a new field with a Godot default that v1 migration doesn't need to touch, unless its v1 behavior differs from that default.

## Alternatives considered
- **Version branches in the evaluator:** two behaviors to keep forever.
- **Inferring the version from fields present:** fragile, and a version 2 file that uses only defaults would read as version 1.
- **Separate v1 serde types:** a full copy of the schema to keep in step. The JSON rewrite touches only the three fields that changed.
- **Keeping v1's single one-shot `curve` beside the split ones:** two ways to say one thing. Godot has only the split curves.
