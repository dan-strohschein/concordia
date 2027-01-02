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
| `m7-crowd` | 100,000 walkers: 1,000 behavior trees lead groups of 100, which find their way and avoid each other. **Rigid figures, not animated** (280 triangles, 40 past 30 m); far ones update less often | 1920 × 1080, GI high, ray tracing | 30.8 (about 33 fps) | 30.3 to 30.7 | 19.2 to 20.1 + 7.8 | 21.4 | 2027-01-01, three runs of 60 frames |
| `lamplight-play` | The Lamplight town in play, its 12 lamps not yet lit; the moon casts shadows, and the lamps are set to | 1280 × 720, GI high | 10.9 (about 92 fps) | 5.8 | not split out | 10.7 | 2027-01-01, two runs |
| `lamplight-night` | The same town and camera path, not in play | 1280 × 720, GI high | 10.1 (about 99 fps) | 1.4 | none | 10.1 | 2027-01-01, two runs |
| `lamplight-play-low` | `lamplight-play` at the low settings | 1280 × 720, low | 9.0 (about 111 fps) | 4.1 | not split out | 4.4 | 2027-01-01, two runs |

What Lamplight's shadows cost, measured the same hour with the same program: without them the GPU took 8.5, 8.1 and 2.9 ms in the three scenes, so they add about 2 ms at high and 1.5 ms at low. With lamps lit the cost isn't measured yet. The same work's fix for light leaking past wall joints costs nothing measurable: `m9-atrium-high` took 6.97 ms before and 6.95 after, `m11-brazier-hall` 7.69 and 7.67 (two runs each).

## Still to measure

- Lamplight with its lamps lit.
- `m7-crowd` at 10,000 walkers, with the corrected tool.
- An animated crowd: skinned, animated characters near the camera with simpler ones behind them (M7).
- The other performance scenes, again at M7's close.
- All of them on the M3 Pro, at the high and medium GI tiers, including the crowd at 10,000 and 100,000.
