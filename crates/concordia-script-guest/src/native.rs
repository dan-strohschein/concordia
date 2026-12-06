//! The native binding: a [`Module`] as a C ABI entry (used by [`export_module!`](crate::export_module)).

use std::marker::PhantomData;

use concordia_script_abi::Entry;
use concordia_script_protocol::codec::Call;
use concordia_script_protocol::{ModuleDesc, RunOutput};

use crate::Module;

/// `M` as a native module entry.
pub struct Adapter<M>(PhantomData<M>);

impl<M: Module> Entry for Adapter<M> {
    fn describe() -> ModuleDesc {
        M::describe()
    }

    fn run(call: &Call, log: &mut dyn FnMut(&str)) -> Result<RunOutput, String> {
        crate::run_module::<M>(&call.processor, call.tick, &call.batch, log)
    }
}

/// `M` as a V2 entry with no methods: its description under `module`, so a script module can
/// also speak the V2 table (the conformance suite runs on it).
pub struct AdapterV2<M>(PhantomData<M>);

impl<M: Module> concordia_script_abi::EntryV2 for AdapterV2<M> {
    fn describe() -> Result<String, String> {
        let module = serde_json::to_value(M::describe()).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({ "module": module }).to_string())
    }

    fn run(call: &Call, log: &mut dyn FnMut(&str)) -> Result<RunOutput, String> {
        crate::run_module::<M>(&call.processor, call.tick, &call.batch, log)
    }

    fn call(
        method: &str,
        _params: &[u8],
        _host: &mut concordia_script_abi::guest::HostCalls<'_>,
    ) -> Result<Vec<u8>, Vec<u8>> {
        let error = serde_json::json!({
            "kind": "method_not_found",
            "plugin": M::describe().name,
            "method": method,
        });
        Err(error.to_string().into_bytes())
    }
}
