# ADR-0304: The behavior tree editor
- Status: Accepted (M23b 23b.0, 2026-12-29)
- Date: 2026-12-29

## Context
M23a's brains can be written as text (`.bt.ron`) or as Behavior graphs (`.graph.ron`). The graph panel draws a brain as loose nodes with wires: it hides the order in which steps are tried, which is what a brain means. The author wants a full editor, and to watch an actor think in it.

## Decision
1. **A tab of its own, over the same file.** `behavior:<path>` shows a Behavior `.graph.ron` as a tree, left to right (author, 2026-12-29). Every gesture is `graph.apply`, so agents can do the same and undo works across both.
2. **The order is shown, not placed.** Cards are numbered in the order the engine tries them, and arrange themselves: dragging one changes its order or parent (author, 2026-12-29). Conditions and limits are drawn on the card they guard.
3. **Names and notes** (author, 2026-12-29) are labels in the graph beside `layout`. They never reach what a brain does. Names are carried into the tree, so `ai.history` can say them.
4. **Apply** (author, 2026-12-29). A saved profile changes actors at once, since it holds settings. A brain changes when the person applies it: half an edit would leave actors twitching. `ai.apply` checks the brain, then actors take it as they take any other brain (ADR-0303): they keep what they know and decide afresh. Development only.
5. **Stepping back** (author, 2026-12-29) replays `ai.history`, not the world. The history also gains what an actor learned or forgot, except positions.
6. **One format to edit** (author, 2026-12-29). A `.bt.ron` opens to look at; `ai.convert` makes a graph of it and keeps the original.

## Consequences
- Files without labels keep their bytes.
- The graph panel still opens Behavior graphs, for whoever wants pins and wires.
- A recording holds no file edits, so while one is running Apply says why it can't go in and offers "Apply and restart" or "Cancel" (author, 2026-12-29). A restart saves the recording so far and starts a new one.

## Alternatives considered
- **Top-down:** the familiar look, but wide: the goat's 20 steps already need sideways scrolling.
- **An outline:** the most compact, but it hides the brain's shape.
- **Applying each edit at once,** or only after a restart: too restless, or too slow to tune with.
- **Rewinding the scene:** a feature of record and replay, kept for later.

## References
Epic's public Behavior Tree documentation (concepts only; clean room).
