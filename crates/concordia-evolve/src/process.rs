//! Process modules (M6 6.7b): out-of-process gen providers.

use concordia_gen::PluginProvider;

use crate::{HostError, Lockfile, PluginDir};

/// The gen providers of `plugin`'s process modules, if `lock` approves its current content.
pub fn process_providers(
    plugin: &PluginDir,
    lock: &Lockfile,
) -> Result<Vec<PluginProvider>, HostError> {
    let _ = (plugin, lock);
    Ok(Vec::new())
}
