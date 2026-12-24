//! `asset.transient_*` through the Engine API (M21 21.8, ADR-0440): the play world owns its
//! transient assets, the edit world and saved scenes never hold one, stopping play drops them
//! and reports the leaks, and a new play session starts over.

use std::num::NonZeroUsize;
use std::sync::Arc;

use base64::Engine as _;
use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_core::log::LogRing;
use serde_json::{Value, json};
use tracing_subscriber::layer::SubscriberExt;

struct Harness {
    engine: Engine,
    session: SessionId,
    dir: tempfile::TempDir,
}

impl Harness {
    fn new(ring: &Arc<LogRing>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.threads = NonZeroUsize::MIN;
        config.log_ring = Some(Arc::clone(ring));
        config.modules = vec![Arc::new(AssetsModule::new(dir.path()))];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut h = Self {
            engine,
            session,
            dir,
        };
        h.ok(
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "T", "actor": "agent:test"}),
        );
        h
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn create(&mut self, asset: Value) -> String {
        let made = self.ok(
            "asset.transient_create",
            json!({"asset": asset, "actor": "agent:test"}),
        );
        made["reference"].as_str().unwrap().to_owned()
    }
}

fn quad() -> Value {
    json!({"Mesh": {
        "positions": [[-1, -1, 0], [1, -1, 0], [1, 1, 0], [-1, 1, 0]],
        "indices": [0, 1, 2, 0, 2, 3],
    }})
}

fn texels(n: usize) -> String {
    base64::engine::general_purpose::STANDARD.encode([255u8, 0, 0, 255].repeat(n))
}

fn with_ring(test: impl FnOnce(&Arc<LogRing>)) {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(256).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || test(&ring));
}

#[test]
fn the_play_world_owns_transient_assets_and_the_edit_world_refuses_them() {
    with_ring(|ring| {
        let mut h = Harness::new(ring);
        let spawned = h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Name": "Dyn",
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"},
        }}));
        let entity = spawned["id"].clone();
        assert_eq!(h.ok("asset.transient_list", json!({}))["playing"], false);

        let mesh = h.create(quad());
        assert_eq!(mesh, "transient:mesh/1");
        let texture = h.create(json!({"Texture": {
            "width": 2, "height": 2, "format": "Rgba8Srgb", "data_base64": texels(4),
        }}));
        let material = h.create(json!({"Material": {
            "parent": "builtin:material/default",
            "parameters": {"surface.base_color_texture": texture, "unlit": true},
        }}));
        assert_eq!(material, "transient:material/3");

        // The play world may reference them.
        let renderer = json!({"mesh": mesh, "material": material});
        h.ok(
            "component.set",
            json!({"actor": "agent:test", "entity": entity, "world": "play",
            "component": "MeshRenderer", "value": renderer}),
        );
        let got = h.ok("entity.get", json!({"id": entity, "world": "play"}));
        assert_eq!(got["components"]["MeshRenderer"]["mesh"], mesh);

        // The edit world refuses them, whether set or spawned, and saves clean.
        let refused = h
            .call(
                "component.set",
                json!({"actor": "agent:test", "entity": entity,
                "component": "MeshRenderer", "value": renderer}),
            )
            .unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::ValueInvalid, "{refused:?}");
        assert!(
            refused
                .message
                .contains("MeshRenderer/material = transient:material/3"),
            "{refused:?}"
        );
        let refused = h
            .call(
                "entity.spawn",
                json!({"actor": "agent:test", "components": {"MeshRenderer": renderer}}),
            )
            .unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::ValueInvalid, "{refused:?}");
        assert!(
            refused
                .message
                .contains("MeshRenderer/material = transient:material/3"),
            "{refused:?}"
        );
        h.ok("scene.save", json!({"actor": "agent:test"}));
        let saved = std::fs::read_to_string(h.dir.path().join("scenes/t.scene.ron")).unwrap();
        assert!(!saved.contains("transient:"), "{saved}");

        // Updates and releases go through the same command path, attributed.
        let range = json!({"MeshRange": {"first_vertex": 2, "positions": [[2, 2, 0]]}});
        let updated = h.ok(
            "asset.transient_update",
            json!({"reference": mesh, "update": range, "actor": "agent:test"}),
        );
        assert!(updated["generation"].as_u64().unwrap() > 1);
        let bad = json!({"MeshRange": {"first_vertex": 3, "positions": [[0, 0, 0], [0, 0, 0]]}});
        let refused = h
            .call(
                "asset.transient_update",
                json!({"reference": mesh, "update": bad, "actor": "agent:test"}),
            )
            .unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::ValueInvalid);
        assert_eq!(refused.data.extra["field"], "first_vertex");
        let wrong = h
            .call(
                "asset.transient_update",
                json!({"reference": "builtin:mesh/cube", "update": range, "actor": "agent:test"}),
            )
            .unwrap_err();
        assert_eq!(wrong.kind, ApiErrorKind::InvalidParams);
        let unlit = json!({"Material": {"parameters": {"unlit": null}}});
        h.ok(
            "asset.transient_update",
            json!({"reference": material, "update": unlit, "actor": "agent:test"}),
        );
        h.ok(
            "asset.transient_release",
            json!({"reference": texture, "actor": "agent:test"}),
        );
        let again = h
            .call(
                "asset.transient_release",
                json!({"reference": texture, "actor": "agent:test"}),
            )
            .unwrap_err();
        assert_eq!(again.kind, ApiErrorKind::InvalidParams);

        let list = h.ok("asset.transient_list", json!({}));
        assert_eq!(list["playing"], true);
        assert_eq!(list["applied"], 6);
        let live: Vec<&str> = list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["reference"].as_str().unwrap())
            .collect();
        assert_eq!(live, [mesh.as_str(), material.as_str()]);
        assert_eq!(list["assets"][0]["created_by"], "agent:test");
        assert_eq!(list["assets"][0]["bytes"], 4 * (12 + 12 + 16 + 8) + 6 * 4);

        // Stopping drops them and reports the two never released.
        h.ok("sim.stop", json!({}));
        let list = h.ok("asset.transient_list", json!({}));
        let leaked: Vec<&str> = list["leaked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["reference"].as_str().unwrap())
            .collect();
        assert_eq!(
            (&list["playing"], &list["assets"], &list["applied"]),
            (&json!(false), &json!([]), &json!(0))
        );
        assert_eq!(
            leaked,
            [mesh.as_str(), material.as_str()],
            "the leak report is returned too"
        );
        let records = h.ok("log.tail", json!({"level": "warn"}))["records"].clone();
        let leak = records
            .as_array()
            .unwrap()
            .iter()
            .find(|r| {
                r["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("transient assets leaked"))
            })
            .expect("a leak report");
        assert_eq!(leak["fields"]["count"], "2", "fields are logged as text");
        let groups = leak["fields"]["groups"].as_str().unwrap();
        assert!(groups.contains("1 mesh by agent:test"), "{groups}");
        let mesh_line = records
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["fields"]["kind"] == "mesh")
            .expect("a per-maker leak line");
        assert_eq!(mesh_line["fields"]["maker"], "agent:test");
        let named = mesh_line["fields"]["assets"].as_str().unwrap();
        assert!(named.contains("transient:mesh/1 (tick 0)"), "{named}");

        // A new session starts its ids over, and an unknown id is refused.
        assert_eq!(h.create(quad()), "transient:mesh/1");
        let gone = h
            .call(
                "asset.transient_release",
                json!({"reference": material, "actor": "agent:test"}),
            )
            .unwrap_err();
        assert!(
            gone.message.contains("not a live transient asset"),
            "{gone:?}"
        );
    });
}

#[test]
fn transient_changes_need_an_actor() {
    with_ring(|ring| {
        let mut h = Harness::new(ring);
        let refused = h
            .call("asset.transient_create", json!({"asset": quad()}))
            .unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::ActorRequired);
        let bad = h
            .call(
                "asset.transient_create",
                json!({"asset": {"Texture": {
                "width": 2, "height": 2, "format": "Rgba8Srgb", "data_base64": "%%",
            }}, "actor": "agent:test"}),
            )
            .unwrap_err();
        assert_eq!(bad.data.extra["field"], "data_base64");
    });
}

/// The leak report over the API (M21 21.8): empty before any play and after a session that
/// released everything; a later session's report replaces the earlier one.
#[test]
fn the_last_sessions_leaks_are_listed_until_the_next_stop() {
    with_ring(|ring| {
        let mut h = Harness::new(ring);
        assert_eq!(h.ok("asset.transient_list", json!({}))["leaked"], json!([]));
        h.ok("sim.step", json!({"ticks": 1}));
        let kept = h.create(quad());
        h.ok("sim.stop", json!({}));
        let leaked = h.ok("asset.transient_list", json!({}))["leaked"].clone();
        assert_eq!(leaked.as_array().unwrap().len(), 1);
        assert_eq!(leaked[0]["reference"], kept.as_str());
        assert_eq!(leaked[0]["created_by"], "agent:test");

        h.ok("sim.step", json!({"ticks": 1}));
        let freed = h.create(quad());
        h.ok(
            "asset.transient_release",
            json!({"reference": freed, "actor": "agent:test"}),
        );
        h.ok("sim.stop", json!({}));
        assert_eq!(
            h.ok("asset.transient_list", json!({}))["leaked"],
            json!([]),
            "a clean session clears the report"
        );
    });
}
