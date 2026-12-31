//! Locating (and building once) workspace binaries for end-to-end tests.
//!
//! The build selects the same targets as the workspace test build
//! (`--workspace --tests`), so dependency features unify identically and,
//! after `cargo nextest run --workspace`, the build is a no-op instead of a
//! partial recompile of the dependency tree.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use crate::repo_root;

/// Binaries the end-to-end tests run.
const BINS: [&str; 3] = ["concordia-mcp", "concordia", "concordia-player"];

fn ensure_built() {
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        let mut args = vec!["build", "-q", "--workspace", "--tests"];
        for bin in BINS {
            args.extend(["--bin", bin]);
        }
        cargo(&args);
    });
}

/// Runs cargo with `args` in the repository; panics if it fails.
fn cargo(args: &[&str]) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut command = Command::new(cargo);
    // The test's own package variables (`CARGO_MANIFEST_DIR`, `CARGO_PKG_*`, ...) aren't set
    // for the workspace build; a build script tracking them (`ring`'s
    // `rerun-if-env-changed=CARGO_MANIFEST_DIR`) would otherwise see them change and
    // rebuild, relinking test binaries under the running suite.
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(is_package_variable) {
            command.env_remove(key);
        }
    }
    let status = command
        .args(args)
        .current_dir(repo_root())
        .status()
        .unwrap_or_else(|e| panic!("cannot run cargo {}: {e}", args.join(" ")));
    assert!(status.success(), "cargo {} failed", args.join(" "));
}

/// Whether `key` is one Cargo sets for a running test or build script, not for a build.
fn is_package_variable(key: &str) -> bool {
    const EXACT: [&str; 7] = [
        "CARGO_MANIFEST_DIR",
        "CARGO_MANIFEST_PATH",
        "CARGO_CRATE_NAME",
        "CARGO_BIN_NAME",
        "CARGO_PRIMARY_PACKAGE",
        "CARGO_TARGET_TMPDIR",
        "OUT_DIR",
    ];
    EXACT.contains(&key) || key.starts_with("CARGO_PKG_") || key.starts_with("CARGO_BIN_EXE_")
}

/// Path of a built workspace binary (debug profile).
pub fn workspace_bin(bin: &str) -> PathBuf {
    assert!(BINS.contains(&bin), "{bin} is not one of {BINS:?}");
    ensure_built();
    built(bin)
}

/// The player of a `--dev` package (it serves the Engine API), built for a private port gate.
pub fn concordia_player_dev_bin() -> PathBuf {
    let bin = "concordia-player-dev";
    cargo(&[
        "build",
        "-q",
        "-p",
        "concordia-player",
        "--features",
        "dev",
        "--bin",
        bin,
    ]);
    built(bin)
}

/// The dedicated server, built alone: in a workspace build its crates share their features with the
/// player's, and it links the renderer it must do without. It has a target folder of its own, as
/// building the workspace's tests puts that other server in the shared one.
pub fn concordia_server_bin() -> PathBuf {
    let bin = "concordia-server";
    let target = target_dir().join("lean-server");
    let folder = target.to_str().expect("a UTF-8 target folder");
    cargo(&[
        "build",
        "-q",
        "-p",
        bin,
        "--bin",
        bin,
        "--target-dir",
        folder,
    ]);
    built_in(&target, bin)
}

/// Where cargo put the binary `bin` (debug profile).
fn built(bin: &str) -> PathBuf {
    built_in(&target_dir(), bin)
}

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| repo_root().join("target"), PathBuf::from)
}

fn built_in(target: &std::path::Path, bin: &str) -> PathBuf {
    let path = target
        .join("debug")
        .join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    assert!(path.is_file(), "{} was not built", path.display());
    path
}

/// The `concordia-mcp` binary.
pub fn concordia_mcp_bin() -> PathBuf {
    workspace_bin("concordia-mcp")
}

/// The stock player binary.
pub fn concordia_player_bin() -> PathBuf {
    workspace_bin("concordia-player")
}

/// The `concordia` CLI binary.
pub fn concordia_bin() -> PathBuf {
    workspace_bin("concordia")
}

#[cfg(test)]
mod tests {
    use super::is_package_variable;

    #[test]
    fn package_variables_are_dropped_and_build_settings_kept() {
        for key in [
            "CARGO_MANIFEST_DIR",
            "CARGO_PKG_NAME",
            "CARGO_BIN_EXE_concordia",
        ] {
            assert!(is_package_variable(key), "{key}");
        }
        for key in [
            "CARGO_TARGET_DIR",
            "CARGO_HOME",
            "CARGO_BUILD_JOBS",
            "CARGO",
            "PATH",
        ] {
            assert!(!is_package_variable(key), "{key}");
        }
    }
}
