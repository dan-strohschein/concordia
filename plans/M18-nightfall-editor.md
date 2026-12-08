# M18: Nightfall, the editor's look and workspace
Status: **Done** (gate passed; every step re-blessed by the author 2026-12-06). 18.0 approved by the author 2026-12-05 (#409); 18.1 merged (#410); 18.2 merged (#411); 18.3–18.5b merged (#413–#416); 18.6 merged (#418); 18.7 merged (#419); 18.8 merged (#423); 18.9 merged (#424); 18.10 merged (#426); 18.9 and 18.10 re-blessed by the author 2026-12-06 (gate item 6) · Depends on: M1 (editor v1, ADR-0048/0049), M3 (Studio panel, Team Questions, Agent Activity), M4 (the Graph panel, 4.11), M8 (Fracture and Garment paint panels) · Detail level: **Refined (18.0, approved 2026-12-05); every step ready to execute** · Estimated effort: ~2–3 weeks (range 1.5–4), author plus agents

> Added on 2026-12-05 by the author's decision. Runs before M14, which stays the last milestone. It is the "dedicated pass" that `docs/design/editor-ux.md` deferred the editor's look to.

## Goal & context
The editor works, but it looks like a placeholder: every colour is a hex literal typed into a component's inline style (about 80 of them across 30 components), there is no stylesheet, no icon set, system fonts, and no hover or focus states beyond the browser's. The author wants the editor to say, at first sight, that this is an AI-first engine: **a bridge console where you and a crew of agents build a game together.**

Two decisions, both from the author on 2026-12-05 and drawn in the author's theme lab, a design canvas outside the repo:
1. **The Nightfall identity** (ADR-0380): a deep navy hull, **ion cyan for what the human touches, synapse violet for what agents touch**, three signal colours (green live, amber attention, red fault), Chakra Petch / Inter / JetBrains Mono, Phosphor icons, four hover effects with distinct jobs, and quiet synthesized sounds, mostly for agent events.
2. **A tabbed viewport** (ADR-0381): the centre of the window is a tabbed workspace. The scene is always the first tab; every drag-and-drop editor (graphs and the task board now; materials and animation later) opens as its own full-size tab. The bottom panel and docks keep the non-visual tools.

It stays the same editor: an Engine API client with no editor-only logic (ADR-0047). M18 changes how it looks, sounds and where editors open; it adds no engine methods.

## Scope / Non-goals
**Scope**
- A theme layer: design tokens in one TypeScript module, applied as CSS variables, plus CSS Modules for hover, focus and pressed states.
- Bundled fonts and the Phosphor icon set; a licence check for the UI's npm dependencies (there is none today).
- Shared building blocks (`src/ui/`): button, icon button, tabs, dock header, field, role badge, menu, dialog.
- Viewport tabs: the tab model, the strip, the Graph editor and the Studio task board moved into tabs, and the native viewport hidden (and not grabbing input) while another tab shows.
- Sound: synthesized cues bound to engine events, per-viewer settings.
- Every existing screen restyled, one step per area, each reviewed by the author from screenshots.

**Non-goals**
- **Floating tabs** (a tab dragged out into its own window): the later backlog (author, 2026-12-05).
- A light theme or user-made themes. The tokens make one possible; none ships.
- Rearrangeable docks (still the backlog item from M1).
- New panels or features: anything that needs an engine method belongs to its own milestone.
- Restyling in-game UI (`concordia-ui`, `.theme.ron`): that is the game's look, not the editor's.

## Dependencies (what must already exist, from which milestone)
- M1: the shell (`editor/ui/src/shell`), native viewport slot (`viewport/native.ts`, `slot_rect` in `src-tauri`), Vitest and Playwright suites.
- M3 3.8: `studio/` (TaskBoard, Approvals, StudioStatus, Launcher, RoleBadge) and the roster's role colours (`studio.roster`'s `color`).
- M4 4.11: `graph/` (GraphPanel, GraphNode on `@xyflow/react`).
- M8 8.10c: `fracture/`, `garment/` and panel-owned viewport layers.

## Crates, modules & directories (created / touched)
- **Created:** `editor/ui/src/theme/` (tokens, contrast maths, `applyTheme`), `editor/ui/src/ui/` (building blocks, each with a `.module.css`), `editor/ui/src/icons/` (the one Phosphor wrapper and the engine-specific glyphs), `editor/ui/src/workspace/` (tab model and strip), `editor/ui/src/sound/` (cues, player, bindings, settings), `editor/ui/scripts/check-licenses.mjs`.
- **Touched:** every component under `editor/ui/src` (restyle), `shell/docks.ts` (Graph and the board leave the bottom panel), `shell/Editor.tsx`, `viewport/native.ts` and `Viewport.tsx` (visibility), `editor/src-tauri/src/main.rs` and `native/{mod,macos,linux}.rs`, `input.rs` (a `slot_visible` command), `editor/AGENTS.md`, `docs/design/editor-ux.md`, `.github/workflows/editor.yml` (licence step).
- No engine crate changes.

## Phases

### Phase 18.0: Refinement (this document)
- Objective: the plan, ADR-0380 and ADR-0381, `editor-ux.md` and `docs/design.md` updated, the backlog item for floating tabs.
- Done criteria: the author approves the PR.

### Phase 18.1: Theme foundation
- Objective: one place for every colour, size, font and motion value, enforced.
- Deliverables:
  - `theme/tokens.ts`: surfaces (void `#05070D`, hull `#0B1020`, deck `#111831`, rim `#1E2A4A`), text (starlight `#E6EEFF`, haze `#8FA0C4`, mute `#7385AB`, faint `#5B6A8E` disabled only), signals (ion `#3EE6FF`, synapse `#A78BFA`, pulse `#3DF5A6`, amber `#FFB547`, plasma `#FF4D6D`), the axis colours, type scale (12, 13 base, 15, 20, 28), radii, spacing, motion durations. Typed `as const`.
  - `theme/applyTheme.ts`: writes the tokens as CSS variables on the root at startup (`main.tsx`). The native shell keeps the transparent page ground (`isNative()`), so the hull colour goes on docks, never on the viewport slot.
  - Fonts: `@fontsource/chakra-petch`, `@fontsource/inter`, `@fontsource/jetbrains-mono` (OFL-1.1), imported once; no network at run time.
  - Icons: `@phosphor-icons/react` (MIT) behind `icons/Icon.tsx`, Light weight for tools, Duotone for agent things; components import the wrapper, never the package.
  - `scripts/check-licenses.mjs` (`pnpm licenses`): every production dependency's licence is on an allowlist (MIT, ISC, Apache-2.0, BSD-2/3-Clause, OFL-1.1, 0BSD); a CI step in `editor.yml`.
- Tests first:
  - `theme.test.ts::every_text_pair_meets_wcag_aa`: each declared text/surface pair has a contrast ratio of at least 4.5:1 (3:1 for the large-text pairs listed as such); `faint` is declared disabled-only and may not pair with body text.
  - `theme.test.ts::signals_differ_in_lightness_not_only_hue`: ion vs synapse, pulse vs plasma differ in relative luminance by a set margin (colour-blind safety).
  - `theme.test.ts::apply_theme_writes_every_token_as_a_variable`.
  - `no-raw-colours.test.ts::no_colour_literals_outside_the_theme`: scans `src/**/*.{ts,tsx,css}` (except `theme/` and `api/generated/`) for hex, `rgb(`, `hsl(` literals; fails naming file and line. It is marked `.todo` per area until that area's restyle step (18.5–18.9) turns it on, so the build stays green; the gate requires all areas on.
  - `licenses.test.ts::the_allowlist_rejects_a_gpl_package` (the checker's own logic on a fixture list).
- Done criteria: tests green; the app looks the same except for fonts and the page ground; `pnpm lint` clean.

### Phase 18.2: Building blocks
- Objective: the small set of controls every screen is rebuilt from, with the four hover effects.
- Deliverables (`src/ui/`): `Button` (variants: plain, primary with the scan sweep, danger), `IconButton` (needs an `aria-label` by type), `Tabs`, `DockHeader` (title, icon, badge slot), `Field` (text and number, the existing draft/commit behaviour from `inspector/fields.tsx` moved here rather than duplicated), `Badge` (role badge: the roster colour at low alpha; `studio/RoleBadge.tsx` becomes a use of it), `Menu` (the existing `popup` look from `shell/MenuBar.tsx` moves here; MenuBar and EntityMenu use it), `Dialog` (from `files/dialogs.tsx`'s shared frame).
  - Hover effects, each with one job: **ion edge** (every control), **target lock** corner brackets (selectable things: entities, assets, cards, nodes), **scan sweep** (primary actions only), **synapse glow** (anything an agent made, owns or touches now). Focus is a solid 2 px ion ring, never a glow.
- Tests first:
  - `ui.test.tsx::icon_button_requires_a_label` (type-level, plus a runtime check in dev).
  - `ui.test.tsx::focus_ring_shows_on_keyboard_focus_only` (`:focus-visible` class applied).
  - `ui.test.tsx::agent_owned_controls_carry_the_synapse_state` (`data-agent` → class).
  - `ui.test.tsx::motion_stops_under_reduced_motion` (the module's reduce-motion rule exists for each animated class; checked from the CSS module text).
  - `ui.test.tsx::menu_keeps_escape_and_outside_click` (existing MenuBar behaviour preserved through the move).
- Done criteria: MenuBar, EntityMenu, RoleBadge and the dialogs use the blocks with their existing tests green; no new duplicate of a moved behaviour.

### Phase 18.3: Viewport tabs
- Objective: ADR-0381's workspace.
- Deliverables:
  - `workspace/tabs.ts`, a pure model: `Tab = { kind: "scene" } | { kind: "graph"; path } | { kind: "board" }`; `open` (focuses an existing tab for the same kind and path instead of opening a second), `close` (the scene tab can't close; closing the active tab activates its left neighbour), `activate`, `reorder`.
  - `workspace/WorkspaceTabs.tsx`: the strip (icon, name, agent-presence dot when an agent is editing that document, close button, + menu of the openable editors) and the tab body.
  - The Graph editor opens from FileSystem's double-click on a `.graph.ron` (today it switches the bottom panel); the task board opens from a Studio menu entry and the Studio panel. `docks.ts` drops `Graph` from the bottom panel; the Studio panel keeps Approvals, Status and Claude Code. `docks.test.ts::the_bottom_panel_grows_for_the_studio_board` is changed deliberately, since the board and graph no longer live there (ADR-0381).
  - Native viewport visibility: a `slot_visible(visible: bool)` shell command. macOS hides the `NSView` and the shell's native input stops grabbing the slot; Linux unmaps the X11 child window (it sits above the webview, so it would cover the tab). The page stops calling `viewport.present` while the scene tab is hidden; in browser mode the streamed screenshots stop too.
- Tests first:
  - `tabs.test.ts::opening_the_same_graph_twice_focuses_one_tab`, `::the_scene_tab_cannot_close`, `::closing_the_active_tab_activates_its_left_neighbour`, `::reorder_keeps_the_scene_first`.
  - `workspace.test.tsx::switching_away_from_the_scene_hides_the_native_view_and_stops_presenting` (fake shell and session).
  - `workspace.test.tsx::an_agent_edit_marks_its_documents_tab` (an `edit` event by an `agent:*` actor on the graph's path shows the dot).
  - `src-tauri`: `native::tests::slot_visible_false_stops_native_input_in_the_slot` (input routing state, no GPU).
  - e2e `graph.spec.ts` and `studio.spec.ts` updated: double-clicking a graph opens a tab; dragging a card on the board still calls `task.update`.
- Done criteria: unit and e2e green; on the Mac the native view hides and shows with no stale frame (checked by the author on the M3 Pro); Linux covered by the Vulkan CI job's e2e.

### Phase 18.4: Sound
- Objective: quiet, synthesized cues, mostly for the crew.
- Deliverables (`src/sound/`): `cues.ts` (each cue as data: oscillator type, frequencies, envelope, as in the theme lab), `player.ts` (one `AudioContext` created on the first user gesture; master volume), `bindings.ts` (engine events → cues: agent joined or task done, escalation, an agent commit (at most one cue per 2 s), sim play and stop, a refused call; click and hover only from the building blocks), `settings.ts` (per-viewer, in `localStorage` like the launcher's terminal choice: master on/off, volume, interface ticks on/off), and an Editor menu entry for them.
- Defaults: agent, escalation, commit, run, confirm and refused cues on; click and hover ticks off.
- Tests first (fake `AudioContext`):
  - `sound.test.ts::nothing_plays_before_the_first_user_gesture`.
  - `sound.test.ts::interface_ticks_are_off_by_default`.
  - `sound.test.ts::agent_commits_are_rate_limited` (ten edits in a second → one cue).
  - `sound.test.ts::muted_settings_play_nothing_and_persist`.
  - `sound.test.ts::escalation_plays_even_while_commits_are_limited`.
- Done criteria: tests green; the author hears each cue in the shell and approves the levels.

### Phases 18.5–18.9: Screen by screen
Each step restyles one area with the building blocks and tokens, turns on `no_colour_literals_outside_the_theme` for its files, keeps every existing unit and e2e test green, and ends with **screenshots posted to the theme lab canvas for the author's approval before merge** (Playwright's `capture` helper writes them to `target/m18/<step>/`; they are review images, not goldens, because font rendering differs across machines).

| Step | Area | Components |
|---|---|---|
| 18.5 | Window frame | `shell/Editor.tsx`, `MenuBar`, the run toolbar (with a clear "playing" state: the pulse colour and a live strip, as `editor-ux.md` asked), `useSceneMenu` dialogs, `EngineLost`, the title bar's agent-presence chip and escalation count |
| 18.6 | Left docks | `outliner/Outliner.tsx` (target lock, agent dots on entities an agent touched recently), `EntityMenu`, `files/FileSystem.tsx` |
| 18.7 | Viewport overlays | `viewport/Viewport.tsx` toolbar and View menu, `RenderStatsReadout`, the agent cursor label (from `edit` events with a position, when the event carries one; otherwise none) |
| 18.8 | Right docks | `inspector/*` (axis-coloured fields), `fracture/FracturePanel.tsx`, `garment/GarmentPaint.tsx`, `activity/Activity.tsx`, `questions/TeamQuestions.tsx` |
| 18.9 | Bottom panel and tab editors | `output/Output.tsx`, `studio/{Approvals,StudioStatus,Launcher,StudioPanel}`, `graph/{GraphPanel,GraphNode}` and `studio/TaskBoard.tsx` in their tabs |

### Phase 18.10: Gate assembly and docs
- The `just gate M18` recipe and `editor/ui/tests/e2e/m18.spec.ts`.
- `editor/AGENTS.md` (theme rules: no colour literals, which hover effect means what, references), `editor/README.md`, `editor-ux.md`'s "Look and feel" section rewritten from "for now" to the shipped rules.

### After the gate: project management (2026-12-07, the author's request; ADR-0382)
Found while the author tried the editor by hand (PR #449 fixed the tab strip, Open Scene's Browse… and a tab per scene). Each step is its own PR, test-first.
- **18.11: Close Scene and the project's name.** `scene.close` (event `closed`) and `project.info` in the Engine API; Scene → Close Scene closes the tab (the neighbour opens, or "No scene open"); the Scene dock reads `Scene :: <project>`. Tests: the engine methods (unit), the tab model and menu (UI unit), an e2e that closes a scene. **Done** (#450).
- **18.12: Loading first, then the engine.** The editor window opens at once on a loading screen and starts its engine in the background, then the page connects; `--project` becomes optional. Tests: the shell starts without a project; the page shows loading until the engine is ready. **Done** (#451): `startup::HostSlot` and `engine_status`; the smoke test covers the new start order. `--project` became optional in 18.13, with the start screen.
- **18.13: The start screen and switching projects.** Project → Open Project… (folder picker), recent projects, Close Project; the start screen; switching asks to save, shows a loading dialog and relaunches the editor on the new project. Tests: recent projects (unit), the relaunch arguments (Rust unit), the start screen (UI unit and e2e). **Done**: `projects.rs` (`pick_project`, `switch_project`; the new editor waits for the old one's process to exit before starting its engine), `StartScreen`, `useProjectMenu`. The start screen's e2e is replaced by UI unit tests: Playwright runs the page in a browser, where there is no shell to relaunch. After the author's hand test (a new window showed only its title bar until the page painted): the window's own background is the theme's `void`, and the first paint is a plain-HTML loading screen (`theme/staticLoading.ts`, added by the build).
- **18.14: New, Save and Save As for projects.** New Project… (`concordia new`), Save Project (every unsaved document), Save Project As… (copy without `.concordia` or `.git`, then open the copy). Tests: the copy rules (Rust unit), the menu (UI unit).
- **Then:** a scene picked from another project (the author decides; recommended: open that scene's project).

### After the gate: viewport navigation and editor settings (2026-12-07, the author's request; ADR-0383)
Zoom was far too sensitive (one whole step per scroll event, and a trackpad sends dozens), and the author could not find pan or orbit. Each step is its own PR, test-first.
- **18.15: Editor settings and proportional zoom.** Editor → Settings… (zoom, orbit and pan sensitivity, invert zoom), kept per user; zoom follows the scroll distance in the page and the native input; the shell gets the settings over IPC; Help → Viewport Controls. Tests: the settings store and dialog, the zoom and drag scaling (UI unit), the native scaling (Rust unit). **Done:** `viewport/navSettings.ts`, `useNavSettings`, `EditorSettings`, `ViewportControls`; native `NavSettings` with precise (trackpad) and line (wheel) scroll deltas; e2e `navigation-settings.spec.ts`. The old native test `the_wheel_zooms_one_step_per_event_in_the_viewport` was replaced on purpose by `zoom_follows_the_scroll_distance`.
- **18.16: Trackpad.** A two-finger swipe pans (a setting: pan, zoom or orbit), pinch zooms: native Magnify and precise-delta scrolls on macOS, WebKit gesture events and Ctrl+wheel in the page. Tests: the gesture mapping (Rust and UI unit). **Done:** native `Swipe` and `Input::Magnify`; page `wheelMove` and `pinchZoom` through non-passive wheel and WebKit gesture listeners; e2e `a_trackpad_swipe_and_a_pinch_move_the_camera_not_the_page`. Browsers don't say whether a wheel event came from a trackpad, so the page guesses (fractional or sideways pixel deltas); the macOS shell knows.
- **18.17: Fly.** Right-drag looks from the camera, W/A/S/D/Q/E move, Shift faster, fly speed setting; `viewport.navigate` gains `look` and `fly`. Tests: the camera math (Rust unit), the key loop (UI unit), the method contract. **Done:** `OrbitCamera::look` and `fly`, `viewport.navigate`'s `look` and `fly`; page `FlyKeys`, `useFly`, fly speed (0.5–50 m/s) in Editor → Settings…; e2e `right_drag_looks_and_w_flies_without_changing_the_tool`.

## Milestone gate
`just gate M18` (it runs `just editor-test`, then `pnpm e2e` with `tests/e2e/m18.spec.ts`) asserts:
1. `no_colour_literals_outside_the_theme` is on for every area (no `.todo` left).
2. `every_text_pair_meets_wcag_aa` and `signals_differ_in_lightness_not_only_hue` pass.
3. The licence check passes on the lockfile.
4. `m18.spec.ts`: from a fresh editor against a headless engine, double-clicking a `.graph.ron` opens a graph tab; switching back to the scene tab shows a new viewport frame; closing the graph tab returns to the scene; an agent's (`agent:test`) edit on that graph while it is open shows the tab's agent dot; a card moved on the board tab calls `task.update`.
5. Every existing editor unit and e2e test passes.
6. The author has approved every step's screenshots (recorded in this plan's As built).

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| A big restyle breaks the e2e suite, which finds things by role and label | Keep every `aria-label` and role; the building blocks take them as required props |
| Hiding the native view leaves a stale frame or input grab | `slot_visible` is one command for both; a shell test for the input state; the author checks on the M3 Pro |
| The Linux X11 child window covers the tab body | It is unmapped while hidden (above-the-webview is the reason) |
| Glow and blur cost GPU time next to the viewport | No `backdrop-filter` (it can't blur the native layer anyway); glows are static shadows; only one animation (the presence pulse), off under reduced motion |
| Sound annoys | Interface ticks off by default; agent commits rate-limited; one mute |
| New npm dependencies bring unvetted licences | 18.1's licence check runs in CI from then on |

## Open questions
- None blocking. The theme lab's tweaks (accent shades, sound levels) may move during 18.5–18.9 reviews; tokens make that a one-line change.

### After the gate: code tabs (2026-12-07, the author's request; ADR-0384)
A small VS Code in the editor: open a project's code and text files in a central tab, with syntax highlighting, Save, Undo, Redo and Close, for every language the engine supports. The author chose VS Code-style undo (per file) and asked for Build & Reload. From here on the author dropped test-first: build each step, then add the tests worth having.
- **18.18: `file.read` / `file.write`.** Text files inside the project (not hidden or build folders, at most 2 MB); a write is refused (`saved: false`) when the file changed on disk since its version, unless forced; undoable with a scene open, straight to disk without one; editor-only. **Done:** `methods/file.rs`, `tests/file_methods.rs`.
- **18.19: The code tab.** CodeMirror 6; open from the FileSystem dock; per-tab text and undo, ● when unsaved; ⌘S, ⌘Z, ⇧⌘Z and ⌘W go to the focused code tab; closing unsaved asks; Rust, TOML, JSON and Markdown highlighting. **Done:** `code/` (`CodePanel`, `CodeDocuments`, `useCodeGuard`, `languages`, `theme`), lazily loaded; FileSystem double-click (⌥ for scenes and graphs as text); the Edit menu follows the code tab (Save, Save All Files, Close); `ui/typing.ts` keeps window shortcuts out of typing; tab ● for unsaved; e2e `code.spec.ts`, unit `code.test.tsx`. Go to line is CodeMirror's ⌥⌘G (not ⌘L).
- **18.20: Every engine language.** C/C++, TypeScript (AssemblyScript), Go, Swift, Zig, plus our own RON, Slang and WIT highlighting; one extension table shared with the engine's list. **Done:** `@codemirror/lang-cpp`, `lang-javascript`, `lang-yaml` (with Markdown frontmatter), legacy Go, Swift, TOML and WAT; `code/grammars/` (`wordsLanguage`: RON, Slang, WIT, Zig); unit `code-grammars.test.ts`; long lines scroll inside the tab (the workspace grid's column is `minmax(0, 1fr)`; e2e `long_lines_scroll_inside_the_code_tab_and_never_push_the_docks`).
- **18.21: Agents and the disk.** A clean tab reloads when its file changes on disk; an unsaved one asks; code settings (font size, tabs, wrap); Save Project saves code tabs. **Done:** the `file` event topic (`paths`, from the project's file watcher via `AssetDb::poll_changed_files`); `code/sync.ts` (`onDiskChange`), the tab's "changed on disk" banner (Reload / Keep mine); `code/codeSettings.ts` (text size, tab size, spaces, word wrap, whitespace) in Editor → Settings…; Help → Code Editor Keys (`KeysDialog` shared with Viewport Controls); tests `file_events.rs`, `code-sync.test.ts`, two more in `code.spec.ts`. The watcher can't say who changed a file, so the banner doesn't name an agent. Save Project waits for 18.14, which should call `CodeDocuments.saveAll`.
- **18.22: Build & Reload.** `script.build` builds a script module with the user's toolchain, shows compiler errors in the tab and reloads the module. **Done:** `script.build` and `script.modules` (editor only; `concordia-scripting` `build.rs`, `build_api.rs`); cargo runs on a worker thread into `.concordia/build`, and the scripts module's `poll` copies, reloads and publishes the `build` topic; a module's `source` may be its crate or its `src/` (the crate is the nearest `Cargo.toml` above); the m2 and m11 examples' WASM modules gained a `source`. Page: `code/build.ts`, a Build & Reload bar (⌘B saves first) with the error list (click to jump; another file opens its tab), lint underlines via `@codemirror/lint`; tests `tests/build.rs`, `code-build.test.ts`, e2e `code-build.spec.ts`.


### After the gate: the material editor (ADR-0385, the author's decisions 2026-12-07)
Double-clicking a material opens it in a central tab: a lit preview on the left (drag to orbit; shape, lighting and background switches), every setting on the right, live while dragging, and one undo step per finished change. **Edit in Graph** opens the material's layers as a node graph, and the per-pixel shader graph follows straight after (not a later milestone). Build first, tests at the end of each step.
- **18.23: `material.preview` and `material.edit`.** A preview world of its own (the render thread's third scene slot) with studio, outdoor and night presets and sky, dark and checker backgrounds; an undoable material save. **Done:** `concordia-render` `preview.rs` (sky maps computed in code, drafts shipped by content hash through `assets::Layered`), `module.rs` `shipped_update`; `concordia-assets` `MaterialEdit`; tests `tests/material_preview.rs` and `material_api.rs`. Node positions are not stored (auto layout), so `Material` keeps its format. The tech-artist role doesn't get the tools yet (its 50k-token budget).
- **18.24: The material tab.** Preview and settings side by side; live drafts, one `material.edit` per finished change. **Done:** `material/` (`MaterialEditor`, `MaterialPreview` through a `FrameQueue`: quick one-frame drafts while moving, a settled frame 180 ms after; `MaterialSettings`: Surface, then the chosen layer's fields in sections; `LiveField`: sliders for short ranges, colour swatches, texture slots that take an image dropped from the FileSystem dock, falling back to the Inspector's editors), the `material:<path>` tab, FileSystem double-click; a burst of arrow keys is one change (saved 400 ms after the last); tests `material-editor.test.tsx`, e2e `material-tab.spec.ts`. The Edit in Graph button comes with its tab in 18.25.
- **18.25: The layer graph tab.** Layers, Stack, Blend, Coverage and the output as a node graph in the #461 look. **Done:** Edit in Graph on the material tab opens `material-graph:<path>`; `material/graphModel.ts` (cards and wires from `Material.nodes`, add, connect, unplug, remove and rename as pure edits, loops refused, `problem` with the engine's rules, auto layout from the output leftwards), `MaterialCard` (a layer's swatch and finish, a blend's mix), `MaterialGraph` (palette, `layer` pins and wires, a side panel with a small preview and the selected card's settings, Tidy). A finished change saves with one `material.edit`; an unfinished one (a card not wired in) stays a draft with the reason, and the preview keeps the saved material. Cards keep their places for the session (positions are not stored). Both material tabs re-read on every `edit` event, since edit events don't name files and an unimported file has no asset event. Tests `material-graph.test.tsx`, e2e `material-graph.spec.ts`.
- **18.26: Docs and screenshots** for the editor and the layer graph. **Done:** `editor/README.md` (material tabs), ADR-0385 (the graph's drafts and re-reads); screenshots posted for the author.
- **18.30: File → Import… and Export….** A File menu first in the bar. **Done:** `import/` (`ImportDialog`: Godot, Unreal and a greyed-out Unity; Browse… opens the shell's `pick_import_source`, which takes only `project.godot` or `bundle.json` and answers the folder; a dry run with `import.scan`; Import runs `import.run` as one undoable step and names the report), `shell/useFileMenu.tsx` (Export… shows "Coming soon"); disabled primary buttons no longer look enabled (`blocks.css`); tests `import.test.tsx`, `import_picker.rs`, e2e `import.spec.ts` (the Godot sample and the Unreal sample bundle import, one Undo takes it back, a folder without `bundle.json` is refused).
- **18.27–18.29: The shader graph** (ADR-0386): expression nodes driving a layer's inputs, Slang code generation, nodes in the graph tab, docs and the gate.
  - **18.27a: Format, library, checker, CPU evaluator.** **Done:** new crate `concordia-material-graph` (`ShaderGraph`, 83 ops in 12 families with CPU `eval` and Slang templates, `ShaderProgram` with literals as slots and a value-free `shape()`, `eval` as the oracle, integer-hash noise); `Material.shader` (left out of text when absent; material importer v4), `Material::shader_targets`, validation errors at `shader.nodes.<n>.<pin>` / `shader.drives.<target>`; `MaterialProgram::driven` applies drives after textures; `fit_budget` never merges a driven node; `material.list_nodes`. Tests in the crate, `concordia-assets/tests/material_shader.rs`, `concordia-material/tests/driven.rs`.
  - **18.27b: Slang codegen and the renderer.** **Done:** `emit_slang` writes one generic `shader_run` over `shader_lib.slang` (helpers prefixed `sg_`), literals read as slots so values never recompile; `ProgramShape` gains the graph (its file named by the code's hash, written under `<ddc>/material-shaders`) and `SHAPE_SHADER` / drive-table defines; `forward.slang` runs the graph per fragment after the mask test (a local run inside the mask test, no static written before `discard`) and applies drives in `load_closure` (factors, emission, occlusion, tangent normals) and in `run` (mix, coverage), as `MaterialProgram::driven` does on the CPU. Material rows gain a shader section (per closure raw emission and strength, texture indices, slots). Time is the world's `SimClock` (`RenderWorld::time` → the frame's `temporal.w`, carried beside render-thread deltas); the object random is `object_random(entity)` in the instance's `motion.w`. The CPU path tracer evaluates drives per hit (time, random, shader textures; driven normals and occlusion untraced, like their maps); the GPU tracer refused shader-graph scenes and `render` sent them to the CPU (GPU drives: done in 18.27c below). Prepass and shadow passes stay undriven (follow-up, ADR-0386; done in 18.27c below). Tests: `emit.rs` (every op compiles for Metal and SPIR-V, GPU = CPU per op), `materials.rs` `shader_graph_drives_match_the_cpu` (and a changed value compiles nothing), `shape.rs` drive mapping, pathtrace `textures.rs` time × texture.
    - **18.27c: Shader graphs in the prepass and shadow passes.** **Done:** every pass that runs a material's mask or tint runs the graph (`run_shader_at`) with a drive table cut to what it reads (`shape::PassDrives`): `Mask` (alpha, mix, coverage) in the cut-out casters (CSM, VSM pages) and the depth prepass's masked draws, `Tint` (plus metallic, transmittance) in the blended casters' layers, `Normals` (plus normal, roughness) in the prepass's normals target; colour, finish and emission are never run there. No graph, or no drive a pass reads: the base shaders (unshaped SPIR-V byte-identical). Casters whose pass drives read the time or camera (`ShaderProgram::per_frame`) redraw every frame (CSM reuse key, VSM dynamic). The VSM depth-only prepass now cuts every masked M1 draw (texture masks too), so the HZB and page marking see the holes. Tests: `translucent_shadows.rs` `shader_graph_cutouts_shadow_their_holes`, `a_time_driven_cutout_moves_its_shadow`, `driven_glass_tints_its_shadow_like_its_factors`; `prepass.rs` `the_prepass_agrees_with_forward_on_a_graph_masked_surface`, `the_depth_prepass_leaves_holes_where_forward_discards`; `shape.rs` pass tables, base shaders without drives, per-frame, Metal and SPIR-V for every pass variant; graph `check.rs` `per_frame`.
    - **18.27c: Shader graphs on the GPU path tracer.** **Done:** the GPU kernel evaluates drives per hit like the CPU (time in the header, the object random in the instance rows, shader textures and slots from the material's shader rows); a scene's distinct graphs (by code hash) are `#include`d into one dispatcher, `pt_graphs.slang` (`run_graph`: one `case` per graph), compiled with `PT_GRAPHS` once per set of graphs per tracer; drive targets are a data table (`concordia_material::rows::drive_uses`, shared with the renderer's `shape.rs`), and the factor update is `material.slang`'s `drive_factor` (shared with `forward.slang`), so a changed literal compiles nothing. `render` no longer falls back to the CPU; `GpuTracer::new` / `Backend::auto` take an `Arc<dyn ShaderCompiler>`. Tests: pathtrace `textures.rs` `gpu_and_cpu_agree_on_shader_graphs`, `render_traces_shader_graphs_on_the_gpu_backend`, `a_changed_literal_compiles_nothing_new`; `gpu.rs` graph sharing and Metal/SPIR-V compiles; `rows.rs` drive uses and the shader section. The slow texture tests were the driver compiling the kernel (~30 s per process when NVIDIA's shader disk cache misses), not sampling.

## ADRs to write (block 0380–0399)
- **0380** The editor's visual identity: Nightfall (tokens, two crews' colours, type, icons, hover jobs, sound). Amends ADR-0004's and `editor-ux.md`'s "basic look for now".
- **0381** The tabbed viewport: drag-and-drop editors open as viewport tabs; the native viewport hides while another tab shows. Amends the default layout in `editor-ux.md`.

## Effort estimate
| Step | Estimate |
|---|---|
| 18.0 Refinement | 0.5 day |
| 18.1 Theme foundation | 1–2 days |
| 18.2 Building blocks | 2–3 days |
| 18.3 Viewport tabs (with the shell work) | 3–4 days |
| 18.4 Sound | 1–2 days |
| 18.5–18.9 Screens (with review rounds) | 5–8 days |
| 18.10 Gate and docs | 1 day |

## As built
### 18.1 Theme foundation
- `src/theme/`: `tokens.ts` (colours, the axis map, declared text and distinct pairs, font stacks, size, radius, space, motion), `contrast.ts` (WCAG relative luminance and ratio), `applyTheme.ts` (`--c-*`, `--font-*`, `--size-*`, `--radius-*`, `--space-*`, `--motion-*` on the document element, plus `color-scheme: dark`), `literals.ts` (the colour-literal finder), `fonts.ts`.
- `src/icons/Icon.tsx`: 21 glyphs, each imported from its own Phosphor module (`@phosphor-icons/react/dist/csr/<Name>`), so the bundle carries only those.
- **Finding:** the lab's Z axis in ion cyan failed `signals_differ_in_lightness_not_only_hue` against the pulse-green Y axis (ratio 1.07). Z is now `cobalt #4D8DFF` (Y vs Z 2.3:1); ADR-0380 is amended.
- The licence check runs at the end of `pnpm lint`, so CI's lint step and `just editor-test` both run it; no separate workflow step was needed. `tsconfig.json` gained `allowJs` so tests import `scripts/licenses.mjs`.
- `no_colour_literals_outside_the_theme` is on for `theme`, `icons`, `bench` and `engine`; the other 13 areas are `todo` until their restyle step. `every_area_is_listed` fails if a new folder or top-level file appears without an entry.
- Visible change: the editor's text is Inter (`var(--font-ui)`); nothing else moved.
- Tests: 22 new (`theme`, `no-raw-colours`, `licenses`, `icons`); 170 pass, 13 todo. Mutating `mute` darker and `cobalt` to cyan each failed the matching test.

### 18.2 Building blocks
- `src/ui/`: `Button`, `IconButton` (the label is a required prop: name and tooltip), `Tabs` (arrow keys, per-tab close button, presence dot), `DockHeader`, `DraftField`, `Badge`, `Dialog` (a form when given `onSubmit`), `Menu` (`MenuList`, `useDismiss`, the menu types), and `styles.ts`, which loads `blocks.css` (resting looks) and `effects.css` (hover, focus, presence).
- **Deviation from the plan:** effects are driven by data attributes (`data-effect="edge lock sweep glow"`, `data-agent="true"`, `data-presence`) in one global stylesheet, not CSS Modules. Tests can assert the attribute contract (Vitest doesn't process CSS-module class names by default), agents reading the DOM see what an element means, and one element can combine effects.
- **Moved, not copied:** `MenuList`, `useDismiss` and the `Menu` types left `shell/MenuBar.tsx` (which re-exports the types); `EntityMenu` uses them from `ui/Menu`. The Inspector's `DraftInput` became `ui/Field`'s `DraftField`. `RoleBadge` is a `Badge`. `UnsavedDialog` and `PathDialog` are `Dialog`s with `Button`s (Save and the path prompt's confirm are primary; Don't Save is danger).
- **Test changed deliberately:** `studio.test.tsx::command_log_shows_actor_badge_for_agent_entries` asserted the badge's inline `borderColor`. The badge still carries the roster colour, now as `--badge` (it tints border, ground and text), so the assertion reads that variable instead; the behaviour checked is the same.
- The `ui` area's colour-literal check is on. Tests: 14 new in `ui.test.tsx`; 185 pass, 13 todo. Mutations of the primary button's effect and of the reduced-motion block each failed their test.

### 18.3 Viewport tabs
- `src/workspace/`: `tabs.ts` (the pure model: `openTab`, `activateTab`, `closeTab`, `moveTab`, `tabId`), `presence.ts` (pure presence rules), `usePresence.ts` (which tabs show the dot now; fades after 8 s), `WorkspaceTabs.tsx` (the strip, on `ui/Tabs`) and `Workspace.tsx` (strip plus bodies). Graph tabs stay mounted while hidden, so each keeps its view and still notices agent edits; the board mounts only while shown.
- Shell: `Navigator::set_visible` (hidden passes every event through and drops a drag in progress), `native::set_visible` on macOS (`NSView.setHidden`) and Linux (unmap the X11 child), and the `slot_visible` command. The Rust tests are `tests/input.rs::a_hidden_viewport_passes_every_event_through` and `::hiding_the_viewport_drops_a_drag_in_progress` (the plan's `native::tests::slot_visible_false_stops_native_input_in_the_slot`, under the name the input module's tests use).
- `Viewport` takes `active`: while false it neither presents nor streams screenshots, ignores the 0 × 0 size a hidden tab measures, and tells the shell to hide the native view. The default `layers` is now one shared empty array; a fresh `[]` each render re-ran the overlays effect in a loop once a test rendered the real `Viewport`.
- **Presence, as built:** the scene tab lights on an agent's `edit` that touched entities; the board tab while an agent has a task `in_progress`. An `edit` event doesn't name the graph file it changed, so a graph tab lights when its panel re-reads after an agent's edit and the graph differs from the last read (`GraphPanel`'s `onAgentEdit`).
- **Deviations:** the strip's "+" menu, the Studio menu entry and drag-to-reorder tabs move to 18.5 with the window frame and its menu bar (the model's `moveTab` is in and tested). The board opens from a "Task board" button in the Studio panel. The scene tab's name comes from `scene.info`, which `useSceneMenu` already read for the window title.
- **Tests changed deliberately:** `docks.test.ts::the_bottom_panel_grows_for_the_studio_board` became `::the_bottom_panel_holds_output_and_the_studio_panel` (140 px, 220 px with the Studio panel; nothing grows for the board or graphs) plus `::graphs_are_not_a_dock`. `studio.test.tsx` renders the board beside the panel, as the editor now does. The e2e `studio.spec.ts` opens the board tab first, and `graph.spec.ts` checks the graph opens as a selected tab.
- The `workspace` area's colour-literal check is on; `StudioPanel` lost its inline `#3a3a3a` by moving to `ui/Tabs`. Tests: 22 new; 207 pass, 13 todo. Making `Viewport` ignore `active` failed both viewport tests.
- Locally the e2e specs time out on `capture.screenshot` against a stale debug `concordia` build (main fails the same way), so they're checked by CI's fresh build.

### 18.4 Sound
- `src/sound/`: `cues.ts` (the lab's nine cues as tone data; hover and click are the interface ticks), `settings.ts` (on, volume, ticks; `concordia.sound` in localStorage, malformed values fall back to the default and a volume outside 0–1 is refused), `player.ts` (one context, made on the first pointer or key press; volume scales each tone's peak), `bindings.ts` (events to cues), `context.ts` (`CueContext`, so the building blocks tick without importing the player), `useSound.ts` (the editor's wiring) and `menu.ts` (the Editor menu: Sound, Interface ticks, Volume low, medium or high).
- Event mapping as built: an agent's `edit` → commit (one per 2 s); `sim.play` and `sim.stop` → play and stop; a task moved to `in_progress` by an agent → agent; a task moved to `done`, or an approving `task_review` → confirm; `question_escalated` → escalate. The plan's "agent joined" is the agent cue on a claimed task, since the engine has no join event.
- Refused calls: `EditorSession.onRefused` fires when the engine rejects a call made as `human:local` (the crew's own actions), not for background reads or timeouts. `component.set` now goes through `EditorSession.call`, so it is covered too.
- `Button`, `IconButton` and `Tabs` play hover and click through `CueContext`; with ticks off by default the player drops them.
- The `sound` area's colour-literal check is on. Tests: 13 new in `sound.test.tsx`; 220 pass, 13 todo. Dropping the commit rate limit failed both rate tests; letting ticks through failed `interface_ticks_are_off_by_default`.
- The author approved the default levels for now (2026-12-05), to revisit later.


### 18.5 Window frame (screenshots approved by the author, 2026-12-05)
- `shell/TitleBar.tsx` (mark, menus, scene file, "N agents working" chip from `workingAgents`, the escalated-question count as a `Badge`, errors), `shell/RunToolbar.tsx` (icon buttons keeping their titles; `data-state="playing"` with the pulse-green Play and the `cn-live` strip), `shell/shell.css`. Dock titles are `DockHeader`s; the bottom panel uses `Tabs`; `EngineLost` and `main.tsx` use theme colours. The `shell` and `main.tsx` colour checks are on. `useSceneMenu` now also gives the scene's file name.
- Review images: `tests/e2e/m18-review.spec.ts` (only with `M18_REVIEW=1`) writes `target/m18/18.5/{editing,playing,editor-menu}.png`; posted on the theme lab canvas.
- **Finding, e2e fixture:** the first `capture.screenshot` (renderer pipelines) took 25 s in a debug build on the M3 Pro, past the client's 10 s timeout, so every local e2e test failed in setup (on `main` too). The fixture's warm-up now uses its own client with a 120 s timeout.
- **Finding, pre-existing:** `studio.spec.ts::approve_in_panel_moves_task_to_done_and_logs_human_actor` fails locally on `main` as on this branch: the engine's host exits during the approval and the page shows the engine-lost banner. Not caused by M18; to be looked at separately.


### 18.5b Tab extras (screenshots approved by the author, 2026-12-05)
- The items 18.3 deferred: `Tabs` takes `onMove` (closable tabs drag to reorder, or move with Ctrl+Shift+Left/Right; the scene stays first), `WorkspaceTabs` has a "+" button ("Open an editor") listing the openable editors, and team projects get a Studio menu with Task board. Tests: `ui.test.tsx::tabs_move_by_drag_and_by_keyboard`, `workspace.test.tsx::the_plus_menu_opens_editors_and_tabs_reorder`; 228 pass, 11 todo.


### 18.6 Left docks (blessed by the author 2026-12-05, with two changes)
- Outliner and FileSystem rows share a `cn-row` block (lock on hover; selection is an ion bar with a faint ion wash). Phosphor icons replace the emoji (new glyphs: prefab, image, lut, file, caret right and down); `Icon` now tags its output with `data-icon`. FileSystem's Import is a `Button`.
- Agent dots on entities: `useFading` (the fade timer, pulled out of `usePresence`, which now uses it) plus `agentEntities` mark each entity an agent's edit touched; its row shows the dot for 8 s. The dot is `aria-hidden`, in `Tabs` too: Playwright counted its `title` in the row's accessible name, which broke `files.spec.ts` lookups by exact name once agent-made entities carried the dot.
- `files` and `outliner` colour checks are on. Tests: 6 new (`left-docks.test.tsx`, `presence.test.ts::only_an_agents_edit_names_entities_for_the_dots`); 235 pass, 9 todo. Letting anyone's edit light the dot failed both dot tests. Local e2e: `files.spec.ts`, `scene-tree.spec.ts` and the studio board spec pass.
- **The author's changes:** (1) coloured icons: a `kind` token family (`--k-*`: folder, scene, model, material, image, graph, prefab, lut, file), kept apart from the crew and signal colours and at least 3:1 on void, hull and deck (`theme.test.ts::kind_colours_stand_out_on_every_dock_surface`, `::kind_colours_are_not_the_crew_or_signal_colours`); `Icon` takes `kind` and draws tinted icons at the regular weight so the colour reads. (2) Dock headers, left and right, are a raised strip: deck with a faint ion wash, an ion icon and an ion underline (`ui.test.tsx::dock_headers_sit_on_the_deck_surface`). ADR-0380 is amended. 239 pass, 9 todo.
- Not changed (pre-existing): choosing a file in FileSystem leaves the Outliner's entity selection highlighted, though the Inspector shows the file.


### 18.7 Viewport overlays (approved by the author 2026-12-05, with one change)
- The toolbar: the four tools are one `role="group"` ("Tools") of `Button`s with new icons (select, move, rotate, scale) and their key in the tooltip; the pressed one is ion with an underline. `RenderStatsReadout` is monospace and trims with an ellipsis.
- The View `<select>` became `ViewMenu` (its own file): a themed `MenuList` ("Viewport view") with ticks on grid, orthographic, the display mode and each debug layer; it scrolls past 70vh (40 display modes). `viewport-views.spec.ts` uses the menu.
- `ViewportHud` (its own file): a corner chip naming the projection (pulse "Playing" chip while the simulation runs) and a violet chip per agent editing the scene, fading with `useFading`. **Diverged from the plan:** `edit` events carry entities, never a position, so the agent label is a corner chip naming the actor, not a cursor in the scene.
- Found on the way: the window's centre column was `1fr` (min-content), so the wider toolbar pushed the right dock and the Stop/Step buttons off the window. It is now `minmax(0, 1fr)` (`docks.test.ts::the_centre_column_can_shrink_below_its_content`).
- `viewport` colour checks are on. Tests: 6 new (`viewport-hud.test.tsx`, the column test); 245 pass, 8 todo. Letting a human's edit name itself in the HUD fails the HUD test. Local e2e: `viewport-views.spec.ts`, `editor.spec.ts` (gizmo, pick, orbit, step) and `activity.spec.ts` pass.
- **The author's change:** the render stats moved out of the viewport toolbar into a new window **status bar** (`shell/StatusBar.tsx`, a `footer` named "Status bar" across the window's last grid row, 24 px), to free the toolbar for tools. `windowGrid` gained the row; `docks.test.ts::the_bottom_panel_holds_output_and_the_studio_panel` was updated deliberately for it. New: `viewport-hud.test.tsx::render_stats_are_in_the_status_bar_not_the_viewport_toolbar`, `::the_status_bar_shows_the_last_frames_cost`; 247 pass.
- **Pre-existing, not from M18:** `editor.spec.ts::agent_edit_appears_live_in_inspector` (500 ms budget) fails locally on `main` and on the commit before 18.6 too; the Inspector still shows the old value. Logged with the slow first frame for a separate look.


### 18.8 Right docks (approved by the author 2026-12-05, with one addition)
- Inspector: vector fields take the theme's axis colours (`axis` tokens: plasma, pulse, cobalt); component sections open on a `cn-section` strip (ion edge) with a themed remove `IconButton` look; material and rig file headers use icons (new glyph: rig) instead of emoji. Fracture and Garment paint titles are `cn-section` strips.
- Team Questions is a `cn-dock` with `DockHeader` and an amber `Badge` count; threads carry `data-status` (amber escalated, ion open); Answer is a primary `Button`; the banner is amber on the hull.
- One baseline in `blocks.css` themes native controls inside any dock (select, unclassed inputs and buttons, textarea; ion `accent-color` for checks, radios and sliders), so panels not yet built from blocks still match.
- The colour-literal finder no longer flags a colour built from data (`rgb(${…})`, the engine legend's colours in the garment brush): `no-raw-colours.test.ts::colour_literals_ignore_colours_built_from_data`.
- `activity`, `fracture`, `garment`, `inspector` and `questions` colour checks are on. Tests: 7 new (`right-docks.test.tsx`, the two section-strip tests, the literal test); 259 pass, 3 todo (18.9's areas). Reversing the axis colours fails the axis test. Local e2e: questions, inspector, material, fracture and activity specs pass.
- **The author's addition: agent docks as tabs.** `WorkspaceTab` gains `activity` and `questions` (`PanelKind`); `Workspace` renders them through a `panel(kind)` prop (the Editor passes `Activity` and the exported `Threads`). A pop-out `IconButton` (new glyph: popout) in each dock's header opens its tab, as do the "+" and Studio menus (Agent Activity always, Team Questions in team mode). The dock stays. ADR-0381 is amended. Tests: `tabs.test.ts::activity_and_questions_open_as_one_tab_each`, `workspace.test.tsx::agent_dock_tabs_are_named_like_their_docks_and_show_their_panel`, `right-docks.test.tsx::team_questions_opens_as_a_tab_from_its_header`, and e2e `activity.spec.ts::agent_activity_opens_as_a_tab_and_undoes_from_there` (an edit from before the tab opened is listed; Undo to here works from the tab). 262 pass.
- **Pre-existing, not from M18:** `garment-paint.spec.ts::paint_max_distance_and_play_the_painted_region_stays_skinned` fails locally on `main` too: after Play the cloth moves ~0.001 m in 20 s (needs 0.01), with frames at 500–1000 ms CPU. Logged with the slow-engine issues.


### 18.9 Bottom panel and tab editors (merged overnight on the author's standing approval; awaiting re-blessing)
- The author, leaving for the night: "assume that I bless and accept your changes, but … add them to the artifact so I can re-bless them tomorrow AM." 18.9 was merged on that basis; its board is on the theme lab canvas.
- New `ui/panels.css`: Output lines carry `data-level` (warn amber, error plasma); `cn-card` (deck, role-colour edge via `--card-edge`) for board cards and approvals; `cn-column` board lanes; the graph canvas takes the theme through xyflow's CSS variables; `cn-graph-node` with `data-state` (invalid plasma, ran pulse glow, idle rim) and a themed delete. Approve and Reject are `Button`s (primary, danger). Graph and board tab bodies are `cn-dock`, so the native-control baseline applies.
- Found on the way: graph nodes with an author badge grew past the 260 px an agent spaces them and overlapped. Nodes are now capped at 230 px with a wrapping title row. Long agent badges on board cards trim with an ellipsis; tree rows no longer select text on double-click.
- `graph`, `output` and `studio` colour checks are on: **every area is on; no `.todo` is left** (gate condition 1). Tests: 4 new; 269 pass. Making every node report "idle" fails the graph test. Local e2e: graph, files, studio board and the 18.9 review spec pass.
- **Pre-existing, not from M18:** `studio.spec.ts::approve_in_panel_moves_task_to_done_and_logs_human_actor` is intermittent on `main` (2 of 3 local runs fail): the engine process exits mid-test ("The engine has exited"). It also failed on this branch. Logged with the slow-engine issues.


### 18.10 Gate and docs (done overnight on the author's standing approval)
- `tests/e2e/m18.spec.ts::m18_graph_tabs_scene_redraw_agent_dot_and_board_move` covers gate item 4 end to end against a headless engine: a double-clicked `.graph.ron` opens a graph tab; back on the scene tab the viewport shows a new frame (the scene changed while it was hidden); an `agent:test` edit on the open graph puts the agent dot on its tab; closing the graph tab returns to the scene; a card dragged to in progress on the board tab updates the task as `human:local`. Making graph tabs ignore agent edits fails it at the dot. It finds the viewport image by alt text (role queries skip it while hidden) and allows 120 s for the slow local first frame.
- `no-raw-colours.test.ts::every_area_is_on` is gate item 1.
- `just gate M18` goes through `gate-tests`, which sends M18 (editor-only) to a new `just editor-gate`: `just editor-test` (lint with the licence check, every unit test including the WCAG and colour checks, every e2e spec), then `m18.spec.ts`.
- Docs: `editor/AGENTS.md` (colours as data, kind colours, what each hover effect means, the blocks and classes, the status bar, agent docks as tabs, the gate and review commands), `editor/README.md`, and `editor-ux.md`'s "Look and feel", rewritten from "for now" to the shipped rules.
- Gate state: items 1–3 and 5 pass in the unit suite; item 4 passes locally. Pre-existing slow-engine failures in other specs (logged under 18.7, 18.8 and 18.9) aren't M18's. Item 6: every step is approved; the author re-blessed 18.9 and 18.10 on 2026-12-06.

## References (clean room)
- Godot 4 (MIT): scene tabs above the viewport, the main-screen editors; layout behaviour only.
- WCAG 2.2, success criteria 1.4.3 (contrast minimum) and 1.4.11 (non-text contrast): the contrast formula.
- Web Audio API (W3C): oscillators and gain envelopes for the cues.
- Phosphor Icons (MIT), Fontsource packages of Chakra Petch, Inter and JetBrains Mono (SIL OFL 1.1).
