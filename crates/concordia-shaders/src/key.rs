//! The logical request key (M19 19.2, ADR-0400 D3): a compile request named without absolute
//! paths, so a cooked pack and a player built elsewhere agree on it.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::ShaderError;
use crate::request::{CompileRequest, Stage, Target};

/// Named shader folders: a request's file and include dirs are written `name:relative/path`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShaderRoots {
    roots: Vec<(String, PathBuf)>,
}

impl ShaderRoots {
    /// No roots.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds root `name` at `dir`; names are non-empty, without `:`, and unique.
    pub fn with(mut self, name: &str, dir: impl AsRef<Path>) -> Result<Self, ShaderError> {
        if name.is_empty() || name.contains(':') {
            return Err(ShaderError::Key(format!("bad shader root name {name:?}")));
        }
        if self.roots.iter().any(|(n, _)| n == name) {
            return Err(ShaderError::Key(format!(
                "shader root {name:?} given twice"
            )));
        }
        self.roots.push((name.to_owned(), normalize(dir.as_ref())));
        Ok(self)
    }

    /// Every root, in the order added.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.roots.iter().map(|(n, d)| (n.as_str(), d.as_path()))
    }

    /// `path` as `name:relative` under its deepest root; an error naming it under none.
    pub fn name(&self, path: &Path) -> Result<String, ShaderError> {
        let path = normalize(path);
        self.roots
            .iter()
            .filter_map(|(name, dir)| Some((name, dir, path.strip_prefix(dir).ok()?)))
            .max_by_key(|(_, dir, _)| dir.components().count())
            .map(|(name, _, rel)| format!("{name}:{}", slashed(rel)))
            .ok_or_else(|| {
                let path = concordia_core::paths::slashed(&path);
                ShaderError::Key(format!("{path} is under no shader root"))
            })
    }

    /// The logical key of `request`.
    pub fn key(&self, request: &CompileRequest) -> Result<RequestKey, ShaderError> {
        Ok(RequestKey {
            file: self.name(&request.path)?,
            entry: request.entry.clone(),
            stage: request.stage,
            target: request.target,
            defines: request.defines.clone(),
            modules: request
                .include_dirs
                .iter()
                .map(|d| self.name(d))
                .collect::<Result<_, _>>()?,
        })
    }
}

/// One compile request, path-free: the file and include dirs relative to their shader roots
/// (a generated module's folder is named by its code's hash), entry, stage, target and defines.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RequestKey {
    /// The root file, `root:relative`.
    pub file: String,
    /// The entry point.
    pub entry: String,
    /// Its stage.
    pub stage: Stage,
    /// The output language.
    pub target: Target,
    /// Preprocessor defines.
    pub defines: BTreeMap<String, String>,
    /// The include dirs, `root:relative`, in search order.
    pub modules: Vec<String>,
}

impl RequestKey {
    /// BLAKE3 (hex) of the key's canonical text: a pack's entry name.
    pub fn digest(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"concordia-request-key-v1\0");
        for part in self.parts() {
            hasher.update(part.as_bytes());
            hasher.update(b"\0");
        }
        hasher.finalize().to_hex().to_string()
    }

    fn parts(&self) -> Vec<String> {
        let mut parts = vec![
            self.file.clone(),
            self.entry.clone(),
            self.stage.slang().to_owned(),
            self.target.slang().to_owned(),
        ];
        parts.extend(self.defines.iter().map(|(k, v)| format!("-D{k}={v}")));
        parts.extend(self.modules.iter().map(|m| format!("-I{m}")));
        parts
    }
}

impl std::fmt::Display for RequestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {} ({}, {})",
            self.file,
            self.entry,
            self.stage.slang(),
            self.target.slang()
        )?;
        for (k, v) in &self.defines {
            write!(f, " {k}={v}")?;
        }
        let generated: Vec<&str> = self
            .modules
            .iter()
            .map(String::as_str)
            .filter(|m| !m.ends_with(':'))
            .collect();
        if !generated.is_empty() {
            write!(f, " with {}", generated.join(", "))?;
        }
        Ok(())
    }
}

/// `path` with `.` dropped and `..` folded (lexically, so a missing file still has a name).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn slashed(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
