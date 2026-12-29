# Test room

A room with plain shapes for judging how actors behave (M23a phase 23a.7). There is no combat: an
actor's action only flashes, swells and nudges you.

`just test-room` builds the rules and plays it.

| Key | Does |
|---|---|
| 1 | Three **swarmers**: small and fast; rush in, take short turns |
| 2 | A **brute**: slow; turns slowly, so you can get behind it |
| 3 | An **archer**: keeps its distance, moves to the side for a clear line |
| 4 | A **caller**: fetches the others, then keeps out of reach |
| 5 | A **guard**, your ally: stays near you, goes for whoever comes close |
| 6 | A **goat**: wanders, follows you, comes to dinner, runs from loud noises |
| 0 | Fifty at once |
| WASD or arrows | Walk. With the camera behind you, A and D turn |
| C | Camera: high above, or behind you |
| N, B | A loud noise; the dinner bell |
| F | A danger area ahead of you, for two seconds |
| G | Frighten everyone, or calm them (each profile's `frightened` variant) |
| T | Everyone's mind off or on |
| R | Clear the room |
| F3 | Hide or show the drawings |

**The drawings.** Orange circle: holds a turn on someone. Pale yellow line: waits for one. Cyan:
its place around someone. Purple: what it remembers, and where. Cones: what it sees, red while it
senses someone. Blue circles: how far it hears.

## Changing how they behave
Everything an actor decides is under `ai/`; the rules only show it.
- `*.profile.ron`: one kind each. Speeds, senses, actions, ranges, cooldowns. **Save one while the
  room runs and its actors change at once.**
- `*.bt.ron`: the brains. Swarmers and brutes share `skirmisher`. These load when play starts.
- How many may stand close, strike or shoot at once is on the player: `ai.TurnPools` in
  `scenes/test_room.scene.ron`.
