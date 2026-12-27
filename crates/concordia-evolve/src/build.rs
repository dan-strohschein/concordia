//! Building a plugin (`concordia plugin build`, M6 6.3 and 6.6b): `cargo build` of the plugin's
//! crate per module kind (native: `--features dylib`; WASM: `--target wasm32-wasip2 --release`),
//! then the built file copied to the manifest's module path.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{ModuleKind, PluginDir};

/// The WASM plugin target (the `concordia:evolve` world is a WASI 0.2 component).
pub const WASM_TARGET: &str = "wasm32-wasip2";

/// Why a plugin build failed.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// The manifest declares no module of the kind asked for.
    #[error("plugin {id} declares no {kind} [[module]]")]
    NoModule {
        /// The plugin.
        id: String,
        /// What was looked for (`native`, `wasm`, or `native or wasm`).
        kind: &'static str,
    },
    /// The plugin's `Cargo.toml` is missing or has no `[package] name`.
    #[error("{path}: {reason}")]
    Package {
        /// The `Cargo.toml`.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// Running cargo or copying the library failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// Cargo reported an error.
    #[error("cargo build failed for {package} ({status})")]
    Cargo {
        /// The crate.
        package: String,
        /// Its exit status.
        status: std::process::ExitStatus,
    },
}

/// What one module build does: the crate, the cargo command and where the output goes.
#[derive(Debug)]
pub struct ModuleBuild {
    /// The module kind built.
    pub kind: ModuleKind,
    /// The plugin crate's package name.
    pub package: String,
    /// The `cargo build` command.
    pub command: Command,
    /// The file cargo writes.
    pub built: PathBuf,
    /// Where the manifest's module path says it goes.
    pub dest: PathBuf,
}

/// Plans the build of `plugin`'s native module, with cargo's output in `target_dir`.
pub fn plan_native_build(plugin: &PluginDir, target_dir: &Path) -> Result<ModuleBuild, BuildError> {
    plan_build(plugin, ModuleKind::Native, target_dir)
}

/// Plans the build of `plugin`'s module of `kind` (native or WASM), with cargo's output in
/// `target_dir`.
pub fn plan_build(
    plugin: &PluginDir,
    kind: ModuleKind,
    target_dir: &Path,
) -> Result<ModuleBuild, BuildError> {
    let id = plugin.manifest.plugin.id.to_string();
    let label = match kind {
        ModuleKind::Native => "native",
        ModuleKind::Wasm => "wasm",
        ModuleKind::Process => {
            return Err(BuildError::NoModule {
                id,
                kind: "native or wasm",
            });
        }
    };
    let module = plugin
        .manifest
        .modules
        .iter()
        .find(|m| m.kind == kind)
        .ok_or(BuildError::NoModule { id, kind: label })?;
    let package = package_name(&plugin.dir.join("Cargo.toml"))?;
    // Cargo runs in the plugin's folder, so a relative target dir would land under it.
    let target_dir = &std::path::absolute(target_dir)?;
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.args(["build", "-p", &package]);
    let lib = package.replace('-', "_");
    let (built, dest) = if kind == ModuleKind::Native {
        command.args(["--features", "dylib"]);
        let file = format!(
            "{}{lib}.{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_EXTENSION
        );
        (
            target_dir.join("debug").join(file),
            crate::native::library_path(&plugin.dir, &module.path),
        )
    } else {
        command.args(["--target", WASM_TARGET, "--release"]);
        (
            target_dir
                .join(WASM_TARGET)
                .join("release")
                .join(format!("{lib}.wasm")),
            plugin.dir.join(&module.path),
        )
    };
    command
        .arg("--target-dir")
        .arg(target_dir)
        .current_dir(&plugin.dir);
    Ok(ModuleBuild {
        kind,
        built,
        dest,
        package,
        command,
    })
}

/// Builds every native and WASM module of `plugin` and copies each to its module path; returns
/// what was built, in manifest order.
pub fn build_plugin(
    plugin: &PluginDir,
    target_dir: &Path,
) -> Result<Vec<(ModuleKind, PathBuf)>, BuildError> {
    let mut kinds: Vec<ModuleKind> = Vec::new();
    for module in &plugin.manifest.modules {
        if matches!(module.kind, ModuleKind::Native | ModuleKind::Wasm)
            && !kinds.contains(&module.kind)
        {
            kinds.push(module.kind);
        }
    }
    if kinds.is_empty() {
        return Err(BuildError::NoModule {
            id: plugin.manifest.plugin.id.to_string(),
            kind: "native or wasm",
        });
    }
    kinds
        .into_iter()
        .map(|kind| run(plan_build(plugin, kind, target_dir)?).map(|dest| (kind, dest)))
        .collect()
}

/// Runs one planned build and places its output.
fn run(mut build: ModuleBuild) -> Result<PathBuf, BuildError> {
    let status = build.command.status()?;
    if !status.success() {
        return Err(BuildError::Cargo {
            package: build.package,
            status,
        });
    }
    if let Some(parent) = build.dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(&build.built, &build.dest)?;
    Ok(build.dest)
}

/// `[package] name` of the crate at `manifest`.
pub fn package_name(manifest: &Path) -> Result<String, BuildError> {
    let fail = |reason: String| BuildError::Package {
        path: manifest.to_owned(),
        reason,
    };
    let text = std::fs::read_to_string(manifest).map_err(|e| fail(e.to_string()))?;
    let table: toml::Table = toml::from_str(&text).map_err(|e| fail(e.to_string()))?;
    table
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| fail("no [package] name".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PluginManifest;

    fn plugin(dir: &Path, module: &str) -> PluginDir {
        let manifest = PluginManifest::parse(&format!(
            "[plugin]\nid = \"acme.demo\"\nversion = \"0.1.0\"\nconcordia = \"*\"\n\
             evolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"Demo.\"\n{module}"
        ))
        .unwrap();
        PluginDir {
            dir: dir.to_owned(),
            manifest,
        }
    }

    #[test]
    fn native_build_runs_cargo_with_dylib_and_targets_the_module_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"acme-demo\"\n",
        )
        .unwrap();
        let module =
            "[[module]]\nkind = \"native\"\npath = \"build/acme_demo\"\ntargets = [\"runtime\"]\n";
        let target = dir.path().join("t");
        let build = plan_native_build(&plugin(dir.path(), module), &target).unwrap();
        let args: Vec<_> = build
            .command
            .get_args()
            .map(|a| a.to_string_lossy())
            .collect();
        assert_eq!(
            args,
            [
                "build",
                "-p",
                "acme-demo",
                "--features",
                "dylib",
                "--target-dir",
                &*target.to_string_lossy()
            ]
        );
        let ext = std::env::consts::DLL_EXTENSION;
        assert_eq!(
            build.dest,
            dir.path().join(format!("build/acme_demo.{ext}"))
        );
        assert!(build.built.ends_with(format!(
            "debug/{}acme_demo.{ext}",
            std::env::consts::DLL_PREFIX
        )));
    }

    #[test]
    fn native_build_needs_a_native_module_and_a_package() {
        let dir = tempfile::tempdir().unwrap();
        let err = plan_native_build(&plugin(dir.path(), ""), dir.path()).unwrap_err();
        assert!(
            matches!(err, BuildError::NoModule { kind: "native", .. }),
            "{err}"
        );
        let module = "[[module]]\nkind = \"native\"\npath = \"lib\"\ntargets = [\"runtime\"]\n";
        let err = plan_native_build(&plugin(dir.path(), module), dir.path()).unwrap_err();
        assert!(matches!(err, BuildError::Package { .. }), "{err}");
    }

    #[test]
    fn process_modules_have_no_cargo_build() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"acme-demo\"\n",
        )
        .unwrap();
        let module = "[[module]]\nkind = \"process\"\npath = \"bin/gen\"\ntargets = [\"tool\"]\n\
                      gen = { id = \"acme-gen\", kind = \"texture\", extensions = [\"png\"] }\n";
        let err =
            plan_build(&plugin(dir.path(), module), ModuleKind::Process, dir.path()).unwrap_err();
        assert!(
            matches!(
                err,
                BuildError::NoModule {
                    kind: "native or wasm",
                    ..
                }
            ),
            "{err}"
        );
        let err = build_plugin(&plugin(dir.path(), module), dir.path()).unwrap_err();
        assert!(
            matches!(
                err,
                BuildError::NoModule {
                    kind: "native or wasm",
                    ..
                }
            ),
            "{err}"
        );
    }
}
