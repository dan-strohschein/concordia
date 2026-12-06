//! Shape B host bindings: a core world plus detected extension interfaces.
use wasmtime::Store;
use wasmtime::component::{Component, HasSelf, InstancePre, Linker};

use crate::common::State;

wasmtime::component::bindgen!({
    world: "concordia:evolve/all@0.1.0",
    path: ["../../../../wit/concordia-game", "../../wit/evolve-b"],
});

pub use concordia::evolve::types::PluginDesc;
use exports::concordia::evolve::{generator, importer, methods, plugin, processors};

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

/// A loaded shape-B plugin: the core plus whichever extensions it exports.
pub struct Loaded {
    pre: InstancePre<State>,
    plugin: plugin::GuestIndices,
    pub methods: Option<methods::GuestIndices>,
    pub importer: Option<importer::GuestIndices>,
    pub generator: Option<generator::GuestIndices>,
    pub processors: Option<processors::GuestIndices>,
}

/// Links and pre-instantiates `component`, detecting its extensions.
pub fn load(linker: &mut Linker<State>, component: &Component) -> wasmtime::Result<Loaded> {
    All::add_to_linker::<State, HasSelf<State>>(linker, |s| s)?;
    let pre = linker.instantiate_pre(component)?;
    Ok(Loaded {
        plugin: plugin::GuestIndices::new(&pre)?,
        methods: methods::GuestIndices::new(&pre).ok(),
        importer: importer::GuestIndices::new(&pre).ok(),
        generator: generator::GuestIndices::new(&pre).ok(),
        processors: processors::GuestIndices::new(&pre).ok(),
        pre,
    })
}

/// The error for an extension a plugin does not export.
fn absent(what: &str) -> wasmtime::Error {
    wasmtime::format_err!(
        "plugin does not export `concordia:evolve/{what}@0.1.0`; it declares no {what} extension"
    )
}

impl Loaded {
    /// The extensions found, by name.
    pub fn extensions(&self) -> Vec<&'static str> {
        [
            ("methods", self.methods.is_some()),
            ("importer", self.importer.is_some()),
            ("generator", self.generator.is_some()),
            ("processors", self.processors.is_some()),
        ]
        .into_iter()
        .filter_map(|(n, on)| on.then_some(n))
        .collect()
    }

    /// Instantiates and calls `describe-plugin`.
    pub fn describe(&self, store: &mut Store<State>) -> wasmtime::Result<PluginDesc> {
        let instance = self.pre.instantiate(&mut *store)?;
        self.plugin
            .load(&mut *store, &instance)?
            .call_describe_plugin(store)
    }

    /// Instantiates and calls a method.
    pub fn call_method(
        &self,
        store: &mut Store<State>,
        name: &str,
        json: &str,
    ) -> wasmtime::Result<Result<String, String>> {
        let idx = self.methods.as_ref().ok_or_else(|| absent("methods"))?;
        let instance = self.pre.instantiate(&mut *store)?;
        idx.load(&mut *store, &instance)?
            .call_call_method(store, name, json)
    }

    /// Instantiates and imports an asset.
    pub fn import_asset(
        &self,
        store: &mut Store<State>,
        path: &str,
        bytes: &[u8],
    ) -> wasmtime::Result<Result<String, String>> {
        let idx = self.importer.as_ref().ok_or_else(|| absent("importer"))?;
        let instance = self.pre.instantiate(&mut *store)?;
        idx.load(&mut *store, &instance)?
            .call_import_asset(store, path, bytes)
    }
}
