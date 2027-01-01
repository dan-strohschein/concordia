//! Plugin methods as live MCP tools: the dynamic tier and `tools/list_changed` (M6 6.2b, ADR-0143).

use std::sync::Arc;
use std::time::Duration;

use concordia_api::{ApiError, CallCtx, DynMethodInfo, Engine, EngineModule, Method, MethodInfo};
use concordia_core::id::SessionId;
use concordia_evolve_api::{
    HostApi, MethodDesc, Plugin, PluginError, PluginId, RegisterError, Registrar,
};
use concordia_mcp::{ConcordiaServer, Options};
use concordia_reflect::Reflect;
use rmcp::model::ReadResourceRequestParams;
use rmcp::service::{NotificationContext, RoleClient, RunningService};
use rmcp::{ClientHandler, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::common::{call, connect, options, text};

/// `demo.greet` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
struct GreetParams {
    /// Who to greet.
    name: String,
}

/// `demo.greet` result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
struct GreetResult {
    /// The greeting.
    greeting: String,
    /// The open scene's name, read through the host.
    scene: String,
}

/// The test plugin `acme.demo`: `demo.greet` (read-only) and `demo.rename` (mutating).
struct Demo;

impl Plugin for Demo {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        let desc = MethodDesc::new("greet", "Greets someone by name.")
            .params::<GreetParams>()
            .result::<GreetResult>();
        r.method(desc, |params, host| {
            let name = params["name"].as_str().unwrap_or("nobody");
            let scene = host.invoke("scene.info", json!({}))?;
            Ok(json!({
                "greeting": format!("hello, {name}"),
                "scene": scene["name"].as_str().unwrap_or_default(),
            }))
        })?;
        let rename = MethodDesc::new("rename", "Renames the demo (changes nothing).").mutating();
        r.method(rename, |_, _| Ok(json!({"renamed": true})))
    }
}

const OWNER: &str = "acme.demo";

/// Engine API calls from a plugin method, in the calling session (6.5b adds gating and the
/// `plugin:<id>` actor).
struct EngineHost<'a> {
    engine: &'a mut Engine,
    session: SessionId,
}

impl HostApi for EngineHost<'_> {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.engine
            .call(self.session, method, params)
            .map_err(|e| PluginError::Host {
                code: i64::from(e.code()),
                message: e.message.clone(),
                data: e.to_jsonrpc()["data"].clone(),
            })
    }

    fn log(&mut self, _: &str) {}
}

/// Bridges each plugin method into the engine's dynamic tier (6.5b's `PluginsModule` does this).
fn enable(engine: &Engine) -> Result<Vec<String>, ApiError> {
    let id = PluginId::new(OWNER).unwrap();
    let registrar = Arc::new(Registrar::load(id, &Demo).unwrap());
    let mut names = Vec::new();
    for method in &registrar.desc().methods {
        let plugin = Arc::clone(&registrar);
        let name = method.name.clone();
        let mut info = DynMethodInfo::new(
            &method.name,
            &method.desc.description,
            Arc::new(move |engine: &mut Engine, ctx: &CallCtx, params: Value| {
                let mut host = EngineHost {
                    engine,
                    session: ctx.session,
                };
                plugin.call(&name, &params, &mut host).map_err(|e| {
                    ApiError::new(concordia_api::ApiErrorKind::ScriptFailed, e.to_string())
                })
            }),
        );
        info.mutates = method.desc.mutates;
        info.params_schema = method.desc.params_schema.clone();
        info.result_schema = method.desc.result_schema.clone();
        engine.methods().register_dyn(OWNER, info)?;
        names.push(method.name.clone());
    }
    Ok(names)
}

/// Enable the test plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct Enable;

/// Disable the test plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct Disable;

/// No params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
struct NoParams {}

/// The methods enabled or disabled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct Changed {
    /// Method names.
    methods: Vec<String>,
}

impl Method for Enable {
    const NAME: &'static str = "testplug.enable";
    const MUTATES: bool = false;
    type Params = NoParams;
    type Result = Changed;

    fn call(engine: &mut Engine, _: &CallCtx, _: NoParams) -> Result<Changed, ApiError> {
        enable(engine).map(|methods| Changed { methods })
    }
}

impl Method for Disable {
    const NAME: &'static str = "testplug.disable";
    const MUTATES: bool = false;
    type Params = NoParams;
    type Result = Changed;

    fn call(engine: &mut Engine, _: &CallCtx, _: NoParams) -> Result<Changed, ApiError> {
        let methods = engine.methods().remove_owner(OWNER);
        Ok(Changed { methods })
    }
}

/// Stands in for 6.5b's `plugin.enable|disable`.
#[derive(Debug)]
pub(crate) struct TestPlug;

impl EngineModule for TestPlug {
    fn name(&self) -> &'static str {
        "testplug"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![MethodInfo::of::<Enable>(), MethodInfo::of::<Disable>()]
    }
}

/// A client that reports each `notifications/tools/list_changed`.
#[derive(Clone)]
pub(crate) struct Watcher(mpsc::UnboundedSender<()>);

impl ClientHandler for Watcher {
    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        let _ = self.0.send(());
    }
}

pub(crate) type Client = RunningService<RoleClient, Watcher>;

pub(crate) fn plugin_options(dir: &tempfile::TempDir) -> Options {
    let mut options = options(dir);
    options.modules = vec![Arc::new(TestPlug)];
    options.plugins = true;
    options
}

pub(crate) async fn connect_watching(options: Options) -> (Client, mpsc::UnboundedReceiver<()>) {
    let server = ConcordiaServer::start(options)
        .await
        .expect("server starts");
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    let (tx, rx) = mpsc::unbounded_channel();
    let client = Watcher(tx).serve(client_io).await.expect("handshake");
    (client, rx)
}

pub(crate) async fn changed(rx: &mut mpsc::UnboundedReceiver<()>) {
    tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("tools/list_changed within 10 s")
        .expect("watcher alive");
}

pub(crate) async fn tool_names<H: ClientHandler>(
    client: &RunningService<RoleClient, H>,
) -> Vec<String> {
    client
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect()
}

fn hash(value: &impl Serialize) -> String {
    blake3::hash(serde_json::to_string(value).unwrap().as_bytes())
        .to_hex()
        .to_string()
}

/// Hashes of the served `tools/list` and `initialize` (minus the engine version). Pinned from the
/// unchanged adapter before M6 6.2b, then re-pinned after merging 6.2a (#422), whose `plugin:<id>`
/// actor docs changed every mutating tool's `actor` description; `initialize` kept its hash. Re-pinned
/// for `scene_close` and `project_info` (ADR-0382, 2026-12-07), and for the `world` param of
/// `component_add` / `component_remove` (M21 21.6 cleanup), and for the `player:<n>` actor kind's
/// pattern and docs (M22 22.2b), and for `terra_stats`' `slowest` steps (M7 7.7, #733).
const CORE_TOOLS_HASH: &str = "a4da14cddd3a33dfb91ef530600317929be9432be1069391d9eade3fd39b18f5";
const CORE_INFO_HASH: &str = "c5cd6677c34e8bed43db475f12e04f30b7067211b3078fedad994f2c372287d4";

#[tokio::test]
async fn core_tool_list_is_unchanged_without_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(&dir).await;
    let tools = client.list_all_tools().await.unwrap();
    let mut info = serde_json::to_value(client.peer_info().expect("server info")).unwrap();
    info["serverInfo"]["version"] = Value::Null;
    assert_eq!(info["capabilities"]["tools"].get("listChanged"), None);
    assert_eq!(
        (hash(&tools).as_str(), hash(&info).as_str()),
        (CORE_TOOLS_HASH, CORE_INFO_HASH),
        "the core tools/list or initialize result changed"
    );
}

#[tokio::test]
async fn registered_methods_get_generated_schemas_and_mcp_tools() {
    let dir = tempfile::tempdir().unwrap();
    let (client, _rx) = connect_watching(plugin_options(&dir)).await;
    call(
        &client,
        "scene_new",
        json!({"path": "scenes/a.scene.ron", "name": "Arena"}),
    )
    .await;
    assert!(!tool_names(&client).await.contains(&"demo_greet".to_owned()));
    let enabled = call(&client, "testplug_enable", json!({})).await;
    assert_ne!(enabled.is_error, Some(true), "{}", text(&enabled));

    let tools = client.list_all_tools().await.unwrap();
    let greet = tools
        .iter()
        .find(|t| t.name == "demo_greet")
        .expect("demo_greet listed");
    let params = concordia_reflect::schema_for(GreetParams::type_info());
    assert_eq!(
        serde_json::to_value(greet.input_schema.as_ref()).unwrap(),
        params
    );
    let result = concordia_reflect::schema_for(GreetResult::type_info());
    assert_eq!(
        serde_json::to_value(greet.output_schema.as_ref().unwrap().as_ref()).unwrap(),
        result
    );
    assert_eq!(
        greet.description.as_deref(),
        Some("Greets someone by name.")
    );
    let annotations = greet.annotations.as_ref().unwrap();
    assert_eq!(annotations.read_only_hint, Some(true));
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.is_sorted(), "{names:?}");

    let answer = call(&client, "demo_greet", json!({"name": "Ada"})).await;
    assert_ne!(answer.is_error, Some(true), "{}", text(&answer));
    assert_eq!(
        answer.structured_content,
        Some(json!({"greeting": "hello, Ada", "scene": "Arena"}))
    );

    let schema = call(&client, "schema_get", json!({"name": "demo.greet"})).await;
    let schema = schema.structured_content.unwrap()["schema"].clone();
    assert_eq!(schema["owner"], OWNER);
    assert_eq!(schema["params"], params);
    let resource = client
        .read_resource(ReadResourceRequestParams::new(
            "concordia://schema/method/demo.greet",
        ))
        .await;
    let resource = resource.expect("the plugin method's resource is served");
    let body = format!("{:?}", resource.contents);
    assert!(body.contains("Greets someone by name."), "{body}");
    assert!(body.contains(OWNER), "{body}");
}

#[tokio::test]
async fn a_reconnect_notifies_tools_list_changed() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::shared_engine::editor_host(dir.path()).await;
    let (client, mut rx) = connect_watching(plugin_options(&dir)).await;
    call(&client, "schema_get", json!({})).await;
    while rx.try_recv().is_ok() {}

    drop(host);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let lost = call(&client, "scene_info", json!({})).await;
    assert!(text(&lost).contains("EngineExited"), "{}", text(&lost));
    assert!(
        rx.try_recv().is_err(),
        "losing the engine alone does not notify"
    );

    // The next call hosts a fresh engine, which may serve another method set.
    call(&client, "schema_get", json!({})).await;
    changed(&mut rx).await;
}

#[tokio::test]
async fn enabling_a_plugin_notifies_tools_list_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut rx) = connect_watching(plugin_options(&dir)).await;
    let info = client.peer_info().expect("server info");
    let tools = info.capabilities.tools.as_ref().expect("tools capability");
    assert_eq!(tools.list_changed, Some(true), "listChanged with [plugins]");

    call(&client, "testplug_enable", json!({})).await;
    changed(&mut rx).await;
    assert!(tool_names(&client).await.contains(&"demo_greet".to_owned()));
}

#[tokio::test]
async fn removing_an_owner_removes_its_tools() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut rx) = connect_watching(plugin_options(&dir)).await;
    call(&client, "testplug_enable", json!({})).await;
    changed(&mut rx).await;
    let disabled = call(&client, "testplug_disable", json!({})).await;
    assert_eq!(
        disabled.structured_content,
        Some(json!({"methods": ["demo.greet", "demo.rename"]}))
    );
    changed(&mut rx).await;
    assert!(!tool_names(&client).await.contains(&"demo_greet".to_owned()));
    let err = client
        .call_tool(rmcp::model::CallToolRequestParams::new("demo_greet"))
        .await
        .expect_err("an unknown tool is a protocol error");
    assert!(err.to_string().contains("demo_greet"), "{err}");
}

/// A project listing `concordia.hello-wasm` (built by `just wasm`), disabled, served the way
/// `concordia mcp` serves it (the app's plugin hosts).
fn hello_wasm_options(dir: &tempfile::TempDir) -> Options {
    let root = dir.path();
    let plugin = root.join("plugins/hello-wasm");
    std::fs::create_dir_all(plugin.join("build")).unwrap();
    std::fs::write(
        plugin.join("evolve.toml"),
        include_str!("../../../examples/plugins/hello-wasm/evolve.toml"),
    )
    .unwrap();
    let wasm = concordia_tests::wasm_fixture_path("hello_wasm").unwrap_or_else(|e| panic!("{e}"));
    std::fs::copy(wasm, plugin.join("build/hello_wasm.wasm")).unwrap();
    std::fs::write(
        root.join("concordia.toml"),
        "[plugins]\n\"concordia.hello-wasm\" = { path = \"plugins/hello-wasm\", enabled = false }\n",
    )
    .unwrap();
    let base = concordia_app::Project::load(root)
        .unwrap()
        .engine_config()
        .unwrap();
    let mut opts = options(dir);
    opts.modules = base.modules.clone();
    opts.base = Some(base);
    opts.plugins = true;
    opts
}

#[tokio::test]
async fn plugin_list_enable_disable_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut rx) = connect_watching(hello_wasm_options(&dir)).await;
    let opened = call(
        &client,
        "scene_new",
        json!({"path": "scenes/a.scene.ron", "name": "Arena"}),
    )
    .await;
    assert_ne!(opened.is_error, Some(true), "{}", text(&opened));
    let tool = "hello-wasm_spawn_counter".to_owned();
    assert!(!tool_names(&client).await.contains(&tool));

    let listed = call(&client, "plugin_list", json!({})).await;
    let listed = listed.structured_content.expect("structured");
    let row = &listed["plugins"][0];
    assert_eq!(row["id"], "concordia.hello-wasm", "{listed}");
    assert_eq!(row["enabled"], false, "{listed}");
    while rx.try_recv().is_ok() {}

    let enabled = call(
        &client,
        "plugin_enable",
        json!({"id": "concordia.hello-wasm"}),
    )
    .await;
    assert_ne!(enabled.is_error, Some(true), "{}", text(&enabled));
    changed(&mut rx).await;
    assert!(tool_names(&client).await.contains(&tool));
    let toml = std::fs::read_to_string(dir.path().join("concordia.toml")).unwrap();
    assert!(!toml.contains("enabled = false"), "enabled: {toml}");

    let disabled = call(
        &client,
        "plugin_disable",
        json!({"id": "concordia.hello-wasm"}),
    )
    .await;
    assert_ne!(disabled.is_error, Some(true), "{}", text(&disabled));
    changed(&mut rx).await;
    assert!(!tool_names(&client).await.contains(&tool));
}
