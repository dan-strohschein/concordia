# ADR-0520: Cinematics architecture
- Status: Proposed (M25 planning, the author's decisions 2026-12-08)
- Date: 2026-12-08
- Builds on: ADR-0085 (the Blender bridge runs as a separate program), ADR-0074 (animation runtime), ADR-0343 (the physical camera), ADR-0421 (clip format additions), ADR-0400 (the player runtime)

## Context
Solo developers should be able to make high-fidelity cutscenes that the player triggers, with an AI crew doing the labour. The engine has clips, curves, rigs, a physical camera, audio cues and signals, but no asset that puts shots, cameras, performances, dialogue and sound on one timeline bound to the live game. It also has no faces, dialogue, capture or pre-rendered path.

## Decision
1. **A text asset, `.cinematic.ron`**, in a new crate, `concordia-cinematic`.
   - **Shots** are ranges on a master timeline, at a rational frame rate.
   - **Tracks:** transform, clip, reflected-property curve, camera cut, audio cue, dialogue line, signal, subtitle, visibility, spawn.
   - **Bindings** are by name, tag or spawnable.
   - **Takes** are alternatives per slot, with one active.
   - **`source`** links to screenplay block ids (ADR-0521).
   - The word is *cinematic*, because *sequence* already means an Animation Sequence in M20.
2. **Live playback is the default.** A cinematic plays in the running game, with the player's actual entities, through a deterministic evaluator and a player processor:
   - signals: `PlayCinematic`, `CinematicFinished`, `CinematicSkipped`
   - an input lock and skip
   - camera blends through `Camera.priority`
   - state restore per binding
3. **Pre-rendered is opt-in**, per cinematic or per shot. `cinematic.bake` renders it (rasterised or path-traced) and encodes it, and the game plays it as video, with the same signals and handoff. The codec is decided at M25a 25a.0. The recommendation is AV1 via dav1d (BSD-2).
4. **Concordia owns the film; Blender is a workshop.**
   - Everything that touches the game lives in Concordia: bindings, the trigger, timing, the handoff, the audio mix and the final render.
   - Pure performance (body, face, a hand-keyed camera) may come from Blender, through `blender.layout_export` and `blender.take_import`. Those run in the user's own Blender as a separate program.
   - Imported results land as **takes** with provenance. The engine never links Blender, and a full cinematic is possible without it.
5. **Subscription-first holds.**
   - Voice comes from the human's recordings, or from an opt-in TTS plugin.
   - Video encoding for review uses the user's own `ffmpeg` if present.
   - Lip sync works offline, with opt-in aligner plugins.

## Consequences
- Morph targets become a rendering feature, on the GPU, the CPU and in the path tracer, with glTF and FBX shape-key import. *(Moved to M24 with lip sync, 2026-12-30; ADR-0560.)*
- Dialogue lines, subtitles, ducking and retargeting join the engine (M25a).
- Shipped games that use pre-rendered shots need the video decoder in the M19 player.
- The editor's cinematic timeline (M25b) reads this format. Agents edit it through `cinematic.apply`, one undo step per call.
