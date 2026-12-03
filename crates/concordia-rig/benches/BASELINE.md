# concordia-rig benchmark baseline

Command: `cargo bench -p concordia-rig --bench solve -- --warm-up-time 1 --measurement-time 3` (release). Median of criterion's estimate. Record the machine, its load average and the date with each run; perf runs only in a solo window (M12 rule).

## Solvers (`benches/solve.rs`, 12.3)
- `two_bone`: one solve of a leg-like chain (0.45 m bones) toward a reachable target, with a pole.
- `fabrik_12_joints_10_iterations`: a curling 12-joint chain (11 bones of 0.25 m), unconstrained, tolerance below f32 resolution so all ten iterations run; includes copying the chain.
- `ccd_12_joints_10_iterations`: the same chain and target, ten CCD sweeps (11 joint steps each).

Measured 2026-12-03 (12.0b, solo window, load average under 5 at the start): Linux, Intel i7-13700KF (24 threads), release.

| Benchmark | Time (median) |
|---|---|
| `two_bone` | 128.0 ns |
| `fabrik_12_joints_10_iterations` | 2.716 µs |
| `ccd_12_joints_10_iterations` | 7.723 µs |

## Whole rig and spike 2 (`benches/rig.rs`, 12.0b)
Command: `cargo bench -p concordia-rig --bench rig -- --warm-up-time 1 --measurement-time 3`. The gate's mannequin rig (`examples/m12-rig/assets/anim/rigs/mannequin.rig.ron`: 28 units, 14 controls; the plan's "30-unit biped") on the mannequin skeleton, over the walk's 48 frames.
- `mannequin_rig_solve`: one `BoundRig::solve` (fresh frame, forward event, owned pose), no controls set.
- `mannequin_rig_solve_all_controls_named`: the same with all 14 controls set by name.
- Spike 2, 1,000 instances each setting all 14 controls: `spike2_controls_named_1000` (by name, a binary search each, as `solve` does) against `spike2_controls_slot_1000` (by precomputed slot), both into one reused frame; `spike2_frame_alloc_1000` (`RigProgram::frame`, the allocation `solve` makes per instance); and whole solves, `spike2_solve_named_fresh_frame_1000` (`BoundRig::solve`) against `spike2_solve_slot_reused_frame_1000` (one reused frame, slots, the pose cloned out).

| Benchmark | Time (median) | Per instance |
|---|---|---|
| `mannequin_rig_solve` | 3.252 µs | |
| `mannequin_rig_solve_all_controls_named` | 3.592 µs | |
| `spike2_controls_named_1000` | 443.1 µs | 443 ns |
| `spike2_controls_slot_1000` | 184.8 µs | 185 ns |
| `spike2_frame_alloc_1000` | 231.3 µs | 231 ns |
| `spike2_solve_named_fresh_frame_1000` | 3.848 ms | 3.85 µs |
| `spike2_solve_slot_reused_frame_1000` | 3.145 ms | 3.15 µs |

Spike 2: named control access costs 2.4× slot access (258 ns more per instance for 14 controls, about 18 ns a name), and a fresh frame 231 ns; together a slot column with a reused frame saves 0.70 µs of 3.85 µs (18 %). Named access is not far slower over a whole solve, but the saving alone would close the one-thread bar's gap (3.36 µs against 3.33; M7 7.0i).
