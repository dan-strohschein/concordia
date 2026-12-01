//! Kernel hot reload (M11 11.11): the effects in play are checked again whenever their files
//! change. A good edit swaps in new kernels (a new kernel generation, which `vfx.triggers` turns
//! into a `VfxRuntime` generation bump on the next tick); a bad one keeps the last good kernels
//! running and keeps its diagnostics. Nothing here touches the GPU: the renderer compiles the
//! same kernels by key (a cache hit) when the generation moves.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use concordia_assets::{AssetDb, AssetRef};
use concordia_core::ddc::Ddc;
use concordia_core::id::AssetId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::check::{Compile, EffectCheck, check_effect};
use crate::codegen::{KernelCompiler, KernelStore, KernelTarget};
use crate::layout::AttributeLayout;
use crate::module_import::ModuleSources;
use crate::validate::{InterfaceEnv, VfxDiagnostic};

/// The kernel compiler `vfx.validate` and reloads compile with, and its target; injected by
/// whoever starts the module (the app, over the engine's cached shader compiler).
#[derive(Clone)]
pub struct VfxCompiler {
    /// The compiler (modules discarded: see [`crate::codegen::CheckOnly`]).
    pub compiler: Arc<dyn KernelCompiler<Module = ()>>,
    /// The device's kernel target.
    pub target: KernelTarget,
}

impl std::fmt::Debug for VfxCompiler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VfxCompiler")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// What the last check of an effect's files did.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ReloadOutcome {
    /// First built.
    loaded,
    /// Rebuilt after an edit; the new kernels run from the next tick.
    reloaded,
    /// The edit has problems; the last good kernels (if any) keep running.
    failed,
}

/// The kernels of one emitter: its layout and its generated kernels' keys
/// (`.concordia/ddc/sparx-kernels/<key>.slang`).
#[derive(Debug, Clone, PartialEq)]
pub struct EmitterKernels {
    /// The attribute layout (a change resets the emitter's pool).
    pub layout: AttributeLayout,
    /// The Spawn kernel's key.
    pub spawn: String,
    /// The Update kernel's key.
    pub update: String,
}

/// One effect's reload state.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectStatus {
    /// The effect's project-relative path.
    pub path: String,
    /// The kernel generation: 0 before the first good build, then one more per good build.
    pub generation: u32,
    /// The last good kernels, by emitter.
    pub kernels: BTreeMap<String, EmitterKernels>,
    /// What the last check did.
    pub outcome: ReloadOutcome,
    /// The last check's problems (empty unless it failed).
    pub diagnostics: Vec<VfxDiagnostic>,
    /// Emitters whose layout the last good reload changed (their pools restart empty).
    pub pool_reset: Vec<String>,
    /// The source key the last check saw.
    source_key: Option<String>,
}

/// What reloads and `vfx.triggers` share: every effect's kernel generation (reloads write it,
/// triggers turn a move into a `VfxRuntime` generation bump) and the effects in play (triggers
/// write them each tick, reloads check them).
#[derive(Debug, Clone, Default)]
pub struct KernelGenerations(Arc<Mutex<Shared>>);

#[derive(Debug, Default)]
struct Shared {
    generations: BTreeMap<AssetRef, u32>,
    in_play: BTreeSet<AssetRef>,
}

impl KernelGenerations {
    /// `effect`'s kernel generation (0: never built).
    pub fn get(&self, effect: &AssetRef) -> u32 {
        self.lock().generations.get(effect).copied().unwrap_or(0)
    }

    /// The effects the play world's `VfxEffect` components played on the last tick.
    pub fn in_play(&self) -> BTreeSet<AssetRef> {
        self.lock().in_play.clone()
    }

    pub(crate) fn set_in_play(&self, effects: BTreeSet<AssetRef>) {
        self.lock().in_play = effects;
    }

    fn set(&self, effect: &AssetRef, generation: u32) {
        self.lock().generations.insert(effect.clone(), generation);
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Every effect seen in play, with its kernels and last reload.
#[derive(Debug, Default)]
pub struct Reloads {
    effects: BTreeMap<AssetRef, EffectStatus>,
    generations: KernelGenerations,
    revision: Option<u64>,
}

/// What [`Reloads::sync`] needs from the engine.
pub struct SyncInputs<'a> {
    /// The project root.
    pub root: &'a Path,
    /// The data interfaces the engine provides.
    pub interfaces: &'a InterfaceEnv,
    /// The kernel compiler, if one was injected.
    pub compiler: Option<&'a VfxCompiler>,
}

impl Reloads {
    /// The generations `vfx.triggers` reads.
    pub fn generations(&self) -> KernelGenerations {
        self.generations.clone()
    }

    /// `effect`'s state, once it has been seen in play.
    pub fn effect(&self, effect: &AssetRef) -> Option<&EffectStatus> {
        self.effects.get(effect)
    }

    /// Every effect seen, by reference.
    pub fn effects(&self) -> &BTreeMap<AssetRef, EffectStatus> {
        &self.effects
    }

    /// Checks `effects` (and every effect seen before) whose files changed since their last
    /// check, or that are new; does nothing while the database's revision hasn't moved and no
    /// effect is new. Returns the effects checked.
    pub fn sync(
        &mut self,
        effects: &BTreeSet<AssetRef>,
        db: &mut AssetDb,
        inputs: &SyncInputs<'_>,
    ) -> Vec<AssetRef> {
        let fresh = effects.iter().any(|e| !self.effects.contains_key(e));
        if !fresh && self.revision == Some(db.revision()) {
            return Vec::new();
        }
        let all: BTreeSet<AssetRef> = effects.iter().chain(self.effects.keys()).cloned().collect();
        let mut checked = Vec::new();
        for effect in all {
            if self.check(&effect, db, inputs) {
                checked.push(effect);
            }
        }
        self.revision = Some(db.revision());
        checked
    }

    /// Checks one effect if its source key moved; whether it did.
    fn check(&mut self, effect: &AssetRef, db: &mut AssetDb, inputs: &SyncInputs<'_>) -> bool {
        let AssetRef::Asset { id, .. } = effect else {
            return false;
        };
        let key = db.source_key(*id).ok().map(|k| k.to_string());
        let path = db
            .path_of(*id)
            .map(|p| p.display().to_string().replace('\\', "/"));
        let before = self.effects.get(effect);
        if before.is_some_and(|s| s.source_key.is_some() && s.source_key == key) {
            return false;
        }
        let Some(path) = path else {
            let status = self.status(effect, String::new());
            status.source_key = key;
            fail(effect, status, vec![missing(effect)]);
            return true;
        };
        let check = check_source(*id, &path, db, inputs);
        let status = self.status(effect, path.clone());
        status.source_key = key;
        match good_kernels(&check, inputs.compiler.is_some()) {
            Some(kernels) => {
                swap(effect, status, kernels);
                self.generations
                    .set(effect, status_generation(&self.effects, effect));
                if let Err(e) = db.import(Path::new(&path)) {
                    tracing::warn!(target: "concordia::vfx", effect = %effect, error = %e, "the reloaded effect's asset failed to import");
                }
            }
            None => fail(effect, status, check.diagnostics),
        }
        true
    }

    fn status(&mut self, effect: &AssetRef, path: String) -> &mut EffectStatus {
        let status = self
            .effects
            .entry(effect.clone())
            .or_insert_with(|| EffectStatus {
                path: path.clone(),
                generation: 0,
                kernels: BTreeMap::new(),
                outcome: ReloadOutcome::failed,
                diagnostics: Vec::new(),
                pool_reset: Vec::new(),
                source_key: None,
            });
        if !path.is_empty() {
            status.path = path;
        }
        status
    }
}

fn status_generation(effects: &BTreeMap<AssetRef, EffectStatus>, effect: &AssetRef) -> u32 {
    effects.get(effect).map_or(0, |s| s.generation)
}

/// Checks the effect's files as they are now, compiling when a compiler was injected.
fn check_source(id: AssetId, path: &str, db: &AssetDb, inputs: &SyncInputs<'_>) -> EffectCheck<()> {
    let text = match std::fs::read_to_string(inputs.root.join(path)) {
        Ok(text) => text,
        Err(e) => {
            let effect = AssetRef::Asset { id, sub: None };
            let mut d = missing(&effect);
            d.message = format!("{path}: {e}");
            return EffectCheck {
                effect: None,
                diagnostics: vec![d],
                emitters: Vec::new(),
                compiled: false,
            };
        }
    };
    let modules = ModuleSources {
        root: inputs.root,
        db,
    };
    let store = KernelStore::in_ddc(&Ddc::new(inputs.root.join(".concordia/ddc")));
    let compile = inputs.compiler.map(|c| Compile {
        compiler: c.compiler.as_ref(),
        target: c.target,
        store: &store,
    });
    check_effect(path, &text, &modules, inputs.interfaces, compile.as_ref())
}

/// Every emitter's kernels, if the check found no problem.
fn good_kernels(
    check: &EffectCheck<()>,
    compiled: bool,
) -> Option<BTreeMap<String, EmitterKernels>> {
    if !check.ok() {
        return None;
    }
    check
        .emitters
        .iter()
        .map(|e| {
            let (layout, kernels) = (e.layout.clone()?, e.kernels.as_ref()?);
            if compiled && e.compiled.is_none() {
                return None;
            }
            Some((
                e.name.clone(),
                EmitterKernels {
                    layout,
                    spawn: kernels.spawn.key.clone(),
                    update: kernels.update.key.clone(),
                },
            ))
        })
        .collect()
}

/// A good build replaces the kernels and bumps the generation.
fn swap(effect: &AssetRef, status: &mut EffectStatus, kernels: BTreeMap<String, EmitterKernels>) {
    let first = status.generation == 0;
    status.pool_reset = kernels
        .iter()
        .filter(|(name, k)| {
            status
                .kernels
                .get(*name)
                .is_some_and(|old| old.layout != k.layout)
        })
        .map(|(name, _)| name.clone())
        .collect();
    status.kernels = kernels;
    status.generation += 1;
    status.diagnostics.clear();
    status.outcome = match first {
        true => ReloadOutcome::loaded,
        false => ReloadOutcome::reloaded,
    };
    match first {
        true => {
            tracing::info!(target: "concordia::vfx", effect = %effect, path = %status.path, generation = status.generation, "effect kernels loaded")
        }
        false => {
            tracing::info!(target: "concordia::vfx", effect = %effect, path = %status.path, generation = status.generation, pool_reset = ?status.pool_reset, "effect reloaded")
        }
    }
}

/// A bad build keeps the last good kernels and the diagnostics.
fn fail(effect: &AssetRef, status: &mut EffectStatus, diagnostics: Vec<VfxDiagnostic>) {
    let first = diagnostics
        .first()
        .map(|d| d.message.clone())
        .unwrap_or_default();
    tracing::warn!(target: "concordia::vfx", effect = %effect, path = %status.path, problems = diagnostics.len(), first = %first, generation = status.generation, "effect reload failed; the last good kernels keep running");
    status.outcome = ReloadOutcome::failed;
    status.diagnostics = diagnostics;
    status.pool_reset.clear();
}

fn missing(effect: &AssetRef) -> VfxDiagnostic {
    VfxDiagnostic::schema("", format!("{effect} is not an imported effect"))
}
