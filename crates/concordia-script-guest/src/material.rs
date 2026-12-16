//! Parameters for material instances of a single-slab material (the built-in
//! `builtin:material/default`, imported standard materials): the slab's common fields and the
//! render state, named as Godot's StandardMaterial3D names them.

use concordia_script_protocol::asset::Param;

/// The default material, the parent of a StandardMaterial3D-like instance.
pub const DEFAULT_MATERIAL: &str = "builtin:material/default";

/// How a surface's alpha combines with what is behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blend {
    /// Opaque.
    Opaque,
    /// Alpha-tested at a cutoff (Godot's alpha scissor).
    Mask(f32),
    /// Alpha-blended.
    Blend,
    /// Added to what is behind.
    Additive,
    /// Premultiplied-alpha over.
    Premultiplied,
    /// Multiplies what is behind (Godot's BLEND_MODE_MUL, Unreal's Modulate).
    Modulate,
}

/// Which faces are culled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cull {
    /// Back faces (the default).
    Back,
    /// Front faces.
    Front,
    /// None: both sides draw.
    Disabled,
}

/// The base colour (linear RGBA; Godot's `albedo_color`, converted from sRGB by the caller).
pub fn albedo(rgba: [f32; 4]) -> Param {
    Param::vector("surface.base_color", &rgba)
}

/// The base colour texture (`albedo_texture`).
pub fn albedo_texture(reference: &str) -> Param {
    Param::texture("surface.base_color_texture", reference)
}

/// The tangent-space normal map (`normal_texture`; M21 21.37).
pub fn normal_texture(reference: &str) -> Param {
    Param::texture("surface.normal_texture", reference)
}

/// The normal map's strength (`normal_scale`).
pub fn normal_scale(value: f32) -> Param {
    Param::scalar("surface.normal_scale", value)
}

/// The metallic (B) and roughness (G) texture (Godot's `metallic_texture` and
/// `roughness_texture` packed as glTF packs them).
pub fn metallic_roughness_texture(reference: &str) -> Param {
    Param::texture("surface.metallic_roughness_texture", reference)
}

/// The ambient occlusion texture (R; `ao_texture`).
pub fn occlusion_texture(reference: &str) -> Param {
    Param::texture("surface.occlusion_texture", reference)
}

/// The emission texture (sRGB; `emission_texture`).
pub fn emission_texture(reference: &str) -> Param {
    Param::texture("surface.emissive_texture", reference)
}

/// Perceptual roughness.
pub fn roughness(value: f32) -> Param {
    Param::scalar("surface.roughness", value)
}

/// Metalness.
pub fn metallic(value: f32) -> Param {
    Param::scalar("surface.metallic", value)
}

/// Emitted linear colour (`emission`); its multiplier is [`emission_energy`].
pub fn emission(rgb: [f32; 3]) -> Param {
    Param::vector("surface.emissive", &rgb)
}

/// The emission multiplier (`emission_energy_multiplier`).
pub fn emission_energy(value: f32) -> Param {
    Param::scalar("surface.emissive_strength", value)
}

/// The blend mode (`transparency`, `blend_mode`).
pub fn alpha_mode(blend: Blend) -> Param {
    let json = match blend {
        Blend::Opaque => "\"Opaque\"".to_owned(),
        Blend::Mask(cutoff) => format!("{{\"Mask\":{{\"cutoff\":{cutoff}}}}}"),
        Blend::Blend => "\"Blend\"".to_owned(),
        Blend::Additive => "\"Additive\"".to_owned(),
        Blend::Premultiplied => "\"Premultiplied\"".to_owned(),
        Blend::Modulate => "\"Modulate\"".to_owned(),
    };
    Param::json("alpha_mode", json)
}

/// Face culling (`cull_mode`).
pub fn cull(cull: Cull) -> Param {
    let name = match cull {
        Cull::Back => "\"Back\"",
        Cull::Front => "\"Front\"",
        Cull::Disabled => "\"Disabled\"",
    };
    Param::json("cull", name)
}

/// Lighting ignored: base colour plus emission (`shading_mode = SHADING_MODE_UNSHADED`).
pub fn unlit(on: bool) -> Param {
    Param::json("unlit", on.to_string())
}

/// Depth testing (`no_depth_test` is its negation).
pub fn depth_test(on: bool) -> Param {
    Param::json("depth_test", on.to_string())
}

/// Depth writes: `None` follows the blend mode (`depth_draw_mode`).
pub fn depth_write(on: Option<bool>) -> Param {
    let mode = match on {
        None => "\"Auto\"",
        Some(true) => "\"On\"",
        Some(false) => "\"Off\"",
    };
    Param::json("depth_write", mode)
}

/// A translucent surface's depth pre-pass (Godot's `depth_prepass_alpha` and
/// ALPHA_DEPTH_PRE_PASS; Unreal's "Output Depth and Velocity", M21 21.50).
pub fn depth_prepass() -> Param {
    Param::json("depth_write", "\"Prepass\"")
}
