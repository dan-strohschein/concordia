//! Sky and fog shaders (M21 21.17): Godot's `shader_type sky` and `shader_type fog` become Slang
//! materials in the Sky and Fog domains. Their stage function (`sky()`, `fog()`) is lowered as
//! `fragment()` is, over their own built-ins: the sky's `EYEDIR`, `SKY_COORDS`, `POSITION` and
//! first light, the fog's `WORLD_POSITION`, `OBJECT_POSITION`, `UVW`, `SIZE` and `SDF`. Their
//! outputs drive the root slab (the sky's `COLOR` its emission; the fog's `ALBEDO`, `EMISSION`)
//! and the fog's `DENSITY` the `fog.density` drive. Built-ins the engine has no input for are
//! `NeedsAgent` with what stands in.

use concordia_assets::MaterialDomain;
use concordia_material_graph::FOG_DENSITY;

use super::builtins::{Access, Builtin, Report, Stage};
use super::module::{DRIVES, DriveOf, SLAB};
use super::notes::{Note, NoteKind};
use crate::shader::ast::Shader;

/// What kind of material a shader becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShaderKind {
    /// `shader_type spatial`: a surface.
    #[default]
    Spatial,
    /// `shader_type sky`.
    Sky,
    /// `shader_type fog`.
    Fog,
}

/// The sky's outputs: `COLOR` is its radiance.
const SKY_DRIVES: [DriveOf; 1] = [DriveOf {
    field: "emissive",
    output: "COLOR",
}];

/// The fog's outputs (`density` is the `fog.density` drive).
const FOG_DRIVES: [DriveOf; 3] = [
    DriveOf {
        field: "base_color",
        output: "ALBEDO",
    },
    DriveOf {
        field: "emissive",
        output: "EMISSION",
    },
    DriveOf {
        field: "density",
        output: "DENSITY",
    },
];

impl ShaderKind {
    /// The kind `shader_type` names (`None`: not a material).
    pub fn of(shader_type: &str) -> Option<Self> {
        match shader_type {
            "spatial" => Some(Self::Spatial),
            "sky" => Some(Self::Sky),
            "fog" => Some(Self::Fog),
            _ => None,
        }
    }

    /// The material domain it lowers in.
    pub fn domain(self) -> MaterialDomain {
        match self {
            Self::Spatial => MaterialDomain::Surface,
            Self::Sky => MaterialDomain::Sky,
            Self::Fog => MaterialDomain::Fog,
        }
    }

    /// The stage function computing the outputs.
    pub fn entry(self) -> &'static str {
        match self {
            Self::Spatial => "fragment",
            Self::Sky => "sky",
            Self::Fog => "fog",
        }
    }

    /// The stage that function is lowered in.
    pub fn stage(self) -> Stage {
        match self {
            Self::Spatial => Stage::Fragment,
            Self::Sky => Stage::Sky,
            Self::Fog => Stage::Fog,
        }
    }

    /// The outputs that drive the material, in header order.
    pub fn drives(self) -> &'static [DriveOf] {
        match self {
            Self::Spatial => &DRIVES,
            Self::Sky => &SKY_DRIVES,
            Self::Fog => &FOG_DRIVES,
        }
    }

    /// Whether it shades a surface: only surfaces run `vertex()` and `light()` (M21 21.16;
    /// sky and fog shaders have neither).
    pub fn surface(self) -> bool {
        self == Self::Spatial
    }
}

/// The drive target an output's field names.
pub fn target(field: &str) -> String {
    match field {
        "density" => FOG_DENSITY.to_owned(),
        _ => format!("{SLAB}.{field}"),
    }
}

/// The drive output `field` in `kind` (`None`: not one of its drives).
pub fn drive_of(kind: ShaderKind, target_name: &str) -> Option<DriveOf> {
    kind.drives()
        .iter()
        .copied()
        .find(|d| target(d.field) == target_name)
}

const fn value(ty: &'static str, slang: &'static str) -> Builtin {
    Builtin {
        ty,
        access: Access::Value(slang),
        on_use: None,
        on_write: None,
    }
}

const fn output(ty: &'static str) -> Builtin {
    Builtin {
        ty,
        access: Access::Fragment,
        on_use: None,
        on_write: None,
    }
}

const fn noted(b: Builtin, kind: NoteKind, message: &'static str) -> Builtin {
    Builtin {
        on_use: Some(Report {
            kind,
            message,
            step: None,
        }),
        ..b
    }
}

/// Built-ins of `sky()` (and the global ones it keeps).
pub fn sky(name: &str) -> Option<Builtin> {
    let b = match name {
        "EYEDIR" => value("vec3", "gd_cx.i.domain[0].xyz"),
        "SKY_COORDS" => noted(
            value("vec2", "sg_equirect_uv(gd_cx.i.domain[0].xyz)"),
            NoteKind::Approximated,
            "the engine's panorama mapping (u = 0.5 toward −Z, v = 0 straight up)",
        ),
        "POSITION" => value("vec3", "gd_cx.i.camera"),
        "LIGHT0_DIRECTION" => value("vec3", "gd_cx.i.domain[1].xyz"),
        "LIGHT0_ENABLED" => value("bool", "any(gd_cx.i.domain[2].xyz > 0.0)"),
        "LIGHT0_COLOR" => value(
            "vec3",
            "(gd_cx.i.domain[2].xyz / max(max(max(gd_cx.i.domain[2].x, gd_cx.i.domain[2].y), gd_cx.i.domain[2].z), 1e-6))",
        ),
        "LIGHT0_ENERGY" => noted(
            value(
                "float",
                "max(max(gd_cx.i.domain[2].x, gd_cx.i.domain[2].y), gd_cx.i.domain[2].z)",
            ),
            NoteKind::Approximated,
            "the sun's illuminance in lux, not Godot's unitless energy (scale the shader's use)",
        ),
        "LIGHT0_SIZE" => noted(
            value("float", "0.0"),
            NoteKind::NeedsAgent,
            "the sun's angular size isn't a sky input; 0 stands in (give the disc a size \
             uniform)",
        ),
        "LIGHT1_ENABLED" | "LIGHT2_ENABLED" | "LIGHT3_ENABLED" => noted(
            value("bool", "false"),
            NoteKind::NeedsAgent,
            "the sky sees one light, the first directional light; off stands in",
        ),
        "LIGHT1_DIRECTION" | "LIGHT2_DIRECTION" | "LIGHT3_DIRECTION" | "LIGHT1_COLOR"
        | "LIGHT2_COLOR" | "LIGHT3_COLOR" => noted(
            value("vec3", "float3(0.0)"),
            NoteKind::NeedsAgent,
            "the sky sees one light, the first directional light; zero stands in",
        ),
        "LIGHT1_ENERGY" | "LIGHT2_ENERGY" | "LIGHT3_ENERGY" | "LIGHT1_SIZE" | "LIGHT2_SIZE"
        | "LIGHT3_SIZE" => noted(
            value("float", "0.0"),
            NoteKind::NeedsAgent,
            "the sky sees one light, the first directional light; zero stands in",
        ),
        "AT_CUBEMAP_PASS" | "AT_HALF_RES_PASS" | "AT_QUARTER_RES_PASS" => noted(
            value("bool", "false"),
            NoteKind::Approximated,
            "the sky is drawn and captured in one full-resolution pass",
        ),
        "SCREEN_UV" | "FRAGCOORD" => noted(
            value(
                if name == "SCREEN_UV" { "vec2" } else { "vec4" },
                if name == "SCREEN_UV" {
                    "float2(0.5)"
                } else {
                    "float4(0.0)"
                },
            ),
            NoteKind::NeedsAgent,
            "the sky's screen position isn't a sky input (it is captured for lighting too); \
             use EYEDIR",
        ),
        "COLOR" => output("vec3"),
        "ALPHA" => Builtin {
            on_write: Some(Report {
                kind: NoteKind::Dropped,
                message: "the sky is opaque",
                step: None,
            }),
            ..output("float")
        },
        "FOG" => Builtin {
            on_write: Some(Report {
                kind: NoteKind::Dropped,
                message: "the world's fog applies to the sky as to surfaces",
                step: None,
            }),
            ..output("vec4")
        },
        _ => return kept_global(name),
    };
    Some(b)
}

/// Built-ins of `fog()` (and the global ones it keeps).
pub fn fog(name: &str) -> Option<Builtin> {
    let b = match name {
        "WORLD_POSITION" => value("vec3", "gd_cx.i.world"),
        "OBJECT_POSITION" => value("vec3", "gd_cx.i.model[3].xyz"),
        "UVW" => value("vec3", "gd_cx.i.domain[0].xyz"),
        "SIZE" => value("vec3", "gd_cx.i.domain[1].xyz"),
        "SDF" => value("float", "gd_cx.i.domain[2].x"),
        "ALBEDO" | "EMISSION" => output("vec3"),
        "DENSITY" => Builtin {
            on_write: Some(Report {
                kind: NoteKind::Approximated,
                message: "a negative density (fog removed) is clamped to 0",
                step: None,
            }),
            ..output("float")
        },
        _ => return kept_global(name),
    };
    Some(b)
}

/// The global built-ins sky and fog shaders keep: the time and the constants.
fn kept_global(name: &str) -> Option<Builtin> {
    let b = match name {
        "TIME" => value("float", "gd_cx.i.time"),
        "PI" => value("float", "3.14159265358979"),
        "TAU" => value("float", "6.28318530717959"),
        "E" => value("float", "2.71828182845905"),
        "CAMERA_POSITION_WORLD" => value("vec3", "gd_cx.i.camera"),
        _ => return None,
    };
    Some(b)
}

/// The stand-in graph's op for a sky or fog built-in, and its width.
pub fn stand_in_op(kind: ShaderKind, name: &str) -> Option<(&'static str, u8)> {
    match (kind, name) {
        (ShaderKind::Sky, "EYEDIR") => Some(("sky.eye_direction", 3)),
        (ShaderKind::Sky, "SKY_COORDS") => Some(("sky.coords", 2)),
        (ShaderKind::Sky, "LIGHT0_DIRECTION") => Some(("sky.sun_direction", 3)),
        (ShaderKind::Sky, "POSITION") => Some(("input.camera_position", 3)),
        (ShaderKind::Fog, "WORLD_POSITION") => Some(("input.position", 3)),
        (ShaderKind::Fog, "OBJECT_POSITION") => Some(("input.object_world_position", 3)),
        (ShaderKind::Fog, "UVW") => Some(("fog.uvw", 3)),
        (ShaderKind::Fog, "SIZE") => Some(("fog.size", 3)),
        (ShaderKind::Fog, "SDF") => Some(("fog.sdf", 1)),
        _ => None,
    }
}

/// The scaffold of a `sky` or `fog` shader (`kind` its `shader_type`): its render modes are
/// noted (the engine draws the sky in one full-resolution pass and fog in the froxel volume), and
/// a shader without its stage function is refused.
pub fn scaffold(shader: &Shader, kind: &str, notes: &mut Vec<Note>) -> Result<ShaderKind, String> {
    let Some(k) = ShaderKind::of(kind).filter(|k| *k != ShaderKind::Spatial) else {
        return Err(format!("shader_type {kind} isn't a sky or fog shader"));
    };
    if shader.function(k.entry()).is_none() {
        return Err(format!("a {kind} shader without {}()", k.entry()));
    }
    for (mode, at) in &shader.render_modes {
        notes.push(Note::new(
            *at,
            NoteKind::Dropped,
            mode.clone(),
            format!("render_mode {mode}: the engine draws {kind} its own way"),
        ));
    }
    for (what, at) in &shader.other {
        notes.push(Note::new(
            *at,
            NoteKind::Dropped,
            what.clone(),
            format!("{what} isn't kept"),
        ));
    }
    Ok(k)
}
