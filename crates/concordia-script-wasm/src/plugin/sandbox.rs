//! A plugin's filesystem: WASI preopens for its granted project-relative directories, and
//! nothing outside the project (ADR-0141).

use std::path::{Path, PathBuf};

use concordia_evolve::{Capability, Policy};
use wasmtime_wasi::FsPerms;

use crate::wasi::Preopen;

/// The preopens `policy`'s `fs.read` and `fs.write` grants give under project `root`. A granted
/// directory that doesn't exist is skipped; one that resolves outside `root` (a symlink) is an
/// error naming it.
pub(crate) fn preopens(root: &Path, policy: &Policy) -> Result<Vec<Preopen>, String> {
    let writes = policy.dirs(Capability::FsWrite);
    let mut dirs: Vec<(String, FsPerms)> = writes
        .iter()
        .map(|d| (d.clone(), FsPerms::ReadWrite))
        .collect();
    for dir in policy.dirs(Capability::FsRead) {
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
    debug_assert!(!dir.contains(".."), "grants are checked project-relative");
    let path = root.join(dir);
    if !path.is_dir() {
        return Ok(None);
    }
    let real = path
        .canonicalize()
        .map_err(|e| format!("granted directory {dir}: {e}"))?;
    if !real.starts_with(root) {
        return Err(format!(
            "granted directory {dir} resolves outside the project ({}); plugins only reach \
             project directories",
            real.display()
        ));
    }
    Ok(Some(real))
}
