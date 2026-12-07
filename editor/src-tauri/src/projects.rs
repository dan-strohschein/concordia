//! Opening, switching and closing projects (ADR-0382; M18 18.13). The editor relaunches itself on
//! the new project (or none, for the start screen); the new process waits for this one to exit
//! before it starts its engine, so a project reopened in place never meets its old engine.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// `dir` as a project folder: it exists and holds a `concordia.toml`. Returns it canonicalised.
pub fn check_project(dir: &Path) -> Result<PathBuf, String> {
    let dir = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.join("concordia.toml").is_file() {
        return Err(format!(
            "{} is not a Concordia project (it has no concordia.toml)",
            dir.display()
        ));
    }
    Ok(dir)
}

/// The arguments the relaunched editor gets: the project (none for the start screen) and this
/// process to wait for.
pub fn relaunch_args(project: Option<&Path>, wait_for: u32) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(project) = project {
        args.push("--project".into());
        args.push(project.as_os_str().to_owned());
    }
    args.push("--wait-for-pid".into());
    args.push(wait_for.to_string().into());
    args
}

/// Waits until process `pid` has exited, or `limit` passes; true if it exited.
pub fn wait_for_exit(pid: u32, limit: Duration) -> bool {
    let start = Instant::now();
    while alive(pid) {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Whether process `pid` is still running (`ps -p`, as the bench reads process memory).
fn alive(pid: u32) -> bool {
    std::process::Command::new("ps")
        .args(["-p", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Project → Open Project…: the system folder picker; the chosen folder must be a project.
#[tauri::command]
pub async fn pick_project(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(picked) = app
        .dialog()
        .file()
        .set_title("Open Project")
        .blocking_pick_folder()
    else {
        return Ok(None);
    };
    let dir = picked.into_path().map_err(|e| e.to_string())?;
    check_project(&dir).map(|dir| Some(dir.display().to_string()))
}

/// Relaunches the editor on `project` (none: the start screen) and exits this one. The page has
/// already asked about unsaved changes and shown its loading dialog.
#[tauri::command]
pub fn switch_project(app: tauri::AppHandle, project: Option<String>) -> Result<(), String> {
    let project = project.map(|p| check_project(Path::new(&p))).transpose()?;
    let exe = std::env::current_exe().map_err(|e| format!("finding the editor: {e}"))?;
    std::process::Command::new(exe)
        .args(relaunch_args(project.as_deref(), std::process::id()))
        .spawn()
        .map_err(|e| format!("relaunching the editor: {e}"))?;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_manifest_is_a_project() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), "[project]\n").unwrap();
        assert_eq!(
            check_project(dir.path()),
            Ok(std::fs::canonicalize(dir.path()).unwrap())
        );
    }

    #[test]
    fn a_folder_without_a_manifest_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let err = check_project(dir.path()).unwrap_err();
        assert!(err.contains("not a Concordia project"), "{err}");
        assert!(check_project(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn the_relaunch_names_the_project_and_the_process_to_wait_for() {
        let args = relaunch_args(Some(Path::new("/games/lamplight")), 42);
        assert_eq!(
            args,
            ["--project", "/games/lamplight", "--wait-for-pid", "42"].map(OsString::from)
        );
        assert_eq!(
            relaunch_args(None, 7),
            ["--wait-for-pid", "7"].map(OsString::from)
        );
    }

    #[test]
    fn waiting_ends_when_the_process_exits() {
        let mut child = std::process::Command::new("sleep")
            .arg("0.3")
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(
            !wait_for_exit(pid, Duration::from_millis(50)),
            "still running"
        );
        let reaper = std::thread::spawn(move || child.wait());
        assert!(wait_for_exit(pid, Duration::from_secs(5)));
        reaper.join().unwrap().unwrap();
    }
}
