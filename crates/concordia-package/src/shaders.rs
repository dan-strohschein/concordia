//! Precompiled shaders in the pack (M19 19.2, ADR-0400 D3): the cook compiles every request the
//! game can make for the host's target into `shader/<digest>` entries, and a packaged game's
//! `PrecompiledCompiler` reads them back through the pack's [`ShaderStore`].

use std::path::PathBuf;
use std::sync::Arc;

use concordia_assets::{AssetDb, AssetKind, AssetRef};
use concordia_render::ClosureBudget;
use concordia_shaders::{
    CompileRequest, RequestKey, ShaderCompiler, ShaderRoots, ShaderStore, Target, module_bytes,
};

use crate::cook::{ContributeError, CookContributor, Reach};
use crate::error::MissingVariant;
use crate::pack::{Entries, PackSet};

/// Where precompiled shaders live in a pack.
pub const SHADER_PREFIX: &str = "shader/";

/// The pack entry holding the module `key` names.
pub fn shader_entry(key: &RequestKey) -> String {
    format!("{SHADER_PREFIX}{}", key.digest())
}

/// The pack's precompiled shaders: `shader/<digest>` entries (a corrupt one is a miss, logged).
impl ShaderStore for PackSet {
    fn get(&self, key: &RequestKey) -> Option<Vec<u8>> {
        let name = shader_entry(key);
        self.get(&name)
            .inspect_err(|e| tracing::error!(target: "concordia::package", entry = %name, error = %e, "unreadable shader entry"))
            .ok()
            .flatten()
    }
}

/// The cook's shader contributor: every request [`concordia_runtime::shader_requests`] lists for
/// the reached materials and effects, compiled for one target.
pub struct ShaderContributor {
    target: Target,
    ddc: PathBuf,
    budget: ClosureBudget,
    compiler: Arc<dyn ShaderCompiler>,
}

impl std::fmt::Debug for ShaderContributor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShaderContributor")
            .field("target", &self.target)
            .field("ddc", &self.ddc)
            .field("budget", &self.budget.get())
            .finish_non_exhaustive()
    }
}

impl ShaderContributor {
    /// Compiles for `target` with `compiler`, fitting materials under `budget`; generated
    /// sources go in the project DDC at `ddc`.
    pub fn new(
        target: Target,
        ddc: impl Into<PathBuf>,
        budget: ClosureBudget,
        compiler: Arc<dyn ShaderCompiler>,
    ) -> Self {
        Self {
            target,
            ddc: ddc.into(),
            budget,
            compiler,
        }
    }

    /// Every request the game can make, from what the cook reached.
    pub fn requests(&self, reach: &Reach, db: &mut AssetDb) -> Result<Vec<CompileRequest>, String> {
        let described: Vec<(String, &[u8])> = reach
            .script_effects
            .iter()
            .map(|e| (e.origin.clone(), e.artifact.as_slice()))
            .collect();
        let (materials, effects) =
            concordia_runtime::reached_with(db, &shaded_assets(reach), &described)
                .map_err(|e| e.to_string())?;
        concordia_runtime::shader_requests(
            self.target,
            &self.ddc,
            self.budget,
            (&materials, &effects),
        )
        .map_err(|e| e.to_string())
    }

    /// The roots naming this cook's requests.
    pub fn roots(&self) -> Result<ShaderRoots, String> {
        concordia_runtime::shader_roots(&self.ddc).map_err(|e| e.to_string())
    }
}

impl CookContributor for ShaderContributor {
    fn name(&self) -> &str {
        "shaders"
    }

    fn contribute(&self, reach: &Reach, db: &mut AssetDb) -> Result<Entries, ContributeError> {
        let roots = self.roots()?;
        let keyed: Vec<(RequestKey, CompileRequest)> = self
            .requests(reach, db)?
            .into_iter()
            .map(|r| Ok((roots.key(&r).map_err(|e| e.to_string())?, r)))
            .collect::<Result<_, String>>()?;
        compile_all(self.compiler.as_ref(), &keyed)
    }
}

/// The reached artifacts that select shaders: materials and effects.
fn shaded_assets(reach: &Reach) -> Vec<(AssetRef, AssetKind)> {
    reach
        .assets
        .assets
        .iter()
        .flat_map(|(id, asset)| {
            asset.artifacts.iter().map(|(sub, kind)| {
                let sub = (!sub.is_empty()).then(|| sub.clone());
                (AssetRef::Asset { id: *id, sub }, *kind)
            })
        })
        .filter(|(_, kind)| matches!(kind, AssetKind::Material | AssetKind::VfxEffect))
        .collect()
}

/// Compiles `keyed` on a few threads; the entries come back sorted, whatever finished first.
/// Every variant that doesn't compile is reported, sorted by name.
fn compile_all(
    compiler: &dyn ShaderCompiler,
    keyed: &[(RequestKey, CompileRequest)],
) -> Result<Entries, ContributeError> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk = keyed.len().div_ceil(threads).max(1);
    let parts: Vec<Result<Compiled, String>> = std::thread::scope(|scope| {
        let workers: Vec<_> = keyed
            .chunks(chunk)
            .map(|part| scope.spawn(move || compile_part(compiler, part)))
            .collect();
        workers
            .into_iter()
            .map(|w| {
                w.join()
                    .unwrap_or_else(|_| Err("a shader compile thread panicked".into()))
            })
            .collect()
    });
    let mut all = Compiled::default();
    for part in parts {
        let part = part?;
        all.entries.extend(part.entries);
        all.missing.extend(part.missing);
    }
    if all.missing.is_empty() {
        return Ok(all.entries);
    }
    all.missing.sort();
    Err(ContributeError::MissingVariants(all.missing))
}

/// What some of the requests compiled to.
#[derive(Debug, Default)]
struct Compiled {
    entries: Entries,
    missing: Vec<MissingVariant>,
}

fn compile_part(
    compiler: &dyn ShaderCompiler,
    part: &[(RequestKey, CompileRequest)],
) -> Result<Compiled, String> {
    let mut out = Compiled::default();
    for (key, request) in part {
        match compiler.compile(request) {
            Ok(module) => {
                let bytes = module_bytes(&module).map_err(|e| format!("{key}: {e}"))?;
                out.entries.insert(shader_entry(key), bytes);
            }
            Err(e) => out.missing.push(MissingVariant {
                variant: key.to_string(),
                reason: e.to_string(),
            }),
        }
    }
    Ok(out)
}
