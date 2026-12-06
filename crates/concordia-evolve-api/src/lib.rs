//! Evolve's extension-point API (M6 6.2b, ADR-0140): the [`Plugin`] trait, the [`Registrar`]
//! that builds a [`PluginDesc`], the method dispatch table and the [`HostApi`] seam the hosts
//! implement. Plugins link only this crate; it holds no engine types.

mod desc;
#[doc(hidden)]
pub mod dylib;
mod error;
mod host;
mod id;
mod names;
mod registrar;

pub use concordia_reflect::TypeDesc;
pub use concordia_script_guest::RunCtx;
pub use concordia_script_protocol::{ModuleDesc, Phase, ProcessorDesc};
pub use desc::{GenDesc, ImporterDesc, MethodDecl, MethodDesc, PluginDesc, StudioFile};
pub use error::{PluginError, RegisterError};
pub use host::{HostApi, MethodHandler};
pub use id::{IdError, MAX_ID_LEN, PluginId};
pub use registrar::Registrar;
pub use run::run_plugin;

mod run;

#[doc(hidden)]
pub use concordia_script_guest::abi as __abi;

/// The Evolve API version plugins build against; manifests require it as a semver range.
pub const EVOLVE_API_VERSION: semver::Version = semver::Version::new(0, 1, 0);

/// The backlog row that deferred editor panels and render passes (decision D1, ADR-0140).
pub const RESERVED_BACKLOG_ROW: &str = "Evolve editor panels and render passes";

/// What a plugin adds to the engine: it registers everything through the [`Registrar`], and
/// runs its systems' bodies.
pub trait Plugin: Send + Sync {
    /// Registers the plugin's components, systems, methods and other extension points.
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError>;

    /// Runs system `system` once for this tick (as a script `Module::run`; no state survives
    /// between runs). The default has no systems.
    fn run(&self, system: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let _ = ctx;
        Err(format!("this plugin has no system {system}"))
    }
}

/// Exports `$plugin` (a `Default` [`Plugin`]) as the static-link entry `fn plugin()`. With the
/// plugin's id, `export_plugin!(T, "vendor.name")` also emits `PLUGIN_ID` and, under the plugin
/// crate's own `dylib` feature, the native C exports (`concordia_module_v2`, M6 6.3).
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        /// The plugin, for static linking (`ModuleSource::Linked`).
        pub fn plugin() -> ::std::boxed::Box<dyn $crate::Plugin> {
            ::std::boxed::Box::new(<$plugin as ::core::default::Default>::default())
        }
        $crate::__export_plugin_dylib_hook!($plugin);
    };
    ($plugin:ty, $id:literal) => {
        /// The plugin, for static linking (`ModuleSource::Linked`).
        pub fn plugin() -> ::std::boxed::Box<dyn $crate::Plugin> {
            ::std::boxed::Box::new(<$plugin as ::core::default::Default>::default())
        }
        /// The plugin's id (its `evolve.toml`'s).
        pub const PLUGIN_ID: &str = $id;
        $crate::__export_plugin_dylib_hook!($plugin, $id);
    };
}

/// A plugin's native dylib C exports (M6 6.3, `ModuleV2`), under the plugin crate's `dylib`
/// feature. A dylib needs the plugin's id, so the one-argument form refuses that feature.
#[doc(hidden)]
#[macro_export]
macro_rules! __export_plugin_dylib_hook {
    ($plugin:ty) => {
        #[allow(unexpected_cfgs)]
        const _: () = {
            #[cfg(all(not(target_arch = "wasm32"), feature = "dylib"))]
            ::core::compile_error!(
                "a plugin dylib needs its id: export_plugin!(MyPlugin, \"vendor.name\")"
            );
        };
    };
    ($plugin:ty, $id:literal) => {
        #[allow(unexpected_cfgs)]
        const _: () = {
            #[cfg(all(not(target_arch = "wasm32"), feature = "dylib"))]
            const _: () = {
                struct __ConcordiaPlugin;
                impl $crate::dylib::Export for __ConcordiaPlugin {
                    type Plugin = $plugin;
                    const ID: &'static str = $id;
                }
                $crate::__abi::export_entry_v2!($crate::dylib::Adapter<__ConcordiaPlugin>);
            };
        };
    };
}
