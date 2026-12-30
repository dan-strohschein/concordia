# Concordia editor

The Concordia editor: React panels (laid out like Godot) around a native viewport (Metal on macOS, Vulkan on Linux under X11), in a Tauri v2 shell. It is just another Engine API client; agents and the editor edit the same scene through the same API, live.

Its look is **Nightfall** (ADR-0380): a dark hull with ion cyan for the human, synapse violet for agents, and green, amber and red signals, with quiet synthesized sound cues. Graphs, the task board, Agent Activity and Team Questions open as full-size tabs beside the scene (ADR-0381).

- `just editor`: open the native editor on `examples/m1-physics-stack`.
- `just editor-dev`: the UI in a browser, against `concordia headless --ws`.
- `just editor-test` / `just editor-shell-test`: UI, browser e2e and native shell tests.
- `just gate M18`: the editor suite and the Nightfall gate spec.

Importing: File → Import… brings a Godot 4 project (pick its `project.godot`) or an Unreal bundle written by the ConcordiaExporter plugin (pick its `bundle.json`) into the project under `imported/<name>`. A dry run first says what comes in, the import is one undoable step, and `import-report.ron` lists what didn't map exactly. Unity import is coming in a later release; File → Export… is coming soon.

Viewport controls: middle-drag (or Alt + left-drag) orbits, add Shift to pan, the wheel zooms; on a trackpad a two-finger swipe pans and a pinch zooms; hold the right button to look around and fly with W/A/S/D (Q/E down and up, Shift faster); F frames the selection; Help → Viewport Controls lists them all, and Editor → Settings… sets the sensitivities.

Animation tabs (ADR-0420): double-click a `.clip.ron`, or expand a model in the FileSystem dock and double-click one of its clips, to open the Animation Sequence editor, laid out like Unreal's: Asset Details and the Skeleton Tree on the left, the viewport, Details and Preview Scene Settings on the right, and the timeline over the Asset Browser. Space plays, ←/→ step a frame, and every divider drags. Imported clips are read-only until **Create Editable Copy**, though their notifies can still be edited. The timeline has three groups:
- **Notifies:** right-click a track to add one, then drag it across time and tracks.
- **Curves:** a dope sheet of control keys, with **Edit Curve** for the curve editor.
- **Tracks:** a bone's additive layers. Select a bone, then type or drag its layer fields in Details to preview. **Key** writes the change, **Auto Key** keys each change as it is made, and **Apply Layers** bakes the layers into the motion.

Every edit saves at once, and ⌘Z undoes it.

Animation Blueprint tabs (ADR-0422): double-click an `.animgraph.ron` to open it, laid out like Unreal's: the viewport over My Blueprint (graphs and variables) on the left, the graph in the centre, and Details over the Anim Preview Editor and Asset Browser on the right. Drag a node from the palette, or double-click a clip in the Asset Browser, then drag between pins to wire it; a wire that would make a loop is refused. **Compile** shows whether the graph plays and lists what stops it, **Find** dims the other cards, and **Tidy** lays the graph out again. Double-click a State Machine to open it: drag from a state's rim to another state for a transition, or from Entry to choose the start, and click a transition's round icon for its rule, whose expression is checked as you type. Double-click a state to open its own graph. The viewport plays the graph live: set variables and fire triggers in the **Anim Preview Editor** (**Apply to Defaults** saves them); the active state glows, a cross-fade fills its arrow, and wires thicken with the weight their node plays at. Drag a clip from the Asset Browser onto the graph for a Sequence Player. Every edit saves at once, and ⌘Z undoes it.

Behavior tabs (ADR-0304): double-click a brain (a Behavior `.graph.ron`, or a `.bt.ron`) to open it as a tree that reads left to right and arranges itself. Conditions and limits sit on top of the step they guard; numbers are the order, the same as in `ai.history`. Fold a branch with the button on its card; find a step by its name, words or note. Steps linked to nothing are listed below the tree. Click a card for its settings and note. A `.bt.ron` opens to look at: `ai.convert` makes a graph of it. **Edit as graph** opens a graph's nodes in the Graph panel.

Editing a brain (23b.2): File ▸ New Behavior… makes an empty one, and Convert makes a graph from a `.bt.ron`. Click a step in the list to add it by the picked card, or drag it to its place. Drag a card, or press ⌥↑/⌥↓, to change its order or parent; ⌘C, ⌘X, ⌘V and Delete take the whole branch. The side panel edits settings, names and notes. Each gesture is one `graph.apply` (`src/behavior/edit.ts` works out its edits), so ⌘Z takes back one gesture. Apply hands the brain to the actors in play (`ai.apply`); while play is recorded it asks first.

Profiles and position queries (23b.3): double-click a `.profile.ron` or a `.query.ron` to open its form; ⌥ and a double-click opens the text. In a profile, the tabs across the top are the profile and its variants. Every setting shows the value an actor really gets: bright when it is set here, dim when it is the engine's default or comes from the profile. Reset takes a setting out again, and “Open its brain” opens the tree. In a query, “Try it” asks for an actor in play and draws every point from above. Edits go through `ai.file_edit`, which leaves the file's comments and layout alone.

What a brain remembers is in the side panel when no step is picked. Click a name to rename it: the dialog lists every file that will change, and the scripts and scenes to check by hand (`ai.key_rename`). A step under “Pick what scores best” shows its factors, each with its curve: pick a shape, type its numbers, or drag the points. The engine draws every curve (`ai.curve_sample`).

Watching an actor think (23b.4): while the game plays, click an actor in the picture and press “Watch … think” in the Inspector, or open its brain and pick the actor in the bar over the tree. The running branch is green, and the side panel shows what the actor knows and what it did lately, with reasons. Where a step picks by score, each option shows its last score. “‹ Back” pauses play and goes through the last minute moment by moment; the game's picture stays where it paused. The tab asks only for the actor it watches (`ai.history`), at most ten times a second, and only while it shows. The viewport's View menu draws the five AI layers.

Code tabs: double-click a text file in the FileSystem dock (a script, `concordia.toml`, a shader, any `.ron`; hold ⌥ to open a scene or graph as text). ⌘S saves, ⌘Z / ⇧⌘Z undo and redo the tab's typing, ⌘F finds and replaces, ⌥⌘G goes to a line, and ⌘W closes the tab (asking first if it has unsaved changes).

Material tabs (ADR-0385): double-click a `.material.ron` to open it with a rendered preview on the left and its settings on the right. Drag the preview to orbit and scroll to zoom; the bar beneath switches the shape (sphere, cube, plane), the lighting (studio, outdoor, night) and the background (sky, dark, checker). A setting previews while it moves and saves when let go: one ⌘Z undoes it. Drop an image from the FileSystem dock on a texture slot, or click the file button beside it to choose one (the system file picker, opened in the project folder; in a browser, a list of the project's images). **Edit in Graph** opens the material's layers as a node graph: add Layer, Stack, Blend and Coverage cards from the palette, wire them into the Output, and select a card to change it. A card not wired in yet isn't saved (the bar says why); Tidy lays the cards out again.

See `AGENTS.md` and `docs/design/editor-ux.md`.
