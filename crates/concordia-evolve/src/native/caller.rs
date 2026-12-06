//! Calling a plugin's methods: through the V2 table (dylibs) or the `Registrar` (linked), with
//! the engine reached through a [`HostApi`]. Only JSON crosses.

use std::sync::{Arc, PoisonError, RwLock};

use concordia_evolve_api::{HostApi, PluginError, Registrar};
use concordia_script_native::{CallError, CallHost, NativeModule};
use serde_json::Value;

/// Calls a loaded plugin's methods.
pub trait PluginCaller: Send + Sync {
    /// Calls method `method` with `params` (an object); `host` reaches the engine.
    fn call(
        &self,
        method: &str,
        params: &Value,
        host: &mut dyn HostApi,
    ) -> Result<Value, PluginError>;
}

/// The current build's caller; a reload swaps it, so registered methods reach the new code.
pub(super) type CallerSlot = Arc<RwLock<Arc<dyn PluginCaller>>>;

/// The caller in `slot` now.
pub(super) fn current(slot: &CallerSlot) -> Arc<dyn PluginCaller> {
    Arc::clone(&slot.read().unwrap_or_else(PoisonError::into_inner))
}

impl PluginCaller for Registrar {
    fn call(
        &self,
        method: &str,
        params: &Value,
        host: &mut dyn HostApi,
    ) -> Result<Value, PluginError> {
        Registrar::call(self, method, params, host)
    }
}

/// A plugin library's V2 `call`.
pub(super) struct DylibCaller(pub(super) Arc<NativeModule>);

impl PluginCaller for DylibCaller {
    fn call(
        &self,
        method: &str,
        params: &Value,
        host: &mut dyn HostApi,
    ) -> Result<Value, PluginError> {
        let params = params.to_string();
        let mut bridge = Bridge { host };
        match self.0.call(method, params.as_bytes(), &mut bridge) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| PluginError::Failed(format!("{method}: unreadable result: {e}"))),
            Err(CallError::NoCall) => Err(PluginError::Failed(CallError::NoCall.to_string())),
            Err(CallError::Guest(bytes)) => Err(guest_error(&bytes)),
        }
    }
}

/// The guest's error JSON as a [`PluginError`] (a `panicked` kind included).
fn guest_error(bytes: &[u8]) -> PluginError {
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| PluginError::Failed(String::from_utf8_lossy(bytes).into_owned()))
}

/// [`CallHost`] (bytes) over a [`HostApi`] (values).
struct Bridge<'a> {
    host: &'a mut dyn HostApi,
}

impl CallHost for Bridge<'_> {
    fn invoke(&mut self, method: &str, params: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
        let error = |e: &PluginError| serde_json::to_vec(e).unwrap_or_default();
        let params: Value = serde_json::from_slice(params)
            .map_err(|e| error(&PluginError::InvalidParams(e.to_string())))?;
        match self.host.invoke(method, params) {
            Ok(value) => Ok(value.to_string().into_bytes()),
            Err(e) => Err(error(&e)),
        }
    }

    fn log(&mut self, line: &str) {
        self.host.log(line);
    }
}
