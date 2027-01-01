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

## Still to measure

- `m7-crowd` at 10,000 walkers, with the corrected tool.
- An animated crowd: skinned, animated characters near the camera with simpler ones behind them (M7).
- The other performance scenes, again at M7's close.
- All of them on the M3 Pro, at the high and medium GI tiers, including the crowd at 10,000 and 100,000.
