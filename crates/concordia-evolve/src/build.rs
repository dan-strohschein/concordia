//! Building a native plugin (`concordia plugin build`, M6 6.3): `cargo build --features dylib`
//! of the plugin's crate, then the cdylib copied to its manifest's module path.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{ModuleKind, PluginDir};

/// Why a native plugin build failed.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// The manifest declares no native module.
    #[error("plugin {0} declares no native [[module]]")]
    NoNativeModule(String),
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

/// What one build does: the crate, the cargo command and where the library goes.
#[derive(Debug)]
pub struct NativeBuild {
    /// The plugin crate's package name.
    pub package: String,
    /// `cargo build -p <package> --features dylib --target-dir <target_dir>`.
    pub command: Command,
    /// The cdylib cargo writes.
    pub built: PathBuf,
    /// Where the manifest's module path says it goes.
    pub dest: PathBuf,
}

/// Plans the build of `plugin`'s native module, with cargo's output in `target_dir`.
pub fn plan_native_build(plugin: &PluginDir, target_dir: &Path) -> Result<NativeBuild, BuildError> {
    let module = plugin
        .manifest
        .modules
        .iter()
        .find(|m| m.kind == ModuleKind::Native)
        .ok_or_else(|| BuildError::NoNativeModule(plugin.manifest.plugin.id.to_string()))?;
    let package = package_name(&plugin.dir.join("Cargo.toml"))?;
    // Cargo runs in the plugin's folder, so a relative target dir would land under it.
    let target_dir = &std::path::absolute(target_dir)?;
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .args([
            "build",
            "-p",
            &package,
            "--features",
            "dylib",
            "--target-dir",
        ])
        .arg(target_dir)
        .current_dir(&plugin.dir);
    let file = format!(
        "{}{}.{}",
        std::env::consts::DLL_PREFIX,
        package.replace('-', "_"),
        std::env::consts::DLL_EXTENSION
    );
    Ok(NativeBuild {
        built: target_dir.join("debug").join(file),
        dest: crate::native::library_path(&plugin.dir, &module.path),
        package,
        command,
    })
}

/// Builds `plugin`'s native module and copies the library to its module path.
pub fn build_native_plugin(plugin: &PluginDir, target_dir: &Path) -> Result<PathBuf, BuildError> {
    let mut build = plan_native_build(plugin, target_dir)?;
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
fn package_name(manifest: &Path) -> Result<String, BuildError> {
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
        assert!(matches!(err, BuildError::NoNativeModule(_)), "{err}");
        let module = "[[module]]\nkind = \"native\"\npath = \"lib\"\ntargets = [\"runtime\"]\n";
        let err = plan_native_build(&plugin(dir.path(), module), dir.path()).unwrap_err();
        assert!(matches!(err, BuildError::Package { .. }), "{err}");
    }
}
