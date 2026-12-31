# Test arena

Small fights that test the AI (M23c), written the way a game would be: the engine knows nothing of
health, damage or enemies. The look is deliberately plain.

`just arena` builds the rules and plays it. `just arena ai_turns,ai_senses` also shows the AI's
drawings.

| Key | Does |
|---|---|
| 1 | Six **swarmers**: weak; surround you and bite in turn |
| 2 | A **brute**: a red circle warns of its slam. Step out, dodge, or interrupt it |
| 3 | Two **archers**: keep away, hide between shots, one shoots at a time |
| 4 | A **caller**: its shout brings more. It runs when you come near |
| 5 | A **guard**, your ally, against three swarmers and a brute |
| 6 | All of them at once |
| 7 | The **boss**: heavy blows; from 66% health it calls for help; from 33% it is fast and furious |
| 0 | Fifty at once, with health enough to watch |
| WASD or arrows | Walk |
| Left click or J | Quick blow |
| Right click or K | Heavy blow: slower, and interrupts whoever is winding up |
| Space | Dodge: nothing hits you for a moment |
| R, H | The same fight again; normal or hard |
| F3 | Hide or show the drawings |

Blows turn to the nearest foe by themselves. The post over each head is their health.

## How it is made
- **Deciding** is all under `ai/`: a profile for each kind, their brains, and two position queries.
- **What an action means** is in `scripts/arena-rules/src/blows.rs`: how long each blow takes, whom
  it reaches and how much it hurts. The rules hear `ai.ActStarted`, carry it out, and answer with
  `ai.ActDone`.
- **Warnings** are `ai.Danger` areas, so the guard steps out of them by itself.
- **Turns:** two may strike and one may shoot at you at once; on hard, four and two.
- **Hard** is each profile's `hard` variant, switched on for everyone with `ai.Variants`. The
  boss's phases are variants too, and it weighs calling for help against fighting by its health.
- **Who is in each fight** is in `scripts/arena-rules/src/scenarios.rs`.

The person, its walk and its materials come from Lamplight and the test room (CC0, made for
Concordia).
