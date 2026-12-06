//! `concordia.toml [plugins]`: where each enabled plugin comes from (a path or a pinned git
//! revision), whether it is enabled, and any licence override.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::PluginId;

/// `[plugins]`: plugin id to entry, sorted by id.
pub type PluginsSection = BTreeMap<PluginId, PluginEntry>;

/// A full 40-hex git commit id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct GitRev(String);

impl GitRev {
    /// Validates a full, lowercase 40-hex commit id.
    pub fn new(text: &str) -> Result<Self, SourceError> {
        let hex = text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !hex {
            return Err(SourceError::BadRev {
                rev: text.to_owned(),
            });
        }
        Ok(Self(text.to_owned()))
    }

    /// The commit id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GitRev {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for GitRev {
    type Error = SourceError;

    fn try_from(text: String) -> Result<Self, SourceError> {
        Self::new(&text)
    }
}

impl From<GitRev> for String {
    fn from(rev: GitRev) -> String {
        rev.0
    }
}

/// Where a plugin comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawSource", into = "RawSource")]
pub enum PluginSource {
    /// A directory, relative to the project (`/` separators).
    Path(String),
    /// A git repository at a pinned commit.
    Git {
        /// The repository URL.
        url: String,
        /// The pinned commit.
        rev: GitRev,
    },
}

/// A bad `[plugins]` entry or lock `source`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// Neither `path` nor `git`.
    #[error("a plugin source needs `path = \"plugins/<name>\"` or `git = \"<url>\"` with `rev`")]
    NoSource,
    /// Both `path` and `git`.
    #[error("a plugin source has both `path` and `git`; keep one")]
    BothSources,
    /// `branch` or `tag` instead of `rev`.
    #[error(
        "git sources must pin a revision: replace `{key} = {value:?}` with `rev = \"<40-hex commit>\"` \
         (e.g. from `git rev-parse {value}`)"
    )]
    Unpinned {
        /// `branch` or `tag`.
        key: &'static str,
        /// Its value.
        value: String,
    },
    /// `git` without `rev`.
    #[error("git sources must pin a revision: add `rev = \"<40-hex commit>\"`")]
    MissingRev,
    /// `rev` without `git`.
    #[error("`rev` only applies to a `git` source")]
    RevWithoutGit,
    /// A `rev` that is not a full commit id.
    #[error("rev {rev:?} must be a full 40-hex commit id (git sources must pin a revision)")]
    BadRev {
        /// The text.
        rev: String,
    },
    /// An absolute, empty or `\`-separated path.
    #[error("path {path:?} must be relative to the project, with '/' separators")]
    BadPath {
        /// The text.
        path: String,
    },
    /// An empty git URL.
    #[error("git URL must not be empty")]
    EmptyUrl,
    /// A blank `license_override`.
    #[error("license_override needs a reason, not a blank string")]
    BlankOverride,
}

/// A source as written (also its lock form).
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rev: Option<String>,
    #[serde(default, skip_serializing)]
    branch: Option<String>,
    #[serde(default, skip_serializing)]
    tag: Option<String>,
}

impl TryFrom<RawSource> for PluginSource {
    type Error = SourceError;

    fn try_from(raw: RawSource) -> Result<Self, SourceError> {
        if let Some(value) = raw.branch {
            return Err(SourceError::Unpinned {
                key: "branch",
                value,
            });
        }
        if let Some(value) = raw.tag {
            return Err(SourceError::Unpinned { key: "tag", value });
        }
        match (raw.path, raw.git, raw.rev) {
            (Some(_), Some(_), _) => Err(SourceError::BothSources),
            (Some(_), None, Some(_)) => Err(SourceError::RevWithoutGit),
            (Some(path), None, None) => check_path(&path).map(|()| PluginSource::Path(path)),
            (None, Some(_), None) => Err(SourceError::MissingRev),
            (None, Some(url), Some(_)) if url.trim().is_empty() => Err(SourceError::EmptyUrl),
            (None, Some(url), Some(rev)) => Ok(PluginSource::Git {
                url,
                rev: GitRev::new(&rev)?,
            }),
            (None, None, _) => Err(SourceError::NoSource),
        }
    }
}

impl From<PluginSource> for RawSource {
    fn from(source: PluginSource) -> Self {
        match source {
            PluginSource::Path(path) => RawSource {
                path: Some(path),
                ..RawSource::default()
            },
            PluginSource::Git { url, rev } => RawSource {
                git: Some(url),
                rev: Some(rev.0),
                ..RawSource::default()
            },
        }
    }
}

/// A plugin directory path: non-empty, relative, `/`-separated (`..` may reach a sibling folder).
fn check_path(path: &str) -> Result<(), SourceError> {
    let absolute = path.starts_with('/') || path.contains(':') || path.contains('\\');
    if path.trim().is_empty() || absolute {
        return Err(SourceError::BadPath {
            path: path.to_owned(),
        });
    }
    Ok(())
}

/// One `[plugins]` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawEntry", into = "RawEntry")]
pub struct PluginEntry {
    /// Where it comes from.
    pub source: PluginSource,
    /// Whether the project loads it (default true).
    pub enabled: bool,
    /// Why the project accepts a licence outside the permissive policy.
    pub license_override: Option<String>,
}

impl PluginEntry {
    /// An enabled entry from `source`, without a licence override.
    pub fn new(source: PluginSource) -> Self {
        Self {
            source,
            enabled: true,
            license_override: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rev: Option<String>,
    #[serde(default, skip_serializing)]
    branch: Option<String>,
    #[serde(default, skip_serializing)]
    tag: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    license_override: Option<String>,
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

impl TryFrom<RawEntry> for PluginEntry {
    type Error = SourceError;

    fn try_from(raw: RawEntry) -> Result<Self, SourceError> {
        let source = PluginSource::try_from(RawSource {
            path: raw.path,
            git: raw.git,
            rev: raw.rev,
            branch: raw.branch,
            tag: raw.tag,
        })?;
        if raw
            .license_override
            .as_ref()
            .is_some_and(|r| r.trim().is_empty())
        {
            return Err(SourceError::BlankOverride);
        }
        Ok(Self {
            source,
            enabled: raw.enabled,
            license_override: raw.license_override,
        })
    }
}

impl From<PluginEntry> for RawEntry {
    fn from(entry: PluginEntry) -> Self {
        let source = RawSource::from(entry.source);
        RawEntry {
            path: source.path,
            git: source.git,
            rev: source.rev,
            branch: None,
            tag: None,
            enabled: entry.enabled,
            license_override: entry.license_override,
        }
    }
}
