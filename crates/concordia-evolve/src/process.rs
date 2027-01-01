//! Process modules (M6 6.7b): out-of-process gen providers, run by `concordia-gen`'s one
//! `[[gen.plugin]]` runner (`PluginProvider`) after the D3 approval gate.

use concordia_gen_api::{GenKind, PluginConfig, PluginProvider};
use serde_json::Value;

use crate::{GenDecl, HostError, Lockfile, ModuleDecl, PluginDir, ProcessDecl};

/// The gen providers of `plugin`'s process modules, if `lock` approves its current content
/// hash (which covers the executable or script each module runs).
pub fn process_providers(
    plugin: &PluginDir,
    lock: &Lockfile,
) -> Result<Vec<PluginProvider>, HostError> {
    crate::native::require_approval(plugin, lock)?;
    plugin
        .manifest
        .modules
        .iter()
        .filter_map(|module| Some((module, module.process.as_ref()?)))
        .map(|(module, process)| provider(plugin, module, process))
        .collect()
}

/// One module as the runner's config, owned by the plugin (its errors name the plugin).
fn provider(
    plugin: &PluginDir,
    module: &ModuleDecl,
    process: &ProcessDecl,
) -> Result<PluginProvider, HostError> {
    let generator = &process.generator;
    let config = PluginConfig {
        id: generator.id.clone(),
        kind: gen_kind(plugin, generator)?,
        extensions: generator.extensions.clone(),
        command: command(plugin, module, process)?,
        timeout_s: process.timeout_s.map(std::num::NonZeroU32::get),
    };
    Ok(PluginProvider::new(config)
        .owned_by(plugin.id().as_str())
        .in_dir(&plugin.dir))
}

/// `launcher… <plugin dir>/<path> args…`, the path absolute: it runs in the plugin's folder.
fn command(
    plugin: &PluginDir,
    module: &ModuleDecl,
    process: &ProcessDecl,
) -> Result<Vec<String>, HostError> {
    let path = plugin.dir.join(&module.path);
    let path = std::path::absolute(&path).map_err(|e| HostError::Io {
        path,
        reason: e.to_string(),
    })?;
    let program = path.to_str().ok_or_else(|| HostError::Io {
        path: path.clone(),
        reason: "the process module's path is not valid UTF-8".into(),
    })?;
    Ok(process
        .launcher
        .iter()
        .cloned()
        .chain([program.to_owned()])
        .chain(process.args.iter().cloned())
        .collect())
}

/// The declared kind as `concordia-gen`'s `GenKind`.
fn gen_kind(plugin: &PluginDir, generator: &GenDecl) -> Result<GenKind, HostError> {
    serde_json::from_value(Value::String(generator.kind.clone())).map_err(|_| {
        HostError::Descriptor {
            id: plugin.id().clone(),
            reason: format!(
                "gen provider {} has unknown kind {:?}; expected mesh, texture, sfx, music or blender",
                generator.id, generator.kind
            ),
        }
    })
}
