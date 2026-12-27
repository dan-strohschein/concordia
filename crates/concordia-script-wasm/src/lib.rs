//! The WASM script backend (ADR-0062): gameplay modules as WebAssembly components of the WIT
//! world `concordia:game/gameplay`, on Wasmtime; and Evolve's WASM plugins, components of the world
//! `concordia:evolve/plugin` (M6 6.4), on the same engine.
//!
//! - **Ahead of time:** components are compiled once and cached in the DDC, keyed by the wasm
//!   hash, the Wasmtime version and the engine's compatibility hash; nothing is compiled or
//!   interpreted while the game runs.
//! - **Packaged games** load components the packager precompiled ([`PrecompiledWasm`]) and compile
//!   nothing (M19 19.5).
//! - **Deterministic:** Cranelift with NaN canonicalization, no threads, deterministic relaxed
//!   SIMD, fuel per run (no epochs), a memory cap, and WASI virtualized to the simulation.
//! - **Stateless:** every run instantiates a fresh instance from a pre-linked `InstancePre`
//!   (pooling allocator), so guest statics never outlive a run.

mod assets;
mod backend;
mod config;
mod convert;
mod edits;
mod plugin;
mod precompiled;
mod queries;
mod save;
mod wasi;

/// Host bindings of the WIT world `concordia:game/gameplay`.
#[allow(missing_docs, clippy::all)]
mod bindings {
    wasmtime::component::bindgen!({ world: "gameplay", path: "../../wit/concordia-game" });
}

pub use backend::{WASMTIME_VERSION, WasmBackend, WasmModule, engine_config};
pub use config::{Fuel, WasmConfig};
pub use plugin::{
    EVOLVE_WORLD, OUT_OF_FUEL, PluginComponent, PluginConfig, WasmPluginHost, WorldError,
    WorldMatch, WorldVersion, imported_world,
};
pub use precompiled::PrecompiledWasm;
pub use wasi::sim_nanos;
