//! Imports over MCP (M5 5.1): `import_scan`, `import_run`, `import_report` and (5.13)
//! `import_licenses` are served with schemas generated from reflection whenever `[assets]` is on.

use crate::common;

use common::{connect_with, options};
use concordia_api::{EngineModule, params_schema, result_schema};

#[tokio::test]
async fn mcp_import_tools_schemas_generated_from_reflect() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    let mut options = options(&dir);
    options.modules = concordia_app::Project::load(dir.path())
        .and_then(|p| p.modules())
        .unwrap();
    let client = connect_with(options, Default::default()).await;
    let tools = client.list_all_tools().await.unwrap();
    let module = concordia_interchange::ImportModule::new();
    let methods = module.methods();
    assert_eq!(methods.len(), 4);
    for method in methods {
        let tool = tools
            .iter()
            .find(|t| t.name == method.tool_name())
            .unwrap_or_else(|| panic!("{} is offered with [assets]", method.name));
        assert!(tool.name.starts_with("import_"), "{}", tool.name);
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
            Some(!method.mutates),
            "{}",
            method.name
        );
    }
}

/// `import_scan` over MCP (M5 5.4b) returns what a Godot project holds, counted by type with
/// how each maps, without writing anything.
#[tokio::test]
async fn import_scan_over_mcp_returns_counts_by_type() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    let mut options = options(&dir);
    options.modules = concordia_app::Project::load(dir.path())
        .and_then(|p| p.modules())
        .unwrap();
    let client = connect_with(options, Default::default()).await;
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/godot-sample");
    let result = common::call(
        &client,
        "import_scan",
        serde_json::json!({"format": "godot", "source": sample, "dest": "imported/sample"}),
    )
    .await;
    assert_ne!(result.is_error, Some(true), "{}", common::text(&result));
    let scan: serde_json::Value = serde_json::from_str(&common::text(&result)).unwrap();
    let counts = scan["counts"].as_array().expect("counts");
    let count = |category: &str, source_type: &str| {
        counts
            .iter()
            .find(|c| c["category"] == category && c["source_type"] == source_type)
            .unwrap_or_else(|| panic!("no {category} {source_type}: {counts:#?}"))
            .clone()
    };
    let shapes = count("Node", "CollisionShape3D");
    assert_eq!(shapes["count"], 6);
    assert_eq!(
        shapes["status"], "Partial",
        "the node table: rotation and scale are reported"
    );
    assert_eq!(
        count("Node", "GPUParticles3D")["status"],
        "Partial",
        "5.6 maps particles; parameters Sparx lacks are reported"
    );
    assert_eq!(
        count("Resource", "StandardMaterial3D")["count"],
        6,
        "five files, one embedded"
    );
    assert_eq!(count("Resource", "ShaderMaterial")["status"], "Partial");
    assert_eq!(count("Script", "GDScript")["status"], "Partial");
    assert_eq!(count("Asset", "glTF")["count"], 8);
    assert!(
        !dir.path().join("imported").exists(),
        "a scan writes nothing"
    );
}
