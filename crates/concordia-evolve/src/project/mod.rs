//! A project's plugins on disk: `concordia.toml [plugins]`, `evolve.lock` and each plugin's
//! folder. The operations behind `concordia plugin` (M6 6.6a) live in the submodules.

mod check;
mod edit;
mod git;
mod list;
mod ops;
mod path;

use std::path::{Path, PathBuf};

pub use check::{
    CheckedPlugin, PluginCheck, Problem, ProblemKind, Severity, check_project, check_project_with,
};
pub use edit::{plugins_section, with_plugin, without_plugin};
pub use git::git_checkout_dir;
pub use list::{ApprovalState, PluginRow};
pub use ops::{AddReport, GrantReport};
pub use path::project_relative;

use crate::{
    Capability, CapabilityError, HashError, LicenseError, LockError, Lockfile, ManifestError,
    PluginId, PluginManifest, PluginSource, PluginsSection, ResolveError, SourceError,
};

/// The project manifest's file name.
pub const CONCORDIA_TOML: &str = "concordia.toml";
/// The lockfile's file name.
pub const EVOLVE_LOCK: &str = "evolve.lock";
/// A plugin manifest's file name.
pub const EVOLVE_TOML: &str = "evolve.toml";

/// Why a `concordia plugin` operation failed; every message says what to do.
#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    /// No `concordia.toml` in the project root.
    #[error(
        "{} has no concordia.toml; run this in a Concordia project or pass --project <dir>",
        root.display()
    )]
    NotAProject {
        /// The folder.
        root: PathBuf,
    },
    /// Reading or writing a file failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
    /// `concordia.toml` is not valid TOML, or `[plugins]` is invalid.
    #[error("concordia.toml: {message}")]
    ConcordiaToml {
        /// What is wrong.
        message: String,
    },
    /// A folder without `evolve.toml`.
    #[error("{} has no evolve.toml; a plugin folder starts with one", dir.display())]
    NoManifest {
        /// The folder.
        dir: PathBuf,
    },
    /// An invalid `evolve.toml`.
    #[error("{}: {source}", path.display())]
    Manifest {
        /// The file.
        path: PathBuf,
        /// The problem.
        source: ManifestError,
    },
    /// A plugin the project does not list.
    #[error(
        "{id} is not a plugin of this project{}",
        crate::suggest::hint(suggestion)
    )]
    NotInProject {
        /// The id given.
        id: PluginId,
        /// The nearest listed id.
        suggestion: Option<String>,
    },
    /// Removing a plugin that others depend on.
    #[error(
        "cannot remove {id}: {} depend{} on it; remove {} first",
        names(dependents),
        if dependents.len() == 1 { "s" } else { "" },
        if dependents.len() == 1 { "it" } else { "them" }
    )]
    Dependents {
        /// The plugin.
        id: PluginId,
        /// The plugins that depend on it.
        dependents: Vec<PluginId>,
    },
    /// Revoking items from a `true` grant.
    #[error(
        "{id} is granted {capability} = true; revoke it whole (`concordia plugin revoke {id} {capability}`), then grant only what it needs"
    )]
    PartialRevoke {
        /// The plugin.
        id: PluginId,
        /// The capability.
        capability: Capability,
    },
    /// A plugin path that cannot be written project-relative.
    #[error("plugin path {}: {reason}", path.display())]
    Path {
        /// The path.
        path: PathBuf,
        /// Why.
        reason: &'static str,
    },
    /// Fetching a git source failed.
    #[error("git {url} at {rev}: {message}")]
    Git {
        /// The repository.
        url: String,
        /// The revision.
        rev: String,
        /// What git said.
        message: String,
    },
    /// A `[plugins]` source problem.
    #[error(transparent)]
    Source(#[from] SourceError),
    /// An `evolve.lock` problem (approval and grant refusals too).
    #[error(transparent)]
    Lock(#[from] LockError),
    /// A capability name or scope problem.
    #[error(transparent)]
    Capability(#[from] CapabilityError),
    /// Hashing a plugin folder failed.
    #[error(transparent)]
    Hash(#[from] HashError),
    /// Resolution failed.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// A licence outside the policy.
    #[error(transparent)]
    License(#[from] LicenseError),
}

fn names(ids: &[PluginId]) -> String {
    ids.iter()
        .map(PluginId::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A project's `concordia.toml` text, its `[plugins]` and its `evolve.lock`, edited in memory
/// and written back by [`PluginProject::save`].
#[derive(Debug, Clone)]
pub struct PluginProject {
    root: PathBuf,
    toml: String,
    plugins: PluginsSection,
    lock: Lockfile,
    first_party: crate::FirstParty,
}

impl PluginProject {
    /// Reads `root/concordia.toml` and `root/evolve.lock` (a missing lock is empty).
    pub fn open(root: &Path) -> Result<Self, ProjectError> {
        let toml = read_toml(root)?;
        let plugins = plugins_section(&toml)?;
        let lock = match read_optional(&root.join(EVOLVE_LOCK))? {
            Some(text) => Lockfile::parse(&text)?,
            None => Lockfile::default(),
        };
        Ok(Self {
            root: root.to_path_buf(),
            toml,
            plugins,
            lock,
            first_party: crate::FirstParty::default(),
        })
    }

    /// The project as an engine linking `first_party` sees it: their engine approvals count.
    #[must_use]
    pub fn with_first_party(mut self, first_party: crate::FirstParty) -> Self {
        self.first_party = first_party;
        self
    }

    /// The project root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `[plugins]`.
    pub fn plugins(&self) -> &PluginsSection {
        &self.plugins
    }

    /// The lock.
    pub fn lock(&self) -> &Lockfile {
        &self.lock
    }

    /// Writes `concordia.toml` (only if it changed) and the canonical `evolve.lock`.
    pub fn save(&self) -> Result<(), ProjectError> {
        let toml_path = self.root.join(CONCORDIA_TOML);
        if read_toml(&self.root)? != self.toml {
            write(&toml_path, &self.toml)?;
        }
        write(&self.root.join(EVOLVE_LOCK), &self.lock.to_text())
    }

    /// The folder a source lives in: a project-relative path, or the git checkout.
    pub fn plugin_dir(&self, source: &PluginSource) -> PathBuf {
        match source {
            PluginSource::Path(path) => self.root.join(path),
            PluginSource::Git { rev, .. } => git_checkout_dir(&self.root, rev),
        }
    }

    /// The folder of the listed plugin `id`, or an error naming the nearest listed id.
    pub fn dir_of(&self, id: &PluginId) -> Result<PathBuf, ProjectError> {
        Ok(self.plugin_dir(&self.entry(id)?.source))
    }

    /// The listed plugin `id`, or an error with the nearest listed id.
    fn entry(&self, id: &PluginId) -> Result<&crate::PluginEntry, ProjectError> {
        self.plugins.get(id).ok_or_else(|| self.not_in_project(id))
    }

    fn not_in_project(&self, id: &PluginId) -> ProjectError {
        let known = self
            .plugins
            .keys()
            .chain(self.lock.entries().map(|e| &e.id))
            .map(PluginId::as_str);
        ProjectError::NotInProject {
            id: id.clone(),
            suggestion: concordia_core::suggest::did_you_mean(id.as_str(), known)
                .first()
                .map(|s| (*s).to_owned()),
        }
    }
}

/// Reads and parses `dir/evolve.toml`.
pub fn read_manifest(dir: &Path) -> Result<PluginManifest, ProjectError> {
    let path = dir.join(EVOLVE_TOML);
    let text = read_optional(&path)?.ok_or_else(|| ProjectError::NoManifest {
        dir: dir.to_path_buf(),
    })?;
    PluginManifest::parse(&text).map_err(|source| ProjectError::Manifest { path, source })
}

fn read_toml(root: &Path) -> Result<String, ProjectError> {
    read_optional(&root.join(CONCORDIA_TOML))?.ok_or_else(|| ProjectError::NotAProject {
        root: root.to_path_buf(),
    })
}

fn read_optional(path: &Path) -> Result<Option<String>, ProjectError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ProjectError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn write(path: &Path, text: &str) -> Result<(), ProjectError> {
    std::fs::write(path, text).map_err(|source| ProjectError::Io {
        path: path.to_path_buf(),
        source,
    })
}
