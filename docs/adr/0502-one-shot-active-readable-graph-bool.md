# ADR-0502: A one-shot's live state as a readable graph bool
- Status: Proposed (M21 21.67, 2026-12-18)
- Date: 2026-12-18
- Builds on: ADR-0282 (one-shot requests and autorestart), ADR-0454 (animation from scripts)

## Context
Godot scripts read `AnimationTree.get("parameters/<oneshot>/active")` to ask whether a one-shot is still playing. The reference port does this every frame for its cast gesture (port gap 97). The imported graph had no such parameter, and a script had no way to read graph variables at all, so the check always answered false. In Unreal the same question is `UAnimInstance::Montage_IsActive` / `IsSlotActive`: a montage slot's live state, readable from gameplay code.

## Decision
1. **The engine writes it.** After each evaluation, `BoundGraph` writes every OneShot node's playing state into the player's bool `<node>-active` (`one_shot_active`). The state is true from the fire through any fade-out, and false from the tick the shot ends, fades out or aborts. This follows the existing engine-written player fields (`states`, written transition ints). The names are built at bind, and the map allocates only on its first write.
2. **Scripts read graph bools.** `RunCtx::anim_bool(entity, name)` reads a bool from the entity's `AnimGraphPlayer` as of the run. `AnimGraphPlayer::one_shot_playing(node)` is the typed read.
3. **Import.** The Godot importer declares `<node>-active` as `Bool(false)` for every OneShot. `parameter_name("parameters/<node>/active")` gives the same name, so Godot's read path maps to it unchanged.
4. `internal_active` is not mapped, because Godot's docs do not define how it differs from `active`.

## Consequences
- A script's write to `<node>-active` is overwritten at the next evaluation, so the bool is read-only in effect, as it is in Godot.
- Engine-written bools share the `bools` map with script inputs. One name is taken per one-shot, and it is the name Godot uses.
- No interchange (1.48 stays), WIT, codec or Engine API change. `AnimGraphPlayer`'s schema is unchanged.
