//! `resource.read`: a module resource's text (R6), for MCP's resource reads.

use concordia_core::suggest::did_you_mean;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::error::{ApiError, ApiErrorKind};
use crate::method::{Audience, CallCtx, Method, MethodInfo};
use crate::resource::module_resources;

/// Read a resource an engine module serves (e.g. `concordia://rig/units`): its MIME type and text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ResourceRead;

/// `resource.read` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ResourceReadParams {
    /// The resource's URI, e.g. "concordia://rig/units".
    pub uri: String,
}

/// `resource.read` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ResourceReadResult {
    /// The URI read.
    pub uri: String,
    /// The text's MIME type.
    pub mime_type: String,
    /// The resource's text.
    pub text: String,
}

impl Method for ResourceRead {
    const NAME: &'static str = "resource.read";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ResourceReadParams;
    type Result = ResourceReadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ResourceReadParams,
    ) -> Result<ResourceReadResult, ApiError> {
        let resources = module_resources(&engine.modules);
        let Some(resource) = resources.iter().find(|r| r.uri == p.uri) else {
            return Err(unknown(&p.uri, resources.iter().map(|r| r.uri.as_str())));
        };
        Ok(ResourceReadResult {
            text: resource.read(engine)?,
            mime_type: resource.mime_type.clone(),
            uri: p.uri,
        })
    }
}

fn unknown<'a>(uri: &str, served: impl Iterator<Item = &'a str> + Clone) -> ApiError {
    let mut suggestions: Vec<String> = did_you_mean(uri, served.clone())
        .into_iter()
        .map(|s| format!("did you mean {s}?"))
        .collect();
    if suggestions.is_empty() {
        let all: Vec<&str> = served.collect();
        suggestions.push(match all.is_empty() {
            true => "no module serves a resource in this project".to_owned(),
            false => format!("modules serve: {}", all.join(", ")),
        });
    }
    ApiError::new(
        ApiErrorKind::InvalidParams,
        format!("no module serves the resource {uri}"),
    )
    .suggest(suggestions)
    .at("/uri")
}

pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![MethodInfo::of::<ResourceRead>()]
}
