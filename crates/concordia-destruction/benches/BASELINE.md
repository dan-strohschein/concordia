# concordia-destruction benchmark baseline

Recorded 2026-11-28 (M8 8.11e) on the reference machine (Apple M3 Pro, 18 GB), release profile, at commit `4afe623`. The machine was quiet: nothing else was building or simulating, and long-running background jobs had been stopped first. The load average fell from 6.6 (the just-finished bench compile) to 4.8 during the run.
Command: `cargo bench -p concordia-destruction --bench destruction`. These are criterion's estimates; both spreads were within ±0.7%.

The scene is a 50 × 40 brick wall (2,000 pieces, built by hand) with its bottom row anchored. A crumble field breaks every bond, at 120 Hz on 8 threads. Every piece stays live: no debris budget or lifetime applies.

| Benchmark | Time | Per tick | 120 Hz budget (8.3 ms) |
|---|---|---|---|
| `wall_breaks`: the 3 ticks in which the wall splits into 2,000 bodies | 127.7 ms | about 42.6 ms | about 5× over |
| `debris_falls`: the next second (120 ticks), with 2,000 bodies falling and colliding | 3.738 s | about 31.2 ms | about 4× over |

- **The plan's target is not met.** The target is a 2,000-piece wall breaking with simulation holding 120 Hz. Q8 says these numbers are recorded, not gated, while M7's budget recalibration is pending.
- **Real play caps the falling cost:** `max_debris` defaults to 512, which should bring `debris_falls` near a quarter of the above. Splitting all 2,000 pieces in three ticks is the bench's deliberate worst case (a crumble of every bond at once); `breaks_per_tick` (64) spreads a real collapse over more ticks.
- **Where the time goes isn't profiled yet.** Likely suspects are Jolt's step with 2,000 new bodies, compound and hull shape creation during splits, and the per-tick fragment pass.
