//! Shape A host bindings: one world, every export required.
use wasmtime::Store;
use wasmtime::component::{Component, HasSelf, Linker};

use crate::common::State;

wasmtime::component::bindgen!({
    world: "concordia:evolve/plugin@0.1.0",
    path: ["../../../../wit/concordia-game", "../../wit/evolve-a"],
});


impl concordia::game::host::Host for State {
    fn log(&mut self, message: String) {
        self.logs.push(message);
    }
}
impl concordia::game::types::Host for State {}
impl concordia::evolve::types::Host for State {}
impl concordia::evolve::api::Host for State {
    fn api_invoke(&mut self, method: String, json: String) -> Result<String, String> {
        State::api_invoke(self, &method, &json)
    }
}

/// A loaded shape-A plugin.
pub struct Loaded(PluginPre<State>);

/// Links and pre-instantiates `component`; fails if any export is missing.
pub fn load(linker: &mut Linker<State>, component: &Component) -> wasmtime::Result<Loaded> {
    Plugin::add_to_linker::<State, HasSelf<State>>(linker, |s| s)?;
    Ok(Loaded(PluginPre::new(linker.instantiate_pre(component)?)?))
}

impl Loaded {
    /// Instantiates and calls `describe-plugin`.
    pub fn describe(&self, store: &mut Store<State>) -> wasmtime::Result<PluginDesc> {
        self.0.instantiate(&mut *store)?.call_describe_plugin(store)
    }

    /// Instantiates and calls a method.
    pub fn call_method(
        &self,
        store: &mut Store<State>,
        name: &str,
        json: &str,
    ) -> wasmtime::Result<Result<String, String>> {
        self.0
            .instantiate(&mut *store)?
            .call_call_method(store, name, json)
    }

    /// Instantiates and imports an asset.
    pub fn import_asset(
        &self,
        store: &mut Store<State>,
        path: &str,
        bytes: &[u8],
    ) -> wasmtime::Result<Result<String, String>> {
        self.0
            .instantiate(&mut *store)?
            .call_import_asset(store, path, bytes)
    }

    /// An instance that stays alive for repeated calls (benchmarks).
    pub fn instance(&self, store: &mut Store<State>) -> wasmtime::Result<Plugin> {
        self.0.instantiate(store)
    }
}
