//! A loaded WASM plugin: its exports, each called in a fresh, fuelled, sandboxed instance.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_evolve::Policy;
use concordia_evolve_api::{
    HostApi, ImportedArtifact, ImportedAsset, PluginDesc, PluginError, PluginId,
};
use concordia_script::{
    Batch, ModuleDesc, ModuleStats, RunReport, ScriptFault, ScriptModule, TickContext,
};
use semver::Version;
use serde_json::Value;
use wasmtime::{Engine, Store, Trap};

use super::state::PluginState;
use super::v0_1;
use crate::wasi::{Preopen, RunWasi};
use crate::{WasmConfig, convert};

/// The fixed message of a call that ran out of fuel (deterministic: no backtrace).
pub const OUT_OF_FUEL: &str = "out of fuel: the plugin call used its whole fuel budget";

/// The pre-linked component, by the world version it was built against.
pub(crate) enum Pre {
    /// `concordia:evolve@0.1`.
    V0_1(v0_1::PluginPre<PluginState>),
}

/// A loaded WASM plugin (`concordia:evolve/plugin`), sandboxed by its [`Policy`].
pub struct PluginComponent {
    engine: Engine,
    pre: Pre,
    config: WasmConfig,
    world: Version,
    policy: Arc<Policy>,
    preopens: Vec<Preopen>,
    desc: PluginDesc,
    calls_in: AtomicU64,
    calls_out: Arc<AtomicU64>,
}

impl std::fmt::Debug for PluginComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginComponent")
            .field("id", self.policy.plugin())
            .field("world", &self.world)
            .finish_non_exhaustive()
    }
}

/// What a loaded component needs besides its pre-linked instance.
pub(crate) struct Parts {
    pub(crate) engine: Engine,
    pub(crate) pre: Pre,
    pub(crate) config: WasmConfig,
    pub(crate) world: Version,
    pub(crate) policy: Arc<Policy>,
    pub(crate) preopens: Vec<Preopen>,
}

impl PluginComponent {
    /// Builds the component, then describes it once (the id must be the one it was loaded as).
    pub(crate) fn new(parts: Parts) -> Result<Self, PluginError> {
        let desc = PluginDesc::new(parts.policy.plugin().clone());
        let mut plugin = Self {
            engine: parts.engine,
            pre: parts.pre,
            config: parts.config,
            world: parts.world,
            policy: parts.policy,
            preopens: parts.preopens,
            desc,
            calls_in: AtomicU64::new(0),
            calls_out: Arc::new(AtomicU64::new(0)),
        };
        plugin.desc = plugin.describe_plugin()?;
        Ok(plugin)
    }

    /// The plugin id it was loaded as.
    pub fn id(&self) -> &PluginId {
        self.policy.plugin()
    }

    /// The `concordia:evolve` world version it was built against.
    pub fn world(&self) -> &Version {
        &self.world
    }

    /// What it registered (checked at load).
    pub fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    /// Calls `describe-plugin` and validates the result.
    pub fn describe_plugin(&self) -> Result<PluginDesc, PluginError> {
        let json = self.call(None, 0, 0, |p, s| match p {
            Pre::V0_1(pre) => pre.instantiate(&mut *s)?.call_describe_plugin(s),
        })?;
        let desc = PluginDesc::from_json(&json).map_err(|e| PluginError::Failed(e.to_string()))?;
        if &desc.id != self.id() {
            return Err(PluginError::Failed(format!(
                "the plugin describes itself as {}, but was loaded as {}",
                desc.id,
                self.id()
            )));
        }
        Ok(desc)
    }

    /// Calls the plugin's Engine API method `method`; its `api-invoke` calls reach `host`, gated
    /// by the plugin's grants.
    pub fn call_method(
        &self,
        method: &str,
        params: &Value,
        host: &mut dyn HostApi,
    ) -> Result<Value, PluginError> {
        let params = params.to_string();
        let text = self.call(Some(host), 0, 0, |p, s| match p {
            Pre::V0_1(pre) => pre
                .instantiate(&mut *s)?
                .call_call_method(s, method, &params),
        })?;
        serde_json::from_str(&text)
            .map_err(|e| PluginError::Failed(format!("{method} result: {e}")))
    }

    /// Imports one file with the plugin's importer `importer` (needs `assets.import`).
    pub fn import_asset(
        &self,
        importer: &str,
        path: &str,
        bytes: &[u8],
        settings: &Value,
    ) -> Result<ImportedAsset, PluginError> {
        self.policy.check_importer(importer)?;
        let settings = settings.to_string();
        let out = self.call(None, 0, 0, |p, s| match p {
            Pre::V0_1(pre) => pre
                .instantiate(&mut *s)?
                .call_import_asset(s, importer, path, bytes, &settings),
        })?;
        Ok(ImportedAsset {
            artifacts: out
                .artifacts
                .into_iter()
                .map(|a| ImportedArtifact {
                    path: a.path,
                    kind: a.kind,
                    bytes: a.bytes,
                })
                .collect(),
            notes: out.notes,
        })
    }

    /// Generates one file with the plugin's gen provider `provider`; WASI randomness is `seed`'s.
    pub fn generate(
        &self,
        provider: &str,
        request: &Value,
        seed: u64,
    ) -> Result<Vec<u8>, PluginError> {
        let request = request.to_string();
        self.call(None, seed, 0, |p, s| match p {
            Pre::V0_1(pre) => pre
                .instantiate(&mut *s)?
                .call_generate(s, provider, &request, seed),
        })
    }

    /// One fresh, fuelled store for a call at `seed` over `rows` rows.
    fn store(&self, time: f64, seed: u64, rows: usize) -> Result<Store<PluginState>, String> {
        let wasi = RunWasi::sandboxed(time, seed, &self.preopens)?;
        let state = PluginState::new(wasi, Arc::clone(&self.policy), Arc::clone(&self.calls_out));
        let mut store = Store::new(&self.engine, state);
        if let Some(fuel) = self.config.fuel {
            store
                .set_fuel(fuel.budget(rows))
                .map_err(|e| format!("fuel: {e}"))?;
        }
        Ok(store)
    }

    /// Runs one export in a fresh store, with `host` reachable while it runs; the export's own
    /// error arrives as a JSON `PluginError`.
    fn call<T>(
        &self,
        host: Option<&mut dyn HostApi>,
        seed: u64,
        rows: usize,
        export: impl FnOnce(&Pre, &mut Store<PluginState>) -> wasmtime::Result<Result<T, String>>,
    ) -> Result<T, PluginError> {
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        let mut store = self.store(0.0, seed, rows).map_err(PluginError::Failed)?;
        let called = match host {
            Some(host) => {
                // SAFETY: the slot is cleared right after the export returns, while `host` is
                // still borrowed, and the store never leaves this function.
                unsafe { store.data_mut().host.set(host) };
                let called = export(&self.pre, &mut store);
                store.data_mut().host.clear();
                called
            }
            None => export(&self.pre, &mut store),
        };
        match called {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(json)) => Err(PluginError::from_json(&json)),
            Err(e) => Err(PluginError::Failed(trap_message(&e))),
        }
    }
}

/// A failed call's message: the trap kind, never a backtrace.
fn trap_message(error: &wasmtime::Error) -> String {
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => OUT_OF_FUEL.to_owned(),
        Some(trap) => format!("trap: {trap}"),
        None => error.to_string(),
    }
}

/// The plugin's systems, on the script host like a gameplay module.
impl ScriptModule for PluginComponent {
    fn describe(&self) -> Result<ModuleDesc, ScriptFault> {
        Ok(self.desc.module.clone())
    }

    fn run(&self, processor: &str, ctx: &TickContext, batch: &Batch) -> RunReport {
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        let rows = batch.ids.len() + batch.signals.iter().map(|s| s.targets.len()).sum::<usize>();
        let mut store = match self.store(ctx.time, ctx.seed, rows) {
            Ok(store) => store,
            Err(e) => {
                return RunReport {
                    result: Err(ScriptFault::Trap(e)),
                    logs: Vec::new(),
                    fuel: None,
                };
            }
        };
        let called = match &self.pre {
            Pre::V0_1(pre) => pre.instantiate(&mut store).and_then(|g| {
                g.call_run(
                    &mut store,
                    processor,
                    convert::tick(ctx),
                    &convert::batch(batch),
                )
            }),
        };
        let result = match called {
            Ok(Ok(output)) => {
                convert::run_output(output, Vec::new()).map_err(ScriptFault::Protocol)
            }
            Ok(Err(message)) => Err(ScriptFault::Returned(message)),
            Err(e) => Err(match e.downcast_ref::<Trap>() {
                Some(Trap::OutOfFuel) => ScriptFault::OutOfFuel(OUT_OF_FUEL.into()),
                _ => ScriptFault::Trap(trap_message(&e)),
            }),
        };
        let fuel = crate::config::used(&store, self.config.fuel, rows);
        let state = store.into_data();
        let mut logs = state.logs;
        logs.extend(state.wasi.lines());
        RunReport { result, logs, fuel }
    }

    fn stats(&self) -> ModuleStats {
        ModuleStats {
            calls_in: self.calls_in.load(Ordering::Relaxed),
            calls_out: self.calls_out.load(Ordering::Relaxed),
        }
    }
}
