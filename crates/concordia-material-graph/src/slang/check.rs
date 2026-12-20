//! Checking a Slang material's source before it compiles: its header against the material's
//! drive table, the functions its drives need, the vertex stage's rules (as 21.13 enforces for
//! graphs) and its imports. Every problem is located at a file, line and column.

use std::collections::{BTreeMap, BTreeSet};

use crate::stage::{Stage, pixel_only_code};

use super::emit::{LIGHT_FUNCTION, PIXEL_FUNCTION, VERTEX_FUNCTION, drive_field};
use super::source::{blank_comments, function, position, tokens};
use super::{ParamValue, SlangModule, SlangProblem};

/// The largest World Position Offset bound, in metres (as a material's).
const MAX_BOUND: f32 = 1000.0;
/// The largest reach per unit of mesh radius a header may declare (M21 21.84).
const MAX_PER_RADIUS: f32 = 100.0;

/// The one module a Slang material may import (generated code already does).
const ALLOWED_IMPORT: &str = "shader_lib";

impl SlangModule {
    /// Every problem in the module for a material whose drivable inputs are `targets`
    /// (`<node>.<field>` → width); empty when it may compile.
    pub fn check(&self, targets: &BTreeMap<String, u8>) -> Vec<SlangProblem> {
        let text = blank_comments(&self.code);
        let cx = Checker {
            module: self,
            text: &text,
        };
        let mut problems = Vec::new();
        cx.drives(targets, &mut problems);
        cx.parameters(&mut problems);
        cx.bound(&mut problems);
        cx.functions(&mut problems);
        cx.imports(&mut problems);
        problems
    }
}

struct Checker<'a> {
    module: &'a SlangModule,
    /// The code with comments blanked.
    text: &'a str,
}

impl Checker<'_> {
    /// A problem at byte `offset` of the code.
    fn at(&self, offset: usize, message: impl Into<String>) -> SlangProblem {
        let (line, col) = position(&self.module.code, offset);
        SlangProblem {
            file: self.module.file.clone(),
            line,
            col,
            message: message.into(),
        }
    }

    /// A problem at the header's mention of `name` (quoted), else at the file's start.
    fn at_name(&self, name: &str, message: impl Into<String>) -> SlangProblem {
        let offset = self.module.code.find(&format!("\"{name}\"")).unwrap_or(0);
        self.at(offset, message)
    }

    /// Declared drives exist in the drive table, once each, with field names Slang accepts.
    fn drives(&self, targets: &BTreeMap<String, u8>, problems: &mut Vec<SlangProblem>) {
        let mut seen = BTreeSet::new();
        for target in &self.module.header.drives {
            if !seen.insert(target) {
                problems.push(self.at_name(target, format!("`{target}` is declared twice")));
            } else if !targets.contains_key(target) {
                let known = targets.keys().cloned().collect::<Vec<_>>().join(", ");
                problems.push(self.at_name(
                    target,
                    format!("the material has no drivable input `{target}`; it has: {known}"),
                ));
            } else if !is_identifier(&drive_field(target)) {
                problems.push(self.at_name(
                    target,
                    format!(
                        "`{target}` can't be a Slang field (`{}`): name the material's node with \
                         letters, digits and '_' only",
                        drive_field(target)
                    ),
                ));
            }
        }
    }

    /// Parameters are Slang identifiers with finite defaults; only numbers have a range.
    fn parameters(&self, problems: &mut Vec<SlangProblem>) {
        for (name, p) in &self.module.header.parameters {
            let mut problem = |m: String| problems.push(self.at_name(name, m));
            if !is_identifier(name) {
                problem(format!("parameter `{name}` must be a Slang identifier"));
            }
            if !p.default.is_finite() {
                problem(format!("parameter `{name}`'s default must be finite"));
            }
            let ranged = p.min.is_some() || p.max.is_some();
            match (&p.default, p.min, p.max) {
                (ParamValue::Float(_), Some(lo), Some(hi)) if lo > hi => {
                    problem(format!("parameter `{name}`: min {lo} is above max {hi}"));
                }
                (ParamValue::Float(_), ..) => {}
                _ if ranged => problem(format!(
                    "parameter `{name}`: only a Float has a min and a max"
                )),
                _ => {}
            }
        }
    }

    /// The World Position Offset bound is in 0..=1000 m.
    fn bound(&self, problems: &mut Vec<SlangProblem>) {
        if let Some(b) = self.module.header.max_world_position_offset
            && !(0.0..=MAX_BOUND).contains(&b)
        {
            problems.push(self.at_name(
                "max_world_position_offset",
                format!("max_world_position_offset: {b} is outside 0..={MAX_BOUND}"),
            ));
        }
        let per = self.module.header.offset_scaling.per_radius;
        if !(0.0..=MAX_PER_RADIUS).contains(&per) {
            problems.push(self.at_name(
                "offset_scaling",
                format!("offset_scaling: per_radius {per} is outside 0..={MAX_PER_RADIUS}"),
            ));
        }
    }

    /// The pixel and vertex functions exist exactly when their drives are declared; the vertex
    /// function keeps to the vertex stage; every pixel drive is written.
    fn functions(&self, problems: &mut Vec<SlangProblem>) {
        let drives = &self.module.header.drives;
        let pixel = drives.iter().any(|d| Stage::of(d) == Stage::Pixel);
        let vertex = drives.iter().any(|d| Stage::of(d) == Stage::Vertex);
        let light = drives.iter().any(|d| Stage::of(d) == Stage::Light);
        self.function(PIXEL_FUNCTION, pixel, PIXEL_SIGNATURE, problems);
        if let Some(body) = self.function(LIGHT_FUNCTION, light, LIGHT_SIGNATURE, problems)
            && let Some((at, why)) = pixel_only_code(&self.text[body.clone()])
        {
            problems.push(self.at(
                body.start + at,
                format!("`{LIGHT_FUNCTION}` {why}; the light drives run per light, so it can't"),
            ));
        }
        if let Some(body) = self.function(VERTEX_FUNCTION, vertex, VERTEX_SIGNATURE, problems)
            && let Some((at, why)) = pixel_only_code(&self.text[body.clone()])
        {
            problems.push(self.at(
                body.start + at,
                format!(
                    "`{VERTEX_FUNCTION}` {why}; vertex.world_position_offset runs per vertex, so it \
                     can't"
                ),
            ));
        }
        for target in drives.iter().filter(|d| Stage::of(d) != Stage::Vertex) {
            let field = drive_field(target);
            if tokens(self.text, &field).next().is_none() {
                problems.push(self.at_name(
                    target,
                    format!("declares `{target}` but never writes `o.{field}`"),
                ));
            }
        }
    }

    /// Function `name`'s body when it is defined and `wanted`; a problem when one is missing or
    /// undeclared.
    fn function(
        &self,
        name: &str,
        wanted: bool,
        signature: &str,
        problems: &mut Vec<SlangProblem>,
    ) -> Option<std::ops::Range<usize>> {
        let found = function(self.text, name);
        match (found, wanted) {
            (Some((_, body)), true) => Some(body),
            (None, true) => {
                problems.push(self.at(
                    0,
                    format!("the source does not define `{signature}`, which its drives need"),
                ));
                None
            }
            (Some((at, _)), false) => {
                let needs = match name {
                    VERTEX_FUNCTION => "vertex.world_position_offset",
                    LIGHT_FUNCTION => "light.diffuse or light.specular",
                    _ => "a pixel drive",
                };
                problems.push(self.at(
                    at,
                    format!("`{name}` is defined but the header declares no {needs}"),
                ));
                None
            }
            (None, false) => None,
        }
    }

    /// Only `shader_lib` may be imported, and nothing included: a material is one file.
    fn imports(&self, problems: &mut Vec<SlangProblem>) {
        for at in tokens(self.text, "import") {
            let name = self.text[at + "import".len()..]
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            if name != ALLOWED_IMPORT {
                problems.push(self.at(
                    at,
                    format!(
                        "a Slang material may import only `{ALLOWED_IMPORT}`, not `{name}` (it \
                         is compiled as one file)"
                    ),
                ));
            }
        }
        for (at, _) in self.text.match_indices("#include") {
            problems.push(self.at(
                at,
                "a Slang material can't #include files (it is compiled as one file)",
            ));
        }
    }
}

/// The pixel function's signature.
pub const PIXEL_SIGNATURE: &str = "void material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)";

/// The vertex function's signature.
pub const VERTEX_SIGNATURE: &str =
    "float3 material_vertex<D : IShaderData>(ShaderCx<D> cx, MaterialParams p)";

/// The light function's signature (M21 21.16).
pub const LIGHT_SIGNATURE: &str = "void material_light<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, ShaderLight li, inout LightDrives o)";

/// Whether `name` is a Slang identifier.
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
