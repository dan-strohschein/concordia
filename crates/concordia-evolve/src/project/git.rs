//! Git sources: a pinned revision checked out under `.concordia/evolve/git/<rev>`, with the
//! `git` command line (no network library in the engine).

use std::path::{Path, PathBuf};
use std::process::Command;

use super::ProjectError;
use crate::GitRev;

/// Where a git source's checkout lives: `<root>/.concordia/evolve/git/<rev>`.
pub fn git_checkout_dir(root: &Path, rev: &GitRev) -> PathBuf {
    root.join(".concordia/evolve/git").join(rev.as_str())
}

/// Checks out `url` at `rev` into `dest`, unless `dest` already holds exactly `rev`.
pub(super) fn fetch(url: &str, rev: &GitRev, dest: &Path) -> Result<(), ProjectError> {
    let error = |message: String| ProjectError::Git {
        url: url.to_owned(),
        rev: rev.to_string(),
        message,
    };
    if url.starts_with('-') {
        return Err(error("a repository URL cannot start with '-'".into()));
    }
    if head(dest).as_deref() == Some(rev.as_str()) {
        return Ok(());
    }
    let partial = dest.with_extension("partial");
    let _ = std::fs::remove_dir_all(&partial);
    if let Some(parent) = partial.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error(e.to_string()))?;
    }
    let target = partial.to_string_lossy().into_owned();
    git(
        None,
        &["clone", "--quiet", "--no-checkout", "--", url, &target],
    )
    .map_err(error)?;
    git(
        Some(&partial),
        &["checkout", "--quiet", "--detach", rev.as_str()],
    )
    .map_err(error)?;
    if head(&partial).as_deref() != Some(rev.as_str()) {
        return Err(error("the checkout is not at the pinned revision".into()));
    }
    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&partial, dest).map_err(|e| error(e.to_string()))
}

/// The commit `dir` has checked out, if it is a git work tree.
fn head(dir: &Path) -> Option<String> {
    dir.join(".git").exists().then_some(())?;
    git(Some(dir), &["rev-parse", "HEAD"]).ok()
}

/// Runs git, returning its trimmed stdout or its stderr as the error.
fn git(dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    let output = command
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git ({e}); install git to use git sources"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
