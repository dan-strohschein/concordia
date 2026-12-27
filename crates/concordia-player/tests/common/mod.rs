//! Fixtures shared by the player's tests: Lamplight, a scratch folder and the shader compiler.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_shaders::ShaderCompiler;

/// Lamplight in `dir/game`, with its rules and fog modules built in.
pub fn lamplight(dir: &Path) -> PathBuf {
    let root = dir.join("game");
    concordia_tests::copy_example("m2-lamplight", &root).unwrap();
    std::fs::create_dir_all(root.join("build")).unwrap();
    let rules =
        concordia_tests::wasm_fixture_path("lamplight_rules").unwrap_or_else(|e| panic!("{e}"));
    std::fs::copy(rules, root.join("build/lamplight_rules.wasm")).unwrap();
    let fog =
        concordia_tests::native_fixture_path("lamplight_fog").unwrap_or_else(|e| panic!("{e}"));
    let file = format!("build/lamplight_fog.{}", std::env::consts::DLL_EXTENSION);
    std::fs::copy(fog, root.join(file)).unwrap();
    root
}

/// A scratch folder on disk (not `/tmp`, which is RAM).
pub fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// The tests' shared, cached `slangc`.
pub fn compiler() -> Arc<dyn ShaderCompiler> {
    Arc::new(concordia_testkit::shaders::shader_compiler())
}
