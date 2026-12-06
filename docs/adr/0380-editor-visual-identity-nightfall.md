# ADR-0380: The editor's visual identity: Nightfall
- Status: Accepted (M18 18.0, approved by the author 2026-12-05; the author chose the direction in the theme lab the same day)
- Date: 2026-12-05
- Amends: `docs/design/editor-ux.md` "Look and feel (for now)" (the author's direction of 2026-11-18: a plain dark theme until a dedicated pass)
- Builds on: ADR-0004 (web panels, native viewport), ADR-0049 (the editor's job is letting a human watch and steer agents)

## Context
The editor's look was left basic on purpose: every colour is an inline hex literal, the font is the system's, and there are no icons, hover states or sound. ADR-0049 says the editor matters mainly as the place where a human watches agents work and overrides them. The look should serve that job, and the author wants it to say, at first sight, that this is an AI-first engine.

The theme lab compared three directions: **Nightfall** (a starship bridge at night), **Synapse** (graphite and magenta) and **Holo tactical** (a green military HUD). The author chose Nightfall.

## Decision
1. **Two crews, two colours.** Ion cyan `#3EE6FF` marks what the human touches: selection, focus, primary actions. Synapse violet `#A78BFA` marks what agents touch: presence, their edits, what they own, their suggestions. Each agent role keeps its own hue from `studio.roster` inside agent badges. Neither colour is used for anything else.
2. **A dark hull, three signals.** Surfaces: void `#05070D`, hull `#0B1020`, deck `#111831`, rim `#1E2A4A`. Text: starlight `#E6EEFF`, haze `#8FA0C4`, mute `#7385AB`, and faint `#5B6A8E` for disabled text only. Signals: pulse green `#3DF5A6` for live (the simulation running) and success, amber `#FFB547` for attention (questions, escalations, warnings) and plasma red `#FF4D6D` for faults. The gizmo's and the Inspector's X, Y and Z axes use plasma, pulse and cobalt `#4D8DFF`. (Amended in 18.1: the lab's ion Z failed the lightness test against the pulse Y, so Z is a blue.) (Amended in 18.6, at the author's request: icons of files and entities take a **kind colour**: folder `#E8C268`, scene `#7FDBCA`, model and entity `#8AB4FF`, material `#FF8FD1`, image `#9BE37A`, graph `#6FA8FF`, prefab `#FFA45C`, LUT `#FFD1A6`, other files `#8FA0C4`. Kind colours are never the crew or signal colours, and each meets 3:1 against void, hull and deck. Dock headers are a raised deck strip with a faint ion wash.)
3. **Tokens are the only source.** The values live in `editor/ui/src/theme/tokens.ts` and are applied as CSS variables. A test fails on any colour literal outside the theme. Every text and surface pair must meet WCAG AA contrast, and the pairs that must be told apart differ in lightness, not hue alone.
4. **Type.** Chakra Petch 600 for titles, dock headers and the wordmark; Inter 400–600 for every label and sentence; JetBrains Mono for values, paths, logs and statistics. The scale is 12, 13 (base), 15, 20 and 28 px. The fonts are bundled (SIL OFL 1.1), with no network at run time.
5. **Icons.** Phosphor (MIT), with the Light weight for tools and Duotone for agent things. Components use one wrapper, never the package directly.
6. **Hover effects, each with one job.**
   - **Ion edge:** a cyan rim and soft halo, on every control.
   - **Target lock:** corner brackets snap in, on selectable things (entities, assets, cards, nodes).
   - **Scan sweep:** one pass of light, on primary actions only (Play, Commit, Approve).
   - **Synapse glow:** a violet halo, on anything an agent made, owns or is touching now.

   Keyboard focus is a solid 2 px cyan ring, never a glow. The only looping animation is the agent-presence pulse. All motion stops under the system's reduced-motion setting. There is no `backdrop-filter`: it can't blur the native viewport layer anyway.
7. **Sound.** Cues are synthesized with Web Audio, so there are no sample files and no licences. Agent arrival or task done, escalation, agent commits (rate-limited), simulation start and stop, confirm and a refused edit are on by default. Click and hover ticks are off. Settings are per viewer, with one mute and one volume.
8. **Scope.** Dark only, with no user themes in M18. The tokens make a light theme possible later. The in-game UI (`concordia-ui`, `.theme.ron`) is not affected.

## Consequences
- Every editor screen is restyled once (M18 18.5–18.9), and colour stops being a per-component decision.
- Agents' work is visible at a glance anywhere in the editor, which ADR-0049 asks the editor to make easy.
- The UI takes four new production dependencies (Phosphor and three Fontsource font packages), checked by a new licence step in the editor's CI.
- A later light theme or high-contrast theme is a new token set, not a restyle.
