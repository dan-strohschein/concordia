# M17: Unity import
Status: Planned (split from M5 by the author, 2026-12-03; ADR-0127) · Depends on: M5 (interchange v1 and its report, lowering and deterministic ids; `concordia-translate`; the licence report; 5.0's UV model) · Detail level: **Outline; needs refinement when it starts** · Estimated effort: ~9 weeks (range 7–12), author plus agents

> At M5's refinement the author scoped M5 to Godot and Unreal and moved Unity here. The phase text below lives in [M5's outline](M5-bring-your-game.md) and is refined when M17 starts, against M5 as built.

## Goal & context
Bring a Unity project over with little fuss, through M5's engine-neutral interchange v1: a direct reader for Force Text Unity projects, an optional Unity editor package for what the YAML can't express, C# translation tooling for the user's own agents, and Unity licence evidence.

## Scope (from M5's outline)
- M5 outline 5.2's Unity half: `examples/unity-sample/` (Unity 6 LTS, URP, Force Text), the Unity fixture captures, and `just export-fixtures unity`.
- M5 outline 5.3: the Unity project reader (YAML splitter, `.meta` GUID database, class-id registry, reference resolution, serialization detection).
- M5 outline 5.4: scenes, prefabs (instances, variants and overrides, lowered as M5's ADR-0122 flattens them), components, materials (Standard, URP and HDRP Lit → Substrate, channel repacks), models, including OBJ import (`tobj`), and textures (PSD composite).
- M5 outline 5.5: Animator controllers and clips, the `tools/unity-exporter` UPM package, behaviour traces.
- M5 outline 5.7's C# half: `tree-sitter-c-sharp` front end, `maps/unity-api.map.ron`, the `port-unity-script` skill, PickupSpinner's committed translation.
- M5 outline 5.8's Unity licence evidence (Asset Store cache, UPM manifests).
- M5 outline 5.6's experimental `.uasset` reader (feature `experimental-uasset`), held here until its legal review (M5 OQ3).

## After M17
Windows support, M19's phase 19.7 (draft PR #669), comes next (author, 2026-12-27; M19 D19).

## Milestone gate (outline)
M5 outline gate items 1 (`m5_unity_import`, renamed `m17_unity_import`), 3 (the translated PickupSpinner replay) and 4's Unity half, on Linux/Vulkan.

## Open questions
1. Is the `.uasset` reader still wanted, or does it go to the backlog?
2. Unity 2021.3 best effort, or 2022.3 and 6000.x only?

## Notes
- **Lightmap UVs (from M15 15.2c):** a model's "Generate Lightmap UVs" maps to the engine's `uv1: generate` (as Godot's Static Lightmaps does, `IxAsset.generate_uv1` since interchange 1.8), and its `secondaryUVPackMargin` to the unwrap's padding. The padding is the fixed `UV_PADDING_TEXELS` today, so a non-default margin is reported Approximated unless a padding setting exists by then.

## ADRs to write
Block 0360–0379: Unity reader and prefab semantics; the Unity exporter package.
