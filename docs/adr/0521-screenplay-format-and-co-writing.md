# ADR-0521: The screenplay format and co-writing
- Status: Proposed (M25 planning, the author's decisions 2026-12-08)
- Date: 2026-12-08
- Builds on: ADR-0080 (Studio attribution), ADR-0384 (code tabs), ADR-0381 (the tabbed workspace), ADR-0520 (cinematics)

## Context
A cinematic starts as a script. The author wants a dedicated script-writing UI in which a human and AI agents both write, with flags that say what each next section is. Notes on words are the cheapest guidance a human can give, so this room must make human-agent co-writing smooth and keep the human in charge of the page.

## Decision
1. **A plain-text `.screenplay` file**, in a new crate, `concordia-screenplay`.
   - A header (`@title`, `@cinematic`, …) comes first, then blocks. Each block starts with a flag line and runs until the next flag:
     - `@treatment`
     - `@setting <heading>`
     - `@direction`
     - `@stage`
     - `@dialog <NAME> (<parenthetical>)`
   - This is a deliberate exception to the RON default for text formats, because a human types this file.
2. **Stable block ids** sit on the flag line (`@dialog#k3f MARA`). The editor hides them, canonical save adds missing ones, and edits never change them. Cinematic shots, dialogue lines and review notes link to them.
3. **Sections:** a `@setting` and the blocks below it form a section, which may be marked `open`.
4. **Agents suggest; they don't write.**
   - Agents call `screenplay.suggest`. Only in `open` sections may they call `screenplay.edit` directly; the server enforces this.
   - A suggestion is stored with Studio's state. It carries its author, its target block and range, the proposed text, a rationale, and a state: pending, accepted, dismissed, ignored or stale.
   - Accepting one is a `human:local` commit that names the suggesting agent.
   - A suggestion whose target changed goes stale, and is never applied silently.
5. **Ghost text in the editor.**
   - A pending suggestion shows as faint inline text at its anchor: struck-through old text plus new for a replacement, and a faint card for a new block.
   - **Tab** accepts. **Esc** dismisses. **Typing on** marks it ignored.
   - Agents see the outcome and must not re-suggest the same text for that block.
   - Tab accepts only while a ghost is showing; otherwise it cycles flags on an empty line.
   - Suggestions away from the cursor get a margin dot, keyboard jumps and a side list.
6. **One write path.** The editor and agents use the same `screenplay.*` Engine API through `concordia-command`, with block-level ops and a base version. There is no editor-only logic.

## Consequences
- Agents need suggestion etiquette in their skills (M25c): rate limits, no repeats, and a rationale.
- Live sync merges remote changes at block level. A conflict on the block being typed in uses the code-tab banner.
- Fountain export is a later follow-up, so scripts can be shared with human screenwriters.
