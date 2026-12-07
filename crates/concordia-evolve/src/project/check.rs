//! `concordia plugin check`: manifest, schema, licence, capability, lock and resolution
//! problems, each with a suggestion. Later steps add checks through [`PluginCheck`].

use std::path::Path;

use serde::Serialize;

use super::list::needs_approval;
use super::{PluginProject, ProjectError, read_manifest};
use crate::FirstParty;
use crate::{
    Capability, Environment, LockEntry, ModuleKind, PluginEntry, PluginId, PluginManifest,
    PluginSource, ResolveError, Verdict, check_license, content_hash, resolve,
};

/// How bad a problem is; errors make `check` fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The plugin will not load (or loads wrongly) until it is fixed.
    Error,
    /// Worth fixing; nothing breaks.
    Warning,
}

/// What a problem is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// `concordia.toml [plugins]` or `evolve.lock` as a whole.
    Project,
    /// The plugin folder or its `evolve.toml`.
    Manifest,
    /// Names in `[provides]` (D5, D6).
    Schema,
    /// The licence policy.
    License,
    /// Grants against the declaration.
    Capability,
    /// `evolve.lock` against the plugin on disk, and approval.
    Lock,
    /// Versions and dependencies.
    Resolution,
    /// Tool definitions over the size budget (D5; added by 6.5b).
    ToolSize,
}

/// One problem and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// Error or warning.
    pub severity: Severity,
    /// What it is about.
    pub kind: ProblemKind,
    /// The plugin, unless it concerns the project.
    pub plugin: Option<PluginId>,
    /// What is wrong.
    pub message: String,
    /// What to do.
    pub suggestion: String,
}

impl Problem {
    fn error(kind: ProblemKind, plugin: &PluginId, message: String, suggestion: String) -> Self {
        Self {
            severity: Severity::Error,
            kind,
            plugin: Some(plugin.clone()),
            message,
            suggestion,
        }
    }

    fn warning(kind: ProblemKind, plugin: &PluginId, message: String, suggestion: String) -> Self {
        Self {
            severity: Severity::Warning,
            ..Self::error(kind, plugin, message, suggestion)
        }
    }
}

/// A plugin whose manifest parsed, as extra checks see it.
#[derive(Debug, Clone, Copy)]
pub struct CheckedPlugin<'a> {
    /// The id.
    pub id: &'a PluginId,
    /// Its folder.
    pub dir: &'a Path,
    /// Its manifest.
    pub manifest: &'a PluginManifest,
}

/// An extra per-plugin check, e.g. 6.5b's tool-size warning (D5), which needs loaded methods.
pub trait PluginCheck {
    /// The problems this check finds in `plugin`.
    fn check(&self, plugin: CheckedPlugin<'_>) -> Vec<Problem>;
}

/// Checks the project at `root` (only `only`, when given), adding `extra` checks' problems.
/// Problems come sorted by plugin, then severity and kind.
pub fn check_project(
    root: &Path,
    only: Option<&PluginId>,
    extra: &[&dyn PluginCheck],
) -> Result<Vec<Problem>, ProjectError> {
    check_project_with(root, only, extra, &FirstParty::default())
}

/// [`check_project`] for an engine linking `first_party` (their engine approvals count).
pub fn check_project_with(
    root: &Path,
    only: Option<&PluginId>,
    extra: &[&dyn PluginCheck],
    first_party: &FirstParty,
) -> Result<Vec<Problem>, ProjectError> {
    let project = match PluginProject::open(root) {
        Ok(project) => project.with_first_party(first_party.clone()),
        Err(e @ (ProjectError::NotAProject { .. } | ProjectError::Io { .. })) => return Err(e),
        Err(e) => return Ok(vec![project_problem(&e)]),
    };
    if let Some(id) = only {
        project.entry(id)?;
    }
    let wanted = |id: &PluginId| only.is_none_or(|o| o == id);
    let mut problems = Vec::new();
    for (id, entry) in project.plugins.iter().filter(|(id, _)| wanted(id)) {
        let dir = project.plugin_dir(&entry.source);
        let checked = project.check_plugin(id, entry, &dir, &mut problems);
        if let Some(manifest) = checked {
            let plugin = CheckedPlugin {
                id,
                dir: &dir,
                manifest: &manifest,
            };
            problems.extend(extra.iter().flat_map(|c| c.check(plugin)));
        }
    }
    problems.extend(project.resolution_problems(only));
    problems.extend(
        project
            .stale_lock_entries()
            .filter(|p| p.plugin.as_ref().is_some_and(wanted)),
    );
    problems.sort_by(|a, b| (&a.plugin, a.severity, a.kind).cmp(&(&b.plugin, b.severity, b.kind)));
    Ok(problems)
}

fn project_problem(error: &ProjectError) -> Problem {
    Problem {
        severity: Severity::Error,
        kind: ProblemKind::Project,
        plugin: None,
        message: error.to_string(),
        suggestion: "fix the file named above (evolve.lock is generated: re-create it with \
                     `concordia plugin add` for each plugin), then run `concordia plugin check` again"
            .into(),
    }
}

/// How `concordia plugin add` names a source on the command line.
fn add_line(source: &PluginSource) -> String {
    match source {
        PluginSource::Path(path) => format!("concordia plugin add {path}"),
        PluginSource::Git { url, rev } => format!("concordia plugin add {url} --rev {rev}"),
    }
}

impl PluginProject {
    /// One plugin's own problems; its manifest when it parsed.
    fn check_plugin(
        &self,
        id: &PluginId,
        entry: &PluginEntry,
        dir: &Path,
        problems: &mut Vec<Problem>,
    ) -> Option<PluginManifest> {
        let manifest = match read_manifest(dir) {
            Ok(m) => m,
            Err(e) => {
                problems.push(manifest_problem(id, &entry.source, &e));
                return None;
            }
        };
        if manifest.plugin.id != *id {
            problems.push(Problem::error(
                ProblemKind::Manifest,
                id,
                format!(
                    "its evolve.toml says id = {:?}",
                    manifest.plugin.id.as_str()
                ),
                format!(
                    "rename the [plugins] key to \"{}\" or fix [plugin] id in evolve.toml",
                    manifest.plugin.id
                ),
            ));
        }
        if let Some(mixed) = manifest.mixed_kinds() {
            problems.push(Problem::error(
                ProblemKind::Manifest,
                id,
                mixed.message(id),
                mixed.suggestion(),
            ));
        }
        problems.extend(schema_problems(id, &manifest));
        if let Err(e) = check_license(
            id,
            &manifest.plugin.license,
            entry.license_override.as_deref(),
        ) {
            problems.push(Problem::error(
                ProblemKind::License,
                id,
                e.to_string(),
                format!(
                    "use a permissively licensed version, or set license_override = \"<reason>\" on \"{id}\" in concordia.toml [plugins]"
                ),
            ));
        }
        match self.lock.get(id) {
            None => problems.push(Problem::error(
                ProblemKind::Lock,
                id,
                "it is not in evolve.lock, so it will not load".into(),
                format!("run `{}`", add_line(&entry.source)),
            )),
            Some(locked) => {
                problems.extend(self.lock_problems(id, entry, dir, &manifest, locked));
                problems.extend(capability_problems(id, &manifest, locked));
            }
        }
        Some(manifest)
    }

    /// The lock entry against the plugin on disk, and native or process approval.
    fn lock_problems(
        &self,
        id: &PluginId,
        entry: &PluginEntry,
        dir: &Path,
        manifest: &PluginManifest,
        locked: &LockEntry,
    ) -> Vec<Problem> {
        let relock = format!("run `{}` to re-lock it", add_line(&entry.source));
        let error =
            |message: String| Problem::error(ProblemKind::Lock, id, message, relock.clone());
        let mut problems = Vec::new();
        if locked.source != entry.source {
            problems.push(error(
                "its source differs from the one evolve.lock recorded".into(),
            ));
        }
        if locked.version != manifest.plugin.version {
            problems.push(error(format!(
                "evolve.lock has version {}, but evolve.toml says {}",
                locked.version, manifest.plugin.version
            )));
        }
        let Ok(current) = content_hash(dir) else {
            return problems;
        };
        if current != locked.hash {
            problems.push(error(
                "its files changed since it was locked (the content hash differs)".into(),
            ));
        } else if needs_approval(&manifest.modules)
            && self.lock.verdict_with(id, &current, &self.first_party) != Verdict::Approved
        {
            problems.push(Problem::error(
                ProblemKind::Lock,
                id,
                "its native or process modules will not run or load until a human approves this exact \
                 content"
                    .into(),
                format!("review its code, then run `concordia plugin approve {id}`"),
            ));
        }
        problems
    }

    /// Resolution over the enabled plugins whose manifests parse, kept to `only` when given.
    fn resolution_problems(&self, only: Option<&PluginId>) -> Vec<Problem> {
        let manifests: Vec<PluginManifest> = self
            .plugins
            .values()
            .filter(|e| e.enabled)
            .filter_map(|e| read_manifest(&self.plugin_dir(&e.source)).ok())
            .collect();
        let Err(error) = resolve(&manifests, &Environment::current()) else {
            return Vec::new();
        };
        let involved = involved(&error);
        if only.is_some_and(|o| !involved.contains(&o)) {
            return Vec::new();
        }
        let plugin = only.or(involved.first().copied());
        vec![Problem {
            severity: Severity::Error,
            kind: ProblemKind::Resolution,
            plugin: plugin.cloned(),
            message: error.to_string(),
            suggestion: resolve_suggestion(&error),
        }]
    }

    /// Lock entries the project no longer lists.
    fn stale_lock_entries(&self) -> impl Iterator<Item = Problem> + '_ {
        self.lock
            .entries()
            .filter(|e| !self.plugins.contains_key(&e.id))
            .map(|e| {
                Problem::warning(
                    ProblemKind::Lock,
                    &e.id,
                    "evolve.lock lists it, but concordia.toml [plugins] does not".into(),
                    format!("run `concordia plugin remove {}`", e.id),
                )
            })
    }
}

fn manifest_problem(id: &PluginId, source: &PluginSource, error: &ProjectError) -> Problem {
    let suggestion = match (error, source) {
        (ProjectError::NoManifest { .. }, PluginSource::Git { .. }) => {
            format!("run `{}` to fetch it", add_line(source))
        }
        (ProjectError::NoManifest { .. }, PluginSource::Path(_)) => {
            "fix its path in concordia.toml [plugins], or add an evolve.toml there".into()
        }
        _ => "fix evolve.toml as the message says, then run `concordia plugin check` again".into(),
    };
    Problem::error(ProblemKind::Manifest, id, error.to_string(), suggestion)
}

/// `[provides]` names: components `<id>.<Type>` (D6), methods `<last-segment>.<verb>` (D5).
fn schema_problems(id: &PluginId, manifest: &PluginManifest) -> Vec<Problem> {
    let components = manifest.provides.components.iter().filter_map(|name| {
        let ok = name
            .strip_prefix(id.as_str())
            .and_then(|r| r.strip_prefix('.'));
        ok.is_none_or(str::is_empty).then(|| {
            Problem::error(
                ProblemKind::Schema,
                id,
                format!("[provides] component {name:?} is not namespaced by the plugin id (D6)"),
                format!(
                    "rename it to \"{id}.{}\"",
                    name.rsplit('.').next().unwrap_or(name)
                ),
            )
        })
    });
    let prefix = id.last_segment();
    let methods = manifest.provides.methods.iter().filter_map(|name| {
        let ok = name.strip_prefix(prefix).and_then(|r| r.strip_prefix('.'));
        ok.is_none_or(str::is_empty).then(|| {
            Problem::error(
                ProblemKind::Schema,
                id,
                format!("[provides] method {name:?} must start with \"{prefix}.\" (D5)"),
                format!(
                    "rename it to \"{prefix}.{}\"",
                    name.rsplit('.').next().unwrap_or(name)
                ),
            )
        })
    });
    components.chain(methods).collect()
}

/// Grants against the manifest's declaration and module kinds.
fn capability_problems(
    id: &PluginId,
    manifest: &PluginManifest,
    locked: &LockEntry,
) -> Vec<Problem> {
    let wasm = manifest.modules.iter().any(|m| m.kind == ModuleKind::Wasm);
    let revoke = |c: Capability| format!("run `concordia plugin revoke {id} {c}`");
    let mut problems = Vec::new();
    for capability in Capability::ALL {
        let Some(granted) = locked.grants.get(capability) else {
            continue;
        };
        let declared = manifest.capabilities.get(capability);
        let message = if !capability.grantable() {
            Some(format!(
                "{capability} is granted, but it cannot be granted in this version"
            ))
        } else if declared.is_none() {
            Some(format!(
                "{capability} is granted, but evolve.toml no longer declares it"
            ))
        } else if declared.is_some_and(|d| !capability.covers(d, granted)) {
            Some(format!(
                "{capability} is granted {granted}, beyond what evolve.toml declares now"
            ))
        } else if let Err(e) = capability.check_trust(granted) {
            Some(e.to_string())
        } else {
            None
        };
        if let Some(message) = message {
            problems.push(Problem::error(
                ProblemKind::Capability,
                id,
                message,
                revoke(capability),
            ));
        } else if !wasm {
            problems.push(Problem::warning(
                ProblemKind::Capability,
                id,
                format!("{capability} is granted, but grants apply only to WASM modules"),
                revoke(capability),
            ));
        }
    }
    problems
}

/// The plugins a resolution error names, requirer first.
fn involved(error: &ResolveError) -> Vec<&PluginId> {
    match error {
        ResolveError::Duplicate { id }
        | ResolveError::EngineVersion { id, .. }
        | ResolveError::EvolveApiVersion { id, .. } => vec![id],
        ResolveError::Missing {
            requirer,
            dependency,
            ..
        }
        | ResolveError::Unsatisfied {
            requirer,
            dependency,
            ..
        } => vec![requirer, dependency],
        ResolveError::Conflict {
            dependency,
            rejected,
            accepted,
            ..
        } => {
            vec![&rejected.by, &accepted.by, dependency]
        }
        ResolveError::Cycle { path } => path.iter().collect(),
    }
}

fn resolve_suggestion(error: &ResolveError) -> String {
    match error {
        ResolveError::Missing { dependency, .. } => {
            format!("add {dependency} with `concordia plugin add <path>` (or a git url with --rev)")
        }
        ResolveError::Cycle { .. } => "remove one of the dependencies in the cycle".into(),
        ResolveError::Duplicate { id } => format!("keep one [plugins] source for {id}"),
        _ => "use plugin versions whose ranges match (see the message), then re-add them".into(),
    }
}
