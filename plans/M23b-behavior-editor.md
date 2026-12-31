# M23b: Actor Intelligence, the behavior editor
Status: **Done 2026-12-31:** all phases built, checkpoints 2 (2026-12-29) and 3 (2026-12-30) passed by the author, and `just gate-tests M23b` green on Linux; M23's full regression passed the same day · Depends on: M23a, M18 (tabs, Nightfall), M20 (the animgraph editor's canvas and preview) · Detail level: Refined 2026-12-29 · Size: large

> Part two of M23. The author's decisions D1–D16 are in [M23a](M23a-actor-intelligence.md). Next: [M23c the arena](M23c-arena.md).

## Goal & context
A person can build, read and fix any actor's behavior profile and brain by hand, and watch it think while the game runs. The profile is where a developer starts, since it says how the actor behaves; the brain opens from it. The author chose the full editor (D4). Agents make the same edits through the same API, so the editor holds no logic of its own.

## The author's decisions (2026-12-29)
| # | Decision |
|---|---|
| E1 | **Look (checkpoint 2): a left-to-right tree.** Conditions and limits sit on top of the card they guard; numbers show the order; the running branch lights up in the "live" green. |
| E2 | **A changed brain reaches actors in play when the person presses Apply**, not on every edit and not only after a restart. Development only. |
| E3 | **Names and notes:** any step may have a short name and a longer note. They never change behaviour. Agents read and write them, and `ai.history` gives the name. |
| E4 | **Stepping back shows decisions only,** while the picture stays where it paused. Rewinding the whole scene comes later (`later-backlog.md` §14). |
| E5 | **The tree arranges itself.** Dragging a card changes its order or its parent, never just its position: the order is what a brain means. |
| E6 | **Graph files are edited; a `.bt.ron` opens to look at,** with a Convert button (`ai.convert`) that keeps the original. |
| E7 | **`ai.history` also records what an actor learns or forgets,** except positions, so stepping back can show what it knew. |
| E8 | **Apply while a play session is being recorded asks first:** it says why, and offers "Apply and restart" or "Cancel". Cancel leaves the recording running. |
| E9 | **Renaming a key reaches every file that uses it:** the brain, and the profiles and scoring graphs used with it, as one undo step. Scripts that name it are listed, never edited. |
| E10 | **A profile opens in its own tab,** like a brain. |

## Scope / Non-goals
**In scope:** a `behavior:<path>` tab, a blackboard panel, a curve editor for scores, editing profiles and queries, Apply, live watching, and viewport overlays.
**Not in scope:** a second file format, changes to how brains run, rewinding the scene, and applying brains in a shipped game.

## Dependencies (what must already exist, from which milestone)
- **M23a:** graphs that can express every node (23a.5), `ai.history` and the debug layers (23a.7), profiles and their live edits (23a.6), `ai.query_run` (23a.2), `ai.profile_check`.
- **M4/M18:** `graph.read`, `graph.apply`, `graph.list_nodes`, `editor/ui/src/graph`, workspace tabs (ADR-0381).
- **M20:** the canvas and details panel under `editor/ui/src/animgraph`, and `anim/timeline/CurveEditor`. `CurveEditor` works on a clip's keyframes, so 23b.3 shares its axis and dragging, not the whole component.

## Crates, modules & directories (created / touched)
- `editor/ui/src/behavior/` (new): `model.ts` (a graph read as a tree), `layout.ts`, `BehaviorEditor.tsx`, `StepCard.tsx`, and the panels.
- `crates/concordia-graph`: labels in the format, and one edit for them.
- `crates/concordia-ai`: step names in trees and history, `ai.apply`, key changes in the history.

## Key public APIs (sketches)
- **`Graph.labels: { <node id>: (name: "Keep company", note: "…") }`**, beside `layout`, left out when empty, so existing files keep their bytes. `GraphEdit::SetLabel { node, name, note }` (empty clears). It is an ordinary edit: checked, attributed and undoable.
- **`.bt.ron`** nodes take an optional `name`; `ai.convert` and the compiler carry it. Notes live only in graphs.
- **`ai.apply { path }`** reads a brain again, checks it, and hands it to the actors in play that use it. They drop what they do, keep the blackboard values whose name and type still exist, and decide from the top. Returns how many actors changed. A brain with a mistake is refused with its problems, and actors keep the old one. It uses the route edited profiles already take, between two ticks.
- **`HistoryEntry.name`**, and entries for keys set or cleared (E7).

## Phases
### Phase 23b.0: Refine, and choose the look — done 2026-12-29
- **Deliverables:** ADR-0304, this plan, and three pictures of the goat's brain (a page for the author).
- **Done criteria:** **checkpoint 2:** passed; the author chose the left-to-right tree.

### Phase 23b.1: Reading a tree
- **Objective:** any brain opens and can be understood without its file.
- **Deliverables:**
  - The engine side of names: `labels`, `SetLabel`, `name` in `.bt.ron` and in `ai.history`.
  - The tab, opened by a double-click on a Behavior `.graph.ron` or `.bt.ron`. (Opening it from a profile moved to 23b.3, where profiles get their own tab.)
  - Cards with their name (or what they do, in plain words), number, guards on top, and a mark for a note.
  - The self-arranging layout; zoom, fit and search; branches that fold.
  - `ai.brain_read`: either kind of file as a graph, its steps in the engine's order, and its problems, so the editor works nothing out for itself.
  - Problems on the card that has them. Steps linked to nothing are listed below the tree, never hidden.
  - What a graph holds besides steps (curves and values feeding an option's score) is shown in the details of its step.
- **Tests:** layout and numbering in Vitest, against the engine's own node order for all five test-room brains; `labels_change_neither_the_tree_nor_old_files`; Playwright opens each brain and finds each step.

### Phase 23b.2: Editing a tree, and Apply
- **Deliverables:** add from a searchable palette, drag to reorder or move to another parent, copy and paste, delete, undo and redo, a details panel with checked values, names and notes; `ai.apply` with its button, which shows when play runs an older brain.
- **Tests:** Playwright builds a small brain from nothing, undoes it all and redoes it, and the saved file equals one made through the API; `applying_a_brain_keeps_what_actors_know`; `a_broken_brain_is_refused_and_actors_keep_theirs`.
- **While a recording runs** (E8): Apply never stops it by itself. It says why the change can't go in (a recording holds inputs, not file edits) and offers **Apply and restart** or **Cancel**.
  - Cancel changes nothing: play and the recording go on.
  - Apply and restart saves the recording so far, starts play again from the beginning with the new brain, and records that under a new name, so nothing recorded is lost. The saved one replays with the brain it was made with, since a replay reads brains from their files.
  - `ai.apply` does the same for agents: refused with the reason, unless `restart: true`.
  - Profile edits reach actors during a recording today (23a), which has the same fault: they now wait until it ends.
  - Tests: `applying_while_recording_asks_first`, `apply_and_restart_keeps_the_old_recording`, `a_profile_edit_waits_for_the_recording_to_end`.

### Phase 23b.3: Profiles, blackboard, scores and queries
- **Deliverables:** the blackboard panel (renaming a key updates its uses in one undo step), the score curve editor, a query editor with a "try it" button (`ai.query_run`), and a profile form with its variants, where every default shows its value and an off switch. The profile's brain opens from its form.
- **Tests:** one round trip per panel; `renaming_a_key_updates_every_use`.

- **In the engine first:** `ai.key_rename`, `ai.profile_read`, `ai.query_read`, `ai.file_edit` and `ai.curve_sample`. An edit changes only its own words in the file, so comments and layout stay.
- **As built:** the off switch of a default is its own value (“no”, “never”, “stops at once”), and Reset goes back to the default. A rename also reaches position queries, and any other brain that shares a scoring graph or query with this one. Making a new profile or query from the File menu is not built.

### Phase 23b.4: Watching an actor think
- **Deliverables:** choose an actor by a click in the running game or from a list; its running branch lights up; its blackboard updates; reasons and score bars; pause, and step back through recent decisions (E4); the five AI debug layers from the View menu.
- **In the engine first:** key changes in `ai.history` (E7).
- **Budget:** only the watched actor, only while the tab is open, at most ten times a second.
- **Tests:** Playwright plays the test room and the lit branch matches `ai.history`; watching doesn't change the world hash.
- **Done criteria:** **checkpoint 3:** the author changes an actor in the test room, presses Apply and watches it.
- **Found at checkpoint 3 (2026-12-30):** the editor never passed the keyboard to the game. Now a click in the picture while it plays does (`useGameKeys`), and Esc, a click elsewhere or Stop gives it back. Mouse clicks still select, typed text and Esc do not reach the game.
- **Also found then:** the editor app's engine didn't follow file changes (`headless`, `run` and `mcp` do), so a brain's tab lit nothing and Apply was refused. Fixed; `CONCORDIA_E2E_HOST=editor` runs the Playwright specs on the app's own engine.

- **As built:** `ai.history` keeps `moments` beside its entries (what ran from each tick on, what was done and learned), because entries count repeats and can't say what ran at a past tick. A click lands on a body part, so the editor looks up to the actor above it. An edited brain still lights as the actor runs it, until Apply. Places an actor knows aren't shown.

### Phase 23b.5: Close
- **Deliverables:** `docs/guides/ai.md` (the editor), agent docs, `just editor-schemas`, the gate; File menu entries that make a profile and a position query, as New Behavior… makes a brain.
- **As built (2026-12-31):** New Profile… uses the brain whose tab shows, if one does; New Position Query… starts with points around the actor, the nearest to walk to first. Neither replaces a file. `just gate-tests M23b` runs `just behavior-gate`: the three behavior specs (item 1 is `a_brain_is_built_from_nothing_undone_and_redone`) and `m23b.spec.ts` (items 2 and 3).

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate-tests M23b`:
1. Playwright builds a brain by hand; its file equals the one made through the API.
2. It is applied to an actor in the test room during play, which then does what the new brain says and still knows what it knew.
3. The lit branch matches `ai.history`, and watching leaves the world hash as it was.

The recipe must run Playwright for M23b, as `just gate M18` does.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Another graph editor repeats code | Move what the canvases share to one place first; edits stay `graph.apply`. |
| Live updates slow the game | The budget in 23b.4. |
| Large brains are hard to read | Folding, search and names. A mini-map only if checkpoint 3 asks for one. |
| Applying a brain halfway through an action | The same steps as giving an actor another brain (ADR-0303): the action is told it was aborted, turns go back. |
| The editor's end-to-end tests are slow, and full builds fill the Mac's disk | One spec per phase; no whole-workspace builds until M23's end. |

## Open questions
None.

## ADRs to write
- **0304** the behavior tree editor (written with 23b.0).

## Effort estimate
23b.1 medium; 23b.2 large; 23b.3 large; 23b.4 large; 23b.5 small. In order, except that 23b.3 and 23b.4 can overlap.
