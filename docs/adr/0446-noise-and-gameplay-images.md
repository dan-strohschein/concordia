# ADR-0446: Godot-parity noise and gameplay images
- Status: Accepted (M21 gate 21.23, 2026-12-12; proposed M21 21.29, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0440 (content made at run time), ADR-0022 (permissive licences only)

## Context
The reference port builds its levels (terrain, scatter, roads) from Godot's `FastNoiseLite` and keeps masks in CPU `Image`s that it uploads as `ImageTexture`s and edits every tick. Level-generation parity needs the identical noise, to the bit. Unreal has only `FMath::PerlinNoise1D/2D/3D` and no FastNoiseLite feature set, so by the author's rule (Unreal first, Godot where Unreal has none) noise follows Godot. Unreal does have CPU images (`FImage`, texture source data, `UpdateTextureRegions`).

The official Rust port of FastNoise Lite (crates.io `fastnoise-lite` 1.1.1, MIT) is not a faithful port of the C++ that Godot 4 ships: in 3D OpenSimplex2 (noise and the domain-warp gradient) it rewrote a step into a form that is equal in exact arithmetic but rounds differently, and its cellular start distance differs. Measured against the official Godot 4.7 binary, a few 3D samples differed by a few ULPs.

## Decision
1. **Noise is a pure guest-side library.** `concordia-script-guest`'s `noise` module (`NoiseSettings`, Godot's properties and defaults; `FastNoiseLite`) runs in the module, natively and on WASM, with no WIT and no host call: noise is pure math on `+ − × ÷`, `floor` and `sqrt`, so both targets agree bit for bit.
2. **Vendor the Rust port, patched to the C++ rounding.** `third_party/fastnoise-lite` is the crates.io 1.1.1 source with four marked patches (`VENDOR.md`) that restore the C++ 1.1.x expressions. Parity is checked by a fixture the official Godot 4.7 binary writes (`just godot-noise-oracle`): every noise type, fractal, cellular option, offset and warp, in 1D, 2D and 3D, bit for bit. Writing our own port from the C++ was the alternative; the vendored port is smaller to own and the oracle guards it.
3. **Images are Unreal's `FImage` with Godot's `Image` semantics.** The guest SDK's `image::Image` quantizes and reads texels as Godot 4.7 measures, so translated masks keep their bytes. It becomes a transient texture or a patch through ADR-0440's `create-texture` and `patch-texture`; nothing new crosses to the host for CPU images.
4. **Imported textures are read from their import artifact.** `Texture2D.get_image` maps onto a synchronous `queries.texture` read (`TextureService` in `QueryServices`), answered by the assets module from the baked artifact, never from the GPU, so a replay reads the same texels. Masks that gameplay reads often should still be baked to typed data at import.

## Consequences
- Translated level generators produce Godot's terrain; the parity fixture catches any future drift (a new crate version, a different Godot).
- The vendored crate is ours to keep current; it is excluded from the workspace, so its code is not held to our lints.
- Bit parity assumes Godot's build doesn't fuse multiply-adds (x86-64 builds don't; ARM64 clang builds could differ by one ULP).
- Seamless noise images, 3D noise images, image conversion and resampling are not built yet (plan open items).
