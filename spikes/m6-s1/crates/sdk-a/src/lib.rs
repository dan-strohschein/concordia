//! Shape A guest SDK: one world; every export a plugin leaves out answers "unsupported".
#![allow(missing_docs)]

/// Generated bindings of `concordia:evolve/plugin` (shape A).
#[allow(clippy::all)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "concordia:evolve/plugin@0.1.0",
        path: ["../../../../wit/concordia-game", "../../wit/evolve-a"],
        pub_export_macro: true,
        generate_all,
        default_bindings_module: "evolve_s1_sdk_a::bindings",
    });
}

pub use bindings::concordia::evolve::api::api_invoke;
pub use bindings::concordia::evolve::types::{MethodDesc, PluginDesc};
pub use bindings::concordia::game::host::log;
pub use bindings::concordia::game::types::{Batch, ProcessorDesc, RunOutput, TickContext};

/// The error every unwritten export returns.
pub fn unsupported(what: &str) -> String {
    format!("unsupported: this plugin does not provide `{what}`")
}

/// A plugin. Only `describe` is required.
pub trait Plugin {
    fn describe() -> PluginDesc;
    fn call_method(name: String, _json: String) -> Result<String, String> {
        Err(unsupported(&format!("method {name}")))
    }
    fn import_asset(_path: String, _bytes: Vec<u8>) -> Result<String, String> {
        Err(unsupported("import-asset"))
    }
    fn generate(_provider: String, _request: String) -> Result<Vec<u8>, String> {
        Err(unsupported("generate"))
    }
    fn run(_processor: String, _ctx: TickContext, _batch: Batch) -> Result<RunOutput, String> {
        Err(unsupported("run"))
    }
}

/// Exports `$plugin` (a [`Plugin`]) as the component's `concordia:evolve/plugin` world.
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        const _: () = {
            use $crate::bindings as b;
            struct __Guest;
            impl b::Guest for __Guest {
                fn describe_plugin() -> $crate::PluginDesc {
                    <$plugin as $crate::Plugin>::describe()
                }
                fn call_method(name: String, json: String) -> Result<String, String> {
                    <$plugin as $crate::Plugin>::call_method(name, json)
                }
                fn import_asset(path: String, bytes: Vec<u8>) -> Result<String, String> {
                    <$plugin as $crate::Plugin>::import_asset(path, bytes)
                }
                fn generate(provider: String, request: String) -> Result<Vec<u8>, String> {
                    <$plugin as $crate::Plugin>::generate(provider, request)
                }
                fn run(
                    processor: String,
                    ctx: $crate::TickContext,
                    batch: $crate::Batch,
                ) -> Result<$crate::RunOutput, String> {
                    <$plugin as $crate::Plugin>::run(processor, ctx, batch)
                }
            }
    b::export!(__Guest with_types_in b);
        };
    };
}
