# concordia-rig benchmark baseline

Command: `cargo bench -p concordia-rig --bench solve -- --warm-up-time 1 --measurement-time 3` (release). Median of criterion's estimate. Record the machine, its load average and the date with each run; perf runs only in a solo window (M12 rule).

## Solvers (`benches/solve.rs`, 12.3)
- `two_bone`: one solve of a leg-like chain (0.45 m bones) toward a reachable target, with a pole.
- `fabrik_12_joints_10_iterations`: a curling 12-joint chain (11 bones of 0.25 m), unconstrained, tolerance below f32 resolution so all ten iterations run; includes copying the chain.
- `ccd_12_joints_10_iterations`: the same chain and target, ten CCD sweeps (11 joint steps each).

| Benchmark | Time |
|---|---|
| `two_bone` | not yet measured (the lead measures in 12.0b) |
| `fabrik_12_joints_10_iterations` | not yet measured |
| `ccd_12_joints_10_iterations` | not yet measured |
