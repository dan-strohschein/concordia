//! The Slang material module of a spatial shader: the header block, the shader's constants,
//! structs and functions, `vertex()` and `fragment()` over Godot's built-in state, and the
//! `material_pixel` / `material_vertex` entry points that turn that state into drives.
//!
//! `light()` (M21 21.16) becomes `material_light`, run once per light with the light as a
//! `ShaderLight`: its `DIFFUSE_LIGHT` and `SPECULAR_LIGHT` drive the custom-lit slab's light
//! function. It reads the varyings the pixel entry left (M21 21.66); it samples textures at a
//! varying UV at the level the pixel's footprint picks, from the varying's derivatives the pixel
//! entry left (M21 21.85), and others at their full-size level. A `light()` that can't run per light (it takes derivatives, reads the scene, or
//! doesn't translate) is left out with a NeedsAgent note, and the surface keeps the standard
//! lighting. A written `NORMAL` drives the surface normal in its vertex tangent frame (21.66).
//!
//! `vertex()` runs in both stages: per vertex for the World Position Offset (Godot's model-space
//! `VERTEX` change, turned and scaled into the world by the node's transform), and per pixel for the varyings and the UVs and colour it writes (exact where they
//! are affine in the vertex attributes, smoother otherwise).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use concordia_assets::MaterialDomain;
use concordia_material_graph::{
    OffsetScaling, OffsetSpace, PIXEL_DEPTH_OFFSET, PIXEL_FOG, SlangHeader, WORLD_POSITION_OFFSET,
};

use super::builtins::{self, LIGHT_OUTPUTS, Stage};
use super::consts::ConstEnv;
use super::domains::{self, ShaderKind};
use super::functions;
use super::lower::{Env, LIGHT_PASS, Lower, Sig, Used, array_reader};
use super::names::slang_name;
use super::notes::{Note, NoteKind, Unsupported};
use super::params::{Params, UniformKind};
use super::stand_in::{self, Nearest};
use super::types::Ty;
use super::{AlphaUse, Outcome, SlangShader};
use crate::shader::ast::{Function, Shader, StructDef, VarDecl};
use crate::shader::error::At;

/// The slab the drives write (interchange lowers a material's PBR inputs to it).
pub const SLAB: &str = concordia_interchange::BASE_SLAB;

/// A drive and the fragment output it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriveOf {
    /// The slab field.
    pub field: &'static str,
    /// The Godot output it reads.
    pub output: &'static str,
}

/// Opens the per-instance parameters' row constants (written by verification, M21 21.10).
pub const ROWS_BEGIN: &str =
    "// The per-instance parameters' block rows, as the stand-in declares them.\n";
/// Closes them.
pub const ROWS_END: &str = "// (end of block rows)\n\n";

/// The fragment outputs that drive the slab, in header order.
pub const DRIVES: [DriveOf; 7] = [
    DriveOf {
        field: "base_color",
        output: "ALBEDO",
    },
    DriveOf {
        field: "metallic",
        output: "METALLIC",
    },
    DriveOf {
        field: "roughness",
        output: "ROUGHNESS",
    },
    DriveOf {
        field: "specular",
        output: "SPECULAR",
    },
    DriveOf {
        field: "occlusion",
        output: "AO",
    },
    DriveOf {
        field: "normal",
        output: "NORMAL_MAP",
    },
    DriveOf {
        field: "emissive",
        output: "EMISSION",
    },
];

/// Every lowered function and what they use.
struct Lowered {
    text: String,
    vertex: Option<(String, Used)>,
    fragment: Option<(String, Used)>,
    light: Option<(String, Used)>,
    functions: BTreeMap<String, Used>,
    all: Used,
}

/// Builds the module (before verification).
pub fn build(
    shader: &Shader,
    kind: ShaderKind,
    nearest: &Nearest,
    set: Option<&BTreeSet<String>>,
    notes: &mut Vec<Note>,
) -> Result<Outcome, Unsupported> {
    let fixed = super::bound::fixed_uniforms(shader, set);
    let mut env = environment(shader, notes)?;
    env.ui = kind == ShaderKind::CanvasItem;
    env.light = kind.surface() && shader.function("light").is_some();
    let lowered = lower_all(shader, kind, &env, notes)?;
    let world = shader
        .render_modes
        .iter()
        .any(|(m, _)| m == "world_vertex_coords");
    let wpo = offset(shader, &lowered, world, &fixed, notes);
    let alpha = alpha_use(kind, &lowered);
    let drives = drives(kind, &lowered, wpo, alpha);
    if drives.is_empty() {
        return Ok(Outcome::Plain);
    }
    depth_note(shader, &drives, notes);
    fog_note(shader, &drives, notes);
    let (max_world_position_offset, offset_scaling) = offset_bound(shader, &lowered, world, &fixed);
    let header = SlangHeader {
        parameters: env.params.header.clone(),
        drives: drives.iter().map(|(d, _)| d.clone()).collect(),
        per_frame: lowered.all.time,
        max_world_position_offset,
        offset_scaling,
    };
    let code = module_text(shader, kind, &env, &lowered, &header, &drives, world, alpha)?;
    let (graph, stand_in) = stand_in::build(shader, kind, &env, &header.drives, nearest);
    let instance = lowered
        .all
        .instance
        .iter()
        .filter_map(|name| match &env.params.uniforms.get(name)?.kind {
            UniformKind::Instance(p) => Some((name.clone(), p.clone())),
            _ => None,
        })
        .collect();
    unread_instance_notes(shader, &env, &lowered.all, notes);
    Ok(Outcome::Slang(Box::new(SlangShader {
        code,
        header,
        params: env.params,
        alpha,
        stand_in,
        graph,
        instance,
        instance_custom: lowered.all.instance_custom,
        domain: domain_of(kind, &lowered.all, notes),
        moved: moved_vertex(shader, &lowered, offset_scaling, fixed),
    })))
}

/// The domain the material lowers in: `kind`'s, except that a canvas item reading the screen
/// is lowered to a post-process material drawn in its box after tone mapping (M21 21.61, 21.86;
/// Unreal: a UI material can't read the scene, a post-process one reads `PostProcessInput0`).
fn domain_of(kind: ShaderKind, all: &Used, notes: &mut Vec<Note>) -> MaterialDomain {
    if kind != ShaderKind::CanvasItem || !all.scene {
        return kind.domain();
    }
    notes.push(Note::new(
        At::default(),
        NoteKind::Info,
        "hint_screen_texture",
        "a canvas item reading the screen is drawn in its box as a post-process material after \
         tone mapping, under the UI (Unreal's After Tonemapping post-process material reading \
         PostProcessInput0, display-encoded as Godot's 2D canvas sees it)"
            .to_owned(),
    ));
    MaterialDomain::PostProcess
}

/// Notes each per-instance parameter the code never reads: instances' values for it do nothing.
fn unread_instance_notes(shader: &Shader, env: &Env, used: &Used, notes: &mut Vec<Note>) {
    for u in &shader.uniforms {
        let declared = env
            .params
            .uniforms
            .get(&u.name)
            .is_some_and(|i| matches!(i.kind, UniformKind::Instance(_)));
        if declared && !used.instance.contains(&u.name) {
            notes.push(Note::new(
                u.at,
                NoteKind::Dropped,
                "instance_uniform",
                format!(
                    "instance uniform `{}` isn't read by the shader; instances' values for it have \
                     no effect",
                    u.name
                ),
            ));
        }
    }
}

/// The environment every function is lowered in: uniforms, constants, structs, signatures and
/// varyings.
fn environment(shader: &Shader, notes: &mut Vec<Note>) -> Result<Env, Unsupported> {
    let values = ConstEnv::new(&shader.consts);
    let params = Params::build(&shader.uniforms, &values, notes)?;
    let mut env = Env {
        params,
        values,
        ..Env::default()
    };
    for c in &shader.consts {
        let ty = decl_type(c, &env.values)?;
        env.consts.insert(c.name.clone(), (slang_name(&c.name), ty));
    }
    for s in &shader.structs {
        let fields = s
            .fields
            .iter()
            .map(|(ty, name)| {
                let len = ty
                    .array
                    .as_ref()
                    .and_then(|n| n.as_ref())
                    .and_then(|n| env.values.length(n));
                (name.clone(), slang_name(name), Ty::of(ty, len))
            })
            .collect();
        env.structs.insert(s.name.clone(), fields);
    }
    for f in shader.functions.iter().filter(|f| !is_stage(&f.name)) {
        let sig = Sig {
            slang: slang_name(&f.name),
            params: f.params.iter().map(|p| Ty::of(&p.ty, None)).collect(),
            ret: Ty::of(&f.ret, None),
        };
        env.functions.entry(f.name.clone()).or_default().push(sig);
    }
    for v in &shader.varyings {
        let len =
            v.ty.array
                .as_ref()
                .and_then(|n| n.as_ref())
                .and_then(|n| env.values.length(n));
        env.varyings
            .insert(v.name.clone(), (slang_name(&v.name), Ty::of(&v.ty, len)));
    }
    Ok(env)
}

fn is_stage(name: &str) -> bool {
    matches!(
        name,
        "vertex" | "fragment" | "light" | "start" | "process" | "sky" | "fog"
    )
}

fn decl_type(d: &VarDecl, values: &ConstEnv) -> Result<Ty, Unsupported> {
    let len = match &d.ty.array {
        None => None,
        Some(Some(n)) => Some(values.length(n).ok_or_else(|| {
            Unsupported::new(
                d.at,
                "array",
                format!("`{}`: an array size that isn't constant", d.name),
            )
        })?),
        Some(None) => match d.init.as_ref().map(|e| &e.kind) {
            Some(
                crate::shader::ast::ExprKind::List(i)
                | crate::shader::ast::ExprKind::ArrayCtor(_, i),
            ) => Some(i.len()),
            _ => None,
        },
    };
    Ok(Ty::of(&d.ty, len))
}

/// Lowers constants, structs, the shader's functions and its stages.
fn lower_all(
    shader: &Shader,
    kind: ShaderKind,
    env: &Env,
    notes: &mut Vec<Note>,
) -> Result<Lowered, Unsupported> {
    let mut text = String::new();
    let mut all = Used::default();
    for c in &shader.consts {
        let mut l = Lower::new(env, Stage::Function, Ty::Void);
        let line = l.decl(c)?;
        let _ = writeln!(text, "static {line};");
        merge(&mut all, &l.used);
        notes.append(&mut l.notes);
    }
    for s in &shader.structs {
        struct_text(s, env, &mut text);
    }
    let mut functions = BTreeMap::new();
    for f in shader.functions.iter().filter(|f| !is_stage(&f.name)) {
        let (body, used) = function(f, env, Stage::Function, notes)?;
        text.push_str(&body);
        merge(&mut all, &used);
        functions.insert(f.name.clone(), used);
    }
    let mut stage = |name: &str, stage: Stage| -> Result<Option<(String, Used)>, Unsupported> {
        let Some(f) = shader.function(name) else {
            return Ok(None);
        };
        let (body, used) = function(f, env, stage, notes)?;
        merge(&mut all, &used);
        Ok(Some((body, used)))
    };
    let vertex = match kind.surface() {
        true => stage("vertex", Stage::Vertex)?,
        false => None,
    };
    let fragment = stage(kind.entry(), kind.stage())?;
    let light = match kind.surface() {
        true => light_stage(shader, env, &functions, notes),
        false => None,
    };
    if let Some((_, used)) = &light {
        merge(&mut all, used);
    }
    Ok(Lowered {
        text,
        vertex,
        fragment,
        light,
        functions,
        all,
    })
}

/// `light()` lowered to run per light, or `None` with a NeedsAgent note saying why it can't.
fn light_stage(
    shader: &Shader,
    env: &Env,
    functions: &BTreeMap<String, Used>,
    notes: &mut Vec<Note>,
) -> Option<(String, Used)> {
    let f = shader.function("light")?;
    let mut own = Vec::new();
    let why = match function(f, env, Stage::Light, &mut own) {
        Err(u) => format!("{} (`{}`)", u.message, u.feature),
        Ok((body, used)) => match reach(&used, functions, |u| u.light_blocked) {
            Some((_, what)) => format!("it {what}, which can't run per light"),
            None => {
                notes.append(&mut own);
                return Some((body, used));
            }
        },
    };
    notes.push(Note::new(
        f.at,
        NoteKind::NeedsAgent,
        "light",
        format!(
            "light() isn't translated: {why}; the surface is lit by the engine's standard \
             lighting (rewrite it as the material's `{}`)",
            concordia_material_graph::slang::LIGHT_FUNCTION
        ),
    ));
    None
}

fn merge(all: &mut Used, used: &Used) {
    all.helpers.extend(used.helpers.iter().copied());
    all.arrays.extend(used.arrays.iter().cloned());
    all.time |= used.time;
    all.instance.extend(used.instance.iter().cloned());
    all.instance_custom |= used.instance_custom;
    all.scene |= used.scene;
}

fn struct_text(s: &StructDef, env: &Env, out: &mut String) {
    let _ = writeln!(out, "struct {}\n{{", slang_name(&s.name));
    for (_, slang, ty) in env.structs.get(&s.name).into_iter().flatten() {
        let _ = writeln!(out, "    {} {slang}{};", ty.slang(), ty.array_suffix());
    }
    out.push_str("};\n\n");
}

/// One function: its Slang text and what it used. Stage functions become `gd_vertex` and
/// `gd_fragment` over the built-in state.
fn function(
    f: &Function,
    env: &Env,
    stage: Stage,
    notes: &mut Vec<Note>,
) -> Result<(String, Used), Unsupported> {
    let ret = Ty::of(&f.ret, None);
    let mut l = Lower::new(env, stage, ret.clone());
    let mut params = vec![
        "ShaderCx<D> gd_cx".to_owned(),
        "MaterialParams gd_p".to_owned(),
    ];
    match stage {
        Stage::Vertex => {
            params.extend(["inout GdVertex gd_v".into(), "inout GdVarying gd_vy".into()])
        }
        Stage::Fragment | Stage::Sky | Stage::Fog | Stage::Canvas => params.extend([
            "GdVertex gd_v".into(),
            "inout GdVarying gd_vy".into(),
            "inout GdFragment gd_f".into(),
        ]),
        Stage::Light => params.extend([
            "ShaderLight gd_li".into(),
            "GdVarying gd_vy_in".into(),
            "inout GdLight gd_l".into(),
        ]),
        Stage::Function => {
            // Godot lets functions read and write varyings; they get the caller's.
            params.push("inout GdVarying gd_vy".into());
            for p in &f.params {
                let ty = Ty::of(&p.ty, None);
                let name = l.declare(&p.name, ty.clone());
                let dir = match p.dir {
                    crate::shader::ast::ParamDir::In => "",
                    crate::shader::ast::ParamDir::Out => "out ",
                    crate::shader::ast::ParamDir::InOut => "inout ",
                };
                params.push(format!("{dir}{} {name}{}", ty.slang(), ty.array_suffix()));
            }
        }
    }
    let name = match stage {
        Stage::Vertex => "gd_vertex".to_owned(),
        Stage::Fragment | Stage::Sky | Stage::Fog | Stage::Canvas => "gd_fragment".to_owned(),
        Stage::Light => "gd_light".to_owned(),
        Stage::Function => slang_name(&f.name),
    };
    let mut body = String::new();
    if stage == Stage::Light {
        // The varyings vertex() and fragment() left at the pixel (M21 21.66), read-only here.
        body.push_str("    GdVarying gd_vy = gd_vy_in;\n");
    }
    l.block(&f.body, 1, &mut body)?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} {name}<D : IShaderData>({})\n{{\n{body}}}\n",
        ret.slang(),
        params.join(", ")
    );
    notes.append(&mut l.notes);
    Ok((out, l.used))
}

/// The World Position Offset reach of a material whose `vertex()` replaces the model-view matrix,
/// per unit of the mesh's radius (M21 21.52, 21.84): a billboard turns a vertex at most twice its
/// distance from the pivot, so each instance's bound is twice its mesh's radius times its scale.
pub const BILLBOARD_PER_RADIUS: f32 = 2.0;

/// The World Position Offset bound of a material whose `vertex()` writes a clip-space `POSITION`
/// (M21 21.71): the largest, as the vertex may land anywhere in view (so the mesh is culled as if
/// it could).
pub const CLIP_WPO_BOUND: f32 = concordia_assets::Material::MAX_WORLD_POSITION_OFFSET;

/// The largest World Position Offset bound derived for a material whose `vertex()` moves `VERTEX`
/// (M21 21.73, 21.76; Unreal's Max World Position Offset Displacement); a longer or underivable
/// offset takes [`UNBOUNDED_WPO`].
pub const VERTEX_WPO_BOUND: f32 = 10.0;

/// The bound of a moved vertex whose offset can't be bounded (M21 21.100): none, as Unreal's Max
/// World Position Offset Displacement 0, so the offset isn't clamped and the mesh is culled by
/// its own bounds, grown by its node's `extra_cull_margin` or replaced by its `custom_aabb`
/// (`CullBounds`), as Godot culls it.
pub const UNBOUNDED_WPO: f32 = 0.0;

/// The least bound a derived one is given, so rounding never clamps a real offset.
const MIN_WPO_BOUND: f32 = 0.01;

/// The most reach per unit of the mesh's radius a derived bound keeps (else the fallback).
const MAX_PER_RADIUS: f64 = 10.0;

/// The header's World Position Offset bound and how it follows each instance (M21 21.84): a
/// clip-space position's (world units); a billboard's (its mesh's radius, per instance); a moved
/// vertex's (the mesh's own units, or world units under `world_vertex_coords`); or none (the
/// material's default).
fn offset_bound(
    shader: &Shader,
    lowered: &Lowered,
    world: bool,
    fixed: &BTreeSet<String>,
) -> (Option<f32>, OffsetScaling) {
    if vertex_writes(lowered, "POSITION") {
        return (Some(CLIP_WPO_BOUND), OffsetScaling::default());
    }
    let moved = vertex_writes(lowered, "VERTEX").then(|| moved_bound(shader, fixed));
    if billboard(lowered, world) {
        let m = moved.unwrap_or(Moved {
            len: MIN_WPO_BOUND,
            per_radius: 0.0,
            derived: true,
        });
        let scaling = OffsetScaling {
            space: OffsetSpace::Billboard,
            per_radius: BILLBOARD_PER_RADIUS + m.per_radius,
        };
        return (Some(m.len), scaling);
    }
    match moved {
        Some(m) => {
            let space = match world {
                true => OffsetSpace::World,
                false => OffsetSpace::Object,
            };
            let scaling = OffsetScaling {
                space,
                per_radius: m.per_radius,
            };
            (Some(m.len), scaling)
        }
        None => (None, OffsetScaling::default()),
    }
}

/// A moved vertex's bound (M21 21.76, 21.84): `len` plus `per_radius` per unit of the mesh's
/// radius, and whether it was derived.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Moved {
    len: f32,
    per_radius: f32,
    derived: bool,
}

/// A moved vertex's bound: the longest offset `vertex()` can add to `VERTEX` within its uniforms'
/// `hint_range`s (M21 21.76), below [`VERTEX_WPO_BOUND`], else [`UNBOUNDED_WPO`] (M21 21.100); a
/// branch the `fixed` uniforms switch off adds nothing (M21 21.82).
fn moved_bound(shader: &Shader, fixed: &BTreeSet<String>) -> Moved {
    padded_bound(super::bound::vertex_offset(shader, fixed))
}

/// An offset's bound padded (×1.001, at least [`MIN_WPO_BOUND`]) when below
/// [`VERTEX_WPO_BOUND`], else [`UNBOUNDED_WPO`].
fn padded_bound(offset: Option<super::bound::Offset>) -> Moved {
    match offset {
        Some(o) if (o.len as f32) < VERTEX_WPO_BOUND && o.per_radius <= MAX_PER_RADIUS => Moved {
            len: (o.len as f32 * 1.001).clamp(MIN_WPO_BOUND, VERTEX_WPO_BOUND),
            per_radius: o.per_radius as f32 * 1.001,
            derived: true,
        },
        _ => Moved {
            len: UNBOUNDED_WPO,
            per_radius: 0.0,
            derived: false,
        },
    }
}

/// How a material's own values bound a moved vertex (M21 21.81): the shader, and the header's
/// reach per unit of the mesh's radius (M21 21.84), which a material's own bound may not exceed.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedVertex {
    shader: std::sync::Arc<Shader>,
    /// The header's per-radius reach beyond a billboard's own.
    per_radius: f32,
    /// The uniforms the project never sets (M21 21.82).
    fixed: BTreeSet<String>,
}

impl MovedVertex {
    /// The bound `values` (a material's uniforms by Godot name, as components) give, when
    /// derived within the header's per-radius reach (the header's bound stays the ceiling).
    pub fn bound(&self, values: &std::collections::BTreeMap<String, Vec<f64>>) -> Option<f32> {
        let offset = super::bound::vertex_offset_with(&self.shader, values, &self.fixed);
        let m = padded_bound(offset);
        (m.derived && m.per_radius <= self.per_radius).then_some(m.len)
    }
}

/// The moved vertex a material's values can bound, when `vertex()` moves `VERTEX` (not
/// `POSITION`), under the header's `scaling`.
fn moved_vertex(
    shader: &Shader,
    lowered: &Lowered,
    scaling: OffsetScaling,
    fixed: BTreeSet<String>,
) -> Option<MovedVertex> {
    let own = match scaling.space {
        OffsetSpace::Billboard => BILLBOARD_PER_RADIUS,
        _ => 0.0,
    };
    (!vertex_writes(lowered, "POSITION") && vertex_writes(lowered, "VERTEX")).then(|| MovedVertex {
        shader: std::sync::Arc::new(shader.clone()),
        per_radius: scaling.per_radius - own,
        fixed,
    })
}

/// Notes a written `FOG` lowered to the material's own fog (M21 21.78).
fn fog_note(shader: &Shader, drives: &[(String, String)], notes: &mut Vec<Note>) {
    if !drives.iter().any(|(d, _)| d == PIXEL_FOG) {
        return;
    }
    let at = shader
        .function("fragment")
        .map(|f| f.at)
        .unwrap_or_default();
    notes.push(Note::new(
        at,
        NoteKind::Info,
        "FOG",
        "FOG: the written fog replaces the scene's on the surface (its colour blended over FOG.a \
         of the pixel), as a material with Unreal's Apply Fogging off that adds its own haze"
            .to_owned(),
    ));
}

/// Notes a written `DEPTH` lowered to the Pixel Depth Offset drive (M21 21.71).
fn depth_note(shader: &Shader, drives: &[(String, String)], notes: &mut Vec<Note>) {
    if !drives.iter().any(|(d, _)| d == PIXEL_DEPTH_OFFSET) {
        return;
    }
    let at = shader
        .function("fragment")
        .map(|f| f.at)
        .unwrap_or_default();
    notes.push(Note::new(
        at,
        NoteKind::Info,
        "DEPTH",
        "DEPTH: the written depth drives a Pixel Depth Offset (its view depth less the surface's), \
         written in the camera's depth passes and pushed along each shadow view; a depth nearer \
         than the surface's is held at the surface's, as Unreal's Pixel Depth Offset only pushes \
         away"
            .to_owned(),
    ));
}

/// Whether every offset `vertex()` adds sits in a branch the `fixed` uniforms' defaults keep off
/// (M21 21.82), where without them it moves vertices.
fn switched_off(shader: &Shader, fixed: &BTreeSet<String>) -> bool {
    !fixed.is_empty()
        && super::bound::vertex_offset(shader, fixed) == Some(super::bound::Offset::NONE)
        && super::bound::vertex_offset(shader, &BTreeSet::new()) != Some(super::bound::Offset::NONE)
}

/// Whether `vertex()` replaces `MODELVIEW_MATRIX` (a billboard, M21 21.52) and the offset places
/// the mesh through it (in model space only: `world_vertex_coords` leaves the model matrix out).
fn billboard(lowered: &Lowered, world: bool) -> bool {
    !world
        && lowered
            .vertex
            .as_ref()
            .is_some_and(|(_, u)| u.written.contains("MODELVIEW_MATRIX"))
}

/// Whether the vertex offset can run: `vertex()` writes `VERTEX` or `MODELVIEW_MATRIX`, per
/// vertex.
fn offset(
    shader: &Shader,
    lowered: &Lowered,
    world: bool,
    fixed: &BTreeSet<String>,
    notes: &mut Vec<Note>,
) -> bool {
    let Some((text, used)) = &lowered.vertex else {
        return false;
    };
    let at = shader.function("vertex").map(|f| f.at).unwrap_or_default();
    let turns = used.written.contains("MODELVIEW_MATRIX");
    if turns && world {
        notes.push(Note::new(
            at,
            NoteKind::NeedsAgent,
            "MODELVIEW_MATRIX",
            "MODELVIEW_MATRIX: a replaced model-view matrix with world_vertex_coords isn't \
             applied; the mesh is placed as usual",
        ));
    }
    let clip = used.written.contains("POSITION");
    if !used.written.contains("VERTEX") && !billboard(lowered, world) && !clip {
        return false;
    }
    if shader
        .render_modes
        .iter()
        .any(|(m, _)| m == "skip_vertex_transform")
    {
        notes.push(Note::new(
            at,
            NoteKind::NeedsAgent,
            "skip_vertex_transform",
            "vertex() places vertices in view space itself (skip_vertex_transform); the mesh is \
             placed as usual",
        ));
        return false;
    }
    match pixel_only(used, &lowered.functions) {
        Some((where_, why)) => {
            notes.push(Note::new(
                where_,
                NoteKind::NeedsAgent,
                "vertex_texture",
                format!(
                    "vertex() {why}, which the vertex stage can't; its VERTEX change isn't \
                     applied (bake it into the mesh, or compute it without the texture)"
                ),
            ));
            false
        }
        None if clip => {
            notes.push(Note::new(
                at,
                NoteKind::Info,
                "POSITION",
                format!(
                    "POSITION: the clip-space position places the vertex through a World Position \
                     Offset (brought back to the world through the inverse projection and view; \
                     a position at or behind the eye, w <= 0, keeps the mesh's own), bounded by \
                     {CLIP_WPO_BOUND} m, so the mesh is culled as if it could move that far{}",
                    match full_screen(shader, text, used) {
                        true =>
                            "; a full-screen quad stays a mesh at the near plane: the \
                                 PostProcess domain has no scene depth or view transforms",
                        false => "",
                    }
                ),
            ));
            true
        }
        None if billboard(lowered, world) => {
            notes.push(billboard_note(shader, at));
            true
        }
        None if switched_off(shader, fixed) => {
            notes.push(Note::new(
                at,
                NoteKind::Info,
                "VERTEX",
                format!(
                    "vertex() moves vertices only in branches its uniforms switch off at their \
                     defaults, and no material, scene or script of the project sets them (as \
                     Unreal compiles out a static switch): the World Position Offset is bounded \
                     by {MIN_WPO_BOUND} m"
                ),
            ));
            true
        }
        None => {
            notes.push(moved_note(moved_bound(shader, fixed), world, at));
            true
        }
    }
}

/// The note on a billboard (M21 21.84): its bound follows each instance's mesh and scale; its
/// normals aren't turned, which only a lit material reads.
fn billboard_note(shader: &Shader, at: At) -> Note {
    let unshaded = shader.render_modes.iter().any(|(m, _)| m == "unshaded");
    let (kind, normals) = match unshaded {
        true => (
            NoteKind::Info,
            "its normals aren't turned with it, which an unshaded material never reads",
        ),
        false => (NoteKind::Approximated, "normals aren't turned with it"),
    };
    Note::new(
        at,
        kind,
        "MODELVIEW_MATRIX",
        format!(
            "MODELVIEW_MATRIX: the replaced model-view matrix (a billboard) places the mesh \
             through a World Position Offset bounded per instance by {BILLBOARD_PER_RADIUS} \
             times its mesh's radius times its node's scale (Unreal's per-component bounds), so \
             no instance is culled early; {normals}"
        ),
    )
}

/// The note on a moved vertex (M21 21.84): a derived bound follows each instance's scale (or is
/// in world units) and is Info; the fallback stays approximate.
fn moved_note(m: Moved, world: bool, at: At) -> Note {
    let units = match world {
        true => "in world units (world_vertex_coords)",
        false => "in the mesh's own units, so each instance's bound follows its node's scale",
    };
    let sized = match m.per_radius > 0.0 {
        true => format!(" plus {:.3} times the mesh's radius", m.per_radius),
        false => String::new(),
    };
    match m.derived {
        true => Note::new(
            at,
            NoteKind::Info,
            "VERTEX",
            format!(
                "vertex() moves vertices through a World Position Offset bounded by {:.3} m{sized}, \
                 the most its offset reaches within its uniforms' hint_range limits (a material's \
                 own values tighten it), {units}",
                m.len
            ),
        ),
        false => Note::new(
            at,
            NoteKind::Info,
            "VERTEX",
            format!(
                "vertex() moves vertices through a World Position Offset {units}, unclamped (its \
                 offset isn't bounded by literals or hint_range uniforms; Unreal's Max World \
                 Position Offset Displacement 0): as Godot culls it, the mesh is culled by its own \
                 bounds, grown by its node's extra_cull_margin or replaced by its custom_aabb \
                 (CullBounds)"
            ),
        ),
    }
}

/// Whether `vertex()` draws a full-screen quad: it writes `POSITION` from `VERTEX` without any
/// model, view or projection matrix, and the material draws untested (Godot's idiom for a
/// full-screen pass).
fn full_screen(shader: &Shader, text: &str, vertex: &Used) -> bool {
    // What the matrices lower to (`builtins::global`), and the model-view matrix's field.
    const MATRICES: [&str; 5] = [
        "gd_cx.i.model",
        "gd_cx.i.view_matrix",
        "gd_cx.i.inv_view_matrix",
        "gd_cx.i.projection",
        "gd_cx.i.inv_projection",
    ];
    let untested = shader
        .render_modes
        .iter()
        .any(|(m, _)| m == "depth_test_disabled");
    let reads_matrix =
        vertex.vertex.contains("MODELVIEW_MATRIX") || MATRICES.iter().any(|m| text.contains(m));
    untested && vertex.vertex.contains("VERTEX") && !reads_matrix
}

/// The first pixel-only use in `used` or any function it calls.
fn pixel_only(
    used: &Used,
    functions: &BTreeMap<String, Used>,
) -> Option<(crate::shader::error::At, &'static str)> {
    reach(used, functions, |u| u.pixel_only)
}

/// The first `found` in `used` or any function it calls.
fn reach<T>(
    used: &Used,
    functions: &BTreeMap<String, Used>,
    found: impl Fn(&Used) -> Option<T>,
) -> Option<T> {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<&Used> = vec![used];
    while let Some(u) = stack.pop() {
        if let Some(found) = found(u) {
            return Some(found);
        }
        for call in &u.calls {
            if seen.insert(call.clone())
                && let Some(next) = functions.get(call)
            {
                stack.push(next);
            }
        }
    }
    None
}

/// How the material uses alpha: Godot draws a surface reading the screen or depth texture in its
/// transparent pass, so a scene reader blends (only translucent materials may read the scene); a
/// canvas item reading it is a post-process pass over the scene (M21 21.61), so it doesn't.
fn alpha_use(kind: ShaderKind, lowered: &Lowered) -> AlphaUse {
    let Some((_, used)) = &lowered.fragment else {
        return AlphaUse::Opaque;
    };
    if lowered.all.scene && kind != ShaderKind::CanvasItem {
        return AlphaUse::Blend;
    }
    let scissor = used.written.contains("ALPHA_SCISSOR_THRESHOLD")
        || used.written.contains("ALPHA_HASH_SCALE");
    match (used.discard || scissor, used.written.contains("ALPHA")) {
        (true, _) => AlphaUse::Mask,
        (false, true) => AlphaUse::Blend,
        (false, false) => AlphaUse::Opaque,
    }
}

/// The drives, each with the Slang expression writing it.
fn drives(
    kind: ShaderKind,
    lowered: &Lowered,
    wpo: bool,
    alpha: AlphaUse,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let normal = writes_normal(kind, lowered);
    if lowered.fragment.is_some() || normal {
        let none = Used::default();
        let used = lowered.fragment.as_ref().map_or(&none, |(_, u)| u);
        for d in kind.drives() {
            let written = used.written.contains(d.output)
                || (d.output == "ALBEDO" && alpha != AlphaUse::Opaque)
                || (d.output == "NORMAL_MAP" && normal);
            if written {
                out.push((
                    domains::target(d.field),
                    drive_value(d.output, used, alpha, normal),
                ));
            }
        }
    }
    if let Some((_, used)) = &lowered.light {
        let written: Vec<_> = LIGHT_OUTPUTS
            .iter()
            .filter(|(o, _)| used.written.contains(*o))
            .collect();
        // A light() writing neither still replaces the lighting: its diffuse is dark.
        let written = match written.is_empty() {
            true => vec![&LIGHT_OUTPUTS[0]],
            false => written,
        };
        for (output, target) in written {
            out.push(((*target).to_owned(), format!("gd_l.{output}")));
        }
    }
    if kind.surface()
        && lowered
            .fragment
            .as_ref()
            .is_some_and(|(_, u)| u.written.contains("DEPTH"))
    {
        // A written depth, as Unreal's Pixel Depth Offset (M21 21.71).
        out.push((
            PIXEL_DEPTH_OFFSET.to_owned(),
            "gd_depth_offset(cx.i, gd_f.DEPTH)".to_owned(),
        ));
    }
    if kind.surface()
        && lowered
            .fragment
            .as_ref()
            .is_some_and(|(_, u)| u.written.contains("FOG"))
    {
        // A written fog, as Unreal's Apply Fogging off with the haze in the material (M21 21.78).
        out.push((PIXEL_FOG.to_owned(), "gd_f.FOG".to_owned()));
    }
    if wpo {
        out.push((WORLD_POSITION_OFFSET.to_owned(), String::new()));
    }
    out
}

/// Whether a surface's normal is written (M21 21.66): by fragment(), or by vertex() (a vertex
/// offset's matching normal, Unreal's Normal output beside World Position Offset).
fn writes_normal(kind: ShaderKind, lowered: &Lowered) -> bool {
    kind.surface()
        && [&lowered.vertex, &lowered.fragment].iter().any(|s| {
            s.as_ref()
                .is_some_and(|(_, u)| u.written.contains("NORMAL"))
        })
}

/// Whether `vertex()` writes `name`.
fn vertex_writes(lowered: &Lowered, name: &str) -> bool {
    lowered
        .vertex
        .as_ref()
        .is_some_and(|(_, u)| u.written.contains(name))
}

/// Whether `target` is a light drive (run per light, by `material_light`).
fn is_light(target: &str) -> bool {
    LIGHT_OUTPUTS.iter().any(|(_, t)| *t == target)
}

/// The Slang value of a drive read from the fragment state `gd_f`.
fn drive_value(output: &str, used: &Used, alpha: AlphaUse, normal: bool) -> String {
    match output {
        "ALBEDO" => {
            let a = match (alpha, used.written.contains("ALPHA_SCISSOR_THRESHOLD")) {
                (AlphaUse::Opaque, _) => "1.0".to_owned(),
                (AlphaUse::Blend, _) => "gd_f.ALPHA".to_owned(),
                (AlphaUse::Mask, true) => {
                    "step(gd_f.ALPHA_SCISSOR_THRESHOLD, gd_f.ALPHA)".to_owned()
                }
                (AlphaUse::Mask, false) if used.written.contains("ALPHA") => {
                    "step(0.5, gd_f.ALPHA)".to_owned()
                }
                (AlphaUse::Mask, false) => "1.0".to_owned(),
            };
            let a = match used.discard {
                true => format!("(gd_f.discarded ? 0.0 : {a})"),
                false => a,
            };
            format!("float4(gd_f.ALBEDO, {a})")
        }
        // A written NORMAL in the input's tangent frame, the map over it (M21 21.66).
        "NORMAL_MAP" if normal => {
            let map = match used.written.contains("NORMAL_MAP") {
                true => "gd_normal_map(gd_f.NORMAL_MAP, gd_f.NORMAL_MAP_DEPTH)",
                false => "float3(0.0, 0.0, 1.0)",
            };
            format!("gd_frame_normal(cx.i, gd_f.NORMAL, {map})")
        }
        "NORMAL_MAP" => "gd_normal_map(gd_f.NORMAL_MAP, gd_f.NORMAL_MAP_DEPTH)".to_owned(),
        // A canvas item's discarded pixel is transparent (M21 21.59).
        "COLOR" if used.discard => "(gd_f.discarded ? float4(0.0) : gd_f.COLOR)".to_owned(),
        other => format!("gd_f.{other}"),
    }
}

/// The whole `.slang` text.
#[allow(clippy::too_many_arguments)]
fn module_text(
    shader: &Shader,
    kind: ShaderKind,
    env: &Env,
    lowered: &Lowered,
    header: &SlangHeader,
    drives: &[(String, String)],
    world: bool,
    alpha: AlphaUse,
) -> Result<String, Unsupported> {
    let header_ron = concordia_scene::write_document(header).map_err(|e| {
        Unsupported::new(
            Default::default(),
            "header",
            format!("the header can't be written: {e}"),
        )
    })?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} {header_ron}*/",
        concordia_material_graph::slang::HEADER_START
    );
    out.push_str(
        "// Translated from a Godot shader by Concordia's importer (M21 21.14b); edit the \
         .gdshader and re-import.\n\n",
    );
    if !lowered.all.instance.is_empty() {
        out.push_str(ROWS_BEGIN);
        out.push_str(ROWS_END);
    }
    let fragment_fields = fragment_fields(lowered, alpha);
    let vertex_fields = vertex_fields(lowered, drives);
    helpers(
        &lowered.all,
        (&vertex_fields, &fragment_fields),
        kind,
        world,
        &mut out,
    );
    out.push_str(&lowered.text);
    for name in &lowered.all.arrays {
        array_text(name, &env.params, &mut out);
    }
    state_structs(env, kind, &vertex_fields, &fragment_fields, &mut out);
    if lowered.light.is_some() {
        // The varyings light() reads, left by the pixel stage before the lights (M21 21.66).
        out.push_str("static GdVarying gd_light_vy;\n\n");
        if light_grads(lowered).next().is_some() {
            // The screen derivatives of the varyings light() samples at (M21 21.85).
            out.push_str("static GdVarying gd_light_dx;\nstatic GdVarying gd_light_dy;\n\n");
        }
    }
    state_init((&vertex_fields, &fragment_fields), kind, world, &mut out);
    out.push_str(&lowered.vertex.as_ref().map_or_else(
        || {
            "void gd_vertex<D : IShaderData>(ShaderCx<D> gd_cx, MaterialParams gd_p, inout GdVertex gd_v, inout GdVarying gd_vy)\n{\n}\n\n".to_owned()
        },
        |(t, _)| t.clone(),
    ));
    if let Some((t, _)) = &lowered.fragment {
        out.push_str(t);
    }
    if let Some((t, _)) = &lowered.light {
        // `light()`'s outputs (M21 21.16), zero at each light.
        out.push_str(
            "struct GdLight\n{\n    float3 DIFFUSE_LIGHT;\n    float3 SPECULAR_LIGHT;\n    float ALPHA;\n};\n\n",
        );
        out.push_str(t);
    }
    let texture = canvas_texture(kind, env);
    entries(
        shader,
        lowered,
        (drives, texture.as_deref()),
        world,
        &mut out,
    );
    Ok(out)
}

/// The fragment-state fields: those the code touches plus those the drives read.
fn fragment_fields(lowered: &Lowered, alpha: AlphaUse) -> BTreeSet<String> {
    let mut fields = BTreeSet::new();
    if vertex_writes(lowered, "NORMAL") {
        // vertex()'s NORMAL is fragment()'s (M21 21.66).
        fields.insert("NORMAL".to_owned());
    }
    let Some((_, used)) = &lowered.fragment else {
        return fields;
    };
    fields.extend(used.fragment.iter().cloned());
    if used.written.contains("NORMAL_MAP") {
        fields.insert("NORMAL_MAP_DEPTH".into());
    }
    if alpha != AlphaUse::Opaque {
        fields.extend(["ALBEDO".into(), "ALPHA".into()]);
    }
    fields
}

/// The vertex-state fields: those either stage touches plus `VERTEX` for the offset.
fn vertex_fields(lowered: &Lowered, drives: &[(String, String)]) -> BTreeSet<String> {
    let mut fields = BTreeSet::new();
    for (_, used) in lowered.vertex.iter().chain(lowered.fragment.iter()) {
        fields.extend(used.vertex.iter().cloned());
    }
    if drives.iter().any(|(d, _)| d == WORLD_POSITION_OFFSET) {
        fields.insert("VERTEX".into());
    }
    fields
}

/// The helpers the code calls, the state initializers' and the drives'.
fn helpers(
    used: &Used,
    (vertex, fragment): (&BTreeSet<String>, &BTreeSet<String>),
    kind: ShaderKind,
    world: bool,
    out: &mut String,
) {
    let mut names: BTreeSet<&'static str> = used.helpers.clone();
    if kind.surface() && fragment.contains("NORMAL") {
        names.extend(["gd_frame_normal", "gd_tangent"]);
    }
    // A written depth's offset and a clip-space position's place (M21 21.71).
    if kind.surface() && fragment.contains("DEPTH") {
        names.extend(["gd_fragcoord", "gd_depth_offset"]);
    }
    if vertex.contains("POSITION") {
        names.extend(["gd_projection", "gd_inv_projection", "gd_clip_world"]);
    }
    for f in vertex {
        names.extend(functions::helpers_of(builtins::vertex_init(f, world)));
    }
    for f in fragment {
        names.extend(functions::helpers_of(builtins::fragment_init(
            kind.stage(),
            f,
        )));
    }
    for name in names {
        if let Some(src) = functions::helper_source(name) {
            out.push_str(src);
        }
    }
    if fragment.contains("NORMAL_MAP") {
        out.push_str(
            "// NORMAL_MAP as a tangent-space normal: z rebuilt from xy, blended from the \
             surface's by NORMAL_MAP_DEPTH.\n\
             float3 gd_normal_map(float3 m, float depth) { float2 xy = m.xy * 2.0 - 1.0; float3 n = float3(xy, sqrt(max(0.0, 1.0 - dot(xy, xy)))); return normalize(lerp(float3(0.0, 0.0, 1.0), n, depth)); }\n",
        );
    }
    out.push('\n');
}

/// The reader of array uniform `name`: element `i` (element 0 out of range).
fn array_text(name: &str, params: &Params, out: &mut String) {
    let Some(info) = params.uniforms.get(name) else {
        return;
    };
    let UniformKind::Value {
        params: elements,
        read,
        ..
    } = &info.kind
    else {
        return;
    };
    let ty = info.ty.element();
    let _ = writeln!(
        out,
        "{} {}(MaterialParams gd_p, int i)\n{{\n    switch (i)\n    {{",
        ty.slang(),
        array_reader(name)
    );
    for (k, columns) in elements.iter().enumerate() {
        let one = Params {
            uniforms: BTreeMap::from([(
                name.to_owned(),
                super::params::UniformInfo {
                    kind: UniformKind::Value {
                        params: vec![columns.clone()],
                        read: read.clone(),
                        count: None,
                    },
                    ty: ty.clone(),
                    ..info.clone()
                },
            )]),
            header: BTreeMap::new(),
        };
        let env = Env {
            params: one,
            ..Env::default()
        };
        let mut l = Lower::new(&env, Stage::Function, Ty::Void);
        let value = l
            .expr(&crate::shader::ast::Expr {
                kind: crate::shader::ast::ExprKind::Ident(name.to_owned()),
                at: Default::default(),
            })
            .map(|c| c.text)
            .unwrap_or_else(|_| ty.zero());
        let _ = writeln!(out, "    case {k}: return {value};");
    }
    let _ = writeln!(out, "    default: return {};\n    }}\n}}\n", ty.zero());
}

/// `GdVarying`, `GdVertex` and `GdFragment`.
fn state_structs(
    env: &Env,
    kind: ShaderKind,
    vertex: &BTreeSet<String>,
    fragment: &BTreeSet<String>,
    out: &mut String,
) {
    out.push_str("struct GdVarying\n{\n    float gd_unused;\n");
    for (slang, ty) in env.varyings.values() {
        let _ = writeln!(out, "    {} {slang}{};", ty.slang(), ty.array_suffix());
    }
    out.push_str("};\n\nstruct GdVertex\n{\n    float gd_unused;\n");
    for f in vertex {
        let ty = builtins::lookup(Stage::Vertex, f).map_or(Ty::vec(4), |b| b.ty());
        let _ = writeln!(out, "    {} {f};", ty.slang());
    }
    out.push_str("};\n\nstruct GdFragment\n{\n    bool discarded;\n");
    for f in fragment {
        let ty = builtins::lookup(kind.stage(), f).map_or(Ty::FLOAT, |b| b.ty());
        let _ = writeln!(out, "    {} {f};", ty.slang());
    }
    out.push_str("};\n\n");
}

/// `gd_vertex_in` and `gd_fragment_in`: the state before `vertex()` and `fragment()` run.
fn state_init(
    (vertex, fragment): (&BTreeSet<String>, &BTreeSet<String>),
    kind: ShaderKind,
    world: bool,
    out: &mut String,
) {
    out.push_str(
        "GdVertex gd_vertex_in<D : IShaderData>(ShaderCx<D> gd_cx)\n{\n    GdVertex gd_v = {};\n",
    );
    for f in vertex {
        let _ = writeln!(out, "    gd_v.{f} = {};", builtins::vertex_init(f, world));
    }
    out.push_str("    return gd_v;\n}\n\n");
    out.push_str(
        "GdFragment gd_fragment_in<D : IShaderData>(ShaderCx<D> gd_cx)\n{\n    GdFragment gd_f = {};\n    gd_f.discarded = false;\n",
    );
    for f in fragment {
        let _ = writeln!(
            out,
            "    gd_f.{f} = {};",
            builtins::fragment_init(kind.stage(), f)
        );
    }
    out.push_str("    return gd_f;\n}\n\n");
}

/// `material_pixel` and `material_vertex`.
fn entries(
    shader: &Shader,
    lowered: &Lowered,
    (drives, texture): (&[(String, String)], Option<&str>),
    world: bool,
    out: &mut String,
) {
    let pixel: Vec<_> = drives
        .iter()
        .filter(|(d, _)| d != WORLD_POSITION_OFFSET && !is_light(d))
        .collect();
    if !pixel.is_empty() {
        out.push_str(&format!(
            "{}\n{{\n",
            concordia_material_graph::slang::PIXEL_SIGNATURE
        ));
        out.push_str("    GdVertex gd_v = gd_vertex_in(cx);\n    GdVarying gd_vy = {};\n");
        if pixel_needs_vertex(shader, lowered) {
            out.push_str("    gd_vertex(cx, p, gd_v, gd_vy);\n");
        }
        out.push_str("    GdFragment gd_f = gd_fragment_in(cx);\n");
        if vertex_writes(lowered, "NORMAL") {
            // vertex()'s NORMAL, as fragment() sees it: in view space (M21 21.66).
            let world = match world {
                true => "gd_v.NORMAL",
                false => "mul(gd_v.NORMAL, cx.i.model_normal)",
            };
            let _ = writeln!(
                out,
                "    gd_f.NORMAL = normalize(mul(float4({world}, 0.0), cx.i.view_matrix).xyz);"
            );
        }
        if let Some(param) = texture
            && lowered
                .fragment
                .as_ref()
                .is_some_and(|(_, u)| u.fragment.contains("COLOR"))
        {
            // Godot's COLOR on entry: the vertex colour times the item's texture (M21 21.59).
            let _ = writeln!(out, "    gd_f.COLOR *= cx.d.sample(p.{param}, cx.i.uv0);");
        }
        if lowered.fragment.is_some() {
            out.push_str("    gd_fragment(cx, p, gd_v, gd_vy, gd_f);\n");
        }
        if lowered.light.is_some() {
            out.push_str("    gd_light_vy = gd_vy;\n");
            for f in light_grads(lowered) {
                let _ = writeln!(
                    out,
                    "    gd_light_dx.{f} = ddx(gd_vy.{f});\n    gd_light_dy.{f} = ddy(gd_vy.{f});"
                );
            }
        }
        for (target, value) in pixel {
            let _ = writeln!(
                out,
                "    o.{} = {value};",
                concordia_material_graph::slang::drive_field(target)
            );
        }
        out.push_str("}\n\n");
    }
    let light: Vec<_> = drives.iter().filter(|(d, _)| is_light(d)).collect();
    if !light.is_empty() {
        let pass = lowered.all.helpers.contains(LIGHT_PASS);
        let (on, off) = match pass {
            true => (
                format!("    {LIGHT_PASS} = true;\n"),
                format!("    {LIGHT_PASS} = false;\n"),
            ),
            false => (String::new(), String::new()),
        };
        let _ = write!(
            out,
            "{}\n{{\n    GdLight gd_l = {{}};\n{on}    gd_light(cx, p, li, gd_light_vy, gd_l);\n{off}",
            concordia_material_graph::slang::LIGHT_SIGNATURE
        );
        for (target, value) in light {
            let _ = writeln!(
                out,
                "    o.{} = {value};",
                concordia_material_graph::slang::drive_field(target)
            );
        }
        out.push_str("}\n\n");
    }
    if drives.iter().any(|(d, _)| d == WORLD_POSITION_OFFSET) {
        // A model-space change is turned and scaled into the world by the node's transform; a
        // replaced model-view matrix places the vertex in view space, brought back to the world
        // (M21 21.52: Unreal's camera-facing World Position Offset).
        let offset = if vertex_writes(lowered, "POSITION") {
            // A clip-space position, back in the world (M21 21.71).
            "gd_clip_world(cx.i, gd_v.POSITION) - cx.i.world"
        } else if world {
            "gd_v.VERTEX - cx.i.world"
        } else if billboard(lowered, world) {
            "mul(mul(float4(gd_v.VERTEX, 1.0), gd_v.MODELVIEW_MATRIX), cx.i.inv_view_matrix).xyz \
             - cx.i.world"
        } else {
            "mul(float4(gd_v.VERTEX - cx.i.object, 0.0), cx.i.model).xyz"
        };
        let _ = writeln!(
            out,
            "{}\n{{\n    GdVertex gd_v = gd_vertex_in(cx);\n    GdVarying gd_vy = {{}};\n    gd_vertex(cx, p, gd_v, gd_vy);\n    return {offset};\n}}",
            concordia_material_graph::slang::VERTEX_SIGNATURE
        );
    }
}

/// The texture parameter a canvas item's `TEXTURE` became (M21 21.59), if it reads one.
fn canvas_texture(kind: ShaderKind, env: &Env) -> Option<String> {
    if kind != ShaderKind::CanvasItem {
        return None;
    }
    match &env.params.uniforms.get(crate::shader::CANVAS_TEXTURE)?.kind {
        UniformKind::Texture {
            param,
            layout: None,
            ..
        } => Some(param.clone()),
        _ => None,
    }
}

/// The varyings `light()` samples textures at, whose derivatives the pixel entry leaves.
fn light_grads(lowered: &Lowered) -> impl Iterator<Item = &String> {
    lowered.light.iter().flat_map(|(_, u)| &u.light_grads)
}

/// Whether the pixel stage must run `vertex()`: it writes varyings or vertex state the fragment
/// reads.
fn pixel_needs_vertex(shader: &Shader, lowered: &Lowered) -> bool {
    let Some((_, v)) = &lowered.vertex else {
        return false;
    };
    if v.written.contains("NORMAL") || (lowered.light.is_some() && !shader.varyings.is_empty()) {
        return true;
    }
    let Some((_, f)) = &lowered.fragment else {
        return false;
    };
    !shader.varyings.is_empty() || v.written.iter().any(|w| f.vertex.contains(w))
}
