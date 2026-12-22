# ADR-0533: Phase-end signals, key bubbling, initial poses and the 5.1 fold
- Status: Proposed (M21 21.98, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0069 (signals), ADR-0526 (node-level UI signals), ADR-0527 (input events on the input tick), ADR-0074 (poses)

## Context
Review D left four gaps open.
- **`visibility_changed`.** Godot emits it inside the `visible` set, and Unreal fires `OnVisibilityChanged` inside `SetVisibility`. `ui.interact` saw a change at the start of the next tick, so every handler ran one tick (16.7 ms at 60 Hz) late. A script's change lands with its phase's commands, after the phase's processors have run, so ADR-0527's `signal_now` from an input system can't see it.
- **Key bubbling.** Godot offers an unaccepted `gui_input` key to each parent Control until one calls `accept_event()`. Unreal bubbles `OnKeyDown` from the focused widget until one returns `Handled`. The engine sent keys to the focused node only.
- **Saved bone poses.** Godot shows a `Skeleton3D`'s saved `bones/N/position|rotation|scale` until something animates the bones. In Unreal, a skeletal mesh shows its initial pose, or a pose applied as the reference-pose override. The engine showed the rest pose until a player ran.
- **5.1 audio.** Unreal mixes a multichannel source to the device's speaker layout. The engine's mixer, voices and buses are stereo end to end. `cpal` opens the device's own channel count, but only the first two channels carry sound. A 5.1 source is folded to stereo on import (ITU-R BS.775, 21.42).

## Decision
1. **Phase-end systems** (`Schedule::add_phase_end_system`). These exclusive systems run after each simulation phase's commands and observers (not after `Presentation`).
2. **`World::signal_after_phase`.** Raised from a phase-end system, a signal reaches every reader once, at its next run. The later phases of this tick see it now. That phase and the earlier ones see it next tick. `SignalQueue` keeps the raises by phase (`staged`, then `carried`). Readers see an overlay merged for their phase: the schedule sets the phase on each one, and between ticks readers see everything raised. Staged raises are hashed, as pending ones are. Outside a phase, or for an exported type, the signal is raised as usual.
3. **`ui.visibility`.** This phase-end system compares each node's visibility in the tree with `UiSeen`, which it shares with `ui.interact`, and raises `UiVisibilityChanged` with `signal_after_phase`. It looks only when a UI node or root changed, or an entity was despawned, since its last look. `ui.interact` still catches changes made between ticks (by the API).
4. **`UiKeyAccept { keys }`** (script protocol; empty `keys` accepts every key). A `UiKeyInput` goes to the focused node, then to each ancestor up to and including the first that accepts the key. A text box being typed in keeps every key. When a node on the focused path accepts a key that went down this tick, focus navigation (Tab and the arrows) doesn't move.
5. **`InitialPose { bones: [PosedBone { bone, transform }] }`** (animation). `anim.pose` gives a skinned entity that has one, and any new player on it, its rest pose with those bones posed; bones it doesn't name stay at rest. A player then drives the bones. Interchange 1.66 adds `IxSkeleton.pose`, the saved local transforms in `bones` order (normalized like the rests). Lowering puts the bones away from their rest on the skeleton's skinned meshes. The Godot importer reads the saved pose, and its `bone_pose` entry is Info.
6. **5.1 stays folded on import.** A multichannel mixer is out of scope. The fold measures equal to BS.775 (`Lo = L + 0.7071·C + 0.7071·Ls`, `Ro = R + 0.7071·C + 0.7071·Rs`, LFE left out), scaled by 0.41421 so it can't clip, within 1e-6 for a six-sine test signal in both channel orders. On a stereo device, a multichannel mixer plays this same fold. The `channels` entry is Info.

## Consequences
- Measured: a `PostPhysics` handler hides a panel on tick N. A `FrameEnd` reader gets `UiVisibilityChanged` on tick N (before: N + 1). A reader in `PostPhysics` itself, which ran before the change, gets it once on N + 1. Nothing is left pending. A translated `visibility_changed` handler runs on the tick of the change when it is in a later phase than the code that changes `visible`. The connection entry is Info.
- `ArrowLeft` with B focused and B's parent P accepting it reaches B and P, and focus stays on B. An unaccepted key also reaches every ancestor, so a handler on a parent sees keys its focused children ignore (before: B only).
- A saved hip turned 90° puts the hand at (−1, 0.5, 0) in skeleton space, as in Godot (before: (0.5, 1, 0), the rest).
- A key accepted by a node is not hidden from gameplay actions. `ConsumedActions` hides every key-bound action, so it is used only for typing.
- The protocol gains `UiKeyAccept`, and guests get it through `concordia-script-protocol`. Nothing is mirrored. Interchange 1.66.
