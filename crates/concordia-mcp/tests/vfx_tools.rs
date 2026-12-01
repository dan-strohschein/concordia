//! Sparx over MCP (M11 11.11): `vfx_validate` is served with generated schemas when `[vfx]` is
//! on, is read-only, and an agent's edit → validate loop works from a test client.

use crate::common;

use common::{call, connect_with, options, text};
use concordia_api::{EngineModule, params_schema, result_schema};
use serde_json::{Value, json};

const PUFF: &str = include_str!("../../concordia-sparx/tests/fixtures/puff.vfx.ron");

async fn project() -> (tempfile::TempDir, common::Client) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n\n[vfx]\n").unwrap();
    std::fs::create_dir_all(dir.path().join("assets/vfx")).unwrap();
    let mut options = options(&dir);
    options.modules = concordia_app::Project::load(dir.path())
        .and_then(|p| p.modules())
        .unwrap();
    let client = connect_with(options, Default::default()).await;
    (dir, client)
}

#[tokio::test]
async fn vfx_methods_have_generated_schemas_and_mcp_tools() {
    let (_dir, client) = project().await;
    let tools = client.list_all_tools().await.unwrap();
    let module = concordia_sparx::engine::VfxModule::default();
    for method in module.methods() {
        let tool = tools
            .iter()
            .find(|t| t.name == method.tool_name())
            .unwrap_or_else(|| panic!("{} is offered with [vfx]", method.name));
        assert_eq!(
            serde_json::to_value(tool.input_schema.as_ref()).unwrap(),
            params_schema(&method)
        );
        assert_eq!(
            serde_json::to_value(tool.output_schema.as_ref().expect("an output schema")).unwrap(),
            result_schema(&method)
        );
        assert_eq!(
            tool.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(true),
            "{}",
            method.name
        );
    }
}

#[tokio::test]
async fn agent_fixes_an_effect_until_it_validates_over_mcp() {
    let (dir, client) = project().await;
    let validate = || async {
        let r = call(
            &client,
            "vfx_validate",
            json!({"path": "assets/vfx/puff.vfx.ron"}),
        )
        .await;
        assert_ne!(r.is_error, Some(true), "{}", text(&r));
        serde_json::from_str::<Value>(&text(&r)).unwrap()
    };
    let file = dir.path().join("assets/vfx/puff.vfx.ron");
    std::fs::write(&file, PUFF.replace("\"coefficient\"", "\"coeficient\"")).unwrap();
    let broken = validate().await;
    assert_eq!(broken["ok"], false);
    let d = &broken["diagnostics"][0];
    assert!(
        d["suggestion"].as_str().unwrap().contains("coefficient"),
        "{d}"
    );
    // The agent applies the suggestion and checks again.
    std::fs::write(&file, PUFF).unwrap();
    let fixed = validate().await;
    assert_eq!(fixed["ok"], true, "{fixed:#}");
    assert_eq!(fixed["emitters"][0]["name"], "puff");
}
