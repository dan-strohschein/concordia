# ADR-0422: Editing animgraphs
- Status: Proposed (M20 20.0, 2026-12-08)
- Date: 2026-12-08
- Builds on: ADR-0420 (the animation editors); the animgraph v2 format (M13)

## Context
The Animation Blueprint editor edits `.animgraph.ron` files: nodes, parameters, state machines and their transitions. It also previews them live, with parameters and triggers.

## Decision
1. **`animgraph.apply {path, edits, actor}`** takes a list of `AnimGraphEdit`s.
   - Node edits: Add, Remove, Rename, Set, Connect, SetRoot.
   - Parameter edits: Add, Set, Rename, Remove.
   - State machine edits: AddState, RemoveState, RenameState, SetStart, AddTransition, SetTransition, RemoveTransition, MoveTransition.
   - SetPosition.
   - Rename rewrites every reference.
   - A list is validated as a whole and written as one undo step, or refused with a pointer.
2. **`animgraph.read` and `animgraph.validate`** return the graph and its diagnostics. The toolbar's Compile button shows them live, as green, amber or red.
3. **`AnimGraph.layout`** holds node and state positions, in the same way as `.graph.ron`'s layout. It is cosmetic, defaulted, and left out of the text when empty. Graphs without it are auto-laid out.
4. **`animgraph.preview`** steps a graph player (`advance`, `fire`, `params`, `reset`) and returns an image and a report: the active state, the transition progress, the node weights and the events.
   - The player state is kept per session and path, and is never journaled.
   - It reuses the runtime's `graph_player` and `graph_eval`.
5. **UI labels** follow Unreal: Clip → Sequence Player, Blend2 → Blend, BlendN → Blend Multi, Transition → Blend Poses by Int, StateMachine → State Machine. There is no Add Conduit.

## Consequences
- Agents get the same edits the editor uses, so an agent's change to a graph shows in an open tab.
- The preview is a second player per open tab. It is cheap, but it is not the play world's player. The Debug filter on play-world entities is a follow-up.
