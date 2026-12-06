//! The WASM plugin host (M6 6.4, ADR-0141, ADR-0144): components of the world
//! `concordia:evolve/plugin`, on the same engine, pool and DDC as gameplay modules, each call in a
//! fresh, fuelled instance whose only reach is its granted capabilities.

mod component;
mod sandbox;
mod state;
mod v0_1;
mod world;

use std::path::PathBuf;
use std::sync::Arc;

use concordia_evolve::Policy;
use concordia_script::ScriptError;
use wasmtime::component::{Component, HasSelf, Linker};

pub use component::{OUT_OF_FUEL, PluginComponent};
pub use world::{EVOLVE_WORLD, WorldError, WorldMatch, WorldVersion, imported_world};

use component::{Parts, Pre};
use state::PluginState;

use crate::WasmBackend;

/// How to load one plugin: its project, its grants and the world version the host speaks.
#[derive(Debug, Clone)]
pub struct PluginConfig {
    /// The project root its `fs.*` grants are relative to.
    pub root: PathBuf,
    /// Its grants (from `evolve.lock`).
    pub policy: Policy,
    /// The world version the host speaks (default [`EVOLVE_WORLD`]).
    pub world: WorldVersion,
}

impl PluginConfig {
    /// A plugin in project `root` under `policy`.
    pub fn new(root: impl Into<PathBuf>, policy: Policy) -> Self {
        Self {
            root: root.into(),
            policy,
            world: WorldVersion::default(),
        }
    }
}

impl WasmBackend {
    /// Loads a plugin component: checks its world version (current or N-1), links it with
    /// closed WASI plus its granted preopens and the gated host, and describes it once.
    pub fn load_plugin(
        &self,
        wasm: &[u8],
        config: PluginConfig,
    ) -> Result<Arc<PluginComponent>, ScriptError> {
        let _ = (wasm, &config);
        Err(ScriptError::Load("the WASM plugin host is not built yet (M6 6.4 red)".into()))
    }

    /// The pre-linked component, with the bindings of the world it was built against.
    fn link_plugin(&self, component: &Component, world: &semver::Version) -> Result<Pre, String> {
        let mut linker = Linker::<PluginState>::new(self.engine());
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("link wasi: {e}"))?;
        match (world.major, world.minor) {
            (0, 1) => {
                v0_1::Plugin::add_to_linker::<PluginState, HasSelf<PluginState>>(&mut linker, |s| s)
                    .map_err(|e| format!("link host: {e}"))?;
                let pre = linker
                    .instantiate_pre(component)
                    .and_then(v0_1::PluginPre::new)
                    .map_err(|e| format!("instantiate: {e:#}"))?;
                Ok(Pre::V0_1(pre))
            }
            _ => Err(format!("this host has no bindings for concordia:evolve@{world}")),
        }
    }
}

/// The world version `component` was built against, from its imports.
fn component_world(
    component: &Component,
    engine: &wasmtime::Engine,
) -> Result<semver::Version, ScriptError> {
    let ty = component.component_type();
    let names: Vec<String> = ty.imports(engine).map(|(name, _)| name.to_owned()).collect();
    imported_world(names.iter().map(String::as_str)).map_err(|e| ScriptError::Load(e.to_string()))
}
