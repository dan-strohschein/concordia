//! rmcp adapter, part 2: `concordia://` resources (schemas, docs, the current scene), then the
//! resources engine modules serve (M12 R6), read through `resource.read`.

use concordia_api::{ApiError, ApiErrorKind, ModuleResource};
use concordia_core::suggest::did_you_mean;
use rmcp::ErrorData as McpError;
use rmcp::model::{
    ListResourceTemplatesResult, ListResourcesResult, ReadResourceResult, Resource,
    ResourceContents, ResourceTemplate,
};
use serde_json::{Value, json};

use crate::ConcordiaServer;

const AGENT_GUIDE: &str = include_str!("../../../docs/guides/agents-engine-api.md");
const COMPONENT: &str = "concordia://schema/component/";
const METHOD: &str = "concordia://schema/method/";

const FIXED: [&str; 4] = [
    "concordia://schema/index",
    "concordia://docs/agent-guide",
    "concordia://docs/errors",
    "concordia://scene/current",
];

fn resource(uri: &str, name: &str, description: &str, mime: &str) -> Resource {
    let mut resource = Resource::new(uri, name).with_description(description);
    resource.mime_type = Some(mime.to_owned());
    resource
}

pub(crate) fn list(server: &ConcordiaServer) -> ListResourcesResult {
    let mut all = fixed();
    all.extend(
        module_resources(server)
            .iter()
            .map(|r| resource(&r.uri, &r.name, &r.description, &r.mime_type)),
    );
    ListResourcesResult::with_all_items(all)
}

/// The modules' resources the fixed list and templates don't already serve (fixed URIs win).
fn module_resources(server: &ConcordiaServer) -> Vec<ModuleResource> {
    let mut resources = server.module_resources();
    resources.retain(|r| {
        !FIXED.contains(&r.uri.as_str())
            && !r.uri.starts_with(COMPONENT)
            && !r.uri.starts_with(METHOD)
    });
    resources
}

fn fixed() -> Vec<Resource> {
    vec![
        resource(
            FIXED[0],
            "schema-index",
            "Every registered type and method.",
            "application/json",
        ),
        resource(
            FIXED[1],
            "agent-guide",
            "How to drive the engine: workflow, methods, errors.",
            "text/markdown",
        ),
        resource(
            FIXED[2],
            "errors",
            "Error codes, kinds and what to do.",
            "text/markdown",
        ),
        resource(
            FIXED[3],
            "current-scene",
            "The open scene as canonical RON (unsaved changes included).",
            "text/plain",
        ),
    ]
}

pub(crate) fn templates() -> ListResourceTemplatesResult {
    let template = |uri: &str, name: &str, description: &str| {
        let mut template = ResourceTemplate::new(uri, name).with_description(description);
        template.mime_type = Some("application/json".to_owned());
        template
    };
    ListResourceTemplatesResult::with_all_items(vec![
        template(
            "concordia://schema/component/{name}",
            "component-schema",
            "JSON Schema of a component or type, e.g. Transform.",
        ),
        template(
            "concordia://schema/method/{name}",
            "method-schema",
            "Params and result schemas of a method, e.g. entity.spawn.",
        ),
    ])
}

pub(crate) async fn read(
    server: &ConcordiaServer,
    uri: &str,
) -> Result<ReadResourceResult, McpError> {
    let text = match uri {
        "concordia://schema/index" => json_text(server.engine_call("schema.get", json!({})).await)?,
        "concordia://docs/agent-guide" => AGENT_GUIDE.to_owned(),
        "concordia://docs/errors" => errors_markdown(),
        "concordia://scene/current" => server.scene_text().await.map_err(not_found)?,
        _ => {
            let methods = server.current_methods().await;
            let is_method = |name: &str| methods.iter().any(|m| m.name() == name);
            match (uri.strip_prefix(COMPONENT), uri.strip_prefix(METHOD)) {
                (Some(name), _) if !is_method(name) => json_text(
                    server
                        .engine_call("schema.get", json!({ "name": name }))
                        .await,
                )?,
                (_, Some(name)) if is_method(name) => json_text(
                    server
                        .engine_call("schema.get", json!({ "name": name }))
                        .await,
                )?,
                _ => return read_module_resource(server, uri).await,
            }
        }
    };
    Ok(ReadResourceResult::new(vec![ResourceContents::text(
        text, uri,
    )]))
}

/// A module's resource through `resource.read`, or not found with the nearest URI.
async fn read_module_resource(
    server: &ConcordiaServer,
    uri: &str,
) -> Result<ReadResourceResult, McpError> {
    let modules = module_resources(server);
    if !modules.iter().any(|r| r.uri == uri) {
        let known = FIXED
            .iter()
            .copied()
            .chain(modules.iter().map(|r| r.uri.as_str()));
        let hint = did_you_mean(uri, known)
            .first()
            .map(|s| format!("; did you mean {s}?"))
            .unwrap_or_default();
        return Err(McpError::resource_not_found(
            format!("no resource {uri}{hint}; see resources/list"),
            None,
        ));
    }
    let read = server
        .engine_call("resource.read", json!({ "uri": uri }))
        .await
        .map_err(not_found)?;
    let text = read["text"].as_str().unwrap_or_default();
    let mime = read["mime_type"].as_str().unwrap_or("text/plain");
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text(text, uri).with_mime_type(mime),
    ]))
}

fn json_text(result: Result<Value, ApiError>) -> Result<String, McpError> {
    let schema = result.map_err(not_found)?["schema"].clone();
    serde_json::to_string_pretty(&schema).map_err(|e| McpError::internal_error(e.to_string(), None))
}

fn not_found(error: ApiError) -> McpError {
    let hint = error
        .data
        .suggestions
        .first()
        .map(|s| format!(" ({s})"))
        .unwrap_or_default();
    McpError::resource_not_found(format!("{}{hint}", error.message), None)
}

/// The error table, generated from `ApiErrorKind::ALL`.
fn errors_markdown() -> String {
    let mut text = String::from(
        "# Concordia Engine API errors\n\n| Code | Kind | Meaning | What to do |\n|---|---|---|---|\n",
    );
    for kind in ApiErrorKind::ALL {
        let example = ApiError::from_kind(kind);
        let suggestion = example
            .data
            .suggestions
            .first()
            .cloned()
            .unwrap_or_default();
        text.push_str(&format!(
            "| {} | `{}` | {} | {} |\n",
            kind.code(),
            kind.name(),
            example.message,
            suggestion
        ));
    }
    text
}
