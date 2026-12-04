# ADR-0126: Sample projects and fixtures
- Status: Proposed (M5 refinement, 2026-12-03; completed by steps 5.3 and 5.10)
- Date: 2026-12-03

## Decision
- Every sample is content we author (MIT), produced by committed generator scripts: `examples/godot-sample/` (Godot 4.7) and the Unreal sample (`build_sample.py`). Assets come from `concordia-gen`.
- Oracle captures from the prebuilt Godot 4.7.2 binary (world bounds, probes and behaviour traces) and the synthetic Unreal bundle are committed. CI never runs an editor.
- `tests/fixtures/fixtures.lock.ron` records the generator and exporter source hashes, plus the editor version. A test fails when sources change without regenerated fixtures.
- The reference port is never a fixture. It is reached only through `CONCORDIA_PORT_SRC` and `CONCORDIA_PORT_PROJECT`, in a private gate.
