# ADR-0420: The animation editors
- Status: Accepted (M20 20.9, 2026-12-08: the Sequence editor is built, 20.1–20.8; proposed at 20.0 on the author's decisions)
- Date: 2026-12-08
- Builds on: ADR-0381 (the tabbed workspace), ADR-0385 (the material editor's preview slot and re-reads), ADR-0380 (Nightfall)

## Context
The engine already plays, edits and bakes animation: text clips, imported clips, animgraphs, key editing, scrub posing and auto-key. None of it has a UI. The author wants editors that feel like Unreal's animation editors, with the same layout, buttons, menus and submenus, built clean-room from Epic's public documentation.

## Decision
1. **Two tabs.**
   - `anim:<ref>` is the Animation Sequence editor, for a `.clip.ron` path or an `asset:<id>#clip/<name>`.
   - `animgraph:<path>` is the Animation Blueprint editor.
   - Each follows the layout in Epic's docs (see M20's References).
   - The other Unreal animation editors are follow-ups.
2. **Unreal's words in the UI, our names in files and the API.**
   - The UI says Notifies, Skeleton Tree, Asset Details, Preview Scene Settings, Asset Browser, Curves, Tracks, Anim Blueprint, My Blueprint and Anim Preview Editor.
   - Files and the API keep clip, events and animgraph.
   - Our own Nightfall style and Phosphor icons; never Epic's art.
3. **The engine renders the preview.**
   - `anim.render`, and later `animgraph.preview`, draw in the render thread's existing preview slot and stream images, as `material.preview` does.
   - No second native viewport, which would break ADR-0381's one-slot rule. No three.js re-render, which would duplicate skinning and break "the editor is just an API client".
   - Only the visible tab renders.
4. **Playback runs on the client clock.**
   - `requestAnimationFrame` turns time × speed into a fractional frame.
   - One frame is kept in flight, and stale requests are dropped, so playback skips frames rather than lagging.
   - Stepping lands on exact frames.
5. **Imported animations stay read-only for motion.**
   - Create Editable Copy writes a `.clip.ron` with bone tracks.
   - Their notifies are edited in place, in the model's `.import.ron` (ADR-0421).
6. **Every change saves at once, as one undo step.**
   - Edits are `*.apply` calls with edit lists, written through `Engine::write_text`, all or nothing.
   - There is no Save button.
   - Tabs re-read on `edit` and asset events.
7. **What is left out, and what is greyed.**
   - Left out: Make Static Mesh, Edit In Sequencer, the Physics and Mesh modes, Diff, Class Settings, Class Defaults and the Debug filter.
   - Greyed with "Not yet": Record, Apply Compression, Export Asset, Root Motion, Additive Anim Type, Add Notify State…, and the Create Asset entries we can't make yet.

## Consequences
- Playback speed depends on the engine's render time. 20.1 measures it at 512² in a release build, with a target of at least 20 fps. The fallbacks are JPEG frames, then a staged preview world, then a second native slot.
- The material and anim tabs share one preview slot. A fourth slot is the fallback if switching tabs turns out to be costly.
- Menu details that Epic's docs don't cover stay provisional until they are checked against a live editor.
