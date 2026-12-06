//! The guest side of a plugin dylib (M6 6.3): a [`Plugin`] as a V2 native entry. Data crosses
//! as JSON only: the [`PluginDesc`](crate::PluginDesc), method params, results and
//! [`PluginError`]s; host calls go back through the host's callback table.

use std::marker::PhantomData;

use concordia_script_guest::abi::EntryV2;
use concordia_script_guest::abi::guest::HostCalls;
use concordia_script_protocol::RunOutput;
use concordia_script_protocol::codec::Call;
use serde_json::Value;

use crate::{HostApi, Plugin, PluginError, PluginId, Registrar};

/// What `export_plugin!(T, id)` exports: the plugin type and its id.
pub trait Export {
    /// The plugin (built fresh for every call: plugins keep no state).
    type Plugin: Plugin + Default;
    /// Its id.
    const ID: &'static str;
}

/// `E`'s plugin as a V2 entry.
pub struct Adapter<E>(PhantomData<E>);

/// The plugin registered under its id.
fn registrar<E: Export>() -> Result<Registrar, String> {
    let id = PluginId::new(E::ID).map_err(|e| e.to_string())?;
    Registrar::load(id, &E::Plugin::default()).map_err(|e| e.to_string())
}

/// An error as the JSON the host reads back.
fn error_json(error: &PluginError) -> Vec<u8> {
    serde_json::to_vec(error).unwrap_or_default()
}

impl<E: Export> EntryV2 for Adapter<E> {
    fn describe() -> Result<String, String> {
        Ok(registrar::<E>()?.desc().to_json())
    }

    fn run(call: &Call, log: &mut dyn FnMut(&str)) -> Result<RunOutput, String> {
        let plugin = E::Plugin::default();
        crate::run_plugin(&plugin, &call.processor, call.tick, &call.batch, log)
    }

    fn call(method: &str, params: &[u8], host: &mut HostCalls<'_>) -> Result<Vec<u8>, Vec<u8>> {
        let registrar = registrar::<E>().map_err(|e| error_json(&PluginError::Failed(e)))?;
        let params: Value = serde_json::from_slice(params)
            .map_err(|e| error_json(&PluginError::InvalidParams(e.to_string())))?;
        let mut guest = GuestHost { calls: host };
        let result = registrar.call(method, &params, &mut guest);
        result
            .map(|v| v.to_string().into_bytes())
            .map_err(|e| error_json(&e))
    }
}

/// [`HostApi`] over the host's callback table.
struct GuestHost<'a, 'b> {
    calls: &'a mut HostCalls<'b>,
}

impl HostApi for GuestHost<'_, '_> {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        match self.calls.invoke(method, params.to_string().as_bytes()) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| PluginError::Failed(format!("{method}: unreadable result: {e}"))),
            Err(bytes) => Err(serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                PluginError::Failed(String::from_utf8_lossy(&bytes).into_owned())
            })),
        }
    }

    fn log(&mut self, message: &str) {
        self.calls.log(message);
    }
}
