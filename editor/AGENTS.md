# Editor (`editor/`)

## Purpose
The Concordia editor (ADR-0004, ADR-0043): React panels in a Tauri v2 shell around a native viewport (Metal on macOS; Vulkan in an X11 window on Linux, M4 4.1v(c)). Layout and UX follow Godot 4.6 (`docs/design/editor-ux.md`).
- **`editor/ui`:** the panels. The same code runs in a browser (streamed viewport) and in the shell.
- **`editor/src-tauri`:** the native shell (its own Cargo workspace).
  - `EngineHost` joins the project's shared engine (ADR-0082). With no live engine, it hosts one in-process, serves the token-protected WebSocket API and writes `.concordia/headless.json`, so `concordia mcp` attaches to the editor. With a live one (e.g. Claude Code started first), it attaches; the native viewport is then off (`__CONCORDIA_NATIVE__ = false`) and the page renders the viewport. Either way it opens the main scene if the engine has none open.
  - If the engine's host exits, `EngineClient` rejects calls and the `EngineLost` banner asks the user to restart the editor.
- **Team Questions** (`editor/ui/src/questions/`, ADR-0081): a dock shown only in Studio projects (when `studio.questions` exists), with threads, filters and pinned escalations.
  - A badge on the dock title and in the title bar counts escalations.
  - A banner stays up until every escalation is answered, and a new escalation reveals the dock.
  - Answers go to `studio.answer` as `human:local`. There is no editor-only logic; the panel follows `studio` events.
- **Studio panel** (`editor/ui/src/studio/`, ADR-0083): a bottom-panel tab beside Output, shown only in Studio projects (`task.list` exists). Its tabs:
  - **Board:** one column per task status. Dropping a card calls `task.update`, `task.approve` (done) or `task.reject` (rejected, with a reason) as `human:local`; the board shows only what the engine returns, so a refused move snaps back with the reason.
  - **Approvals:** tasks in review, with Approve and Reject (a reason is required).
  - **Status:** instances, budget limits, the last sync, `studio.doctor` checks and **Sync now** (`studio.sync`).
  - **Claude Code:** the launcher; desktop shell only.
- **Fracture and Garment paint** (M8 8.10c, `editor/ui/src/fracture/`, `src/garment/`), under the Inspector:
  - **Fracture** shows for a selected mesh: a pattern (Uniform cells or Slices), seed and **Fracture** (`fracture.generate` and a `Breakable`, in one transaction: one undo); for a breakable, the **Explode** slider (`destruction.preview`) and toggles for the engine-drawn layers (pieces, bonds, clusters, strain, fields).
  - **Garment paint** shows for a wearer (`WornGarment`), laid out as the author drew it: garment, map, mode (Paint, Erase, Smooth), value, radius, falloff, mirror (X axis), the map's legend, Undo and Fill all (`cloth.set_map` Uniform). While it shows, the viewport's left button paints (a `PointerTool`): `viewport.pointer_ray` → `cloth.brush` moves the engine-drawn ring, and each hit during a stroke is a `cloth.paint`, all in one transaction (one undo per stroke). The brush math lives in the engine (`concordia-cloth`).
  - The viewport's View menu lists every debug layer (`viewport.overlays` returns them); panels add their own layers.
- **Agent Activity** merges `txn.history` with the Studio journal (`studio.activity`) in Studio projects. It filters by actor, role, task and kind, and colors actors by role (`studio.roster`'s `color`).
- **Claude Code launcher** (`src-tauri/src/claude_launcher.rs`, commands in `launcher_commands.rs`): it finds the user's `claude` and shows its login method (display only).
  - "Open Director" writes `.concordia/launcher/director.command` and runs `open -a <app>` on it.
  - "Run headless" runs `claude -p … --agent director --output-format stream-json --verbose` and streams summarized lines to the page as `launcher://event`, grouped by `parent_tool_use_id`.
  - Children inherit the environment unchanged. The launcher never reads, stores or logs credentials, and its log redacts every environment value.
- **The shell window:**
  - It opens a transparent window at once, on a loading screen (ADR-0382): `startup_script` injects only `__CONCORDIA_SHELL__` (the project's name). The engine starts on its own thread (`EngineStart`); the native view attaches on the main thread; then `startup::HostSlot` turns ready and the page, polling `engine_status`, gets the engine URL, `native` (a native viewport) and `native_input` (the shell grabs the gizmo: macOS only). `native::support` decides per platform and session.
  - Without `--project` the page shows the start screen (`no_project`). `projects::switch_project` relaunches the editor with `--wait-for-pid <this process>`: the new one starts its engine only after the old one exits, so the project's engine lock is free.
  - macOS (`native/macos.rs`): the Metal viewport is an `NSView` + `CAMetalLayer` **below** the webview at the page's slot (ADR-0043 as amended).
  - Linux (`native/linux.rs`, ADR-0088 decision 19): an X11 child window of the Tauri window, on the editor's own XCB connection, **above** the webview inside the slot (page overlays there are hidden), selecting no input so the page keeps the mouse; placed by `native::child_rect`; detached from GTK's `unrealize` before the window goes. Only in an X11 session (`native::x11_session`); under Wayland the page renders the viewport (`GDK_BACKEND=x11` gives the native one). When the shell chooses X11, `main` pins GDK to it (`gdk::set_allowed_backends("x11")`) before GTK starts: without `WAYLAND_DISPLAY`, GTK still tries Wayland's default socket, so under `xvfb-run` on a Wayland desktop it opened on the desktop's compositor and the viewport's setup aborted the app (M8 8.12c). Tested on an NVIDIA RTX 3090 (driver 580): the smoke test presents through the native viewport on the desktop with `GDK_BACKEND=x11` and under `xvfb-run`; on a Wayland session it skips.
  - Both attach with `concordia_render::attach_surface` in the shell's one `unsafe` block. The UI calls `viewport.present` at `slotSize` × scale, every animation frame during play; an X11 surface must match its window exactly.

## Invariants
- **No editor-only logic.** The editor is just another Engine API client. Every read is an API call. Every edit is `component.set` / `entity.*` / `txn.*`, attributed to `human:local`. Anything the editor can do, an agent can do through the same API, and vice versa (the e2e test `agent_edit_appears_live_in_inspector` proves the editor sees agent edits).
- **One gesture is one committed edit:** Enter, blur, toggle or pick. Typing alone never calls the engine, and Escape reverts.
- **Live updates come from `events.subscribe`** (`edit`, `scene`, `sim`, and `studio` in Studio projects). Panels refresh what an event names; they never poll for edits (only `log.tail`).
- **Types in `src/api/generated/` come from the engine** (`just editor-schemas`). Never edit them; CI fails when they are stale.
- **The inspector is schema-driven** (`src/inspector/widgets.ts`); unknown shapes fall back to a JSON editor and never crash. Struct-variant enums (`oneOf` of one-key objects, e.g. `MaterialNode`, `AlphaMode`, `Projection`) get a variant picker plus the variant's fields; maps (`additionalProperties` without `properties`, e.g. `Material.nodes`) get rename, remove and add; an empty option gets an Add button with `defaultValue` (required fields only, so the engine fills its own defaults).
- **Materials (M2 2.3c):** clicking a `.material.ron` in the FileSystem dock shows it in the Inspector (`MaterialInspector`), read with `material.get` and saved with `material.set` as `human:local`. An edit the engine refuses stays as a draft with the engine's reason and a Revert button until the material is valid again (draft until valid; the author's choice), so multi-step changes such as renaming a node and its references work. An `asset` event for the shown path reloads it, and any `asset` event refreshes the FileSystem dock; the viewport redraws on every event.
- **Rigs (M12 12.13b):** a `RigInstance` shows its own fields, then every control of its rig (`rig.validate`) grouped by the space each declares, valued from the component or, when unset, from `rig.evaluate`; a control edit is one `component.patch` of `controls.<name>` (`RigInstanceEditor`). Clicking a `.rig.ron` shows it in the Inspector (`RigFileInspector`): its problems, controls, parameters and units from `rig.read`, each edit one structured `rig.apply` edit (refusals change nothing and show the engine's reasons). Replies are checked at runtime (`src/inspector/rig.ts`). Reflection drops widget hints on newtype enum payloads, so a fixed three-number array is a vector and a four-number quaternion a rotation (`widgets.ts`). `just editor-schemas` unions `examples/m1-physics-stack` and `examples/m12-rig` so the anim and rig types reach `src/api/generated/`.

## Rules (ADR-0047)
- **The viewport belongs to the engine:** input, camera, picking, gizmo drags and everything drawn in it (selection, gizmo, grid: `viewport.overlays`). Never draw over the viewport from the page.
- **Panels are thin:** they show engine state and send Engine API calls. Behaviour that more than one panel or client needs goes into the engine behind a method, not into TypeScript.

## Native viewport coordinates
The webview spans the window's content view including the area under the title bar, while the page starts below it. Measure the slot inside the webview, offset by `webview height − window.innerHeight` (`native::content_rect`). Verify placement by capturing the window (`screencapture -l <window>`; `CONCORDIA_EDITOR_PRINT_WINDOW=1` prints the number), not by reading the frame back through the same formula. On Linux the `vulkan` workflow's editor job captures the Xvfb screen (`import -window root`).

## Look and feel (M18, ADR-0380)
- **Colour comes only from the theme.** Use the CSS variables (`var(--c-ion)`, `var(--size-base)`, `var(--font-ui)`) that `src/theme/applyTheme.ts` writes from `src/theme/tokens.ts`. Never type a hex, `rgb()` or `hsl()` value in a component or stylesheet: `no_colour_literals_outside_the_theme` fails on it, and it is on for every area (`every_area_is_on`). Colours that arrive as data may be used as given: role colours from `studio.roster`, and a colour built from engine values (`rgb(${…})`, the garment legend).
- **Ion cyan is the human, synapse violet is agents.** Don't use either for anything else. Axes are plasma (X), pulse (Y) and cobalt (Z).
- **Kind colours tint file and entity icons** (`Icon`'s `kind`, `--k-*`: folder, scene, model, material…). They are never crew or signal colours.
- **Hover effects mean one thing each** (`data-effect`): `edge` (ion rim) on every control; `lock` (corner brackets) on selectable things such as rows, cards and nodes; `sweep` on primary actions only (Play, Approve, Answer); `glow` (violet) on anything an agent made, owns or is touching. Agent presence is the pulsing `data-presence` dot, always `aria-hidden` so it never changes an element's name.
- **Build from the blocks in `src/ui/`** (`Button`, `IconButton`, `Tabs`, `Menu`, `DockHeader`, `Badge`, `Dialog`, `DraftField`) and their classes (`cn-row`, `cn-section`, `cn-card`, `cn-column`, `cn-hud-chip`, `cn-log-line`). A native control inside a `cn-dock` gets the field or button look from the baseline in `blocks.css`; new code should still use the blocks.
- **Viewport navigation and editor settings (ADR-0383).** Help → Viewport Controls lists the controls (`shell/ViewportControls.tsx`'s `CONTROLS`): keep it true when navigation changes. Sensitivities and invert zoom live per user in local storage (`viewport/navSettings.ts`, Editor → Settings…). The page scales its own drags and wheel zoom, and sends the settings to the shell (`set_nav_settings`), whose native input (`src-tauri/src/input.rs`, `NavSettings`) scales them the same way. A zoom step is 100 pixels of scrolling or one wheel notch at sensitivity 1. A trackpad swipe pans by default (the setting can make it zoom or orbit) and a pinch zooms so the scene follows the fingers (10% spread is one step). The shell tells a trackpad from a wheel by `hasPreciseScrollingDeltas` and reads pinches as `Magnify`; the page guesses (fractional or sideways pixel deltas are a trackpad), reads a pinch as Ctrl + wheel or WebKit `gesturechange`, and listens with `passive: false` so a pinch never zooms the page. Fly mode (`viewport/useFly.ts`, `fly.ts`) runs in the page in both paths (the native input leaves the right button to the page): right-drag sends `look`, and each animation frame sends the held W/A/S/D/Q/E keys as one `fly` step; while flying, the viewport's key handler doesn't pick tools. The page sends the shell only the settings its native input uses (`shellNav`).
- **Code tabs (ADR-0384).**
  - What they are: double-clicking a text file in the FileSystem dock opens it in a `code:<path>` tab (`code/CodePanel.tsx`, built on CodeMirror 6). ⌥-double-click opens any text file as text, scenes and graphs included.
  - Loading: `Workspace` loads the panel lazily, so CodeMirror stays out of the main bundle. Each language's highlighting loads on first use (`code/languages.ts`).
  - Which files: `LANGUAGES`'s extensions must equal the engine's `TEXT_EXTENSIONS` (`crates/concordia-api/src/methods/file.rs`); a unit test checks this.
  - Text and undo: each tab keeps its own text and undo history.
  - Shared state: `code/documents.ts` (`CodeDocuments`) holds the unsaved paths and each tab's save, undo, redo and close. The Edit menu and the close guards use it (`useCodeGuard`, passed to `useSceneMenu` as `CloseFirst`).
  - Shortcuts: window-wide shortcuts skip typing (`ui/typing.ts`'s `isTyping`), so ⌘Z, ⌘S and the viewport's tool keys stay with the code tab.
  - Languages: CodeMirror's packs for Rust, C/C++, TypeScript/JavaScript, JSON, Markdown and YAML; its legacy modes for TOML, Go, Swift and WAT; our own `code/grammars/` (one `wordsLanguage` tokenizer) for RON, Slang, WIT and Zig. The grammars were written from public descriptions only: the RON spec (ron-rs README), the Slang user guide, the WIT reference (component-model docs) and the Zig language reference.
  - The disk: the engine's `file` events (the project watcher's changed `paths`) make a tab re-read its file. `code/sync.ts`'s `onDiskChange` decides: ignore its own save, reload a clean tab, or ask about an unsaved one. A refused save's warning is never replaced by the weaker "changed" one.
  - Settings: `code/codeSettings.ts` (per user, local storage `concordia.code`) is applied through a CodeMirror compartment, so changes reach open tabs at once.
  - Saving: a save calls `file.write` with the version the tab read. If the file changed on disk since then, the engine refuses and the tab offers Reload or Overwrite.
- **The window status bar** (`shell/StatusBar.tsx`) holds whole-window readouts (render stats); keep the viewport toolbar for tools.
- **A new colour or text pairing goes in `tokens.ts`,** with its pair in `TEXT_PAIRS` or `DISTINCT_PAIRS` so the contrast tests cover it.
- **Icons come through `src/icons/Icon.tsx`,** never `@phosphor-icons/react` directly. To add one, import its own module (`@phosphor-icons/react/dist/csr/<Name>`) into the wrapper's map. Pass `label` for an icon that means something on its own; pass `agent` for agent things (Duotone).
- **Sound comes through `src/sound/`.** A new cue is tone data in `cues.ts`, played from `bindings.ts` for an engine event or through `useCue()` in a building block. No audio files, and nothing plays before the first user gesture.
- **Drag-and-drop editors open as workspace tabs (ADR-0381),** not docks: add a `WorkspaceTab` kind in `src/workspace/tabs.ts` and its body in `Workspace.tsx`. Agent Activity and Team Questions are docks that can also open as tabs (`PanelKind`, through `Workspace`'s `panel` prop). Scene tabs come first, one per scene the engine has opened (`useSceneTabs` follows its `scene` events; another scene's tab opens that scene); they share the one viewport, and while a non-scene tab shows, `Viewport` gets `active={false}` and the native view hides (`slot_visible`).

## How to test
- `just gate M18` (or `just editor-gate`): the editor suite, then `tests/e2e/m18.spec.ts`. Review images for a restyle: `M18_REVIEW=1 pnpm exec playwright test tests/e2e/m18-review.spec.ts` writes them to `target/m18/<step>/` (not goldens; fonts differ across machines).
- `just editor-test`: lint (tsc, ESLint, Prettier), Vitest unit tests, then Playwright in Chromium against `concordia headless --ws` on a temporary copy of `examples/m1-physics-stack`. A spec adds manifest sections with `test.use({ sections })` (the fracture and garment specs add `[fracture]`, `[destruction]`, `[anim]` and `[cloth]`). The e2e tests need a GPU, since the streamed viewport uses `capture.screenshot` (continuing its own temporal history, `EDITOR_VIEW_HISTORY`: one frame per picture, ~60 ms, not a settled jitter cycle). Each test's engine starts from the shared DDC in `target/e2e-ddc`, so only a run's first test compiles shaders.
- `just editor-shell-test`: cargo-deny with `editor/src-tauri/deny.toml` (the root policy plus five named MPL-2.0 exceptions Tauri needs), the host tests (token rejection, main scene, connection file, attach and stale-file hosting), the launcher tests (fake `claude` and `open` shims; never the real `claude`) and the native smoke test (10 presented frames and a non-blank capture; macOS with a GUI session).
- `just editor`: runs the native editor on `examples/m1-physics-stack`.
- `just editor-bench <label>`: performance bench (release; window on top for about a minute per scene size). Reports go to `target/bench/`; `tools/bench/summary.py` prints them. The driver lives in `ui/src/bench/`, and the shell's side is in `src-tauri/src/bench.rs` and the `bench_*` commands.
- Unit tests use `tests/unit/support/engine.ts` (a fake engine behind a `Transport`) and real schema fixtures from `tests/fixtures/schemas` (regenerated by `just editor-schemas`).

## Common tasks
- **Add a widget:**
  1. Give the field a hint in Rust (`#[reflect(widget = "name")]`, or `TypeInfo::with_widget` for a type) so the schema carries `x-concordia-widget`.
  2. Map the hint in `widgetFor` (`src/inspector/widgets.ts`) and add a test over a real schema fixture.
  3. Render it in `ValueEditor` (`src/inspector/fields.tsx`); commit once per gesture.
  4. Run `just editor-schemas`.
- **Add a panel:** place it as Godot does (see `docs/design/editor-ux.md`). If Godot has no equivalent, add it to *Needs visual design* and keep it basic.
- **Add a dependency:** pin an exact version at least two weeks old (pnpm enforces a minimum release age); install with `--ignore-scripts`. Its licence must be on the allowlist in `ui/scripts/licenses.mjs` (`pnpm lint` checks it).

## Don'ts
- Don't add editing behaviour the Engine API lacks; add the method to the engine first.
- Don't let the launcher read, store or log a credential or an environment value, and never pass `--bare` (it skips the subscription login and the project's hooks).
- Don't run the real `claude` in tests; a live run uses the author's subscription and needs their go-ahead.
- Don't poll for scene changes; subscribe to events.

## References (clean room)
- WCAG 2.2, success criteria 1.4.3 and 1.4.11: relative luminance and contrast ratio (`src/theme/contrast.ts`).
- Phosphor Icons (MIT), used as a package; Fontsource packages of Chakra Petch, Inter and JetBrains Mono (SIL OFL 1.1).
