//! Compile requests and compiled modules.

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_rhi::ShaderSource;
use serde::{Deserialize, Serialize};

use crate::reflect::ShaderReflection;

/// Pipeline stage of an entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Stage {
    /// Compute kernel.
    Compute,
    /// Vertex shader.
    Vertex,
    /// Fragment shader.
    Fragment,
    /// Mesh shader (`VK_EXT_mesh_shader`, Metal's object/mesh pipeline).
    Mesh,
    /// Amplification (task) shader, which launches mesh shader groups.
    Amplification,
}

impl Stage {
    pub(crate) fn slang(self) -> &'static str {
        match self {
            Self::Compute => "compute",
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
            Self::Mesh => "mesh",
            Self::Amplification => "amplification",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stage_has_its_own_slang_name() {
        let stages = [
            Stage::Compute,
            Stage::Vertex,
            Stage::Fragment,
            Stage::Mesh,
            Stage::Amplification,
        ];
        let names: std::collections::BTreeSet<&str> = stages.iter().map(|s| s.slang()).collect();
        assert_eq!(names.len(), stages.len(), "{names:?}");
        assert_eq!(Stage::Mesh.slang(), "mesh");
        assert_eq!(Stage::Amplification.slang(), "amplification");
    }
}

/// Defined (as 1) in every SPIR-V compile; `bindless.slang` switches its buffer table on it.
pub const SPIRV_DEFINE: &str = "CONCORDIA_SPIRV";

/// Output language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Target {
    /// Metal Shading Language (Metal backend).
    Msl,
    /// SPIR-V (Vulkan backend).
    SpirV,
}

impl From<concordia_rhi::Backend> for Target {
    /// The shader target a device's backend runs.
    fn from(backend: concordia_rhi::Backend) -> Self {
        match backend {
            concordia_rhi::Backend::Metal => Self::Msl,
            concordia_rhi::Backend::Vulkan => Self::SpirV,
        }
    }
}

impl Target {
    pub(crate) fn slang(self) -> &'static str {
        match self {
            Self::Msl => "metal",
            Self::SpirV => "spirv",
        }
    }
}

/// One entry point to compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileRequest {
    /// Root `.slang` file.
    pub path: PathBuf,
    /// Entry point name.
    pub entry: String,
    /// Its stage.
    pub stage: Stage,
    /// Output language.
    pub target: Target,
    /// Preprocessor defines.
    pub defines: BTreeMap<String, String>,
    /// Directories searched by `import` and `#include` (include [`crate::builtin_dir`]).
    pub include_dirs: Vec<PathBuf>,
}

/// Compiled code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShaderCode {
    /// MSL source.
    Msl(String),
    /// SPIR-V words.
    SpirV(Vec<u32>),
}

/// A compiled entry point and its reflection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderModule {
    /// Entry point name in the generated code.
    pub entry: String,
    /// The code.
    pub code: ShaderCode,
    /// Bindings, push constants, thread group size.
    pub reflection: ShaderReflection,
}

impl ShaderModule {
    /// The RHI shader source for pipeline creation.
    pub fn source(&self) -> ShaderSource {
        match &self.code {
            ShaderCode::Msl(source) => ShaderSource::Msl {
                source: source.clone(),
                entry: self.entry.clone(),
            },
            ShaderCode::SpirV(words) => ShaderSource::SpirV {
                words: words.clone(),
                entry: self.entry.clone(),
            },
        }
    }
}
