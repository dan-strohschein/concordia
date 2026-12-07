//! One plugin call's store data: the sandboxed WASI context, the capability gate on
//! `api-invoke`, and the host the call may reach.

use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_evolve::{ApiAccess, Policy};
use concordia_evolve_api::{HostApi, PluginError};
use serde_json::Value;
use wasmtime::component::ResourceTable;
use wasmtime_wasi::{WasiCtxView, WasiView};

use super::v0_1;
use crate::wasi::RunWasi;

/// The host a method call may reach; set only while that call runs.
#[derive(Default)]
pub(crate) struct HostSlot(Option<NonNull<dyn HostApi>>);

// SAFETY: the slot holds a pointer only during one synchronous export call on the calling
// thread (see `set`), and the store that owns it never leaves `PluginComponent::call`, so the
// host is never reached from another thread. Wasmtime asks for `Send` store data regardless.
unsafe impl Send for HostSlot {}

impl HostSlot {
    /// Makes `host` reachable from the guest's imports until [`HostSlot::clear`].
    ///
    /// # Safety
    /// The caller clears the slot before `host`'s borrow ends, and the guest runs only in between.
    pub(crate) unsafe fn set(&mut self, host: &mut dyn HostApi) {
        let ptr: NonNull<dyn HostApi + '_> = NonNull::from(host);
        // SAFETY: only the trait object's lifetime bound is erased (same layout); the caller's
        // contract keeps the pointer from being used after the borrow ends.
        let ptr = unsafe {
            std::mem::transmute::<NonNull<dyn HostApi + '_>, NonNull<dyn HostApi + 'static>>(ptr)
        };
        self.0 = Some(ptr);
    }

    /// Makes the host unreachable again.
    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    /// The host, while a method call runs.
    fn get(&mut self) -> Option<&mut dyn HostApi> {
        // SAFETY: `set`'s contract: the pointer is live and uniquely borrowed by this call until
        // `clear`, and `&mut self` keeps this the only use at a time.
        self.0.map(|p| unsafe { &mut *p.as_ptr() })
    }
}

/// One call's store data.
pub(crate) struct PluginState {
    pub(crate) wasi: RunWasi,
    pub(crate) table: ResourceTable,
    pub(crate) logs: Vec<String>,
    pub(crate) policy: Arc<Policy>,
    pub(crate) host: HostSlot,
    pub(crate) calls_out: Arc<AtomicU64>,
}

impl PluginState {
    /// Fresh store data under `policy`.
    pub(crate) fn new(wasi: RunWasi, policy: Arc<Policy>, calls_out: Arc<AtomicU64>) -> Self {
        Self {
            wasi,
            table: ResourceTable::new(),
            logs: Vec::new(),
            policy,
            host: HostSlot::default(),
            calls_out,
        }
    }

    /// The gated Engine API call: the policy first (no fuel is spent here; only pure queries
    /// pass on `api.read`), then the host, with mutating calls attributed to `plugin:<id>`.
    fn invoke(&mut self, method: &str, params: &str) -> Result<String, PluginError> {
        let actor = format!("plugin:{}", self.policy.plugin());
        let policy = Arc::clone(&self.policy);
        let host = self.host.get().ok_or_else(|| {
            PluginError::Failed(
                "api-invoke is available only to plugin methods; systems change the world \
                 through their run output"
                    .into(),
            )
        })?;
        let access = match host.is_pure_read(method) {
            true => ApiAccess::Read,
            false => ApiAccess::Effect,
        };
        policy.check_api(method, access)?;
        let mutates = host.mutates(method).unwrap_or(true);
        let params = attribute(params, mutates, &actor)?;
        host.invoke(method, params).map(|v| v.to_string())
    }
}

/// `params` as an object, with `actor` set to the plugin's for a mutating call and removed
/// otherwise, so a plugin can never act as anyone else.
fn attribute(params: &str, mutates: bool, actor: &str) -> Result<Value, PluginError> {
    let mut value: Value = serde_json::from_str(params)
        .map_err(|e| PluginError::InvalidParams(format!("api-invoke params: {e}")))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| PluginError::InvalidParams("api-invoke params must be an object".into()))?;
    if mutates {
        object.insert("actor".into(), Value::String(actor.to_owned()));
    } else {
        object.remove("actor");
    }
    Ok(value)
}

impl WasiView for PluginState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi.ctx,
            table: &mut self.table,
        }
    }
}

impl crate::bindings::concordia::game::host::Host for PluginState {
    fn log(&mut self, message: String) {
        self.calls_out.fetch_add(1, Ordering::Relaxed);
        match self.host.get() {
            Some(host) => host.log(&message),
            None => self.logs.push(message),
        }
    }
}

impl crate::bindings::concordia::game::types::Host for PluginState {}

impl v0_1::concordia::evolve::host::Host for PluginState {
    fn plugin_id(&mut self) -> String {
        self.calls_out.fetch_add(1, Ordering::Relaxed);
        self.policy.plugin().to_string()
    }

    fn api_invoke(&mut self, method: String, params: String) -> Result<String, String> {
        self.calls_out.fetch_add(1, Ordering::Relaxed);
        self.invoke(&method, &params).map_err(|e| e.to_json())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutating_calls_carry_the_plugin_actor_and_reads_none() {
        let spoofed = r#"{"actor":"human:dan","components":{}}"#;
        let mutating = attribute(spoofed, true, "plugin:acme.demo").unwrap();
        assert_eq!(mutating["actor"], "plugin:acme.demo");
        let read = attribute(spoofed, false, "plugin:acme.demo").unwrap();
        assert!(read.get("actor").is_none(), "{read}");
        assert!(attribute("[1]", true, "plugin:acme.demo").is_err());
    }
}
