# M25b: The script room (screenplay format, co-writing with ghost suggestions, Dailies)
Status: Planned (author decision, 2026-12-08; ADR-0521 Proposed) · Depends on: M25a 25a.1 for the links to shots (the screenplay itself does not need M25a), M18 (tabs, Nightfall), M20 (the timeline model, preview streaming), M3 (Studio, attribution) · Detail level: **Outline; refined at 25b.0** · Estimated effort: ~5–6 weeks, author plus parallel agent workstreams

> Part of M25 (ADR block 0520–0539): [M25a engine](M25a-cinematics-engine.md), **M25b script room** (this file), [M25c crew](M25c-cinematics-crew.md) and [M25d first film](M25d-first-film.md). It can start in parallel with M25a. Only 25b.7–25b.8 wait for M25a's capture and format. **Not test-first** (the author's decision, 2026-12-07): tests are added at the end of each step.

## Goal & context
A cinematic starts as words. The author wants a **special UI for writing the script**, where a human and AI agents write together. The script uses flags that say what each next section is: treatment, setting, direction, stage directions and actor dialogue.

The script is the first and cheapest stage of the crew's pipeline (M25c): notes on words cost minutes, while notes on finished animation cost days. So the script room is where the human's guidance has the most effect.

The author's decisions (2026-12-08):
1. **A plain-text `.screenplay` file** with `@flag` lines starting each block:
   ```
   @treatment
   Mara returns to the chapel she burned.

   @setting INT. RUINED CHAPEL — NIGHT

   @direction Slow push-in; candlelight only.

   @stage Mara kneels at the cracked altar.

   @dialog MARA (whispering)
   I came back. Like I promised.
   ```
2. **Agents suggest; they don't write directly.** A suggestion appears in the page as **faint ghost text**, like the inline auto-suggest of classic Visual Studio:
   - **Tab** accepts it.
   - **Esc** dismisses it.
   - **Simply typing on** ignores it.
   
   A section can be marked **open**, which lets agents write into it directly.
3. **Both humans and agents write through the same API.** There is no editor-only logic; the editor is an Engine API client.

## Scope / Non-goals
**In scope**
- The `concordia-screenplay` crate (the format).
- `screenplay.*` and suggestion methods.
- The `screenplay` editor tab with flag-aware editing and ghost suggestions.
- Live sync with agents, and writing helpers.
- The **Dailies** tab, for review with timecoded notes.
- A read-and-scrub cinematic timeline view.

**Not in scope**
- PDF or print formatting.
- Fountain or Final Draft import and export (backlog).
- Full timeline *editing* of cinematics (a follow-up after M25d, reusing M20's timeline).
- Real-time multi-cursor CRDT editing between two humans.

## Dependencies (what must already exist, from which milestone)
- **M18:**
  - The workspace tabs (`editor/ui/src/workspace/tabs.ts`, `Workspace.tsx`, `WorkspaceTabs.tsx`).
  - Nightfall tokens: ion cyan for the human, synapse violet for agents.
  - Code tabs on CodeMirror 6 (`editor/ui/src/code/`).
  - `code/sync.ts`'s version and conflict logic.
  - Presence dots (`workspace/presence.ts`).
- **M3:** Studio tasks, `studio.activity`, and actors `human:local` and `agent:<role>#n` (`studio/studio.ts`, `activity/`).
- **M20:** the timeline model (`anim/timeline/model.ts`), the transport, and preview streaming with `FrameQueue`.
- **M25a:** `.cinematic.ron` `source` links (25a.1) and `cinematic.render` (25a.9), needed only for 25b.7–25b.8.

## Crates, modules & directories (created / touched)
**New**
- `crates/concordia-screenplay`: the format, parsing, canonical formatting, block ids, edits and suggestions.
- `editor/ui/src/screenplay/`:
  - `ScreenplayEditor.tsx`
  - `flags.ts`
  - `ghost.ts`, a CodeMirror extension
  - `suggestions.ts`
  - `outline/`
- `editor/ui/src/dailies/`: `Dailies.tsx`, the contact sheet, the player, notes, and the take picker.
- `editor/ui/src/cinematic/`: `CinematicTimeline.tsx`, read and scrub only.

**Touched**
- `concordia-api` and `concordia-mcp`: `screenplay.*`.
- `concordia-studio`: the suggestion store and the notes → tasks hook.
- `editor/ui/src/workspace/`: new tab kinds.

**Tests**
- `tests/gates/m25b.rs`.
- `editor/ui/tests/fixtures/projects/screenplay/`.

## Phases
### Phase 25b.0: Refinement and ADR
- **Objective:** a refined plan, and ADR-0521.
- **Deliverables:**
  - The refined plan.
  - ADR-0521 confirmed.
  - Decisions on the open questions.
  - A mock-up still of the tab for the author.
- **Done criteria:** the author approves the mock-up and the plan.

### Phase 25b.1: The `.screenplay` format
- **Objective:** a text format that is pleasant to type and stable to link to.
- **Deliverables:**
  - **A header:** `@title`, plus optional `@author`, `@cinematic <path>` (the linked `.cinematic.ron`) and `@rate`.
  - **Blocks:**
    - `@treatment` (prose)
    - `@setting <heading>` (a scene heading that starts a section)
    - `@direction` (the director's notes: camera, mood, pacing)
    - `@stage` (action and stage directions)
    - `@dialog <NAME> (<parenthetical>)`, with the lines that follow
    - Each block runs until the next flag line.
  - **Stable ids** are on the flag line (`@dialog#k3f MARA`). The editor hides them, and canonical save adds missing ids. Ids never change on edit, so shots, lines and notes can link to a block.
  - **Sections:** a `@setting` and the blocks under it form a section. A section can carry `open` (`@setting#a1 open INT. CHAPEL — NIGHT`), which lets agents edit it directly.
  - Clear errors with line and column for unknown flags, a dialogue without a name, and duplicate ids.
- **Tests (end of step):** parse and format round-trip; canonical formatting is idempotent; ids are kept across edits; unknown flags are reported; Unicode text; property tests on random block lists.
- **Implementation notes:**
  - A hand-written line parser, with no grammar crate needed.
  - The format is plain text rather than RON, by the author's decision. ADR-0521 records it as an exception to the RON default, because a human writes this file.
- **Done criteria:** the example script in Goal & context parses, formats and round-trips.

### Phase 25b.2: The Engine API, edits and suggestions
- **Objective:** one write path for humans and agents, with suggestions as first-class objects.
- **Deliverables:**
  - **`screenplay.read`** returns blocks with ids, flags, text and the version.
  - **`screenplay.edit`** takes `{base_version, ops}` with ops insert, replace, move, delete and set-open. It is all or nothing, one undo step through `Engine::write_text` and `concordia-command`, with the caller's actor.
    - Agents may call it only on `open` sections.
    - Elsewhere it is refused with an error that points them to `screenplay.suggest`.
  - **`screenplay.suggest {block or anchor, op, text, rationale}`** creates a suggestion. A suggestion holds an id, the author actor, a target block id plus a text range or an insertion anchor, the proposed text, an optional rationale, and its state: `pending`, `accepted`, `dismissed`, `ignored` or `stale`.
  - **`screenplay.suggestions`** lists them, filtered by state.
  - **`screenplay.resolve {id, accept|dismiss|ignore}`.** Accepting applies the op as a `human:local` commit whose message records "suggested by agent:<role>#n". The agent sees the outcome.
    - **Stale:** a suggestion goes stale if its target block changed underneath it, and it is never applied silently.
  - Suggestions are stored with Studio's state, beside tasks, so they survive restarts and agents can query their history.
  - Events: `screenplay` edit and suggestion events for live clients.
- **Tests (end of step):** agent edits refused outside open sections; accept is a human commit with the agent named; undo of an accept; stale detection; the base-version conflict; attribution in `txn.history`.
- **Done criteria:** an MCP client and the editor fake both edit and suggest on the fixture.

### Phase 25b.3: The `screenplay` tab
- **Objective:** a writing room that feels like a screenwriting app, not a code editor.
- **Deliverables:**
  - A `screenplay:<path>` tab kind, wired through `tabs.ts`, `Workspace.tsx` and `WorkspaceTabs.tsx`.
  - A CodeMirror 6 editor (reused from code tabs) with decorations:
    - each block as a card tinted by its flag
    - a flag gutter
    - dialogue centred in screenplay style, with the name in caps and the parenthetical in italics
    - ids hidden
  - **Flag entry:**
    - Typing `@` opens a flag picker.
    - **Ctrl+1…5** sets the current block's flag.
    - Enter at the end of a dialogue line starts a new line by the same speaker; a second Enter returns to `@stage`.
    - On an empty line, **Tab** cycles flags, unless a ghost suggestion is showing (25b.4).
  - Section headers can be folded.
  - The "open" toggle per section shows as a violet lock icon.
  - It saves on change (one undo step per idle burst), like M20's editors.
- **Tests (end of step):** vitest on `flags.ts`, the key bindings and decorations; e2e covering typing a whole scene with only the keyboard.
- **Done criteria:** the author writes the example scene without touching the mouse.

### Phase 25b.4: Ghost suggestions
- **Objective:** the author's inline auto-suggest.
- **Deliverables:**
  - **A CodeMirror extension (`ghost.ts`)** that renders a pending suggestion as faint (low-contrast, violet-tinted) inline text, at its anchor in the block under the cursor:
    - **An insertion** shows the proposed text as ghost text at the anchor.
    - **A replacement** shows the old text faded and struck through, followed by the ghost text.
    - **A new block** shows as a faint whole card.
  - **Keys:**
    - **Tab** accepts, calling `screenplay.resolve accept`.
    - **Esc** dismisses.
    - **Any typing** in that block marks the suggestion *ignored* and hides it.
    - Agents see `ignored` and `dismissed` outcomes, and must not re-suggest the same text for the same block.
  - **Suggestions away from the cursor:** a violet margin dot, **Alt+]** / **Alt+[** to jump between them, and a "Suggestions" side list with accept and dismiss, the role badge and the rationale on hover.
  - Only one ghost shows at a time: the one nearest the cursor in the current block.
  - **Quiet by design:** no pop-ups, no sound, and the ghost never moves the caret.
- **Tests (end of step):**
  - vitest on the ghost state machine: show, accept, dismiss, ignore-on-type, stale, Tab precedence over flag cycling.
  - e2e: an agent suggestion arrives while the human is typing in another block, the human jumps to it, and Tab accepts it.
- **Done criteria:** the author tries it on the example and signs off on the feel.

### Phase 25b.5: Live sync and presence
- **Objective:** see the crew working without losing your own typing.
- **Deliverables:**
  - The tab listens for `file`, edit and suggestion events.
  - Remote block edits in open sections merge in at block level.
  - A conflict on the block the human is editing shows the M18 code-tab banner (Reload or Overwrite) from `code/sync.ts`.
  - Presence dots show for agents, plus a "writing…" marker on open sections an agent is editing.
- **Tests (end of step):** remote edits in another block don't disturb the caret or the undo stack; a conflict on the same block shows the banner.
- **Done criteria:** the human types while an agent writes in an open section, and nothing is lost.

### Phase 25b.6: Writing helpers
- **Objective:** the small tools screenwriters rely on.
- **Deliverables:**
  - An outline panel with sections, a beat count, and click-to-jump.
  - A cast list with lines per character.
  - A runtime estimate from the words per minute of dialogue plus stage beats. It is shown per section, and in total against a target length.
  - A "send to crew" action that creates a Studio task for the cinematic director with the script's version (M25c).
- **Tests (end of step):** the runtime estimate on fixtures; the cast list counts.
- **Done criteria:** the outline, cast list and runtime update live while typing.

### Phase 25b.7: The Dailies tab (review)
- **Objective:** the single most important human surface after the script, used for review at every stage after writing.
- **Deliverables:**
  - A `dailies:<cinematic>` tab showing a contact sheet of shots from `cinematic.render` and playback of the playblast or encoded MP4 (frames and WAV if there's no ffmpeg).
  - **Timecoded notes:** clicking on the playback or a still opens a note pinned to the shot and timecode. The note becomes a Studio task routed by the cinematic director (M25c `review.note`).
  - A take picker for slots with alternatives, side by side, with one key to pick each.
  - Stage-lock badges (M25c 25c.3).
- **Tests (end of step):** a note becomes a task with the right shot and timecode; picking a take calls `cinematic.take_select`; e2e on a fixture render.
- **Done criteria:** the author reviews a fixture playblast and leaves notes that turn up as tasks.

### Phase 25b.8: A cinematic timeline view (read and scrub)
- **Objective:** see the film's structure and its link back to the script.
- **Deliverables:**
  - A `cinematic:<path>` tab built on M20's timeline model and transport.
  - Shots, tracks and takes shown as lanes, with scrubbing through engine-rendered frames (M20 preview streaming).
  - Selecting a shot highlights its source blocks in the screenplay tab, and the reverse.
  - Editing is left to agents through `cinematic.apply` for now. Direct editing is a follow-up.
- **Tests (end of step):** the lane layout from a fixture cinematic; script↔shot cross-highlighting.
- **Done criteria:** a scrub through the example shows the right shot for every script block.

## Milestone gate
`tests/gates/m25b.rs` plus the editor e2e specs (`just gate M25b`).
1. The format round-trips the fixture, and ids survive edits.
2. Agent edits are refused outside open sections. An accepted suggestion is a human commit that names the agent, and undo restores it.
3. **E2E:**
   - Type a scene with flags from the keyboard.
   - An agent suggestion arrives as ghost text.
   - Tab accepts it, Esc dismisses another, and typing ignores a third.
   - The agent's view of the outcomes is correct.
4. A Dailies note becomes a task with its shot and timecode.
5. Every existing editor unit and e2e test passes, and the author has seen screenshots of each step.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Tab overload (indent, flag cycling, accept) | One rule: Tab accepts when a ghost shows, otherwise it cycles flags on an empty line; there is no indentation in screenplays |
| Agents spam suggestions | A rate limit per role and block, the ignored/dismissed memory, and a per-section "quiet" toggle |
| Concurrency bugs between human typing and remote edits | Block-level ops with a base version, so remote changes never touch the block being typed in; the banner handles real conflicts |
| Plain text instead of RON breaks convention | A deliberate exception, recorded in ADR-0521 |

## Open questions
1. **Extra flags:** `@note` (a writer's comment, not part of the film) and `@transition` (CUT TO:, FADE OUT). I recommend `@note` now and `@transition` folded into `@direction`.
2. **Timeline words:** should the timeline view use Unreal's Sequencer words (Level Sequence, Camera Cuts, Shots), as M20 does for its editors? I recommend yes, in the UI only.
3. **Fountain export**, for sharing with human screenwriters: I recommend it as a follow-up.

## ADRs to write (block 0520–0539)
- **0521:** the screenplay format (plain-text `@flag` blocks, stable ids, sections and `open`) and co-writing (agents suggest; ghost text with Tab, Esc and typing; resolution recorded and attributed).

## Effort estimate
| Step | Estimate |
|---|---|
| 25b.0 Refinement and mock-up | 1 day |
| 25b.1 Format | 2–3 days |
| 25b.2 API and suggestions | 3–4 days |
| 25b.3 Tab | 4–5 days |
| 25b.4 Ghost suggestions | 3–4 days |
| 25b.5 Live sync | 2–3 days |
| 25b.6 Helpers | 2 days |
| 25b.7 Dailies | 4–5 days |
| 25b.8 Timeline view | 3 days |
| Gate | 1 day |

## As built
(Filled in as each step lands.)

## References (clean room)
- Public screenplay-format conventions (scene headings, action, character cues, parentheticals) as taught in screenwriting guides. The Fountain plain-text screenplay syntax was consulted for conventions only.
- CodeMirror 6 documentation (decorations, widgets, keymaps).
- Epic's public Sequencer documentation, for UI words only, if open question 2 is accepted.
