//! What never ships: editor and agent folders, sidecars (import settings and provenance) and the
//! manifest's editor-only keys.

use crate::error::PackageError;

/// Folders whose files never ship, wherever a reference points (besides `[studio] dir`).
const EDITOR_DIRS: &[&str] = &["studio", "target", "node_modules"];

/// Manifest tables that only tools read: Agent Studio, generators and import formats.
const EDITOR_TABLES: &[&str] = &["studio", "gen", "import"];

/// The project files the cook leaves out whatever names them.
#[derive(Debug, Clone)]
pub(crate) struct EditorOnly {
    /// The Studio folder (`[studio] dir`, `studio` by default).
    studio: String,
}

impl EditorOnly {
    /// The rules for a project whose manifest is `manifest`.
    pub(crate) fn new(manifest: &toml::Table) -> Self {
        let studio = manifest
            .get("studio")
            .and_then(|s| s.get("dir"))
            .and_then(|d| d.as_str())
            .unwrap_or("studio")
            .trim_end_matches('/')
            .to_owned();
        Self { studio }
    }

    /// Whether `rel` (project-relative, `/`-separated) is editor-only: a hidden file or folder
    /// (`.claude`, `.concordia`, `.git`), a Studio or build folder, or a sidecar.
    pub(crate) fn covers(&self, rel: &str) -> bool {
        let first = rel.split('/').next().unwrap_or_default();
        rel.split('/').any(|s| s.starts_with('.'))
            || EDITOR_DIRS.contains(&first)
            || rel == self.studio
            || rel.starts_with(&format!("{}/", self.studio))
            || rel.ends_with(concordia_assets::Sidecar::SUFFIX)
    }
}

/// `concordia.toml` as the player reads it: without the editor tables, and without each
/// `[[scripts.module]]`'s `source` (the crate Build & Reload builds).
pub(crate) fn player_manifest(manifest: &toml::Table) -> Result<String, PackageError> {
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
    toml::to_string(&table).map_err(|e| PackageError::Cook(format!("concordia.toml: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_files_are_covered() {
        let rules = EditorOnly::new(&toml::Table::new());
        for rel in [
            ".claude/settings.json",
            "a/.concordia/ddc/x",
            "studio/skills/x/SKILL.md",
            "textures/a.png.import.ron",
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
            "[project]\nname = \"g\"\n[studio]\n[gen]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"b.wasm\"\nsource = \"scripts/r\"\n",
        )
        .unwrap();
        let text = player_manifest(&manifest).unwrap();
        assert!(!text.contains("studio") && !text.contains("gen") && !text.contains("source"));
        assert!(text.contains("b.wasm") && text.contains("name = \"g\""));
    }
}
