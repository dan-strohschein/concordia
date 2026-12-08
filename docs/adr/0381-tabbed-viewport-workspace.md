# ADR-0381: The tabbed viewport workspace
- Status: Accepted (M18 18.0, approved by the author 2026-12-05)
- Date: 2026-12-05
- Amends: `docs/design/editor-ux.md` "Default layout" (the Graph panel and Studio board in the bottom panel), ADR-0043 (the native viewport is always shown)
- Builds on: ADR-0004 (web panels, native viewport), ADR-0043 (viewport embedding), ADR-0083 (the Studio panel)

## Context
The visual editors that work by drag and drop, the Graph editor (M4 4.11) and the Studio task board (M3 3.8), open in the bottom panel. There they get about 280 px of height, and the panel grows to make room, which squeezes the viewport. Godot shows open scenes as tabs above its viewport and gives its big editors the main screen. The author wants every drag-and-drop editor to get that main space.

## Decision
1. **The centre of the window is a tabbed workspace.** The open scene is always the first tab and can't be closed. Every drag-and-drop editor opens as its own full-size tab beside it: graphs (`.graph.ron`) and the task board now, and the material and animation editors when they come.
2. **Opening rules.** Opening a document that already has a tab focuses that tab instead of opening a second one. Closing the active tab activates its left neighbour. The scene tab stays first.
3. **Docks and the bottom panel keep the non-visual tools.** These are the Outliner, FileSystem, Inspector, Agent Activity, Team Questions, Output, and the Studio panel's Approvals, Status and Claude Code tabs. The Graph entry leaves the bottom panel, and the task board leaves the Studio panel. (Amended in M18 18.8, at the author's request: Agent Activity and Team Questions stay docks but can also open as full-size tabs, from a button in their header, the "+" menu or the Studio menu, so reading the log and answering agents has room. One tab each; the tab is the same live panel, and the dock stays.)
4. **Agent presence on tabs.** A tab whose document an agent is editing shows the agent-presence dot (ADR-0380), so a human sees agent work in tabs they aren't looking at.
5. **The native viewport hides with its tab.** While another tab shows, the shell's `slot_visible(false)` command hides the native view and the page stops calling `viewport.present`.
   - On macOS the `NSView` is hidden and the shell's native input stops grabbing the slot.
   - On Linux the X11 child window is unmapped. It sits above the webview and would otherwise cover the tab.
   - In browser mode the streamed screenshots stop.
6. **Floating tabs are not in M18.** Dragging a tab out into its own window is in the later backlog.

## Amendment (2026-12-07, at the author's request): a tab per scene
Each scene the engine opens gets its own tab, named by its file, before the editor tabs. The engine still holds one scene at a time, so the tabs follow its `scene` events (`opened`, `new`, `saved`), whoever caused them. Clicking another scene's tab opens that scene, behind the usual unsaved-changes prompt. Closing the open scene's tab first switches to its neighbour, and the last scene tab can't be closed. All scene tabs share the one viewport.

## Consequences
- The viewport keeps a steady size: the bottom panel no longer grows for the board or the graph.
- The engine stops presenting frames that nobody sees, which saves GPU time while a graph or the board is open.
- Tab state is UI state per viewer, not world state. No engine method changes, and there is still no editor-only logic (ADR-0047).
- New drag-and-drop editors join the workspace instead of adding docks.
