//! Plugin folders written project-relative, with `/` separators (`..` may reach a sibling).

use std::path::{Component, Path};

use super::ProjectError;

/// `target` relative to `root` (both absolute and normalized), `/`-separated.
pub fn project_relative(root: &Path, target: &Path) -> Result<String, ProjectError> {
    let bad = |reason| ProjectError::Path {
        path: target.to_path_buf(),
        reason,
    };
    let base: Vec<Component<'_>> = root.components().collect();
    let goal: Vec<Component<'_>> = target.components().collect();
    let common = base.iter().zip(&goal).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return Err(bad("is on another drive or root than the project"));
    }
    if common == goal.len() {
        return Err(bad(
            "is the project folder or one above it, not a plugin folder",
        ));
    }
    let ups = std::iter::repeat_n("..", base.len() - common);
    let downs = goal[common..]
        .iter()
        .map(|c| c.as_os_str().to_str().ok_or(()))
        .collect::<Result<Vec<_>, ()>>()
        .map_err(|()| bad("is not valid UTF-8"))?;
    Ok(ups.chain(downs).collect::<Vec<_>>().join("/"))
}
