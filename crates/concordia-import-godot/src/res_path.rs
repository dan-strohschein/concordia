//! `res://` paths: project-relative resource paths.

use std::path::{Component, Path, PathBuf};

use crate::text::ParseErrorKind;

/// A validated `res://` path inside a Godot project.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResPath(String);

const PREFIX: &str = "res://";

impl ResPath {
    /// Checks `text` is `res://` followed by a relative path with no `..` or backslash.
    pub fn new(text: &str) -> Result<Self, ParseErrorKind> {
        let rel = text
            .strip_prefix(PREFIX)
            .ok_or_else(|| ParseErrorKind::InvalidResPath(text.to_owned()))?;
        let bad = rel.is_empty()
            || rel.starts_with('/')
            || rel.contains('\\')
            || rel.split('/').any(|part| part == "..");
        if bad {
            return Err(ParseErrorKind::InvalidResPath(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }

    /// The path for a project-relative `/`-separated path.
    pub fn from_relative(rel: &str) -> Result<Self, ParseErrorKind> {
        Self::new(&format!("{PREFIX}{rel}"))
    }

    /// The path of `file` under the project at `root`, if it is inside it.
    #[must_use]
    pub fn from_fs(root: &Path, file: &Path) -> Option<Self> {
        let rel = file.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = rel
            .components()
            .map(|c| match c {
                Component::Normal(part) => part.to_str(),
                _ => None,
            })
            .collect();
        Self::from_relative(&parts?.join("/")).ok()
    }

    /// The full text, `res://...`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The part after `res://`.
    #[must_use]
    pub fn relative(&self) -> &str {
        &self.0[PREFIX.len()..]
    }

    /// The file this path names under the project at `root`.
    #[must_use]
    pub fn to_fs(&self, root: &Path) -> PathBuf {
        self.relative()
            .split('/')
            .fold(root.to_path_buf(), |p, part| p.join(part))
    }

    /// This path with `suffix` removed from its end, if it ends with it and keeps a name.
    #[must_use]
    pub fn strip_suffix(&self, suffix: &str) -> Option<Self> {
        Self::new(self.0.strip_suffix(suffix)?).ok()
    }
}

impl std::fmt::Display for ResPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
