# ADR-0509: Per-light strengths, a material's own fog, rim as sheen, body locks and turned shapes
- Status: Proposed (M21 21.78, 2026-12-19)
- Date: 2026-12-19
- Builds on: ADR-0505 (material pixel drives), ADR-0483 (per-material fog), ADR-0386 (shader graphs in every pass)

## Context
The reference port's re-review found five engine gaps: a shader's `FOG` write was dropped (a backdrop drowned in height fog); lights lost their indirect, specular and volumetric strengths and their attenuation; StandardMaterial3D rim lighting was dropped; a RigidBody3D's `lock_rotation` and `inertia` were dropped (thrown loot tumbled); a collision shape's rotation was ignored. Unreal has each: a material with Apply Fogging off that adds its own haze; Indirect Lighting Intensity, Specular Scale, Volumetric Scattering Intensity and the light falloff; a Fresnel-based rim (or Substrate's fuzz); BodyInstance Lock Rotation/Position (DOF constraints) and the inertia tensor override; shape elements' rotation.

## Decision
1. **Light strengths.** `LightScales { indirect, specular, volumetric }` (1 each) on `DirectionalLight`, `PointLight` and `SpotLight`. GI sees each light × `indirect` (`GiLight::from_punctual`, `GiSun::of`); forward shading scales the GGX lobes of each light by `specular` (`material.slang`'s `g_specular_scale`, set per light; custom light models are unaffected); the froxel fog scatters each light × `volumetric`. Packed in the light rows' spare lanes (direction.w, radiance.w) and the frame's sun rows.
2. **Falloff.** `falloff_exponent` (2: inverse square) on point and spot lights: brightness × distance^-n inside the range window (`distance_attenuation_pow`), in the forward pass, the fog and GI. It is Godot's attenuation curve; Unreal's non-inverse-squared falloff (a unitless window power) is not modelled.
3. **A material's own fog.** `pixel.fog` (`PIXEL_FOG`), a 4-wide pixel drive: the fog colour as an unlit surface shows it and the share of the pixel it covers. Its shape defines `SHAPE_FOG` in the forward pass only; `fogged` then blends the drive instead of the scene's fog. The CPU stand-in does not follow it.
4. **Rim as sheen.** `IxPbr.sheen` (interchange 1.54; glTF's `KHR_materials_sheen`) lowers to the slab's fuzz. Godot's rim maps to a sheen of colour `rim × mix(white, albedo, rim_tint)` and the surface's roughness, reported Approximated (the falloff is the sheen's; `rim_texture` is not kept).
5. **Body locks and inertia.** `RigidBody.locks: AxisLocks` (translation x/y/z, rotation x/y/z) and `RigidBody.inertia: Option<Vec3>` (an axis at 0 or less from the shape), passed to Jolt as allowed DOFs and a mass-properties override. A dynamic body locked on every axis is refused at runtime; the lowering makes it kinematic, reported.
6. **Turned shapes.** `Collider.rotation` (a quaternion about the offset); Jolt's rotated-translated shape, the cloth and navigation gatherers follow it (`Collider::local_point`). Capsules and cylinders along X or Z are turned Y ones (no longer Approximated). The Unreal importer carries its shape elements' rotation; the Godot importer its `CollisionShape3D` rotation.
7. **Interchange 1.54:** `IxLight.{falloff_exponent, indirect_scale, specular_scale, volumetric_scale}`, `IxBody.{lock_translation, lock_rotation, inertia}`, `IxCollider.rotation`, `IxPbr.sheen`.

## Consequences
- The port's `FOG`, rim, light-property and lock/inertia entries lower; the rotated-hull entry is gone.
- Godot lights keep inverse square unless `omni_attenuation`/`spot_attenuation` is written (Godot's unwritten default 1.0 waits on the author's light-intensity check).
- The path tracer does not yet honour the light scales or the falloff exponent.

## References
Epic's public docs: Light properties (Indirect Lighting Intensity, Specular Scale, Volumetric Scattering Intensity, Use Inverse Squared Falloff, Light Falloff Exponent), Material properties (Apply Fogging), Substrate Fuzz, Physics Body properties (Lock Rotation/Position, Inertia Tensor Scale), Physics Asset shape elements. Jolt Physics' public docs (`EAllowedDOFs`, `MassProperties`, `RotatedTranslatedShape`). Godot's class reference: Light3D, OmniLight3D, SpotLight3D, BaseMaterial3D rim, RigidBody3D, CollisionShape3D, spatial shader `FOG`. Khronos `KHR_materials_sheen`.
