//! M12's gate (`tests/gates/m12_*.rs`): the example's scenes and characters, and an engine on a
//! copy of `examples/m12-rig` with the project's own rig unit (the crane's coupling) registered,
//! as `concordia_app::Project::with_rig_units` registers it.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_anim::{Pose, Skeleton, load_skeleton};
use concordia_api::{ApiError, Engine, EngineConfig};
use concordia_assets::{AssetDb, AssetKind, AssetRef, ClipData};
use concordia_core::id::SessionId;
use concordia_rig::engine::BoundRig;
use concordia_rig::unit::UnitRegistry;
use concordia_testkit::golden::RgbaImage;
use serde_json::{Value, json};

use crate::{rig_content, rig_fixtures};

/// Who the gate acts as.
pub const ACTOR: &str = "tool:m12-gate";

/// One gate scene: its file stem, the character in it, the character's bones, how many skinned
/// entities it holds, the character's skin and the rig on it.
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
    /// The character's skin, as its committed sidecar names it.
    pub skin: &'static str,
    /// The rig on its characters (project-relative).
    pub rig: &'static str,
}

impl GateScene {
    /// The project-relative scene path.
    pub fn path(&self) -> String {
        format!("scenes/{}.scene.ron", self.file)
    }
}

/// The mannequin's skin.
pub const MANNEQUIN_SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";

/// The five gate scenes.
pub const SCENES: [GateScene; 5] = [
    GateScene {
        file: "mannequin",
        character: "mannequin",
        bones: 22,
        skinned: 1,
        skin: MANNEQUIN_SKIN,
        rig: rig_content::RIGS[0],
    },
    GateScene {
        file: "strider",
        character: "strider",
        bones: 13,
        skinned: 1,
        skin: "asset:01a238a6-4bd0-7681-a3cf-f66d8d0f1805#skin/0",
        rig: rig_content::RIGS[1],
    },
    GateScene {
        file: "reed",
        character: "reed",
        bones: 12,
        skinned: 1,
        skin: "asset:01a238a6-4bd7-73e1-9172-94f000c44f66#skin/0",
        rig: rig_content::RIGS[2],
    },
    GateScene {
        file: "crane",
        character: "crane",
        bones: 5,
        skinned: 1,
        skin: "asset:01a238a6-4bde-70e0-a84c-f7f8d43492dc#skin/0",
        rig: rig_content::RIGS[3],
    },
    GateScene {
        file: "crowd",
        character: "mannequin",
        bones: 22,
        skinned: 1000,
        skin: MANNEQUIN_SKIN,
        rig: rig_content::RIGS[4],
    },
];

/// The gate scene `file`.
pub fn scene(file: &str) -> GateScene {
    *SCENES
        .iter()
        .find(|s| s.file == file)
        .unwrap_or_else(|| panic!("no gate scene {file}"))
}

/// A fresh copy of `examples/m12-rig` (no engine state).
pub fn project_copy() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary folder");
    crate::copy_project(&rig_fixtures::project(), dir.path()).expect("the example copies");
    dir
}

/// The project at `root` with the gate's custom unit on `[rig]`.
pub fn project(root: &Path) -> concordia_app::Project {
    concordia_app::Project::load(root)
        .expect("the example's manifest")
        .with_rig_units(rig_content::units())
}

/// An engine on a project folder, with one session as [`ACTOR`].
pub struct RigGate {
    engine: Engine,
    session: SessionId,
    root: std::path::PathBuf,
    /// The copy the engine works in, removed after it (fields drop in order).
    dir: Option<tempfile::TempDir>,
}

impl RigGate {
    /// An engine on a fresh copy of the example, on the default thread count.
    pub fn open() -> Self {
        let dir = project_copy();
        let mut gate = Self::open_in(dir.path(), None);
        gate.dir = Some(dir);
        gate
    }

    /// An engine on the project at `root` (which outlives it) at `threads` (default if none).
    pub fn open_in(root: &Path, threads: Option<usize>) -> Self {
        let mut config: EngineConfig = project(root)
            .engine_config()
            .expect("the example's modules");
        config.deterministic_ids = Some(12);
        config.journal.sync = false;
        if let Some(n) = threads {
            config.threads = NonZeroUsize::new(n).expect("at least one thread");
        }
        let mut engine = Engine::new(config).expect("an engine");
        let session = engine.open_session();
        let mut gate = Self {
            engine,
            session,
            root: root.to_path_buf(),
            dir: None,
        };
        gate.ok(
            "session.open",
            json!({"client": "m12-gate", "actor": ACTOR}),
        );
        gate
    }

    /// The project's folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The engine.
    pub fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    /// Calls `method`, panicking with its error.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// Calls `method`.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    /// Opens `scene`, discarding the open one (play stopped first).
    pub fn scene(&mut self, scene: &GateScene) {
        let _ = self.call("sim.stop", json!({}));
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

    /// The id of the open scene's first skinned entity in `world`.
    pub fn character(&mut self, world: &str) -> Value {
        let rows = self.rows(world, &["Skinned"]);
        rows.first()
            .map(|r| r["id"].clone())
            .expect("a skinned entity")
    }

    /// Runs `ticks` more ticks; the play world's hash.
    pub fn step(&mut self, ticks: u32) -> String {
        self.ok("sim.step", json!({"ticks": ticks}))["world_hash"]
            .as_str()
            .expect("a world hash")
            .to_owned()
    }

    /// Bone `bone`'s world transform in `world`, from `anim.inspect`.
    pub fn bone_world(&mut self, entity: &Value, bone: &str) -> concordia_core::math::Vec3 {
        let report = self.ok("anim.inspect", json!({"entity": entity}));
        let found = report["bones"]
            .as_array()
            .and_then(|b| b.iter().find(|b| b["name"] == bone))
            .unwrap_or_else(|| panic!("no bone {bone} in {report}"));
        serde_json::from_value(found["world"]["translation"].clone()).expect("a translation")
    }

    /// The play world's capture through the scene camera (`width` × `height`).
    pub fn capture(&mut self, width: u32, height: u32) -> RgbaImage {
        use base64::Engine as _;
        let shot = self.ok(
            "capture.screenshot",
            json!({"width": width, "height": height, "world": "play", "ui": false}),
        );
        let png = base64::engine::general_purpose::STANDARD
            .decode(shot["image"]["data_base64"].as_str().expect("an image"))
            .expect("base64");
        RgbaImage::from_png(&png).expect("a PNG")
    }

    /// The asset database (imports as the engine does).
    pub fn assets(&mut self) -> &mut AssetDb {
        self.engine.state_mut::<AssetDb>().expect("[assets] is on")
    }

    /// Skeleton `skin` as the engine loads it.
    pub fn skeleton(&mut self, skin: &str) -> Skeleton {
        let skin: AssetRef = skin.parse().expect("a skin ref");
        let (registry, db) = self.engine.registry_and_state_mut::<AssetDb>();
        let db = db.expect("[assets] is on");
        load_skeleton(db, registry, &skin).unwrap_or_else(|e| panic!("{skin}: {e}"))
    }

    /// The skeleton clip `clip` (an `asset:` ref with its sub-asset).
    pub fn clip(&mut self, clip: &str) -> ClipData {
        let clip: AssetRef = clip.parse().expect("a clip ref");
        self.assets()
            .load(&clip, AssetKind::Clip)
            .unwrap_or_else(|e| panic!("{clip}: {e}"))
    }

    /// Rig file `path` as it now stands, bound to `skin` with the project's units.
    pub fn bound(&mut self, path: &str, skin: &str) -> BoundRig {
        let units = units();
        let text = std::fs::read_to_string(self.root.join(path)).expect("the rig file");
        let rig = concordia_rig::read_rig_with(&text, None, &units)
            .unwrap_or_else(|e| panic!("{path}: {e:?}"));
        let skeleton = Arc::new(self.skeleton(skin));
        BoundRig::compile(&rig, skeleton, &units).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

/// The project's units as a catalogue.
pub fn units() -> UnitRegistry {
    let mut registry = UnitRegistry::default();
    for unit in rig_content::units() {
        registry.register(unit).expect("a valid unit");
    }
    registry
}

/// Every bone of `pose` in the skeleton's component space: (position, rotation).
pub fn component_space(
    skeleton: &Skeleton,
    pose: &Pose,
) -> Vec<(concordia_core::math::Vec3, concordia_core::math::Quat)> {
    skeleton
        .model_space(pose)
        .expect("a pose of the skeleton")
        .iter()
        .map(|m| {
            let (_, rotation, position) = m.to_scale_rotation_translation();
            (position, rotation)
        })
        .collect()
}

/// Whether every number in `value` (a JSON tree) is finite (JSON has no NaN: a non-finite float
/// would serialize as `null`, so nulls where numbers belong fail too).
pub fn all_finite(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
        Value::Array(items) => items.iter().all(all_finite),
        Value::Object(map) => map.values().all(all_finite),
        _ => true,
    }
}
