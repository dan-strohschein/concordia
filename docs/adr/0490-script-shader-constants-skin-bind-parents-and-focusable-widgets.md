# ADR-0490: Shader code in script constants, skin bind parents and focusable non-interactive widgets
- Status: Proposed (M21 21.55, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0480 (script-preloaded shaders), ADR-0485 (skin reads), ADR-0486 (widget focus modes), ADR-0484 (script focus), ADR-0457 (assets named only by path)

## Context
The reference port hit three more gaps:

1. **Gap 67: shader code in a script constant.** A script builds a shader at run time: `Shader.new()`, then `code = NAME`, where `const NAME := """shader_type spatial; …"""`. The import translates `.gdshader` files and those a script preloads (gap 47, 21.45). It does not translate code held in a constant, so the script has no material to instance. Unreal has no run-time shader compile. Its equivalent is a material asset authored beside the actor.
2. **Gap 68: a skeleton's bone hierarchy.** 21.50 gave scripts a skin's binds (`ctx.mesh_skin`) and posed bones (`ctx.skin_pose`). Nothing gives a bone's parent (`Skeleton3D.get_bone_parent`). Unreal's equivalent is `FReferenceSkeleton::GetParentIndex` (`USkinnedMeshComponent::GetParentBone`).
3. **Gap 70: a non-interactive widget as a focus stop.** Godot sets `focus_mode = FOCUS_ALL` on any `Control`, such as an `HBoxContainer` row or a custom-drawn map view. The control then takes focus, gets `focus_entered`, and is reached by the arrow keys. The engine focused only buttons, toggles, sliders, dropdowns, tabs, text boxes and lists, so `UiFocus.mode` could not opt a container in. Unreal's equivalent is `UUserWidget::SetIsFocusable(true)` (`bIsFocusable`).

## Decision
1. **A script's shader-code constants become materials.** The Godot importer scans each script for top-level `const` declarations whose string value starts with `shader_type`. Quoted, single-quoted and triple-quoted strings count, and GDScript's escapes are resolved (`map::world::script_shaders`).
   - Each constant goes through the same path as a preloaded shader (`Materials::shader_of`, factored out of `Materials::shader`). It is a `ShaderMaterial` with no values set, translated to Slang once, or given the uniform-guessed stand-in when translation fails.
   - Its id is `godot:res://<script>.gd#<NAME>` and its name is `NAME`. The shader source id is `…::<NAME>`, so each constant gets its own `.slang` file.
   - It is reported Info (`script_shader_code`) naming the script.
   - The asset registry, which leaves sub-objects out, keeps a material named `<file>#NAME` (`::` sub-resources still stay out), so the material is registered under its reference.
   - `ScriptData::asset_ref` first looks up a reference containing `#` whole as a registered source, and only then splits it into a path and a sub-asset. So `ctx.asset_ref("res://<script>.gd#NAME")` names the material.
   - The godot-api map adds `Shader.new` and `Shader.code`.
2. **`SkinBind.parent: Option<u32>`.** It holds the index of the nearest ancestor joint that is also bound. One field is added to the protocol (serde default), WIT `skin-bind` and both conversions.
   - `ScriptTextures::skin` walks the model's prefab (`script_mesh_nodes::bind_parents`) from each joint entity up its `Parent` chain. A skin with no prefab, or with no joint entities, has no parents.
   - `SkinInfo::parent(i)` reads it. The map adds `Skeleton3D.get_bone_parent`.
3. **A non-interactive widget with a focusable `UiFocus` is a focus stop.** `focus::opts_in` is true when the widget isn't interactive and has a `UiFocus` whose mode isn't `None`. `focusable` accepts such a widget, so it joins Tab order, the arrows' navigation, `UiNavigation`, script focus requests and click focus. The hit test treats it as a widget.
   - Its `UiState` is tracked like an interactive widget's. Focus changes raise `UiFocusChanged`.
   - Accept on it raises `UiPressed` ("confirm"), as a focusable user widget gets the key in Unreal.
   - The Godot importer already writes `UiFocus` for any control that sets `focus_mode`, so a container's `focus_mode = FOCUS_ALL` (or `FOCUS_CLICK`) needs no new mapping. A `UiFocus` present only for neighbours or order on a plain container now makes it a stop, which matches Godot, where neighbours matter only on focusable controls.

## Consequences
- The port's arrow and trail shaders, held in script constants, import as Slang materials the script instances.
- Scripts rebuild a skeleton's bound hierarchy (gib fracture, piece poses) without the skeleton's own bones.
- Rows and canvas views are reachable by pad and keyboard.
- No interchange change. WIT `skin-bind` gains `parent`. There is no codec tag and no new Engine API method.
- Open:
  - Shader code built at run time (concatenated or formatted strings, or a constant naming another constant) isn't translated. Neither are constants inside inner classes or functions.
  - A bone that isn't bound has no index. Parents skip it to the nearest bound ancestor, as the port's `bind_parents` does. The unbound bones of the full skeleton aren't listed.
  - A focus stop draws no focus ring of its own. The port's views draw their own highlight from `UiState.focused`.
