//! Godot shaders to Slang materials (M21 21.14b, ADR-0441). Structured like
//! `concordia-translate`'s skeletons: a scaffold (stage, uniforms, render modes), a mechanical
//! lowering of every function, then a verify pass through the Slang material's own checks.
//! What doesn't map is substituted and noted (`NeedsAgent` with the step that will cover it), or,
//! when nothing sensible can stand in, the shader is left to its CPU stand-in with the reason.

mod bound;
mod builtins;
mod consts;
mod domains;
mod functions;
mod lower;
mod module;
mod names;
mod notes;
mod params;
mod stand_in;
mod stmt;
mod types;
mod verify;

use std::collections::{BTreeMap, BTreeSet};

use concordia_material_graph::{ShaderGraph, SlangHeader, StandIn};

pub use domains::ShaderKind;
pub use module::{BILLBOARD_PER_RADIUS, VERTEX_WPO_BOUND};
pub use notes::{Note, NoteKind, Unsupported, step};
pub use params::{
    InstanceParam, Params, SceneTex, TexUsage, UniformInfo, UniformKind, material_values,
};
pub use stand_in::Nearest;

use super::ast::Shader;
use super::error::At;
use super::read;

/// How the surface's alpha is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaUse {
    /// Not written: opaque.
    Opaque,
    /// `ALPHA` is written: blended.
    Blend,
    /// `discard` or `ALPHA_SCISSOR_THRESHOLD`: cut out at 0.5 (the Slang writes 0 or 1).
    Mask,
}

/// A shader translated to a Slang material.
#[derive(Debug, Clone, PartialEq)]
pub struct SlangShader {
    /// The `.slang` file's text.
    pub code: String,
    /// Its header (parameters, drives, per-frame).
    pub header: SlangHeader,
    /// The uniforms and their parameters (to read a material's values).
    pub params: Params,
    /// How alpha is used.
    pub alpha: AlphaUse,
    /// How the stand-in compares.
    pub stand_in: StandIn,
    /// The CPU stand-in graph (drives exactly the header's).
    pub graph: ShaderGraph,
    /// The per-instance parameters the code reads, by Godot name (M21 21.10).
    pub instance: Vec<(String, InstanceParam)>,
    /// Whether the code reads `INSTANCE_CUSTOM`.
    pub instance_custom: bool,
    /// The material domain it drives (M21 21.17: sky and fog shaders).
    pub domain: concordia_assets::MaterialDomain,
    /// How a material's values bound its moved vertices (M21 21.81), when `vertex()` moves them.
    pub moved: Option<module::MovedVertex>,
}

impl SlangShader {
    /// The one-slab material it becomes with its parameters' defaults (as an import checks it;
    /// M21 21.59: for drawing a translation directly, e.g. into a render target).
    pub fn material(&self) -> Result<concordia_assets::Material, String> {
        verify::material(self)
    }

    /// A material's own World Position Offset bound from its uniform values (by Godot name, as
    /// components; M21 21.81), when tighter than the header's (the ceiling).
    pub fn material_bound(&self, values: &BTreeMap<String, Vec<f64>>) -> Option<f32> {
        let ceiling = self.header.max_world_position_offset?;
        // A header bound of 0 is none (M21 21.100): any derived bound tightens it.
        let below = |b: &f32| ceiling == 0.0 || *b < ceiling;
        self.moved.as_ref()?.bound(values).filter(below)
    }
}

/// What became of a shader.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A Slang material.
    Slang(Box<SlangShader>),
    /// It drives nothing: a plain surface with its render modes.
    Plain,
    /// It can't be translated: the material keeps its stand-in.
    Untranslated(Unsupported),
}

/// A shader's translation, its notes and what the importer maps around it.
#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    /// The result.
    pub outcome: Outcome,
    /// Every construct approximated, dropped or left to an agent.
    pub notes: Vec<Note>,
    /// The files (the shader, then its includes), by `At::file`.
    pub files: Vec<String>,
    /// The `render_mode` names, in order (also when parsing failed, if found).
    pub render_modes: Vec<String>,
}

impl Translation {
    /// Whether it is a Slang material with nothing left to an agent.
    pub fn is_complete(&self) -> bool {
        !matches!(self.outcome, Outcome::Untranslated(_))
            && self.notes.iter().all(|n| n.kind != NoteKind::NeedsAgent)
    }
}

/// Translates the shader `code` read from `file` (`load` reads includes by `res://` path);
/// `nearest` gives the stand-in's constants where the code isn't followed.
pub fn translate(
    code: &str,
    file: &str,
    load: &dyn Fn(&str) -> Option<String>,
    nearest: &Nearest,
) -> Translation {
    translate_with(code, file, load, nearest, None)
}

/// [`translate`] knowing `set`, the uniform names a material, scene or script of the project
/// sets (M21 21.82): a uniform outside it keeps its default, so a branch it switches off moves
/// no vertex.
pub fn translate_with(
    code: &str,
    file: &str,
    load: &dyn Fn(&str) -> Option<String>,
    nearest: &Nearest,
    set: Option<&BTreeSet<String>>,
) -> Translation {
    let (source, shader) = match read(code, file, load) {
        Ok(read) => read,
        Err((source, problem)) => {
            let unsupported = Unsupported::new(problem.at, problem.construct, problem.message);
            return Translation {
                outcome: Outcome::Untranslated(unsupported),
                notes: Vec::new(),
                files: source.files,
                render_modes: super::render_modes(code),
            };
        }
    };
    let mut notes = Vec::new();
    let outcome = match scaffold(&shader, &mut notes) {
        Err(u) => Outcome::Untranslated(u),
        Ok(kind) => module::build(&shader, kind, nearest, set, &mut notes)
            .and_then(verify::verify)
            .unwrap_or_else(Outcome::Untranslated),
    };
    notes.sort();
    notes.dedup();
    Translation {
        outcome,
        notes,
        files: source.files,
        render_modes: shader.render_modes.iter().map(|(m, _)| m.clone()).collect(),
    }
}

/// The scaffold: the shader type decides the material it can be.
fn scaffold(shader: &Shader, notes: &mut Vec<Note>) -> Result<ShaderKind, Unsupported> {
    let (kind, at) = shader
        .shader_type
        .clone()
        .unwrap_or_else(|| (String::new(), At::default()));
    let refuse = |why: &str| Unsupported::new(at, format!("shader_type {kind}"), why);
    match kind.as_str() {
        "spatial" => {
            for (what, at) in &shader.other {
                notes.push(Note::new(
                    *at,
                    NoteKind::Dropped,
                    what.clone(),
                    format!("{what} isn't kept"),
                ));
            }
            Ok(ShaderKind::Spatial)
        }
        "sky" | "fog" | "canvas_item" => {
            domains::scaffold(shader, &kind, notes).map_err(|why| refuse(&why))
        }
        "particles" => Err(refuse(
            "a particle process shader: rewrite it as a Sparx effect's modules",
        )),
        "" => Err(refuse("the shader has no shader_type")),
        _ => Err(refuse("an unknown shader type")),
    }
}
