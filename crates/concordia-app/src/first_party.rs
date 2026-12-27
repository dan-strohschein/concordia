//! The engine's first-party plugins (M6 6.7a): linked into this binary, enabled by
//! `concordia new`, and approved by the engine (`engine:first-party`) at their pinned hashes.

use std::path::Path;

use concordia_evolve::{
    EVOLVE_TOML, FirstParty, LinkedPlugin, ManifestError, NativeHost, PluginId, PluginProject,
};
use concordia_runtime::FirstPartyError;

/// One first-party plugin: its id, its `evolve.toml` and how the engine links it.
#[derive(Debug, Clone, Copy)]
pub struct FirstPartyPlugin {
    /// The plugin id (its manifest's).
    pub id: &'static str,
    /// Its `evolve.toml`, as `concordia new` writes it to `plugins/<id>/`.
    pub manifest: &'static str,
    /// The plugin with its in-process importers and providers.
    pub linked: fn() -> LinkedPlugin,
}

/// Every first-party plugin, sorted by id.
pub fn first_party_plugins() -> Vec<FirstPartyPlugin> {
    vec![
        FirstPartyPlugin {
            id: concordia_plugin_obj::PLUGIN_ID,
            manifest: concordia_plugin_obj::MANIFEST,
            linked: concordia_plugin_obj::linked,
        },
        FirstPartyPlugin {
            id: concordia_plugin_sfx::PLUGIN_ID,
            manifest: concordia_plugin_sfx::MANIFEST,
            linked: concordia_plugin_sfx::linked,
        },
    ]
}

/// The first-party plugins' pinned hashes, for approval verdicts.
pub fn first_party() -> Result<FirstParty, ManifestError> {
    first_party_plugins()
        .iter()
        .try_fold(FirstParty::default(), |set, p| set.with(p.manifest))
}

/// `host` with every first-party plugin linked in, with its in-process importers and providers.
pub fn link_first_party(host: NativeHost) -> Result<NativeHost, FirstPartyError> {
    first_party_plugins().iter().try_fold(host, |host, p| {
        Ok(host.link(PluginId::new(p.id)?, (p.linked)()))
    })
}

/// Enables every first-party plugin in the project at `root` (`concordia new`): writes its
/// `evolve.toml` to `plugins/<id>/`, adds it to `[plugins]` and `evolve.lock`, and records the
/// engine's approval at `at` (RFC 3339 UTC).
pub fn enable_first_party(root: &Path, at: &str) -> Result<(), FirstPartyError> {
    let catalogue = first_party_plugins();
    let mut project = PluginProject::open(root)?.with_first_party(first_party()?);
    for plugin in &catalogue {
        let folder = root.join("plugins").join(plugin.id);
        let write_error = |e: std::io::Error| FirstPartyError::Write {
            path: folder.join(EVOLVE_TOML).display().to_string(),
            message: e.to_string(),
        };
        std::fs::create_dir_all(&folder).map_err(write_error)?;
        std::fs::write(folder.join(EVOLVE_TOML), plugin.manifest).map_err(write_error)?;
        let source = project.path_source(&folder)?;
        let id = project.add(source, None)?.manifest.plugin.id;
        project.approve_first_party(&id, at)?;
    }
    Ok(project.save()?)
}
