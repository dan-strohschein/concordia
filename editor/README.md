# Concordia editor

The Concordia editor: React panels (laid out like Godot) around a native viewport (Metal on macOS, Vulkan on Linux under X11), in a Tauri v2 shell. It is just another Engine API client; agents and the editor edit the same scene through the same API, live.

Its look is **Nightfall** (ADR-0380): a dark hull with ion cyan for the human, synapse violet for agents, and green, amber and red signals, with quiet synthesized sound cues. Graphs, the task board, Agent Activity and Team Questions open as full-size tabs beside the scene (ADR-0381).

- `just editor`: open the native editor on `examples/m1-physics-stack`.
- `just editor-dev`: the UI in a browser, against `concordia headless --ws`.
- `just editor-test` / `just editor-shell-test`: UI, browser e2e and native shell tests.
- `just gate M18`: the editor suite and the Nightfall gate spec.

Viewport controls: middle-drag (or Alt + left-drag) orbits, add Shift to pan, the wheel zooms; on a trackpad a two-finger swipe pans and a pinch zooms; hold the right button to look around and fly with W/A/S/D (Q/E down and up, Shift faster); F frames the selection; Help → Viewport Controls lists them all, and Editor → Settings… sets the sensitivities.

Code tabs: double-click a text file in the FileSystem dock (a script, `concordia.toml`, a shader, any `.ron`; hold ⌥ to open a scene or graph as text). ⌘S saves, ⌘Z / ⇧⌘Z undo and redo the tab's typing, ⌘F finds and replaces, ⌥⌘G goes to a line, and ⌘W closes the tab (asking first if it has unsaved changes).

See `AGENTS.md` and `docs/design/editor-ux.md`.
