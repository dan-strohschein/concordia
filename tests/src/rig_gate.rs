//! M12's gate (`tests/gates/m12_*.rs`): the example's scenes and characters, an engine on a copy
//! of `examples/m12-rig`, and a check of what a gate item still lacks (methods, files), so each
//! item fails naming the missing piece until the step that builds it lands.

use std::path::{Path, PathBuf};

use concordia_api::{Engine, EngineConfig};
use concordia_core::id::SessionId;
use serde_json::{Value, json};

use crate::rig_fixtures;

/// Who the gate acts as.
pub const ACTOR: &str = "tool:m12-gate";

/// One gate scene: its file stem, the character in it, the character's bones and how many
/// skinned entities it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateScene {
    /// `scenes/<file>.scene.ron`.
    pub file: &'static str,
    /// The character (`assets/characters/<character>.glb`).
    pub character: &'static str,
    /// The character's bone count.
    pub bones: usize,
    /// Skinned entities in the scene.
    pub skinned: usize,
}

impl GateScene {
    /// The project-relative scene path.
    pub fn path(&self) -> String {
        format!("scenes/{}.scene.ron", self.file)
    }
}

/// The five gate scenes.
pub const SCENES: [GateScene; 5] = [
    GateScene {
        file: "mannequin",
        character: "mannequin",
        bones: 22,
        skinned: 1,
    },
    GateScene {
        file: "strider",
        character: "strider",
        bones: 13,
        skinned: 1,
    },
    GateScene {
        file: "reed",
        character: "reed",
        bones: 12,
        skinned: 1,
    },
    GateScene {
        file: "crane",
        character: "crane",
        bones: 5,
        skinned: 1,
    },
    GateScene {
        file: "crowd",
        character: "mannequin",
        bones: 22,
        skinned: 1000,
    },
];

/// An engine on a fresh copy of the example, with one session as [`ACTOR`].
pub struct RigGate {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl RigGate {
    /// Copies `examples/m12-rig` (no engine state) and opens it headless.
    pub fn open() -> Self {
        let dir = tempfile::tempdir().expect("a temporary folder");
        crate::copy_project(&rig_fixtures::project(), dir.path()).expect("the example copies");
        let project = concordia_app::Project::load(dir.path()).expect("the example's manifest");
        let mut config: EngineConfig = project.engine_config().expect("the example's modules");
        config.deterministic_ids = Some(12);
        let mut engine = Engine::new(config).expect("an engine");
        let session = engine.open_session();
        let mut gate = Self {
            dir,
            engine,
            session,
        };
        gate.ok(
            "session.open",
            json!({"client": "m12-gate", "actor": ACTOR}),
        );
        gate
    }

    /// The copy's folder.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// Calls `method`, panicking with its error.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// Opens `scene`, discarding the open one (play stopped first).
    pub fn scene(&mut self, scene: &GateScene) {
        let _ = self.engine.call(self.session, "sim.stop", json!({}));
        self.ok("scene.open", json!({"path": scene.path(), "discard": true}));
    }

    /// Rows of `query.run` in `world` with components `with`, every page.
    pub fn rows(&mut self, world: &str, with: &[&str]) -> Vec<Value> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({"with": with, "world": world, "limit": 1000});
            if let Some(c) = &cursor {
                params["cursor"] = json!(c);
            }
            let page = self.ok("query.run", params);
            rows.extend(page["rows"].as_array().cloned().unwrap_or_default());
            match page["next_cursor"].as_str() {
                Some(c) => cursor = Some(c.to_owned()),
                None => return rows,
            }
        }
    }

    /// The methods of `methods` this engine doesn't have.
    pub fn missing_methods<'a>(&self, methods: &[&'a str]) -> Vec<&'a str> {
        methods
            .iter()
            .copied()
            .filter(|m| self.engine.methods().get(m).is_none())
            .collect()
    }
}

/// The project-relative files of `files` that the example doesn't have.
pub fn missing_files<'a>(files: &[&'a str]) -> Vec<&'a str> {
    let root = rig_fixtures::project();
    files
        .iter()
        .copied()
        .filter(|f| !root.join(f).is_file())
        .collect()
}

/// The repository files of `files` (repo-relative) that don't exist.
pub fn missing_repo_files<'a>(files: &[&'a str]) -> Vec<&'a str> {
    let root: PathBuf = crate::repo_root();
    files
        .iter()
        .copied()
        .filter(|f| !root.join(f).is_file())
        .collect()
}

/// Asserts gate item `item` lacks none of `methods` and `files`, naming what it lacks.
pub fn require(item: &str, methods: &[&str], files: &[&str]) {
    assert!(
        methods.is_empty() && files.is_empty(),
        "M12 gate item {item} can't run yet: missing methods {methods:?}, missing files {files:?}"
    );
}
