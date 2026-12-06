//! `evolve.toml`: a plugin's manifest (the role of Unreal's `.uplugin` descriptor).

use std::collections::BTreeMap;

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::suggest::{Problem, at_line, classify, hint, in_context};
use crate::{Capabilities, LicenseExpr, PluginId};

use concordia_evolve_api::RESERVED_BACKLOG_ROW;

/// Extension points reserved for later milestones, refused in M6.
pub const RESERVED_POINTS: [&str; 2] = ["editor_panels", "render_passes"];

/// A whole `evolve.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    /// `[plugin]`.
    pub plugin: PluginInfo,
    /// `[[module]]`, in declaration order.
    #[serde(default, rename = "module")]
    pub modules: Vec<ModuleDecl>,
    /// `[dependencies]`: plugin id to semver requirement.
    #[serde(default)]
    pub dependencies: BTreeMap<PluginId, VersionReq>,
    /// `[capabilities]` the plugin asks for (WASM plugins get only what is granted).
    #[serde(default)]
    pub capabilities: Capabilities,
    /// `[provides]`: the extension points it uses, declaratively.
    #[serde(default)]
    pub provides: Provides,
}

/// `[plugin]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginInfo {
    /// `vendor.name`.
    pub id: PluginId,
    /// The plugin's semver version.
    pub version: Version,
    /// The engine versions it supports.
    pub concordia: VersionReq,
    /// The Evolve API versions it supports.
    pub evolve_api: VersionReq,
    /// An SPDX licence expression.
    pub license: LicenseExpr,
    /// One line on what it does.
    pub description: String,
}

/// How a module runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    /// A native Rust library (trusted, approved by hash).
    Native,
    /// A WebAssembly component (sandboxed, capability-scoped).
    Wasm,
    /// An out-of-process executable (e.g. a `concordia-gen` provider).
    Process,
}

impl ModuleKind {
    /// The kind as `evolve.toml` spells it (`native`, `wasm`, `process`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Wasm => "wasm",
            Self::Process => "process",
        }
    }
}

/// Where a module runs; Unreal's module types Runtime, Editor and Program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// In games and the editor (Unreal's Runtime).
    Runtime,
    /// In the editor only (Unreal's Editor).
    Editor,
    /// In command-line tools (Unreal's Program).
    Tool,
}

/// `[[module]]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawModule", into = "RawModule")]
pub struct ModuleDecl {
    /// `native`, `wasm` or `process`.
    pub kind: ModuleKind,
    /// Plugin-relative path (`/` separators, inside the plugin).
    pub path: String,
    /// Where it runs: a non-empty set, in declaration order.
    pub targets: Vec<Target>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModule {
    kind: ModuleKind,
    path: String,
    targets: Vec<Target>,
}

impl TryFrom<RawModule> for ModuleDecl {
    type Error = String;

    fn try_from(raw: RawModule) -> Result<Self, String> {
        if raw.targets.is_empty() {
            return Err("module targets must name at least one of runtime, editor, tool".into());
        }
        let mut seen = raw.targets.clone();
        seen.sort();
        seen.dedup();
        if seen.len() != raw.targets.len() {
            return Err("module targets must not repeat a target".into());
        }
        check_inside(&raw.path).map_err(|reason| format!("module path {:?} {reason}", raw.path))?;
        Ok(Self {
            kind: raw.kind,
            path: raw.path,
            targets: raw.targets,
        })
    }
}

impl From<ModuleDecl> for RawModule {
    fn from(module: ModuleDecl) -> Self {
        Self {
            kind: module.kind,
            path: module.path,
            targets: module.targets,
        }
    }
}

/// A plugin-relative path that stays inside the plugin.
fn check_inside(path: &str) -> Result<(), &'static str> {
    if path.contains('\\') || path.contains(':') || path.starts_with('/') {
        return Err("must be relative to the plugin, with '/' separators");
    }
    if path.split('/').any(|c| c.is_empty() || c == "..") {
        return Err("must stay inside the plugin (no empty or '..' parts)");
    }
    Ok(())
}

/// `[provides]`: names per extension point (D1). Informational; registration happens at load.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Provides {
    /// Reflected components (`<plugin-id>.<Type>`).
    pub components: Vec<String>,
    /// Reflected resources.
    pub resources: Vec<String>,
    /// Systems.
    pub systems: Vec<String>,
    /// Engine API methods (`<id-last-segment>.<verb>`), which become MCP tools.
    pub methods: Vec<String>,
    /// Asset importers.
    pub importers: Vec<String>,
    /// `concordia-gen` providers.
    pub gen_providers: Vec<String>,
    /// Studio roles.
    pub studio_roles: Vec<String>,
    /// Studio skills.
    pub studio_skills: Vec<String>,
}

/// A manifest problem; every message names the field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// An unknown key or value.
    #[error(
        "evolve.toml{}: unknown key or value `{field}`{}; expected one of {}",
        at_line(line),
        hint(suggestion),
        list(expected)
    )]
    UnknownField {
        /// The unknown name.
        field: String,
        /// 1-based line.
        line: Option<usize>,
        /// The nearest valid name.
        suggestion: Option<String>,
        /// Every valid name there.
        expected: Vec<String>,
    },
    /// A missing or invalid value, or bad TOML.
    #[error("evolve.toml{}{}: {message}", at_line(line), in_context(context))]
    Invalid {
        /// 1-based line.
        line: Option<usize>,
        /// The offending line.
        context: Option<String>,
        /// What is wrong (it names the field).
        message: String,
    },
    /// A reserved extension point (D1).
    #[error(
        "evolve.toml: [provides] {point} is reserved and not available yet; see the backlog row \
         \"{RESERVED_BACKLOG_ROW}\" in plans/later-backlog.md (ADR-0140)"
    )]
    ReservedExtensionPoint {
        /// `editor_panels` or `render_passes`.
        point: String,
    },
}

fn list(names: &[String]) -> String {
    if names.is_empty() {
        return "nothing (this table takes no keys)".into();
    }
    names
        .iter()
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl From<Problem> for ManifestError {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Unknown {
                field,
                line,
                suggestion,
                expected,
            } => ManifestError::UnknownField {
                field,
                line,
                suggestion,
                expected,
            },
            Problem::Other {
                line,
                context,
                message,
            } => ManifestError::Invalid {
                line,
                context,
                message,
            },
        }
    }
}

impl PluginManifest {
    /// Parses and validates an `evolve.toml`.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        refuse_reserved(text)?;
        let manifest: Self =
            toml::from_str(text).map_err(|e| ManifestError::from(classify(&e, text)))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), ManifestError> {
        let invalid = |message: String| ManifestError::Invalid {
            line: None,
            context: None,
            message,
        };
        if self.plugin.description.trim().is_empty() {
            return Err(invalid("[plugin] `description` must not be empty".into()));
        }
        if self.dependencies.contains_key(&self.plugin.id) {
            return Err(invalid(format!(
                "[dependencies] {}: a plugin cannot depend on itself",
                self.plugin.id
            )));
        }
        Ok(())
    }
}

/// Refuses `[provides] editor_panels` and `render_passes` before anything else.
fn refuse_reserved(text: &str) -> Result<(), ManifestError> {
    let Ok(table) = toml::from_str::<toml::Table>(text) else {
        return Ok(());
    };
    let provides = table.get("provides").and_then(toml::Value::as_table);
    match RESERVED_POINTS
        .iter()
        .find(|p| provides.is_some_and(|t| t.contains_key(**p)))
    {
        Some(point) => Err(ManifestError::ReservedExtensionPoint {
            point: (*point).to_owned(),
        }),
        None => Ok(()),
    }
}
