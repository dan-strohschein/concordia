//! An MCP server attached to another process's engine sees that engine's plugin tools (M6 6.5b,
//! ADR-0143): the engine publishes `methods` events and `RemoteEngine` mirrors its dynamic tier.

use std::sync::Arc;

use concordia_api::EngineConfig;
use concordia_api::transport::connection::HostKind;
use concordia_app::SharedEngine;
use serde_json::json;

use crate::common::{call, text};
use crate::plugin_tools::{TestPlug, changed, connect_watching, plugin_options, tool_names};

/// The project's engine with the test plugin switch, hosted as if by the editor.
async fn plugin_host(dir: &tempfile::TempDir) -> SharedEngine {
    let mut config = EngineConfig::new(dir.path());
    config.modules = vec![Arc::new(TestPlug)];
    let engine = SharedEngine::attach_or_host(config, HostKind::Editor)
        .await
        .unwrap();
    assert!(engine.is_host());
    engine
}

#[tokio::test]
async fn attached_mcp_sees_plugin_tools_and_list_changed() {
    let dir = tempfile::tempdir().unwrap();
    let host = plugin_host(&dir).await;
    let (client, mut rx) = connect_watching(plugin_options(&dir)).await;
    let opened = call(
        &client,
        "scene_new",
        json!({"path": "scenes/a.scene.ron", "name": "Arena"}),
    )
    .await;
    assert_ne!(opened.is_error, Some(true), "{}", text(&opened));
    assert!(!tool_names(&client).await.contains(&"demo_greet".to_owned()));
    while rx.try_recv().is_ok() {}

    let session = host.link().open_session().await.unwrap();
    host.link()
        .call(session, "testplug.enable", json!({}))
        .await
        .unwrap();
    changed(&mut rx).await;
    assert!(tool_names(&client).await.contains(&"demo_greet".to_owned()));
    let answer = call(&client, "demo_greet", json!({"name": "Ada"})).await;
    assert_ne!(answer.is_error, Some(true), "{}", text(&answer));
    assert_eq!(
        answer.structured_content,
        Some(json!({"greeting": "hello, Ada", "scene": "Arena"})),
        "the call ran on the host engine"
    );

    host.link()
        .call(session, "testplug.disable", json!({}))
        .await
        .unwrap();
    changed(&mut rx).await;
    assert!(!tool_names(&client).await.contains(&"demo_greet".to_owned()));
}

#[tokio::test]
async fn attaching_after_enable_mirrors_only_the_hosts_plugin_methods() {
    let dir = tempfile::tempdir().unwrap();
    let host = plugin_host(&dir).await;
    let session = host.link().open_session().await.unwrap();
    host.link()
        .call(session, "testplug.enable", json!({}))
        .await
        .unwrap();
    // This server doesn't know `testplug.*`: the host's own static methods must not be mirrored.
    let mut options = crate::common::options(&dir);
    options.plugins = true;
    let (client, _rx) = connect_watching(options).await;
    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(
        names.contains(&"demo_greet"),
        "fetched at attach: {names:?}"
    );
    assert!(!names.contains(&"testplug_enable"), "{names:?}");
    let read_only = |name: &str| {
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        tool.annotations.as_ref().and_then(|a| a.read_only_hint)
    };
    assert_eq!(read_only("demo_greet"), Some(true));
    assert_eq!(read_only("demo_rename"), Some(false));
}
