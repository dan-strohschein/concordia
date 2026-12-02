//! MCP resources: schemas, docs and the current scene (M0 phase 0.7).

use crate::common;

use common::{call, connect};
use rmcp::model::{ReadResourceRequestParams, ResourceContents};
use serde_json::{Value, json};

async fn read(client: &common::Client, uri: &str) -> Result<String, String> {
    match client
        .read_resource(ReadResourceRequestParams::new(uri))
        .await
    {
        Ok(result) => match result.contents.into_iter().next() {
            Some(ResourceContents::TextResourceContents { text, .. }) => Ok(text),
            other => Err(format!("unexpected {other:?}")),
        },
        Err(e) => Err(e.to_string()),
    }
}

#[tokio::test]
async fn resources_list_includes_schema_index_docs_and_current_scene() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(&dir).await;
    let uris: Vec<String> = client
        .list_all_resources()
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.uri)
        .collect();
    for uri in [
        "concordia://schema/index",
        "concordia://docs/agent-guide",
        "concordia://docs/errors",
        "concordia://scene/current",
    ] {
        assert!(
            uris.contains(&uri.to_owned()),
            "{uri} missing from {uris:?}"
        );
    }
    let guide = read(&client, "concordia://docs/agent-guide").await.unwrap();
    assert!(guide.contains("## Workflow"));
    let errors = read(&client, "concordia://docs/errors").await.unwrap();
    assert!(
        errors.contains("-32005") && errors.contains("TxnConflict"),
        "{errors}"
    );
    let index: Value =
        serde_json::from_str(&read(&client, "concordia://schema/index").await.unwrap()).unwrap();
    assert!(
        index["types"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "Transform")
    );
}

#[tokio::test]
async fn resource_templates_resolve_component_and_method_schemas() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(&dir).await;
    let templates: Vec<String> = client
        .list_resource_templates(None)
        .await
        .unwrap()
        .resource_templates
        .into_iter()
        .map(|t| t.uri_template)
        .collect();
    assert_eq!(
        templates,
        [
            "concordia://schema/component/{name}",
            "concordia://schema/method/{name}"
        ]
    );
    let transform: Value = serde_json::from_str(
        &read(&client, "concordia://schema/component/Transform")
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        transform["description"],
        "Local transform relative to `Parent` (or to the world if there is no parent)."
    );
    let method: Value = serde_json::from_str(
        &read(&client, "concordia://schema/method/entity.spawn")
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(method["mutates"], true);
}

#[tokio::test]
async fn scene_current_resource_is_canonical_ron() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(&dir).await;
    assert!(
        read(&client, "concordia://scene/current").await.is_err(),
        "no scene yet"
    );
    call(
        &client,
        "scene_new",
        json!({"path": "scenes/a.scene.ron", "name": "A"}),
    )
    .await;
    call(
        &client,
        "entity_spawn",
        json!({"components": {"Name": "Lamp"}}),
    )
    .await;
    let current = read(&client, "concordia://scene/current").await.unwrap();
    call(&client, "scene_save", json!({})).await;
    assert_eq!(
        current,
        std::fs::read_to_string(dir.path().join("scenes/a.scene.ron")).unwrap()
    );
}

#[tokio::test]
async fn unknown_resources_are_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(&dir).await;
    for uri in [
        "concordia://nope",
        "concordia://schema/component/Transfrom",
        "concordia://schema/method/entity.spwan",
        "https://example.com",
    ] {
        assert!(read(&client, uri).await.is_err(), "{uri}");
    }
}

/// Serves `concordia://probe/notes` and, to show the fixed list wins, `concordia://docs/errors`.
#[derive(Debug)]
struct Notes;

impl concordia_api::EngineModule for Notes {
    fn name(&self) -> &'static str {
        "notes"
    }

    fn resources(&self) -> Vec<concordia_api::ModuleResource> {
        let resource = |uri: &'static str| {
            concordia_api::ModuleResource::new(
                uri,
                "notes",
                "A module's notes.",
                "text/markdown",
                |_| Ok("# Notes".to_owned()),
            )
        };
        vec![
            resource("concordia://probe/notes"),
            resource("concordia://docs/errors"),
        ]
    }
}

async fn connect_with_modules(
    dir: &tempfile::TempDir,
    modules: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>,
) -> common::Client {
    let mut options = common::options(dir);
    options.modules = modules;
    common::connect_with(options, rmcp::model::ClientConfig::default()).await
}

async fn listed(client: &common::Client) -> Vec<rmcp::model::Resource> {
    client.list_all_resources().await.unwrap()
}

#[tokio::test]
async fn module_resources_are_listed_and_read_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect_with_modules(&dir, vec![std::sync::Arc::new(Notes)]).await;
    let resources = listed(&client).await;
    let uris: Vec<&str> = resources.iter().map(|r| r.uri.as_str()).collect();
    assert_eq!(
        uris,
        [
            "concordia://schema/index",
            "concordia://docs/agent-guide",
            "concordia://docs/errors",
            "concordia://scene/current",
            "concordia://probe/notes",
        ],
        "module resources come after the fixed list, which they can't shadow"
    );
    let notes = &resources[4];
    assert_eq!(notes.name, "notes");
    assert_eq!(notes.description.as_deref(), Some("A module's notes."));
    assert_eq!(notes.mime_type.as_deref(), Some("text/markdown"));

    let result = client
        .read_resource(ReadResourceRequestParams::new("concordia://probe/notes"))
        .await
        .unwrap();
    match result.contents.as_slice() {
        [
            ResourceContents::TextResourceContents {
                uri,
                mime_type,
                text,
                ..
            },
        ] => {
            assert_eq!(uri, "concordia://probe/notes");
            assert_eq!(mime_type.as_deref(), Some("text/markdown"));
            assert_eq!(text, "# Notes");
        }
        other => panic!("unexpected {other:?}"),
    }
    let errors = read(&client, "concordia://docs/errors").await.unwrap();
    assert!(errors.contains("TxnConflict"), "the fixed resource wins");
    let missing = read(&client, "concordia://probe/note").await.unwrap_err();
    assert!(
        missing.contains("concordia://probe/notes"),
        "suggests the nearest: {missing}"
    );
}

#[tokio::test]
async fn projects_without_rig_have_no_rig_resource() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(&dir).await;
    let uris: Vec<String> = listed(&client).await.into_iter().map(|r| r.uri).collect();
    assert!(
        !uris.iter().any(|u| u.starts_with("concordia://rig/")),
        "{uris:?}"
    );
    assert!(read(&client, "concordia://rig/units").await.is_err());

    let dir = tempfile::tempdir().unwrap();
    let rig = concordia_rig::engine::RigModule::new();
    let client = connect_with_modules(&dir, vec![std::sync::Arc::new(rig)]).await;
    let units = listed(&client)
        .await
        .into_iter()
        .find(|r| r.uri == concordia_rig::engine::UNIT_CATALOGUE_URI)
        .expect("the rig module serves the unit catalogue");
    assert_eq!(units.mime_type.as_deref(), Some("application/json"));
    let catalogue: Value = serde_json::from_str(&read(&client, &units.uri).await.unwrap()).unwrap();
    assert!(
        catalogue["units"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u["name"] == "TwoBoneIk")
    );
}
