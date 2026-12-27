//! The in-process test backend: runs modules linked into the engine, natively: SDK module
//! types ([`TestBackend::link`]) or module values such as plugin objects
//! ([`TestBackend::link_value`]). A panic is treated like a WASM trap. Statics *do* survive
//! between runs here (2.6c's source check rejects them for native modules).

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_script_guest::{Module, run_module_in};
use concordia_script_protocol::{NoWorld, WorldQuery};

use crate::{
    Batch, ModuleDesc, ModuleSource, ModuleStats, RunReport, ScriptBackend, ScriptError,
    ScriptFault, ScriptModule, TickContext,
};

/// A module linked into the engine as a value (a plugin object, M6 6.3): describes itself and
/// runs processors, like an SDK `Module` but through `&self`.
pub trait LinkedModule: Send + Sync {
    /// Declares the module's types, traits and processors.
    fn describe(&self) -> Result<ModuleDesc, String>;
    /// Runs processor `processor` once on `batch`; log lines go to `log`.
    fn run(
        &self,
        processor: &str,
        tick: TickContext,
        batch: &Batch,
        log: &mut dyn FnMut(&str),
    ) -> Result<concordia_script_protocol::RunOutput, String>;

    /// [`run`](Self::run) with `world` answering world queries (M21 21.27); by default without.
    fn run_in(
        &self,
        processor: &str,
        tick: TickContext,
        batch: &Batch,
        log: &mut dyn FnMut(&str),
        world: &dyn WorldQuery,
    ) -> Result<concordia_script_protocol::RunOutput, String> {
        let _ = world;
        self.run(processor, tick, batch, log)
    }
}

type RunFn = fn(
    &str,
    TickContext,
    &Batch,
    &mut dyn FnMut(&str),
    &dyn WorldQuery,
) -> Result<concordia_script_protocol::RunOutput, String>;

/// An SDK module type's functions as a [`LinkedModule`].
struct TypeLinked {
    describe: fn() -> ModuleDesc,
    run: RunFn,
}

impl LinkedModule for TypeLinked {
    fn describe(&self) -> Result<ModuleDesc, String> {
        Ok((self.describe)())
    }

    fn run(
        &self,
        processor: &str,
        tick: TickContext,
        batch: &Batch,
        log: &mut dyn FnMut(&str),
    ) -> Result<concordia_script_protocol::RunOutput, String> {
        (self.run)(processor, tick, batch, log, &NoWorld)
    }

    fn run_in(
        &self,
        processor: &str,
        tick: TickContext,
        batch: &Batch,
        log: &mut dyn FnMut(&str),
        world: &dyn WorldQuery,
    ) -> Result<concordia_script_protocol::RunOutput, String> {
        (self.run)(processor, tick, batch, log, world)
    }
}

type Linked = Arc<dyn LinkedModule>;

/// SDK module `M` as a linked module value (a packaged game's native modules, M19 19.5).
pub fn linked_module<M: Module>() -> Arc<dyn LinkedModule> {
    Arc::new(TypeLinked {
        describe: M::describe,
        run: run_module_in::<M>,
    })
}

/// Loads modules linked into this process ([`ModuleSource::Linked`] by module name).
#[derive(Default, Clone)]
pub struct TestBackend {
    modules: BTreeMap<String, Linked>,
}

impl std::fmt::Debug for TestBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestBackend")
            .field("modules", &self.modules.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl TestBackend {
    /// A backend with no modules.
    pub fn new() -> Self {
        Self::default()
    }

    /// Links module `M` under the name its description gives.
    #[must_use]
    pub fn link<M: Module>(mut self) -> Self {
        self.modules
            .insert(M::describe().name, linked_module::<M>());
        self
    }

    /// Links `module` under `name` (a module value, e.g. a plugin object; M6 6.3).
    #[must_use]
    pub fn link_value(mut self, name: impl Into<String>, module: Arc<dyn LinkedModule>) -> Self {
        self.modules.insert(name.into(), module);
        self
    }
}

impl ScriptBackend for TestBackend {
    fn name(&self) -> &'static str {
        "test"
    }

    fn load(&self, source: &ModuleSource) -> Result<Arc<dyn ScriptModule>, ScriptError> {
        let ModuleSource::Linked(name) = source else {
            return Err(ScriptError::Unsupported {
                backend: self.name(),
                source_kind: format!("{source:?}"),
            });
        };
        let linked = Arc::clone(
            self.modules
                .get(name)
                .ok_or_else(|| ScriptError::UnknownModule(name.clone()))?,
        );
        Ok(Arc::new(TestModule {
            linked,
            calls_in: AtomicU64::new(0),
            calls_out: AtomicU64::new(0),
        }))
    }
}

struct TestModule {
    linked: Linked,
    calls_in: AtomicU64,
    calls_out: AtomicU64,
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_owned())
}

impl ScriptModule for TestModule {
    fn describe(&self) -> Result<ModuleDesc, ScriptFault> {
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        match std::panic::catch_unwind(AssertUnwindSafe(|| self.linked.describe())) {
            Ok(described) => described.map_err(ScriptFault::Returned),
            Err(p) => Err(ScriptFault::Trap(panic_message(p.as_ref()))),
        }
    }

    fn run(&self, processor: &str, ctx: &TickContext, batch: &Batch) -> RunReport {
        self.run_in(processor, ctx, batch, Arc::new(NoWorld))
    }

    fn run_in(
        &self,
        processor: &str,
        ctx: &TickContext,
        batch: &Batch,
        world: Arc<dyn WorldQuery>,
    ) -> RunReport {
        self.calls_in.fetch_add(1, Ordering::Relaxed);
        let mut logs = Vec::new();
        let mut sink = |line: &str| {
            self.calls_out.fetch_add(1, Ordering::Relaxed);
            logs.push(line.to_owned());
        };
        let linked = &self.linked;
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
            linked.run_in(processor, *ctx, batch, &mut sink, world.as_ref())
        }));
        let result = match outcome {
            Ok(Ok(out)) => Ok(out),
            Ok(Err(message)) => Err(ScriptFault::Returned(message)),
            Err(p) => Err(ScriptFault::Trap(panic_message(p.as_ref()))),
        };
        RunReport {
            result,
            logs,
            fuel: None,
        }
    }

    fn stats(&self) -> ModuleStats {
        ModuleStats {
            calls_in: self.calls_in.load(Ordering::Relaxed),
            calls_out: self.calls_out.load(Ordering::Relaxed),
        }
    }
}
