//! What a VisualShader's mode and stages mean: its shader type, output ports, input names and
//! render modes (Godot's `VisualShader`, `VisualShaderNodeOutput` and `VisualShaderNodeInput`
//! class docs; the port order is Godot 4.5's).

use super::types::Ty;
use super::{GraphNote, VisualError};
use crate::text::{GodotVariant, Property, PropertyList};

/// What the shader shades (`VisualShader.Mode`; particles, sky and fog graphs aren't generated).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Spatial,
    CanvasItem,
}

impl Mode {
    /// The mode of the shader with `properties`.
    pub fn of(properties: &[Property]) -> Result<Self, VisualError> {
        match properties
            .value("mode")
            .and_then(GodotVariant::as_int)
            .unwrap_or(0)
        {
            0 => Ok(Self::Spatial),
            1 => Ok(Self::CanvasItem),
            n => {
                let what = match n {
                    2 => "particles",
                    3 => "sky",
                    4 => "fog",
                    _ => "unknown",
                };
                Err(VisualError(format!(
                    "a {what} VisualShader (mode {n}) isn't generated; only spatial and canvas_item"
                )))
            }
        }
    }

    /// Its `shader_type`.
    pub fn shader_type(self) -> &'static str {
        match self {
            Self::Spatial => "spatial",
            Self::CanvasItem => "canvas_item",
        }
    }
}

/// A stage function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Vertex,
    Fragment,
    Light,
}

impl Stage {
    /// Every stage, in code order.
    pub const ALL: [Self; 3] = [Self::Vertex, Self::Fragment, Self::Light];

    /// Its key in `nodes/<key>/` and its function's name.
    pub fn key(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
            Self::Light => "light",
        }
    }

    /// The prefix of the uniforms its nodes declare (`tex_frg_4`).
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Vertex => "vtx",
            Self::Fragment => "frg",
            Self::Light => "lgt",
        }
    }

    /// The output node's input ports: what each writes, and its type.
    pub fn outputs(self, mode: Mode) -> &'static [(&'static str, Ty)] {
        use Ty::{Float, Mat4, Vec2, Vec3};
        match (mode, self) {
            (Mode::Spatial, Self::Vertex) => &[
                ("VERTEX", Vec3),
                ("NORMAL", Vec3),
                ("TANGENT", Vec3),
                ("BINORMAL", Vec3),
                ("UV", Vec2),
                ("UV2", Vec2),
                ("COLOR.rgb", Vec3),
                ("COLOR.a", Float),
                ("ROUGHNESS", Float),
                ("POINT_SIZE", Float),
                ("MODELVIEW_MATRIX", Mat4),
            ],
            (Mode::Spatial, Self::Fragment) => &[
                ("ALBEDO", Vec3),
                ("ALPHA", Float),
                ("METALLIC", Float),
                ("ROUGHNESS", Float),
                ("SPECULAR", Float),
                ("EMISSION", Vec3),
                ("AO", Float),
                ("AO_LIGHT_AFFECT", Float),
                ("NORMAL", Vec3),
                ("NORMAL_MAP", Vec3),
                ("NORMAL_MAP_DEPTH", Float),
                ("BENT_NORMAL_MAP", Vec3),
                ("RIM", Float),
                ("RIM_TINT", Float),
                ("CLEARCOAT", Float),
                ("CLEARCOAT_ROUGHNESS", Float),
                ("ANISOTROPY", Float),
                ("ANISOTROPY_FLOW", Vec2),
                ("SSS_STRENGTH", Float),
                ("BACKLIGHT", Vec3),
                ("ALPHA_SCISSOR_THRESHOLD", Float),
                ("ALPHA_HASH_SCALE", Float),
                ("ALPHA_ANTIALIASING_EDGE", Float),
                ("ALPHA_TEXTURE_COORDINATE", Vec2),
                ("DEPTH", Float),
            ],
            (Mode::Spatial, Self::Light) => &[
                ("DIFFUSE_LIGHT", Vec3),
                ("SPECULAR_LIGHT", Vec3),
                ("ALPHA", Float),
            ],
            (Mode::CanvasItem, Self::Vertex) => &[
                ("VERTEX", Vec2),
                ("UV", Vec2),
                ("COLOR.rgb", Vec3),
                ("COLOR.a", Float),
                ("POINT_SIZE", Float),
            ],
            (Mode::CanvasItem, Self::Fragment) => &[
                ("COLOR.rgb", Vec3),
                ("COLOR.a", Float),
                ("NORMAL", Vec3),
                ("NORMAL_MAP", Vec3),
                ("NORMAL_MAP_DEPTH", Float),
                ("LIGHT_VERTEX", Vec3),
                ("SHADOW_VERTEX", Vec2),
            ],
            (Mode::CanvasItem, Self::Light) => &[("LIGHT.rgb", Vec3), ("LIGHT.a", Float)],
        }
    }
}

/// The built-in an `Input` node's `input_name` reads, and its type (`None`: unknown).
pub(super) fn input(name: &str) -> Option<(String, Ty)> {
    use Ty::{Bool, Float, Int, Mat4, Vec2, Vec3, Vec4};
    let ty = match name {
        "uv" | "uv2" | "screen_uv" | "point_coord" | "viewport_size" | "texture_pixel_size"
        | "screen_pixel_size" | "anisotropy_flow" => Vec2,
        "color" | "fragcoord" | "custom0" | "custom1" | "custom2" | "custom3"
        | "instance_custom" => Vec4,
        "vertex"
        | "normal"
        | "tangent"
        | "binormal"
        | "view"
        | "light"
        | "light_color"
        | "albedo"
        | "backlight"
        | "diffuse_light"
        | "specular_light"
        | "camera_position_world"
        | "camera_direction_world"
        | "node_position_world"
        | "node_position_view"
        | "eye_offset"
        | "emission"
        | "normal_map" => Vec3,
        "time" | "attenuation" | "roughness" | "metallic" | "specular_amount" | "alpha"
        | "exposure" | "point_size" | "normal_map_depth" | "ao" | "rim" | "clearcoat" => Float,
        "front_facing" | "light_is_directional" | "output_is_srgb" | "at_light_pass" => Bool,
        "instance_id" | "vertex_id" | "view_index" | "camera_visible_layers" => Int,
        "model_matrix"
        | "view_matrix"
        | "inv_view_matrix"
        | "projection_matrix"
        | "inv_projection_matrix"
        | "modelview_matrix" => Mat4,
        _ => return None,
    };
    Some((name.to_ascii_uppercase(), ty))
}

/// The render modes of the shader with `properties` (`modes/*` indices, `flags/*` switches).
pub(super) fn render_modes(
    properties: &[Property],
    mode: Mode,
    notes: &mut Vec<GraphNote>,
) -> Vec<String> {
    let mut out = Vec::new();
    for p in properties {
        if let Some(group) = p.key.strip_prefix("modes/") {
            let index = p.value.as_int().unwrap_or(0);
            let names = mode_names(group, mode);
            match usize::try_from(index).ok().and_then(|i| names.get(i)) {
                Some(name) => out.push((*name).to_owned()),
                None => notes.push(GraphNote {
                    at: p.key.clone(),
                    class: "VisualShader".to_owned(),
                    message: format!("render mode {group} = {index} isn't known; it's left out"),
                }),
            }
        } else if let Some(flag) = p.key.strip_prefix("flags/")
            && p.value.as_bool() == Some(true)
        {
            out.push(flag.to_owned());
        }
    }
    out
}

/// The render modes of `modes/<group>`, by index.
fn mode_names(group: &str, mode: Mode) -> &'static [&'static str] {
    match (group, mode) {
        ("blend", Mode::Spatial) => &[
            "blend_mix",
            "blend_add",
            "blend_sub",
            "blend_mul",
            "blend_premul_alpha",
        ],
        ("blend", Mode::CanvasItem) => &[
            "blend_mix",
            "blend_add",
            "blend_sub",
            "blend_mul",
            "blend_premul_alpha",
            "blend_disabled",
        ],
        ("depth_draw", _) => &["depth_draw_opaque", "depth_draw_always", "depth_draw_never"],
        ("cull", _) => &["cull_back", "cull_front", "cull_disabled"],
        ("diffuse", _) => &[
            "diffuse_lambert",
            "diffuse_lambert_wrap",
            "diffuse_burley",
            "diffuse_toon",
        ],
        ("specular", _) => &["specular_schlick_ggx", "specular_toon", "specular_disabled"],
        _ => &[],
    }
}
