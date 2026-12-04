# Godot oracle (M13 13.0)

A headless Godot 4.7 project, our own GDScript, that plays animation-graph cases and records what
Godot does. The committed output is the truth that `concordia-anim` is checked against, within
1e-4 (`tests/integration/anim_oracle.rs`, nextest filter `test(/anim_oracle/)`). **CI never runs
Godot**: it reads the committed `tests/fixtures/anim/oracle/<case>.json`.

## Running it

```sh
just godot-oracle              # every case
just godot-oracle time_scale   # one case
```

`GODOT_BIN` names the binary (default `target/toolchain/godot/4.7/godot`: the official prebuilt
4.7.2 stable). Never build Godot from source, and never put its source on the machine. The recipe
runs `godot --headless --path tools/godot-oracle -s res://oracle.gd -- --cases <dir> [--case <name>]`.
Reruns write the same bytes (sorted keys, full-precision floats).

## The Godot sample captures (M5 5.3)

```sh
just godot-sample                      # regenerate the sample, capture all three, update the lock
tools/godot-oracle/run.sh sample probe # one capture
```

`run.sh sample [kind...]` imports `examples/godot-sample` (`GODOT_SAMPLE` names another copy), then
runs `oracle.gd` from **outside** the project (`--path <sample> -s <abs>/oracle.gd -- --sample
<kind> --out <dir>`, with `--fixed-fps 60`), writing `<kind>.json` to `tests/fixtures/godot/oracle`
(`GODOT_ORACLE_OUT`). Any Godot error line fails the run, except Godot's own leak report at exit
(headless, the dummy audio driver never releases the pickup sound's playback). `oracle.gd` loads its
helpers relative to itself, so the same entry point serves both projects. The kinds
(`sample_capture.gd`):

| Kind | Output |
|---|---|
| `scene_bounds` | `{scenes: {res path: {node path: {class, transform, aabb}}}}`: every `.tscn` instanced and added to the tree; `transform` is a `Node3D`'s global transform (basis x, y, z columns, then origin), `aabb` a `VisualInstance3D`'s world AABB (position, size); `null` otherwise. Instanced scenes' nodes are included. |
| `probe` | What a headless `--script` sees: `script_outside_project` (D8: true), project name, main scene, physics tick and engine, autoloads (settings and nodes), input actions, layer names, global classes, `rng` (a `RandomNumberGenerator` seeded 12345: 8 `randi`, 4 `randf`) and `navigation_path` (`map_get_path` across the grove). |
| `trace` | The grove for 300 physics frames at 60 Hz, the player driven by `input/walk.inputs`: `{hz, frames, every: 10, samples: [{frame, events, player, pickup_bob, pickup_yaw, pickup_active, door_yaw, score, anim_state}]}`, every 10th frame plus frames with events (`score_changed`, `pickup_collected`, `door_opened`), sampled after every other node's physics tick. |

Every output also has `kind` and `godot` (the version string). `tests/integration/godot_sample.rs`
checks they parse and cover every node the scenes declare, and (when the binary is present) that
the probe runs and two traces are identical.

## Adding a case

1. Write `tests/fixtures/anim/oracle/<case>.spec.json` (the format below).
2. Run `just godot-oracle <case>` and commit the spec and `<case>.json`.
3. Run `test(/anim_oracle/)`. A difference is investigated and explained, never loosened past
   1e-4. A difference is either a bug to fix or by design under ADR-0282 (animation semantics
   follow Unreal); a by-design one is recorded in `known_differences.ron` (a
   `known_gap::GateGaps` file: the case, the measured max error, `plan: "by design (ADR-0282
   point n)"`, and a comment with the reason).

## Switch timing (ADR-0282 point 3)

Godot starts an input it switches to, and its cross-fade, at exactly 0 on the switch tick; the
engine advances both by dt there. A one-shot is two ticks behind (its fade-in weight also reads
the shot's time before the advance). Where nothing else moves through the switch (held poses),
the difference is a pure lag, and `sample.align` windows remove it: `switch_alignment` and
`curve_fades` are built that way. Where an outgoing input keeps moving through the cross-fade, no
tick lag fits, and the case stays in `known_differences.ron`.

If Godot isn't installed, a step may commit a spec with hand-computed values that cite the Godot
source read; regenerating later swaps in the oracle's values.

## Spec format (`<case>.spec.json`)

Every case has a `kind`: `graph` or `curve`. Unknown fields are errors on the Rust side
(`concordia_tests::anim_oracle::OracleSpec`, which also validates the rules below).

### `graph`

| Field | Meaning |
|---|---|
| `description` | What the case checks. |
| `fps` | Ticks per second; dt = 1 / fps (most cases use 60; `curve_fades` uses 64 so its ramps are exact in binary). |
| `ticks` | Ticks played, numbered from 1. |
| `skeleton` | Bones, parents first: `{name, parent (name or null), translation [x,y,z], rotation [x,y,z,w], scale [x,y,z]}`, the rest pose relative to the parent. |
| `clips` | `{name, length, tracks}`. A track is `{bone, path: translation\|rotation\|scale, times, values}`: linear keys, times strictly increasing in 0..=length, one value (3 or 4 floats) per key. Some track's last key must be at `length` (the engine's clip length is its last key). |
| `graph` | The `.animgraph.ron` graph in its serde shape as JSON (`{parameters, nodes, root}`; enums externally tagged, e.g. `{"Blend2": {...}}`, `{"Float": 0.5}`, `"Trigger"`), except that a `Clip` node's `clip` is a clip **name**. Fields added to the format later (13.1's `break_loop_at_end`, …) go here too; the GDScript reads the ones it knows. |
| `script` | Entries `{tick, set: {param: value}, fire: [trigger], travel: {machine: state}}`, applied before that tick's advance. Sets persist; triggers last one tick. |
| `sample` | `{bones: [names], ticks: [..]}`; without `ticks`, every tick is recorded. `align: [{from, to, lag}]` (optional, 13.1b): inside each window Godot's tick t is compared with the engine's t − lag (see Switch timing below). |

Output `<case>.json`: `{case, kind, godot (version string), samples: [{tick, bones: {name: {t, r, s}}}]}`,
each bone's local translation, rotation (xyzw) and scale after that tick.

How Godot builds it (`graph_case.gd`):
- A `Skeleton3D` with the rests (each rest's basis is rotation · scale, so a non-uniform rest scale stays on the bone's own axes; 13.3b); each `Clip` node becomes its own `Animation` (named after the node,
  `LOOP_LINEAR` or `LOOP_NONE` from `looping`, linear tracks with loop wrap off) in one
  `AnimationLibrary` on the `AnimationTree` (manual process mode, `advance(1/fps)` per tick).
- The root (and each state machine state) is an `AnimationNodeAnimation`, an
  `AnimationNodeStateMachine`, or an `AnimationNodeBlendTree` holding the node and everything it
  plays. `Blend2` → `AnimationNodeBlend2` with `sync = true` (both inputs always advance, as ours do);
  `OneShot` → `AnimationNodeOneShot`, also `sync = true` (the base advances under the shot), with
  `abort_on_reset`, `autorestart` and its delays copied (13.2; cases use no random delay, since
  Godot's isn't reproducible), and `mix_mode = MIX_MODE_ADD` for `mix: "Add"` (13.3b);
  `TimeScale`, `Transition` → their Godot nodes; `BlendN` → a chain of `Blend2` whose
  amounts are w_i / (w_0 + … + w_i), recomputed each tick (Godot has no N-way blend); filters →
  `filter_enabled` with `Skeleton3D:<bone>` paths.
- Parameters: floats drive their nodes' properties; an int `select` sends `transition_request` when
  it changes (and once before tick 1: Godot's Transition plays no input until requested); bools
  and triggers drive state machine `conditions/<name>` (a trigger for one tick); triggers fire
  one-shot `request`s (`FIRE`; `abort` → `ABORT`, `fade_out_request` → `FADE_OUT`; one per node and
  tick, abort over fade-out over fire); `travel` calls the machine's playback `travel()`.
- `TimeSeek` (13.7) → `AnimationNodeTimeSeek` with `explicit_elapse`. Its float `seek_request` is
  written only from the script's value, then read back after every advance, so the next tick sees
  Godot's own reset to −1 (as the engine's player does).
- A machine's `start` is a `Start` → state `Auto` transition. Godot allows one transition per
  (from, to) pair, so a spec with two is refused.
- Fade curves (`fade_in_curve`/`fade_out_curve` on OneShot, `curve` on transitions): `Linear` is no
  curve; `Smooth` is a unit `Curve` (0,0)–(1,1) with flat tangents (smoothstep); `{"Curve": [{x, y,
  left, right}]}` is a unit `Curve` with those points (tangents are slopes, free mode).
- `break_loop_at_end` (OneShot, transition inputs, state transitions) takes the spec's value, else
  the format's default `true` (ADR-0281), not Godot's own default `false`.
- Transition extras (13.4): `auto_advance` and `allow_transition_to_self` map to Godot's. A
  transition's `request` trigger sends its `current_state` as the `transition_request` (a request
  to self). When Godot switches on its own (auto-advance), its `current_index` becomes the `select`
  value, mirroring the engine's write-back.
- **Start of time:** Godot's first process after activation plays at time 0 and ignores its delta,
  while the engine's first tick plays dt. The oracle primes the tree with `advance(0)`, so tick n
  is time n·dt on both sides.
- **Clip lengths** should sit off the tick grid (length × fps not an integer within the case): at an
  exact boundary, f32 time (the engine) and f64 time (Godot) can wrap on different ticks.

Known differences found so far (switch timing, rotation blending from the rest, unclamped
`blend_amount`) are described in `tests/fixtures/anim/oracle/known_differences.ron`.

### `curve`

`{description, points: [{x, y, left, right}], xs: [..]}`: a Godot `Curve` with free tangents,
sampled with `Curve.sample` at each x. Output: `{case, kind, godot, points (as Godot stored them),
samples: [{x, y}], tangent_unit, max_error_if_slopes, max_error_if_degrees}`.

**Finding (refinement Q12, Godot 4.7.2):** Curve tangents are **slopes (dy/dx)**, not degrees as
the class reference words it: a Hermite reading them as slopes matches Godot to ~1e-7, as degrees
it misses by ~0.1. `concordia-anim::curve`'s `Tangent::User(left, right)` reproduces Godot's samples
directly (`oracle_curve_tangents_are_slopes`).
