# concordia-perf: agent guide

## Purpose
Perf testing on reference hardware (ADR-0089): per-scene budgets as text, the reference machine, measured reports, verdicts that never claim a pass off the reference, and the runner that measures a perf scene through the Engine API. Per-pass timing itself lives in the RHI (timer scopes) and `concordia-render::perf` (`PassTimer`, perf mode).

## Public entry points
- `run(scene_file, &RunOptions, &dyn HostProbe) -> Run` (`Run::write(out)` writes `<out>/<name>.perf.ron`); `concordia perf run` and `just perf` call it. Since M8 8.13 (ADR-0089 as amended) it queues every warm-up and measured frame with `render.perf_frame` (offscreen, pipelined, never read back), collects them by `seq` with `render.perf_results`, then times readback apart with 30 captures.
- `PerfScene` (`tests/perf/scenes/<name>.perf.ron`: project, scene, size, optional `quality` (the player's level, M19), warm-up and measured frames, `fov_y`, camera `path`, optional `temporal` (`PerfTemporal`: backend and upscale; the runner sets it with `render.set_temporal` and captures two frames per sample, so the measured one has history; M4 4.6a), optional `play` (`PerfPlay { warmup_ticks }`: the play world, made paused with `sim.play` and `sim.pause`, one `sim.step` tick before each frame and `warmup_ticks` extra untimed frames first, so effects simulate and `sparx.*` passes are timed; M11 11.13); `pose(i, frames)`).
- `BudgetFile` / `Limit` (`tests/perf/budgets/<name>.budget.ron`; `read`, `to_text`, `validate`): `frame`, `passes` and, since M8 8.13, `transfer` (`TRANSFERS`: `readback`, which is rejected under `passes`).
- **The CPU and the frame rate (M7 7.0b):** `PerfReport` also holds `cpu` (`simulate`: the tick; `extract`: the `render.perf_frame` call that hands the world's changes over; `render`: the render thread's work without its wait for the GPU), `interval` (time between frames finishing: the rate a game would run at) and `limited_by` (`Stream`: `game` is simulate and extract on one thread, `render`, `gpu`). `BudgetFile` bounds `cpu` and `interval` too. `RunOptions::runs` measures again on fresh engines; `PerfReport::of_runs` takes each statistic's median, `spread` says how far apart the runs were, and over 10% adds an "unsteady" note.
- `ReferenceMachine` (`tests/perf/reference.ron`; `mismatch(&HostInfo)`), `HostInfo`, `HostProbe`, `machine::SystemProbe`.
- `PerfReport` / `Summary` / `report::Status` (`record(&Verdict)`), `check`, `judge`, `Verdict`, `Violation`, `Stat`. Reports carry `transfer` beside `passes`; a transfer's violation is named `transfer.<name>`.

## Invariants
- The runner describes the GPU the project renders on, through `concordia-rhi-select` (`Project::render_backend`: `CONCORDIA_BACKEND`, then `[render] backend`); it never names a backend crate (M8 8.12a).
- Only the reference machine can `Pass`. Off it the verdict is `NotReference` (with the would-be violations), even with no budget file.
- A budget bound is a positive, finite number of ms, and each limit sets at least one bound; a budgeted pass that never ran is a violation.
- Summaries: median (mean of the middle two for even counts) and nearest-rank p95; any non-finite sample makes the series invalid.
- Every perf file is canonical RON through `concordia-scene` (`tests/repo_files.rs` checks the repository's).
- The runner turns on `[render] perf_mode` in memory only; it never edits the project.
- Before opening the scene, the runner calls `gen.restore` when the project has `[gen]` (M4 4.4c), so generated files kept out of git (the canyon's meshes) are remade and checked first.
- The perf folder layout is fixed: `reference.ron`, `scenes/<name>.perf.ron`, `budgets/<name>.budget.ron`.

## How to test
`cargo nextest run -p concordia-perf`. `tests/runner.rs` and `tests/host.rs` measure the M1 gate scene and read this host on the selected backend (`CONCORDIA_BACKEND`, else the platform's; M8 8.12a); they skip without a device unless that backend is required (`CONCORDIA_REQUIRE_GPU=1` for Metal, `CONCORDIA_REQUIRE_VULKAN=1` for Vulkan). The runner tests use `common::Here`, which fills in the host fields only macOS reports, so this host can be their reference anywhere. The real measurements: `just perf` (release; reports in `target/perf/`).

## Common tasks
- **Add a perf scene:** write `tests/perf/scenes/<name>.perf.ron` (canonical; `concordia_scene::write_document` of a `PerfScene`), run `just perf` on the reference Mac, then propose `tests/perf/budgets/<name>.budget.ron` for the author to approve.
- **Re-derive budgets** (new reference machine or macOS major version): update `reference.ron`, run `just perf` three times, and propose new budget files.
- **Compare across machines, or against the reference:** fix the GPU's clocks first, since drivers lower them whenever the GPU looks idle. On NVIDIA, `sudo nvidia-smi -lgc <mhz>,<mhz>` (the card's rated boost clock, e.g. 1695 on an RTX 3090) and `sudo nvidia-smi -rgc` afterwards; reports don't record the clock (ADR-0089, M8 8.13). Locking the core clock doesn't lock the PCIe link: on the RTX 3090 it stayed at Gen 1 even with queued frames (about half the GPU busy), so transfers (`transfer.readback`, `stats.readback`) measure a slow link there; the passes don't cross it.

## Don'ts
- Don't compare GPU times across machines, or claim a pass off the reference.
- Don't put budget numbers in code.
- Don't measure with other GPU work running (tests, builds that compile shaders): the numbers drift.

## References
- Apple, "Sampling GPU data into counter sample buffers" (Metal documentation) and *Metal Feature Set Tables*; nearest-rank percentile (NIST/SEMATECH e-Handbook of Statistical Methods). No engine source consulted.

## Status
M4 phase 4.1a: budgets, the reference machine, reports, verdicts, `concordia perf run`; scenes `m1-gate` and `lamplight-night`. M4 phase 4.4c: the runner restores generated files first (`gen.restore`); scenes `m4-canyon-ground` and `m4-canyon-overhead` (no budgets yet). M11 11.13: `play` perf scenes measure the play world, so effects simulate.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
