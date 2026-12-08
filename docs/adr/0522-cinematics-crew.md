# ADR-0522: The cinematics crew
- Status: Proposed (M25 planning, the author's decisions 2026-12-08)
- Date: 2026-12-08
- Builds on: ADR-0073 (tool budgets per role), ADR-0080 (Studio enforcement), ADR-0083 (the Studio panel and launcher), ADR-0087 (Studio file format), ADR-0520, ADR-0521

## Context
A cinematic needs a film crew rather than a game team: different roles, different tools and a different pipeline. Creative work also needs human taste at the right moments, without the human doing the labour.

## Decision
1. **Studio team profiles.**
   - A project may hold several teams, each with its own `team.toml`, roster, skills, director and gates: the default team plus `studio/teams/<name>/`.
   - `studio sync` generates them all.
   - A session is led by one team's director.
   - Role ids are namespaced when they collide.
   - Profiles extend the existing types; they are not a parallel implementation.
2. **The crew roster:**
   - cinematic-director (lead; writes nothing)
   - screenwriter
   - storyboard-artist
   - cinematographer
   - character-animator
   - facial-animator
   - lighting-artist
   - sound-editor
   - composer
   - film-editor
   
   Each role is under the per-role budget, and none holds the whole tool list.
3. **Production stages, cheap before expensive:** treatment, script, storyboard, animatic, performance, sound and score, light and final. Each ends at a gate, which is human at the taste-heavy stages.
4. **Locks are gates.**
   - After **script lock**, locked sections need a human for edits and suggestions.
   - After **picture lock**, timing edits to a cinematic need a human.
   - The StudioGate enforces both server-side.
5. **Notes become tasks.** `review.note` (shot plus timecode plus text) creates a task that the cinematic director routes. A note resolves when its task closes.
6. **Alternatives at taste-heavy steps.** Roles deliver several takes. The human picks in Dailies, and the picks plus a per-cinematic taste-notes file feed later prompts.

## Consequences
- The Studio panel gains a team switcher, and each task belongs to a team.
- Single-team projects are unchanged.
- M25d measures the human's time per stage, to check that this pipeline really saves it.
