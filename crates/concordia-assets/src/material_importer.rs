//! `.material.ron` → `Material`: layered materials as canonical text (ADR-0068), read and validated
//! by `read_material`; M1's flat text migrates to one slab. A Slang material's `.slang` file is a
//! companion (M21 21.14a): it is read, checked against the material and compiled (when a compiler
//! is given), and kept in the artifact.

use std::path::Path;
use std::sync::Arc;

use concordia_material_graph::{SlangCompile, SlangProblem, StandIn, emit_slang};

use crate::db::companion_path;
use crate::error::AssetError;
use crate::importer::{Artifact, AssetKind, ImportInput, ImportOutput, Importer, encode};
use crate::material::{Material, read_material};
use crate::material_slang::read_slang_module;

/// The material importer; with a [`SlangCompile`], Slang materials are compiled on import.
#[derive(Clone, Default)]
pub struct MaterialImporter {
    compile: Option<Arc<dyn SlangCompile>>,
}

impl std::fmt::Debug for MaterialImporter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MaterialImporter")
            .field("compiles_slang", &self.compile.is_some())
            .finish()
    }
}

impl MaterialImporter {
    /// An importer that checks Slang materials without compiling them.
    pub fn new() -> Self {
        Self::default()
    }

    /// An importer that also compiles Slang materials with `compile`.
    pub fn with_compile(compile: Arc<dyn SlangCompile>) -> Self {
        Self {
            compile: Some(compile),
        }
    }

    /// Reads, checks and (with a compiler) compiles `material`'s Slang file; the import's notes.
    fn read_slang(
        &self,
        input: &ImportInput<'_>,
        material: &mut Material,
    ) -> Result<Vec<String>, String> {
        let targets = material.shader_targets();
        let Some(slang) = material.slang.as_mut() else {
            return Ok(Vec::new());
        };
        let bytes = (input.read_relative)(&slang.file)
            .map_err(|e| format!("the Slang file `{}` can't be read: {e}", slang.file))?;
        let code = String::from_utf8(bytes)
            .map_err(|e| format!("the Slang file `{}` is not UTF-8: {e}", slang.file))?;
        let path = companion_path(input.path, &slang.file).map_err(|e| e.to_string())?;
        let module = read_slang_module(&path, &code).map_err(|p| p.to_string())?;
        let problems = module.check(&targets);
        if !problems.is_empty() {
            return Err(lines(&problems));
        }
        slang.module = Some(module);
        let mut notes = stand_in_note(&slang.stand_in, &slang.file);
        material.validate().map_err(|e| e.to_string())?;
        match &self.compile {
            Some(compile) => self.compiled(compile.as_ref(), material)?,
            None => notes
                .push("the Slang file was checked but not compiled (no Slang toolchain)".into()),
        }
        Ok(notes)
    }

    /// Compiles the material's generated module (the Slang under its parameters).
    fn compiled(&self, compile: &dyn SlangCompile, material: &Material) -> Result<(), String> {
        let Some(program) = material.shader_program().map_err(|e| e.to_string())? else {
            return Ok(());
        };
        compile
            .compile(&emit_slang(&program), program.vertex_drive().is_some())
            .map_err(|problems| lines(&problems))
    }
}

/// One problem per line.
fn lines(problems: &[SlangProblem]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The note saying a stand-in only approximates its Slang (none when it matches).
fn stand_in_note(stand_in: &StandIn, file: &str) -> Vec<String> {
    match stand_in {
        StandIn::Matches { .. } => Vec::new(),
        StandIn::Approximate { reason } => vec![format!(
            "the CPU stand-in of `{file}` is approximate (the path tracer and the oracle use it): \
             {reason}"
        )],
    }
}

impl Importer for MaterialImporter {
    fn name(&self) -> &'static str {
        "material"
    }

    fn version(&self) -> u32 {
        // 3 (M5 5.0): texture slots' UV settings and triplanar projection.
        // 4 (M18 18.27a): the shader graph.
        // 5 (M21 21.12): additive and premultiplied blending, cull and depth state.
        // 6 (M21 21.13 + 21.14a): the World Position Offset bound; the Slang material.
        // 7 (M21 21.18): the material domain (decals).
        // 8 (M21 21.48): fog and shadow receiving per material.
        // 9 (M21 21.100 + 21.103): the vertex-offset cull margin and the rim fields; cached
        // materials from 8 no longer decode.
        9
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<crate::Material as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["material.ron"]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(Default::default())
    }

    fn companions(&self, _path: &Path, bytes: &[u8]) -> Vec<String> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| read_material(text).ok())
            .and_then(|m| m.slang)
            .map(|s| vec![s.file])
            .unwrap_or_default()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let mut material = read_material(text).map_err(|e| fail(e.to_string()))?;
        let notes = self.read_slang(&input, &mut material).map_err(fail)?;
        let mut output = ImportOutput {
            notes,
            ..ImportOutput::default()
        };
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::Material,
                bytes: encode(&material)?,
            },
        );
        Ok(output)
    }
}
