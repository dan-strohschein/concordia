//! Shared helpers for Concordia's cross-crate and gate tests.

pub mod anim_oracle;
pub mod arena;
pub mod bins;
pub mod canyon;
pub mod caped;
pub mod fixtures_lock;
pub mod gen_assets;
pub mod godot_oracle;
pub mod godot_sample;
pub mod known_gap;
pub mod m3_checker;
pub mod m3_fixture;
pub mod mcp_client;
pub mod object_mask;
pub mod port_gate;
pub mod post_pin;
pub mod quarry;
pub mod reference;
pub mod replays;
pub mod rig_content;
pub mod rig_fixtures;
pub mod rig_gate;
pub mod scene_build;
pub mod shadow_gate;
pub mod sparx;
pub mod studio_gate;
pub mod unreal_bundle;

use std::path::{Path, PathBuf};
use std::process::Command;

/// Repository root (the parent of this package).
pub fn repo_root() -> PathBuf {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tests/ has a parent");
    concordia_core::paths::canonicalize(parent).expect("repo root exists")
}

/// Whether `CONCORDIA_BACKEND`'s device (else this platform's) opens headless; a missing device
/// fails instead of skipping when `CONCORDIA_REQUIRE_GPU=1` (Metal) or `CONCORDIA_REQUIRE_VULKAN=1`
/// (Vulkan) asks for it.
pub fn has_device() -> bool {
    let choice = concordia_rhi_select::BackendChoice::Auto;
    let backend = concordia_rhi_select::choose_from_env(choice).expect("a valid CONCORDIA_BACKEND");
    match concordia_rhi_select::new_headless(backend) {
        Ok(_) => true,
        Err(e) => {
            assert!(
                !concordia_testkit::device_required(backend),
                "no {backend} device: {e}"
            );
            false
        }
    }
}

/// Reads a file relative to the repository root.
pub fn read_repo_file(relative: &str) -> String {
    assert!(!relative.is_empty(), "relative path must not be empty");
    let path = repo_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Parses a TOML file relative to the repository root.
pub fn toml_at(relative: &str) -> toml::Table {
    let text = read_repo_file(relative);
    toml::from_str(&text).unwrap_or_else(|e| panic!("parse {relative}: {e}"))
}

/// Files git would commit: tracked plus untracked-but-not-ignored.
pub fn tracked_files() -> Vec<String> {
    let output = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(repo_root())
        .output()
        .expect("git is installed");
    assert!(output.status.success(), "git ls-files failed");
    String::from_utf8(output.stdout)
        .expect("utf-8 paths")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Copies `examples/<name>` into `to`, skipping engine state (`.concordia/`), so a test works on a
/// fresh project with the example's committed files.
pub fn copy_example(name: &str, to: &std::path::Path) -> std::io::Result<()> {
    assert!(
        !name.is_empty() && !name.contains(['/', '.']),
        "invalid example {name:?}"
    );
    copy_project(&repo_root().join("examples").join(name), to)
}

/// Copies the project at `from` into `to`, skipping engine state (`.concordia/`).
pub fn copy_project(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    copy_project_skipping(from, to, &[".concordia"])
}

/// Copies the project at `from` into `to`, skipping entries named in `skip` at any depth.
pub fn copy_project_skipping(
    from: &std::path::Path,
    to: &std::path::Path,
    skip: &[&str],
) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if skip.iter().any(|s| name == *s) {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type()?.is_dir() {
            copy_project_skipping(&entry.path(), &target, skip)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Gate test-binary prefix for a milestone: `M-1` → `m_minus1`, `M3` → `m3`.
pub fn gate_prefix(milestone: &str) -> Result<String, String> {
    let number = milestone
        .strip_prefix('M')
        .filter(|n| !n.is_empty())
        .ok_or_else(|| format!("milestone must look like M<n>, got {milestone:?}"))?;
    let digits = number.strip_prefix('-').unwrap_or(number);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!(
            "milestone number must be an integer, got {milestone:?}"
        ));
    }
    Ok(format!("m{}", number.replace('-', "_minus")))
}

/// Path to a built WASM fixture, or an error naming the command that builds it.
pub fn wasm_fixture_path(name: &str) -> Result<PathBuf, String> {
    fixture_path(
        name,
        "CONCORDIA_WASM_FIXTURES_DIR",
        "target/wasm-fixtures/wasm32-wasip2/release",
        "wasm",
        "just wasm",
    )
}

/// Path to a built native module library fixture (`<name>.dylib`, `.so` or `.dll`), or an
/// error naming the command that builds it.
pub fn native_fixture_path(name: &str) -> Result<PathBuf, String> {
    fixture_path(
        name,
        "CONCORDIA_NATIVE_FIXTURES_DIR",
        "target/native-fixtures/out",
        std::env::consts::DLL_EXTENSION,
        "just native-fixtures",
    )
}

/// `<dir>/<name>.<extension>`, where `dir` is `env` or `default` under the repo root.
fn fixture_path(
    name: &str,
    env: &str,
    default: &str,
    extension: &str,
    recipe: &str,
) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains(['/', '.']) {
        return Err(format!("invalid fixture name {name:?}"));
    }
    let dir = std::env::var_os(env)
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join(default));
    let path = dir.join(format!("{name}.{extension}"));
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "fixture missing: {} (run `{recipe}`)",
            path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{gate_prefix, native_fixture_path};

    #[test]
    fn missing_native_fixture_error_names_the_fix() {
        let err = native_fixture_path("does_not_exist").unwrap_err();
        assert!(err.contains("just native-fixtures"), "{err}");
        assert!(err.contains(std::env::consts::DLL_EXTENSION), "{err}");
        assert!(native_fixture_path("../escape").is_err());
    }

    #[test]
    fn gate_prefix_of_m_minus1_is_m_minus1() {
        assert_eq!(gate_prefix("M-1").unwrap(), "m_minus1");
    }

    #[test]
    fn gate_prefix_of_m3_is_m3() {
        assert_eq!(gate_prefix("M3").unwrap(), "m3");
    }

    #[test]
    fn gate_prefix_rejects_malformed_milestones() {
        for bad in ["", "M", "3", "Mx", "M-"] {
            assert!(gate_prefix(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
