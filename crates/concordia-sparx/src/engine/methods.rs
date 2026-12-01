//! `vfx.validate` (M11 11.11): an effect file checked all the way to its kernels, without a GPU.

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_assets::{AssetDb, AssetRef};
use concordia_core::ddc::Ddc;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::check::{Compile, EffectCheck, NoProjectModules, ProjectModules, check_effect};
use crate::codegen::KernelStore;
use crate::engine::VfxState;
use crate::module_import::ModuleSources;
use crate::validate::VfxDiagnostic;

/// Check a `.vfx.ron` effect without a GPU: its schema, every module stack against the module
/// descriptors and the data interfaces this engine provides, the module contract, each emitter's
/// attribute layout and generated kernels, and (when the engine has the Slang compiler) the
/// compiled kernels, with errors at the module's file and line. Reads the file as it is now, so
/// call it after each edit; an invalid effect is a result (`ok: false`), not an error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct VfxValidate;

/// `vfx.validate` params: the effect's file or its asset, one of the two.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct VfxValidateParams {
    /// Project-relative `.vfx.ron` path, e.g. "assets/vfx/campfire.vfx.ron".
    #[serde(default)]
    pub path: Option<String>,
    /// An imported effect ("asset:<id>"); its source file is checked.
    #[serde(default)]
    pub effect: Option<AssetRef>,
}

/// `vfx.validate` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct VfxValidateResult {
    /// True when there are no diagnostics.
    pub ok: bool,
    /// Every problem, each with a JSON Pointer into the effect, a fix when there is one, and
    /// its file, line and column (`location`).
    pub diagnostics: Vec<VfxDiagnostic>,
    /// Every emitter, in name order.
    pub emitters: Vec<EmitterReport>,
    /// Whether the kernels were compiled; false when the engine has no Slang compiler (then
    /// only generation was checked: see `note`).
    pub compiled: bool,
    /// Why something was skipped, if it was.
    pub note: Option<String>,
}

/// One emitter's cost and kernels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EmitterReport {
    /// Its name.
    pub name: String,
    /// Bytes each particle takes in the pool (null when the emitter has problems).
    pub bytes_per_particle: Option<u32>,
    /// Particles it holds at most.
    pub capacity: u32,
    /// Its generated kernels (null when the emitter has problems).
    pub kernels: Option<KernelKeys>,
}

/// An emitter's generated kernels, by key: the source is `.concordia/ddc/sparx-kernels/<key>.slang`
/// once compiled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct KernelKeys {
    /// The Spawn kernel.
    pub spawn: String,
    /// The Update kernel.
    pub update: String,
}

impl Method for VfxValidate {
    const NAME: &'static str = "vfx.validate";
    const MUTATES: bool = false;
    type Params = VfxValidateParams;
    type Result = VfxValidateResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: VfxValidateParams,
    ) -> Result<VfxValidateResult, ApiError> {
        let path = effect_path(engine, p)?;
        let file = engine.project_file(&path, ".vfx.ron")?;
        let text = std::fs::read_to_string(&file).map_err(|e| {
            ApiError::new(ApiErrorKind::InvalidParams, format!("{path}: {e}")).at("/path")
        })?;
        let state = engine.state::<VfxState>().ok_or_else(|| {
            ApiError::new(ApiErrorKind::Internal, "the [vfx] module isn't running")
        })?;
        let (compiler, interfaces) = (state.compiler.clone(), state.interfaces.clone());
        let root = engine.project().to_path_buf();
        let store = KernelStore::in_ddc(&Ddc::new(root.join(".concordia/ddc")));
        let compile = compiler.as_ref().map(|c| Compile {
            compiler: c.compiler.as_ref(),
            target: c.target,
            store: &store,
        });
        let db = engine.state::<AssetDb>();
        let sources = db.map(|db| ModuleSources { root: &root, db });
        let modules: &dyn ProjectModules = match &sources {
            Some(s) => s,
            None => &NoProjectModules,
        };
        let check = check_effect(&path, &text, modules, &interfaces, compile.as_ref());
        Ok(report(check, db.is_some()))
    }
}

/// The project-relative path `p` names.
fn effect_path(engine: &Engine, p: VfxValidateParams) -> Result<String, ApiError> {
    match (p.path, p.effect) {
        (Some(path), None) => Ok(path),
        (None, Some(AssetRef::Asset { id, .. })) => engine
            .state::<AssetDb>()
            .and_then(|db| db.path_of(id))
            .map(|p| p.display().to_string().replace('\\', "/"))
            .ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::InvalidParams,
                    format!("asset:{id} is not an imported asset"),
                )
                .at("/effect")
                .suggest([
                    "pass the effect's file as `path`, or import it with asset.import".to_owned(),
                ])
            }),
        (None, Some(builtin)) => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("{builtin} is built in; there are no built-in effects"),
        )
        .at("/effect")),
        _ => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            "pass exactly one of `path` and `effect`",
        )),
    }
}

fn report(check: EffectCheck<()>, have_assets: bool) -> VfxValidateResult {
    let note = match (check.compiled, have_assets) {
        (true, true) => None,
        (false, true) => Some(
            "compile skipped: the engine has no Slang compiler; kernels were generated, not compiled"
                .to_owned(),
        ),
        (true, false) => Some("no [assets] module: `asset:` modules don't resolve".to_owned()),
        (false, false) => Some(
            "compile skipped (no Slang compiler), and `asset:` modules don't resolve (no [assets] module)"
                .to_owned(),
        ),
    };
    VfxValidateResult {
        ok: check.ok(),
        emitters: check
            .emitters
            .iter()
            .map(|e| EmitterReport {
                name: e.name.clone(),
                bytes_per_particle: e.layout.as_ref().map(|l| l.bytes_per_particle()),
                capacity: e.capacity,
                kernels: e.kernels.as_ref().map(|k| KernelKeys {
                    spawn: k.spawn.key.clone(),
                    update: k.update.key.clone(),
                }),
            })
            .collect(),
        diagnostics: check.diagnostics,
        compiled: check.compiled,
        note,
    }
}
