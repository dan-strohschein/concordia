//! What never ships: editor and agent folders, sidecars (import settings and provenance) and the
//! manifest's editor-only keys.

use std::collections::BTreeSet;

use crate::error::PackageError;
use crate::plugins::Plugins;

/// Folders whose files never ship, wherever a reference points (besides `[studio] dir`).
const EDITOR_DIRS: &[&str] = &["studio", "target", "node_modules"];

/// Manifest tables that only tools read: Agent Studio, generators, import formats and packaging.
const EDITOR_TABLES: &[&str] = &["studio", "gen", "import", "package"];

/// The project files the cook leaves out whatever names them.
#[derive(Debug, Clone)]
pub(crate) struct EditorOnly {
    /// The Studio folder (`[studio] dir`, `studio` by default).
    studio: String,
    /// Folders of the plugins that don't ship.
    plugins: Vec<String>,
    /// Module builds: the pack holds them precompiled, or the player links them.
    modules: BTreeSet<String>,
}

impl EditorOnly {
    /// The rules for a project whose manifest is `manifest`, whose module builds are `modules`.
    pub(crate) fn new(
        manifest: &toml::Table,
        plugins: &Plugins,
        modules: BTreeSet<String>,
    ) -> Self {
        let studio = manifest
            .get("studio")
            .and_then(|s| s.get("dir"))
            .and_then(|d| d.as_str())
            .unwrap_or("studio")
            .trim_end_matches('/')
            .to_owned();
        Self {
            studio,
            plugins: plugins.left_out_dirs.clone(),
            modules,
        }
    }

    /// Whether `rel` (project-relative, `/`-separated) is editor-only: a hidden file or folder
    /// (`.claude`, `.concordia`, `.git`), a Studio or build folder, a sidecar, a module build, or
    /// part of a plugin that doesn't ship.
    pub(crate) fn covers(&self, rel: &str) -> bool {
        let first = rel.split('/').next().unwrap_or_default();
        rel.split('/').any(|s| s.starts_with('.'))
            || EDITOR_DIRS.contains(&first)
            || within(rel, &self.studio)
            || self.plugins.iter().any(|dir| within(rel, dir))
            || self.modules.contains(rel)
            || rel.ends_with(concordia_assets::Sidecar::SUFFIX)
    }
}

/// Whether `rel` is `dir` or inside it.
pub(super) fn within(rel: &str, dir: &str) -> bool {
    rel.strip_prefix(dir)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `concordia.toml` as the player reads it: without the editor tables, without each
/// `[[scripts.module]]`'s `source` (the crate Build & Reload builds), and with only the plugins
/// that ship enabled.
pub(crate) fn player_manifest(
    manifest: &toml::Table,
    plugins: &Plugins,
) -> Result<String, PackageError> {
    let mut table = manifest.clone();
    for key in EDITOR_TABLES {
        table.remove(*key);
    }
    if let Some(modules) = table
        .get_mut("scripts")
        .and_then(|s| s.get_mut("module"))
        .and_then(|m| m.as_array_mut())
    {
        for module in modules.iter_mut().filter_map(|m| m.as_table_mut()) {
            module.remove("source");
        }
    }
    plugins.rewrite(&mut table);
    toml::to_string(&table).map_err(|e| PackageError::Cook(format!("concordia.toml: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_files_are_covered() {
        let rules = EditorOnly::new(
            &toml::Table::new(),
            &Plugins::default(),
            BTreeSet::from(["build/rules.wasm".to_owned()]),
        );
        for rel in [
            ".claude/settings.json",
            "a/.concordia/ddc/x",
            "studio/skills/x/SKILL.md",
            "textures/a.png.import.ron",
            "build/rules.wasm",
        ] {
            assert!(rules.covers(rel), "{rel}");
        }
        for rel in [
            "scenes/main.scene.ron",
            "studio_lights/a.ron",
            "textures/a.png",
        ] {
            assert!(!rules.covers(rel), "{rel}");
        }
    }

    #[test]
    fn the_player_manifest_drops_editor_keys() {
        let manifest: toml::Table = toml::from_str(
            "[project]\nname = \"g\"\n[studio]\n[gen]\n[package]\nicon = \"art/icon.png\"\n[[scripts.module]]\nkind = \"wasm\"\npath = \"b.wasm\"\nsource = \"scripts/r\"\n",
        )
        .unwrap();
        let text = player_manifest(&manifest, &Plugins::default()).unwrap();
        assert!(!text.contains("studio") && !text.contains("gen") && !text.contains("source"));
        assert!(!text.contains("icon"), "the packager's keys stay behind");
        assert!(text.contains("b.wasm") && text.contains("name = \"g\""));
    }
}
