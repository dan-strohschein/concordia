//! Shared fixtures: the mini project and the Godot sample.
#![allow(dead_code)]

pub mod k2;

use std::path::{Path, PathBuf};

/// The mini project (`tests/fixtures/mini`).
pub fn mini() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini")
}

/// The MIT Godot sample (`examples/godot-sample`, M5 5.3).
pub fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/godot-sample")
}

/// A mini project file's text.
pub fn mini_file(rel: &str) -> String {
    std::fs::read_to_string(mini().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The structure of a mini project script, with the built-in maps.
pub fn structure_of(rel: &str) -> concordia_translate::gdscript::Structure {
    let maps = concordia_translate::maps::Maps::builtin().expect("built-in maps");
    concordia_translate::gdscript::structure(&mini_file(rel), &maps.api)
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// An engine with the translate module on a temporary project, and a session without a default
/// actor.
pub struct Rig {
    pub dir: tempfile::TempDir,
    pub engine: concordia_api::Engine,
    pub session: concordia_core::id::SessionId,
}

/// The actor the tests attribute changes to.
pub const ACTOR: &str = "agent:porter#1";

impl Rig {
    pub fn new() -> Self {
        Self::with(Vec::new())
    }

    /// A rig with extra modules (e.g. replay, for `translate.verify` over playtests).
    pub fn with(extra: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = concordia_api::EngineConfig::new(dir.path());
        let mut modules: Vec<std::sync::Arc<dyn concordia_api::EngineModule>> =
            vec![std::sync::Arc::new(
                concordia_translate::TranslateModule::new(),
            )];
        modules.extend(extra);
        config.modules = modules;
        let mut engine = concordia_api::Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            dir,
            engine,
            session,
        };
        rig.ok(
            "scene.new",
            serde_json::json!({"path": "scenes/main.scene.ron", "name": "Main", "actor": ACTOR}),
        );
        rig
    }

    pub fn call(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    pub fn ok(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// Writes a project file.
    pub fn write(&self, rel: &str, text: &str) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A project file's text.
    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }
}
