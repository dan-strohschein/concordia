//! Build & Reload (ADR-0384; M18 18.22): build a script module's crate with the user's own cargo,
//! copy the result to the module's file, then reload it. The build runs on a worker thread so the
//! engine keeps serving; the module's `poll` finishes it and tells `build` subscribers.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{ScriptEntry, ScriptKind};

/// The WASM target script modules build for (ADR-0062).
pub const WASM_TARGET: &str = "wasm32-wasip2";
/// The guest SDK's feature that exports a native module's C ABI (ADR-0061).
pub const NATIVE_FEATURE: &str = "dylib";

/// One compiler message, at its primary place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BuildDiagnostic {
    /// The file: project-relative when inside the project, else as cargo gave it.
    pub path: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
    /// `error` or `warning`.
    pub severity: String,
    /// The message's first line.
    pub message: String,
}

/// How a build ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BuildOutcome {
    /// The module's file (project-relative), as `[[scripts.module]] path` names it.
    pub module: String,
    /// Cargo succeeded and the result was copied to the module's file.
    pub ok: bool,
    /// The compiler's errors and warnings.
    pub diagnostics: Vec<BuildDiagnostic>,
    /// Why it failed, when it wasn't the compiler (no cargo, no artifact, a copy error) or the
    /// reload failed after a good build.
    pub error: Option<String>,
    /// The new build was loaded.
    pub reloaded: bool,
}

/// What one line of cargo's JSON output says.
#[derive(Debug, Clone, PartialEq)]
pub enum CargoLine {
    /// A compiler message with a place in a file.
    Diagnostic(BuildDiagnostic),
    /// A built target's files, for the package whose manifest is `manifest`.
    Artifact {
        /// The package's `Cargo.toml`.
        manifest: PathBuf,
        /// The target's kinds (`lib`, `cdylib`, …).
        kinds: Vec<String>,
        /// The files built.
        files: Vec<PathBuf>,
    },
    /// Anything else.
    Other,
}

/// A build started for one module.
pub(crate) struct RunningBuild {
    pub(crate) entry: ScriptEntry,
    pub(crate) actor: String,
    pub(crate) done: Receiver<BuildOutcome>,
}

/// The cargo arguments that build `entry`'s crate (its `source` folder) into `target_dir`.
pub fn cargo_args(entry: &ScriptEntry, source: &Path, target_dir: &Path) -> Vec<String> {
    let mut args = vec![
        "build".to_owned(),
        "--message-format=json".to_owned(),
        "--manifest-path".to_owned(),
        source.join("Cargo.toml").display().to_string(),
        "--target-dir".to_owned(),
        target_dir.display().to_string(),
    ];
    match entry.kind {
        ScriptKind::Wasm => args.extend(["--target", WASM_TARGET, "--release"].map(str::to_owned)),
        ScriptKind::Native => args.extend(["--features", NATIVE_FEATURE].map(str::to_owned)),
        ScriptKind::Graph => {}
    }
    args
}

/// Reads one line of `cargo --message-format=json`; paths in messages are relative to
/// `workspace`, and come back relative to `project` when inside it.
pub fn read_line(line: &str, workspace: &Path, project: &Path) -> CargoLine {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return CargoLine::Other;
    };
    match value["reason"].as_str() {
        Some("compiler-message") => diagnostic(&value["message"], workspace, project)
            .map_or(CargoLine::Other, CargoLine::Diagnostic),
        Some("compiler-artifact") => CargoLine::Artifact {
            manifest: PathBuf::from(value["manifest_path"].as_str().unwrap_or_default()),
            kinds: strings(&value["target"]["kind"]),
            files: strings(&value["filenames"])
                .into_iter()
                .map(PathBuf::from)
                .collect(),
        },
        _ => CargoLine::Other,
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn diagnostic(message: &Value, workspace: &Path, project: &Path) -> Option<BuildDiagnostic> {
    let severity = message["level"].as_str()?;
    if severity != "error" && severity != "warning" {
        return None;
    }
    let spans = message["spans"].as_array()?;
    let span = spans
        .iter()
        .find(|s| s["is_primary"].as_bool() == Some(true))?;
    let file = PathBuf::from(span["file_name"].as_str()?);
    let absolute = if file.is_absolute() {
        file
    } else {
        workspace.join(file)
    };
    let path = absolute
        .strip_prefix(project)
        .unwrap_or(&absolute)
        .to_string_lossy()
        .replace('\\', "/");
    let number = |key: &str| span[key].as_u64().and_then(|n| u32::try_from(n).ok());
    Some(BuildDiagnostic {
        path,
        line: number("line_start")?,
        column: number("column_start")?,
        severity: severity.to_owned(),
        message: message["message"]
            .as_str()?
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    })
}

/// The file the build made for `kind` among the package's artifacts: the `.wasm`, or the
/// platform's dynamic library.
pub fn pick_artifact(kind: ScriptKind, files: &[PathBuf]) -> Option<PathBuf> {
    let wanted = match kind {
        ScriptKind::Wasm => "wasm",
        ScriptKind::Native => std::env::consts::DLL_EXTENSION,
        ScriptKind::Graph => return None,
    };
    files
        .iter()
        .find(|f| f.extension().and_then(|e| e.to_str()) == Some(wanted))
        .cloned()
}

/// The user's cargo: `$CARGO`, else `~/.cargo/bin/cargo` (an app opened from the Finder has no
/// shell `PATH`), else `cargo` on the `PATH`.
pub fn cargo_program() -> PathBuf {
    if let Some(cargo) = std::env::var_os("CARGO") {
        return cargo.into();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.map(|h| h.join(".cargo/bin/cargo")) {
        Some(path) if path.exists() => path,
        _ => PathBuf::from("cargo"),
    }
}

/// Starts building `entry` (its crate in `source`) on a worker thread; the receiver gets the
/// outcome (without the reload, which the engine thread does).
pub(crate) fn start(
    entry: ScriptEntry,
    source: PathBuf,
    project: PathBuf,
    actor: String,
) -> RunningBuild {
    let (send, done) = channel();
    let job = entry.clone();
    std::thread::Builder::new()
        .name("concordia-script-build".into())
        .spawn(move || {
            let outcome = run(&job, &source, &project);
            let _ = send.send(outcome);
        })
        .map_err(|e| tracing::error!(target: "concordia::script", "build thread: {e}"))
        .ok();
    RunningBuild { entry, actor, done }
}

/// The module's file as the project names it.
pub fn module_name(entry: &ScriptEntry, project: &Path) -> String {
    entry
        .path
        .strip_prefix(project)
        .unwrap_or(&entry.path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn run(entry: &ScriptEntry, source: &Path, project: &Path) -> BuildOutcome {
    let module = module_name(entry, project);
    // Cargo runs in the crate's folder: a relative project (`--project examples/x`) must not
    // resolve against it.
    let source = &std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
    let project = &std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf());
    let failed = |error: String, diagnostics: Vec<BuildDiagnostic>| BuildOutcome {
        module: module.clone(),
        ok: false,
        diagnostics,
        error: Some(error),
        reloaded: false,
    };
    let cargo = cargo_program();
    let workspace = match workspace_root(&cargo, source) {
        Ok(root) => root,
        Err(e) => return failed(e, Vec::new()),
    };
    let target_dir = project.join(".concordia/build");
    let mut child = match Command::new(&cargo)
        .args(cargo_args(entry, source, &target_dir))
        .current_dir(source)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return failed(format!("couldn't run {}: {e}", cargo.display()), Vec::new()),
    };
    let manifest = source.join("Cargo.toml");
    // Cargo reports real paths: a project under a symlink (macOS's /var, say) must match them, and
    // on Windows both must spell short (8.3) folder names out.
    let real =
        |p: &Path| concordia_core::paths::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (workspace, real_project) = (real(&workspace), real(project));
    let stderr = child
        .stderr
        .take()
        .map(|err| std::thread::spawn(move || error_tail(err)));
    let mut diagnostics = Vec::new();
    let mut artifact = None;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            match read_line(&line, &workspace, &real_project) {
                CargoLine::Diagnostic(d) => diagnostics.push(d),
                CargoLine::Artifact {
                    manifest: m, files, ..
                } if same_file(&m, &manifest) => {
                    artifact = pick_artifact(entry.kind, &files).or(artifact);
                }
                _ => {}
            }
        }
    }
    let success = child.wait().map(|s| s.success()).unwrap_or(false);
    let said = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    if !success {
        let errors = diagnostics.iter().filter(|d| d.severity == "error").count();
        // No compiler errors: cargo itself failed (a manifest, a dependency, a missing target).
        let why = if errors == 0 && !said.is_empty() {
            format!("cargo failed: {said}")
        } else {
            format!("the build failed with {errors} error(s)")
        };
        return failed(why, diagnostics);
    }
    let Some(built) = artifact else {
        return failed(
            "cargo built nothing to load: is the crate a cdylib?".into(),
            diagnostics,
        );
    };
    let dest = entry.file();
    let copied = dest
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::copy(&built, &dest));
    if let Err(e) = copied {
        return failed(
            format!("copying the build to {}: {e}", dest.display()),
            diagnostics,
        );
    }
    BuildOutcome {
        module,
        ok: true,
        diagnostics,
        error: None,
        reloaded: false,
    }
}

/// The last lines cargo wrote to stderr that aren't progress (`Compiling …`), for a failure's
/// message.
pub fn error_tail(err: impl std::io::Read) -> String {
    const KEEP: usize = 12;
    let mut last = std::collections::VecDeque::with_capacity(KEEP);
    for line in BufReader::new(err).lines().map_while(Result::ok) {
        let progress = [
            "Compiling",
            "Checking",
            "Downloaded",
            "Downloading",
            "Locking",
            "Updating",
            "Blocking",
            "Finished",
            "Adding",
        ];
        if progress.iter().any(|p| line.trim_start().starts_with(p)) {
            continue;
        }
        if last.len() == KEEP {
            last.pop_front();
        }
        last.push_back(line);
    }
    Vec::from(last).join("\n").trim().to_owned()
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The Cargo workspace root `source` builds in (compiler paths are relative to it).
fn workspace_root(cargo: &Path, source: &Path) -> Result<PathBuf, String> {
    let out = Command::new(cargo)
        .args(["locate-project", "--workspace", "--message-format", "plain"])
        .current_dir(source)
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", cargo.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{} has no Cargo.toml: {}",
            source.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let manifest = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    Ok(manifest
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| source.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cargo_failure_keeps_its_reason_not_its_progress() {
        let err = "   Compiling serde v1.0.0\nerror: failed to load manifest for dependency `x`\n\nCaused by:\n  No such file\n";
        assert_eq!(
            error_tail(err.as_bytes()),
            "error: failed to load manifest for dependency `x`\n\nCaused by:\n  No such file"
        );
    }

    fn wasm() -> ScriptEntry {
        ScriptEntry {
            kind: ScriptKind::Wasm,
            path: "/p/build/hero.wasm".into(),
            source: Some("/p/scripts/hero".into()),
        }
    }

    #[test]
    fn wasm_modules_build_for_wasip2_in_release_and_native_ones_with_dylib() {
        let args = cargo_args(
            &wasm(),
            Path::new("/p/scripts/hero"),
            Path::new("/p/.concordia/build"),
        );
        assert_eq!(
            args.join(" "),
            format!(
                "build --message-format=json --manifest-path {} --target-dir /p/.concordia/build --target wasm32-wasip2 --release",
                Path::new("/p/scripts/hero").join("Cargo.toml").display()
            )
        );
        let native = ScriptEntry {
            kind: ScriptKind::Native,
            ..wasm()
        };
        let args = cargo_args(&native, Path::new("/p/scripts/hero"), Path::new("/t"));
        assert!(args.ends_with(&["--features".to_owned(), "dylib".to_owned()]));
    }

    #[test]
    fn compiler_messages_become_project_relative_diagnostics() {
        let line = r#"{"reason":"compiler-message","message":{"level":"error","message":"cannot find value `x` in this scope\nmore","spans":[{"is_primary":false,"file_name":"other.rs","line_start":1,"column_start":1},{"is_primary":true,"file_name":"game/scripts/hero/src/lib.rs","line_start":12,"column_start":9}]}}"#;
        let read = read_line(line, Path::new("/ws"), Path::new("/ws/game"));
        assert_eq!(
            read,
            CargoLine::Diagnostic(BuildDiagnostic {
                path: "scripts/hero/src/lib.rs".into(),
                line: 12,
                column: 9,
                severity: "error".into(),
                message: "cannot find value `x` in this scope".into(),
            })
        );
    }

    #[test]
    fn notes_unplaced_messages_and_noise_are_skipped() {
        let note =
            r#"{"reason":"compiler-message","message":{"level":"note","message":"n","spans":[]}}"#;
        let summary = r#"{"reason":"compiler-message","message":{"level":"error","message":"aborting","spans":[]}}"#;
        for line in [
            note,
            summary,
            "not json",
            r#"{"reason":"build-finished","success":true}"#,
        ] {
            assert_eq!(
                read_line(line, Path::new("/"), Path::new("/")),
                CargoLine::Other,
                "{line}"
            );
        }
    }

    #[test]
    fn the_artifact_is_the_wasm_or_the_platforms_library() {
        let line = r#"{"reason":"compiler-artifact","manifest_path":"/p/scripts/hero/Cargo.toml","target":{"kind":["rlib","cdylib"]},"filenames":["/t/libhero.rlib","/t/hero.wasm"]}"#;
        let CargoLine::Artifact {
            manifest,
            kinds,
            files,
        } = read_line(line, Path::new("/"), Path::new("/"))
        else {
            panic!("not an artifact");
        };
        assert_eq!(manifest, PathBuf::from("/p/scripts/hero/Cargo.toml"));
        assert_eq!(kinds, ["rlib", "cdylib"]);
        assert_eq!(
            pick_artifact(ScriptKind::Wasm, &files),
            Some("/t/hero.wasm".into())
        );
        let lib = PathBuf::from(format!("/t/libhero.{}", std::env::consts::DLL_EXTENSION));
        assert_eq!(
            pick_artifact(ScriptKind::Native, &[files[0].clone(), lib.clone()]),
            Some(lib)
        );
        assert_eq!(pick_artifact(ScriptKind::Graph, &files), None);
    }

    #[test]
    fn the_module_is_named_by_its_project_path() {
        assert_eq!(module_name(&wasm(), Path::new("/p")), "build/hero.wasm");
    }
}
