//! `add`, `remove`, `approve`, `grant` and `revoke` on a [`PluginProject`], in memory; the caller
//! writes the result with [`PluginProject::save`].

use std::collections::BTreeMap;
use std::path::Path;

use semver::Version;

use super::edit::{with_plugin, without_plugin};
use super::{PluginProject, ProjectError, git, project_relative, read_manifest};
use crate::{
    Capabilities, Capability, ContentHash, Environment, LicenseVerdict, LockEntry, LockError,
    ModuleKind, PluginEntry, PluginId, PluginManifest, PluginSource, Resolution, Scope, Verdict,
    approve, approve_first_party, approve_with_library, check_license, content_hash, grant,
    library_hash, resolve,
};

/// What `add` did.
#[derive(Debug, Clone)]
pub struct AddReport {
    /// The added plugin's manifest.
    pub manifest: PluginManifest,
    /// Where it comes from.
    pub source: PluginSource,
    /// Whether it replaced an entry for the same id.
    pub replaced: bool,
    /// Whether its current content is approved (native and process modules need it).
    pub verdict: Verdict,
    /// The grants it had for other content (another source or hash), now dropped.
    pub grants_dropped: Option<Capabilities>,
}

/// What `grant` did.
#[derive(Debug, Clone)]
pub struct GrantReport {
    /// The capability's whole grant now.
    pub scope: Scope,
    /// The grants it had for content that changed since, now dropped.
    pub grants_dropped: Option<Capabilities>,
}

impl PluginProject {
    /// The `[plugins]` source for a plugin folder given on the command line.
    pub fn path_source(&self, dir: &Path) -> Result<PluginSource, ProjectError> {
        let canonical = |p: &Path| {
            std::fs::canonicalize(p).map_err(|source| ProjectError::Io {
                path: p.to_path_buf(),
                source,
            })
        };
        let relative = project_relative(&canonical(&self.root)?, &canonical(dir)?)?;
        Ok(PluginSource::Path(relative))
    }

    /// Adds (or re-adds) the plugin at `source`: fetches a git source, reads `evolve.toml`,
    /// checks its licence, resolves it with the project's enabled plugins, and locks it with
    /// nothing granted or approved (a re-add keeps the approval of an unchanged hash, and grants
    /// only when the source and hash are unchanged).
    pub fn add(
        &mut self,
        source: PluginSource,
        license_override: Option<String>,
    ) -> Result<AddReport, ProjectError> {
        let dir = self.plugin_dir(&source);
        if let PluginSource::Git { url, rev } = &source {
            git::fetch(url, rev, &dir)?;
        }
        let manifest = read_manifest(&dir)?;
        let id = manifest.plugin.id.clone();
        let previous = self.plugins.get(&id);
        let replaced = previous.is_some();
        let license_override =
            license_override.or_else(|| previous.and_then(|p| p.license_override.clone()));
        let verdict = check_license(&id, &manifest.plugin.license, license_override.as_deref())?;
        let entry = PluginEntry {
            license_override: license_override.filter(|_| verdict != LicenseVerdict::Permissive),
            ..PluginEntry::new(source.clone())
        };
        let mut plugins = self.plugins.clone();
        plugins.insert(id.clone(), entry.clone());
        let resolution = self.resolve_section(&plugins, Some(&manifest))?;
        let hash = content_hash(&dir)?;
        let dependencies = resolution.dependencies(&id).cloned().unwrap_or_default();
        let mut locked = LockEntry::new(&manifest, source.clone(), hash.clone(), dependencies);
        locked.license_override = entry.license_override.clone();
        self.toml = with_plugin(&self.toml, &id, &entry)?;
        self.plugins = plugins;
        let grants_dropped = self.lock.upsert(locked);
        self.relock_dependents(&id, &resolution);
        Ok(AddReport {
            verdict: self.lock.verdict_with(&id, &hash, &self.first_party),
            manifest,
            source,
            replaced,
            grants_dropped,
        })
    }

    /// Removes `id` from `[plugins]` and the lock, refusing while another plugin depends on it.
    /// The plugin's files stay.
    pub fn remove(&mut self, id: &PluginId) -> Result<(), ProjectError> {
        if !self.plugins.contains_key(id) && self.lock.get(id).is_none() {
            return Err(self.not_in_project(id));
        }
        let dependents = self.dependents(id);
        if !dependents.is_empty() {
            return Err(ProjectError::Dependents {
                id: id.clone(),
                dependents,
            });
        }
        if self.plugins.remove(id).is_some() {
            self.toml = without_plugin(&self.toml, id)?;
        }
        self.lock.remove(id);
        Ok(())
    }

    /// Records that human `by` approved `id`'s content as it is on disk now, at `at`
    /// (RFC 3339 UTC), with its built native library's hash when there is one; content that
    /// changed since it was locked is re-locked first.
    pub fn approve(
        &mut self,
        id: &PluginId,
        by: &str,
        at: &str,
    ) -> Result<ContentHash, ProjectError> {
        let dir = self.plugin_dir(&self.entry(id)?.source);
        let manifest = read_manifest(&dir)?;
        let library = built_library(&dir, &manifest)?;
        let (current, _) = self.relock_current(id, &manifest)?;
        match library {
            Some(library) => approve_with_library(&mut self.lock, id, by, at, library)?,
            None => approve(&mut self.lock, id, by, at)?,
        }
        Ok(current)
    }

    /// Records the engine's approval of first-party plugin `id` (`engine:first-party`, at `at`):
    /// refused unless it is linked into this engine and locked at its pinned hash.
    pub fn approve_first_party(&mut self, id: &PluginId, at: &str) -> Result<(), ProjectError> {
        self.entry(id)?;
        approve_first_party(&mut self.lock, id, at, &self.first_party)?;
        Ok(())
    }

    /// Grants `id` `capability` for its content as it is on disk now (content that changed since
    /// it was locked is re-locked first, dropping the grants made for the old content), adding
    /// `scope` (default: everything it declares) to what it already has.
    pub fn grant(
        &mut self,
        id: &PluginId,
        capability: Capability,
        scope: Option<Scope>,
    ) -> Result<GrantReport, ProjectError> {
        let manifest = read_manifest(&self.plugin_dir(&self.entry(id)?.source))?;
        let declared = manifest.capabilities.get(capability).cloned();
        let scope = scope.or(declared).unwrap_or(Scope::All);
        let before = self.lock.clone();
        let (_, grants_dropped) = self.relock_current(id, &manifest)?;
        let granted = self.granted(id, capability)?;
        let whole = granted.map_or(scope.clone(), |g| g.union(&scope));
        if let Err(e) = grant(&mut self.lock, &manifest, capability, whole.clone()) {
            self.lock = before;
            return Err(e.into());
        }
        Ok(GrantReport {
            scope: whole,
            grants_dropped,
        })
    }

    /// Re-locks `id` at its content hash on disk now if that changed since it was locked
    /// (keeping its dependencies and licence override); returns the hash and the grants dropped.
    fn relock_current(
        &mut self,
        id: &PluginId,
        manifest: &PluginManifest,
    ) -> Result<(ContentHash, Option<Capabilities>), ProjectError> {
        let source = self.entry(id)?.source.clone();
        let locked = self
            .lock
            .get(id)
            .cloned()
            .ok_or_else(|| LockError::NotLocked { id: id.clone() })?;
        let current = content_hash(&self.plugin_dir(&source))?;
        if current == locked.hash {
            return Ok((current, None));
        }
        let mut relocked = LockEntry::new(manifest, source, current.clone(), locked.dependencies);
        relocked.license_override = locked.license_override;
        Ok((current, self.lock.upsert(relocked)))
    }

    /// Takes `scope` (default: all of it) out of `id`'s grant of `capability`; returns what is
    /// left, if anything.
    pub fn revoke(
        &mut self,
        id: &PluginId,
        capability: Capability,
        scope: Option<Scope>,
    ) -> Result<Option<Scope>, ProjectError> {
        self.entry(id)?;
        let Some(granted) = self.granted(id, capability)? else {
            return Ok(None);
        };
        let left = match &scope {
            None => None,
            Some(Scope::Only(_)) if granted == Scope::All => {
                return Err(ProjectError::PartialRevoke {
                    id: id.clone(),
                    capability,
                });
            }
            Some(scope) => granted.without(scope),
        };
        if let Some(mut entry) = self.lock.get(id).cloned() {
            entry.grants.set(capability, left.clone());
            self.lock.insert(entry);
        }
        Ok(left)
    }

    /// `id`'s current grant of `capability`.
    fn granted(
        &self,
        id: &PluginId,
        capability: Capability,
    ) -> Result<Option<Scope>, ProjectError> {
        let entry = self
            .lock
            .get(id)
            .ok_or_else(|| LockError::NotLocked { id: id.clone() })?;
        Ok(entry.grants.get(capability).cloned())
    }

    /// Resolves the enabled plugins of `plugins`, with `fresh` standing in for its own id.
    fn resolve_section(
        &self,
        plugins: &crate::PluginsSection,
        fresh: Option<&PluginManifest>,
    ) -> Result<Resolution, ProjectError> {
        let manifests = plugins
            .iter()
            .filter(|(_, entry)| entry.enabled)
            .map(|(id, entry)| match fresh {
                Some(m) if m.plugin.id == *id => Ok(m.clone()),
                _ => read_manifest(&self.plugin_dir(&entry.source)),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(resolve(&manifests, &Environment::current())?)
    }

    /// Updates the other locked plugins' resolved dependency versions after `added` changed
    /// (hashes are untouched; `added` was just locked with its own).
    fn relock_dependents(&mut self, added: &PluginId, resolution: &Resolution) {
        let updates: Vec<(LockEntry, BTreeMap<PluginId, Version>)> = self
            .lock
            .entries()
            .filter(|e| e.id != *added)
            .filter_map(|e| Some((e.clone(), resolution.dependencies(&e.id)?.clone())))
            .collect();
        for (mut entry, dependencies) in updates {
            entry.dependencies = dependencies;
            self.lock.insert(entry);
        }
    }

    /// The listed plugins whose manifest (or lock entry) depends on `id`, sorted.
    fn dependents(&self, id: &PluginId) -> Vec<PluginId> {
        self.plugins
            .iter()
            .filter(|(other, _)| *other != id)
            .filter(|(other, entry)| {
                let on_disk = read_manifest(&self.plugin_dir(&entry.source))
                    .is_ok_and(|m| m.dependencies.contains_key(id));
                let locked = self
                    .lock
                    .get(other)
                    .is_some_and(|e| e.dependencies.contains_key(id));
                on_disk || locked
            })
            .map(|(other, _)| other.clone())
            .collect()
    }
}

/// The [`library_hash`] of the native module's built library, if the manifest has one and it
/// is built.
fn built_library(
    dir: &Path,
    manifest: &PluginManifest,
) -> Result<Option<ContentHash>, ProjectError> {
    let Some(module) = manifest
        .modules
        .iter()
        .find(|m| m.kind == ModuleKind::Native)
    else {
        return Ok(None);
    };
    let library = crate::native::library_path(dir, &module.path);
    if !library.is_file() {
        return Ok(None);
    }
    Ok(Some(library_hash(&library)?))
}
