//! Finding licence files in a source folder.

use std::path::{Path, PathBuf};

use crate::error::{PackageError, io};

/// How licence files' names start, in lower case.
const STEMS: &[&str] = &[
    "license",
    "licence",
    "unlicense",
    "copying",
    "copyright",
    "notice",
    "ofl",
];

/// Extensions of files that hold text, not code or data that happens to be about licences.
const TEXT_EXTENSIONS: &[&str] = &["", "txt", "md", "lib", "html"];

/// Folders that never hold what a player links.
const SKIPPED_DIRS: &[&str] = &[
    "tests",
    "test",
    "examples",
    "benches",
    "target",
    "node_modules",
];

/// Font file extensions.
const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "woff", "woff2"];

/// Every file under `dir` that ships with it (no tests, examples, build or hidden folders),
/// relative to it, sorted.
fn files(dir: &Path) -> Result<Vec<PathBuf>, PackageError> {
    let mut found = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let at = dir.join(&rel);
        for entry in std::fs::read_dir(&at).map_err(|e| io(&at, e))? {
            let entry = entry.map_err(|e| io(&at, e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().map_err(|e| io(&at, e))?;
            if kind.is_file() {
                found.push(rel.join(name));
            } else if kind.is_dir() && !name.starts_with('.') && !SKIPPED_DIRS.contains(&&*name) {
                stack.push(rel.join(name));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Whether `path` names a licence file (`LICENSE-MIT`, `COPYING.LIB`, a file in `LICENSES/`).
pub(crate) fn is_licence(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let named = STEMS.iter().any(|stem| name.starts_with(stem));
    // `LICENSE-Apache-2.0_WITH_LLVM-exception` has no extension, only a version number.
    let extension = match name.rsplit_once('.') {
        Some((_, e)) if e.starts_with(|c: char| c.is_ascii_digit()) => "",
        Some((_, e)) => e,
        None => "",
    };
    let in_licences = path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|d| d == "LICENSES");
    (named || in_licences) && TEXT_EXTENSIONS.contains(&extension)
}

fn is_font(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| FONT_EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

/// The licence files under `dir`, relative to it, sorted.
pub(super) fn licence_files(dir: &Path) -> Result<Vec<PathBuf>, PackageError> {
    Ok(files(dir)?.into_iter().filter(|f| is_licence(f)).collect())
}

/// The folders under `dir` that hold fonts, relative to it, each with the licence files in it.
pub(super) fn font_folders(dir: &Path) -> Result<Vec<(PathBuf, Vec<PathBuf>)>, PackageError> {
    let files = files(dir)?;
    let folder = |f: &PathBuf| f.parent().unwrap_or(Path::new("")).to_owned();
    let mut folders: Vec<PathBuf> = files.iter().filter(|f| is_font(f)).map(folder).collect();
    folders.dedup();
    Ok(folders
        .into_iter()
        .map(|dir| {
            let licences = files
                .iter()
                .filter(|f| folder(f) == dir && is_licence(f))
                .cloned()
                .collect();
            (dir, licences)
        })
        .collect())
}
