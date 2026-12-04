//! Imports over MCP (M5 5.1): `import_scan`, `import_run` and `import_report` are served with
//! schemas generated from reflection whenever `[assets]` is on.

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
    assert_eq!(methods.len(), 3);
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
