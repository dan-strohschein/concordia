//! `asset.unwrap` through the Engine API (M15 15.4c): a sidecar edit with the caller's actor, so
//! the re-import follows the edit, its undo and its redo. A scripted importer reads the UV keys
//! (the real unwrap at import is tested in `concordia-import-model` and `concordia-import-gltf`).

mod common;

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{ApiError, Engine, EngineConfig, MethodInfo};
use concordia_assets::{
    Artifact, AssetDb, AssetError, AssetKind, AssetRef, AssetUnwrap, AssetsModule, ImportInput,
    ImportOutput, Importer, MeshData, MeshUvs, encode,
};
use concordia_core::id::AssetId;
use serde_json::{Value, json};

const ACTOR: &str = "agent:modeler#1";
const SIDECAR: &str = "rock.scripted.import.ron";
const PART: &str = "mesh/A/0";

/// Writes one quad part. `uvs: "regenerate"` halves its `uv0`, `uv1: "generate"` gives it a
/// unique second set, and a `uv_resolution` under 64 fails the import (its charts don't fit).
struct Scripted;

impl Importer for Scripted {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "scripted-uvs"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["scripted"]
    }
    fn default_settings(&self) -> Value {
        json!({})
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let settings = input.settings;
        if settings["uv_resolution"].as_u64().is_some_and(|r| r < 64) {
            return Err(AssetError::Import {
                path: input.path.to_path_buf(),
                reason: "mesh/A/0: the charts don't fit; raise uv_resolution".into(),
            });
        }
        let mut mesh = quad();
        if settings["uvs"] == "regenerate" {
            mesh.uv0.iter_mut().flatten().for_each(|c| *c *= 0.5);
        }
        if settings["uv1"] == "generate" {
            mesh.uv1 = mesh
                .uv0
                .iter()
                .map(|[u, v]| [0.25 + u / 2.0, 0.25 + v / 2.0])
                .collect();
        }
        input.sub_ids.id(PART);
        let mut out = ImportOutput::default();
        out.artifacts.insert(
            PART.to_owned(),
            Artifact {
                kind: AssetKind::Mesh,
                bytes: encode(&mesh)?,
            },
        );
        Ok(out)
    }
}

/// A unit quad with uv0 = xy and no uv1.
fn quad() -> MeshData {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    MeshData {
        uv0: positions.iter().map(|p: &[f32; 3]| [p[0], p[1]]).collect(),
        normals: vec![[0.0, 0.0, 1.0]; 4],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
        aabb: MeshData::compute_aabb(&positions),
        positions,
        indices: vec![0, 1, 2, 0, 2, 3],
        ..MeshData::default()
    }
}

/// An engine over a project with `rock.scripted` imported and a scene open.
struct Fixture {
    engine: Engine,
    session: concordia_core::id::SessionId,
    id: AssetId,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("rock.scripted"), "rock").unwrap();
        common::write_png(&dir.path().join("tex/crate.png"), 8, 0);
        let mut config = EngineConfig::new(dir.path());
        config.threads = NonZeroUsize::MIN;
        config.modules = vec![Arc::new(
            AssetsModule::new(dir.path()).with_importer(Arc::new(Scripted)),
        )];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut fx = Self {
            engine,
            session,
            id: "018bcfe5-6800-7fff-bfff-ffffffffffff".parse().unwrap(),
            dir,
        };
        fx.id = fx.import("rock.scripted");
        fx.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A", "actor": ACTOR}),
        );
        fx
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn import(&mut self, path: &str) -> AssetId {
        let report = self.ok("asset.import", json!({"path": path, "actor": ACTOR}));
        report["id"].as_str().unwrap().parse().unwrap()
    }

    fn asset(&self) -> String {
        format!("asset:{}", self.id)
    }

    /// `asset.unwrap` on the rock with `params` added.
    fn unwrap(&mut self, params: Value) -> Result<Value, ApiError> {
        let mut all = json!({"asset": self.asset(), "actor": ACTOR});
        for (key, value) in params.as_object().unwrap() {
            all[key] = value.clone();
        }
        self.call("asset.unwrap", all)
    }

    fn sidecar(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(SIDECAR)).unwrap()
    }

    /// The rock's mesh artifact, as stored.
    fn mesh_bytes(&mut self) -> Vec<u8> {
        let part = AssetRef::Asset {
            id: self.id,
            sub: Some(PART.to_owned()),
        };
        let db = self.engine.state_mut::<AssetDb>().unwrap();
        db.load_artifact(&part).unwrap().1
    }

    fn history(&mut self) -> Value {
        self.ok("txn.history", json!({}))
    }

    fn nothing_to_undo(&mut self) {
        let err = self.call("txn.undo", json!({"actor": ACTOR})).unwrap_err();
        assert_eq!(err.kind.name(), "NothingToUndo", "{err:?}");
    }
}

#[test]
fn unwrap_is_registered_and_mutates() {
    assert!(MethodInfo::of::<AssetUnwrap>().mutates);
    let fx = Fixture::new();
    assert!(fx.engine.methods().get("asset.unwrap").is_some());
}

#[test]
fn unwrap_is_one_undo_step() {
    let mut fx = Fixture::new();
    let before = fx.sidecar();
    fx.unwrap(json!({"uv1": "generate"})).unwrap();
    let after = fx.sidecar();
    assert_ne!(after, before, "the sidecar changed");
    assert!(after.contains("\"uv1\": \"generate\""), "{after}");
    fx.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(fx.sidecar(), before, "one undo restores the text exactly");
    fx.nothing_to_undo();
    fx.ok("txn.redo", json!({"actor": ACTOR}));
    assert_eq!(fx.sidecar(), after, "redo writes it again");
}

#[test]
fn undo_restores_the_previous_mesh() {
    let mut fx = Fixture::new();
    let before = fx.mesh_bytes();
    fx.unwrap(json!({"uv1": "generate", "uvs": "regenerate"}))
        .unwrap();
    let after = fx.mesh_bytes();
    assert_ne!(after, before, "the re-import changed the mesh");
    fx.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(fx.mesh_bytes(), before, "undo re-imports the old mesh");
    fx.ok("txn.redo", json!({"actor": ACTOR}));
    assert_eq!(fx.mesh_bytes(), after, "redo re-imports the new one");
}

#[test]
fn unwrap_without_actor_is_refused() {
    let mut fx = Fixture::new();
    let before = (fx.sidecar(), fx.mesh_bytes());
    let err = fx
        .call(
            "asset.unwrap",
            json!({"asset": fx.asset(), "uv1": "generate"}),
        )
        .unwrap_err();
    assert_eq!(err.kind.name(), "ActorRequired", "{err:?}");
    assert_eq!((fx.sidecar(), fx.mesh_bytes()), before, "nothing changed");
    fx.nothing_to_undo();
}

#[test]
fn unwrap_returns_the_new_uv_stats() {
    let mut fx = Fixture::new();
    let result = fx.unwrap(json!({"uv1": "generate"})).unwrap();
    assert_eq!(result["written"], true);
    let meshes: Vec<MeshUvs> = serde_json::from_value(result["meshes"].clone()).unwrap();
    assert_eq!(meshes.len(), 1, "{meshes:?}");
    assert_eq!(meshes[0].sub_asset, PART);
    let uv1 = meshes[0].uv1.as_ref().expect("the new uv1 is measured");
    assert_eq!((uv1.overlaps, uv1.flips), (0, 0));
    let stats = fx.ok("asset.uv_stats", json!({"asset": fx.asset()}));
    assert_eq!(
        result["meshes"], stats["meshes"],
        "asset.uv_stats's own result"
    );
    let again = fx.unwrap(json!({"uv1": "generate"})).unwrap();
    assert_eq!(again["written"], false, "the sidecar already holds it");
    assert_eq!(again["meshes"], result["meshes"]);
}

#[test]
fn unwrap_of_one_mesh_reports_that_mesh() {
    let mut fx = Fixture::new();
    let asset = format!("{}#{PART}", fx.asset());
    let result = fx
        .call(
            "asset.unwrap",
            json!({"asset": asset, "uv1": "generate", "actor": ACTOR}),
        )
        .unwrap();
    assert_eq!(result["meshes"][0]["sub_asset"], PART);
    assert!(fx.sidecar().contains("\"uv1\": \"generate\""));
}

#[test]
fn unwrap_without_settings_generates_uv1() {
    let mut fx = Fixture::new();
    let result = fx.unwrap(json!({})).unwrap();
    let text = fx.sidecar();
    assert!(text.contains("\"uv1\": \"generate\""), "{text}");
    assert!(!text.contains("\"uvs\""), "uv0 is left alone: {text}");
    assert!(!result["meshes"][0]["uv1"].is_null());
}

#[test]
fn unwrap_keeps_the_other_settings() {
    let mut fx = Fixture::new();
    let path = fx.dir.path().join(SIDECAR);
    let text = fx.sidecar().replace(
        "settings: {}",
        "settings: {\"custom\": 3, \"uvs\": \"generate_if_missing\"}",
    );
    assert_ne!(
        text,
        fx.sidecar(),
        "the fixture's sidecar has empty settings"
    );
    std::fs::write(&path, text).unwrap();
    fx.import("rock.scripted");
    fx.unwrap(json!({"uv_resolution": 2048})).unwrap();
    let after = fx.sidecar();
    for kept in [
        "\"custom\": 3",
        "\"uvs\": \"generate_if_missing\"",
        "\"uv1\": \"generate\"",
        "\"uv_resolution\": 2048",
    ] {
        assert!(after.contains(kept), "{kept} in {after}");
    }
}

#[test]
fn unwrap_of_a_non_mesh_is_refused() {
    let mut fx = Fixture::new();
    let texture = fx.import("tex/crate.png");
    let sidecar = std::fs::read_to_string(fx.dir.path().join("tex/crate.png.import.ron")).unwrap();
    let history = fx.history();
    let err = fx
        .call(
            "asset.unwrap",
            json!({"asset": format!("asset:{texture}"), "actor": ACTOR}),
        )
        .unwrap_err();
    assert_eq!(err.code(), -32602, "{err:?}");
    assert_eq!(err.data.pointer.as_deref(), Some("/asset"), "{err:?}");
    assert!(err.message.contains("mesh"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(fx.dir.path().join("tex/crate.png.import.ron")).unwrap(),
        sidecar
    );
    assert_eq!(fx.history(), history, "nothing journaled");
}

#[test]
fn bad_requests_are_refused_naming_the_field() {
    let mut fx = Fixture::new();
    let before = (fx.sidecar(), fx.mesh_bytes());
    let history = fx.history();
    for (params, pointer, needle) in [
        (json!({"uvs": "sometimes"}), "/uvs", "uvs"),
        (json!({"uv1": "regenerate"}), "/uv1", "uv1"),
        (
            json!({"uv_resolution": 8}),
            "/uv_resolution",
            "uv_resolution",
        ),
        (
            json!({"uv_resolution": 99999}),
            "/uv_resolution",
            "uv_resolution",
        ),
        (
            json!({"asset": "asset:018bcfe5-6800-7fff-bfff-ffffffffffff"}),
            "/asset",
            "asset",
        ),
        (json!({"asset": "not a reference"}), "/asset", "asset"),
        (json!({"asset": "builtin:mesh/cube"}), "/asset", "asset"),
    ] {
        let err = fx.unwrap(params.clone()).unwrap_err();
        assert_eq!(err.code(), -32602, "{params}: {err:?}");
        assert_eq!(
            err.data.pointer.as_deref(),
            Some(pointer),
            "{params}: {err:?}"
        );
        assert!(err.message.contains(needle), "{params}: {}", err.message);
    }
    let err = fx.unwrap(json!({"extra": 1})).unwrap_err();
    assert_eq!(err.code(), -32602, "unknown params are refused: {err:?}");
    assert_eq!((fx.sidecar(), fx.mesh_bytes()), before, "nothing changed");
    assert_eq!(fx.history(), history, "nothing journaled");
}

#[test]
fn settings_that_do_not_import_change_nothing() {
    let mut fx = Fixture::new();
    let before = (fx.sidecar(), fx.mesh_bytes());
    let history = fx.history();
    let err = fx.unwrap(json!({"uv_resolution": 32})).unwrap_err();
    assert_eq!(err.code(), -32602, "{err:?}");
    assert!(
        err.message.contains("raise uv_resolution"),
        "the import's reason: {}",
        err.message
    );
    assert_eq!((fx.sidecar(), fx.mesh_bytes()), before, "nothing changed");
    assert_eq!(fx.history(), history, "nothing journaled");
    fx.nothing_to_undo();
}

#[test]
fn aborting_the_transaction_restores_the_sidecar_and_mesh() {
    let mut fx = Fixture::new();
    let before = (fx.sidecar(), fx.mesh_bytes());
    let txn = fx.ok("txn.begin", json!({"label": "unwrap", "actor": ACTOR}))["txn"].clone();
    fx.unwrap(json!({"uv1": "generate"})).unwrap();
    assert_ne!(
        fx.mesh_bytes(),
        before.1,
        "re-imported inside the transaction"
    );
    fx.ok("txn.abort", json!({"txn": txn, "actor": ACTOR}));
    assert_eq!((fx.sidecar(), fx.mesh_bytes()), before, "abort undoes both");
}

#[test]
fn unwrap_without_a_scene_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("rock.scripted"), "rock").unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.threads = NonZeroUsize::MIN;
    config.modules = vec![Arc::new(
        AssetsModule::new(dir.path()).with_importer(Arc::new(Scripted)),
    )];
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let id = engine
        .call(
            s,
            "asset.import",
            json!({"path": "rock.scripted", "actor": ACTOR}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let sidecar = std::fs::read_to_string(dir.path().join(SIDECAR)).unwrap();
    let err = engine
        .call(
            s,
            "asset.unwrap",
            json!({"asset": format!("asset:{id}"), "actor": ACTOR}),
        )
        .unwrap_err();
    assert_eq!(err.kind.name(), "NoSceneOpen", "{err:?}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join(SIDECAR)).unwrap(),
        sidecar
    );
}

#[test]
fn uvs_alone_leaves_uv1_alone() {
    let mut fx = Fixture::new();
    fx.unwrap(json!({"uvs": "regenerate"})).unwrap();
    let text = fx.sidecar();
    assert!(text.contains("\"uvs\": \"regenerate\""), "{text}");
    assert!(
        !text.contains("uv1"),
        "no uv1 default when uvs is given: {text}"
    );
    assert!(!text.contains("uv_resolution"), "{text}");
}

#[test]
fn import_with_settings_changes_no_record_key_or_generation() {
    let mut fx = Fixture::new();
    let part = AssetRef::Asset {
        id: fx.id,
        sub: Some(PART.to_owned()),
    };
    let sidecar = fx.sidecar();
    let db = fx.engine.state_mut::<AssetDb>().unwrap();
    let before = (
        db.list(),
        db.generation(fx.id),
        db.load_artifact(&part).unwrap(),
    );
    let key = db
        .import(std::path::Path::new("rock.scripted"))
        .unwrap()
        .key;
    db.import_with_settings(fx.id, &json!({"uv1": "generate"}))
        .unwrap();
    assert_eq!(
        (
            db.list(),
            db.generation(fx.id),
            db.load_artifact(&part).unwrap(),
        ),
        (before.0, before.1, before.2),
        "records, generation and loaded artifacts are untouched"
    );
    let again = db.import(std::path::Path::new("rock.scripted")).unwrap();
    assert_eq!(
        (again.key, again.cached),
        (key, true),
        "the old key still stands"
    );
    assert_eq!(db.generation(fx.id), before.1);
    let unknown: AssetId = "018bcfe5-6800-7fff-bfff-ffffffffffff".parse().unwrap();
    let err = db.import_with_settings(unknown, &json!({})).unwrap_err();
    assert!(matches!(err, AssetError::NotFound(_)), "{err:?}");
    assert_eq!(fx.sidecar(), sidecar, "no file written");
}

#[test]
fn a_sidecar_whose_settings_are_not_an_object_is_refused_cleanly() {
    let mut fx = Fixture::new();
    let path = fx.dir.path().join(SIDECAR);
    let text = fx.sidecar().replace("settings: {}", "settings: [1]");
    assert_ne!(text, fx.sidecar());
    std::fs::write(&path, &text).unwrap();
    fx.import("rock.scripted");
    let before = (fx.sidecar(), fx.mesh_bytes());
    let history = fx.history();
    let err = fx.unwrap(json!({"uv1": "generate"})).unwrap_err();
    assert_eq!(
        err.code(),
        -32603,
        "stored data, not the caller's params: {err:?}"
    );
    for needle in [SIDECAR, "must be an object"] {
        assert!(err.message.contains(needle), "{needle} in {}", err.message);
    }
    assert_eq!((fx.sidecar(), fx.mesh_bytes()), before, "nothing changed");
    assert_eq!(fx.history(), history, "nothing journaled");
}
