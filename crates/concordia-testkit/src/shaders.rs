//! The tests' Slang compiler: `CachedCompiler` over `slangc` with a DDC shared by every test
//! process (`target/test-shader-ddc`, or `CONCORDIA_TEST_SHADER_DDC`), so each entry point is
//! compiled once per change instead of once per test.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use concordia_core::ddc::Ddc;
use concordia_shaders::{CachedCompiler, ShaderCompiler, SlangToolchain, SlangcCompiler};

/// Overrides the directory of the tests' shader DDC.
pub const SHADER_DDC_ENV: &str = "CONCORDIA_TEST_SHADER_DDC";

/// The tests' compiler: `slangc` behind the shared DDC.
pub type TestShaderCompiler = CachedCompiler<SlangcCompiler, Ddc>;

/// The tests' shader DDC: `CONCORDIA_TEST_SHADER_DDC`, else `target/test-shader-ddc`.
pub fn shader_ddc_dir() -> PathBuf {
    shader_ddc_dir_from(std::env::var_os(SHADER_DDC_ENV).as_deref())
}

/// [`shader_ddc_dir`] for a given variable value; empty counts as unset.
pub fn shader_ddc_dir_from(value: Option<&OsStr>) -> PathBuf {
    match value.filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-shader-ddc"),
    }
}

/// The pinned `slangc` (fetched by `just slang-fetch`) behind the shared DDC. Panics without the
/// toolchain, as every test that compiles would.
pub fn shader_compiler() -> TestShaderCompiler {
    cached_compiler(SlangcCompiler::new(toolchain()), shader_ddc_dir())
}

/// `inner` behind the DDC at `dir`.
pub fn cached_compiler<C: ShaderCompiler>(inner: C, dir: PathBuf) -> CachedCompiler<C, Ddc> {
    CachedCompiler::new(inner, Ddc::new(dir))
}

/// The toolchain, located once per process (locating runs `slangc -v`).
fn toolchain() -> SlangToolchain {
    static TOOLCHAIN: OnceLock<SlangToolchain> = OnceLock::new();
    TOOLCHAIN
        .get_or_init(|| SlangToolchain::locate().expect("run `just slang-fetch`"))
        .clone()
}
