//! Godot's spatial built-ins and what each becomes in the Slang material: a field of the vertex or
//! fragment state (`gd_v`, `gd_f`), or an expression over the shader context (`gd_cx.i`), with
//! the note its use reports.
//!
//! Space conventions: Godot's model space is the mesh's object space (`gd_cx.i.object`). Godot's
//! view space becomes the *camera-centred world frame* (world axes, origin at the camera):
//! distances, dot products and round trips through `VIEW_MATRIX`/`INV_VIEW_MATRIX` are exact;
//! anything reading the camera's orientation is not. `MODEL_MATRIX` is the node's translation
//! (`world - object`): its rotation and scale aren't in the shader context.

use super::notes::{Note, NoteKind};
use super::types::Ty;
use crate::shader::error::At;

/// Where code runs: Godot's stage functions, or the shader's own functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// `vertex()`.
    Vertex,
    /// `fragment()`.
    Fragment,
    /// `light()`, once per light (M21 21.16).
    Light,
    /// A function of the shader's own (only global built-ins).
    Function,
    /// `sky()` (M21 21.17).
    Sky,
    /// `fog()` (M21 21.17).
    Fog,
    /// A canvas item's `fragment()` (M21 21.59).
    Canvas,
}

/// How a built-in is read and written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// A field of the vertex state (`gd_v.<name>`), readable and writable.
    Vertex,
    /// A field of the fragment state (`gd_f.<name>`), readable and writable.
    Fragment,
    /// A field of the light state (`gd_l.<name>`), readable and writable (M21 21.16).
    Light,
    /// A read-only value.
    Value(&'static str),
}

/// What a use of a built-in reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// How it affects the material.
    pub kind: NoteKind,
    /// What happens, for people.
    pub message: &'static str,
    /// The step planned to cover it.
    pub step: Option<&'static str>,
}

impl Report {
    /// The note at `at` for built-in `name`.
    pub fn note(&self, at: At, name: &str) -> Note {
        let note = Note::new(at, self.kind, name, format!("{name}: {}", self.message));
        match self.step {
            Some(s) => note.planned(s),
            None => note,
        }
    }
}

/// A built-in: its type, access and the notes its reads and writes report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    /// The type, as the shading language spells it.
    pub ty: &'static str,
    /// How it is read and written.
    pub access: Access,
    /// Reported on any use.
    pub on_use: Option<Report>,
    /// Reported when written.
    pub on_write: Option<Report>,
}

impl Builtin {
    /// Its type.
    pub fn ty(&self) -> Ty {
        Ty::named(self.ty)
    }
}

const fn value(ty: &'static str, slang: &'static str) -> Builtin {
    Builtin {
        ty,
        access: Access::Value(slang),
        on_use: None,
        on_write: None,
    }
}

const fn field(ty: &'static str, access: Access) -> Builtin {
    Builtin {
        ty,
        access,
        on_use: None,
        on_write: None,
    }
}

const fn report(kind: NoteKind, message: &'static str) -> Option<Report> {
    Some(Report {
        kind,
        message,
        step: None,
    })
}

const NOT_IN_CONTEXT: Option<Report> = report(
    NoteKind::NeedsAgent,
    "the instance and vertex indices and custom vertex attributes aren't in the shader context; \
     zero stands in",
);
const NO_SLAB_INPUT: Option<Report> = report(
    NoteKind::Dropped,
    "the surface has no such input; the value is computed and not used",
);

/// The shaded point in view space (fragment `VERTEX`).
const VIEW_VERTEX: &str = "mul(float4(gd_cx.i.world, 1.0), gd_cx.i.view_matrix).xyz";

/// The built-in `name` as code in `stage` sees it (`None`: not a built-in there).
pub fn lookup(stage: Stage, name: &str) -> Option<Builtin> {
    match stage {
        Stage::Sky => return super::domains::sky(name),
        Stage::Fog => return super::domains::fog(name),
        Stage::Canvas => return super::domains::canvas(name),
        _ => {}
    }
    global(name).or_else(|| match stage {
        Stage::Vertex => vertex(name),
        Stage::Fragment => fragment(name),
        Stage::Light => light(name),
        Stage::Function | Stage::Sky | Stage::Fog | Stage::Canvas => None,
    })
}

/// The light outputs `light()` adds to, each the drive it becomes (M21 21.16).
pub const LIGHT_OUTPUTS: [(&str, &str); 2] = [
    ("DIFFUSE_LIGHT", concordia_material_graph::LIGHT_DIFFUSE),
    ("SPECULAR_LIGHT", concordia_material_graph::LIGHT_SPECULAR),
];

/// A view-space direction from a world one (`light()` sees Godot's view space).
macro_rules! in_view {
    ($world:literal) => {
        concat!(
            "normalize(mul(float4(",
            $world,
            ", 0.0), gd_cx.i.view_matrix).xyz)"
        )
    };
}

/// `light()`'s built-ins: the light (`gd_li`, a `ShaderLight`) and the surface as lit.
fn light(name: &str) -> Option<Builtin> {
    let b = match name {
        "DIFFUSE_LIGHT" | "SPECULAR_LIGHT" => field("vec3", Access::Light),
        "ALPHA" => Builtin {
            on_write: report(
                NoteKind::Dropped,
                "light() can't change the surface's alpha; fragment()'s is used",
            ),
            ..field("float", Access::Light)
        },
        "LIGHT" => value("vec3", in_view!("gd_li.direction")),
        "NORMAL" => value("vec3", in_view!("gd_li.normal")),
        "VIEW" => value("vec3", in_view!("gd_cx.i.view")),
        "LIGHT_COLOR" => value("vec3", "gd_li.color"),
        "ATTENUATION" => value("float", "gd_li.attenuation"),
        "LIGHT_IS_DIRECTIONAL" => value("bool", "(gd_li.directional > 0.5)"),
        "ALBEDO" => value("vec3", "gd_li.albedo"),
        "ROUGHNESS" => value("float", "gd_li.roughness"),
        "METALLIC" => value("float", "gd_li.metallic"),
        "SPECULAR_AMOUNT" => value("float", "gd_li.specular"),
        "UV" => value("vec2", "gd_cx.i.uv0"),
        "UV2" => value("vec2", "gd_cx.i.uv1"),
        "FRAGCOORD" => value("vec4", "gd_fragcoord(gd_cx.i)"),
        "SCREEN_UV" => value("vec2", "sg_screen_uv(gd_cx.i)"),
        "BACKLIGHT" => Builtin {
            on_use: report(
                NoteKind::Approximated,
                "the surface's backlight isn't passed to the light function; zero stands in",
            ),
            ..value("vec3", "float3(0.0)")
        },
        _ => return None,
    };
    Some(b)
}

/// Built-ins every function may read.
fn global(name: &str) -> Option<Builtin> {
    let b = match name {
        "TIME" => value("float", "gd_cx.i.time"),
        "PI" => value("float", "3.14159265358979"),
        "TAU" => value("float", "6.28318530717959"),
        "E" => value("float", "2.71828182845905"),
        "CAMERA_POSITION_WORLD" => value("vec3", "gd_cx.i.camera"),
        "OUTPUT_IS_SRGB" => value("bool", "false"),
        "VIEW_INDEX" | "VIEW_MONO_LEFT" => value("int", "0"),
        "VIEW_RIGHT" => value("int", "1"),
        "EYE_OFFSET" => value("vec3", "float3(0.0)"),
        "CAMERA_VISIBLE_LAYERS" => value("uint", "0xffffffffu"),
        "MODEL_MATRIX" => value("mat4", "gd_cx.i.model"),
        "MODEL_NORMAL_MATRIX" => value("mat3", "gd_cx.i.model_normal"),
        "NODE_POSITION_WORLD" => value("vec3", "gd_cx.i.model[3].xyz"),
        "NODE_POSITION_VIEW" => value(
            "vec3",
            "mul(float4(gd_cx.i.model[3].xyz, 1.0), gd_cx.i.view_matrix).xyz",
        ),
        "VIEW_MATRIX" => value("mat4", "gd_cx.i.view_matrix"),
        "INV_VIEW_MATRIX" | "MAIN_CAM_INV_VIEW_MATRIX" => value("mat4", "gd_cx.i.inv_view_matrix"),
        "CAMERA_DIRECTION_WORLD" => value("vec3", "(-gd_cx.i.inv_view_matrix[2].xyz)"),
        "PROJECTION_MATRIX" => value("mat4", "gd_projection(gd_cx.i.projection)"),
        "INV_PROJECTION_MATRIX" => value("mat4", "gd_inv_projection(gd_cx.i.inv_projection)"),
        "VIEWPORT_SIZE" => value("vec2", "gd_cx.i.viewport"),
        _ => return None,
    };
    Some(b)
}

/// `vertex()`'s built-ins.
fn vertex(name: &str) -> Option<Builtin> {
    let b = match name {
        "VERTEX" | "NORMAL" | "UV" | "UV2" => field(vertex_type(name)?, Access::Vertex),
        "TANGENT" | "BINORMAL" => Builtin {
            on_use: report(
                NoteKind::Approximated,
                "the mesh's tangent frame isn't in the shader context; a frame around the normal \
                 stands in",
            ),
            ..field("vec3", Access::Vertex)
        },
        "COLOR" => field("vec4", Access::Vertex),
        "POINT_SIZE" => Builtin {
            on_write: report(NoteKind::Dropped, "points aren't drawn as sprites"),
            ..field("float", Access::Vertex)
        },
        "ROUGHNESS" => Builtin {
            on_write: NO_SLAB_INPUT,
            ..field("float", Access::Vertex)
        },
        // A clip-space position places the vertex through a World Position Offset (M21 21.71;
        // `module::offset` notes it).
        "POSITION" => field("vec4", Access::Vertex),
        // A replaced matrix (billboards) places the mesh through the vertex offset (M21 21.52;
        // `module::offset` notes it).
        "MODELVIEW_MATRIX" => field("mat4", Access::Vertex),
        "MODELVIEW_NORMAL_MATRIX" => field("mat3", Access::Vertex),
        "INSTANCE_ID" | "VERTEX_ID" => Builtin {
            on_use: NOT_IN_CONTEXT,
            ..value("int", "0")
        },
        "INSTANCE_CUSTOM" => value("vec4", "gd_cx.d.instance(0u)"),
        // The mesh's custom vertex streams (M21 21.50 and 21.56: script meshes' `custom0`–`3`,
        // ARRAY_CUSTOM0–3; Unreal's extra UV channels).
        "CUSTOM0" => value("vec4", "gd_cx.i.custom0"),
        "CUSTOM1" => value("vec4", "gd_cx.i.custom1"),
        "CUSTOM2" => value("vec4", "gd_cx.i.custom2"),
        "CUSTOM3" => value("vec4", "gd_cx.i.custom3"),
        "BONE_INDICES" | "BONE_WEIGHTS" => Builtin {
            on_use: report(
                NoteKind::NeedsAgent,
                "skinning data isn't in the shader context; zero stands in",
            ),
            ..value("vec4", "float4(0.0)")
        },
        "Z_CLIP_SCALE" => value("float", "1.0"),
        _ => return None,
    };
    Some(b)
}

fn vertex_type(name: &str) -> Option<&'static str> {
    match name {
        "VERTEX" | "NORMAL" => Some("vec3"),
        "UV" | "UV2" => Some("vec2"),
        _ => None,
    }
}

/// `fragment()`'s built-ins.
fn fragment(name: &str) -> Option<Builtin> {
    if let Some(b) = fragment_output(name) {
        return Some(b);
    }
    let b = match name {
        "VERTEX" => value("vec3", VIEW_VERTEX),
        "VIEW" => value(
            "vec3",
            "mul(float4(gd_cx.i.view, 0.0), gd_cx.i.view_matrix).xyz",
        ),
        "UV" => value("vec2", "gd_v.UV"),
        "UV2" => value("vec2", "gd_v.UV2"),
        "COLOR" => value("vec4", "gd_v.COLOR"),
        // `SV_IsFrontFace`, Unreal's TwoSidedSign (M21 21.64).
        "FRONT_FACING" => value("bool", "gd_cx.d.front_facing()"),
        "FRAGCOORD" => value("vec4", "gd_fragcoord(gd_cx.i)"),
        "SCREEN_UV" => value("vec2", "sg_screen_uv(gd_cx.i)"),
        "POINT_COORD" => Builtin {
            on_use: report(
                NoteKind::Dropped,
                "points aren't drawn as sprites; the point's centre stands in",
            ),
            ..value("vec2", "float2(0.5)")
        },
        "INSTANCE_CUSTOM" => value("vec4", "gd_cx.d.instance(0u)"),
        _ => return None,
    };
    Some(b)
}

/// `fragment()`'s outputs (fields of the fragment state).
fn fragment_output(name: &str) -> Option<Builtin> {
    let (ty, on_write) = match name {
        "ALBEDO" | "EMISSION" => ("vec3", None),
        "ALPHA"
        | "METALLIC"
        | "SPECULAR"
        | "ROUGHNESS"
        | "AO"
        | "NORMAL_MAP_DEPTH"
        | "ALPHA_SCISSOR_THRESHOLD" => ("float", None),
        "NORMAL_MAP" => ("vec3", None),
        // A written normal drives the surface in its tangent frame (M21 21.66).
        "NORMAL" => ("vec3", None),
        "TANGENT" | "BINORMAL" => ("vec3", NO_SLAB_INPUT),
        "ALPHA_HASH_SCALE" => (
            "float",
            report(NoteKind::Approximated, "alpha hash is alpha-tested at 0.5"),
        ),
        "RIM"
        | "RIM_TINT"
        | "CLEARCOAT"
        | "CLEARCOAT_ROUGHNESS"
        | "ANISOTROPY"
        | "SSS_STRENGTH"
        | "SSS_TRANSMITTANCE_DEPTH"
        | "SSS_TRANSMITTANCE_BOOST"
        | "AO_LIGHT_AFFECT"
        | "ALPHA_ANTIALIASING_EDGE"
        | "PREMUL_ALPHA_FACTOR" => ("float", NO_SLAB_INPUT),
        "ANISOTROPY_FLOW" | "ALPHA_TEXTURE_COORDINATE" => ("vec2", NO_SLAB_INPUT),
        "BACKLIGHT" | "BENT_NORMAL_MAP" => ("vec3", NO_SLAB_INPUT),
        "SSS_TRANSMITTANCE_COLOR" | "RADIANCE" | "IRRADIANCE" => ("vec4", NO_SLAB_INPUT),
        // A written fog drives the material's own fog (M21 21.78; `module::build` notes it).
        "FOG" => ("vec4", None),
        "LIGHT_VERTEX" => (
            "vec3",
            report(NoteKind::Dropped, "lights shade the surface where it is"),
        ),
        // A written depth drives the Pixel Depth Offset (M21 21.71; `module::build` notes it).
        "DEPTH" => ("float", None),
        _ => return None,
    };
    Some(Builtin {
        on_write,
        ..field(ty, Access::Fragment)
    })
}

/// The initial value of a vertex-state field (`world`: `world_vertex_coords`).
pub fn vertex_init(name: &str, world: bool) -> &'static str {
    match name {
        "VERTEX" if world => "gd_cx.i.world",
        "VERTEX" => "gd_cx.i.object",
        "NORMAL" if world => "gd_cx.i.normal",
        "NORMAL" => "gd_cx.i.object_normal",
        "TANGENT" => "gd_tangent(gd_cx.i.object_normal)",
        "BINORMAL" => "cross(gd_cx.i.object_normal, gd_tangent(gd_cx.i.object_normal))",
        "UV" => "gd_cx.i.uv0",
        "UV2" => "gd_cx.i.uv1",
        "COLOR" => "gd_cx.i.color",
        "POINT_SIZE" | "ROUGHNESS" => "1.0",
        // The vertex's own clip position, so a path that doesn't write it leaves the vertex be.
        "POSITION" => {
            "mul(mul(float4(gd_cx.i.world, 1.0), gd_cx.i.view_matrix), gd_projection(gd_cx.i.projection))"
        }
        "MODELVIEW_MATRIX" => "mul(gd_cx.i.model, gd_cx.i.view_matrix)",
        "MODELVIEW_NORMAL_MATRIX" => {
            "mul(gd_cx.i.model_normal, float3x3(gd_cx.i.view_matrix[0].xyz, gd_cx.i.view_matrix[1].xyz, gd_cx.i.view_matrix[2].xyz))"
        }
        _ => "0.0",
    }
}

/// The default value of a fragment-state field (Godot's) in `stage`.
pub fn fragment_init(stage: Stage, name: &str) -> &'static str {
    match name {
        // A canvas item's COLOR on entry: the box's tint (Godot's vertex colour; the texture's
        // colour is multiplied in by the pixel entry when `TEXTURE` is read).
        "COLOR" if stage == Stage::Canvas => "gd_cx.i.color",
        "NORMAL" | "NORMAL_MAP" if stage == Stage::Canvas => "float3(0.0, 0.0, 1.0)",
        "SHADOW_VERTEX" | "SPECULAR_SHININESS" if stage == Stage::Canvas => "0.0",
        "ALBEDO" => "float3(1.0)",
        "ALPHA" | "AO" | "ROUGHNESS" | "NORMAL_MAP_DEPTH" | "ALPHA_HASH_SCALE" => "1.0",
        "SPECULAR" | "ALPHA_SCISSOR_THRESHOLD" | "RIM_TINT" => "0.5",
        "NORMAL" => "normalize(mul(float4(gd_cx.i.normal, 0.0), gd_cx.i.view_matrix).xyz)",
        "TANGENT" => {
            "normalize(mul(float4(gd_tangent(gd_cx.i.normal), 0.0), gd_cx.i.view_matrix).xyz)"
        }
        "BINORMAL" => {
            "normalize(mul(float4(cross(gd_cx.i.normal, gd_tangent(gd_cx.i.normal)), 0.0), \
             gd_cx.i.view_matrix).xyz)"
        }
        "NORMAL_MAP" | "BENT_NORMAL_MAP" => "float3(0.5, 0.5, 1.0)",
        "EMISSION" | "BACKLIGHT" => "float3(0.0)",
        // The sky's radiance and the fog's density (M21 21.17).
        "COLOR" => "float3(0.0)",
        "DENSITY" => "1.0",
        "LIGHT_VERTEX" => VIEW_VERTEX,
        // The surface's own device depth (no offset when nothing writes it; M21 21.71).
        "DEPTH" => "gd_fragcoord(gd_cx.i).z",
        "ANISOTROPY_FLOW" => "float2(1.0, 0.0)",
        "ALPHA_TEXTURE_COORDINATE" => "float2(0.0)",
        "SSS_TRANSMITTANCE_COLOR" | "FOG" | "RADIANCE" | "IRRADIANCE" => "float4(0.0)",
        _ => "0.0",
    }
}
