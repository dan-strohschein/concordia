//! Godot shaders to Slang materials (M21 21.14b, ADR-0441). Structured like
//! `concordia-translate`'s skeletons: a scaffold (stage, uniforms, render modes), a mechanical
//! lowering of every function, then a verify pass through the Slang material's own checks.
//! What doesn't map is substituted and noted (`NeedsAgent` with the step that will cover it), or,
//! when nothing sensible can stand in, the shader is left to its CPU stand-in with the reason.

mod builtins;
mod consts;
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

use concordia_material_graph::{ShaderGraph, SlangHeader, StandIn};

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
        Ok(()) => module::build(&shader, nearest, &mut notes)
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

/// The scaffold: the shader type decides whether it can be a surface material.
fn scaffold(shader: &Shader, notes: &mut Vec<Note>) -> Result<(), Unsupported> {
    let (kind, at) = shader
        .shader_type
        .clone()
        .unwrap_or_else(|| (String::new(), At::default()));
    let refuse = |why: &str| Unsupported::new(at, format!("shader_type {kind}"), why);
    match kind.as_str() {
        "spatial" => {
            if let Some(light) = shader.function("light") {
                notes.push(
                    Note::new(
                        light.at,
                        NoteKind::NeedsAgent,
                        "light",
                        "light(): custom lighting isn't translated; the surface is lit by the \
                         engine's standard lighting",
                    )
                    .planned(step::CUSTOM_LIGHTING),
                );
            }
            for (what, at) in &shader.other {
                notes.push(Note::new(
                    *at,
                    NoteKind::Dropped,
                    what.clone(),
                    format!("{what} isn't kept"),
                ));
            }
            Ok(())
        }
        "sky" | "fog" => {
            let mut note = Note::new(
                at,
                NoteKind::NeedsAgent,
                format!("shader_type {kind}"),
                format!("{kind} shaders need the {kind} material domain"),
            );
            note = note.planned(step::SKY_FOG);
            notes.push(note);
            Err(refuse("sky and fog shaders aren't surface materials yet"))
        }
        "canvas_item" => Err(refuse(
            "a 2D canvas shader: UI and 2D drawing don't take custom materials",
        )),
        "particles" => Err(refuse(
            "a particle process shader: rewrite it as a Sparx effect's modules",
        )),
        "" => Err(refuse("the shader has no shader_type")),
        _ => Err(refuse("an unknown shader type")),
    }
}
