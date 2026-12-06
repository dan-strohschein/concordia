//! rmcp adapter, part 1: the server handler and tools (one per Engine API method).

use std::sync::Arc;

use concordia_api::{AnyMethod, ApiError, ApiErrorKind, EncodedImage, MethodInfo, image_fields};
use concordia_core::suggest::did_you_mean;
use concordia_reflect::example_json;
use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities,
    ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::{NotificationContext, Peer, RequestContext};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde_json::{Value, json};

use crate::{ConcordiaServer, Connection, resources};

const INSTRUCTIONS: &str = "Concordia game engine, headless. Start with scene_new or scene_open, \
discover component shapes with schema_get, edit with entity_spawn / component_set / component_patch, \
group edits in txn_begin..txn_commit, undo with txn_undo, save with scene_save. \
Read concordia://docs/agent-guide for the full workflow and error codes.";

/// Mutating tools that delete or replace data.
const DESTRUCTIVE: [&str; 3] = ["entity_despawn", "component_remove", "scene_new"];

/// The engine's methods exposed as tools.
fn tool_methods(methods: &[AnyMethod]) -> impl Iterator<Item = &AnyMethod> {
    methods.iter().filter(|m| m.is_agent_tool())
}

/// True for methods MCP exposes as tools ([`MethodInfo::is_agent_tool`]).
pub fn is_tool(method: &MethodInfo) -> bool {
    method.is_agent_tool()
}

fn tool(method: &AnyMethod) -> Tool {
    let name = method.tool_name();
    let annotations = ToolAnnotations::new()
        .read_only(!method.mutates())
        .destructive(method.mutates() && DESTRUCTIVE.contains(&name.as_str()));
    let tool = Tool::new(
        name,
        description(method),
        Arc::new(object(method.params_schema())),
    )
    .with_annotations(annotations);
    // Image results are returned as content items, so they declare no structured output.
    match images(method).is_empty() {
        true => tool.with_raw_output_schema(Arc::new(object(method.result_schema()))),
        false => tool,
    }
}

/// The result's image fields (dynamic methods have no reflected result type, so none).
fn images(method: &AnyMethod) -> Vec<&'static str> {
    match method {
        AnyMethod::Static(info, _) => image_fields(info.result),
        AnyMethod::Dynamic(_) => Vec::new(),
    }
}

/// A successful result: image fields become image items, the rest one JSON text item;
/// other results are structured.
fn tool_result(method: &AnyMethod, value: Value) -> CallToolResult {
    let images = images(method);
    let Value::Object(mut fields) = value else {
        return CallToolResult::structured(value);
    };
    if images.is_empty() {
        return CallToolResult::structured(Value::Object(fields));
    }
    let mut content: Vec<ContentBlock> = images
        .iter()
        .filter_map(|name| fields.remove(*name))
        .filter_map(|image| serde_json::from_value::<EncodedImage>(image).ok())
        .map(|image| ContentBlock::image(image.data_base64, image.mime_type))
        .collect();
    content.push(ContentBlock::text(Value::Object(fields).to_string()));
    CallToolResult::success(content)
}

/// Doc comment plus one example call (null fields omitted); a dynamic method's own text.
fn description(method: &AnyMethod) -> String {
    let AnyMethod::Static(info, _) = method else {
        return method.description().to_owned();
    };
    let mut example = example_json(info.params);
    if let Value::Object(fields) = &mut example {
        fields.retain(|_, v| !v.is_null());
    }
    format!("{}\n\nExample arguments: {example}", info.docs)
}

fn object(schema: Value) -> JsonObject {
    match schema {
        Value::Object(map) => map,
        _ => JsonObject::new(),
    }
}

/// Sends `notifications/tools/list_changed` to `peer` on every method-set change, until the
/// client goes away (ADR-0143).
async fn forward_tool_changes(
    mut changes: tokio::sync::watch::Receiver<u64>,
    peer: Peer<RoleServer>,
) {
    while changes.changed().await.is_ok() {
        if peer.notify_tool_list_changed().await.is_err() {
            return;
        }
    }
}

/// Text an agent reads to self-correct: message, suggestions, resource to read, raw data.
fn error_text(error: &ApiError) -> String {
    let mut text = error.message.clone();
    if !error.data.suggestions.is_empty() {
        text.push_str("\n\nSuggestions:");
        for suggestion in &error.data.suggestions {
            text.push_str(&format!("\n- {suggestion}"));
        }
    }
    if let Some(see) = &error.data.see {
        text.push_str(&format!("\n\nSee: {see}"));
    }
    text.push_str(&format!("\n\nError: {}", error.to_jsonrpc()));
    text
}

fn tool_error(error: &ApiError) -> CallToolResult {
    let mut result = CallToolResult::error(vec![ContentBlock::text(error_text(error))]);
    result.structured_content = Some(error.to_jsonrpc());
    result
}

/// `human:*` actors may not act over MCP.
fn reject_human(arguments: &JsonObject) -> Option<ApiError> {
    let actor = arguments.get("actor")?.as_str()?;
    actor.starts_with("human:").then(|| {
        ApiError::new(
            ApiErrorKind::ActorMalformed,
            format!("{actor} is a human actor; MCP calls act as agents"),
        )
        .suggest([
            "omit \"actor\" to use the server's agent actor, or pass agent:<role>".to_owned(),
        ])
        .at("/actor")
    })
}

impl ConcordiaServer {
    async fn invoke(&self, request: CallToolRequestParams) -> Result<CallToolResult, McpError> {
        let name = request.name.as_ref();
        let methods = self.current_methods().await;
        let Some(method) = tool_methods(&methods).find(|m| m.tool_name() == name) else {
            let names: Vec<String> = tool_methods(&methods).map(AnyMethod::tool_name).collect();
            let similar = did_you_mean(name, names.iter().map(String::as_str));
            let hint = similar
                .first()
                .map(|s| format!("; did you mean {s}?"))
                .unwrap_or_default();
            return Err(McpError::invalid_params(
                format!("no tool named {name:?}{hint}"),
                None,
            ));
        };
        let arguments = request.arguments.unwrap_or_default();
        if let Some(error) = reject_human(&arguments) {
            return Ok(tool_error(&error));
        }
        if let Err(error) = concordia_api::refuse_plugin_actor(arguments.get("actor")) {
            return Ok(tool_error(&error));
        }
        let connection = match self.connection().await {
            Ok(connection) => connection,
            Err(error) => return Ok(tool_error(&error)),
        };
        let result = self.dispatch(&connection, method, arguments).await;
        if let Err(error) = &result {
            self.forget_if_exited(&connection, error).await;
        }
        Ok(match result {
            Ok(value) => tool_result(method, value),
            Err(error) => tool_error(&error),
        })
    }

    /// Admits the call (Studio mode) and runs it in the right engine session.
    async fn dispatch(
        &self,
        connection: &Connection,
        method: &AnyMethod,
        mut arguments: JsonObject,
    ) -> Result<Value, ApiError> {
        let link = connection.link();
        let session = match self.studio() {
            Some(gate) => {
                gate.admit(link, connection.base(), method, &mut arguments)
                    .await?
            }
            None => connection.base(),
        };
        link.call(session, method.name(), Value::Object(arguments))
            .await
    }

    /// Calls `method` in the base session (resources), reconnecting after a host exit.
    pub(crate) async fn engine_call(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        let connection = self.connection().await?;
        let result = connection
            .link()
            .call(connection.base(), method, params)
            .await;
        if let Err(error) = &result {
            self.forget_if_exited(&connection, error).await;
        }
        result
    }

    /// The open scene's text (`scene.text`).
    pub(crate) async fn scene_text(&self) -> Result<String, ApiError> {
        let result = self.engine_call("scene.text", json!({})).await?;
        Ok(result["text"].as_str().unwrap_or_default().to_owned())
    }
}

impl ServerHandler for ConcordiaServer {
    fn get_info(&self) -> ServerConfig {
        let tools = ServerCapabilities::builder().enable_tools();
        // Only a project with `[plugins]` changes its tools at run time (ADR-0143).
        let tools = match self.tool_changes().is_some() {
            true => tools.enable_tool_list_changed(),
            false => tools,
        };
        let capabilities = tools.enable_resources().build();
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new("concordia", concordia_core::version()))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let methods = self.current_methods().await;
        let tools = tool_methods(&methods).map(tool).collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn on_initialized(&self, context: NotificationContext<RoleServer>) {
        if let Some(changes) = self.tool_changes() {
            tokio::spawn(forward_tool_changes(changes, context.peer));
        }
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        self.invoke(request).await.map(Into::into)
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(resources::list(self))
    }

    async fn list_resource_templates(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        Ok(resources::templates())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        resources::read(self, &request.uri).await.map(Into::into)
    }
}

/// Serves MCP on stdin/stdout until the client disconnects.
pub(crate) async fn serve_stdio(
    server: ConcordiaServer,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let running = server.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}
