//! The `concordia:evolve/plugin` exports on `wasm32` (used by [`export_plugin!`](crate::export_plugin)).

use std::marker::PhantomData;

use concordia_script_guest::{Module, ModuleDesc};
use serde_json::Value;

use super::{ImportSource, RunCtx, WasmPlugin};
use crate::{HostApi, ImportedAsset, PluginError, PluginId, Registrar};

/// Guest bindings of `concordia:evolve/plugin@0.1.0`; `concordia:game` is the gameplay SDK's.
#[allow(missing_docs, clippy::all)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "concordia:evolve/plugin@0.1.0",
        path: ["../../wit/concordia-game", "../../wit/concordia-evolve"],
        pub_export_macro: true,
        default_bindings_module: "concordia_evolve_api::wasm::guest::bindings",
        with: {
            "concordia:game/host@0.1.0": concordia_script_guest::wasm::bindings::concordia::game::host,
            "concordia:game/types@0.1.0": concordia_script_guest::wasm::bindings::concordia::game::types,
        },
    });
}

/// `concordia:game`'s types, as the gameplay SDK binds them.
pub use concordia_script_guest::wasm::bindings::concordia::game::types as game;

use bindings::concordia::evolve::host;

/// The engine as a WASM plugin's method sees it: `api-invoke` and `log`.
struct GuestHost;

impl HostApi for GuestHost {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        let text = host::api_invoke(method, &params.to_string())
            .map_err(|e| PluginError::from_json(&e))?;
        serde_json::from_str(&text)
            .map_err(|e| PluginError::Failed(format!("{method} result: {e}")))
    }

    fn log(&mut self, message: &str) {
        concordia_script_guest::wasm::bindings::concordia::game::host::log(message);
    }
}

/// The plugin and its registration, under the id the host loaded it as.
fn load<P: WasmPlugin>() -> Result<(P, Registrar), PluginError> {
    let id = PluginId::new(&host::plugin_id()).map_err(|e| PluginError::Failed(e.to_string()))?;
    let plugin = P::default();
    let registrar = Registrar::load(id, &plugin).map_err(|e| PluginError::Failed(e.to_string()))?;
    Ok((plugin, registrar))
}

/// `describe-plugin`.
pub fn describe_plugin<P: WasmPlugin>() -> Result<String, String> {
    load::<P>()
        .map(|(_, r)| r.desc().to_json())
        .map_err(|e| e.to_json())
}

/// `call-method`.
pub fn call_method<P: WasmPlugin>(method: &str, params: &str) -> Result<String, String> {
    let (_, registrar) = load::<P>().map_err(|e| e.to_json())?;
    if registrar.desc().methods.is_empty() {
        return Err(PluginError::unsupported("call-method").to_json());
    }
    let params: Value = serde_json::from_str(params)
        .map_err(|e| PluginError::InvalidParams(e.to_string()).to_json())?;
    registrar
        .call(method, &params, &mut GuestHost)
        .map(|v| v.to_string())
        .map_err(|e| e.to_json())
}

/// `import-asset`.
pub fn import_asset<P: WasmPlugin>(
    importer: &str,
    path: &str,
    bytes: &[u8],
    settings: &str,
) -> Result<bindings::ImportOutput, String> {
    let settings: Value = serde_json::from_str(settings)
        .map_err(|e| PluginError::InvalidParams(format!("settings: {e}")).to_json())?;
    let source = ImportSource {
        path,
        bytes,
        settings: &settings,
    };
    P::default()
        .import_asset(importer, source)
        .map(import_output)
        .map_err(|e| e.to_json())
}

/// `generate`.
pub fn generate<P: WasmPlugin>(
    provider: &str,
    request: &str,
    seed: u64,
) -> Result<Vec<u8>, String> {
    let request: Value = serde_json::from_str(request)
        .map_err(|e| PluginError::InvalidParams(format!("request: {e}")).to_json())?;
    P::default()
        .generate(provider, &request, seed)
        .map_err(|e| e.to_json())
}

/// `run`, through the gameplay SDK's conversions.
pub fn run<P: WasmPlugin>(
    processor: &str,
    ctx: game::TickContext,
    batch: game::Batch,
) -> Result<game::RunOutput, String> {
    concordia_script_guest::wasm::run::<Systems<P>>(processor, ctx, batch)
}

fn import_output(asset: ImportedAsset) -> bindings::ImportOutput {
    bindings::ImportOutput {
        artifacts: asset
            .artifacts
            .into_iter()
            .map(|a| bindings::Artifact {
                path: a.path,
                kind: a.kind,
                bytes: a.bytes,
            })
            .collect(),
        notes: asset.notes,
    }
}

/// A plugin's systems as a gameplay [`Module`], so `run` reuses the SDK's batch handling.
struct Systems<P>(PhantomData<P>);

impl<P: WasmPlugin> Module for Systems<P> {
    fn describe() -> ModuleDesc {
        load::<P>()
            .map(|(_, r)| r.desc().module.clone())
            .unwrap_or_default()
    }

    fn run(processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        P::default().run(processor, ctx)
    }
}

/// Exports `$plugin` (a [`WasmPlugin`]) as the component's `concordia:evolve/plugin` world.
#[doc(hidden)]
#[macro_export]
macro_rules! __export_plugin_wasm {
    ($plugin:ty) => {
        const _: () = {
            use $crate::wasm::guest as __g;
            struct __ConcordiaPlugin;
            impl __g::bindings::Guest for __ConcordiaPlugin {
                fn describe_plugin()
                -> ::std::result::Result<::std::string::String, ::std::string::String> {
                    __g::describe_plugin::<$plugin>()
                }
                fn call_method(
                    method: ::std::string::String,
                    params: ::std::string::String,
                ) -> ::std::result::Result<::std::string::String, ::std::string::String> {
                    __g::call_method::<$plugin>(&method, &params)
                }
                fn import_asset(
                    importer: ::std::string::String,
                    path: ::std::string::String,
                    bytes: ::std::vec::Vec<u8>,
                    settings: ::std::string::String,
                ) -> ::std::result::Result<__g::bindings::ImportOutput, ::std::string::String>
                {
                    __g::import_asset::<$plugin>(&importer, &path, &bytes, &settings)
                }
                fn generate(
                    provider: ::std::string::String,
                    request: ::std::string::String,
                    seed: u64,
                ) -> ::std::result::Result<::std::vec::Vec<u8>, ::std::string::String> {
                    __g::generate::<$plugin>(&provider, &request, seed)
                }
                fn run(
                    processor: ::std::string::String,
                    ctx: __g::game::TickContext,
                    batch: __g::game::Batch,
                ) -> ::std::result::Result<__g::game::RunOutput, ::std::string::String> {
                    __g::run::<$plugin>(&processor, ctx, batch)
                }
            }
    __g::bindings::export!(__ConcordiaPlugin with_types_in __g::bindings);
        };
    };
}
