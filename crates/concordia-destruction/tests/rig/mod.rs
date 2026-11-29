//! The Engine API rig: a project with physics, assets, gen, fracture and destruction, and a
//! scene with ground and a fractured slab breakable 3 m up.
#![allow(dead_code)]

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use concordia_core::id::SessionId;
use serde_json::{Value, json};

pub const ACTOR: &str = "agent:tech-artist";
pub const RECIPE: &str = "breakables/slab.breakable.ron";

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub engine: Engine,
    pub session: SessionId,
}

impl Rig {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("concordia.toml"),
            "[physics]\n\n[assets]\n\n[gen]\n\n[fracture]\n\n[destruction]\n\n[replay]\n",
        )
        .unwrap();
        let project = Project::load(dir.path()).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = project.modules().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            dir,
            engine,
            session,
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// A scene with ground and a slab breakable 3 m up; returns the slab's id.
    pub fn scene(&mut self) -> Value {
        self.scene_with(2, json!([]))
    }

    /// [`Rig::scene`] with the slab cut into `slices`, and `edges` overriding bond strengths.
    pub fn scene_with(&mut self, slices: u32, edges: Value) -> Value {
        let out = self.ok(
            "gen.run",
            json!({"provider": "mesh", "request": {"Box": {"size": [2.0, 1.0, 1.0]}},
                   "path": "assets/models/slab.glb", "actor": ACTOR}),
        );
        let mesh = out["sub_assets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .find(|s| s.starts_with("mesh/"))
            .unwrap()
            .to_owned();
        let mesh = format!("asset:{}#{mesh}", out["id"].as_str().unwrap());
        self.ok(
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test", "actor": ACTOR}),
        );
        self.ok(
            "fracture.generate",
            json!({"mesh": mesh, "pattern": {"Slices": {"normal": [1.0, 0.0, 0.0], "count": slices}},
                   "path": RECIPE, "actor": ACTOR,
                   "structure": {"density": 1000.0, "strength": 0.001, "levels": [], "edges": edges}}),
        );
        let at = |y: f32| json!({"translation": [0.0, y, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
        self.ok(
            "entity.spawn",
            json!({"components": {
                "Transform": at(-0.5),
                "RigidBody": {"kind": "Static"},
                "Collider": {"shape": {"Box": {"half_extents": [30.0, 0.5, 30.0]}}}
            }, "actor": ACTOR}),
        );
        self.ok(
            "entity.spawn",
            json!({"components": {
                "Transform": at(3.0),
                "RigidBody": {"kind": "Dynamic"},
                "Breakable": {"recipe": RECIPE, "anchors": [], "impact_radius": 5.0}
            }, "actor": ACTOR}),
        )["id"]
            .clone()
    }

    pub fn component(&mut self, id: &Value, name: &str, world: &str) -> Option<Value> {
        self.call(
            "component.get",
            json!({"entity": id, "component": name, "world": world}),
        )
        .ok()
    }
}
