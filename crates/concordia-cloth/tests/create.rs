//! `cloth.create`, `cloth.inspect` and `cloth.set_map` through the Engine API (M8 8.7b): the
//! garment in `.garment.ron` is the source of truth; its simulation mesh and embedding are
//! derived data in the DDC.

mod common;

use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_app::Project;
use concordia_assets::{AssetDb, AssetRef, shapes};
use concordia_cloth::{Garment, Map};
use concordia_core::id::SessionId;
use serde_json::{Value, json};

const ACTOR: &str = "agent:tech-artist";
const GARMENT: &str = "garments/cape.garment.ron";
const CAPE: &str = "asset:0193a1c2-7e40-7000-8000-0000000000c1#mesh/cape";
const CUBE: &str = "asset:0193a1c2-7e40-7000-8000-0000000000c2#mesh/cube";

struct Rig {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Rig {
    /// A project with `[assets]` and `[cloth]`, a skinned cape and an unskinned cube mesh.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), "[assets]\n\n[cloth]\n").unwrap();
        let project = Project::load(dir.path()).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = project.modules().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let db = engine.state_mut::<AssetDb>().unwrap();
        let cape: AssetRef = CAPE.parse().unwrap();
        db.insert_derived_mesh(cape, common::cape(16)).unwrap();
        let cube: AssetRef = CUBE.parse().unwrap();
        db.insert_derived_mesh(cube, shapes::cube([1.0; 3]))
            .unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            dir,
            engine,
            session,
        };
        rig.ok(
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test", "actor": ACTOR}),
        );
        rig
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn create(&mut self) -> Value {
        self.ok(
            "cloth.create",
            json!({"mesh": CAPE, "path": GARMENT, "triangles": 64, "actor": ACTOR}),
        )
    }

    fn garment(&self) -> Garment {
        let text = std::fs::read_to_string(self.dir.path().join(GARMENT)).unwrap();
        concordia_scene::read_document(&text).unwrap()
    }
}

#[test]
fn create_writes_a_canonical_garment_and_caches_its_simulation_mesh() {
    let mut rig = Rig::new();
    let out = rig.create();
    assert_eq!(out["path"], GARMENT);
    let vertices = out["vertices"].as_u64().unwrap();
    assert!(vertices > 3, "{out}");
    let garment = rig.garment();
    assert_eq!(garment.source, CAPE);
    assert_eq!(garment.simulation.triangles, 64);
    assert_eq!(
        garment.maps.max_distance,
        Map::Uniform(0.0),
        "skinned until painted"
    );
    garment.validate(vertices as usize).unwrap();
    let text = std::fs::read_to_string(rig.dir.path().join(GARMENT)).unwrap();
    assert_eq!(
        concordia_scene::write_document(&garment).unwrap(),
        text,
        "canonical"
    );
    let inspect = rig.ok("cloth.inspect", json!({"path": GARMENT}));
    assert_eq!(inspect["cached"], true);
    assert_eq!(inspect["cache_key"], out["cache_key"]);
    assert_eq!(inspect["vertices"], out["vertices"]);
    assert_eq!(
        inspect["anchors"], vertices,
        "every vertex is an anchor at max distance 0"
    );
    assert_eq!(inspect["tethers"], 0);
}

#[test]
fn the_simulation_mesh_rebuilds_when_the_cache_is_gone() {
    let mut rig = Rig::new();
    let out = rig.create();
    std::fs::remove_dir_all(rig.dir.path().join(".concordia/ddc")).unwrap();
    let rebuilt = rig.ok("cloth.inspect", json!({"path": GARMENT}));
    assert_eq!(rebuilt["cached"], false);
    assert_eq!(rebuilt["cache_key"], out["cache_key"]);
    assert_eq!(rebuilt["vertices"], out["vertices"], "the same mesh");
    let again = rig.ok("cloth.inspect", json!({"path": GARMENT}));
    assert_eq!(again["cached"], true);
}

#[test]
fn set_map_checks_the_simulation_mesh_and_is_one_undoable_edit() {
    let mut rig = Rig::new();
    let out = rig.create();
    let vertices = out["vertices"].as_u64().unwrap() as usize;
    // Free everything but the first vertex: one anchor, the rest tethered to it.
    let mut free = vec![0.2f32; vertices];
    free[0] = 0.0;
    rig.ok(
        "cloth.set_map",
        json!({"path": GARMENT, "map": "max_distance", "value": {"PerVertex": free}, "actor": ACTOR}),
    );
    assert_eq!(rig.garment().maps.max_distance, Map::PerVertex(free));
    let inspect = rig.ok("cloth.inspect", json!({"path": GARMENT}));
    assert_eq!(
        (inspect["anchors"].as_u64(), inspect["tethers"].as_u64()),
        (Some(1), Some(vertices as u64 - 1))
    );
    assert_eq!(
        inspect["cache_key"], out["cache_key"],
        "maps don't change the derived mesh"
    );
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(
        rig.garment().maps.max_distance,
        Map::Uniform(0.0),
        "undo restores it"
    );
    // A map of the wrong length, or an unknown map, is refused and changes nothing.
    let short = json!({"path": GARMENT, "map": "max_distance", "value": {"PerVertex": [0.1, 0.2]}, "actor": ACTOR});
    let err = rig.call("cloth.set_map", short).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
    assert!(err.message.contains("max_distance"), "{}", err.message);
    let unknown =
        json!({"path": GARMENT, "map": "bounce", "value": {"Uniform": 1.0}, "actor": ACTOR});
    assert!(rig.call("cloth.set_map", unknown).is_err());
    assert_eq!(rig.garment().maps.max_distance, Map::Uniform(0.0));
}

#[test]
fn bad_requests_are_errors_naming_the_field() {
    let mut rig = Rig::new();
    let at = |rig: &mut Rig, params: Value| {
        let err = rig.call("cloth.create", params).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
        err.data.pointer.clone()
    };
    let unskinned = json!({"mesh": CUBE, "path": GARMENT, "actor": ACTOR});
    assert_eq!(at(&mut rig, unskinned).as_deref(), Some("/mesh"));
    let wrong_ext = json!({"mesh": CAPE, "path": "garments/cape.ron", "actor": ACTOR});
    assert_eq!(at(&mut rig, wrong_ext).as_deref(), Some("/path"));
    let no_triangles = json!({"mesh": CAPE, "path": GARMENT, "triangles": 0, "actor": ACTOR});
    assert_eq!(at(&mut rig, no_triangles).as_deref(), Some("/triangles"));
    assert!(!rig.dir.path().join(GARMENT).exists(), "nothing written");
}
