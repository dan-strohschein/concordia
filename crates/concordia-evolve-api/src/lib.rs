//! Evolve's extension-point API (M6 6.2b, ADR-0140): the [`Plugin`] trait, the [`Registrar`]
//! that builds a [`PluginDesc`], the method dispatch table and the [`HostApi`] seam the hosts
//! implement. Plugins link only this crate; it holds no engine types.

mod desc;
mod error;
mod host;
mod id;
mod import;
mod names;
mod registrar;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use concordia_reflect::TypeDesc;
pub use concordia_script_protocol::{ModuleDesc, Phase, ProcessorDesc};
pub use desc::{GenDesc, ImporterDesc, MethodDecl, MethodDesc, PluginDesc, StudioFile};
pub use error::{PluginError, RegisterError};
pub use host::{HostApi, MethodHandler};
pub use id::{IdError, MAX_ID_LEN, PluginId};
pub use import::{ImportedArtifact, ImportedAsset};
pub use registrar::Registrar;

/// The Evolve API version plugins build against; manifests require it as a semver range.
pub const EVOLVE_API_VERSION: semver::Version = semver::Version::new(0, 1, 0);

/// The backlog row that deferred editor panels and render passes (decision D1, ADR-0140).
pub const RESERVED_BACKLOG_ROW: &str = "Evolve editor panels and render passes";

/// What a plugin adds to the engine: it registers everything through the [`Registrar`].
pub trait Plugin: Send + Sync {
    /// Registers the plugin's components, systems, methods and other extension points.
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError>;
}

/// Exports `$plugin` (a `Default` [`Plugin`]) as the static-link entry `fn plugin()`; the
/// native C exports follow 6.3's `ModuleV2` through [`__export_plugin_dylib_hook`], and on
/// `wasm32` with the `wasm` feature the `concordia:evolve/plugin` world's exports (`$plugin` is then
/// a `wasm::WasmPlugin`).
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        /// The plugin, for static linking (`ModuleSource::Linked`).
        pub fn plugin() -> ::std::boxed::Box<dyn $crate::Plugin> {
            ::std::boxed::Box::new(<$plugin as ::core::default::Default>::default())
        }
        $crate::__export_plugin_dylib_hook!($plugin);
        $crate::__export_plugin_wasm_hook!($plugin);
    };
}

/// The hook for a plugin's WASM exports: the `concordia:evolve/plugin` world on `wasm32` with
/// the `wasm` feature (M6 6.4).
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __export_plugin_wasm_hook {
    ($plugin:ty) => {
        $crate::__export_plugin_wasm!($plugin);
    };
}

/// The hook for a plugin's WASM exports; nothing off `wasm32` or without the `wasm` feature.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __export_plugin_wasm_hook {
    ($plugin:ty) => {};
}

/// The hook for a plugin's native dylib C exports (M6 6.3, `ModuleV2`); expands to nothing until
/// that ABI exists, so a dylib built today exports no plugin entry.
#[doc(hidden)]
#[macro_export]
macro_rules! __export_plugin_dylib_hook {
    ($plugin:ty) => {};
}
