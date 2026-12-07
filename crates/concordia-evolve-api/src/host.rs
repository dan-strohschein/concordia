//! The host seam: what a plugin method may ask of the engine.

use serde_json::Value;

use crate::PluginError;

/// The engine as a plugin method sees it; the native (6.3) and WASM (6.4) hosts and the engine
/// integration (6.5b) implement it, gating each call by the plugin's grants and attributing it to
/// `plugin:<id>`.
pub trait HostApi {
    /// Calls Engine API `method` with `params`.
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError>;
    /// Logs one line from the plugin.
    fn log(&mut self, message: &str);
    /// Whether `method` mutates (from the engine's registry); `None` if unknown, which a gated
    /// host treats as mutating.
    fn mutates(&self, method: &str) -> Option<bool> {
        let _ = method;
        None
    }
    /// Whether `method` is a pure query (the engine's `Method::PURE`), which `api.read` covers;
    /// `false` if unknown, so a gated host asks for `api.mutate` (fail-closed).
    fn is_pure_read(&self, method: &str) -> bool {
        let _ = method;
        false
    }
}

/// A plugin method's body: params in, result out, with the host to call back into.
pub type MethodHandler =
    Box<dyn Fn(&Value, &mut dyn HostApi) -> Result<Value, PluginError> + Send + Sync>;
