//! `gen.list` and `gen.run`.

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, MethodInfo};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::GenKind;
use crate::skin::Skins;

/// List the content providers (procedural generators and any configured plugins) with what they make, their file extensions and the JSON Schema of their requests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GenList;

/// `gen.list` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GenListParams {}

/// One provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ProviderInfo {
    /// Its id (gen.run's provider).
    pub id: String,
    /// What it makes.
    pub kind: GenKind,
    /// Its version.
    pub version: u32,
    /// File extensions it writes.
    pub extensions: Vec<String>,
    /// Runs in-process from code (not a plugin or external tool).
    pub procedural: bool,
    /// JSON Schema of its request.
    pub request: Value,
}

/// `gen.list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GenListResult {
    /// The providers.
    pub providers: Vec<ProviderInfo>,
}

/// Generate a file with a provider (e.g. {"provider": "mesh", "request": {"Box": {"size": [1, 2, 1]}}, "seed": 1, "path": "assets/models/crate.glb"}), import it, and record its provenance in the sidecar so it can be made again. Writes a file, so it needs an actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GenRun;

/// `gen.run` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GenRunParams {
    /// The provider (gen.list).
    pub provider: String,
    /// Its request (gen.list shows the schema).
    pub request: Value,
    /// Seed (default 0).
    pub seed: Option<u64>,
    /// Project-relative output path with one of the provider's extensions.
    pub path: String,
    /// Who is generating (required; logged).
    pub actor: Option<Actor>,
}

/// `gen.run` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GenRunResult {
    /// The file written.
    pub path: String,
    /// Its asset id (refer to it as "asset:<id>").
    pub id: String,
    /// Sub-asset paths ("asset:<id>#<path>").
    pub sub_assets: Vec<String>,
    /// BLAKE3 of provider, version, request and seed (also in the sidecar's provenance).
    pub inputs_hash: String,
    /// What the provider reports, e.g. triangles and bounds.
    pub info: Value,
}

impl Method for GenList {
    const NAME: &'static str = "gen.list";
    const MUTATES: bool = false;
    type Params = GenListParams;
    type Result = GenListResult;

    fn call(engine: &mut Engine, _: &CallCtx, _: GenListParams) -> Result<GenListResult, ApiError> {
        let providers = registry(engine)?
            .iter()
            .map(|p| ProviderInfo {
                id: p.id().to_owned(),
                kind: p.kind(),
                version: p.version(),
                extensions: p.extensions().iter().map(|e| (*e).to_owned()).collect(),
                procedural: p.procedural(),
                request: p.request_schema(),
            })
            .collect();
        Ok(GenListResult { providers })
    }
}

impl Method for GenRun {
    const NAME: &'static str = "gen.run";
    const MUTATES: bool = false;
    type Params = GenRunParams;
    type Result = GenRunResult;

    fn call(engine: &mut Engine, ctx: &CallCtx, p: GenRunParams) -> Result<GenRunResult, ApiError> {
        let actor = actor_for("gen.run writes a file", p.actor.clone(), ctx)?;
        let registry = registry(engine)?;
        let provider = registry.get(&p.provider).ok_or_else(|| {
            let ids: Vec<&str> = registry.iter().map(|p| p.id()).collect();
            ApiError::new(
                ApiErrorKind::InvalidParams,
                format!(
                    "no provider {:?}; gen.list has {}",
                    p.provider,
                    ids.join(", ")
                ),
            )
            .at("/provider")
        })?;
        let extensions = provider.extensions();
        let extension = extensions
            .iter()
            .find(|e| p.path.ends_with(&format!(".{e}")))
            .ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::InvalidParams,
                    format!("{} writes .{} files", provider.id(), extensions.join(", .")),
                )
                .at("/path")
            })?;
        let file = engine.project_file(&p.path, &format!(".{extension}"))?;
        let seed = p.seed.unwrap_or(0);
        let skins = resolve_skins(engine, &provider.skins(&p.request))?;
        let ctx_gen = crate::provider::GenContext {
            project: engine.project(),
            skins: &skins,
        };
        let generated = provider.generate(&p.request, seed, &ctx_gen).map_err(|e| {
            ApiError::new(
                ApiErrorKind::InvalidParams,
                format!("{}: {e}", provider.id()),
            )
            .at("/request")
        })?;
        crate::restore::write_atomically(&file, &generated.bytes).map_err(|e| {
            ApiError::new(ApiErrorKind::SceneIo, format!("{}: {e}", file.display()))
        })?;
        let import = |engine: &mut Engine| {
            concordia_assets::AssetImport::call(
                engine,
                ctx,
                concordia_assets::AssetImportParams {
                    path: p.path.clone(),
                    actor: Some(actor.clone()),
                },
            )
        };
        let mut imported = import(engine)?;
        if let Some(settings) = &generated.settings {
            merge_settings(&file, settings)?;
            imported = import(engine)?;
        }
        let hash = crate::provider::inputs_hash(
            provider.id(),
            provider.version(),
            &p.request,
            seed,
            &generated.inputs,
        );
        let output = crate::restore::output_hash(&generated.bytes);
        record_provenance(&file, provider.as_ref(), &p.request, seed, (&hash, &output))?;
        tracing::info!(target: "concordia::gen", actor = %actor, provider = provider.id(), path = %p.path, "content generated");
        Ok(GenRunResult {
            path: p.path,
            id: imported.id.to_string(),
            sub_assets: imported.sub_assets,
            inputs_hash: hash,
            info: generated.info,
        })
    }
}

/// Threads a restore uses at most (each holds one mesh's distance grid, up to 67 MB).
const RESTORE_THREADS: std::num::NonZeroUsize = std::num::NonZeroUsize::new(4).unwrap();

/// The engine's providers (`[gen]`).
fn registry(engine: &Engine) -> Result<crate::registry::ProviderRegistry, ApiError> {
    engine
        .state::<crate::registry::ProviderRegistry>()
        .cloned()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the gen module's state is missing"))
}

/// The wearers' skins named by `references`, from the engine's assets.
fn resolve_skins(engine: &mut Engine, references: &[String]) -> Result<Skins, ApiError> {
    if references.is_empty() {
        return Ok(Skins::default());
    }
    let project = engine.project().to_path_buf();
    let (registry, db) = engine.registry_and_state_mut::<concordia_assets::AssetDb>();
    let db = db.ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::InvalidParams,
            "a wearer's skin needs the assets module ([assets])",
        )
    })?;
    Skins::resolve(&project, db, registry, references)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()).at("/request"))
}

/// The call's actor (`given`, else the session's), or an error saying why one is needed.
fn actor_for(why: &str, given: Option<Actor>, ctx: &CallCtx) -> Result<Actor, ApiError> {
    given.or_else(|| ctx.actor.clone()).ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("{why}, so it needs an actor"),
        )
        .at("/actor")
    })
}

/// Merges a provider's import settings (e.g. loop points) into `file`'s sidecar.
fn merge_settings(file: &std::path::Path, settings: &Value) -> Result<(), ApiError> {
    use concordia_assets::Sidecar;
    let path = Sidecar::path_for(file);
    let fail =
        |e: concordia_assets::AssetError| ApiError::new(ApiErrorKind::SceneIo, e.to_string());
    let mut sidecar = Sidecar::read(&path).map_err(fail)?;
    if let (Value::Object(into), Value::Object(from)) = (&mut sidecar.settings, settings) {
        into.extend(from.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    sidecar.write(&path).map_err(fail)
}

/// Records how `file` was made in its sidecar (which the import just wrote).
fn record_provenance(
    file: &std::path::Path,
    provider: &dyn crate::provider::ContentProvider,
    request: &Value,
    seed: u64,
    (hash, output): (&str, &str),
) -> Result<(), ApiError> {
    use concordia_assets::{Provenance, Sidecar};
    let path = Sidecar::path_for(file);
    let fail =
        |e: concordia_assets::AssetError| ApiError::new(ApiErrorKind::SceneIo, e.to_string());
    let mut sidecar = Sidecar::read(&path).map_err(fail)?;
    sidecar.provenance = Some(Provenance {
        provider: provider.id().to_owned(),
        provider_version: provider.version(),
        request: request.clone(),
        seed,
        inputs_hash: hash.to_owned(),
        output: Some(output.to_owned()),
    });
    sidecar.write(&path).map_err(fail)
}

/// Regenerate every generated file that is missing or whose bytes differ from the hash its sidecar records, from the recorded provider, version, request and seed (procedural providers only; others are listed as skipped). A recipe that no longer makes its recorded bytes is an error. Writes files, so it needs an actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GenRestore;

/// `gen.restore` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GenRestoreParams {
    /// Who is restoring (required; logged).
    pub actor: Option<Actor>,
}

/// `gen.restore` result (project-relative paths, sorted).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct GenRestoreResult {
    /// Files written again.
    pub restored: Vec<String>,
    /// Files that already match their recipe (or record no hash to check).
    pub unchanged: Vec<String>,
    /// Missing files whose provider isn't procedural (Blender, plugins), left alone.
    pub skipped: Vec<String>,
}

impl Method for GenRestore {
    const NAME: &'static str = "gen.restore";
    const MUTATES: bool = false;
    type Params = GenRestoreParams;
    type Result = GenRestoreResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: GenRestoreParams,
    ) -> Result<GenRestoreResult, ApiError> {
        let actor = actor_for("gen.restore writes files", p.actor, ctx)?;
        let registry = registry(engine)?;
        let sources: Vec<String> = engine
            .state::<concordia_assets::AssetDb>()
            .ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::InvalidParams,
                    "gen.restore needs the assets module ([assets])",
                )
            })?
            .list()
            .into_iter()
            .map(|a| a.path)
            .collect();
        let threads = std::thread::available_parallelism()
            .map_or(std::num::NonZeroUsize::MIN, |n| n.min(RESTORE_THREADS));
        let needed = crate::restore::skins_needed(engine.project(), &registry, &sources);
        let skins = resolve_skins(engine, &needed)?;
        let report =
            crate::restore::restore_with(engine.project(), &registry, &sources, threads, &skins)
                .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()))?;
        tracing::info!(target: "concordia::gen", actor = %actor, restored = report.restored.len(), "generated files restored");
        Ok(GenRestoreResult {
            restored: report.restored,
            unchanged: report.unchanged,
            skipped: report.skipped,
        })
    }
}

/// The module's methods.
pub(crate) fn all() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<GenList>(),
        MethodInfo::of::<GenRun>(),
        MethodInfo::of::<GenRestore>(),
    ]
}
