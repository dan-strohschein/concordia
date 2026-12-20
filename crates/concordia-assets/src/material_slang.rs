//! Slang materials (M21 21.14a, ADR-0441): a material's `slang` field names a hand-written `.slang`
//! file whose code runs on the GPU in place of a generated graph. Its header block declares the
//! parameters (reflected into the material), the drives it writes, its per-frame use and its World
//! Position Offset bound; the material's `shader` graph is its CPU stand-in.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_material_graph::slang::{HEADER_END, HEADER_START, header_block};
use concordia_material_graph::{ParamValue, SlangHeader, SlangModule, SlangProblem, StandIn};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A material's Slang source: the file, the parameter values it overrides and its stand-in.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct SlangMaterial {
    /// The `.slang` file, relative to the material's folder.
    pub file: String,
    /// Values overriding the file's parameter defaults, by name (an instance's overrides).
    pub parameters: BTreeMap<String, ParamValue>,
    /// How the CPU stand-in (the material's `shader` graph) compares with the Slang.
    pub stand_in: StandIn,
    /// The file as read on import (or by `material.get`): its code and reflected header; left out
    /// of the text.
    pub module: Option<SlangModule>,
}

impl SlangMaterial {
    /// The effective parameter values: the module's defaults under the overrides (the overrides
    /// alone before the file is read).
    pub fn values(&self) -> BTreeMap<String, ParamValue> {
        match &self.module {
            Some(module) => module.values(&self.parameters),
            None => self.parameters.clone(),
        }
    }

    /// The bound the Slang declares for its World Position Offset, if read and declared.
    pub fn declared_bound(&self) -> Option<f32> {
        self.module
            .as_ref()
            .and_then(|m| m.header.max_world_position_offset)
    }

    /// How the Slang's World Position Offset bound follows each instance (M21 21.84; world units
    /// until read).
    pub fn offset_scaling(&self) -> concordia_material_graph::OffsetScaling {
        self.module
            .as_ref()
            .map(|m| m.header.offset_scaling)
            .unwrap_or_default()
    }
}

/// Reads a Slang material's source `code` (diagnostics name `file`): its header block, parsed.
/// Checking it against a material is [`SlangModule::check`].
pub fn read_slang_module(file: &Path, code: &str) -> Result<SlangModule, SlangProblem> {
    let file = file.display().to_string().replace('\\', "/");
    let problem = |line: u32, col: u32, message: String| SlangProblem {
        file: file.clone(),
        line,
        col,
        message,
    };
    let Some((text, first_line)) = header_block(code) else {
        return Err(problem(
            1,
            1,
            format!(
                "a Slang material starts with a header block: `{HEADER_START} ( drives: [...], \
                 parameters: {{...}} ) {HEADER_END}`"
            ),
        ));
    };
    let header = concordia_scene::read_document::<SlangHeader>(text).map_err(|e| {
        let (line, col) = scene_position(&e);
        problem(
            first_line + line.saturating_sub(1),
            col,
            format!("header: {e}"),
        )
    })?;
    Ok(SlangModule {
        file,
        code: code.to_owned(),
        header,
    })
}

/// The 1-based line and column a header parse error names (1, 1 when it names none).
fn scene_position(e: &concordia_scene::SceneError) -> (u32, u32) {
    let text = e.to_string();
    let numbers = |s: &str| -> Option<(u32, u32)> {
        let rest = s.strip_prefix("line ")?;
        let (line, rest) = rest.split_once(", col ")?;
        let col: String = rest.chars().take_while(char::is_ascii_digit).collect();
        Some((line.parse().ok()?, col.parse().ok()?))
    };
    numbers(&text).unwrap_or((1, 1))
}
