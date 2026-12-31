# M25c: The cinematics crew (a second Studio team, production stages, notes become tasks)
Status: Planned (author decision, 2026-12-08; ADR-0522 Proposed) · Depends on: M3 (Studio: roles, team config, gates, `studio sync`, StudioGate), M25a (the `cinematic.*`, `dialogue.*` and `blender.*` tools), M24a (`face.*`, 24a.2), M25b (`screenplay.*`, suggestions, Dailies) · Detail level: **Outline; refined at 25c.0** · Estimated effort: ~3–4 weeks, author plus agents

> Part of M25 (ADR block 0520–0539): [M25a engine](M25a-cinematics-engine.md), [M25b script room](M25b-script-room.md), **M25c crew** (this file) and [M25d first film](M25d-first-film.md). 25c.1 (team profiles) can start at any time; the roles need M25a and M25b's tools. **Not test-first** (the author's decision, 2026-12-07): tests are added at the end of each step.

## Goal & context
A cinematic needs a film crew, not a game-dev team: a director, a writer, a cinematographer, animators, a sound editor and an editor, all working on one piece toward one picture. The author sees this as **an entirely different team of agents with a different set of tools**.

Studio today has one team (`roster/team.toml`, roles in `roster/agents/*.md`, ADR-0087). It has per-role tool scopes and budgets (ADR-0073), gates (`gate.rs`) and enforcement (`concordia-mcp/src/studio.rs`, ADR-0080).

M25c adds **team profiles**, so a project can have a game team and a cinematics crew with different directors, rosters, tools and gates. It also gives the crew a production pipeline built for human guidance:
- **Cheap before expensive:** words, then stills, then rough motion, then polish.
- **Lock as you go:** a locked stage changes only with the human's approval.
- **Alternatives at taste-heavy steps:** picking from three beats describing one.
- **Timecoded notes become routed tasks.**

## Scope / Non-goals
**In scope**
- Team profiles in Studio.
- The cinematics roster: ten roles, with skills and scopes.
- Stage templates, stage locks as gates, and notes → tasks routing.
- Alternatives (takes).
- Craft skills.

**Not in scope**
- New engine features (M25a) and UI (M25b).
- Runtime AI in shipped cinematics.
- Any API-keyed generation: rule zero holds, and generation providers stay opt-in plugins.

## Dependencies (what must already exist, from which milestone)
- **M3:** `concordia-studio`:
  - `role.rs`, `team.rs`, `roster.rs`, `gate.rs`, `scope.rs` and `policy.rs`
  - `claude_code/agents.rs`, the generator
  - hooks
  - the StudioGate in `concordia-mcp/src/studio.rs`
  - the Studio panel (ADR-0083)
- **M25a:** the cinematic, dialogue, capture and Blender tools.
- **M24a:** the face tools (24a.2).
- **M25b:** the screenplay and suggestion tools, and Dailies notes.

## Crates, modules & directories (created / touched)
**Touched in `concordia-studio`:**
- `team.rs`: profiles.
- `roster.rs`: per-profile rosters.
- `claude_code/agents.rs` and `claude_md.rs`: per-profile generation.
- `gate.rs`: stage-lock gates.
- A new `stage.rs` module: stages, locks and templates.
- A new `notes.rs` module: notes → tasks.

**New roster files:**
- `crates/concordia-studio/roster/teams/cinematics/team.toml`.
- `crates/concordia-studio/roster/teams/cinematics/agents/*.md`.
- `crates/concordia-studio/roster/teams/cinematics/skills/`.

**Also touched:**
- `concordia-mcp`: role budgets and the `review.*` tools.
- The editor Studio panel: a team switcher.

**Tests:** `tests/gates/m25c.rs`.

## Phases
### Phase 25c.0: Refinement and ADR
- **Objective:** refine the plan and write ADR-0522.
- **Deliverables:** the refined plan, ADR-0522, and the final role list and scopes.
- **Done criteria:** the author approves.

### Phase 25c.1: Team profiles
- **Objective:** more than one team per project, without duplicating Studio.
- **Deliverables:**
  - A project's `studio/` can hold `team.toml` (the default team) plus `teams/<name>/team.toml` with its own `agents/` and `skills/`.
  - Role ids are namespaced per team where they collide (for example, the game team's `sound-designer` and the crew's `sound-editor` stay distinct).
  - `concordia studio sync` generates every team's subagents. Each team's director is its own lead agent, and the Claude Code launcher (ADR-0083) asks which team leads the session.
  - The Studio panel gets a team switcher, and each task belongs to a team.
  - Extend `Team`, `Roster` and `RoleSpec`; do not copy them (no parallel version).
- **Tests (end of step):** two profiles load; a role-name collision is refused with a clear message; generated `.claude/agents` hold both teams; existing single-team projects are unchanged (`tests/roster.rs` stays green).
- **Done criteria:** a fixture project syncs a game team and a crew, and each director sees only its own team.

### Phase 25c.2: The cinematics roster
- **Objective:** ten roles with tight scopes, each under the per-role budget (55k, ADR-0073).
- **Deliverables:** one role file each, plus skills.

| Role | Job | Write paths | Key tools |
|---|---|---|---|
| **cinematic-director** (lead) | Breaks the script into shots and tasks, routes notes, runs stage reviews. Writes nothing itself | none | task_*, studio_*, screenplay_read, cinematic_get, review_* |
| **screenwriter** | Treatment, script and dialogue. Suggests in the script room; writes only in open sections | `cinematics/**/*.screenplay` | screenplay_*, project_files |
| **storyboard-artist** | Grey-box blocking, stills and the animatic | `cinematics/**` | cinematic_apply/evaluate/render, scene reads, capture_screenshot |
| **cinematographer** | Cameras, lenses, framing, DoF, cut points | `cinematics/**` | cinematic_apply/evaluate/render, render_set_*, component reads |
| **character-animator** | Body performance: library clips, retargeting, IK, Blender takes | `cinematics/**`, `anim/**` | anim_*, rig_*, cinematic_apply, blender_layout_export/take_import |
| **facial-animator** | Faces, visemes, eyes, lip sync | `cinematics/**`, `anim/**` | face_*, dialogue_get, cinematic_apply, blender_* |
| **lighting-artist** | Shot lighting and grading | `cinematics/**`, `scenes/**` | light and material tools, render_set_*, cinematic_apply |
| **sound-editor** | VO placement, foley, ducking, the mix | `cinematics/**`, `audio/**` | audio_*, dialogue_*, cinematic_apply |
| **composer** | Score cues timed to cuts | `audio/**` | gen, audio_* |
| **film-editor** | Pacing, continuity, trigger and handoff tests; approves stages for the crew | none (reviews) | cinematic_render/evaluate, replay_*, assert_eval, task_approve/reject |

- **Tests (end of step):** `role_tool_budget.rs` covers the crew's roles; `tests/roster.rs` checks prompts, skills and scopes; no role holds the whole tool list.
- **Done criteria:** `studio sync` generates the crew and the budget test passes.

### Phase 25c.3: Production stages and locks
- **Objective:** the pipeline that spends human attention where it is cheapest.
- **Deliverables:**
  - The stages, recorded per cinematic in its Studio state:

| Stage | The crew delivers | The human does | Gate |
|---|---|---|---|
| 1. Treatment | A one-page `@treatment`, mood references, the trigger and the game state | Approve or redirect | `human` |
| 2. Script | The full screenplay (co-written in the script room) | Write, accept or dismiss suggestions | `human` |
| 3. Storyboard | 6–20 stills of grey-box blocking from real cameras | Notes per still | `human` or `film-editor` |
| 4. Animatic | A timed playblast with scratch VO and temp music | Timecoded notes, then **picture lock** | `human` |
| 5. Performance | Body and face takes, 2–3 alternatives on hero beats | Pick takes in Dailies | `human` |
| 6. Sound and score | VO, foley, score, mix | A listen pass | `film-editor` or `human` |
| 7. Light and final | A lit, graded final, plus trigger and handoff tests | Final approval | `human` |

  - **Locks are gates:**
    - After picture lock, `cinematic.apply` edits that change timing (shot ranges, cut points) need `human`.
    - After script lock, `screenplay.edit` and `screenplay.suggest` on locked sections need `human`.
    - The checks are enforced server-side by the StudioGate.
  - Task templates per stage, which the director instantiates.
- **Tests (end of step):** a timing edit after picture lock is refused for an agent and allowed with human approval; non-timing edits (lighting, takes) pass; stage transitions are recorded with the actor.
- **Done criteria:** a fixture cinematic walks through every stage in a scripted run.

### Phase 25c.4: Notes become tasks; alternatives
- **Objective:** turn the human's taste into routed work with no retyping.
- **Deliverables:**
  - `review.note {cinematic, shot, timecode, text}` (from Dailies, the script room or the CLI) creates a task for the cinematic director. The director routes it with a role suggestion based on the note's target: a camera, a performance, a sound or a cut.
  - Notes and their tasks stay linked, so Dailies shows them as resolved when the task is done.
  - **Alternatives:** at stages 4–5, a role can deliver up to N takes per slot, so the human picks rather than describes. The picks are recorded so later work matches the human's taste. A per-cinematic "taste notes" file is kept by the director and fed into role prompts.
- **Tests (end of step):** a note is routed to the right role on fixtures; take picks are recorded; the taste notes are included in later task context.
- **Done criteria:** in a dry run, three notes become three routed tasks that close and resolve their notes.

### Phase 25c.5: Craft skills
- **Objective:** give each role film craft, written from public knowledge.
- **Deliverables:** skills for each of these:
  - shot grammar: the 180° rule, eyelines, coverage, shot sizes, match cuts
  - screenplay conventions and the `@flag` format
  - dialogue pacing
  - lip-sync review
  - three-point lighting and motivated light
  - mixing dialogue over music
  - the Blender round-trip
  - stage hygiene: what to never change after a lock
- **Tests (end of step):** the roster test checks that every referenced skill exists and stays within its size limit.
- **Done criteria:** each role's skill set is reviewed by the author.

## Milestone gate
`tests/gates/m25c.rs` (`just gate M25c`):
1. Two team profiles sync, and every crew role is under budget.
2. Stage locks are enforced: an agent timing edit after picture lock is refused, and allowed after human approval.
3. Notes → tasks → resolution, with alternatives picked and recorded.
4. **A scripted crew dry run** on a stub project:
   - A treatment becomes a script.
   - It goes through storyboard stills and an animatic.
   - Then picture lock, with human approvals simulated as `human:local` calls.
   - At every stage it produces the expected artefacts.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Two teams confuse the launcher or hooks | One team leads a session; roles are namespaced; the existing tests guard single-team projects |
| The crew's tool lists exceed the budget | One `*.apply` tool per asset kind with edit enums, and schemas slimmed in M25a |
| The director routes notes badly | Routing is a suggestion the human can change in Dailies; the misroute rate is measured in M25d |
| Agents drift from the human's taste | Taste notes, take picks and locks |

## Open questions
1. Should the crew share roles with the game team (the composer, for example) or keep its own copies? I recommend its own copies, with separate scopes and prompts.
2. Should a human be able to sit in a crew role (for example, act as the cinematographer while agents fill the rest)? I recommend yes: a human-held role just takes tasks in the panel.

## ADRs to write (block 0520–0539)
- **0522:** the cinematics crew: Studio team profiles, the crew roster, production stages as gates, picture and script locks, notes become tasks, and alternatives.

## Effort estimate
| Step | Estimate |
|---|---|
| 25c.0 Refinement | 0.5 day |
| 25c.1 Team profiles | 3–4 days |
| 25c.2 Roster | 3–4 days |
| 25c.3 Stages and locks | 3–4 days |
| 25c.4 Notes and alternatives | 3 days |
| 25c.5 Craft skills | 2–3 days |
| Gate | 1–2 days |

## As built
(Filled in as each step lands.)

## References (clean room)
- Public filmmaking and screenwriting texts and courses for shot grammar, coverage and production stages; specific titles are cited in each skill's header when it is written.
