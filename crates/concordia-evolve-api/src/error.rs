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

/// A plugin method call failed. Its JSON (the form that crosses the plugin ABI) is an object
/// with a `kind`: `method_not_found {plugin, method}`, `invalid_params {message}`,
/// `failed {message}`, `panicked {message}` or `host {code, message, data}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(into = "WireError", from = "WireError")]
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

/// [`PluginError`]'s JSON: every variant an object, so the `kind` tag can sit beside its fields.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum WireError {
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
    Host {
        code: i64,
        message: String,
        data: Value,
    },
}

impl From<PluginError> for WireError {
    fn from(e: PluginError) -> Self {
        match e {
            PluginError::MethodNotFound { plugin, method } => {
                Self::MethodNotFound { plugin, method }
            }
            PluginError::InvalidParams(message) => Self::InvalidParams { message },
            PluginError::Failed(message) => Self::Failed { message },
            PluginError::Panicked { message } => Self::Panicked { message },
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

impl From<WireError> for PluginError {
    fn from(e: WireError) -> Self {
        match e {
            WireError::MethodNotFound { plugin, method } => Self::MethodNotFound { plugin, method },
            WireError::InvalidParams { message } => Self::InvalidParams(message),
            WireError::Failed { message } => Self::Failed(message),
            WireError::Panicked { message } => Self::Panicked { message },
            WireError::Host {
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
    use super::PluginError;
    use serde_json::json;

    #[test]
    fn every_plugin_error_roundtrips_through_json_with_a_kind() {
        let errors = [
            PluginError::MethodNotFound {
                plugin: "acme.demo".into(),
                method: "demo.x".into(),
            },
            PluginError::InvalidParams("name".into()),
            PluginError::Failed("no".into()),
            PluginError::Panicked {
                message: "boom".into(),
            },
            PluginError::Host {
                code: -32020,
                message: "denied".into(),
                data: json!({"suggestions": ["grant"]}),
            },
        ];
        let kinds = [
            "method_not_found",
            "invalid_params",
            "failed",
            "panicked",
            "host",
        ];
        for (error, kind) in errors.into_iter().zip(kinds) {
            let value = serde_json::to_value(&error).unwrap();
            assert_eq!(value["kind"], kind, "{value}");
            assert_eq!(serde_json::from_value::<PluginError>(value).unwrap(), error);
        }
        let panicked: PluginError =
            serde_json::from_value(json!({"kind": "panicked", "message": "m"})).unwrap();
        assert_eq!(
            panicked,
            PluginError::Panicked {
                message: "m".into()
            }
        );
    }
}
