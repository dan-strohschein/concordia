//! Registration and call errors.

use concordia_script_protocol::ProtocolError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::RESERVED_BACKLOG_ROW;
use crate::id::IdError;

/// A plugin registered something the API refuses; every variant names the item.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RegisterError {
    /// The plugin id is malformed.
    #[error(transparent)]
    Id(#[from] IdError),
    /// A name lacks the plugin's namespace (decision D6).
    #[error("{what} {name:?} must be namespaced as \"{expected}<Name>\"")]
    Namespace {
        /// `component`, `resource` or `system`.
        what: &'static str,
        /// The rejected name.
        name: String,
        /// The required prefix (`<plugin-id>.`).
        expected: String,
    },
    /// A name or field is malformed.
    #[error("{what} {name:?}: {reason}")]
    Invalid {
        /// What was registered (`method`, `importer`, ...).
        what: &'static str,
        /// Its name.
        name: String,
        /// What is wrong.
        reason: String,
    },
    /// The plugin registered two items with one name.
    #[error("{what} {name:?} is registered twice")]
    Duplicate {
        /// What was registered.
        what: &'static str,
        /// The repeated name.
        name: String,
    },
    /// A reserved extension point (decision D1).
    #[error(
        "{point} is reserved and not available yet; see the backlog row \
         \"{RESERVED_BACKLOG_ROW}\" in plans/later-backlog.md (ADR-0140)"
    )]
    Reserved {
        /// `editor_panel` or `render_pass`.
        point: &'static str,
    },
    /// The module description fails the script protocol's checks.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// The plugin's own `register` failed.
    #[error("plugin registration failed: {0}")]
    Failed(String),
}

/// A plugin method call failed. Its JSON (the form that crosses the WIT world and the native ABI)
/// is an object with a `kind`: `method_not_found {plugin, method}`, `invalid_params {message}`,
/// `failed {message}`, `panicked {message}`, `unsupported {export}`,
/// `capability_denied {plugin, capability, scope}` or `host {code, message, data}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(into = "Wire", from = "Wire")]
pub enum PluginError {
    /// The plugin has no method by that name.
    #[error("plugin {plugin} has no method {method}")]
    MethodNotFound {
        /// The plugin id.
        plugin: String,
        /// The requested method.
        method: String,
    },
    /// The params don't fit the method.
    #[error("invalid params: {0}")]
    InvalidParams(String),
    /// The plugin failed.
    #[error("{0}")]
    Failed(String),
    /// The plugin panicked; the panic was contained at the ABI and the call applied nothing.
    #[error("the plugin panicked: {message}")]
    Panicked {
        /// The panic message.
        message: String,
    },
    /// The plugin does not provide this export (a WASM plugin's unwritten extension point).
    #[error("unsupported: this plugin does not provide {export}")]
    Unsupported {
        /// The export, e.g. `import-asset`.
        export: String,
    },
    /// The host refused a call the plugin's grants don't cover (the engine maps it to
    /// `ApiError::capability_denied`, −32020).
    #[error(
        "plugin {plugin} was not granted {}; run: concordia plugin grant {plugin} {}",
        grant(capability, scope.as_deref()),
        grant(capability, scope.as_deref())
    )]
    CapabilityDenied {
        /// The plugin id.
        plugin: String,
        /// The capability it needs, e.g. `api.mutate`.
        capability: String,
        /// What it asked for within that capability (a method, directory or importer).
        scope: Option<String>,
    },
    /// A host call failed; the engine's JSON-RPC error, kept whole (e.g. −32020 `CapabilityDenied`).
    #[error("{message} ({code})")]
    Host {
        /// JSON-RPC error code.
        code: i64,
        /// Message.
        message: String,
        /// The error's `data`.
        data: Value,
    },
}

impl PluginError {
    /// The `unsupported` answer for `export`.
    pub fn unsupported(export: &str) -> Self {
        Self::Unsupported {
            export: export.to_owned(),
        }
    }

    /// The error as JSON (how it crosses the WIT world and the native ABI).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| self.to_string())
    }

    /// Parses an error that crossed as JSON; text that isn't one is kept as `Failed`.
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_else(|_| Self::Failed(text.to_owned()))
    }
}

/// `capability` or `capability=scope`, as `concordia plugin grant` takes it.
fn grant(capability: &str, scope: Option<&str>) -> String {
    match scope {
        Some(scope) => format!("{capability}={scope}"),
        None => capability.to_owned(),
    }
}

/// [`PluginError`]'s JSON form: tagged by `kind`, the text variants carrying `message` (an
/// internally tagged enum can't hold a bare string).
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Wire {
    MethodNotFound {
        plugin: String,
        method: String,
    },
    InvalidParams {
        message: String,
    },
    Failed {
        message: String,
    },
    Panicked {
        message: String,
    },
    Unsupported {
        export: String,
    },
    CapabilityDenied {
        plugin: String,
        capability: String,
        scope: Option<String>,
    },
    Host {
        code: i64,
        message: String,
        data: Value,
    },
}

impl From<PluginError> for Wire {
    fn from(e: PluginError) -> Self {
        match e {
            PluginError::MethodNotFound { plugin, method } => {
                Self::MethodNotFound { plugin, method }
            }
            PluginError::InvalidParams(message) => Self::InvalidParams { message },
            PluginError::Failed(message) => Self::Failed { message },
            PluginError::Panicked { message } => Self::Panicked { message },
            PluginError::Unsupported { export } => Self::Unsupported { export },
            PluginError::CapabilityDenied {
                plugin,
                capability,
                scope,
            } => Self::CapabilityDenied {
                plugin,
                capability,
                scope,
            },
            PluginError::Host {
                code,
                message,
                data,
            } => Self::Host {
                code,
                message,
                data,
            },
        }
    }
}

impl From<Wire> for PluginError {
    fn from(w: Wire) -> Self {
        match w {
            Wire::MethodNotFound { plugin, method } => Self::MethodNotFound { plugin, method },
            Wire::InvalidParams { message } => Self::InvalidParams(message),
            Wire::Failed { message } => Self::Failed(message),
            Wire::Panicked { message } => Self::Panicked { message },
            Wire::Unsupported { export } => Self::Unsupported { export },
            Wire::CapabilityDenied {
                plugin,
                capability,
                scope,
            } => Self::CapabilityDenied {
                plugin,
                capability,
                scope,
            },
            Wire::Host {
                code,
                message,
                data,
            } => Self::Host {
                code,
                message,
                data,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_roundtrips_through_json_with_its_kind() {
        let all = [
            PluginError::MethodNotFound {
                plugin: "a.b".into(),
                method: "b.c".into(),
            },
            PluginError::InvalidParams("bad".into()),
            PluginError::Failed("boom".into()),
            PluginError::Panicked {
                message: "oops".into(),
            },
            PluginError::unsupported("generate"),
            PluginError::CapabilityDenied {
                plugin: "a.b".into(),
                capability: "api.read".into(),
                scope: Some("scene.info".into()),
            },
            PluginError::Host {
                code: -32020,
                message: "no".into(),
                data: serde_json::json!({"k": 1}),
            },
        ];
        let kinds = [
            "method_not_found",
            "invalid_params",
            "failed",
            "panicked",
            "unsupported",
            "capability_denied",
            "host",
        ];
        assert_eq!(all.len(), kinds.len());
        for (e, kind) in all.into_iter().zip(kinds) {
            let value: serde_json::Value = serde_json::from_str(&e.to_json()).unwrap();
            assert_eq!(value["kind"], kind, "{value}");
            assert_eq!(PluginError::from_json(&e.to_json()), e, "{}", e.to_json());
        }
        assert_eq!(
            PluginError::from_json("plain"),
            PluginError::Failed("plain".into())
        );
    }
}
