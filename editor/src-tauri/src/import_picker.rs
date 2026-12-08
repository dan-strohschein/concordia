//! File → Import…: the system file picker for an import's source, and the check that the file
//! picked marks a source folder the engine imports (`import.scan` reads the folder).

use std::path::{Path, PathBuf};

/// The engines the editor imports from, by the engine's import format name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportSource {
    /// A Godot 4 project folder.
    Godot,
    /// A bundle written by the ConcordiaExporter Unreal plugin.
    Unreal,
}

impl ImportSource {
    /// The file that marks a source folder.
    pub fn marker(self) -> &'static str {
        match self {
            Self::Godot => "project.godot",
            Self::Unreal => "bundle.json",
        }
    }

    /// What the marked folder is, for messages.
    fn kind(self) -> &'static str {
        match self {
            Self::Godot => "Godot project",
            Self::Unreal => "Unreal export bundle",
        }
    }

    /// The picker's title and file filter.
    fn picker(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Godot => ("Import Godot Project", &["godot"]),
            Self::Unreal => ("Import Unreal Bundle", &["json"]),
        }
    }
}

/// The source folder `picked` marks, or why it isn't one `source` imports.
pub fn source_folder(source: ImportSource, picked: &Path) -> Result<PathBuf, String> {
    let marker = source.marker();
    if picked.file_name().and_then(|n| n.to_str()) != Some(marker) {
        return Err(format!(
            "{} is not a {}: pick its {marker}",
            picked.display(),
            source.kind()
        ));
    }
    if !picked.is_file() {
        return Err(format!("{} is not a file", picked.display()));
    }
    match picked.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => Ok(folder.to_owned()),
        _ => Err(format!("{} has no folder", picked.display())),
    }
}

/// Shows the system file picker for `source`'s marker file; the source folder, absolute, or
/// `None` when cancelled.
#[tauri::command]
pub async fn pick_import_source(
    app: tauri::AppHandle,
    source: ImportSource,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (title, extensions) = source.picker();
    let picked = app
        .dialog()
        .file()
        .set_title(title)
        .add_filter(source.kind(), extensions)
        .blocking_pick_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    source_folder(source, &path).map(|folder| Some(folder.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(file: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(file);
        std::fs::write(&path, "x").unwrap();
        (dir, path)
    }

    #[test]
    fn a_marker_file_names_its_folder() {
        let (dir, godot) = with("project.godot");
        assert_eq!(
            source_folder(ImportSource::Godot, &godot).unwrap(),
            dir.path()
        );
        let (dir, unreal) = with("bundle.json");
        assert_eq!(
            source_folder(ImportSource::Unreal, &unreal).unwrap(),
            dir.path()
        );
    }

    #[test]
    fn other_files_are_refused_with_what_to_pick() {
        let (_dir, other) = with("level.tscn");
        let err = source_folder(ImportSource::Godot, &other).unwrap_err();
        assert!(err.contains("pick its project.godot"), "{err}");
        let (_dir, godot) = with("project.godot");
        let err = source_folder(ImportSource::Unreal, &godot).unwrap_err();
        assert!(err.contains("Unreal export bundle"), "{err}");
        let err = source_folder(ImportSource::Godot, Path::new("/nowhere/project.godot"));
        assert!(err.unwrap_err().contains("not a file"));
    }

    #[test]
    fn sources_read_as_the_engine_names_them() {
        let s: ImportSource = serde_json::from_str("\"unreal\"").unwrap();
        assert_eq!(s, ImportSource::Unreal);
        assert!(serde_json::from_str::<ImportSource>("\"unity\"").is_err());
    }
}
