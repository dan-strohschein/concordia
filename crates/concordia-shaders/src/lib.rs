//! Concordia shaders: Slang → MSL / SPIR-V through the pinned `slangc` (ADR-0045), reflection,
//! Rust/Slang layout checks, a content-addressed cache and a hot-reloading library.
//!
//! Shaders `import bindless;` (in [`builtin_dir`]) to reach the RHI's bindless tables.

mod cache;
#[cfg(feature = "conformance")]
pub mod conformance;
mod deps;
mod error;
mod key;
mod layout;
mod library;
mod mesh_size;
mod precompiled;
mod reflect;
mod request;
mod slangc;
mod spirv_caps;
mod stage_in;
mod toolchain;

use std::path::PathBuf;

pub use cache::{CachedCompiler, ShaderCache, cache_key};
pub use deps::dependencies;
pub use error::{Diagnostic, ShaderError};
pub use key::{RequestKey, ShaderRoots};
pub use layout::{Layout, ShaderStruct, check_layout};
pub use library::{ReloadOutcome, ShaderLibrary};
pub use mesh_size::{METAL_MAX_MESH_BYTES, metal_mesh_bytes};
pub use precompiled::{
    MemoryStore, PrecompiledCompiler, Recorded, RecordingCompiler, ShaderStore,
    UnavailableCompiler, dev_compiler, module_bytes,
};
pub use reflect::{Binding, FieldLayout, ShaderReflection, StructLayout};
pub use request::{CompileRequest, SPIRV_DEFINE, ShaderCode, ShaderModule, Stage, Target};
pub use slangc::SlangcCompiler;
pub use stage_in::check_metal_stage_in;
pub use toolchain::SlangToolchain;

/// Compiles shaders. `slangc` today; an in-process Slang binding could implement it later.
pub trait ShaderCompiler: Send + Sync {
    /// Compiles one entry point.
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError>;
    /// The compiler version (part of every cache key).
    fn version(&self) -> &str;
}

impl<T: ShaderCompiler + ?Sized> ShaderCompiler for std::sync::Arc<T> {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        (**self).compile(request)
    }

    fn version(&self) -> &str {
        (**self).version()
    }
}

impl<T: ShaderCompiler + ?Sized> ShaderCompiler for Box<T> {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        (**self).compile(request)
    }

    fn version(&self) -> &str {
        (**self).version()
    }
}

/// The engine's built-in Slang modules (`bindless.slang`, ...); add it to every request's include dirs.
pub fn builtin_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders"))
}
