//! Compiling Slang materials on import (M21 21.14a): a material's generated module is compiled
//! with the engine's shader compiler through `shader_check.slang`, a fragment entry running
//! `shader_run` (and one running `shader_light`, M21 21.16) and a vertex entry running
//! `shader_wpo`, so its errors surface at import with the `.slang` file's lines instead of when a
//! pass first draws it.

use std::path::PathBuf;
use std::sync::Arc;

use concordia_material_graph::{SlangCompile, SlangProblem};
use concordia_shaders::{CompileRequest, ShaderCompiler, ShaderError, Stage, Target};

use crate::pipelines::{generated_module, include_dirs};

/// The harness compiled around a generated module.
const HARNESS: &str = "shader_check.slang";

/// How a generated module's light function starts (M21 21.16).
const LIGHT_FUNCTION: &str = "void shader_light<";

/// [`SlangCompile`] over a shader compiler, for one target.
pub struct SlangMaterialCompiler {
    compiler: Box<dyn ShaderCompiler>,
    target: Target,
    /// Where generated modules are written (by their code's hash).
    dir: PathBuf,
}

impl SlangMaterialCompiler {
    /// Compiles with `compiler` for `target`, writing generated modules under `dir`.
    pub fn new(compiler: Box<dyn ShaderCompiler>, target: Target, dir: PathBuf) -> Self {
        Self {
            compiler,
            target,
            dir,
        }
    }

    /// One entry of the harness, with `defines`.
    fn request(
        &self,
        module_dir: PathBuf,
        (entry, stage): (&str, Stage),
        defines: &[&str],
    ) -> CompileRequest {
        let mut include_dirs = include_dirs();
        include_dirs.push(module_dir);
        CompileRequest {
            path: concordia_material_graph::shader_dir().join(HARNESS),
            entry: entry.to_owned(),
            stage,
            target: self.target,
            defines: defines
                .iter()
                .map(|d| ((*d).to_owned(), "1".to_owned()))
                .collect(),
            include_dirs,
        }
    }
}

impl SlangCompile for SlangMaterialCompiler {
    fn compile(&self, code: &str, vertex: bool) -> Result<(), Vec<SlangProblem>> {
        let name = blake3::hash(code.as_bytes()).to_hex().to_string();
        let dir =
            generated_module(&self.dir, &name, code).map_err(|e| vec![unplaced(e.to_string())])?;
        // A light function (M21 21.16) is found in the generated code itself.
        let light = code.contains(LIGHT_FUNCTION);
        let mut entries = vec![("check_pixel", Stage::Fragment)];
        entries.extend(vertex.then_some(("check_vertex", Stage::Vertex)));
        entries.extend(light.then_some(("check_light", Stage::Fragment)));
        let defines: Vec<&str> = [(vertex, "SHAPE_WPO"), (light, "SHAPE_LIGHT_FN")]
            .into_iter()
            .filter_map(|(on, d)| on.then_some(d))
            .collect();
        for entry in entries {
            self.compiler
                .compile(&self.request(dir.clone(), entry, &defines))
                .map_err(problems)?;
        }
        Ok(())
    }
}

/// A shader error as located problems (one unplaced problem for toolchain and IO errors).
fn problems(error: ShaderError) -> Vec<SlangProblem> {
    match error {
        ShaderError::Compile { diagnostics, .. } => diagnostics
            .into_iter()
            .map(|d| SlangProblem {
                file: d.file.display().to_string().replace('\\', "/"),
                line: d.line,
                col: d.col,
                message: d.message,
            })
            .collect(),
        other => vec![unplaced(other.to_string())],
    }
}

fn unplaced(message: String) -> SlangProblem {
    SlangProblem {
        file: HARNESS.to_owned(),
        line: 0,
        col: 0,
        message,
    }
}

/// The Slang material compiler for the project at `project`: `slangc` behind the project's DDC,
/// for `backend`'s language. An error when the Slang toolchain isn't found.
pub fn slang_material_compiler(
    project: &std::path::Path,
    backend: concordia_rhi::Backend,
) -> Result<Arc<dyn SlangCompile>, ShaderError> {
    let toolchain = concordia_shaders::SlangToolchain::locate()?;
    let ddc = concordia_core::ddc::Ddc::new(project.join(".concordia/ddc"));
    let dir = ddc.root().join("material-shaders");
    let compiler = concordia_shaders::CachedCompiler::new(
        concordia_shaders::SlangcCompiler::new(toolchain),
        ddc,
    );
    Ok(Arc::new(SlangMaterialCompiler::new(
        Box::new(compiler),
        Target::from(backend),
        dir,
    )))
}
