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

/// A plugin method call failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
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
