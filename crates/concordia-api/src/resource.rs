//! Read-only resources engine modules serve (M12 R6, ADR-0260 item 6), e.g. `concordia://rig/units`.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use crate::engine::{Engine, internal};
use crate::error::ApiError;
use crate::module::EngineModule;

/// The scheme every module resource's URI starts with.
pub const RESOURCE_SCHEME: &str = "concordia://";

/// Produces a resource's text from the engine's current state.
pub type ResourceReader = Arc<dyn Fn(&Engine) -> Result<String, ApiError> + Send + Sync>;

/// One resource a module serves: its URI, a name and description for listings, a MIME type and a reader.
#[derive(Clone)]
pub struct ModuleResource {
    /// `concordia://…`, unique across modules.
    pub uri: String,
    /// A short name, e.g. `rig-units`.
    pub name: String,
    /// One line for agents.
    pub description: String,
    /// The MIME type of the text, e.g. `application/json`.
    pub mime_type: String,
    reader: ResourceReader,
}

impl ModuleResource {
    /// A resource whose text `reader` produces when it is read.
    pub fn new(
        uri: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
        mime_type: impl Into<String>,
        reader: impl Fn(&Engine) -> Result<String, ApiError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            uri: uri.into(),
            name: name.into(),
            description: description.into(),
            mime_type: mime_type.into(),
            reader: Arc::new(reader),
        }
    }

    /// Its text now.
    pub fn read(&self, engine: &Engine) -> Result<String, ApiError> {
        (self.reader)(engine)
    }
}

impl fmt::Debug for ModuleResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleResource")
            .field("uri", &self.uri)
            .field("mime_type", &self.mime_type)
            .finish_non_exhaustive()
    }
}

/// Every module's resources, in module order (what MCP lists after its fixed resources).
pub fn module_resources(modules: &[Arc<dyn EngineModule>]) -> Vec<ModuleResource> {
    modules.iter().flat_map(|m| m.resources()).collect()
}

/// Refuses a resource outside `concordia://`, without a name or MIME type, or served twice.
pub(crate) fn require_valid_resources(modules: &[Arc<dyn EngineModule>]) -> Result<(), ApiError> {
    let mut seen = BTreeSet::new();
    for module in modules {
        for resource in module.resources() {
            check_resource(module.name(), &resource)?;
            if !seen.insert(resource.uri.clone()) {
                return Err(internal(format!(
                    "resource {} is served by two modules (the second is {})",
                    resource.uri,
                    module.name()
                )));
            }
        }
    }
    Ok(())
}

fn check_resource(module: &str, resource: &ModuleResource) -> Result<(), ApiError> {
    let path = resource.uri.strip_prefix(RESOURCE_SCHEME).unwrap_or("");
    let problem = if path.is_empty() || path.chars().any(char::is_whitespace) {
        Some(format!(
            "its URI must be {RESOURCE_SCHEME}<path> with no spaces"
        ))
    } else if resource.name.trim().is_empty() {
        Some("it has no name".to_owned())
    } else if resource.mime_type.trim().is_empty() {
        Some("it has no MIME type".to_owned())
    } else {
        None
    };
    match problem {
        Some(problem) => Err(internal(format!(
            "module {module} serves resource {:?}, but {problem}",
            resource.uri
        ))),
        None => Ok(()),
    }
}
