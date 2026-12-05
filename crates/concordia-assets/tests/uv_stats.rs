//! `asset.uv_stats` through the Engine API (M15 15.4b): registered, read-only, and refusing bad
//! assets as invalid params. The metrics on real models are tested in `concordia-import-gltf`.

mod common;

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig};
use concordia_assets::AssetsModule;
use serde_json::json;

#[test]
fn uv_stats_unknown_asset_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    common::write_png(&dir.path().join("tex/crate.png"), 8, 0);
    let mut config = EngineConfig::new(dir.path());
    config.threads = NonZeroUsize::MIN;
    config.modules = vec![Arc::new(AssetsModule::new(dir.path()))];
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let texture = engine
        .call(
            s,
            "asset.import",
            json!({"path": "tex/crate.png", "actor": "agent:modeler#1"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for asset in [
        "asset:018bcfe5-6800-7fff-bfff-ffffffffffff".to_owned(),
        "not a reference".to_owned(),
        "builtin:mesh/cube".to_owned(),
        format!("asset:{texture}#mesh/Nope/0"),
    ] {
        let err = engine
            .call(s, "asset.uv_stats", json!({ "asset": asset }))
            .unwrap_err();
        assert_eq!(err.code(), -32602, "{asset}: {err:?}");
    }
    let empty = engine
        .call(
            s,
            "asset.uv_stats",
            json!({ "asset": format!("asset:{texture}") }),
        )
        .unwrap();
    assert_eq!(empty, json!({"meshes": []}), "a texture has no meshes");
    let err = engine
        .call(
            s,
            "asset.uv_stats",
            json!({"asset": format!("asset:{texture}"), "extra": 1}),
        )
        .unwrap_err();
    assert_eq!(err.code(), -32602, "unknown params are refused: {err:?}");
}
