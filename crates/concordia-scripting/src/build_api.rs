//! `script.build` and `script.modules` (ADR-0384; M18 18.22): the editor's code tabs build a
//! script module and see which modules the project has. Editor-only for now.

use std::path::{Component, Path};

use concordia_api::{ApiError, ApiErrorKind, Audience, CallCtx, Engine, Method, Topic};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::build::{BuildOutcome, module_name, start};
use crate::config::{ScriptEntry, ScriptKind};
use crate::state::{ScriptsState, Source};

/// Build a script module's crate with the project's cargo, then reload it. Returns at once; the
/// `build` topic reports `started`, then `finished` with the compiler's messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptBuild;

/// `script.build` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ScriptBuildParams {
    /// A file in the module's `source` folder (e.g. the code tab's), or the module's own path.
    pub path: String,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `script.build` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptBuildResult {
    /// The module being built: its file, as `[[scripts.module]] path` names it.
    pub module: String,
}

/// List the project's script modules: their files, kinds, source folders and whether they loaded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptModules;

/// One `[[scripts.module]]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptModuleInfo {
    /// Its file (project-relative).
    pub path: String,
    /// `wasm`, `native` or `graph`.
    pub kind: String,
    /// Its `source` as the manifest gives it (project-relative).
    pub source: Option<String>,
    /// The crate Build & Reload builds: the folder with the `Cargo.toml` at or above `source`.
    pub crate_dir: Option<String>,
    /// It is loaded now.
    pub loaded: bool,
    /// Why it isn't, when it failed to load.
    pub error: Option<String>,
    /// The fuel its processors' runs used this play session, by processor (M21 21.62; Unreal's
    /// per-tick cost in `stat game`); empty when not loaded or unmetered.
    #[serde(default)]
    pub fuel: Vec<concordia_script::ProcessorFuel>,
}

/// `script.modules` params (none).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ScriptModulesParams {}

/// `script.modules` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptModulesResult {
    /// In load order.
    pub modules: Vec<ScriptModuleInfo>,
    /// A build is running.
    pub building: Option<String>,
}

fn failed(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::ScriptFailed, message.into())
}

fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn kind_name(kind: ScriptKind) -> &'static str {
    match kind {
        ScriptKind::Wasm => "wasm",
        ScriptKind::Native => "native",
        ScriptKind::Graph => "graph",
    }
}

/// The crate folder of a module's `source`: it, or the nearest folder above it inside the
/// project with a `Cargo.toml` (a native module's `source` is often its `src/`).
fn crate_folder(source: &Path, root: &Path) -> Option<std::path::PathBuf> {
    source
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| dir.join("Cargo.toml").is_file())
        .map(Path::to_path_buf)
}

/// The module `path` belongs to: one whose crate folder holds it, or whose file it is.
fn module_for<'a>(
    modules: &'a [ScriptEntry],
    root: &Path,
    path: &str,
) -> Result<&'a ScriptEntry, ApiError> {
    let inside = Path::new(path)
        .components()
        .all(|c| matches!(c, Component::Normal(_)));
    if !inside || path.is_empty() {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("{path:?} must be project-relative, without .. or a leading /"),
        )
        .at("/path"));
    }
    let file = root.join(path);
    modules
        .iter()
        .filter(|m| m.kind != ScriptKind::Graph)
        .find(|m| {
            let crate_dir = m.source.as_deref().and_then(|s| crate_folder(s, root));
            m.path == file || m.file() == file || crate_dir.is_some_and(|c| file.starts_with(c))
        })
        .ok_or_else(|| {
            failed(format!(
                "{path} isn't part of a script module: give its [[scripts.module]] a `source` folder in concordia.toml"
            ))
        })
}

impl Method for ScriptBuild {
    const NAME: &'static str = "script.build";
    const MUTATES: bool = true;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ScriptBuildParams;
    type Result = ScriptBuildResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ScriptBuildParams,
    ) -> Result<ScriptBuildResult, ApiError> {
        let actor = ctx.actor()?.to_string();
        let handle = engine
            .state::<ScriptsState>()
            .map(|s| s.0.clone())
            .ok_or_else(|| failed("the scripts module is not running"))?;
        let mut scripts = handle.lock();
        let root = scripts.config.root.clone();
        if let Some(running) = &scripts.build {
            return Err(failed(format!(
                "a build is running ({}); wait for it to finish",
                module_name(&running.entry, &root)
            )));
        }
        let entry = module_for(&scripts.config.modules, &root, &p.path)?.clone();
        let Some(source) = entry.source.as_deref().and_then(|s| crate_folder(s, &root)) else {
            return Err(failed(format!(
                "{} has no `source` crate folder (with a Cargo.toml) in concordia.toml, so there is nothing to build",
                relative(&entry.path, &root)
            )));
        };
        let module = module_name(&entry, &root);
        scripts.build = Some(start(entry, source, root, actor));
        drop(scripts);
        engine.publish_event(
            Topic::build,
            serde_json::json!({"event": "started", "module": module}),
        );
        Ok(ScriptBuildResult { module })
    }
}

impl Method for ScriptModules {
    const NAME: &'static str = "script.modules";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ScriptModulesParams;
    type Result = ScriptModulesResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: ScriptModulesParams,
    ) -> Result<ScriptModulesResult, ApiError> {
        let handle = engine
            .state::<ScriptsState>()
            .map(|s| s.0.clone())
            .ok_or_else(|| failed("the scripts module is not running"))?;
        let scripts = handle.lock();
        let root = &scripts.config.root;
        let is = |s: &Source, e: &ScriptEntry| matches!(s, Source::File(f) if f.path == e.path);
        let modules = scripts
            .config
            .modules
            .iter()
            .map(|e| ScriptModuleInfo {
                path: relative(&e.path, root),
                kind: kind_name(e.kind).to_owned(),
                source: e.source.as_ref().map(|s| relative(s, root)),
                crate_dir: e
                    .source
                    .as_deref()
                    .and_then(|s| crate_folder(s, root))
                    .map(|c| relative(&c, root)),
                loaded: scripts.loaded.iter().any(|l| is(&l.source, e)),
                fuel: scripts
                    .loaded
                    .iter()
                    .find(|l| is(&l.source, e))
                    .map(|l| l.host.fuel())
                    .unwrap_or_default(),
                error: scripts
                    .failed
                    .iter()
                    .find(|(s, _)| is(s, e))
                    .map(|(_, why)| why.clone()),
            })
            .collect();
        let building = scripts.build.as_ref().map(|b| module_name(&b.entry, root));
        Ok(ScriptModulesResult { modules, building })
    }
}

/// Finishes a build that is done: reloads its module and tells `build` subscribers. Called from
/// the module's `poll` on the engine thread.
pub(crate) fn finish_build(engine: &mut Engine) {
    let Some(handle) = engine.state::<ScriptsState>().map(|s| s.0.clone()) else {
        return;
    };
    let mut scripts = handle.lock();
    let Some(outcome) = scripts.build.as_ref().and_then(|b| b.done.try_recv().ok()) else {
        return;
    };
    let Some(running) = scripts.build.take() else {
        return;
    };
    let mut outcome: BuildOutcome = outcome;
    if outcome.ok {
        match crate::reload::reload_entry(engine, &mut scripts, &running.entry, &running.actor) {
            Ok(()) => outcome.reloaded = true,
            Err(e) => outcome.error = Some(format!("built, but the reload failed: {}", e.message)),
        }
    }
    drop(scripts);
    report(&outcome);
    let mut event = serde_json::to_value(&outcome).unwrap_or_default();
    event["event"] = "finished".into();
    engine.publish_event(Topic::build, event);
}

/// The Output panel's account of a build (the engine log).
fn report(outcome: &BuildOutcome) {
    for d in &outcome.diagnostics {
        let place = format!("{}:{}:{}", d.path, d.line, d.column);
        match d.severity.as_str() {
            "error" => tracing::error!(target: "concordia::script", "{place}: {}", d.message),
            _ => tracing::warn!(target: "concordia::script", "{place}: {}", d.message),
        }
    }
    match (&outcome.error, outcome.reloaded) {
        (None, true) => {
            tracing::info!(target: "concordia::script", module = %outcome.module, "built and reloaded")
        }
        (Some(e), _) => {
            tracing::error!(target: "concordia::script", module = %outcome.module, "build: {e}")
        }
        (None, false) => {}
    }
}
