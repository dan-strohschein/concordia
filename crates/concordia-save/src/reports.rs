//! A script's report files in the user folder (M21 21.58, ADR-0493; Unreal's `IPlatformFile`
//! and `FFileHelper::SaveStringToFile` over `ProjectSavedDir`): every path is a checked relative
//! path, links are never followed, and files are written atomically.

use std::path::{Path, PathBuf};

use concordia_core::fs::{Visibility, write_atomically};
use concordia_script_protocol::report::{
    MAX_DEPTH, MAX_LISTED, ReportOp, UserFiles, check_report_path, check_user_path,
};
use concordia_script_protocol::save::check_name;

use crate::{SaveError, SaveStore};

impl SaveStore {
    /// The absolute file a user-folder path names (the path is checked).
    pub fn user_path(&self, path: &str) -> Result<PathBuf, SaveError> {
        check_user_path(path).map_err(SaveError::Invalid)?;
        Ok(path
            .split('/')
            .fold(self.folder().root().to_path_buf(), |at, part| at.join(part)))
    }

    /// Carries out a report write; a capture writes nothing here (its PNG comes from the
    /// renderer through [`SaveStore::write_report`]).
    pub fn apply_report(&self, op: &ReportOp) -> Result<(), SaveError> {
        op.check().map_err(SaveError::Invalid)?;
        match op {
            ReportOp::MakeDir { path } => {
                let dir = self.user_path(path)?;
                std::fs::create_dir_all(&dir).map_err(|e| SaveError::io(&dir, e))
            }
            ReportOp::Write { path, bytes } => self.write_report(path, bytes),
            ReportOp::Copy { from, to } => {
                let source = self.user_path(from)?;
                let meta =
                    std::fs::symlink_metadata(&source).map_err(|e| SaveError::io(&source, e))?;
                if !meta.is_file() {
                    return Err(SaveError::Invalid(format!("copy: {from:?} is not a file")));
                }
                let bytes = std::fs::read(&source).map_err(|e| SaveError::io(&source, e))?;
                self.write_report(to, &bytes)
            }
            ReportOp::Capture { .. } => Ok(()),
        }
    }

    /// Writes `bytes` to the report file `path`, atomically, making its folders.
    pub fn write_report(&self, path: &str, bytes: &[u8]) -> Result<(), SaveError> {
        check_report_path(path).map_err(SaveError::Invalid)?;
        let file = self.user_path(path)?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| SaveError::io(dir, e))?;
        }
        write_atomically(&file, bytes, Visibility::Default).map_err(|e| SaveError::io(&file, e))
    }

    /// The user folder's files and folders by relative path (at most [`MAX_LISTED`], to
    /// [`MAX_DEPTH`]); names a script couldn't write (temp files, dot files) and links are
    /// skipped. A missing folder lists empty.
    pub fn files(&self) -> Result<UserFiles, SaveError> {
        let root = self.folder().root();
        let mut files = UserFiles {
            root: root.display().to_string(),
            ..UserFiles::default()
        };
        if root.is_dir() {
            walk(root, "", 1, &mut files)?;
        }
        Ok(files)
    }
}

/// Adds `dir`'s entries (at `prefix`, `depth` deep) to `files`, sorted.
fn walk(dir: &Path, prefix: &str, depth: usize, files: &mut UserFiles) -> Result<(), SaveError> {
    let mut entries = std::fs::read_dir(dir)
        .map_err(|e| SaveError::io(dir, e))?
        .filter_map(Result::ok)
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .filter(|(name, _)| check_name("file", name).is_ok())
        .collect::<Vec<_>>();
    entries.sort();
    for (name, path) in entries {
        if files.entries.len() >= MAX_LISTED {
            return Ok(());
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let rel = format!("{prefix}{name}");
        if meta.is_file() {
            files.entries.insert(rel, false);
        } else if meta.is_dir() {
            files.entries.insert(rel.clone(), true);
            if depth < MAX_DEPTH {
                walk(&path, &format!("{rel}/"), depth + 1, files)?;
            }
        }
    }
    Ok(())
}

/// The play view captures scripts asked for, as report paths (a play-world resource the
/// composition root drains after the frame: it renders the view and writes each PNG with
/// [`SaveStore::write_report`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PendingCaptures(pub Vec<String>);

/// Queues a capture of the play view to `path`.
pub(crate) fn request_capture(world: &mut concordia_terra::World, path: String) {
    match world.resource_mut::<PendingCaptures>() {
        Some(pending) => pending.0.push(path),
        None => drop(world.insert_resource(PendingCaptures(vec![path]))),
    }
}
