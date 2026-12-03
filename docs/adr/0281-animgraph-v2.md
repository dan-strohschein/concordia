# ADR-0281: `.animgraph.ron` version 2
- Status: Proposed (stub from M13's refinement, approved by the author 2026-12-03; written in full by step 13.1)
- Date: 2026-12-03
- Builds on: ADR-0017 (M13), ADR-0074 (the `.animgraph.ron` contract), ADR-0264 (the one curve module, R16)

## Context
`.animgraph.ron` has no version field (`AnimGraph { parameters, nodes, root }`); only the importer's `version()` returns 1. M13 adds Godot fields whose defaults differ from 2.4.3's behavior: 2.4.3 ends a looping state, one-shot or transition input at every wrap, which is Godot's `break_loop_at_end = true`, while Godot's default is `false`.

## Decision (from the refinement; 13.1 fills in the details)
1. A top-level `version: u32`. A file without it is version 1. `deny_unknown_fields` stays. `AnimGraphImporter::version()` becomes 2.
2. **Version 1 files migrate on read.** One-shots, transition inputs and `AtEnd` state transitions get `break_loop_at_end: true`, and a one-shot's `curve` becomes both `fade_in_curve` and `fade_out_curve`. The writer always writes version 2, so there is one evaluator path and version 1 behavior is kept by data.
3. **Fade curves:** `FadeCurve::Curve(Vec<CurvePoint { x, y, left, right }>)` holds plain data in `concordia-assets`. Binding builds a `concordia_anim::curve::Curve` (cubic, `Tangent::User(left, right)`), so no second Hermite exists. Points must be in 0..=1, strictly increasing and finite. Tangents are slopes, as Godot stores them; 13.0's oracle confirms this.
4. `Playback` gains `looping`, so a loop's wrap and a clip's end can be told apart.

## Consequences
To be written by 13.1. Later steps add their fields to version 2 (13.2 one-shot requests and autorestart, 13.3b `mix`, 13.4 transition extras, 13.5b `expression`, 13.7 `TimeSeek`).

## Alternatives considered
- **Version branches in the evaluator:** two behaviors to keep forever.
- **Inferring the version from fields present:** fragile, and a version 2 file that uses only defaults would read as version 1.
