//! Which plugins ship (M19 19.5): the enabled ones with a run-time module, each with its
//! `evolve.toml`, its assets and its lock entry. A plugin that is disabled, or only for the editor
//! or tools (the engine's own importers and generators), stays listed as disabled, so a scene holding its components still opens.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use concordia_evolve::{
    Capability, FIRST_PARTY_APPROVER, LockEntry, Lockfile, ModuleKind, PluginDir, PluginId,
    PluginProject, PluginSource, Scope, Target, Verdict, content_hash,
};

use crate::cook::is_relative;
use crate::error::PackageError;

/// Files of a plugin that build or describe it: never shipped.
const CODE_FILES: &[&str] = &["Cargo.toml", "Cargo.lock", "evolve.toml"];
const CODE_DIRS: &[&str] = &["src", "tests", "benches", "build", "target"];
const CODE_EXTENSIONS: &[&str] = &["rs", "md", "wasm", "so", "dylib", "dll"];

/// One plugin the game ships.
#[derive(Debug, Clone)]
pub(crate) struct ShippedPlugin {
    /// Its folder on disk and its manifest.
    pub(crate) plugin: PluginDir,
    /// Its folder in the package, project-relative.
    pub(crate) dir: String,
    /// Whether that is also its folder in the project (a path source inside it).
    pub(crate) in_project: bool,
    /// How its code runs: `Native` or `Wasm`.
    pub(crate) kind: ModuleKind,
    /// Its lock entry, when its content is still what was locked.
    lock: Option<LockEntry>,
}

impl ShippedPlugin {
    /// The plugin id.
    pub(crate) fn id(&self) -> &PluginId {
        self.plugin.id()
    }

    /// Its WASM module file.
    pub(crate) fn wasm_file(&self) -> Option<PathBuf> {
        let modules = &self.plugin.manifest.modules;
        let module = modules.iter().find(|m| m.kind == ModuleKind::Wasm)?;
        Some(self.plugin.dir.join(&module.path))
    }

    /// Its content files (what isn't code or documentation), relative to its folder.
    pub(crate) fn content(&self) -> Vec<String> {
        concordia_assets::project_paths(&self.plugin.dir)
            .into_iter()
            .filter(|rel| is_content(rel))
            .collect()
    }

    /// The project folders its `fs.read` grant names.
    pub(crate) fn readable(&self) -> Vec<String> {
        let grants = self.lock.as_ref().map(|e| &e.grants);
        match grants.and_then(|g| g.get(Capability::FsRead)) {
            Some(Scope::Only(items)) => items
                .iter()
                .map(|i| i.strip_suffix("/**").unwrap_or(i).to_owned())
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// Whether `plugin` is one of the engine's own (`engine:first-party` approved it) that only imports
/// or generates content: it is linked into the editor's engine, and a game has nothing to run.
fn is_engine_authoring(plugin: &PluginDir, locked: Option<&LockEntry>) -> bool {
    let provides = &plugin.manifest.provides;
    let approved = locked.and_then(|e| e.approved.as_ref());
    approved.is_some_and(|a| a.by == FIRST_PARTY_APPROVER)
        && [
            &provides.components,
            &provides.resources,
            &provides.systems,
            &provides.methods,
        ]
        .iter()
        .all(|names| names.is_empty())
}

fn is_content(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or_default();
    let extension = Path::new(rel).extension().and_then(|e| e.to_str());
    !CODE_FILES.contains(&rel)
        && !(rel.contains('/') && CODE_DIRS.contains(&first))
        && !extension.is_some_and(|e| CODE_EXTENSIONS.contains(&e))
}

/// The project's plugins, sorted into those that ship and those that don't.
#[derive(Debug, Clone, Default)]
pub(crate) struct Plugins {
    /// What ships, by id.
    pub(crate) shipped: Vec<ShippedPlugin>,
    /// The listed plugins that don't ship.
    left_out: BTreeSet<String>,
    /// Their folders, project-relative.
    pub(crate) left_out_dirs: Vec<String>,
    /// What the packager should know.
    pub(crate) warnings: Vec<String>,
}

impl Plugins {
    /// Reads `[plugins]` and `evolve.lock` of the project at `root` (none without the section).
    pub(crate) fn open(root: &Path, manifest: &toml::Table) -> Result<Self, PackageError> {
        let mut plugins = Self::default();
        if !manifest.contains_key("plugins") {
            return Ok(plugins);
        }
        let project = PluginProject::open(root).map_err(|e| PackageError::Cook(e.to_string()))?;
        for (id, entry) in project.plugins() {
            let shipped = match entry.enabled {
                true => plugins.shipped(&project, id, &entry.source)?,
                false => None,
            };
            match shipped {
                Some(plugin) => plugins.shipped.push(plugin),
                None => plugins.leave_out(id, &entry.source),
            }
        }
        Ok(plugins)
    }

    fn leave_out(&mut self, id: &PluginId, source: &PluginSource) {
        self.left_out.insert(id.to_string());
        if let PluginSource::Path(path) = source
            && is_relative(path)
        {
            self.left_out_dirs.push(path.clone());
        }
    }

    /// Enabled plugin `id` as it ships, or `None` when nothing in it runs in a game.
    fn shipped(
        &mut self,
        project: &PluginProject,
        id: &PluginId,
        source: &PluginSource,
    ) -> Result<Option<ShippedPlugin>, PackageError> {
        let fail = |e: String| PackageError::Cook(format!("plugin {id}: {e}"));
        let dir = project.plugin_dir(source);
        let plugin = PluginDir::open(&dir).map_err(|e| fail(e.to_string()))?;
        if is_engine_authoring(&plugin, project.lock().get(id)) {
            return Ok(None);
        }
        if let Some(mixed) = plugin.manifest.mixed_kinds() {
            return Err(fail(mixed.message(id)));
        }
        let kind = plugin
            .manifest
            .modules
            .iter()
            .find(|m| m.targets.contains(&Target::Runtime) && m.kind != ModuleKind::Process)
            .map(|m| m.kind);
        let Some(kind) = kind else {
            self.warnings.push(format!(
                "plugin {id} has no run-time native or WASM module, so it doesn't ship"
            ));
            return Ok(None);
        };
        let hash = content_hash(&dir).map_err(|e| fail(e.to_string()))?;
        let lock = project.lock();
        if kind == ModuleKind::Native
            && let Verdict::NeedsApproval { reason } = lock.verdict(id, &hash)
        {
            return Err(fail(format!(
                "its code isn't approved ({reason:?}): review it, then run `concordia plugin \
                 approve {id}`"
            )));
        }
        let locked = lock.get(id).filter(|e| e.hash == hash).cloned();
        if locked.is_none() && lock.get(id).is_some_and(|e| !e.grants.is_empty()) {
            self.warnings.push(format!(
                "plugin {id} changed since it was granted capabilities, so it ships with none"
            ));
        }
        let (dir, in_project) = match source {
            PluginSource::Path(path) if is_relative(path) => (path.clone(), true),
            _ => (packaged_dir(id.as_str()), false),
        };
        Ok(Some(ShippedPlugin {
            plugin,
            dir,
            in_project,
            kind,
            lock: locked,
        }))
    }

    /// `[plugins]` as the package holds it: only paths, with what doesn't ship disabled.
    pub(crate) fn rewrite(&self, manifest: &mut toml::Table) {
        let Some(section) = manifest.get_mut("plugins").and_then(|p| p.as_table_mut()) else {
            return;
        };
        section.clear();
        let shipped = self
            .shipped
            .iter()
            .map(|p| (p.id().to_string(), p.dir.clone(), true));
        let disabled = self
            .left_out
            .iter()
            .map(|id| (id.clone(), packaged_dir(id), false));
        for (id, path, enabled) in shipped.chain(disabled) {
            let entry = toml::Table::from_iter([
                ("path".to_owned(), toml::Value::String(path)),
                ("enabled".to_owned(), toml::Value::Boolean(enabled)),
            ]);
            section.insert(id, toml::Value::Table(entry));
        }
    }

    /// The `evolve.lock` that ships: the shipped plugins' entries, without who approved them.
    pub(crate) fn lock_text(&self) -> Option<String> {
        if self.shipped.is_empty() {
            return None;
        }
        let mut lock = Lockfile::default();
        for plugin in &self.shipped {
            if let Some(entry) = plugin.lock.clone() {
                lock.insert(LockEntry {
                    source: PluginSource::Path(plugin.dir.clone()),
                    approved: None,
                    license_override: None,
                    ..entry
                });
            }
        }
        Some(lock.to_text())
    }
}

/// Where a plugin from outside the project goes in the package.
fn packaged_dir(id: &str) -> String {
    format!("plugins/{id}")
}

#[cfg(test)]
mod tests {
    use super::is_content;

    #[test]
    fn a_plugins_code_is_not_content() {
        for rel in [
            "src/lib.rs",
            "Cargo.toml",
            "build/a.wasm",
            "README.md",
            "x.so",
        ] {
            assert!(!is_content(rel), "{rel}");
        }
        for rel in ["LICENSE", "textures/a.png", "fx/src/a.vfx.ron", "build"] {
            assert!(is_content(rel), "{rel}");
        }
    }
}
