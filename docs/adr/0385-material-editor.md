# ADR-0385: The material editor
- Status: Accepted (the author's decisions, 2026-12-07)
- Date: 2026-12-07
- Builds on: ADR-0068 (the layered material model), ADR-0381 (the tabbed workspace), ADR-0380 (Nightfall)

## Context
The author wants a material editor in the central workspace. Double-clicking a `.material.ron` file should open it with a lit preview on the left and every setting on the right, and a change should show on the preview at once. An **Edit in Graph** button at the top of the settings opens the material as a node graph in its own tab.

Until now there was only the Inspector's generic material fields. There was no way to render anything but the open scene, and `material.set` could not be undone.

## Decision
1. **`material.preview`** renders a material, either the saved file (`path`) or an unsaved draft (`material`), in a little world of its own. That world is the render thread's third scene slot, beside the edit and play worlds.
   - **Contents:** one shape (a smooth sphere, a cube or a plane), a camera with manual exposure, the lighting preset's directional lights and sky, and for the checker background a backdrop square that faces the camera.
   - **Options:** `yaw`, `pitch` and `distance` orbit the camera. Images are up to 1024 × 1024, and `frames` trades quality for speed while dragging.
   - **Drafts and the cache:** a draft is shipped under a memory reference named by a hash of its canonical text, so the render thread never draws an older draft from its cache. Drafts pile up in the thread's memory for the session; they are a few hundred bytes each.
   - **The open scene is never touched.**
2. **Lighting presets** `studio`, `outdoor` and `night` are small HDR sky maps computed in code (gradients and soft lobes, no captured images), each with a fixed exposure and one or two directional lights. **Backgrounds** are `sky`, `dark` (the camera's clear colour) and `checker`.
3. **`material.edit`** takes the same arguments as `material.set`. While a scene is open it saves through `Engine::write_text`, as one undoable step by the caller's actor: `txn.undo` restores the file, and the commit re-imports it. Without a scene there is no command log, so it saves like `material.set`. `material.set` stays as it is for scripts and agents.
4. **Live editing in the tab:** a drag previews drafts through `material.preview`, and letting go saves once with `material.edit`. One ⌘Z undoes one finished change (the author's choice).
5. **The layer graph (18.25)** shows `Material.nodes` as a graph: layers (`Slab`), Stack (`Vertical`), Blend (`Horizontal`), Coverage, and the output.
   - Node positions are not stored. The graph is laid out automatically from the root, because materials are small trees and a stored layout would change the file format every hand-written material uses.
   - An edit in the graph is a pure function of the material. A finished change saves with one `material.edit`. An unfinished one (a card not yet wired to the output, an input left open) stays an unsaved draft, with the editor's reason shown; the preview keeps showing the saved material until then.
   - Both tabs re-read the material on every `edit` event, because edit events don't name the documents they change.
   - The per-pixel shader graph follows straight after (18.27–18.29, ADR-0386).

## Consequences
- Agents can preview a draft material before saving it. Neither method is in the tech-artist's default tools yet: their schemas carry the whole material and would take the role over its 50k-token tool budget. Slimming the schemas is the follow-up.
- The first preview under a new lighting preset can show unfiltered sky reflections, until the renderer's background prefiltering finishes. The tab redraws on every change, so this only lasts a moment.
