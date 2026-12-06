//! Shared host state: the engine, WASI and the gated `api-invoke`.
use std::sync::Arc;

use concordia_script_wasm::{WasmConfig, engine_config};
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::policy::Gate;

/// A store's data: closed WASI, the plugin's name and its gate.
pub struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    pub plugin: Arc<str>,
    pub gate: Arc<Gate>,
    pub logs: Vec<String>,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl State {
    /// The gated Engine API call (the dispatcher is a stub: the spike measures the gate).
    pub fn api_invoke(&mut self, method: &str, _json: &str) -> Result<String, String> {
        self.gate.check(&self.plugin, method)?;
        Ok("{}".to_owned())
    }
}

/// The engine with the M2 determinism settings (reused from `concordia-script-wasm`).
pub fn engine() -> Engine {
    Engine::new(&engine_config(&WasmConfig::default())).expect("engine")
}

/// A linker with closed WASI.
pub fn linker(engine: &Engine) -> Linker<State> {
    let mut l = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut l).expect("wasi");
    l
}

/// A fresh, fuelled store for `plugin` under `gate`.
pub fn store(engine: &Engine, plugin: &Arc<str>, gate: &Arc<Gate>, fuel: u64) -> Store<State> {
    let state = State {
        wasi: WasiCtx::builder().build(),
        table: ResourceTable::new(),
        plugin: Arc::clone(plugin),
        gate: Arc::clone(gate),
        logs: Vec::new(),
    };
    let mut s = Store::new(engine, state);
    s.set_fuel(fuel).expect("fuel");
    s
}

/// Compiles a component.
pub fn compile(engine: &Engine, wasm: &[u8]) -> wasmtime::Result<Component> {
    Component::new(engine, wasm)
}
