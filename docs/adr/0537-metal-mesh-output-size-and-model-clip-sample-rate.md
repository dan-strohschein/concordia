# ADR-0537: The Metal mesh output size, and model clips baked at a sample rate
- Status: Proposed (M21 21.102, 2026-12-22)
- Date: 2026-12-22
- Builds on: ADR-0045 (Slang toolchain), ADR-0102 (model import settings)

## Context
- **Mesh output size.** On an Apple M3 Pro, Metal refused the forward mesh pipeline: "Total mesh size (34816) exceeds the maximum mesh size allowed (32768)". `meshlet_mesh` declares 128 `VsOut` vertices and no per-primitive data. Slang's MSL lays `VsOut` out as C does. A `float3` takes 16 bytes, and a lone flat `uint` placed before a vector pads to 16. The 17 interpolated fields plus the flat integers come to 272 bytes, and 128 × 272 = 34816. Apple's WWDC22 talk on mesh shaders gives a budget for the whole `metal::mesh` (vertex and primitive data). The measured error fits `NV · sizeof(V) + NP · sizeof(P)`, with the index buffer not counted. Every meshlet forward draw on Metal failed with it.
- **Clip sample rate.** Godot's scene importer bakes a model's animation curves at `animation/fps` (default 30) into keys with linear interpolation (`ResourceImporterScene` docs). Measured on Godot 4.6.3: the keys of a 60 fps, linear glTF clip whose keys start at 1/60 s sit on a grid from 0, every 1/30 s, with one last key at the clip's end (1.51667 s gives 47 keys). Godot then drops keys with an optimiser that is lossy, and whose rule isn't documented. Until now the engine played the source keys and only reported the bake's difference (21.90). Unreal's FBX import has a "Custom Sample Rate" that resamples the clips the same way.

## Decision
1. **`VsOut` keeps its flat integers last and together** (`has_uv1`, `instance`, `lod`, `pass`, `ids`): 14 vector slots, then 24 bytes of integers, which comes to 256 bytes and 32768 for 128 vertices. No field and no meshlet size changes. Vulkan matches the varyings by location within the same struct, so the output is unchanged. `concordia_shaders::metal_mesh_bytes` computes a mesh function's output from its MSL (its `metal::mesh<V, P, NV, NP>` and V's and P's MSL layout), and `METAL_MAX_MESH_BYTES` is 32768. On Linux, tests check every mesh entry (the renderer's forward and shadow mesh stages, and the RHI conformance suite's mesh stages) against it.
2. **A model's `sample_rate` setting** (`concordia_import_model::ModelSettings`, 0 < rate ≤ 1000, `check_sample_rate`) bakes every clip with `concordia_anim::bake_clip`. Each channel gets keys every 1/rate s from 0 up to the clip's end, plus the end itself, sampled as the engine plays the source. Linear and cubic channels become linear, and step channels stay step. Morph weights are kept as they are. The clip's `frame_rate` records the rate. The glTF and FBX importers apply it.
3. **Interchange 1.71: `IxAsset.sample_rate`** lowers to the model sidecar's `sample_rate`. A rate on an asset that isn't a model, or one out of range, is reported Dropped. The Godot importer writes `animation/fps` (30 when it isn't written) on every model with clips. It reports Info with the bake's measured change from the source keys and notes Godot's key optimiser, which the engine doesn't imitate.
4. The 21.90 measurement (`bake_fps.rs`) uses the same `bake_channel`, so there is one sampler.

## Consequences
- The forward mesh pipeline fits Metal's budget exactly, with no room left: a new `VsOut` field must come with packing, and the test catches one that doesn't. The final check happens on the Mac.
- Godot models with clips play the clips baked at their import rate, as Godot does, with keys starting at 0. A model keyed at 60 fps loses its odd keys, as in Godot.
- Godot's optimiser drops keys after its bake, with a bounded error. The engine keeps every baked key, so a curve can differ from Godot's by that error.
- Sidecars of animated Godot models gain `"sample_rate"`.
