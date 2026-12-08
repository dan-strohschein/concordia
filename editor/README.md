# Concordia editor

The Concordia editor: React panels (laid out like Godot) around a native viewport (Metal on macOS, Vulkan on Linux under X11), in a Tauri v2 shell. It is just another Engine API client; agents and the editor edit the same scene through the same API, live.

Its look is **Nightfall** (ADR-0380): a dark hull with ion cyan for the human, synapse violet for agents, and green, amber and red signals, with quiet synthesized sound cues. Graphs, the task board, Agent Activity and Team Questions open as full-size tabs beside the scene (ADR-0381).

- `just editor`: open the native editor on `examples/m1-physics-stack`.
- `just editor-dev`: the UI in a browser, against `concordia headless --ws`.
- `just editor-test` / `just editor-shell-test`: UI, browser e2e and native shell tests.
- `just gate M18`: the editor suite and the Nightfall gate spec.

Importing: File → Import… brings a Godot 4 project (pick its `project.godot`) or an Unreal bundle written by the ConcordiaExporter plugin (pick its `bundle.json`) into the project under `imported/<name>`. A dry run first says what comes in, the import is one undoable step, and `import-report.ron` lists what didn't map exactly. Unity import is coming in a later release; File → Export… is coming soon.

Viewport controls: middle-drag (or Alt + left-drag) orbits, add Shift to pan, the wheel zooms; on a trackpad a two-finger swipe pans and a pinch zooms; hold the right button to look around and fly with W/A/S/D (Q/E down and up, Shift faster); F frames the selection; Help → Viewport Controls lists them all, and Editor → Settings… sets the sensitivities.

Code tabs: double-click a text file in the FileSystem dock (a script, `concordia.toml`, a shader, any `.ron`; hold ⌥ to open a scene or graph as text). ⌘S saves, ⌘Z / ⇧⌘Z undo and redo the tab's typing, ⌘F finds and replaces, ⌥⌘G goes to a line, and ⌘W closes the tab (asking first if it has unsaved changes).

Material tabs (ADR-0385): double-click a `.material.ron` to open it with a rendered preview on the left and its settings on the right. Drag the preview to orbit and scroll to zoom; the bar beneath switches the shape (sphere, cube, plane), the lighting (studio, outdoor, night) and the background (sky, dark, checker). A setting previews while it moves and saves when let go: one ⌘Z undoes it. Drop an image from the FileSystem dock on a texture slot, or click the file button beside it to choose one (the system file picker, opened in the project folder; in a browser, a list of the project's images). **Edit in Graph** opens the material's layers as a node graph: add Layer, Stack, Blend and Coverage cards from the palette, wire them into the Output, and select a card to change it. A card not wired in yet isn't saved (the bar says why); Tidy lays the cards out again.

See `AGENTS.md` and `docs/design/editor-ux.md`.
