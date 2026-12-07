//! A plugin's filesystem: WASI preopens for its granted project-relative directories, and
//! nothing outside the project (ADR-0141).

use std::path::{Component, Path, PathBuf};

use concordia_evolve::{Capability, Policy};
use wasmtime_wasi::FsPerms;

use crate::wasi::Preopen;

/// The preopens `policy`'s `fs.read` and `fs.write` grants give under project `root`. A granted
/// directory that doesn't exist is skipped; one that resolves outside `root` (a symlink) is an
/// error naming it.
pub(crate) fn preopens(root: &Path, policy: &Policy) -> Result<Vec<Preopen>, String> {
    let writes = policy
        .dirs(Capability::FsWrite)
        .map_err(|e| e.to_string())?;
    let mut dirs: Vec<(String, FsPerms)> = writes
        .iter()
        .map(|d| (d.clone(), FsPerms::ReadWrite))
        .collect();
    for dir in policy.dirs(Capability::FsRead).map_err(|e| e.to_string())? {
        if !writes.contains(&dir) {
            dirs.push((dir, FsPerms::ReadOnly));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    if dirs.is_empty() {
        return Ok(Vec::new());
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("project root {}: {e}", root.display()))?;
    let mut out = Vec::new();
    for (dir, perms) in dirs {
        if let Some(host) = inside(&root, &dir)? {
            let guest = if dir.is_empty() { ".".to_owned() } else { dir };
            out.push(Preopen { host, guest, perms });
        }
    }
    Ok(out)
}

/// `root/dir`, canonical; `None` if it doesn't exist; an error if it leaves `root`.
fn inside(root: &Path, dir: &str) -> Result<Option<PathBuf>, String> {
    if !Path::new(dir)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "granted directory {dir:?} is not a project-relative path; plugins only reach \
             project directories"
        ));
    }
    let path = root.join(dir);
    if !path.is_dir() {
        return Ok(None);
    }
    let real = path
        .canonicalize()
        .map_err(|e| format!("granted directory {dir}: {e}"))?;
    let Ok(rel) = real.strip_prefix(root) else {
        return Err(format!(
            "granted directory {dir} resolves outside the project ({}); plugins only reach \
             project directories",
            real.display()
        ));
    };
    let rel = rel.to_string_lossy().replace('\\', "/");
    if let Some(trust) = concordia_evolve::trust_path_of(&rel) {
        return Err(format!(
            "granted directory {dir} resolves to {trust} ({}); plugins never reach the project \
             root or its trust paths, so grant a narrower folder",
            real.display()
        ));
    }
    Ok(Some(real))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_dirs_join_the_root() {
        let root = std::env::temp_dir();
        for bad in ["../x", "/etc", "a/../../x", "./a"] {
            let err = inside(&root, bad).unwrap_err();
            assert!(err.contains("not a project-relative path"), "{bad}: {err}");
        }
        assert_eq!(inside(&root, "no-such-dir-6-4").unwrap(), None);
    }

    #[test]
    fn the_whole_project_is_never_preopened() {
        let project = tempfile::tempdir().unwrap();
        let mut grants = concordia_evolve::Capabilities::default();
        grants.set(Capability::FsRead, Some(concordia_evolve::Scope::All));
        let policy = Policy::new(
            concordia_evolve_api::PluginId::new("acme.p").unwrap(),
            grants,
        );
        let err = preopens(project.path(), &policy).unwrap_err();
        assert!(err.contains("the project root"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_granted_dir_linking_to_a_trust_path_is_refused() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir_all(root.join(".git/hooks")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::os::unix::fs::symlink(root, root.join("assets/top")).unwrap();
        std::os::unix::fs::symlink(root.join(".git/hooks"), root.join("assets/hooks")).unwrap();
        for (dir, trust) in [("assets/top", "the project root"), ("assets/hooks", ".git")] {
            let err = inside(&root.canonicalize().unwrap(), dir).unwrap_err();
            assert!(err.contains(trust), "{dir}: {err}");
        }
    }
}
