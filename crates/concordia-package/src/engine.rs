//! `package.build` and `package.report` (M19 19.9): packaging over the Engine API. A build takes
//! minutes, so it runs on a worker thread, one at a time, as `script.build` does: the call
//! returns at once, the `package` topic says when it ends, and `package.report` answers for it.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use concordia_api::{
    ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Method, MethodInfo, Topic,
};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::pack::check_name;
use crate::packager::{DEFAULT_OUT, PackageRequest, Packager};
use crate::report::{PACKAGE_REPORT_FILE, PackageReport};

/// How often an idle engine checks a running build.
const POLL: Duration = Duration::from_millis(200);

/// Package the game for this machine's platform: a macOS app, or a Linux or Windows folder, with
/// its archive. Returns at once; the build takes minutes, so ask `package.report` until nothing
/// is running. It packages what is saved on disk, and runs cargo on the project's native modules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PackageBuild;

/// `package.build` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PackageBuildParams {
    /// The project folder to write into (default `dist`). An earlier bundle there is replaced.
    pub out: Option<String>,
    /// The game's version (default: `[package] version` in concordia.toml, else `0.1.0`).
    pub version: Option<String>,
    /// A dev build, which serves the Engine API on localhost so tests can drive the real game.
    /// Never hand one to players.
    pub dev: Option<bool>,
    /// The dedicated server (Linux only) instead of the game: players join it with the game's
    /// `--connect`. Needs `[net]`.
    pub server: Option<bool>,
    /// Write the pack as a folder of files, for debugging.
    pub loose: Option<bool>,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `package.build` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PackageBuildResult {
    /// The output folder.
    pub out: String,
    /// Where the report will be (project-relative).
    pub report: String,
}

/// Read what the last packaging run made: sizes by kind, missing shader variants, warnings,
/// assets with no stated licence and native code; or whether one is still running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PackageReportCall;

/// `package.report` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PackageReportParams {
    /// The build's output folder (default: the last one built, else `dist`).
    pub out: Option<String>,
}

/// A build in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct RunningPackage {
    /// Its output folder.
    pub out: String,
    /// How long it has run.
    pub seconds: u64,
}

/// `package.report` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PackageReportResult {
    /// The build running now, if any; ask again later.
    pub running: Option<RunningPackage>,
    /// The output folder this answers for.
    pub out: String,
    /// The last finished build's report there; none while one is running into it.
    pub report: Option<PackageReport>,
    /// Why the last build there left no report.
    pub error: Option<String>,
}

/// Serves `package.build` and `package.report` for one project.
#[derive(Debug)]
pub struct PackageModule {
    state: PackageState,
}

/// The builds, shared by the module and its methods.
#[derive(Debug, Clone)]
struct PackageState {
    packager: Arc<Packager>,
    builds: Arc<Mutex<Builds>>,
}

#[derive(Debug, Default)]
struct Builds {
    running: Option<Running>,
    /// The last build's output folder, and why it left no report.
    last: Option<(String, Option<String>)>,
}

#[derive(Debug)]
struct Running {
    out: String,
    started: Instant,
    done: Receiver<Result<PackageReport, String>>,
}

impl PackageState {
    fn lock(&self) -> MutexGuard<'_, Builds> {
        self.builds.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PackageModule {
    /// Packages with `packager`.
    pub fn new(packager: Packager) -> Self {
        Self {
            state: PackageState {
                packager: Arc::new(packager),
                builds: Arc::default(),
            },
        }
    }
}

impl EngineModule for PackageModule {
    fn name(&self) -> &'static str {
        "package"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<PackageBuild>(),
            MethodInfo::of::<PackageReportCall>(),
        ]
    }

    fn engine_state(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(self.state.clone()))
    }

    /// Finishes a build that is done and tells `package` subscribers.
    fn poll(&self, engine: &mut Engine) {
        finish(engine, &self.state);
    }

    fn poll_interval(&self) -> Option<Duration> {
        self.state.lock().running.as_ref().map(|_| POLL)
    }
}

impl Method for PackageBuild {
    const NAME: &'static str = "package.build";
    const MUTATES: bool = true;
    type Params = PackageBuildParams;
    type Result = PackageBuildResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: PackageBuildParams,
    ) -> Result<PackageBuildResult, ApiError> {
        let actor = ctx.actor()?.to_string();
        let state = state(engine)?;
        let out = p.out.unwrap_or_else(|| DEFAULT_OUT.to_owned());
        let request = PackageRequest {
            out: output_folder(engine.project(), &out)?,
            version: p.version,
            dev: p.dev.unwrap_or(false),
            server: p.server.unwrap_or(false),
            loose: p.loose.unwrap_or(false),
            warnings: unsaved_scene(engine, ctx).into_iter().collect(),
        };
        let mut builds = state.lock();
        if let Some(running) = &builds.running {
            return Err(refused(format!(
                "a package is being built into {}; wait for it to finish (package.report)",
                running.out
            )));
        }
        tracing::info!(target: "concordia::package", %out, %actor, dev = request.dev, "packaging the game");
        builds.running = Some(start(Arc::clone(&state.packager), request, out.clone())?);
        drop(builds);
        engine.publish_event(Topic::package, json!({"event": "started", "out": out}));
        Ok(PackageBuildResult {
            report: report_path(&out),
            out,
        })
    }
}

impl Method for PackageReportCall {
    const NAME: &'static str = "package.report";
    const MUTATES: bool = false;
    type Params = PackageReportParams;
    type Result = PackageReportResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: PackageReportParams,
    ) -> Result<PackageReportResult, ApiError> {
        let state = state(engine)?;
        let builds = state.lock();
        let running = builds.running.as_ref().map(|r| RunningPackage {
            out: r.out.clone(),
            seconds: r.started.elapsed().as_secs(),
        });
        let recent = running
            .as_ref()
            .map(|r| r.out.clone())
            .or_else(|| builds.last.as_ref().map(|(out, _)| out.clone()));
        let out = p.out.or(recent).unwrap_or_else(|| DEFAULT_OUT.to_owned());
        let folder = output_folder(engine.project(), &out)?;
        let last = builds.last.as_ref().filter(|(at, _)| *at == out);
        let error = last.and_then(|(_, e)| e.clone());
        let busy = running.as_ref().is_some_and(|r| r.out == out);
        let report = match busy || error.is_some() {
            true => None,
            false => PackageReport::read(&folder).map_err(|e| refused(e.to_string()))?,
        };
        Ok(PackageReportResult {
            error: error.filter(|_| !busy),
            running,
            out,
            report,
        })
    }
}

fn state(engine: &Engine) -> Result<PackageState, ApiError> {
    engine
        .state::<PackageState>()
        .cloned()
        .ok_or_else(|| refused("the package module is not running".into()))
}

fn refused(message: String) -> ApiError {
    ApiError::new(ApiErrorKind::PackageFailed, message)
}

fn report_path(out: &str) -> String {
    format!("{out}/{PACKAGE_REPORT_FILE}")
}

/// `out` in the project at `root`. Links are followed, so nothing is written outside the project,
/// and hidden folders (`.git`, `.concordia`, `.claude`) are refused.
fn output_folder(root: &Path, out: &str) -> Result<PathBuf, ApiError> {
    let invalid =
        |why: &str| ApiError::new(ApiErrorKind::InvalidParams, format!("{out:?} {why}")).at("/out");
    let plain = check_name(out).is_ok() && Path::new(out).is_relative() && !out.contains(':');
    if !plain {
        return Err(invalid(
            "must be a folder in the project, without .. or a leading /",
        ));
    }
    if out.split('/').any(|part| part.starts_with('.')) {
        return Err(invalid("is in a hidden folder"));
    }
    let folder = root.join(out);
    let real_root = root
        .canonicalize()
        .map_err(|e| invalid(&format!("can't be resolved: {e}")))?;
    let existing = folder
        .ancestors()
        .find(|dir| dir.symlink_metadata().is_ok())
        .unwrap_or(root);
    let real = existing
        .canonicalize()
        .map_err(|e| invalid(&format!("can't be resolved: {e}")))?;
    if !real.starts_with(&real_root) {
        return Err(invalid("leads outside the project"));
    }
    if !real.is_dir() {
        return Err(invalid("is not a folder"));
    }
    Ok(folder)
}

/// A warning when the open scene has changes the package won't hold.
fn unsaved_scene(engine: &mut Engine, ctx: &CallCtx) -> Option<String> {
    let scene = engine.call(ctx.session, "scene.info", json!({})).ok()?;
    let path = scene["path"].as_str()?;
    (scene["dirty"] == true)
        .then(|| format!("{path} has unsaved changes, which this package doesn't hold"))
}

/// Starts `request` on a worker thread.
fn start(
    packager: Arc<Packager>,
    request: PackageRequest,
    out: String,
) -> Result<Running, ApiError> {
    let (send, done) = channel();
    std::thread::Builder::new()
        .name("concordia-package".into())
        .spawn(move || {
            let _ = send.send(packager.build(&request).map_err(|e| e.to_string()));
        })
        .map_err(|e| refused(format!("the packaging thread: {e}")))?;
    Ok(Running {
        out,
        started: Instant::now(),
        done,
    })
}

fn finish(engine: &mut Engine, state: &PackageState) {
    let mut builds = state.lock();
    let Some(outcome) = builds
        .running
        .as_ref()
        .and_then(|r| match r.done.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the packaging thread stopped".into())),
        })
    else {
        return;
    };
    let Some(running) = builds.running.take() else {
        return;
    };
    let out = running.out;
    let ok = outcome.as_ref().is_ok_and(|r| r.ok);
    let error = match &outcome {
        Ok(report) => report.error.clone(),
        Err(e) => Some(e.clone()),
    };
    builds.last = Some((out.clone(), outcome.err()));
    drop(builds);
    match &error {
        None => tracing::info!(target: "concordia::package", %out, "the game is packaged"),
        Some(e) => tracing::error!(target: "concordia::package", %out, "packaging failed: {e}"),
    }
    let event = json!({"event": "finished", "out": out, "ok": ok, "error": error});
    engine.publish_event(Topic::package, event);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The output folder stays inside the project, links included, and out of hidden folders.
    #[test]
    fn output_folders_stay_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("game");
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(root.join("notes.txt"), "").unwrap();
        for ok in ["dist", "build/linux", "a/b/c"] {
            assert_eq!(output_folder(&root, ok).unwrap(), root.join(ok));
        }
        for bad in [
            "",
            "/etc",
            "../x",
            "a/../../x",
            ".",
            ".git/x",
            "a/.claude",
            "C:/x",
            "notes.txt",
        ] {
            let e = output_folder(&root, bad).unwrap_err();
            assert_eq!(e.data.kind, ApiErrorKind::InvalidParams.name(), "{bad}");
        }
        #[cfg(unix)]
        {
            let away = dir.path().join("away");
            std::fs::create_dir_all(&away).unwrap();
            std::os::unix::fs::symlink(&away, root.join("link")).unwrap();
            let e = output_folder(&root, "link/x").unwrap_err();
            assert!(e.message.contains("outside the project"), "{}", e.message);
            std::os::unix::fs::symlink(dir.path().join("gone"), root.join("dangling")).unwrap();
            assert!(output_folder(&root, "dangling/x").is_err());
        }
    }
}
