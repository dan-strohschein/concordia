//! Godot's spatial built-ins and what each becomes in the Slang material: a field of the vertex or
//! fragment state (`gd_v`, `gd_f`), or an expression over the shader context (`gd_cx.i`), with
//! the note its use reports.
//!
//! Space conventions: Godot's model space is the mesh's object space (`gd_cx.i.object`). Godot's
//! view space becomes the *camera-centred world frame* (world axes, origin at the camera):
//! distances, dot products and round trips through `VIEW_MATRIX`/`INV_VIEW_MATRIX` are exact;
//! anything reading the camera's orientation is not. `MODEL_MATRIX` is the node's translation
//! (`world - object`): its rotation and scale aren't in the shader context.

use super::notes::{Note, NoteKind, step};
use super::types::Ty;
use crate::shader::error::At;

/// Where code runs: Godot's stage functions, or the shader's own functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// `vertex()`.
    Vertex,
    /// `fragment()`.
    Fragment,
    /// A function of the shader's own (only global built-ins).
    Function,
}

/// How a built-in is read and written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// A field of the vertex state (`gd_v.<name>`), readable and writable.
    Vertex,
    /// A field of the fragment state (`gd_f.<name>`), readable and writable.
    Fragment,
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

const fn later(message: &'static str, step: &'static str) -> Option<Report> {
    Some(Report {
        kind: NoteKind::NeedsAgent,
        message,
        step: Some(step),
    })
}

const MODEL: Option<Report> = report(
    NoteKind::Approximated,
    "the node's translation only: its rotation and scale are taken as identity (the shader context \
     has no model matrix yet)",
);
const VIEW_FRAME: Option<Report> = report(
    NoteKind::Approximated,
    "view space is the camera-centred world frame: distances, dot products and round trips are \
     exact; the camera's orientation is not available",
);
const SCREEN: Option<Report> = later(
    "screen-space positions aren't in the shader context yet; a neutral value stands in",
    step::SCENE_READS,
);
const NOT_IN_CONTEXT: Option<Report> = report(
    NoteKind::NeedsAgent,
    "the instance and vertex indices and custom vertex attributes aren't in the shader context; \
     zero stands in",
);
const NO_SLAB_INPUT: Option<Report> = report(
    NoteKind::Dropped,
    "the surface has no such input; the value is computed and not used",
);

/// The built-in `name` as code in `stage` sees it (`None`: not a built-in there).
pub fn lookup(stage: Stage, name: &str) -> Option<Builtin> {
    global(name).or_else(|| match stage {
        Stage::Vertex => vertex(name),
        Stage::Fragment => fragment(name),
        Stage::Function => None,
    })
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
        "MODEL_MATRIX" => Builtin {
            on_use: MODEL,
            ..value("mat4", "gd_model(gd_cx)")
        },
        "MODEL_NORMAL_MATRIX" => Builtin {
            on_use: MODEL,
            ..value("mat3", "gd_diag3(1.0)")
        },
        "NODE_POSITION_WORLD" => Builtin {
            on_use: MODEL,
            ..value("vec3", "(gd_cx.i.world - gd_cx.i.object)")
        },
        "NODE_POSITION_VIEW" => Builtin {
            on_use: MODEL,
            ..value("vec3", "(gd_cx.i.world - gd_cx.i.object - gd_cx.i.camera)")
        },
        "VIEW_MATRIX" => Builtin {
            on_use: VIEW_FRAME,
            ..value("mat4", "gd_view(gd_cx)")
        },
        "INV_VIEW_MATRIX" | "MAIN_CAM_INV_VIEW_MATRIX" => Builtin {
            on_use: VIEW_FRAME,
            ..value("mat4", "gd_inv_view(gd_cx)")
        },
        "CAMERA_DIRECTION_WORLD" => Builtin {
            on_use: report(
                NoteKind::Approximated,
                "the direction from the camera to the shaded point stands in for the camera's \
                 forward axis",
            ),
            ..value("vec3", "(-gd_cx.i.view)")
        },
        "PROJECTION_MATRIX" | "INV_PROJECTION_MATRIX" => Builtin {
            on_use: SCREEN,
            ..value("mat4", "gd_diag4(1.0)")
        },
        "VIEWPORT_SIZE" => Builtin {
            on_use: SCREEN,
            ..value("vec2", "float2(1920.0, 1080.0)")
        },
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
        "COLOR" => Builtin {
            on_use: report(
                NoteKind::Approximated,
                "vertex colours aren't in the shader context yet; white stands in",
            ),
            ..field("vec4", Access::Vertex)
        },
        "POINT_SIZE" => Builtin {
            on_write: report(NoteKind::Dropped, "points aren't drawn as sprites"),
            ..field("float", Access::Vertex)
        },
        "ROUGHNESS" => Builtin {
            on_write: NO_SLAB_INPUT,
            ..field("float", Access::Vertex)
        },
        "POSITION" => Builtin {
            on_write: later(
                "a clip-space position can't be written; the mesh's own is used",
                step::SCENE_READS,
            ),
            ..field("vec4", Access::Vertex)
        },
        "MODELVIEW_MATRIX" => Builtin {
            on_use: VIEW_FRAME,
            on_write: report(
                NoteKind::NeedsAgent,
                "the model-view matrix can't be replaced (billboards); the mesh is placed as usual",
            ),
            ..field("mat4", Access::Vertex)
        },
        "MODELVIEW_NORMAL_MATRIX" => Builtin {
            on_use: VIEW_FRAME,
            ..field("mat3", Access::Vertex)
        },
        "INSTANCE_ID" | "VERTEX_ID" => Builtin {
            on_use: NOT_IN_CONTEXT,
            ..value("int", "0")
        },
        "INSTANCE_CUSTOM" => value("vec4", "gd_cx.d.instance(0u)"),
        "CUSTOM0" | "CUSTOM1" | "CUSTOM2" | "CUSTOM3" => Builtin {
            on_use: NOT_IN_CONTEXT,
            ..value("vec4", "float4(0.0)")
        },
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
        "VERTEX" => Builtin {
            on_use: VIEW_FRAME,
            ..value("vec3", "(gd_cx.i.world - gd_cx.i.camera)")
        },
        "VIEW" => value("vec3", "gd_cx.i.view"),
        "UV" => value("vec2", "gd_v.UV"),
        "UV2" => value("vec2", "gd_v.UV2"),
        "COLOR" => Builtin {
            on_use: report(
                NoteKind::Approximated,
                "vertex colours aren't in the shader context yet; white stands in",
            ),
            ..value("vec4", "gd_v.COLOR")
        },
        "FRONT_FACING" => Builtin {
            on_use: report(
                NoteKind::Approximated,
                "every face is taken as front-facing",
            ),
            ..value("bool", "true")
        },
        "FRAGCOORD" => Builtin {
            on_use: SCREEN,
            ..value("vec4", "float4(0.0, 0.0, 0.5, 1.0)")
        },
        "SCREEN_UV" | "POINT_COORD" => Builtin {
            on_use: SCREEN,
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
        "NORMAL" => (
            "vec3",
            report(
                NoteKind::NeedsAgent,
                "a written normal isn't turned into the surface's tangent space; write NORMAL_MAP \
                 instead (the mesh's normal is used)",
            ),
        ),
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
        "SSS_TRANSMITTANCE_COLOR" | "FOG" | "RADIANCE" | "IRRADIANCE" => ("vec4", NO_SLAB_INPUT),
        "LIGHT_VERTEX" => (
            "vec3",
            report(NoteKind::Dropped, "lights shade the surface where it is"),
        ),
        "DEPTH" => (
            "float",
            later(
                "a written depth isn't kept; the surface's own is used",
                step::SCENE_READS,
            ),
        ),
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
        "COLOR" => "float4(1.0)",
        "POINT_SIZE" | "ROUGHNESS" => "1.0",
        "POSITION" => "float4(0.0)",
        "MODELVIEW_MATRIX" => "mul(gd_model(gd_cx), gd_view(gd_cx))",
        "MODELVIEW_NORMAL_MATRIX" => "gd_diag3(1.0)",
        _ => "0.0",
    }
}

/// The default value of a fragment-state field (Godot's).
pub fn fragment_init(name: &str) -> &'static str {
    match name {
        "ALBEDO" => "float3(1.0)",
        "ALPHA" | "AO" | "ROUGHNESS" | "NORMAL_MAP_DEPTH" | "ALPHA_HASH_SCALE" => "1.0",
        "SPECULAR" | "ALPHA_SCISSOR_THRESHOLD" | "RIM_TINT" => "0.5",
        "NORMAL" => "gd_cx.i.normal",
        "TANGENT" => "gd_tangent(gd_cx.i.normal)",
        "BINORMAL" => "cross(gd_cx.i.normal, gd_tangent(gd_cx.i.normal))",
        "NORMAL_MAP" | "BENT_NORMAL_MAP" => "float3(0.5, 0.5, 1.0)",
        "EMISSION" | "BACKLIGHT" => "float3(0.0)",
        "LIGHT_VERTEX" => "(gd_cx.i.world - gd_cx.i.camera)",
        "ANISOTROPY_FLOW" => "float2(1.0, 0.0)",
        "ALPHA_TEXTURE_COORDINATE" => "float2(0.0)",
        "SSS_TRANSMITTANCE_COLOR" | "FOG" | "RADIANCE" | "IRRADIANCE" => "float4(0.0)",
        _ => "0.0",
    }
}
