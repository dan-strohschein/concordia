# Performance: what we measured

Recorded results of the engine's performance scenes (`tests/perf/scenes/`). Each row says what was drawn, on what, and how, so that it can be measured again. A figure nobody measured is not in the table.

## How to measure

```sh
CONCORDIA_BACKEND=vulkan target/release/concordia perf run tests/perf/scenes/<scene>.perf.ron --runs 3 --out target/perf
```

- Use a release build, with nothing else running.
- **Between frames** is the time from one finished frame to the next: the rate a game would show. The other columns overlap, so the slowest of them sets it.
- A scene that plays steps one tick for each frame, and its ticks wait for the frames drawn. Before 2027-01-01 they didn't: the simulation finished first and the timed frames had the machine to themselves, so earlier figures for such scenes are too low. Don't compare them with these.
- The budgets CI checks are in `tests/perf/budgets/`; the history and reasons are in `plans/M7-terra.md`.

## Results

Times are medians in milliseconds. Reference PC: RTX 3090, i7-13700KF, Linux, Vulkan.

| Scene | What is in it | Settings | Between frames | Render thread | Simulation + handover | GPU | Measured |
|---|---|---|---|---|---|---|---|
| `m7-strollers` | **The animated crowd.** 5,000 people walking in groups of ten on a 120 m square. Within 25 m of the camera (about 430) each is a skinned 22-bone character of 2,412 triangles with its own animation graph, blended from standing to walking by its speed; beyond, a rigid figure of 40 triangles | 1920 × 1080, GI high, ray tracing | 15.4 (about 65 fps) | 11.9 | 9.0 + 6.3 | 14.7 | 2027-01-02, three runs |
| `m7-crowd` | 100,000 walkers: 1,000 behavior trees lead groups of 100, which find their way and avoid each other. **Rigid figures, not animated** (280 triangles, 40 past 30 m); far ones update less often | 1920 × 1080, GI high, ray tracing | 33.0 (about 30 fps) | 32.8 | 25.5 + 6.9 | 20.9 | 2027-01-02, three runs |
| `m7-crowd-10k` | 10,000 of the same walkers on a 160 m square | 1920 × 1080, GI high, ray tracing | 12.6 (about 80 fps) | 5.9 | 4.2 + 0.5 | 12.3 | 2027-01-02, three runs |
| `m9-atrium-high` | The atrium, the scene Photon's cost is judged on: GI at the high tier takes 3.96 ms of the GPU's time (target 4.0) | 1280 × 720, GI high, ray tracing | 5.2 | 0.6 | none | 5.2 | 2027-01-02, three runs |
| `m9-atrium-medium` | The atrium, the scene Photon's cost is judged on: GI at the medium tier takes 5.83 ms of the GPU's time | 1280 × 720, GI medium | 7.0 | 0.6 | none | 7.0 | 2027-01-02, three runs |
| `m9-atrium-low` | The atrium, the scene Photon's cost is judged on: GI at the low tier takes 0.66 ms of the GPU's time | 1280 × 720, GI low | 2.0 | 0.4 | none | 2.0 | 2027-01-02, three runs |
| `lamplight-play` | The Lamplight town in play, its 12 lamps not yet lit; the moon casts shadows, and the lamps are set to | 1280 × 720, GI high | 10.9 (about 92 fps) | 5.8 | not split out | 10.7 | 2027-01-01, two runs |
| `lamplight-night` | The same town and camera path, not in play | 1280 × 720, GI high | 10.1 (about 99 fps) | 1.4 | none | 10.1 | 2027-01-01, two runs |
| `lamplight-play-low` | `lamplight-play` at the low settings | 1280 × 720, low | 9.0 (about 111 fps) | 4.1 | not split out | 4.4 | 2027-01-01, two runs |
| Lamplight, every lamp lit | `lamplight-night` with its 12 lamps burning at 2,400 lumens, each casting shadows | 1280 × 720, GI high | 12.1 (about 83 fps) | 1.4 | none | 12.1 | 2027-01-02, two runs |

**An earlier figure for `m7-crowd` was wrong.** On 2027-01-01 this table gave 30.8 ms (33 fps). The crowd stood still: its minds had no home to wander from, so nobody set off, and most of the work of a moving crowd wasn't there. Really walking, the same program took 173 ms. The gate now checks that the crowd walks.

`m7-strollers` has a budget file, set from this PC (the harness's reference machine is still the M3 Pro, so here it only reports).

What Lamplight's shadows cost, measured the same hour with the same program: without them the GPU took 8.5, 8.1 and 2.9 ms in the three scenes, so they add about 2 ms at high and 1.5 ms at low. Lighting all 12 lamps adds another 2.0 ms (10.1 to 12.1; the scene's file with each lamp's `intensity_lumens` set to its `lumens`, not a scene of its own). The same work's fix for light leaking past wall joints costs nothing measurable: `m9-atrium-high` took 6.97 ms before and 6.95 after, `m11-brazier-hall` 7.69 and 7.67 (two runs each).

## Still to measure

- The other performance scenes, again at M7's close.
- All of them on the M3 Pro, at the high and medium GI tiers, including the animated crowd and the walkers at 10,000 and 100,000.
