//! Open Scene's "Browse…": the system file picker, opened in the project folder, whose answer
//! must be a scene inside the project (the engine opens project-relative paths only).

use std::path::{Component, Path, PathBuf};

/// The project folder the picker opens in and keeps answers inside.
#[derive(Debug)]
pub struct ScenePicker {
    project: PathBuf,
}

impl ScenePicker {
    /// A picker for `project` (canonicalised when it exists, so symlinked folders compare equal).
    pub fn new(project: &Path) -> Self {
        let project = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_owned());
        Self { project }
    }

    /// The folder the picker opens in.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// `picked` as a project-relative scene path (`scenes/a.scene.ron`), or why it can't be one.
    pub fn relative(&self, picked: &Path) -> Result<String, String> {
        let picked = std::fs::canonicalize(picked).unwrap_or_else(|_| picked.to_owned());
        let inside = picked.strip_prefix(&self.project).map_err(|_| {
            format!(
                "{} is outside the project ({})",
                picked.display(),
                self.project.display()
            )
        })?;
        let parts = inside
            .components()
            .map(|c| match c {
                Component::Normal(part) => part
                    .to_str()
                    .ok_or_else(|| format!("{} is not valid UTF-8", picked.display())),
                _ => Err(format!(
                    "{} is not a plain path inside the project",
                    picked.display()
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let path = parts.join("/");
        if !path.ends_with(".scene.ron") {
            return Err(format!(
                "{} is not a scene (a .scene.ron file)",
                picked.display()
            ));
        }
        Ok(path)
    }
}

/// Shows the system file picker in the project folder; the chosen scene, project-relative, or
/// `None` when cancelled.
#[tauri::command]
pub async fn pick_scene(
    app: tauri::AppHandle,
    picker: tauri::State<'_, ScenePicker>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_title("Open Scene")
        .set_directory(picker.project())
        .add_filter("Scene", &["ron"])
        .blocking_pick_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    picker.relative(&path).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, ScenePicker) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("levels/deep")).unwrap();
        std::fs::write(dir.path().join("levels/deep/b.scene.ron"), "").unwrap();
        std::fs::write(dir.path().join("notes.ron"), "").unwrap();
        let picker = ScenePicker::new(dir.path());
        (dir, picker)
    }

    #[test]
    fn a_scene_inside_the_project_becomes_project_relative() {
        let (dir, picker) = project();
        assert_eq!(
            picker.relative(&dir.path().join("levels/deep/b.scene.ron")),
            Ok("levels/deep/b.scene.ron".to_owned())
        );
    }

    #[test]
    fn a_file_outside_the_project_is_refused() {
        let (_dir, picker) = project();
        let other = tempfile::tempdir().unwrap();
        let outside = other.path().join("x.scene.ron");
        std::fs::write(&outside, "").unwrap();
        let err = picker.relative(&outside).unwrap_err();
        assert!(err.contains("outside the project"), "{err}");
    }

    #[test]
    fn a_file_that_is_not_a_scene_is_refused() {
        let (dir, picker) = project();
        let err = picker.relative(&dir.path().join("notes.ron")).unwrap_err();
        assert!(err.contains("not a scene"), "{err}");
    }

    #[test]
    fn a_path_climbing_out_through_dotdot_is_refused() {
        let (dir, picker) = project();
        let sneaky = dir.path().join("levels/../../elsewhere.scene.ron");
        assert!(picker.relative(&sneaky).is_err());
    }
}
