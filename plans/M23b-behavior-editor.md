# M23b: Actor Intelligence, the behavior editor
Status: Planned (author decisions, 2026-12-29) · Depends on: M23a, M18 (tabs, Nightfall), M20 (the animgraph editor's canvas and preview) · Detail level: Outline; refined at 23b.0 · Size: large

> Part two of M23. The author's decisions (D1–D16) are in [M23a](M23a-actor-intelligence.md). Next: [M23c the arena](M23c-arena.md).

## Goal & context
A person can build, read and fix any actor's behavior profile and brain by hand, and watch it think while the game runs. The profile is where a developer starts, since it says how the actor behaves; the brain opens from it. The author chose the full editor (D4). Agents make the same edits through the same API, so the editor holds no logic of its own.

## Scope / Non-goals
**In scope:** a `behavior:<path>` tab, a blackboard panel, a curve editor for scores, editing profiles and queries, live debugging, and viewport overlays.
**Not in scope:** a second file format, changes to how brains run, and editing a brain while it runs (edits apply at the next play).

## Dependencies (what must already exist, from which milestone)
- **M23a:** graphs that can express every node (23a.5), `ai.history` and the debug layers (23a.7), profiles (23a.6), `ai.query_run` (23a.2).
- **M20:** the animgraph editor under `editor/ui/src/animgraph` and the `CurveEditor`. Share their canvas and curve code instead of copying it.

## Crates, modules & directories (created / touched)
- `editor/ui/src/behavior/` (new).
- `crates/concordia-ai`: read and edit methods.
- `crates/concordia-graph`: only if an edit can't be expressed with `graph.apply`.

## Phases
### Phase 23b.0: Refine, and choose the look
- **Deliverables:** ADR-0304, and two or three pictures of the tree view in the Nightfall look.
- **Done criteria:** **checkpoint 2:** the author picks one.

### Phase 23b.1: Reading a tree
- **Deliverables:** a top-down view with numbered run order; conditions and limits shown on the node they guard; tidy automatic layout; search, zoom and fit; problems shown on the node that has them.
- **Tests:** layout and numbering unit tests; Playwright opens a brain and finds each node.

### Phase 23b.2: Editing a tree
- **Deliverables:** add from a searchable palette, drag, connect, reorder, copy and paste, delete, undo and redo, and a details panel with checked values. Each action is one undo step through the API.
- **Tests:** Playwright builds a small brain from nothing, undoes it all and redoes it; the saved file equals one an agent makes through the API.

### Phase 23b.3: Profiles, blackboard, scores and queries
- **Deliverables:** the blackboard panel (renaming a key updates its uses), the score curve editor, a query editor with a "try it" button, and a profile form with its variants, where every default behaviour shows its value and an off switch.
- **Tests:** one round trip per panel; `renaming_a_key_updates_every_use`.

### Phase 23b.4: Watching an actor think
- **Deliverables:** choose an actor in the running game; its running branch lights up; blackboard values update; stop reasons and score bars are shown; pause and step back through recent history; overlays for sight, hearing, memory, turns and query points.
- **Tests:** Playwright plays the test room and sees the lit branch match `ai.history`; watching doesn't change the world hash.
- **Done criteria:** **checkpoint 3:** the author edits an actor in the test room and watches the change.

### Phase 23b.5: Close
- **Deliverables:** guide, editor schemas, gate.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate-tests M23b`: the Playwright suite builds a brain by hand, plays it in the test room, watches it live, and finds the same file and behaviour as the API route. Then checkpoint 3.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| A fourth graph editor repeats code | Reuse M20's canvas and curves; move shared parts to one place first. |
| Live updates slow the game | Send only the watched actor's changes, and only while its tab is open. |
| Large trees are hard to read | Collapse branches, search, and a mini-map if checkpoint 2 asks for one. |

## Open questions
- Should edits apply to actors already in play? Recommendation: not in M23; restart play. Ask at 23b.0.

## ADRs to write
- **0304** the behavior tree editor.

## Effort estimate
23b.0 small; 23b.1 medium; 23b.2 large; 23b.3 large; 23b.4 large; 23b.5 small. Mostly in order, with 23b.3 and 23b.4 in parallel.
