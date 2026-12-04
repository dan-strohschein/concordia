# Unreal fixtures (M5 5.10)

`sample.ixbundle/` is the **synthetic** Unreal bundle (D11, ADR-0124/0126): what the exporter
plugin (`tools/unreal-exporter`) would write for a small courtyard, generated without an editor by
`tools/fixtures/unreal/make_bundle.py` with the plugin's own writer and property tables. Regenerate
with `just unreal-bundle`; `tests/fixtures/fixtures.lock.ron` (set `unreal-bundle`) fails CI when
the exporter or the generator changes without it.

The level (`/Game/Courtyard`, Unreal space: cm, Z up, left-handed): a ground (complex-as-simple
collision), three crates (`MI_Crate`, an instance of `M_Master` with a DirectX normal map; `Crate_3` is attached to `Crate_2`), a
three-crate simulated stack with the physical material `PM_Wood`, a pillar (capsule collision), an
orb with the "complex" noise material `M_Noise` (its GLB carries the baked texture, as the glTF
exporter writes it), an engine cube (`engine_ref:`), `BP_Door` (a trigger box whose overlap plays
a timeline that swings the door), directional, point (cd), spot (lm), rect (unitless) and sky
lights, exponential height fog, a cine camera, an ambient sound, and a 64 × 64-quad landscape with
two paint layers (Grass, Dirt) and `M_Landscape`. `oracle/bounds.json` holds the world bounds the
editor would report, computed from the GLBs' accessor bounds and the actors' transforms.

Every binary file is our own (MIT): the meshes, textures and sound come from `concordia-gen`
(`tests/src/unreal_bundle.rs`, run by `unreal_bundle_build assets`; each file's request is in
that module); the landscape maps are computed by `make_bundle.py`. There is no Unreal content, no
`.uasset` and nothing from Epic's samples.

Differences from a real export, to check on the pre-release list: names of engine content
(`/Engine/EngineMaterials/DefaultNormal`) are assumed; a real landscape also lists its
`LandscapeComponent`s; light actors may report editor-only bounds.
