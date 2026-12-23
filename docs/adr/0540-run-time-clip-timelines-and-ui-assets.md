# ADR-0540: Clip timelines set from scripts, and UI assets named during play
- Status: Proposed (M21 21.105, 2026-12-22)
- Date: 2026-12-22

## Context
Two things a script does at run time had no engine path.

1. **Clip windows.** Godot's `AnimationNodeAnimation` can play a window of its clip. With `use_custom_timeline` on and `stretch_time_scale` off, it plays `timeline_length` seconds from `start_offset` and loops or holds as `loop_mode` says (class reference: "the animation keeps its original length and loops within `timeline_length`"). The reference port sets these on its cast gesture nodes from code, so the hero's casts played whole clips. Unreal has the same feature: a sequence player's start position pin, and montage sections whose length is the window. The engine's graph clip node had only a start position (21.25). Its asset form is what the importer writes.
2. **UI assets in the simulation.** `ui.interact` lays out the UI every tick against an asset snapshot taken when play starts. The snapshot holds the assets named by the play world's UI components and by the templates. A font or image named later, by a script or by a scene spawned during play, was not in it. The simulation then measured text with the fallback font and gave image-sized boxes zero size. The draw path loads such assets, so hit boxes and drawn widgets disagreed. Godot re-measures a `Label` whenever its font override changes. Unreal's `UTextBlock::SetFont` invalidates the widget's desired size.

## Decision
1. `AnimGraphPlayer.timelines` (protocol `ClipTimeline { start, length, looping }`, keyed by clip node name) holds custom timelines set at run time. A script sets one through the guest's `set_clip_timeline(entity, node, timeline)` and removes it with `clear_clip_timeline`. Both are merge patches of the component, so they go through the command path like every other graph variable. The timelines are replicated, hashed simulation state.
2. A clip node with a custom timeline plays node time 0..`length`. It samples its clip at `start` + node time. Past the clip's end, the clip time wraps when the window loops and holds the clip's last pose otherwise. The window's own loop flag replaces the node's. A restart (a state entered with reset, a one-shot fired) begins at node time 0, the window's start. Seeks, `AtEnd` timing and the playback's end use the window. Clip events fire only inside the window: [0, length) when it loops, [0, length] when it holds, once per lap. A node without a timeline plays exactly as before. An invalid timeline (start below 0 or not finite, length 0 or below or not finite) is refused by the guest, and the evaluator ignores it.
3. The assets module adds `PlayAssetDb` to every play world. It is the session's shared read handle, opened lazily and already used by the script services. When `ui.interact` meets an asset that is not in its snapshot, it loads that asset through this handle into the snapshot, once. The load happens synchronously inside the system, and imported content is fixed during play, so the layout and the world hash are the same at 1 and 8 threads. Without the assets module, the simulation keeps the play-start snapshot alone.

## Consequences
- A port can crop graph clips at run time: the reference port's `_configure_cast_clips` maps to one `set_clip_timeline` per cast node. A clip that feeds two inputs is copied on import (`<node>-2`), and each copy needs its own call.
- The timeline's length is not part of the graph asset. Authored custom timelines import as before: start position and loop flag, with a length that differs from the clip's reported.
- `stretch_time_scale` on (squeezing the whole clip into the window) is not modelled.
- The UI simulation opens the project's database only when it meets an asset that is not in its snapshot. A missing asset is still cached as missing and warned about once.
- Key repeat (echo) events and cursor modes, the third item of the step, are not built.
