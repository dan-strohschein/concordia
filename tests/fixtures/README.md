Test fixtures. `wasm/<name>/` holds standalone WASM guest crates built by `just wasm`.

- `fbx/`: FBX import fixtures (see its README).
- `audio/`: `tone-440.ogg` (M2 2.7a.1): 1 s of a 440 Hz sine at amplitude 0.5, mono, 48 kHz, made by `tools/fixtures/make_audio.sh` (Python's stdlib writes the WAV, `oggenc` encodes it; the output is byte-identical run to run).
- `m3-studio-game/`: the M3 gate's fixture game (3.9b): a player tagged `player` at the origin, a door tagged `door` at (0, 0, 10), a WASM gameplay module `scripts/player_controller/` (a standalone crate with its own lock, built per copy by `concordia_tests::m3_fixture`) with a seeded bug (`speed * dt * dt`), its playtest, task T-0001 for the gameplay programmer, the default Studio roster (one of each role) and `fix.patch` (the known-good fix, used only by the scripted gate).
- `lut/warm_17.cube` (M16 16.3a): our own warm grade, a 17³ `.cube` 3D LUT (red lifted, blue lowered, through mild power curves), made by `tools/fixtures/make_lut.py` (byte-identical run to run).
- `character/`: the original fixture character (M2 2.4.5): a 17-bone box mannequin with five clips, its sidecar with clip events, and a five-state `.animgraph.ron` (see its README).
- `godot/oracle/`: Godot 4.7.2's captures of `examples/godot-sample` (M5 5.3): `scene_bounds.json`, `probe.json` and `trace.json`, written by `tools/godot-oracle/run.sh sample` (`just godot-sample`; see `tools/godot-oracle/README.md`).
- `godot/external_gltf/` (M21 21.1): a hand-made Godot project whose scene instances a text `.gltf` (one red-textured triangle) with an external buffer (`tri%2Bdata.bin`, a percent-encoded name) and an external texture in `../textures/`.
- `fixtures.lock.ron`: per generated fixture set, the SHA-256 of its inputs and outputs, the editor and the date (M5 5.3, ADR-0126; `concordia_tests::fixtures_lock`). `godot_fixtures_lock_matches_generator_sources` fails with the set's regenerate command when either side drifts.
