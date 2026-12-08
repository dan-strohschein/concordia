# ADR-0382: Project management in the editor
- Status: Accepted (the author's decisions, 2026-12-07)
- Date: 2026-12-07
- Amends: ADR-0004 (the editor opens one project, given at launch), ADR-0381 (scene tabs; a scene can now close)
- Builds on: ADR-0043 (the in-process engine and native viewport), ADR-0082 (one shared engine per project)

## Context
The editor opens the project named on its command line and can never leave it. Its Project menu is empty, and nothing on screen says which project is open. Scenes can open but not close. The author found this while trying the editor by hand, together with a confusing case: a scene picked from another example's folder (that question waits until this is done).

The engine is bound to one project for its whole life (`EngineHost::start(project)`), agents attach to it through the project's `.concordia/headless.json`, and the native viewport is wired to it at window creation.

## Decision
1. **The project shows.** The Scene dock's title reads `Scene :: <project>`, the `[project] name` from `concordia.toml`. A new read-only Engine API method, `project.info`, returns the name and root.
2. **Scenes close.** A new Engine API method, `scene.close`, closes the open scene (behind the unsaved-changes prompt in the editor) and publishes a `scene` event `closed`. The editor's Scene menu gains Close Scene; its tab closes and the neighbouring scene opens, or the workspace shows "No scene open" when it was the last.
3. **A Project menu:** New Project…, Open Project…, recent projects, Save Project, Save Project As… and Close Project.
   - **Save Project** saves every unsaved document (today, the open scene).
   - **Save Project As…** saves, copies the project folder to a chosen place without engine state (`.concordia`) or git data, and opens the copy.
   - **New Project…** creates a project with `concordia new` in a chosen folder and opens it.
4. **Switching projects restarts the editor.** Open, Recent, New, Save As and Close ask to save, show a loading dialog, and relaunch the editor process on the new project (or none). The engine, viewport and agents start fresh on the right project; nothing has to be torn down live. The new window shows a loading screen while its engine starts, instead of appearing only once the engine is ready.
5. **A start screen.** Close Project, or launching without `--project`, shows a project start screen: Open Project…, New Project…, and recent projects.

## Consequences
- Switching projects takes a few seconds (an engine start), always behind a visible loading dialog.
- Agents connected to the old project's engine lose it when the editor switches, as they would if the editor quit; they reconnect to the new project's engine through its `headless.json`.
- `scene.close` and `project.info` are ordinary Engine API methods, so agents get them as MCP tools too.
