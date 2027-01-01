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
    /// A process module's launcher, args, timeout and gen provider (`None` for other kinds).
    pub process: Option<ProcessDecl>,
}

/// What a `process` module runs (M6 6.7b): `launcher… <path> args…`, as `[[gen.plugin]]` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessDecl {
    /// The program that runs `path` (e.g. `["python3", "-I"]`); empty runs `path` itself.
    pub launcher: Vec<String>,
    /// Arguments after `path`.
    pub args: Vec<String>,
    /// Seconds before it is stopped (default 300).
    pub timeout_s: Option<std::num::NonZeroU32>,
    /// The gen provider it serves (`gen = { id, kind, extensions }`; required in M6).
    pub generator: GenDecl,
}

/// A process module's gen provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenDecl {
    /// The provider id.
    pub id: String,
    /// What it makes (a `GenKind` name, e.g. `texture`).
    pub kind: String,
    /// File extensions it writes, without dots.
    pub extensions: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModule {
    kind: ModuleKind,
    path: String,
    targets: Vec<Target>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launcher: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timeout_s: Option<u32>,
    #[serde(default, rename = "gen", skip_serializing_if = "Option::is_none")]
    generator: Option<GenDecl>,
}

impl RawModule {
    /// Its process fields, checked against its kind.
    fn process(&self) -> Result<Option<ProcessDecl>, String> {
        let any = !self.launcher.is_empty()
            || !self.args.is_empty()
            || self.timeout_s.is_some()
            || self.generator.is_some();
        if self.kind != ModuleKind::Process {
            if any {
                return Err(
                    "only process modules take `launcher`, `args`, `timeout_s` or `gen`".into(),
                );
            }
            return Ok(None);
        }
        check_process_path(&self.path)?;
        if self.launcher.iter().chain(&self.args).any(String::is_empty) {
            return Err("module `launcher` and `args` entries must not be empty".into());
        }
        check_launcher(&self.launcher)?;
        let timeout_s = self
            .timeout_s
            .map(|t| {
                std::num::NonZeroU32::new(t)
                    .ok_or_else(|| "module `timeout_s` must be at least 1".to_owned())
            })
            .transpose()?;
        let generator = self.generator.clone().ok_or_else(|| {
            format!(
                "process module {:?} needs `gen = {{ id = \"<provider>\", kind = \"<mesh|texture|sfx|music|blender>\", \
                 extensions = [\"<ext>\"] }}`: in M6 a process module is a gen provider",
                self.path
            )
        })?;
        Ok(Some(ProcessDecl {
            launcher: self.launcher.clone(),
            args: self.args.clone(),
            timeout_s,
            generator,
        }))
    }
}

/// A process module's executable must be where the content hash looks (D3 approval covers it).
fn check_process_path(path: &str) -> Result<(), String> {
    match unhashed_part(path) {
        Some(dir) => Err(format!(
            "process module path {path:?} is inside {dir}/, which the content hash skips (target/ \
             and .git/), so approval wouldn't cover it; put the executable elsewhere, e.g. bin/"
        )),
        None => Ok(()),
    }
}

/// The part of `path` that names a folder the content hash skips, in any case (macOS and Windows
/// open `target/` as `Target/`).
fn unhashed_part(path: &str) -> Option<&str> {
    path.split(['/', '\\']).find(|part| {
        crate::hash::EXCLUDED_DIRS
            .iter()
            .any(|dir| part.eq_ignore_ascii_case(dir))
    })
}

/// A launcher is the user's own installed tool, named so `PATH` finds it, and its arguments name no
/// file the content hash doesn't cover: the approval would say nothing about either.
fn check_launcher(launcher: &[String]) -> Result<(), String> {
    let Some((program, args)) = launcher.split_first() else {
        return Ok(());
    };
    if program.contains(['/', '\\', ':']) || program == "." || program == ".." {
        return Err(format!(
            "module `launcher` program {program:?} must be a command on PATH (e.g. \"python3\"), not \
             a path; to run a program inside the plugin, make it the module's `path`"
        ));
    }
    match args.iter().find(|arg| names_unhashed_file(arg)) {
        Some(arg) => Err(format!(
            "module `launcher` argument {arg:?} names a file outside what approval covers: paths must \
             stay inside the plugin, and not in target/ or .git/"
        )),
        None => Ok(()),
    }
}

/// Whether `arg`, or its value after `=`, is a path out of the plugin or into an unhashed folder.
fn names_unhashed_file(arg: &str) -> bool {
    let value = arg.split_once('=').map_or(arg, |(_, value)| value);
    [arg, value].into_iter().any(|path| {
        let drive = path.as_bytes().get(1) == Some(&b':');
        path.starts_with(['/', '\\'])
            || drive
            || path.split(['/', '\\']).any(|part| part == "..")
            || unhashed_part(path).is_some()
    })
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
        let process = raw.process()?;
        Ok(Self {
            kind: raw.kind,
            path: raw.path,
            targets: raw.targets,
            process,
        })
    }
}

impl From<ModuleDecl> for RawModule {
    fn from(module: ModuleDecl) -> Self {
        let (launcher, args, timeout_s, generator) = match module.process {
            Some(p) => (
                p.launcher,
                p.args,
                p.timeout_s.map(std::num::NonZeroU32::get),
                Some(p.generator),
            ),
            None => (Vec::new(), Vec::new(), None, None),
        };
        Self {
            kind: module.kind,
            path: module.path,
            targets: module.targets,
            launcher,
            args,
            timeout_s,
            generator,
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
        self.validate_generators().map_err(invalid)?;
        if self.dependencies.contains_key(&self.plugin.id) {
            return Err(invalid(format!(
                "[dependencies] {}: a plugin cannot depend on itself",
                self.plugin.id
            )));
        }
        Ok(())
    }
}

impl PluginManifest {
    /// The distinct module kinds, in declaration order; each kind needs its own host.
    pub fn module_kinds(&self) -> Vec<ModuleKind> {
        let mut kinds = Vec::new();
        for module in &self.modules {
            if !kinds.contains(&module.kind) {
                kinds.push(module.kind);
            }
        }
        kinds
    }

    /// Why the plugin can't load when its modules need more than one host (M6 loads a plugin
    /// through one host, and refuses rather than load it partly); `None` otherwise.
    pub fn mixed_kinds(&self) -> Option<MixedKinds> {
        let kinds = self.module_kinds();
        (kinds.len() > 1).then_some(MixedKinds { kinds })
    }
}

/// A plugin whose modules need more than one host: refused whole in M6.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixedKinds {
    /// The kinds, in declaration order.
    pub kinds: Vec<ModuleKind>,
}

impl MixedKinds {
    fn names(&self) -> String {
        let names: Vec<&str> = self.kinds.iter().map(|k| k.as_str()).collect();
        names.join(", ")
    }

    /// The refusal, naming `id`, the kinds and the fix.
    pub fn message(&self, id: &PluginId) -> String {
        format!(
            "plugin {id} has modules of more than one kind ({}); a plugin loads through one host, \
             so it is refused rather than partly loaded: split it into one plugin per kind",
            self.names()
        )
    }

    /// The fix.
    pub fn suggestion(&self) -> String {
        format!(
            "split it into one plugin per kind ({}), each with its own evolve.toml",
            self.names()
        )
    }
}

impl PluginManifest {
    /// Checks each process module's `gen` with the registrar's own rules (one definition).
    fn validate_generators(&self) -> Result<(), String> {
        let mut registrar = concordia_evolve_api::Registrar::new(self.plugin.id.clone());
        let generators = self
            .modules
            .iter()
            .filter_map(|m| Some((m, &m.process.as_ref()?.generator)));
        for (module, generator) in generators {
            registrar
                .gen_provider(generator.desc())
                .map_err(|e| format!("[[module]] {:?} `gen`: {e}", module.path))?;
        }
        Ok(())
    }
}

impl GenDecl {
    /// As the registrar's descriptor: out of process, its request defined by the program.
    pub fn desc(&self) -> concordia_evolve_api::GenDesc {
        concordia_evolve_api::GenDesc {
            id: self.id.clone(),
            kind: self.kind.clone(),
            extensions: self.extensions.clone(),
            request_schema: serde_json::json!({"type": "object", "description": "Defined by the plugin."}),
            procedural: false,
            version: None,
        }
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
