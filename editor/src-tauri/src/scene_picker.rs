//! The system file picker, opened in the project folder, whose answer must be a file inside the
//! project (the engine opens project-relative paths only): Open Scene's "Browse…" and a
//! material's texture slots.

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
        let path = self.inside(picked)?;
        if !path.ends_with(".scene.ron") {
            return Err(format!(
                "{} is not a scene (a .scene.ron file)",
                picked.display()
            ));
        }
        Ok(path)
    }

    /// `picked` as a project-relative image path (`textures/a.png`), or why it can't be one.
    pub fn relative_image(&self, picked: &Path) -> Result<String, String> {
        let path = self.inside(picked)?;
        let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        if !extension.is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.as_str())) {
            return Err(format!(
                "{} is not an image ({})",
                picked.display(),
                IMAGE_EXTENSIONS.join(", ")
            ));
        }
        Ok(path)
    }

    /// `picked` as a project-relative path with `/` separators, or why it isn't inside the project.
    fn inside(&self, picked: &Path) -> Result<String, String> {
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
        Ok(parts.join("/"))
    }
}

/// The image files the engine imports as textures.
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "hdr"];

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

/// Shows the system file picker in the project folder for an image; the chosen image,
/// project-relative, or `None` when cancelled.
#[tauri::command]
pub async fn pick_image(
    app: tauri::AppHandle,
    picker: tauri::State<'_, ScenePicker>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_title("Choose Image")
        .set_directory(picker.project())
        .add_filter("Image", IMAGE_EXTENSIONS)
        .blocking_pick_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    picker.relative_image(&path).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, ScenePicker) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("levels/deep")).unwrap();
        std::fs::write(dir.path().join("levels/deep/b.scene.ron"), "").unwrap();
        std::fs::write(dir.path().join("notes.ron"), "").unwrap();
        std::fs::create_dir_all(dir.path().join("textures")).unwrap();
        std::fs::write(dir.path().join("textures/rust.PNG"), "").unwrap();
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

    #[test]
    fn an_image_inside_the_project_becomes_project_relative() {
        let (dir, picker) = project();
        assert_eq!(
            picker.relative_image(&dir.path().join("textures/rust.PNG")),
            Ok("textures/rust.PNG".to_owned())
        );
    }

    #[test]
    fn a_file_that_is_not_an_image_is_refused() {
        let (dir, picker) = project();
        let err = picker
            .relative_image(&dir.path().join("notes.ron"))
            .unwrap_err();
        assert!(err.contains("not an image"), "{err}");
        let other = tempfile::tempdir().unwrap();
        let outside = other.path().join("x.png");
        std::fs::write(&outside, "").unwrap();
        assert!(
            picker
                .relative_image(&outside)
                .unwrap_err()
                .contains("outside the project")
        );
    }
}
