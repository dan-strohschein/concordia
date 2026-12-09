//! A copy of the M12 rig example (a mannequin model with imported clips, its rig, a control clip)
//! plus a two-frame bone clip, for the animation editor's tests (M20).

use std::path::Path;

use concordia_api::{ApiError, Engine, EngineConfig};
use concordia_app::Project;
use concordia_core::id::SessionId;
use serde_json::Value;

const MANIFEST: &str = "[assets]\n\n[anim]\n\n[rig]\n";
pub const FILES: [&str; 3] = [
    "assets/characters/mannequin.glb",
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/clips/wave.clip.ron",
];
pub const WAVE: &str = FILES[2];
pub const WAVE_ASSET: &str = "asset:01a238a6-4c21-7c42-9f1b-2e4d6a8c0f31#clip/wave";
pub const MODEL: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb";
pub const SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";
pub const WALK: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
/// A two-frame bone clip written by the tests.
pub const RAISE: &str = "assets/anim/clips/raise.clip.ron";
pub const RAISE_TEXT: &str = r#"Clip(
    version: 1,
    rate: 24,
    frames: 2,
    looping: false,
    bones: {
        "upper_arm_r": (
            rotation: [(0.0, 0.0, 0.0, 1.0), (0.0, 0.0, 0.38268343, 0.9238795), (0.0, 0.0, 0.70710677, 0.70710677)],
            translation: [(0.1, 0.0, 0.0), (0.2, 0.0, 0.0), (0.3, 0.0, 0.0)],
        ),
    },
    events: {"step": [1], "clap": [0, 2]},
)
"#;

/// The project, open on an empty scene.
pub struct Stage {
    pub engine: Engine,
    pub session: SessionId,
    _dir: tempfile::TempDir,
}

impl Stage {
    pub fn new() -> Self {
        Self::with_manifest(MANIFEST)
    }

    /// The project with the render module too (previews that draw).
    pub fn rendering() -> Self {
        Self::with_manifest(&format!("{MANIFEST}\n[render]\n"))
    }

    fn with_manifest(manifest: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig");
        for file in FILES {
            for name in [file.to_owned(), format!("{file}.import.ron")] {
                let to = dir.path().join(&name);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(from.join(&name), to).unwrap();
            }
        }
        std::fs::write(dir.path().join(RAISE), RAISE_TEXT).unwrap();
        let project = Project::load(dir.path()).unwrap();
        let config: EngineConfig = project.engine_config().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            engine,
            session,
            _dir: dir,
        };
        // Edits are journaled in the open scene's command log.
        stage.ok(
            "scene.new",
            serde_json::json!({"path": "scenes/anim.scene.ron", "name": "Anim", "actor": "agent:test"}),
        );
        stage
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    /// Project file `path` on disk.
    pub fn path(&self, path: &str) -> std::path::PathBuf {
        self._dir.path().join(path)
    }

    /// Project file `path`'s text, if it exists.
    pub fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self._dir.path().join(path)).ok()
    }

    /// The error `method` gives `params`.
    pub fn err(&mut self, method: &str, params: Value) -> ApiError {
        match self.call(method, params) {
            Ok(v) => panic!("{method} should fail, got {v}"),
            Err(e) => e,
        }
    }
}

/// An error's JSON Pointer.
pub fn pointer(e: &ApiError) -> String {
    e.data.pointer.clone().unwrap_or_default()
}
