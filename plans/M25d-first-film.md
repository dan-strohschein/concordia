# M25d: The first film (verify cinematics end to end with a real script)
Status: Planned (author decision, 2026-12-08) · Depends on: M25a, M25b, M25c (all gates passed) · Detail level: **Outline; refined at 25d.0** · Estimated effort: ~2–3 weeks of wall time, mostly crew time; about 3–5 hours of the author's time

> Part of M25 (ADR block 0520–0539): [M25a engine](M25a-cinematics-engine.md), [M25b script room](M25b-script-room.md), [M25c crew](M25c-cinematics-crew.md) and **M25d first film** (this file). This is the milestone's acceptance: the author watches the film in the game, the way M2 was accepted by playing Lamplight.

## Goal & context
The three other parts each pass their own gate. The real question is whether a human and the crew can make a good cutscene together, efficiently. M25d answers it by making one: an **original short film** that a player triggers in a small playable scene. It starts from a script the author writes in the script room with agent suggestions, and the crew takes it through every stage.

It measures **how much human time each stage costs**, and fixes or logs the friction it finds.

The film is original. Nothing comes from the port game (CLAUDE.md), and it is not a recreation of any existing film or game.

## Scope / Non-goals
**In scope**
- The example project `examples/m25-first-film/`.
- The script, the cinematic, its assets and the trigger.
- The full crew run.
- One pre-rendered hero shot.
- One Blender take.
- The scripted gate, the author's acceptance, and a retrospective.

**Not in scope**
- New engine, UI or crew features. Gaps found go into the backlog, unless they block, in which case they're fixed in the part they belong to, with a note here.
- Feature-film length.

## Dependencies (what must already exist, from which milestone)
- **M25a, M25b and M25c gates passed.**
- **Characters:** two rigged characters with face shape keys. They come from `gen` and the Blender bridge, or from an imported CC0 or CC-BY asset with its licence recorded (M5's licence report).
- **The author's recorded scratch VO** (a phone recording is fine), or text-timed lines without VO.

## Crates, modules & directories (created / touched)
**New in `examples/m25-first-film/`:**
- `scripts/first-film.screenplay`
- `cinematics/first-film.cinematic.ron`
- `scenes/`
- `audio/`
- `anim/`
- `README.md`

**Tests:**
- `tests/gates/m25d.rs`
- goldens under `tests/golden/m25d/`
- a replay under `tests/replays/m25d/`

**Retrospective:** `plans/M25d-first-film.md`, in its As built and Retrospective sections.

## Phases
### Phase 25d.0: Refinement
- **Objective:** lock the brief.
- **Deliverables:**
  - A one-paragraph premise written by the author. The working brief is about 60–90 s long, with two characters, one setting, 6–10 shots, 6–12 dialogue lines and one trigger.
  - Success criteria and a time log template.
- **Done criteria:** the author approves the brief.

### Phase 25d.1: Write it (stages 1–2)
- **Objective:** the script, co-written in the script room.
- **Deliverables:**
  - The author writes the treatment and part of the script.
  - The screenwriter suggests (ghost text). The author accepts, dismisses or ignores. One section is marked `open` for the screenwriter to draft directly.
  - Script lock.
- **Measured:**
  - the author's minutes
  - suggestions made, and how many were accepted, dismissed or ignored
  - the number of re-suggestions (it should be zero)
- **Done criteria:** a locked script that the author is happy with.

### Phase 25d.2: Board and cut (stages 3–4)
- **Objective:** storyboard stills, then a timed animatic, reviewed in Dailies.
- **Deliverables:**
  - Grey-box blocking and stills.
  - An animatic with scratch VO and temp music.
  - Timecoded notes routed to roles.
  - Picture lock.
- **Measured:** the author's minutes per review round, the number of rounds, and the misrouted notes.
- **Done criteria:** picture lock.

### Phase 25d.3: Perform (stage 5)
- **Objective:** body and face performance.
- **Deliverables:**
  - Body takes from library clips, retargeted where needed.
  - Faces and lip sync from the VO.
  - **One hero beat keyed in Blender** through the round-trip, as one of 2–3 alternatives. The author picks takes in Dailies.
- **Measured:** the author's minutes, the takes made versus picked, and the Blender round-trip time.
- **Done criteria:** every slot has an active take.

### Phase 25d.4: Sound, light and final (stages 6–7)
- **Objective:** the finished film.
- **Deliverables:**
  - VO, foley, score and the mix with ducking.
  - Lighting and grading.
  - **One hero shot pre-rendered** (path-traced) and played as video inside the live cinematic.
  - The trigger and the handoff wired into a small playable scene.
  - Final approval.
- **Done criteria:** the author approves the final.

### Phase 25d.5: Gate, acceptance and retrospective
- **Objective:** prove that it works and learn from it.
- **Deliverables:**
  - The scripted gate (below).
  - The author plays the scene, triggers the film and watches it.
  - **A retrospective:**
    - the author's total minutes per stage, against the crew's effort
    - the friction list, with each item fixed or put in the backlog
    - what to change in roles, skills or stages
- **Done criteria:** the gate is green, the author accepts the film, and the retrospective is written.

## Milestone gate
`tests/gates/m25d.rs` (`just gate M25d`), run on `examples/m25-first-film/`:
1. The screenplay parses, and every `@dialog` block links to a `.line.ron` and a shot. Every shot links back to at least one block.
2. In a replay, walking into the trigger plays the film. Skip works, and control and state hand back to the player.
3. Golden stills at fixed timecodes, one per shot.
4. The offline audio render is bit-identical, and ducking is present under the lines.
5. The pre-rendered hero shot plays inside the live film, with signals matching live mode and A/V drift under one frame.
6. The Blender take's provenance is recorded. Its re-import test is skipped without Blender.
7. **The author's acceptance:** they watch the film in-game. It is recorded in As built.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Character assets with good faces are hard to source | Decide at 25d.0: CC0 or CC-BY imports with recorded licences, or `gen` + Blender characters with simpler faces |
| The film exposes big gaps late | Allow blocking fixes in the owning part; everything else goes to the backlog via the retro |
| Taste is subjective | The author is the judge; the gate checks function, and acceptance checks quality |
| Path-traced frames are slow on the dev Mac | Only one hero shot, rendered resumably and overnight if needed |

## Open questions
1. **Voice:** the author's own scratch VO, or text-timed lines only? I recommend the author's recordings, since lip sync needs audio.
2. **Should the film ship** as a sample in the repo (with licence-clean assets) or stay local? I recommend shipping it as the cinematics showcase example.

## ADRs to write
None expected. The findings amend ADR-0520–0522 if needed.

## Effort estimate
| Step | Estimate |
|---|---|
| 25d.0 Brief | 0.5 day |
| 25d.1 Script | 1–2 days |
| 25d.2 Board and cut | 2–3 days |
| 25d.3 Performance | 3–4 days |
| 25d.4 Sound, light and final | 3–4 days |
| 25d.5 Gate and retro | 1–2 days |

## As built
(Filled in as each step lands.)

## Retrospective
(Filled in at 25d.5: the author's time per stage, the friction list, and changes.)
