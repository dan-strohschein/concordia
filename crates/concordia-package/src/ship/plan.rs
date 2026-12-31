//! Where a bundle's files go on each platform.

use std::path::{Path, PathBuf};

use concordia_save::Os;

use crate::error::PackageError;
use crate::program::Program;

/// Names Windows keeps for devices, whatever their extension.
const RESERVED: &[&str] = &["con", "prn", "aux", "nul"];

/// The paths of a bundle, relative to the output folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Plan {
    /// The game's name as file names use it.
    pub(super) slug: String,
    /// The bundle's folder.
    pub(super) root: PathBuf,
    /// The binary.
    pub(super) executable: PathBuf,
    /// The folder of `package.ron` and the packs (where `concordia_player::install_dir` looks).
    pub(super) data: PathBuf,
    /// The archive.
    pub(super) archive: PathBuf,
}

impl Plan {
    /// The bundle of `program` for `game` at `version` for `os` on `arch`.
    pub(super) fn new(
        program: Program,
        os: Os,
        game: &str,
        version: &str,
        arch: &str,
    ) -> Result<Self, PackageError> {
        let slug = file_name("the game's name", game)?;
        let version = file_name("the game's version", version)?;
        let name = |platform: &str| format!("{slug}-{version}-{platform}-{arch}");
        if program == Program::Server {
            return match os {
                Os::Linux => {
                    let executable = format!("{slug}-server");
                    Ok(Self::folder(
                        name("server-linux"),
                        executable,
                        ".tar.gz",
                        slug,
                    ))
                }
                _ => Err(PackageError::Bundle(
                    "a server is packaged on Linux, for Linux; on this machine run it from the \
                     project with `concordia run --server`"
                        .into(),
                )),
            };
        }
        Ok(match os {
            Os::MacOs => {
                let root = PathBuf::from(format!("{slug}.app"));
                Self {
                    executable: root.join("Contents/MacOS").join(&slug),
                    data: root.join("Contents/Resources"),
                    archive: format!("{}.zip", name("macos")).into(),
                    root,
                    slug,
                }
            }
            Os::Linux => Self::folder(name("linux"), slug.clone(), ".tar.gz", slug),
            Os::Windows => Self::folder(name("windows"), format!("{slug}.exe"), ".zip", slug),
        })
    }

    /// Everything in one folder `root`.
    fn folder(root: String, executable: String, archive: &str, slug: String) -> Self {
        Self {
            slug,
            archive: format!("{root}{archive}").into(),
            executable: Path::new(&root).join(executable),
            data: PathBuf::from(&root),
            root: root.into(),
        }
    }

    /// `path`, one of the plan's, relative to the bundle's folder.
    pub(super) fn within_root<'a>(&self, path: &'a Path) -> &'a Path {
        path.strip_prefix(&self.root).unwrap_or(path)
    }
}

/// `text` as a portable file name: letters, digits, `.`, `_` and `-`, others joined by `-`.
fn file_name(what: &str, text: &str) -> Result<String, PackageError> {
    let mut name = String::new();
    for c in text.trim().chars() {
        match c {
            c if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') => name.push(c),
            _ if name.ends_with('-') => {}
            _ => name.push('-'),
        }
    }
    let name = name.trim_matches(['-', '.']).to_owned();
    let stem = name.split('.').next().unwrap_or_default().to_lowercase();
    if name.is_empty() || RESERVED.contains(&stem.as_str()) {
        return Err(PackageError::Bundle(format!(
            "{what} {text:?} can't name a file"
        )));
    }
    Ok(name)
}
