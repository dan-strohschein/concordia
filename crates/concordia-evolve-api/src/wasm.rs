//! The WASM guest SDK (M6 6.4, ADR-0144): what a WASM plugin adds beyond [`Plugin::register`].
//! On `wasm32`, [`export_plugin!`](crate::export_plugin) binds it to the world
//! `concordia:evolve/plugin`; every extension point an author doesn't write answers
//! `unsupported: this plugin does not provide <export>`.

use serde_json::Value;

pub use concordia_script_guest::{RunCtx, SimRng, describe_type, processor};

use crate::{ImportedAsset, Plugin, PluginError};

/// Where a source file to import comes from.
#[derive(Debug, Clone, Copy)]
pub struct ImportSource<'a> {
    /// Project-relative source path.
    pub path: &'a str,
    /// Source bytes.
    pub bytes: &'a [u8],
    /// Settings from the sidecar.
    pub settings: &'a Value,
}

/// A WASM plugin: its registration ([`Plugin`]) plus the bodies WASM runs. Every method has an
/// `unsupported` default, so an author writes only what the plugin provides.
pub trait WasmPlugin: Plugin + Default {
    /// Runs system `processor` once for this tick (as a gameplay module's `run`).
    fn run(&self, processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let _ = (processor, ctx);
        Err(PluginError::unsupported("run").to_string())
    }

    /// Imports one source file with importer `importer`.
    fn import_asset(
        &self,
        importer: &str,
        source: ImportSource<'_>,
    ) -> Result<ImportedAsset, PluginError> {
        let _ = (importer, source);
        Err(PluginError::unsupported("import-asset"))
    }

    /// Generates one file with gen provider `provider`; the same request and seed must give the
    /// same bytes.
    fn generate(&self, provider: &str, request: &Value, seed: u64) -> Result<Vec<u8>, PluginError> {
        let _ = (provider, request, seed);
        Err(PluginError::unsupported("generate"))
    }
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod guest;
