//! A script's sandboxed files and machine facts (M21 21.58, ADR-0493): Unreal's
//! `FPaths::ProjectSavedDir` / `FPlatformProcess::UserDir` with `IPlatformFile` and
//! `FFileHelper::SaveStringToFile`, `FScreenshotRequest::RequestScreenshot`, and
//! `FPlatformMisc::GetOSVersions` / `GetCPUBrand` / `GetPrimaryGPUBrand`. Scripts reach only the
//! game's user folder (ADR-0445), by relative paths; they write only under [`REPORTS_DIR`].
//! Writes are [`ReportOp`]s carried as save commands; reads answer from the [`UserFiles`] listing
//! in the save cache, so a replay sees the same answers.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::save::{MAX_SAVE_BYTES, check_name};

/// The user-folder sub-folder scripts write into (Unreal's `Saved/`).
pub const REPORTS_DIR: &str = "reports";
/// The longest user-folder path.
pub const MAX_PATH_LEN: usize = 256;
/// The most folders a path nests.
pub const MAX_DEPTH: usize = 8;
/// The most files and folders the listing keeps.
pub const MAX_LISTED: usize = 4096;
/// The external-input source the machine facts are logged under.
pub const MACHINE_SOURCE: &str = "machine.facts";

/// Checks a user-folder path: relative, `/`-separated, at most [`MAX_DEPTH`] parts of
/// [`check_name`] characters (no `..`, no leading `/`, no drive or backslash).
pub fn check_user_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_PATH_LEN {
        return Err(format!(
            "path {path:?}: needs 1 to {MAX_PATH_LEN} characters"
        ));
    }
    if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return Err(format!(
            "path {path:?}: must be relative to the user folder"
        ));
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return Err(format!(
            "path {path:?}: nests more than {MAX_DEPTH} folders"
        ));
    }
    for part in parts {
        check_name("path part", part).map_err(|e| format!("path {path:?}: {e}"))?;
    }
    Ok(())
}

/// Checks a path scripts may write: a user-folder path under [`REPORTS_DIR`].
pub fn check_report_path(path: &str) -> Result<(), String> {
    check_user_path(path)?;
    match path.split('/').next() == Some(REPORTS_DIR) {
        true => Ok(()),
        false => Err(format!(
            "path {path:?}: scripts write only under {REPORTS_DIR}/"
        )),
    }
}

/// A file write a script issued under the user folder's [`REPORTS_DIR`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportOp {
    /// Makes a folder and its parents (`IPlatformFile::CreateDirectoryTree`).
    MakeDir {
        /// The folder.
        path: String,
    },
    /// Writes a file, making its folders (`FFileHelper::SaveStringToFile` / `SaveArrayToFile`).
    Write {
        /// The file.
        path: String,
        /// Its bytes.
        bytes: Vec<u8>,
    },
    /// Copies a user-folder file into the reports (`IPlatformFile::CopyFile`).
    Copy {
        /// The source, anywhere in the user folder.
        from: String,
        /// The copy.
        to: String,
    },
    /// Captures the play view to a PNG at the end of the frame
    /// (`FScreenshotRequest::RequestScreenshot`).
    Capture {
        /// The PNG file.
        path: String,
    },
}

impl ReportOp {
    /// Checks paths and sizes.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::MakeDir { path } | Self::Capture { path } => check_report_path(path),
            Self::Write { path, bytes } => {
                check_report_path(path)?;
                match bytes.len() > MAX_SAVE_BYTES {
                    true => Err(format!(
                        "report {path:?}: {} bytes, more than the {MAX_SAVE_BYTES} allowed",
                        bytes.len()
                    )),
                    false => Ok(()),
                }
            }
            Self::Copy { from, to } => check_user_path(from).and(check_report_path(to)),
        }
    }

    /// The op's name in logs.
    pub fn name(&self) -> &'static str {
        match self {
            Self::MakeDir { .. } => "report-dir",
            Self::Write { .. } => "report-write",
            Self::Copy { .. } => "report-copy",
            Self::Capture { .. } => "report-capture",
        }
    }
}

/// One entry of a user-folder listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserFileEntry {
    /// Its name in its folder.
    pub name: String,
    /// Whether it is a folder.
    pub dir: bool,
}

/// The user folder as a play world's scripts see it: its absolute location (to show the player)
/// and every file and folder in it by relative path (`true`: a folder).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "UserFiles", default)]
#[serde(default)]
pub struct UserFiles {
    /// The folder's absolute path (Godot's `user://`, Unreal's `UserDir`).
    pub root: String,
    /// Relative path → whether it is a folder.
    pub entries: BTreeMap<String, bool>,
}

impl UserFiles {
    /// Whether `path` exists (`FileExists` / `DirectoryExists`).
    pub fn exists(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    /// Whether `path` is a folder.
    pub fn is_dir(&self, path: &str) -> bool {
        self.entries.get(path).copied().unwrap_or(false)
    }

    /// The folder's direct entries, sorted (`IPlatformFile::IterateDirectory`); `""` is the root.
    pub fn list(&self, dir: &str) -> Result<Vec<UserFileEntry>, String> {
        if !dir.is_empty() {
            check_user_path(dir)?;
            if !self.is_dir(dir) {
                return Err(format!("folder {dir:?} doesn't exist"));
            }
        }
        let prefix = match dir.is_empty() {
            true => String::new(),
            false => format!("{dir}/"),
        };
        Ok(self
            .entries
            .range(prefix.clone()..)
            .take_while(|(p, _)| p.starts_with(&prefix))
            .filter(|(p, _)| !p[prefix.len()..].contains('/'))
            .map(|(p, &dir)| UserFileEntry {
                name: p[prefix.len()..].to_owned(),
                dir,
            })
            .collect())
    }

    /// Notes `path` as a file or folder, with its parent folders (unchecked: the store's own
    /// listing is trusted).
    pub fn insert(&mut self, path: &str, dir: bool) {
        let mut at = 0;
        while let Some(slash) = path[at..].find('/') {
            self.entries.insert(path[..at + slash].to_owned(), true);
            at += slash + 1;
        }
        self.entries.insert(path.to_owned(), dir);
    }

    /// Applies a report write, after checking it: a copy needs its source file, and nothing
    /// replaces a folder with a file or nests under a file.
    pub fn apply(&mut self, op: &ReportOp) -> Result<(), String> {
        op.check()?;
        let (path, dir) = match op {
            ReportOp::MakeDir { path } => (path, true),
            ReportOp::Write { path, .. } | ReportOp::Capture { path } => (path, false),
            ReportOp::Copy { from, to } => {
                if self.entries.get(from) != Some(&false) {
                    return Err(format!("copy: {from:?} is not a file in the user folder"));
                }
                (to, false)
            }
        };
        self.check_room(path, dir)?;
        self.insert(path, dir);
        Ok(())
    }

    /// Errors when `path` would put a file over a folder (or a folder over a file), or nest
    /// under a file.
    fn check_room(&self, path: &str, dir: bool) -> Result<(), String> {
        if let Some(&was) = self.entries.get(path)
            && was != dir
        {
            let what = if was { "a folder" } else { "a file" };
            return Err(format!("{path:?} is already {what}"));
        }
        let mut at = 0;
        while let Some(slash) = path[at..].find('/') {
            let parent = &path[..at + slash];
            if self.entries.get(parent) == Some(&false) {
                return Err(format!("{path:?}: {parent:?} is a file"));
            }
            at += slash + 1;
        }
        Ok(())
    }
}

/// The machine a session runs on (Unreal's `FPlatformMisc::GetOSVersions`, `GetCPUBrand`,
/// `GetPrimaryGPUBrand`; Godot's `OS.get_name`/`get_version`/`get_processor_name`,
/// `RenderingServer.get_video_adapter_name`). Read once per session and logged as an external
/// input; empty strings are unknown.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineFacts {
    /// The OS name, e.g. `Linux`, `macOS`, `Windows`.
    pub os: String,
    /// The OS version.
    pub os_version: String,
    /// The CPU's brand string.
    pub cpu: String,
    /// The primary GPU's name (empty without a renderer).
    pub gpu: String,
}

impl MachineFacts {
    /// The logged payload (JSON).
    pub fn payload(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads a logged payload.
    pub fn from_payload(payload: &str) -> Result<Self, String> {
        serde_json::from_str(payload).map_err(|e| format!("{MACHINE_SOURCE} payload: {e}"))
    }
}

/// The primary GPU's name, as the renderer reported it (a play-world resource the composition
/// root inserts; the machine facts read it when seeded).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MachineGpu(pub String);
