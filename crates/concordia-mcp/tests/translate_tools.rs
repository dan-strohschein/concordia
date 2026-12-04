//! Translation tools over MCP (M5 5.7): the seven `translate_*` tools are served with schemas
//! generated from reflection whenever `[assets]` is on, mutating ones marked so.

use crate::common;

use common::{connect_with, options};
use concordia_api::{EngineModule, params_schema, result_schema};

#[tokio::test]
async fn mcp_translate_tools_schemas_generated_from_reflect() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    let mut options = options(&dir);
    options.modules = concordia_app::Project::load(dir.path())
        .and_then(|p| p.modules())
        .unwrap();
    let client = connect_with(options, Default::default()).await;
    let tools = client.list_all_tools().await.unwrap();
    let methods = concordia_translate::TranslateModule::new().methods();
    let names: Vec<&str> = methods.iter().map(|m| m.name).collect();
    assert_eq!(
        names,
        [
            "translate.list",
            "translate.inspect",
            "translate.map",
            "translate.scaffold",
            "translate.verify",
            "translate.mark",
            "translate.oracle"
        ]
    );
    for method in methods {
        let tool = tools
            .iter()
            .find(|t| t.name == method.tool_name())
            .unwrap_or_else(|| panic!("{} is offered with [assets]", method.name));
        assert_eq!(
            serde_json::to_value(tool.input_schema.as_ref()).unwrap(),
            params_schema(&method)
        );
        assert_eq!(
            serde_json::to_value(tool.output_schema.as_ref().expect("an output schema")).unwrap(),
            result_schema(&method)
        );
        let mutates = matches!(method.name, "translate.mark" | "translate.oracle");
        assert_eq!(method.mutates, mutates, "{}", method.name);
        assert_eq!(
            tool.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(!mutates),
            "{}",
            method.name
        );
    }
}
