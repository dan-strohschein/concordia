# ADR-0514: A skeleton's idle players and the animation process mode
- Status: Proposed (M21 21.87, 2026-12-20)
- Date: 2026-12-20
- Builds on: ADR-0063 (fixed-step phases), ADR-0282 (animation semantics follow Unreal), M21 21.5 (one animator drives a skeleton), M21 21.20 (property players on their own node), M21 21.39 and 21.69 (clip libraries for scripts)

## Context
Review D carried two Approximated groups from the reference port.

**Animator (14 entries).** An entity plays one animator, so every other animator naming a skeleton was reported as "kept in provenance". Godot's documentation says an `AnimationTree` takes its clips from the `AnimationPlayer` its `anim_player` names, and an `AnimationPlayer` with no `autoplay` and no `current_animation` applies nothing. In the reference port, 10 of the 14 are such players: the tree's own player, or a model's player that starts nothing. The other 4 are players whose clips key only node properties (a hit flash, cells of an explosion) and start nothing. They named the hero's skeleton only because the importer fell back to "the skeleton under `root_node`". Fidelity check: in Godot, each of the 14 contributes nothing to the skeleton's pose. The engine also contributes nothing, so the poses already matched. What was lost was the library: the losers' clips were not on the skinned entity, so a script could not find them by name, and the 4 property players lost their library entirely.

**Process mode (4 entries).** `AnimationMixer.callback_mode_process` is *physics* (step with the physics frames) or *idle* (Godot's default: step with each rendered frame's delta). The engine samples every player in `FrameEnd` on the fixed tick, and its play viewport draws once per tick (`after_sim`). Fidelity check (`concordia-anim` `process_mode`, a 600-frame run whose frame time varies from 4 to 99 ms): physics mode matches at every frame (clip-time error < 1e-4 s). In idle mode, at every instant the engine draws, the pose is the one Godot's idle mode shows at that instant (< 1e-4 s). At Godot frames between ticks, which the engine never draws, the last drawn pose trails by under one step (16.7 ms at 60 Hz). That is the cadence of the renderer, not of animation.

## Decision
1. **Idle players join the driver's library.** Every animator naming a skeleton adds its named clips to the skinned entity's `ClipLibrary`. The driving animator's clips come first, then the rest in node order, and the first clip for a name wins. Unreal works the same way: a skeletal mesh is driven by its Animation Blueprint, and any sequence of the skeleton can be played on it by name as a montage. An animator that starts nothing (no controller, no clip) and isn't the driver is mapped exactly, with no entry. If one of its clip names already belongs to a different clip, it is reported as Approximated, naming the clips. Animators that start a clip or a graph and lose are reported as before.
2. **Property-only libraries drive no skeleton.** A Godot `AnimationPlayer` that starts nothing, whose clips are all resource clips with no bone tracks, and that keys node properties, names no skeleton. It lowers on its own node as a `ClipLibrary` (M21 21.20's rule for property players). The lowering treats an animator that starts nothing as keying properties when any clip in its library does.
3. **Process mode.** Physics mode maps exactly (fixed tick, as before, with no entry). Idle mode becomes an Info entry: the engine's process frame is its tick, because it draws once per tick. Manual mode (`advance()` only) stays Approximated, because the engine always advances graphs.
4. **Node types.** The fidelity of the tree node types the reference port uses (state machines with cross-fades and advance conditions, blend trees, one-shots, time scale and seek, transitions) is measured against Godot 4.7.2 by the M13 oracle (`tests/integration/anim_oracle*.rs`). Its known differences are by design (ADR-0282). The port uses no blend spaces.

## Consequences
- The 14 Animator entries and the 4 idle-mode entries leave Approximated, with no interchange change.
- A script that asks a tree's player for a clip's length (`has_animation`, `get_animation(...).length`) finds it on the skinned entity's library.
- If a game renders faster than its tick, idle-mode animation still steps at the tick rate. So does everything else the engine draws.
